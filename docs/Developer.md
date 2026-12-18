# Developer documentation

Paths in this document are relative to the repository root.

Building, testing and packaging this app — for developers and maintainers.
User-facing documentation lives in `README.md`; the application specification
lives in `docs/SPEC.md`; repository lore and procedures live in `AGENTS.md`.

## Building from source

### Linux x64 (native)

```sh
cargo build --release
# -> target/release/nextcloud-album-sync
```

Requires a C toolchain and OpenSSL development headers (for TLS):
`openssl-devel` (Fedora) / `libssl-dev` (Debian/Ubuntu), plus the GTK4
development packages for the Linux edition's GTK4 front-end (`gtk4-devel` /
`libgtk-4-dev`) — gtk4-rs binds against the system GTK4 via pkg-config.

Note on the folder picker: when xdg-desktop-portal is available GTK serves
the folder dialog through it (a separate process). In minimal test
environments synthetic input may not reach the portal-served dialog window
(observed on the headless test machine); exercise the picker in a desktop
session.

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

Cross-compiling *to* macOS from Linux requires the Apple SDK, and the
release pipeline deliberately does not build macOS at all: the CI macOS
runners are in short supply and a release must not gate on them. Mac users
build natively on their own machines — with the Xcode command-line tools
(`xcode-select --install`) and rustup:

```sh
cargo build --release
# -> target/release/nextcloud-album-sync
```

TLS resolves to `native-tls → security-framework` (no OpenSSL needed); the
binary is unsigned and un-notarized — see README → *Downloading and
running*.

### Android (APK)

The Android app is **not** the Rust code: it is a separate native app —
pure Kotlin + Jetpack Compose (Material 3) — in the Gradle/AGP project
under `android/`. The Rust core stays desktop-only. The APK is universal
(its only native libraries are AndroidX's prebuilt graphics-path libs,
bundled for every ABI), so no NDK is involved.

One-time toolchain setup — installs the Android SDK (cmdline-tools,
build-tools 36.0.0, platform android-35) into the project-local, gitignored
`.android-sdk/` directory (no root required; ~800 MB of downloads):

```sh
./scripts/setup-android.sh
```

Requirements: `curl`, `unzip`, a JDK 17+ (`java`). The Gradle wrapper
downloads Gradle itself on first run.  The script honours `ANDROID_HOME`
at install time; the Jenkins pipeline uses it on the build agent with
`ANDROID_HOME=~/.local/android-sdk` (idempotent, and outside the workspace
so clean checkouts do not wipe it).  The master installs nothing.

Build the APK:

```sh
./scripts/build-android.sh
# -> dist/nextcloud-album-sync-<version>-android.apk
```

What the script does:

1. derives the version from `Cargo.toml` (the single source of truth; the
   release pipeline checks the tag against it) and passes it to Gradle
   (`-PappVersion` / `-PappVersionCode`),
2. runs `android/gradlew assembleRelease` — AGP 9.0.0 with its built-in
   Kotlin, the Compose compiler plugin, Compose BOM; minSdk 24,
   target/compileSdk 35, JVM target 17,
3. `zipalign` + `apksigner` the release APK, then `apksigner verify`.

Signing: unless `ANDROID_KEYSTORE` (+ `ANDROID_KEYSTORE_PASS`) points at a
keystore, a self-signed key is generated once under
`~/.local/share/nextcloud-album-sync/android-release.keystore` and reused
(its password is the well-known debug password — it is *not* a secret; the
APK is sideloaded, not store-distributed). APKs signed with different keys
are not upgrade-compatible for users, so the release pipeline signs with
one stable key: `ANDROID_UNSIGNED=1` makes the script stop after alignment
(the Jenkins build agent uses that), and that agent's signing step — the
only step that ever sees the key — materializes the keystore from the
Jenkins secret store and runs `apksigner` itself, on the node that has the
SDK.  Locally, set the env vars for a stable distribution key.

