# Nextcloud Album Sync

A self-contained application (Windows / Linux / macOS) that performs **one-way
incremental synchronization** of a [Nextcloud Memories](https://memories.gallery/)
album — shared to you as a public hyperlink — from the remote server to a
folder on your computer.

![sync screen](docs/screenshot.png)

## Why?

Many of us Nextcloud Memories users share albums with friends and family, so
they can take part in our lives even at a distance.

However, if they want to store copies of photos and videos, there's no
efficient way to download the whole album **incrementally**. They have a choice
between downloading a giant Zip file once, or tediously downloading photos
individually.

Furthermore, when you — the Memories user — add old photos to an album shared
with them, these photos aren't added to the end of the album; rather, they
are often added to the album timeline at the time they were taken.  This means
that friends and family who want an up-to-date copy of all photos have to
remember which photos they've downloaded so they can deduce which ones they
haven't... or re-download the entire album all over again.

This app solves that problem.  You can just give a copy of this app to them,
ask them to run it, paste an album link, then select the folder where they
want the photos and videos to be downloaded to.

## How it works

After downloading the app (from the [Releases page](https://github.com/Rudd-O/nextcloud-album-sync/releases) — see *Downloading and running* below), you can run the app.
A window pops up.  You can then:

1. **Paste** the Memories album share link
   (`https://<server>/apps/memories/a/<token>`).
2. **Select** the target folder for synchronization.
3. Press **Synchronize**.

The app then:

* lists every file of the album (name + size) through the Memories public
  album API,
* lists the files already present in the target folder (name + size),
* downloads — from byte 0, no resume — every album file whose name or size
  does not match the local copy, and saves it under the remote file name,
* shows live progress (files synced / total, bytes present / total album
  bytes, files remaining) in a progress bar,
* logs every non-fatal error (a failed single download never interrupts the
  rest of the sync) into a text box that only appears when an error occurred,
* finishes with the progress bar at 100% and a clear *Download finished*
  indication (the animation stops).

Fatal errors (album listing, target-folder inspection) stop the sync and are
logged the same way.

Additional guarantees:

* **Safe file names** — remote names are sanitized to be valid on FAT32 /
  NTFS / ext4 (forbidden characters replaced, trailing dots/spaces removed,
  reserved Windows device names prefixed, 255-byte limit). Repeated or
  colliding names get unique ` (1)`, ` (2)`, … suffixes before the
  extension (`A.mp4`, `A (1).mp4`, …), assigned deterministically so
  re-runs stay incremental.
* **Network timeouts** — if no data arrives for 30 s during a listing or a
  download, that request is abandoned and the app moves on.
* **Live progress on large files** — the bar tracks bytes received by
  in-flight downloads (done + in-flight), not just completed files, so a
  1 GB video shows continuous motion instead of a frozen bar; the UI
  repaints at ~7 Hz while syncing and shows a smoothed transfer rate
  (2 s exponential moving average) and an ETA (remaining bytes ÷ current
  rate) inside the bar, e.g. `34% · 78.4 MiB/s · ETA 4m10s`.
* **Clean shutdown** — closing the window interrupts all in-flight downloads
  immediately (partial `.part` temp files are removed; completed files are
  renamed atomically, so no half-written files are ever left behind) and the
  process exits.
* **Incremental** — re-running the sync only fetches files that are missing
  or whose size changed.

## Downloading and running

Prebuilt binaries for both platforms are attached to every
[Release](https://github.com/Rudd-O/nextcloud-album-sync/releases):

* `nextcloud-album-sync-<version>-linux-x86_64` — Linux x64
* `nextcloud-album-sync-<version>-windows-x86_64.exe` — Windows x64
* `nextcloud-album-sync-<version>-macos-arm64` — macOS, Apple Silicon (M-series)
* `nextcloud-album-sync-<version>-macos-x86_64` — macOS, Intel

There is **no installer** — the app is a single portable binary you can
run directly: download the asset for your platform and run it.

**Windows x64:** download the `.exe` and double-click it. It is
self-contained (TLS via the Windows schannel API, OpenGL loaded at
runtime); the only prerequisite is a graphics driver. The binary is not
code-signed, so SmartScreen may show a warning — choose *More info* →
*Run anyway*.

**Linux x64:** download the binary, make it executable and run it:

```sh
chmod +x nextcloud-album-sync-*-linux-x86_64
./nextcloud-album-sync-*-linux-x86_64
```

The Linux binary is dynamically linked against the system OpenSSL and
glibc (built on Ubuntu 24.04 / glibc 2.39), so any recent mainstream
distribution works; it runs under both X11 and Wayland.

**macOS (Apple Silicon or Intel):** download the binary for your Mac
(`-macos-arm64` on any Apple-Silicon Mac, `-macos-x86_64` on Intel), make
it executable and run it:

```sh
chmod +x nextcloud-album-sync-*-macos-arm64   # or -macos-x86_64 on Intel
./nextcloud-album-sync-*-macos-arm64
```

The first time you run it, macOS will refuse to open it ("it is from an
unidentified developer"). That is Apple's gatekeeper nagware reacting to
the missing signature, not a malware detection. To open it anyway:

* **Finder:** Control-click (right-click) the binary → **Open** → **Open**
  in the dialog. On recent macOS versions that may not be enough: then go
  to **System Settings → Privacy & Security**, scroll down and click
  **Open Anyway**.
* **Terminal:** `xattr -dr com.apple.quarantine <the-binary>` strips the
  quarantine flag and the next launch just works. (Binaries downloaded
  with `curl`/`wget` never get the flag, so they run without any of this.)

**Why unsigned?** Signing and notarizing would require an Apple Developer
Program membership ($99/year) and submitting your identity to Apple. The
author will not pay that, or dox himself, for the privilege of a Dock icon
and bypassing Apple's nagware — so the binaries ship unsigned and
un-notarized, deliberately. There is no `.app` bundle and no icon; it is a
plain executable.

Either way the app opens a single window — the share-link and target-folder
steps are described under *Using it* below.

## Building

### Linux x64 (native)

```sh
cargo build --release
# -> target/release/nextcloud-album-sync
```

Requires a C toolchain and OpenSSL development headers (for TLS):
`openssl-devel` (Fedora) / `libssl-dev` (Debian/Ubuntu).

### Windows x64 (cross-compiled from Linux)

```sh
./scripts/build-windows.sh            # or: cargo build --release --target x86_64-pc-windows-gnu
# -> target/x86_64-pc-windows-gnu/release/nextcloud-album-sync.exe
```

Prerequisites (one-time):

```sh
rustup target add x86_64-pc-windows-gnu
# Fedora: sudo dnf install mingw64-gcc   (Debian: apt install mingw-w64)
```

The `.exe` is a self-contained native Windows binary (TLS via the Windows
schannel API, OpenGL loaded at runtime — no additional runtime installs
needed beyond a graphics driver).

### Windows x64 (native build on Windows)

You can also build the app *on* Windows without any Linux involvement.
Unlike the Linux build, **no OpenSSL and no C compiler for TLS are needed**:
TLS resolves to `native-tls → schannel` (pure-Rust bindings to the Windows
API), and nothing in the dependency tree compiles C. You only need a linker
for whichever Rust host target you use.

**Option 1 — MSVC toolchain (the rustup default, recommended)**

1. Install Rust: run `rustup-init.exe` from <https://rustup.rs>, or
   `winget install Rustlang.Rustup`. The default host triple is
   `x86_64-pc-windows-msvc`.
2. Install the linker and Windows SDK — Visual Studio 2022 *Build Tools*
   with the *Desktop development with C++* workload (brings MSVC v143 +
   Windows SDK); a full Visual Studio Community install with the same
   workload works too:

   ```powershell
   winget install Microsoft.VisualStudio.2022.BuildTools --override "--quiet --wait --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
   ```

3. Open a **new** terminal (so PATH picks up rustup) and build:

   ```powershell
   cargo build --release
   # -> target\release\nextcloud-album-sync.exe
   cargo test   # optional
   ```

**Option 2 — GNU toolchain (no Visual Studio at all)**

1. Install rustup as above, then switch to the GNU host triple:

   ```powershell
   rustup toolchain install stable-x86_64-pc-windows-gnu
   rustup default stable-x86_64-pc-windows-gnu
   ```

2. Provide a mingw-w64 GCC and put its `bin` directory on `PATH`, e.g. via
   MSYS2 (`pacman -S mingw-w64-x86_64-gcc`) or the winlibs MinGW-w64
   distribution.
3. Build:

   ```powershell
   cargo build --release
   # -> target\x86_64-pc-windows-gnu\release\nextcloud-album-sync.exe
   ```

Notes:

* Both options produce the same GUI-subsystem executable; OpenGL is loaded
  at runtime, so no GPU SDK is required.
* These native builds and the Linux cross-compiled binary (previous
  section) are interchangeable.
* `cargo test` on Windows runs the full suite, including the integration
  tests against the local mock Nextcloud server.

### Tests

```sh
cargo test
```

The test suite covers filename sanitization, share-link parsing, the
incremental diff/plan logic, and full end-to-end sync runs (happy path,
mismatches, download errors, fatal listing errors, timeouts, truncated
transfers, cancellation, concurrency) against a mock Nextcloud server.

## Using it

1. In Nextcloud Memories, open the album → *Share* → enable the public link
   and **copy the link** (it looks like
   `https://cloud.example.com/apps/memories/a/AbCdEf123`).
2. Start the app, paste the link, pick a target folder, press *Synchronize*.

Notes:

* Only Memories **album** share links are supported
  (`.../apps/memories/a/<token>`), including Nextcloud installs under a
  sub-directory (`.../index.php/apps/memories/a/<token>`). Files-app public
  link shares (`/s/<token>`) are rejected with a hint.
* Files are matched by **name + size**; a local file that matches both is
  never re-downloaded.
* The share link must stay valid (not expired / password-protected links are
  not supported).

## Architecture

```
src/
  main.rs            entry point; runs the window, handles close-during-sync
  ui.rs              the single sync screen (egui)
  lib.rs             library core (unit-testable without a display)
  memories/
    link.rs          share-link parsing
    client.rs        Memories public album API client (list + stream)
  sync/
    cancel.rs        watch-channel cancellation (interrupts stalled downloads)
    engine.rs        sync orchestration, temp-file guards, atomic saves
    plan.rs          incremental diff (name+size) & deterministic name mapping
    progress.rs      atomic progress state shared with the UI thread
  sanitize.rs        FAT32/NTFS/ext4-safe file names
  local.rs           local folder scanning
tests/
  integration.rs     end-to-end tests against a mock Memories server
```

The sync runs on a dedicated worker thread with its own tokio runtime; the UI
thread only polls atomic progress state, so the window stays responsive.
Downloads run 4-at-a-time; each enforces a 30 s no-data idle timeout and can
be cancelled mid-stream.

## License

GNU General Public License version 3, or any later version — see
[LICENSE](LICENSE).
