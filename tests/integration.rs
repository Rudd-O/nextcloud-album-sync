//! End-to-end tests of the sync engine against a mock Nextcloud Memories
//! server: listing, incremental planning, downloads, error handling,
//! timeouts and cancellation.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use nextcloud_album_sync::memories::{MemoriesClient, RemoteFile};
use nextcloud_album_sync::storage::{FileSystem, NativeFs};
use nextcloud_album_sync::sync::cancel::cancel_channel;
use nextcloud_album_sync::sync::engine::SyncEngine;
use nextcloud_album_sync::sync::progress::{Phase, SyncProgress};

/// How the mock server answers a `GET /apps/memories/api/stream/<fileid>`.
#[derive(Clone)]
enum FileBehavior {
    /// Serve these bytes with a correct Content-Length.
    Bytes(Vec<u8>),
    /// Answer with this HTTP status instead of a body.
    Status(u16),
    /// Answer 200 with a Content-Length, then never send any body.
    Stall,
    /// Announce more bytes than are actually sent, then hang up.
    Truncated(Vec<u8>),
    /// Send the bytes one at a time, slowly (for cancellation tests).
    Slow(Vec<u8>),
}

/// Canned responses of the mock server.
#[derive(Clone, Default)]
struct Mock {
    /// (status, body) for `GET /apps/memories/api/days`.
    days: Option<(u16, String)>,
    /// (status, body) for `GET /apps/memories/api/days/<ids>`.
    day_photos: Option<(u16, String)>,
    /// Behavior per file ID for stream requests.
    files: HashMap<u64, FileBehavior>,
    /// If set, the `/api/days` request hangs after sending its head.
    days_stall: bool,
    /// Every request seen so far.
    requests: Arc<Mutex<Vec<RecordedRequest>>>,
}

/// A request observed by the mock server.
#[derive(Clone, Debug)]
struct RecordedRequest {
    /// The request target (path + query).
    target: String,
    /// Whether the client sent `OCS-APIRequest: true` — Nextcloud answers
    /// API calls without it with *412 CSRF check failed*.
    ocs_api_request: bool,
}

impl Mock {
    fn new(days: &str, day_photos: &str) -> Self {
        Mock {
            days: Some((200, days.to_string())),
            day_photos: Some((200, day_photos.to_string())),
            ..Default::default()
        }
    }
}

/// Starts the mock server on an ephemeral port; returns its base URL and a
/// handle that keeps the listener alive.
fn spawn_server(mock: Mock) -> (String, std::thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock server");
    let port = listener.local_addr().unwrap().port();
    let handle = std::thread::spawn(move || {
        for stream in listener.incoming() {
            match stream {
                Ok(stream) => {
                    let mock = mock.clone();
                    std::thread::spawn(move || {
                        let _ = handle_connection(stream, &mock);
                    });
                }
                Err(_) => break,
            }
        }
    });
    (format!("http://127.0.0.1:{port}"), handle)
}