The Android project (`android/`):

```
android/
  settings.gradle.kts, build.gradle.kts   Gradle/AGP config (AGP 9.0.0)
  gradlew, gradle/wrapper/                Gradle wrapper (9.9.4)
  app/
    build.gradle.kts                      app module: Compose, OkHttp, Gson, coroutines
    src/main/AndroidManifest.xml          INTERNET permission only
    src/main/java/com/ruddo/nextcloudalbumsync/
      MainActivity.kt                     the single activity + SAF folder picker
      data/
        RemoteFile.kt                     one album file (fileid, name, size)
        ShareLink.kt                      share-link parsing (ported from Rust)
        MemoriesClient.kt                 Memories API client (OkHttp + coroutines)
      storage/
        TargetStorage.kt                  the sync-target interface
        SafStorage.kt                     SAF tree via DocumentsContract/ContentResolver
        TreeStore.kt                      persisted tree URI (SharedPreferences)
      sync/
        Sanitize.kt                       FAT32/NTFS/ext4-safe names (ported from Rust)
        Plan.kt                           incremental diff + name mapping (ported)
        SyncProgress.kt                   atomic progress state + in-flight guard
        SyncEngine.kt                     sync orchestration (coroutines, 4-at-a-time)
      ui/
        Theme.kt                          Material 3, follows system light/dark
        SyncViewModel.kt                  state + sync execution + progress sampling
        SyncScreen.kt                     the single Compose screen
        Format.kt                         byte/duration formatting
    src/test/java/…                       JVM unit tests (see Tests below)
```

Android-specific matters:

* **No permissions** beyond `INTERNET`: the folder picker is the system SAF
  picker (`ActivityResultContracts.OpenDocumentTree`); the Activity takes
  the persistable read+write URI grant and `TreeStore` persists the URI
  across restarts. `SafStorage` does all file operations through
  `DocumentsContract`/`ContentResolver`.
* **TLS**: OkHttp defaults — the system CA store, no manual root loading.
  User-installed CA certificates are not trusted by apps on Android by
  default (a self-signed-certs server needs the desktop build).
* **Sync**: coroutines (`viewModelScope`, `Dispatchers.Default`/`IO`);
  cancelling the ViewModel's job (the Cancel button) aborts in-flight
  downloads — the OkHttp call is cancelled when the coroutine completes —
  and the engine's temp-file guards clean up under `NonCancellable`.
* The Rust behaviour is ported 1:1: same temp-file scheme
  (`.<name>.<fileid>.part`), size verification, close-before-rename,
  4-at-a-time downloads, 30 s no-data idle timeouts, the `OCS-APIRequest`
  header, fatal listing/local-scan vs. non-fatal download errors.

Known limitations (v1):

* The sync runs while the app is in the foreground; Android may kill
  backgrounded apps (no foreground service yet).
* Force-killing the app can leave `.part` temp files behind (a hidden
  `.<name>.<fileid>.part` document on SAF; the clean paths — cancel,
  failure, completed runs — remove them).

## Tests

```sh
cargo test
```

The desktop suite covers filename sanitization, share-link parsing, the
incremental diff/plan logic, and full end-to-end sync runs (happy path,
mismatches, download errors, fatal listing errors, timeouts, truncated
transfers, cancellation, concurrency) against a mock Nextcloud server.

The Kotlin app has its own JVM test suite — no device or emulator needed:

```sh
cd android && ./gradlew testDebugUnitTest
```

It covers the ported pure logic (sanitize, share-link parsing, plan), the
API client against a mock server, the progress state, and end-to-end
engine runs (skip/download/non-fatal errors/size mismatch + temp cleanup/
fatal listing and local-scan errors/cancellation) against an in-memory
sync target. The `Android` GitHub workflow runs it (plus a debug build) on
pushes and pull requests touching `android/`; the release pipeline builds
the APK on every tag.

## Manual GUI testing of the desktop editions (headless)

