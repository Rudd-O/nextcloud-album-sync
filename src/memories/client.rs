//! HTTP client for the Memories public album API (see [`super`] for details).

use std::fmt;
use std::time::Duration;

use futures::StreamExt;
use serde::de::DeserializeOwned;

use super::RemoteFile;

/// Default time to wait for *any* data on a request before giving up.
///
/// The spec asks for reasonable per-request timeouts: if no data is seen for
/// this long during a listing or download, the request is abandoned and the
/// app moves on.
pub const DEFAULT_IDLE_TIMEOUT: Duration = Duration::from_secs(30);

/// Time to wait for a connection to be established.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);

/// How many day IDs are requested per `/api/days/<ids>` call.
const DAY_BATCH_SIZE: usize = 20;

/// Errors that can happen while talking to the Memories API.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MemoriesError {
    /// The server answered with a non-success HTTP status.
    Http { status: u16, url: String },
    /// Network-level failure (DNS, TLS, connection reset, ...).
    Network(String),
    /// The response body could not be parsed.
    Json(String),
    /// No data arrived within the idle timeout.
    Timeout { secs: u64 },
    /// The operation was cancelled by the user (closing the app).
    Cancelled,
}

impl fmt::Display for MemoriesError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MemoriesError::Http { status, url } if *status == 412 => write!(
                f,
                "server returned HTTP 412 (CSRF check failed) for {url} — \
                 the request was not accepted as an API call"
            ),
            MemoriesError::Http { status, url } => {
                write!(f, "server returned HTTP {status} for {url}")
            }
            MemoriesError::Network(msg) => write!(f, "network error: {msg}"),
            MemoriesError::Json(msg) => write!(f, "unexpected server response: {msg}"),
            MemoriesError::Timeout { secs } => {
                write!(f, "timed out after {secs}s without receiving data")
            }
            MemoriesError::Cancelled => write!(f, "cancelled"),
        }
    }
}

impl std::error::Error for MemoriesError {}

/// Client for one shared album.
#[derive(Clone)]
pub struct MemoriesClient {
    http: reqwest::Client,
    base_url: String,
    token: String,
    idle_timeout: Duration,
}

/// Android-only TLS wiring (compiled out on every other target):
///
/// * installs `ring` as the process-wide rustls crypto provider — reqwest
///   is built `rustls-no-provider` on Android;
/// * the roots are loaded from the Android *system* CA store (see
///   [`android_system_roots`]).
#[cfg(target_os = "android")]
fn android_tls_init() {
    use std::sync::Once;
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        // ring lacks the post-quantum KEMs (hence the deprecation) but
        // cross-compiles cleanly with the NDK; aws-lc-rs — the
        // post-quantum-capable provider — would need CMake. Already
        // installed → Err, which is fine: one provider per process.
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();
    });
}

/// The Android system CA bundle as a reqwest `Certificate`.
///
/// Reads the PEM files the system keeps under `/system/etc/security/cacerts`
/// and the Conscrypt APEX. The JVM-based rustls-platform-verifier that
/// reqwest would otherwise use cannot run in a pure-Rust NativeActivity app
/// (it needs a Kotlin component compiled into the APK, and aborts the
/// process when it is missing); user-installed CA certificates are not
/// visible to a pure-Rust app either — a self-signed-certs Nextcloud needs
/// the desktop build, or a future custom-roots option.
#[cfg(target_os = "android")]
fn android_system_roots() -> Result<Vec<reqwest::tls::Certificate>, MemoriesError> {
    // On modern Android /system/etc/security/cacerts points at the
    // Conscrypt APEX; try both and use the first that yields certificates.
    const DIRS: [&str; 2] = [
        "/system/etc/security/cacerts",
        "/apex/com.android.conscrypt/cacerts",
    ];
    for dir in DIRS {
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        let mut bundle = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            // System CAs are PEM files named <hash>.<n>.
            if path.extension().and_then(|e| e.to_str()) != Some("0") {
                continue;
            }
            if let Ok(pem) = std::fs::read(&path) {
                bundle.extend_from_slice(&pem);
            }
        }
        if bundle.is_empty() {
            continue;
        }
        // from_pem_bundle yields one Certificate per PEM block.
        return reqwest::tls::Certificate::from_pem_bundle(&bundle)
            .map_err(|e| MemoriesError::Network(format!("bad system CA bundle: {e}")));
    }
    Err(MemoriesError::Network(
        "no system CA certificates found on this Android device".to_string(),
    ))
}