fn handle_connection(mut stream: TcpStream, mock: &Mock) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;

    // Read the request head.
    let mut head = Vec::new();
    let mut chunk = [0u8; 1024];
    loop {
        let n = stream.read(&mut chunk)?;
        if n == 0 {
            return Ok(());
        }
        head.extend_from_slice(&chunk[..n]);
        if head.windows(4).any(|w| w == b"\r\n\r\n") {
            break;
        }
    }
    let head = String::from_utf8_lossy(&head).into_owned();
    let Some(request_line) = head.lines().next() else {
        return Ok(());
    };
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let target = parts.next().unwrap_or("");
    if method != "GET" {
        return Ok(());
    }
    let lower_head = head.to_ascii_lowercase();
    mock.requests.lock().unwrap().push(RecordedRequest {
        target: target.to_string(),
        ocs_api_request: lower_head
            .lines()
            .skip(1)
            .any(|l| l.trim_start().starts_with("ocs-apirequest:") && l.contains("true")),
    });

    let path = target.split('?').next().unwrap_or(target);
    const BASE: &str = "/apps/memories";

    if path == format!("{BASE}/api/days") {
        if mock.days_stall {
            // Announce a JSON body, send nothing, hold the connection.
            stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 50\r\n\r\n")?;
            stream.flush()?;
            let mut sink = [0u8; 64];
            loop {
                match stream.read(&mut sink) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {}
                }
            }
            return Ok(());
        }
        let (status, body) = mock.days.clone().unwrap_or((404, "{}".into()));
        return respond(&mut stream, status, "application/json", body.as_bytes());
    }

    if let Some(rest) = path.strip_prefix(&format!("{BASE}/api/days/")) {
        // Batched day IDs (e.g. "20240101,20240102").
        let _ids: Vec<&str> = rest.split(',').collect();
        let (status, body) = mock.day_photos.clone().unwrap_or((404, "{}".into()));
        return respond(&mut stream, status, "application/json", body.as_bytes());
    }

    if let Some(rest) = path.strip_prefix(&format!("{BASE}/api/stream/")) {
        let fileid: u64 = rest.parse().unwrap_or(0);
        match mock.files.get(&fileid).cloned() {
            Some(FileBehavior::Bytes(bytes)) => {
                respond(&mut stream, 200, "application/octet-stream", &bytes)
            }
            Some(FileBehavior::Status(status)) => {
                respond(&mut stream, status, "text/plain", b"")
            }
            Some(FileBehavior::Stall) => {
                // Announce a body, send nothing, and hold the connection
                // open until the client gives up.
                stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\n")?;
                stream.flush()?;
                let mut sink = [0u8; 64];
                loop {
                    match stream.read(&mut sink) {
                        Ok(0) | Err(_) => break,
                        Ok(_) => {}
                    }
                }
                Ok(())
            }
            Some(FileBehavior::Truncated(bytes)) => {
                // Lie about the length, send less, hang up.
                stream.write_all(
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n",
                        bytes.len() + 50
                    )
                    .as_bytes(),
                )?;
                stream.write_all(&bytes)?;
                stream.flush()?;
                Ok(())
            }
            Some(FileBehavior::Slow(bytes)) => {
                stream.write_all(
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n",
                        bytes.len()
                    )
                    .as_bytes(),
                )?;
                stream.flush()?;
                for b in &bytes {
                    std::thread::sleep(Duration::from_millis(40));
                    stream.write_all(&[*b])?;
                    stream.flush()?;
                }
                Ok(())
            }
            None => respond(&mut stream, 404, "text/plain", b"no such file"),
        }
    } else {
        respond(&mut stream, 404, "text/plain", b"not found")
    }
}