Front-end changes are verified by driving the app on a virtual display and
looking at screenshots — compiling and unit tests are not visible evidence
for UI behaviour.  The recipe (Xvfb + xdotool + ImageMagick) and the traps
hit so far:

* Virtual display: `Xvfb :97 -screen 0 1024x768x24 &` for interactive runs
  (keep it alive across commands); `xvfb-run --auto-servernum -- <app>` for
  one-shot scripted runs that need no interaction.  Clicks and keys:
  `xdotool mousemove X Y click 1`, `xdotool type --delay 10 <text>`;
  screenshots: `import -window root shot.png`.  There is no window
  manager: set focus with `xdotool windowfocus <id>` and fix oversized
  windows with `windowmove` / `windowsize`.
* **Isolate D-Bus.**  Launch under
  `dbus-run-session -- env NO_AT_BRIDGE=1 DISPLAY=:97 ./target/release/nextcloud-album-sync`,
  with `DISPLAY` set *outside* `dbus-run-session`.  Otherwise the app
  inherits the developer session's bus: GTK hands the folder dialog to the
  session's `xdg-desktop-portal`, and the portal daemon renders its window
  on the DISPLAY of its own environment — on the developer's real screen,
  while the virtual display stays empty.  A private bus does not prevent
  portal activation (the portal `.service` files are system-wide); the
  outer `DISPLAY=:97` is what keeps the portal's windows on the virtual
  display.
* Folder-dialog quirks with the portal backend (GTK 4.22, observed):
  * the dialog can be wider than the virtual screen; move/resize it first;
  * the location entry (opened with `/` or `Ctrl+L`) does not commit on
    Return or KP_Enter under synthetic input; the reliable drive is
    sidebar click → row click → Select button;
  * type slowly (`--delay 10`): fast synthetic typing corrupts the path;
  * portal start-up can stall ~25 s on `org.freedesktop.secrets`
    activation; poll with `xdotool search --name "Select a Folder"`
    instead of sleeping once;
  * a stalled portal leaves the request pending with no error in the app;
    the dialog simply never appears.
* Cleanup: killed test runs leave `xdg-desktop-portal-gtk` daemons and
  windows on the virtual display.  Kill the ones whose `/proc/<pid>/environ`
  shows the test DISPLAY — never `pkill -f xdg-desktop-portal-gtk`, the
  developer session's portal matches too.
* Read the app's stderr as evidence too: a `Gtk-WARNING` about a missing
  focus-out event on a text widget means the refresh loop made a focused
  widget insensitive — a real UI bug, not noise.
* `env -u DBUS_SESSION_BUS_ADDRESS` alone does *not* keep the app off the
  developer session's bus: GIO falls back to `$XDG_RUNTIME_DIR/bus`. Point
  `XDG_RUNTIME_DIR` at an empty directory as well
  (`XDG_RUNTIME_DIR=/tmp/.../rt`), or the folder dialog goes to the portal
  and pops up on the real desktop.
* The in-session folder chooser commits its location entry on Return: type
  the target path, press Return, and the dialog closes with the folder
  adopted.
* End-to-end runs offline: a small Python mock of the Memories public API
  (`/api/days` → `/api/days/<ids>` → `/api/stream/<fileid>`, downloads
  throttled so progress is visible) makes a complete sync runnable; the
  share link may use plain `http://` against it.
  `scripts/gtk-e2e.sh` automates the whole flow — see *Automated
  headless run* below.

### Automated headless run: `scripts/gtk-e2e.sh`

`scripts/gtk-e2e.sh [artifacts-dir]` automates the flow above end to end
and exits non-zero when any step or assertion fails.  Build first
(`cargo build --release`).  It runs:

* a nested X session: Xephyr into the running desktop's `DISPLAY` when
  there is one to nest into — a human can watch the run — Xvfb otherwise;
  CI clears `DISPLAY` for the step so the lane is always Xvfb;
