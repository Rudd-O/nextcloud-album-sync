# CHANGES

Concise change log. Newest first; a few literal lines per entry.
Updated on every release (see `AGENTS.md` → Releasing).

## Unreleased

Android: the app now requests no permissions at all beyond `INTERNET` —
the target folder is picked through the system Storage Access Framework
picker (`ACTION_OPEN_DOCUMENT_TREE`, run by a translucent
`PickerActivity`), and the picker's persistable URI grant authorizes the
folder across restarts; the typed-path field is gone. File operations go
through a new `FileSystem` trait (`src/storage/`): `NativeFs` (plain file
I/O) on desktop, `SafFileSystem` (DocumentsProvider over a JNI Java layer
under `android/java/`) on Android; downloads stream into a boxed
`AsyncWrite` sink, so the engine is storage-agnostic. The selected tree is
restored at startup.

Android: Material Design 3 dark theme (`src/theme.rs`, Android-only for
now) — purple primary accents, filled pill-shaped buttons, elevated
surfaces, styled text fields and progress bar — replacing the egui
default grays. Desktop UI polish is future work.

Android: the app now builds as a sideloaded arm64 APK — toolchain via
`scripts/setup-android.sh` (into the gitignored `.android-sdk/`), build via
`scripts/build-android.sh`; the release pipeline attaches
`nextcloud-album-sync-<version>-android-arm64.apk`. Android TLS: reqwest/
rustls with the `ring` provider, roots read from the Android system CA
store (the JVM-based platform verifier cannot run in a pure-Rust app). The
sync runs while the app is in the foreground.

Structure: the egui front end moved into the library crate (`src/ui.rs`,
entry points `run_app` / `android_main`) because the Android build packages
the lib's cdylib; `src/main.rs` is now a thin desktop wrapper. Desktop
behavior is unchanged.

macOS: the release pipeline builds unsigned `macos-arm64` / `macos-x86_64`
binaries on macOS CI runners; the README documents the Gatekeeper bypass
and why the binaries ship unsigned.

License: the repository now carries the GPL-3.0-or-later license text
(`LICENSE`); the `Cargo.toml` license metadata was corrected from the MIT
placeholder.

Documentation: developer documentation (building, tests, code structure)
moved out of `README.md` into the new `Developer.md`; the README gained the
"Downloading and running" install instructions and now links to it.

README: the "How it works" and "Using it" sections were merged into a
single "Using it" section ordered for the end user — get the share link,
run a sync, what to expect.

Android APK fix: the packaged APK carried no classes.dex, and Android's
package scanner rejects code-less APKs ("INSTALL_FAILED_INVALID_APK: ...
base.apk code is missing"); build-android.sh now compiles the Java helper
classes with ECJ, converts them with `d8`, and stores the resulting
`classes.dex` uncompressed at the APK root.

Android: the back button now exits the app — the key reaches egui as
`Key::BrowserBack` but nothing handled it; the app now finishes the
activity through JNI on that key, running the same clean-exit path as
closing the window on desktop (cancel any sync, wait for the worker).