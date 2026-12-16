# Developer documentation

Building, testing and packaging this app — for developers and maintainers.
User-facing documentation lives in `README.md`; the application specification
lives in `SPEC.md`; repository lore and procedures live in `AGENTS.md`.

## Building from source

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
   cargo test   # optional: the full suite, including the mock-server tests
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

### macOS (native, on a Mac)

Cross-compiling *to* macOS from Linux requires the Apple SDK, so macOS
binaries are built natively (the release pipeline does this on a macOS CI
runner). On a Mac with the Xcode command-line tools (`xcode-select
--install`) and rustup:

```sh
cargo build --release
# -> target/release/nextcloud-album-sync
```

TLS resolves to `native-tls → security-framework` (no OpenSSL needed); the
binary ships unsigned — see README → *Downloading and running* for the
Gatekeeper notes.

### Android (arm64 APK)

One-time toolchain setup — installs the Android SDK + NDK into the
project-local, gitignored `.android-sdk/` directory (no root required;
~3 GB of downloads):

```sh
./scripts/setup-android.sh
```

Requirements: `curl`, `unzip`, a JDK (`java`/`keytool`), Rust.

Build the APK:

```sh
./scripts/build-android.sh
# -> dist/nextcloud-album-sync-<version>-android-arm64.apk
```

What the script does:

1. `cargo build --release --target aarch64-linux-android --lib` — the lib's
   cdylib (`libnextcloud_album_sync.so`) exporting `android_main` (bin
   targets cannot be cdylibs; that is why the egui front end lives in the
   library crate — see *Code structure* below),
2. `aapt2 link` of `android/AndroidManifest.xml` (the min/target SDK levels
   and the version come from the script / `Cargo.toml`),
3. a minimal `classes.dex` — `d8` over an empty stub class generated
   byte-for-byte by the script (Android's package scanner rejects APKs
   with no code at all — "code is missing"; `NativeActivity` is a
   framework class, so the dex only needs to exist),
4. the native lib into `lib/arm64-v8a/` and the stored (uncompressed)
   `classes.dex` at the APK root, then `zipalign` + `apksigner`.

Signing: unless `ANDROID_KEYSTORE` (+ `ANDROID_KEYSTORE_PASS`) points at a
keystore, a self-signed key is generated once under
`~/.local/share/nextcloud-album-sync/android-release.keystore` and reused
(its password is the well-known debug password — it is *not* a secret; the
APK is sideloaded, not store-distributed). APKs signed with different keys
are not upgrade-compatible for users; for a stable distribution key, set
the env vars (e.g. from CI secrets).

Android-specific code matters:

* eframe features for the Android target: `glow`, `default_fonts`,
  `android-native-activity` — no `accesskit` (eframe refuses to compile it
  together with the native-activity backend), no `clipboard`/`links` (no OS
  integration through this backend; egui simulates the clipboard).
* Entry point: `android_main` in `src/ui.rs`; the manifest's
  `android.app.NativeActivity` loads the cdylib named by
  `android.app.lib_name`.
* TLS: `reqwest` is built `rustls-no-provider`, with a direct `rustls` dep
  providing the `ring` crypto provider (installed as the process default in
  `MemoriesClient::new`). Roots are read from the Android *system* CA store
  (`/system/etc/security/cacerts` and the Conscrypt APEX) and passed via
  `tls_certs_only` — supplying explicit roots also bypasses reqwest's
  JVM-dependent `rustls-platform-verifier`, which aborts the process in a
  pure-Rust app. User-installed CA certificates are not visible to a
  pure-Rust app: a self-signed-certs Nextcloud needs the desktop build (or
  a future custom-roots option).
* Storage: `MANAGE_EXTERNAL_STORAGE` ("All files access") — declared in the
  manifest; the user grants it in Settings (a pure-Rust app cannot raise
  the grant dialog). Once granted, `std::fs` works as on desktop. The
  Storage Access Framework port is future work.
* Folder picker: none on Android yet (`rfd` is desktop-only) — the target
  folder is typed as a full path.

Known limitations (v1):

* arm64-v8a only (no armv7/x86_64).
* The sync runs while the app is in the foreground; Android may kill
  backgrounded apps (no foreground service yet).
* Force-killing the app can leave `.part` temp files behind (the clean
  shutdown path runs when the activity is destroyed gracefully).

## Tests

```sh
cargo test
```

The test suite covers filename sanitization, share-link parsing, the
incremental diff/plan logic, and full end-to-end sync runs (happy path,
mismatches, download errors, fatal listing errors, timeouts, truncated
transfers, cancellation, concurrency) against a mock Nextcloud server.

The Android target is not covered by `cargo test` (no device or emulator in
the loop): `./scripts/build-android.sh` is the local compile check, and the
release pipeline builds the APK on every tag.

## Code structure

```
src/
  lib.rs             library core + the `ui` module declaration
  ui.rs              the single sync screen (egui) + the app entry points
                     (`run_app`; `android_main` for the Android cdylib)
  main.rs            thin desktop entry point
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
android/
  AndroidManifest.xml  sideloaded-APK manifest (NativeActivity + permissions)
scripts/
  build-windows.sh   Windows x64 cross-build from Linux
  build-android.sh   Android APK build (cargo + aapt2 + zipalign + apksigner)
  setup-android.sh   one-time SDK+NDK install into .android-sdk/
```

Why the front end lives in the library crate: the Android build packages the
lib's cdylib (bin targets cannot have `crate-type` set), and `android_main`
must be exported from it. The core modules (`memories`, `sync`, `sanitize`,
`local`) remain UI-free and testable without a display. The lib's
`crate-type = ["cdylib", "lib"]` means desktop builds produce one extra
(unused) `.so` alongside the executable.

The sync runs on a dedicated worker thread with its own tokio runtime; the UI
thread only polls atomic progress state, so the window stays responsive.
Downloads run 4-at-a-time; each enforces a 30 s no-data idle timeout and can
be cancelled mid-stream.