* a private D-Bus session (`dbus-run-session`) owning the whole AT-SPI
  stack: the accessibility bus is started by hand (`dbus-daemon` with the
  distro's `accessibility.conf`, published through `AT_SPI_BUS_ADDRESS`,
  which libatspi honours — D-Bus activation of `org.a11y.Bus` depends on
  host session plumbing that bare agents lack) and the AT-SPI registry
  runs inside it, so app, portal and driver share one bus and the run
  stays off the developer's real session;
* `scripts/mock-memories.py` on a local port with a wider chunk delay
  (the share link may use plain `http://` against it), so the busy
  capture sees the run in flight;
* the app off every other session bus (empty `XDG_RUNTIME_DIR`), driven
  through its AT-SPI accessible tree by `scripts/gtk-e2e-driver.py`:
  widgets by role and name, the share link set exactly and read back,
  buttons invoked, disabled/enabled read as the SENSITIVE state — no
  synthetic keystrokes into fields, no click coordinates;
* the folder picked in the system chooser: through the portal's location
  entry when the portal serves the dialog, and through GTK's Ctrl+L path
  entry (one synthetic shortcut key, a real XTEST event) when the app's
  own dialog is what opens;
* the `00-idle`, `01-busy` and `02-finished` captures as human evidence,
  plus assertions on the downloaded files, the app log and the mock log.

Traps and conventions:

* On a failed run the script ships the whole artifacts dir to
  `NCAS_E2E_EXFIL` (a `host:dir` over scp — the Jenkins lane sets it to a
  scratch dir on the git host — or a local dir): the agent's workspace is
  invisible from outside the build, and the screenshots and logs of a
  failed run are the only evidence of why.
* The sync target lives under the artifacts dir, and the app's low-space
  guard (1 GiB headroom per download) rejects every download on a target
  volume that cannot afford it: the script refuses up front, with the
  volume's free bytes, instead of driving the app into an empty folder.
  A small tmpfs-backed `/tmp` is exactly this trap — keep the artifacts
  dir on a roomier volume.
* Xephyr nests into an existing X server, so it needs a desktop session to
  nest into (`DISPLAY` set); on a bare console the script falls back to
  Xvfb.
* The folder chooser has two shapes: the portal's backend exposes a
  'file chooser' whose path entry lives under a 'Location Layer'; when
  the portal's gtk backend fails to start — it does in a headless agent —
  the app falls back to its own dialog, a 'dialog' whose path entry only
  exists after Ctrl+L.  The driver matches both shapes and uses the one
  synthetic key (the shortcut) for the fallback.
* State assertions are AT-SPI queries (SENSITIVE, Text, Action), not
  pixel comparisons: theme- and metrics-independent.  The captures remain
  as human evidence; `magick compare` is gone with the pixel oracles.
* The run reaps its own process group at the end: the setsid re-exec makes
  the run its own group and publishes the group number (the shell below
  the dbus re-exec is a member, not the leader, so its `$$` names no
  group), and a detached reaper outside the group kills it a moment after
  the script exits.  TERM/INT/HUP run the same cleanup — bash does not run
  the EXIT trap on signals it does not trap, and a killed run otherwise
  leaves Xvfb, the registries and the mock behind.  Without the reaper the
  portal and gvfs helpers — the wsdd listeners among them — hang off the
  session bus, not off the script, so a kill list of direct children
  leaves them orphaned on the machine.