fn respond(
    stream: &mut TcpStream,
    status: u16,
    content_type: &str,
    body: &[u8],
) -> std::io::Result<()> {
    let reason = match status {
        200 => "OK",
        404 => "Not Found",
        500 => "Internal Server Error",
        _ => "Status",
    };
    stream.write_all(
        format!(
            "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        )
        .as_bytes(),
    )?;
    stream.write_all(body)?;
    stream.flush()?;
    Ok(())
}

/// Builds a client pointed at the mock server.
fn client(base: &str) -> MemoriesClient {
    MemoriesClient::new(&format!("{base}/apps/memories"), "TOK123").unwrap()
}

fn temp_dir(name: &str) -> std::path::PathBuf {
    // Test targets live under the workspace's target/: the same volume as
    // the build, always with room for it.  A tmpfs-backed /tmp can hold
    // less than the engine's 1 GiB low-space headroom, and the guard would
    // then (correctly) refuse every download.
    let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target");
    let dir = base.join(format!(
        "ncas-it-{}-{}",
        std::process::id(),
        name
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The sync target for a test: a native folder at `dir`.
fn native_fs(dir: &std::path::Path) -> Arc<dyn FileSystem> {
    Arc::new(NativeFs::new(dir).expect("target directory must exist"))
}

/// Waits until `cond` holds or the deadline passes.
async fn wait_until(mut cond: impl FnMut() -> bool, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if cond() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    cond()
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[tokio::test]
async fn happy_path_incremental_sync() {
    // Album: 2 days, 3 files. "done.jpg" already matches locally.
    let days = r#"[{"dayid":20240101,"count":2},{"dayid":20240102,"count":1}]"#;
    let photos = r#"[
        {"fileid":11,"basename":"done.jpg","size":5,"dayid":20240101,"mimetype":"image/jpeg"},
        {"fileid":12,"basename":"new-one.jpg","size":11,"dayid":20240101,"mimetype":"image/jpeg"},
        {"fileid":13,"basename":"we<ird>.jpg","size":7,"dayid":20240102,"mimetype":"image/jpeg"}
    ]"#;
    let mock = Mock::new(days, photos);
    let mut mock = mock;
    mock.files.insert(12, FileBehavior::Bytes(vec![0u8; 11]));
    mock.files.insert(13, FileBehavior::Bytes(vec![0u8; 7]));
    let (base, _server) = spawn_server(mock.clone());

    let target = temp_dir("happy");
    std::fs::write(target.join("done.jpg"), b"12345").unwrap();

    let engine = SyncEngine::new(client(&base), native_fs(&target));
    // The cancel sender must stay alive for the whole run (a dropped sender
    // reads as "cancel" to the worker).
    let (_cancel_tx, cancel_rx) = cancel_channel();
    let progress = Arc::new(SyncProgress::new());
    let outcome = engine
        .run(Arc::clone(&progress), cancel_rx)
        .await
        .expect("sync should not fail fatally");

    // Both mismatches downloaded; the matching file untouched.
    assert_eq!(outcome.downloaded_files, 2);
    assert_eq!(outcome.downloaded_bytes, 11 + 7);
    assert_eq!(outcome.error_count, 0);
    assert!(!outcome.cancelled);

    // Files on disk, with sanitized names.
    assert_eq!(std::fs::read(target.join("done.jpg")).unwrap(), b"12345");
    assert_eq!(
        std::fs::read(target.join("new-one.jpg")).unwrap(),
        vec![0u8; 11]
    );
    // "we<ird>.jpg" must be saved under a FAT32/NTFS/ext4-safe name.
    assert_eq!(std::fs::read(target.join("we_ird_.jpg")).unwrap(), vec![0u8; 7]);
    assert!(!target.join("we<ird>.jpg").exists());

    // Progress accounting: 3 files / 23 bytes total, all done.
    let snap = progress.snapshot();
    assert_eq!(snap.phase, Phase::Finished);
    assert_eq!(snap.total_files, 3);
    assert_eq!(snap.total_bytes, 23);
    assert_eq!(snap.done_files, 3);
    assert_eq!(snap.done_bytes, 23);
    assert!(snap.errors.is_empty());

    // The mock server saw correctly authorized requests.
    let requests = mock.requests.lock().unwrap().clone();
    assert!(requests
        .iter()
        .any(|r| r.target.starts_with("/apps/memories/api/days?")));
    assert!(requests.iter().any(|r| r.target.contains("nopreload=1")));
    assert!(requests.iter().any(|r| r.target.contains("token=TOK123")));
    assert!(requests.iter().any(|r| r.target.contains("albums=TOK123")));
    assert!(requests
        .iter()
        .any(|r| r.target.starts_with("/apps/memories/api/stream/12?")));
    assert!(requests
        .iter()
        .any(|r| r.target.starts_with("/apps/memories/api/stream/13?")));
    // The already-synced file was NOT downloaded.
    assert!(!requests.iter().any(|r| r.target.contains("stream/11")));
    // Every request must carry the API-request header: Nextcloud answers API
    // calls without it with 412 "CSRF check failed".
    assert!(!requests.is_empty());
    assert!(
        requests.iter().all(|r| r.ocs_api_request),
        "client must send OCS-APIRequest: true on every request"
    );

    // Second run: everything matches now -> nothing to download (incremental).
    let engine2 = SyncEngine::new(client(&base), native_fs(&target));
    let (_tx2, rx2) = cancel_channel();
    let progress2 = Arc::new(SyncProgress::new());
    let outcome2 = engine2.run(progress2, rx2).await.unwrap();
    assert_eq!(outcome2.downloaded_files, 0);
    assert_eq!(outcome2.downloaded_bytes, 0);

    std::fs::remove_dir_all(&target).ok();
}

#[tokio::test]
async fn size_mismatch_is_redownloaded() {
    let days = r#"[{"dayid":1,"count":1}]"#;
    let photos = r#"[{"fileid":21,"basename":"photo.jpg","size":10}]"#;
    let mut mock = Mock::new(days, photos);
    mock.files.insert(21, FileBehavior::Bytes(vec![8u8; 10]));
    let (base, _server) = spawn_server(mock);

    let target = temp_dir("mismatch");
    std::fs::write(target.join("photo.jpg"), b"stale!").unwrap(); // wrong size

    let engine = SyncEngine::new(client(&base), native_fs(&target));
    let (_tx, rx) = cancel_channel();
    let progress = Arc::new(SyncProgress::new());
    let outcome = engine.run(progress, rx).await.unwrap();

    assert_eq!(outcome.downloaded_files, 1);
    assert_eq!(std::fs::read(target.join("photo.jpg")).unwrap().len(), 10);
    std::fs::remove_dir_all(&target).ok();
}

#[tokio::test]
async fn download_errors_are_not_fatal() {
    let days = r#"[{"dayid":1,"count":3}]"#;
    let photos = r#"[
        {"fileid":31,"basename":"ok1.jpg","size":3},
        {"fileid":32,"basename":"broken.jpg","size":3},
        {"fileid":33,"basename":"ok2.jpg","size":3}
    ]"#;
    let mut mock = Mock::new(days, photos);
    mock.files.insert(31, FileBehavior::Bytes(vec![1u8; 3]));
    mock.files.insert(32, FileBehavior::Status(404)); // server-side error
    mock.files.insert(33, FileBehavior::Bytes(vec![2u8; 3]));
    let (base, _server) = spawn_server(mock.clone());

    let target = temp_dir("dl-errors");
    let engine = SyncEngine::new(client(&base), native_fs(&target));
    let (_tx, rx) = cancel_channel();
    let progress = Arc::new(SyncProgress::new());
    let outcome = engine.run(Arc::clone(&progress), rx).await.unwrap();

    // The two healthy files synced despite the failure …
    assert_eq!(outcome.downloaded_files, 2);
    assert_eq!(outcome.error_count, 1);
    assert!(target.join("ok1.jpg").exists());
    assert!(target.join("ok2.jpg").exists());
    assert!(!target.join("broken.jpg").exists());
    // … and the failure was logged, sync still "finished".
    let snap = progress.snapshot();
    assert_eq!(snap.phase, Phase::Finished);
    assert_eq!(snap.errors.len(), 1);
    assert!(snap.errors[0].contains("broken.jpg"));

    std::fs::remove_dir_all(&target).ok();
}

#[tokio::test]
async fn truncated_transfer_is_rejected() {
    let days = r#"[{"dayid":1,"count":1}]"#;
    let photos = r#"[{"fileid":41,"basename":"cut.jpg","size":100}]"#;
    let mut mock = Mock::new(days, photos);
    // Server claims 150 bytes but sends 40 and hangs up.
    mock.files.insert(41, FileBehavior::Truncated(vec![9u8; 40]));
    let (base, _server) = spawn_server(mock);

    let target = temp_dir("truncated");
    let engine = SyncEngine::new(client(&base), native_fs(&target));
    let (_tx, rx) = cancel_channel();
    let progress = Arc::new(SyncProgress::new());
    let outcome = engine.run(Arc::clone(&progress), rx).await.unwrap();

    assert_eq!(outcome.downloaded_files, 0);
    assert_eq!(outcome.error_count, 1);
    assert!(!target.join("cut.jpg").exists());
    // No leftover temp files.
    let leftovers: Vec<_> = std::fs::read_dir(&target)
        .unwrap()
        .filter_map(|e| e.ok())
        .collect();
    assert!(leftovers.is_empty(), "no partial files may remain");

    std::fs::remove_dir_all(&target).ok();
}

#[tokio::test]
async fn incomplete_body_fails_size_check() {
    // Server sends a well-formed but too-short body (declared size 10,
    // actual 4) — the engine must reject it rather than store a partial file.
    let days = r#"[{"dayid":1,"count":1}]"#;
    let photos = r#"[{"fileid":51,"basename":"short.jpg","size":10}]"#;
    let mut mock = Mock::new(days, photos);
    mock.files.insert(51, FileBehavior::Bytes(vec![7u8; 4]));
    let (base, _server) = spawn_server(mock);

    let target = temp_dir("short");
    let engine = SyncEngine::new(client(&base), native_fs(&target));
    let (_tx, rx) = cancel_channel();
    let progress = Arc::new(SyncProgress::new());
    let outcome = engine.run(Arc::clone(&progress), rx).await.unwrap();

    assert_eq!(outcome.downloaded_files, 0);
    assert_eq!(outcome.error_count, 1);
    assert!(!target.join("short.jpg").exists());

    std::fs::remove_dir_all(&target).ok();
}

#[tokio::test]
async fn listing_failure_is_fatal() {
    let days = r#"[{"dayid":1,"count":1}]"#;
    let mut mock = Mock::new(days, r#"[{"fileid":61,"basename":"a.jpg","size":1}]"#);
    mock.days = Some((500, "boom".into())); // listing fails
    let (base, _server) = spawn_server(mock);

    let target = temp_dir("fatal");
    let engine = SyncEngine::new(client(&base), native_fs(&target));
    let (_tx, rx) = cancel_channel();
    let progress = Arc::new(SyncProgress::new());
    let err = engine.run(Arc::clone(&progress), rx).await.unwrap_err();

    // Fatal: logged, phase Failed, nothing downloaded.
    assert!(err.to_string().contains("500"));
    let snap = progress.snapshot();
    assert_eq!(snap.phase, Phase::Failed);
    assert_eq!(snap.errors.len(), 1);
    assert!(snap.errors[0].contains("list"));

    std::fs::remove_dir_all(&target).ok();
}

#[tokio::test]
async fn photos_listing_failure_is_fatal() {
    let mut mock = Mock::new(r#"[{"dayid":1,"count":1}]"#, "[]");
    mock.day_photos = Some((404, "nope".into()));
    let (base, _server) = spawn_server(mock);

    let target = temp_dir("fatal2");
    let engine = SyncEngine::new(client(&base), native_fs(&target));
    let (_tx, rx) = cancel_channel();
    let progress = Arc::new(SyncProgress::new());
    let err = engine.run(Arc::clone(&progress), rx).await.unwrap_err();

    assert!(err.to_string().contains("404"));
    assert_eq!(progress.snapshot().phase, Phase::Failed);

    std::fs::remove_dir_all(&target).ok();
}

#[tokio::test]
async fn stalled_listing_times_out_is_fatal() {
    let mut mock = Mock::new("[]", "[]");
    mock.days_stall = true;
    let (base, _server) = spawn_server(mock);

    let target = temp_dir("stall-list");
    let mut c = client(&base);
    c = c.with_idle_timeout(Duration::from_millis(400));
    let engine = SyncEngine::new(c, native_fs(&target));
    let (_tx, rx) = cancel_channel();
    let progress = Arc::new(SyncProgress::new());

    let started = Instant::now();
    let err = engine.run(Arc::clone(&progress), rx).await.unwrap_err();
    let elapsed = started.elapsed();

    // Listing requests are fatal per spec; the idle timeout must fire.
    assert!(err.to_string().contains("timed out"), "got: {err}");
    assert!(elapsed < Duration::from_secs(10));
    let snap = progress.snapshot();
    assert_eq!(snap.phase, Phase::Failed);
    assert!(snap.errors.iter().any(|e| e.contains("timed out")));

    std::fs::remove_dir_all(&target).ok();
}

#[tokio::test]
async fn empty_album_finishes_immediately() {
    let mock = Mock::new("[]", "[]");
    let (base, _server) = spawn_server(mock);

    let target = temp_dir("empty");
    let engine = SyncEngine::new(client(&base), native_fs(&target));
    let (_tx, rx) = cancel_channel();
    let progress = Arc::new(SyncProgress::new());
    let outcome = engine.run(Arc::clone(&progress), rx).await.unwrap();

    assert_eq!(outcome.downloaded_files, 0);
    let snap = progress.snapshot();
    assert_eq!(snap.phase, Phase::Finished);
    assert_eq!(snap.total_files, 0);
    assert_eq!(snap.total_bytes, 0);

    std::fs::remove_dir_all(&target).ok();
}

#[tokio::test]
async fn stalled_download_times_out_and_moves_on() {
    let days = r#"[{"dayid":1,"count":2}]"#;
    let photos = r#"[
        {"fileid":71,"basename":"stall.jpg","size":100},
        {"fileid":72,"basename":"fine.jpg","size":3}
    ]"#;
    let mut mock = Mock::new(days, photos);
    mock.files.insert(71, FileBehavior::Stall);
    mock.files.insert(72, FileBehavior::Bytes(vec![1u8; 3]));
    let (base, _server) = spawn_server(mock);

    let target = temp_dir("stall");
    let mut c = client(&base);
    c = c.with_idle_timeout(Duration::from_millis(400));
    let engine = SyncEngine::new(c, native_fs(&target));
    let (_tx, rx) = cancel_channel();
    let progress = Arc::new(SyncProgress::new());

    let started = Instant::now();
    let outcome = engine.run(Arc::clone(&progress), rx).await.unwrap();
    let elapsed = started.elapsed();

    // The stalled download was abandoned after the idle timeout, the healthy
    // one still synced; the whole run did not hang.
    assert_eq!(outcome.downloaded_files, 1);
    assert_eq!(outcome.error_count, 1);
    assert!(elapsed < Duration::from_secs(10), "run should move on quickly");
    assert!(target.join("fine.jpg").exists());
    assert!(!target.join("stall.jpg").exists());
    let snap = progress.snapshot();
    assert!(snap.errors.iter().any(|e| e.contains("stall.jpg")));
    assert!(snap.errors.iter().any(|e| e.contains("timed out")));

    std::fs::remove_dir_all(&target).ok();
}

#[tokio::test]
async fn cancel_interrupts_downloads_and_cleans_up() {
    let days = r#"[{"dayid":1,"count":1}]"#;
    let photos = r#"[{"fileid":81,"basename":"slow.jpg","size":200}]"#;
    let mut mock = Mock::new(days, photos);
    // 200 bytes at one byte per 40 ms ≈ 8 s — plenty of time to cancel.
    mock.files.insert(81, FileBehavior::Slow(vec![5u8; 200]));
    let (base, _server) = spawn_server(mock);

    let target = temp_dir("cancel");
    let engine = SyncEngine::new(client(&base), native_fs(&target));
    let (cancel_tx, cancel_rx) = cancel_channel();
    let progress = Arc::new(SyncProgress::new());

    let engine = Arc::new(engine);
    let engine2 = Arc::clone(&engine);
    let progress2 = Arc::clone(&progress);
    let runner = tokio::spawn(async move { engine2.run(progress2, cancel_rx).await });

    // Wait until the partial download actually started …
    let part_appeared = wait_until(
        || {
            std::fs::read_dir(&target)
                .map(|mut d| {
                    d.any(|e| {
                        e.map(|e| {
                            e.file_name().to_string_lossy().ends_with(".part")
                        })
                        .unwrap_or(false)
                    })
                })
                .unwrap_or(false)
        },
        Duration::from_secs(5),
    )
    .await;
    assert!(part_appeared, "download should have started");

    // … then cancel, like closing the window would.
    cancel_tx.cancel();
    let outcome = runner.await.unwrap().unwrap();

    assert!(outcome.cancelled);
    assert_eq!(outcome.downloaded_files, 0);

    // No partial file left behind, no final file written.
    let leftovers: Vec<_> = std::fs::read_dir(&target)
        .unwrap()
        .filter_map(|e| e.ok())
        .collect();
    assert!(
        leftovers.is_empty(),
        "cancel must clean up, found: {:?}",
        leftovers
    );
    assert_eq!(progress.snapshot().phase, Phase::Cancelled);

    std::fs::remove_dir_all(&target).ok();
}

#[tokio::test]
async fn repeated_server_names_get_parenthesized_suffixes() {
    // docs/SPEC.md: an album listing two `A.mp4` must save them as `A.mp4` and
    // `A (1).mp4` — and a re-run must recognize both (incremental stability).
    let days = r#"[{"dayid":1,"count":2}]"#;
    let photos = r#"[
        {"fileid":91,"basename":"A.mp4","size":3},
        {"fileid":92,"basename":"A.mp4","size":4}
    ]"#;
    let mut mock = Mock::new(days, photos);
    mock.files.insert(91, FileBehavior::Bytes(vec![1u8; 3]));
    mock.files.insert(92, FileBehavior::Bytes(vec![2u8; 4]));
    let (base, _server) = spawn_server(mock);

    let target = temp_dir("repeat");
    let engine = SyncEngine::new(client(&base), native_fs(&target));
    let (_tx, rx) = cancel_channel();
    let progress = Arc::new(SyncProgress::new());
    let outcome = engine.run(progress, rx).await.unwrap();

    assert_eq!(outcome.downloaded_files, 2);
    assert_eq!(std::fs::read(target.join("A.mp4")).unwrap(), vec![1u8; 3]);
    assert_eq!(
        std::fs::read(target.join("A (1).mp4")).unwrap(),
        vec![2u8; 4]
    );

    // Second run: both names + sizes match locally → nothing to download.
    let engine2 = SyncEngine::new(client(&base), native_fs(&target));
    let (_tx2, rx2) = cancel_channel();
    let progress2 = Arc::new(SyncProgress::new());
    let outcome2 = engine2.run(progress2, rx2).await.unwrap();
    assert_eq!(outcome2.downloaded_files, 0);
    assert_eq!(outcome2.downloaded_bytes, 0);

    std::fs::remove_dir_all(&target).ok();
}

#[tokio::test]
async fn large_download_reports_live_inflight_progress() {
    // A slow trickle of bytes stands in for a large file: while it is being
    // downloaded the live (in-flight) counter must move, and must be back
    // to zero once the file completes.
    let days = r#"[{"dayid":1,"count":1}]"#;
    let photos = r#"[{"fileid":61,"basename":"big.mp4","size":40}]"#;
    let mut mock = Mock::new(days, photos);
    // 40 bytes, one per 20 ms → ~0.8 s of visible in-flight progress.
    mock.files.insert(61, FileBehavior::Slow(vec![3u8; 40]));
    let (base, _server) = spawn_server(mock);

    let target = temp_dir("inflight");
    let engine = SyncEngine::new(client(&base), native_fs(&target));
    let (_tx, rx) = cancel_channel();
    let progress = Arc::new(SyncProgress::new());

    let runner_progress = Arc::clone(&progress);
    let runner = tokio::spawn(async move { engine.run(runner_progress, rx).await });

    let saw_inflight =
        wait_until(|| progress.snapshot().inflight_bytes > 0, Duration::from_secs(5)).await;
    assert!(
        saw_inflight,
        "in-flight bytes should be visible while a large file downloads"
    );

    let outcome = runner.await.unwrap().unwrap();
    assert_eq!(outcome.downloaded_files, 1);

    let snap = progress.snapshot();
    assert_eq!(snap.inflight_bytes, 0, "in-flight counter must drain on completion");
    assert_eq!(snap.done_bytes, 40);
    assert_eq!(snap.phase, Phase::Finished);

    std::fs::remove_dir_all(&target).ok();
}

#[tokio::test]
async fn concurrent_downloads_all_land() {
    // 12 files, concurrency 4: everything must arrive.
    let mut names = Vec::new();
    for i in 0..12u32 {
        names.push(format!(
            r#"{{"fileid":{},"basename":"f{:02}.jpg","size":{}}}"#,
            100 + i,
            i,
            10 + i
        ));
    }
    let photos = format!("[{}]", names.join(","));
    let days = r#"[{"dayid":1,"count":12}]"#;
    let mut mock = Mock::new(days, &photos);
    for i in 0..12 {
        mock.files
            .insert(100 + i, FileBehavior::Bytes(vec![i as u8; (10 + i) as usize]));
    }
    let (base, _server) = spawn_server(mock);

    let target = temp_dir("concurrent");
    let engine = SyncEngine::new(client(&base), native_fs(&target));
    let (_tx, rx) = cancel_channel();
    let progress = Arc::new(SyncProgress::new());
    let outcome = engine.run(Arc::clone(&progress), rx).await.unwrap();

    assert_eq!(outcome.downloaded_files, 12);
    assert_eq!(outcome.error_count, 0);
    let snap = progress.snapshot();
    assert_eq!(snap.done_files, 12);
    let expected_bytes: u64 = (10..22).map(|s| s as u64).sum();
    assert_eq!(snap.done_bytes, expected_bytes);
    for i in 0..12 {
        assert!(target.join(format!("f{i:02}.jpg")).exists());
    }

    std::fs::remove_dir_all(&target).ok();
}

/// A listing request that never answers must not block cancellation: with
/// the sync hung in the Listing phase, signalling cancel has to end the run
/// promptly — the no-data timeout (30 s) must not be what unblocks it.
#[tokio::test]
async fn cancel_during_hung_listing_ends_the_run_promptly() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let addr = listener.local_addr().expect("addr");
    std::thread::spawn(move || {
        // Accept and hold every connection open without ever answering.
        for conn in listener.incoming() {
            match conn {
                Ok(stream) => std::mem::forget(stream),
                Err(_) => break,
            }
        }
    });

    let client = MemoriesClient::new(&format!("http://{addr}/apps/memories"), "TOK")
        .expect("client");
    let engine = SyncEngine::new(
        client,
        Arc::new(NativeFs::new(std::env::temp_dir()).expect("target")),
    );
    let progress = Arc::new(SyncProgress::new());
    let (tx, rx) = cancel_channel();

    let p = Arc::clone(&progress);
    let run = tokio::spawn(async move { engine.run(p, rx).await });
    // Let the listing request go out and hang, then cancel.
    tokio::time::sleep(Duration::from_millis(300)).await;
    let cancelled_at = Instant::now();
    tx.cancel();
    let outcome = run.await.expect("task").expect("run returns Ok");
    let elapsed = cancelled_at.elapsed();

    assert!(outcome.cancelled, "the run must report cancellation");
    assert_eq!(progress.phase(), Phase::Cancelled);
    assert!(
        elapsed < Duration::from_secs(5),
        "cancel took {elapsed:?}: the hung listing must be interrupted, not awaited"
    );
}

#[test]
fn remote_file_type_is_exported() {
    // Compile-time check that the public types used by tests exist.
    let _ = RemoteFile {
        fileid: 1,
        name: "x".into(),
        size: 0,
    };
}

/// A [`FileSystem`] whose free space can be pinned, to drive the engine's
/// low-space guard.
struct FullTarget {
    inner: Arc<dyn FileSystem>,
    free: Option<u64>,
}

impl FileSystem for FullTarget {
    fn describe(&self) -> String {
        self.inner.describe()
    }

    fn validate(&self) -> Result<(), String> {
        self.inner.validate()
    }

    fn list_files(&self) -> Result<HashMap<String, u64>, String> {
        self.inner.list_files()
    }

    fn create<'a>(&'a self, name: &'a str) -> nextcloud_album_sync::storage::CreateFuture<'a> {
        self.inner.create(name)
    }

    fn rename(&self, from: &str, to: &str) -> Result<(), String> {
        self.inner.rename(from, to)
    }

    fn remove(&self, name: &str) -> Result<(), String> {
        self.inner.remove(name)
    }

    fn free_space(&self) -> Option<u64> {
        self.free
    }
}

#[tokio::test]
async fn low_space_aborts_before_any_download() {
    // Two-file album onto a target volume with (almost) no free space.
    let days = r#"[{"dayid":20240101,"count":2}]"#;
    let photos = r#"[
        {"fileid":11,"basename":"a.jpg","size":11,"dayid":20240101,"mimetype":"image/jpeg"},
        {"fileid":12,"basename":"b.jpg","size":7,"dayid":20240101,"mimetype":"image/jpeg"}
    ]"#;
    let mut mock = Mock::new(days, photos);
    mock.files.insert(11, FileBehavior::Bytes(vec![0u8; 11]));
    mock.files.insert(12, FileBehavior::Bytes(vec![0u8; 7]));
    let (base, _server) = spawn_server(mock.clone());

    let target = temp_dir("low-space");
    let engine = SyncEngine::new(
        client(&base),
        Arc::new(FullTarget {
            inner: native_fs(&target),
            free: Some(1024),
        }),
    );
    let (_cancel_tx, cancel_rx) = cancel_channel();
    let progress = Arc::new(SyncProgress::new());
    let outcome = engine
        .run(Arc::clone(&progress), cancel_rx)
        .await
        .expect("sync should not fail fatally");

    // The guard trips on the first file: nothing downloads and the second
    // file is not even attempted.
    assert_eq!(outcome.downloaded_files, 0);
    assert_eq!(outcome.downloaded_bytes, 0);
    let snap = progress.snapshot();
    assert_eq!(snap.phase, Phase::Failed);
    assert!(
        snap.errors.iter().any(|e| e == "Low on disk space"),
        "the trip must be logged verbatim, got: {:?}",
        snap.errors
    );

    // Nothing was written and no stream was ever requested.
    assert!(std::fs::read_dir(&target).unwrap().next().is_none());
    let requests = mock.requests.lock().unwrap().clone();
    assert!(
        !requests.iter().any(|r| r.target.contains("api/stream/")),
        "no download may start once the guard trips"
    );
}