impl MemoriesClient {
    /// Builds a client for the Memories app at `base_url`
    /// (e.g. `https://cloud.example.com/apps/memories`), authenticating
    /// public-share requests with `token`.
    pub fn new(base_url: &str, token: &str) -> Result<Self, MemoriesError> {
        #[cfg(target_os = "android")]
        android_tls_init();
        let mut headers = reqwest::header::HeaderMap::new();
        headers.insert(
            reqwest::header::HeaderName::from_static("ocs-apirequest"),
            reqwest::header::HeaderValue::from_static("true"),
        );
        let builder = reqwest::Client::builder()
            .user_agent(concat!("nextcloud-album-sync/", env!("CARGO_PKG_VERSION")))
            // Nextcloud's security middleware rejects API calls that do not
            // identify themselves as API requests with *412 CSRF check
            // failed* (browsers get away without it by sending the session
            // `requesttoken`; headless clients must send this header instead
            // — the Memories e2e suite does the same).
            .default_headers(headers)
            .connect_timeout(CONNECT_TIMEOUT);
        // Supplying explicit roots also bypasses reqwest's JVM-dependent
        // platform verifier on Android (see Cargo.toml).
        #[cfg(target_os = "android")]
        let builder = builder.tls_certs_only(android_system_roots()?);
        let http = builder
            .build()
            .map_err(|e| MemoriesError::Network(e.to_string()))?;
        Ok(Self {
            http,
            base_url: base_url.trim_end_matches('/').to_string(),
            token: token.to_string(),
            idle_timeout: DEFAULT_IDLE_TIMEOUT,
        })
    }

    /// Overrides the no-data idle timeout (used by tests and tuning).
    pub fn with_idle_timeout(mut self, d: Duration) -> Self {
        self.idle_timeout = d;
        self
    }

    /// Query parameters that authorize a public album-share request.
    fn share_params(&self) -> Vec<(String, String)> {
        vec![
            ("token".into(), self.token.clone()),
            ("albums".into(), self.token.clone()),
        ]
    }

    fn url(&self, path: &str) -> String {
        format!("{base}/{path}", base = self.base_url)
    }

    /// GETs `path` and decodes the JSON response, failing on non-2xx.
    ///
    /// The request is subject to the no-data idle timeout both while waiting
    /// for the response head and between body chunks (per spec: listing
    /// requests must time out when no data is seen).
    async fn get_json<T: DeserializeOwned>(&self, path: &str) -> Result<T, MemoriesError> {
        let url = self.url(path);
        let resp = tokio::time::timeout(
            self.idle_timeout,
            self.http.get(&url).query(&self.share_params()).send(),
        )
        .await
        .map_err(|_| MemoriesError::Timeout {
            secs: self.idle_timeout.as_secs(),
        })?
        .map_err(|e| MemoriesError::Network(e.to_string()))?;

        let status = resp.status();
        if !status.is_success() {
            return Err(MemoriesError::Http {
                status: status.as_u16(),
                url,
            });
        }

        // Read the body chunk by chunk with a per-chunk idle timeout.
        let mut stream = resp.bytes_stream();
        let mut body: Vec<u8> = Vec::new();
        loop {
            match tokio::time::timeout(self.idle_timeout, stream.next()).await {
                Err(_) => {
                    return Err(MemoriesError::Timeout {
                        secs: self.idle_timeout.as_secs(),
                    })
                }
                Ok(Some(Ok(chunk))) => body.extend_from_slice(&chunk),
                Ok(Some(Err(e))) => return Err(MemoriesError::Network(e.to_string())),
                Ok(None) => break,
            }
        }

        serde_json::from_slice(&body).map_err(|e| MemoriesError::Json(format!("{e} in {url}")))
    }

    /// Lists every file of the shared album (name + size).
    ///
    /// Listing failures are fatal for a sync run: they are returned as
    /// `Err` and the caller must abort the whole sync.
    pub async fn list_album(&self) -> Result<Vec<RemoteFile>, MemoriesError> {
        // 1. All days that contain album photos.
        #[derive(serde::Deserialize)]
        struct DayRow {
            dayid: FlexU64,
            #[serde(default)]
            #[allow(dead_code)]
            count: FlexU64,
        }

        let days: Vec<DayRow> = self.get_json("api/days?nopreload=1").await?;

        let mut dayids: Vec<u64> = days.into_iter().map(|d| d.dayid.0).collect();
        dayids.sort_unstable();
        dayids.dedup();

        // 2. Photos per day (batched: `/api/days/<id1>,<id2>,...`).
        let mut files = Vec::new();
        for chunk in dayids.chunks(DAY_BATCH_SIZE) {
            let ids = chunk
                .iter()
                .map(|id| id.to_string())
                .collect::<Vec<_>>()
                .join(",");
            let photos: Vec<PhotoRow> = self.get_json(&format!("api/days/{ids}")).await?;
            for photo in photos {
                // A photo without a name is useless for syncing; skip it
                // rather than failing the whole listing.
                let Some(name) = photo.basename else {
                    continue;
                };
                files.push(RemoteFile {
                    fileid: photo.fileid.0,
                    name,
                    size: photo.size.map(|s| s.0).unwrap_or(0),
                });
            }
        }

        // Defensive: the same file ID must only appear once.
        files.sort_by_key(|f| f.fileid);
        files.dedup_by_key(|f| f.fileid);
        Ok(files)
    }