* Exit codes are not the evidence — read the idle/busy/finished captures.
  And read the script's own status without a pipe (`script > log 2>&1;
  echo $?`): `script | tail` reports the tail's status, not the script's.
* After the finished screen the script changes the share link and the
  counts line must be gone (`03-cleared.png`): the result describes the
  last run for the old inputs (SPEC → Sync screen).

The Jenkins linux lane runs this script on every build (inside the lane
lock, so two jobs on one node never share the display); `NCAS_GTK_E2E_BIN`
points it at the lane's release binary and `E2E_DISPLAY` at its display
number.

Every build archives its artifacts under two roots, whatever the verdict:
`dist/` — the binaries that get published — and `qa/` — each lane's test
output: the cargo lane's logs under `qa/test/`, this script's captures and
logs under `qa/linux/`, the Android unit tests' JUnit XML and HTML report
under `qa/android/`.  The unsigned APK lands in neither: it is the signing
stage's intermediate (`dist-staging/` in the pipeline), not a publishable
binary.  The windows lane builds and lints; it tests nothing, so it
archives nothing of its own.

## Android app

The Android app is a native Kotlin app with a Material Design 3 interface
that follows your system light/dark setting.  It needs no permissions
beyond network access: the target folder is picked with the system folder
picker ("Choose folder…"), and Android remembers the choice for the next
sync — no "All files access" grant, no typed paths.  Pasting works like
everywhere else on Android (long-press → Paste, or the keyboard's
clipboard).

## On-device testing

End-to-end verification of the Android app happens on a remote Waydroid
VM; `docs/Android.md` carries the procedure, the screen-capture and synthetic
input recipes and the pitfalls, and `scripts/android-e2e.sh` automates
the run (docs/Android.md → *android-e2e.sh*). The headline pitfall: `waydroid app
launch` and `waydroid app intent` write an immersive `policy_control`
setting that hides the system UI (status bar, and with the
multi-window property the nav bar) until `waydroid show-full-ui` resets
it — so chrome-faithful runs launch apps by tapping the UI, not via the
CLI; CLI launches stay fine for function tests where the bars do not
matter.

## Code structure

```
src/
  lib.rs             library core + the target-gated front-end modules
  session.rs         UI-free sync-session orchestration shared by both
                     front-ends (worker, progress, cancel, formatting)
  ui.rs              the sync screen (egui) — Windows and macOS
  ui_gtk.rs          the sync screen (GTK4) — the Linux edition
  main.rs            thin desktop entry point (cfg-dispatches the front-end)
  memories/
    link.rs          share-link parsing
    client.rs        Memories public album API client (list + stream)
  storage/
    mod.rs           `FileSystem` trait + target-writer types
    native.rs        `NativeFs` — plain file I/O
  sync/
    cancel.rs        watch-channel cancellation (interrupts stalled downloads)
    engine.rs        sync orchestration, temp-file guards, atomic saves
    plan.rs          incremental diff (name+size) & deterministic name mapping
    progress.rs      atomic progress state shared with the UI thread
  sanitize.rs        FAT32/NTFS/ext4-safe file names
  local.rs           target-folder scanning (over `FileSystem`)
tests/
  integration.rs     end-to-end tests against a mock Memories server
android/             the Android app — pure Kotlin + Jetpack Compose
                     (Gradle/AGP project; see the Android build section
                     above for the file map)
scripts/
  build-windows.sh   Windows x64 cross-build from Linux
  build-android.sh   Android APK build (Gradle + zipalign + apksigner)
  setup-android.sh   one-time SDK install into .android-sdk/
docs/
  SPEC.md            the application specification
  Developer.md       this document
  Android.md         on-device testing on the Waydroid VM
```

The `ui` module (egui front end) lives in the library crate — a leftover of
the former Rust-on-Android design, kept because its pure helpers
(progress formatting, the transfer-rate estimator) are unit-tested with
the lib. The core modules (`memories`, `storage`, `sync`, `sanitize`,
`local`) remain UI-free and testable without a display.

The desktop sync runs on a dedicated worker thread with its own tokio
runtime; the UI thread only polls atomic progress state, so the window
stays responsive. Downloads run 4-at-a-time; each enforces a 30 s no-data
idle timeout and can be cancelled mid-stream. The Kotlin app mirrors this
with coroutines (4-at-a-time via `flatMapMerge`, cancellation via the
ViewModel's job).