    /// Streams the original bytes of `file` into `out`.
    ///
    /// * Enforces the no-data idle timeout (if no chunk arrives within
    ///   `idle_timeout`, the download is abandoned).
    /// * Resolves immediately when `cancel` is signalled — even if the
    ///   connection has stalled.
    /// * Calls `on_bytes` after every chunk that was successfully written,
    ///   so callers can report live (in-flight) progress.
    ///
    /// Returns the number of bytes written. The download always starts at
    /// byte 0 (no resume, per spec).
    pub async fn download_to<W>(
        &self,
        file: &RemoteFile,
        out: &mut W,
        cancel: &crate::sync::cancel::CancelReceiver,
        on_bytes: impl FnMut(u64),
    ) -> Result<u64, MemoriesError>
    where
        W: tokio::io::AsyncWrite + Unpin,
    {
        if cancel.is_cancelled() {
            return Err(MemoriesError::Cancelled);
        }
        tokio::select! {
            biased;
            _ = cancel.cancelled() => Err(MemoriesError::Cancelled),
            r = self.download_stream(file, out, cancel, on_bytes) => r,
        }
    }

    async fn download_stream<W>(
        &self,
        file: &RemoteFile,
        out: &mut W,
        cancel: &crate::sync::cancel::CancelReceiver,
        mut on_bytes: impl FnMut(u64),
    ) -> Result<u64, MemoriesError>
    where
        W: tokio::io::AsyncWrite + Unpin,
    {
        let url = self.url(&format!("api/stream/{}", file.fileid));
        let resp = tokio::time::timeout(
            self.idle_timeout,
            self.http.get(&url).query(&self.share_params()).send(),
        )
        .await
        .map_err(|_| MemoriesError::Timeout {
            secs: self.idle_timeout.as_secs(),
        })?
        .map_err(|e| MemoriesError::Network(e.to_string()))?;

        if !resp.status().is_success() {
            return Err(MemoriesError::Http {
                status: resp.status().as_u16(),
                url,
            });
        }

        let mut stream = resp.bytes_stream();
        let mut written: u64 = 0;
        loop {
            if cancel.is_cancelled() {
                return Err(MemoriesError::Cancelled);
            }
            // Per-read idle timeout: if no chunk arrives within `idle_timeout`,
            // abandon this download.
            match tokio::time::timeout(self.idle_timeout, stream.next()).await {
                Err(_elapsed) => {
                    return Err(MemoriesError::Timeout {
                        secs: self.idle_timeout.as_secs(),
                    })
                }
                Ok(Some(Ok(chunk))) => {
                    use tokio::io::AsyncWriteExt;
                    out.write_all(&chunk)
                        .await
                        .map_err(|e| MemoriesError::Network(format!("write failed: {e}")))?;
                    written += chunk.len() as u64;
                    on_bytes(chunk.len() as u64);
                }
                Ok(Some(Err(e))) => return Err(MemoriesError::Network(e.to_string())),
                Ok(None) => break,
            }
        }
        Ok(written)
    }
}

/// Wrapper that accepts both JSON numbers and JSON strings for integer-ish
/// fields (some PHP/Nextcloud configurations serialize large integers as
/// strings).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct FlexU64(u64);

impl<'de> serde::Deserialize<'de> for FlexU64 {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl serde::de::Visitor<'_> for V {
            type Value = FlexU64;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("an integer (or numeric string)")
            }
            fn visit_u64<E: serde::de::Error>(self, v: u64) -> Result<FlexU64, E> {
                Ok(FlexU64(v))
            }
            fn visit_i64<E: serde::de::Error>(self, v: i64) -> Result<FlexU64, E> {
                u64::try_from(v).map(FlexU64).map_err(serde::de::Error::custom)
            }
            fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<FlexU64, E> {
                v.trim().parse::<u64>().map(FlexU64).map_err(serde::de::Error::custom)
            }
        }
        d.deserialize_any(V)
    }
}

/// One entry of the `/api/days/<id>` response.
#[derive(serde::Deserialize)]
struct PhotoRow {
    fileid: FlexU64,
    basename: Option<String>,
    /// `null`/absent when the server could not determine the size; such
    /// files are always (re-)downloaded.
    size: Option<FlexU64>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flex_u64_accepts_numbers_and_strings() {
        #[derive(serde::Deserialize)]
        struct U {
            a: FlexU64,
            b: FlexU64,
            c: Option<FlexU64>,
        }
        let v: U = serde_json::from_str(r#"{"a": 12, "b": "34", "c": null}"#).unwrap();
        assert_eq!(v.a.0, 12);
        assert_eq!(v.b.0, 34);
        assert_eq!(v.c, None);
    }

    #[test]
    fn client_builds_share_urls() {
        let c = MemoriesClient::new("https://host.tld/apps/memories/", "TOK").unwrap();
        assert_eq!(c.url("api/days"), "https://host.tld/apps/memories/api/days");
        let p = c.share_params();
        assert_eq!(p, vec![("token".to_string(), "TOK".into()), ("albums".to_string(), "TOK".into())]);
    }
}
