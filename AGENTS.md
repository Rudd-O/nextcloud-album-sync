# AGENTS.md

Lore for working in this repository: what the project is, how it is
structured, and the procedures to follow.

Standing rule: keep project documentation and code comments **concise
and literal** — state what is, without marketing language.

## The project

A single-window cross-platform application that performs one-way
*incremental* synchronization of a Nextcloud Memories album (shared to the
user as a public hyperlink) into a local folder: it lists the album and
the target folder by name + size, downloads only the mismatches (from byte
0, no resume), saves them under FAT32 / NTFS / ext4-safe names, and shows
live progress, transfer rate and ETA while it runs. Desktop (Linux /
Windows / macOS) is a Rust app built with egui (`eframe`, glow backend);
Android is a separate native app — pure Kotlin + Jetpack Compose
(Material 3), the Gradle/AGP project under `android/` — whose target
folder is a Storage Access Framework tree picked through the system
picker, so it requests no storage permissions at all. Desktop TLS via
`native-tls` (schannel on Windows, OpenSSL on Linux), so a Windows build
needs only a linker, no OpenSSL; the Android app uses OkHttp against the
system CA store (see `Developer.md`).

## Document map

- `SPEC.md` — the full application specification, self-contained.
- `README.md` — the user-facing documentation (downloading and running
  the prebuilt binaries, usage).
- `Developer.md` — developer documentation: building from source (all
  platforms, including the Android APK), tests, code structure.
- `Android.md` — remote on-device testing of the Android app on the Waydroid
  VM `android-app-tester`: bombshell/qrexec semantics, screen capture and
  synthetic input, APK transfer, install and launch, plus a condensed
  reference of the Waydroid template setup.
- `CHANGES.md` — the change log (procedure below).
- `Jenkinsfile` — the Jenkins release pipeline (the CasC multibranch job
  triggers it; procedure below); GitHub keeps only the test workflows.
- `.github/workflows/cargo.yml` — `cargo test` on pushes to `master` and
  on pull requests.
- `.github/workflows/android.yml` — the Gradle unit tests + debug build of
  the Android app, on pushes/PRs touching `android/`.
- `LICENSE` — the project's license: GNU GPL version 3, or any later
  version (`license = "GPL-3.0-or-later"` in `Cargo.toml`).

## Code structure

- `src/lib.rs` + `src/ui.rs` — the library: the UI-free core
  (`sanitize` — FAT32 / NTFS / ext4-safe file names, `memories` —
  share-link parsing + the public Memories album API client, `storage` —
  the `FileSystem` trait for the target folder (`native` plain file I/O),
  `sync` — incremental plan, engine, progress counters, cancellation,
  `local` — target-folder scanning on top of `storage`) plus the `ui`
  module (the single sync screen, egui) and the desktop entry point
  (`run_app`). The front end lives in the library crate — a leftover of
  the former Rust-on-Android design; its pure helpers are unit-tested
  with the lib.
- `src/main.rs` — the thin desktop entry point.
- `tests/integration.rs` — end-to-end sync tests against a mock Memories
  server; no network access needed.
- `android/` — the Android app: pure Kotlin + Jetpack Compose
  (Gradle/AGP project — `MainActivity` + the SAF folder picker, `data/`
  the API client + share-link parsing, `storage/` the SAF sync target,
  `sync/` the ported engine, `ui/` the Compose screen; JVM unit tests
  under `app/src/test/`). The Rust core is desktop-only.
- `scripts/setup-android.sh`, `scripts/build-android.sh` — the Android
  SDK setup and the APK build (Gradle + zipalign + apksigner);
  `scripts/gtk-e2e.sh` — the headless GTK end-to-end run; see
  `Developer.md`.  `scripts/android-e2e.sh` — the end-to-end run on the
  Waydroid VM; `scripts/mock-memories.py` — the mock Memories server both
  e2e scripts run or push; see `Android.md`.

## Standards

- The core modules (`memories`, `storage`, `sync`, `sanitize`, `local`)
  and the `session` orchestration stay UI-free and testable without a
  display; the front ends live in the library crate (historical: the
  Android cdylib) and the desktop binary is a thin wrapper around it:
  `src/ui.rs` (egui) serves Windows/macOS, `src/ui_gtk.rs` (GTK4) is the
  Linux edition, and both drive the same `session`. The Kotlin app ports
  the core behaviour 1:1 and must keep its JVM tests green
  (`cd android && ./gradlew testDebugUnitTest`).
- Progress state is atomic (`SyncProgress`) so the UI thread never blocks
  on the sync worker; in-flight bytes are tracked per download with an
  RAII guard.
- Every request to the Memories API carries the `OCS-APIRequest: true`
  header — Nextcloud answers API calls without it with
  *412 CSRF check failed*.

## Procedures

### Specification maintenance

All code changes must update the specification to encompass the
newly-implemented changes. If the specification is what has been
updated then the code should implement the specification.

The specification lives in `SPEC.md`.

### User documentation maintenance

Changes to the code implementing new features or altering how those
features behave need to be documented in the user documentation.

Currently, the user documentation lives in `README.md`.

### Making changes to the codebase safely

Generally you will be using the following loop:

1. `cargo test` — the full suite (unit + mock-server integration).
2. `cargo clippy --all-targets` — keep it warning-free.
3. Build what you touched: `cargo build --release`, and — when build,
   TLS or linker-affecting code changes — the other desktop targets too:
   `cargo build --release --target x86_64-pc-windows-gnu`. Linux builds
   additionally need the GTK4 development packages (`libgtk-4-dev` /
   `gtk4-devel`): the Linux edition is the GTK4 front-end. For the
   Android app: `cd android && ./gradlew testDebugUnitTest
   assembleDebug` (needs a JDK 17+; `./scripts/build-android.sh` builds
   the signed release APK).
4. Check specification `SPEC.md` for correctness and update.
5. Check user documentation for correctness and update.
6. Check no production credentials or private data is about to be
   checked in. (Obviously fixtures and test credentials are fine.)
   Erase them from any code about to be checked in.
7. Check no temporary or throwaway code is about to be checked in.
8. Add a `CHANGES.md` entry under `## Unreleased` (see below).
9. Commit when the work you've been tackling is done.

### Testing the Android app on a device

End-to-end verification of the Android app happens on the remote Waydroid VM,
not on a local emulator. Follow `Android.md`: transfer the APK with
`bombshell-client`, install and launch it with the `waydroid` CLI (both
silent on success), observe with X11 screen captures of the wlroots window,
and drive it with synthetic taps and typed text. The JVM unit tests
(`cd android && ./gradlew testDebugUnitTest`) remain the pre-commit gate;
on-device runs are for behaviour the unit tests cannot cover (SAF picker,
Compose rendering, real network stacks). Note the pitfall recorded in
`Android.md`: `waydroid app launch` hides the system UI (immersive
`policy_control` setting) — chrome-faithful runs launch via UI taps and
reset with `waydroid show-full-ui`.

### Testing the GTK edition headlessly

`scripts/gtk-e2e.sh [artifacts-dir]` drives the Linux edition end to end
on a virtual display: a nested X session (Xephyr into the running
desktop's `DISPLAY` when there is one to nest into, Xvfb otherwise), the
mock Memories server, xdotool input, and screenshots plus assertions in
the artifacts dir.  Build first (`cargo build --release`); the script
exits non-zero on any failed step or assertion.  The manual recipe and
the D-Bus/portal traps are in Developer.md → *Manual GUI testing of the
desktop editions*.

Xephyr-specific lore:

* It nests into an existing X server, so it needs a desktop session to
  nest into (`DISPLAY` set); on a bare console the script falls back to
  Xvfb.
* Xephyr runs without a window manager, so the app window lands at the
  screen origin deterministically; the script's click coordinates assume
  the default 520x400 window — re-measure them from a capture when the
  layout changes.
* The assertions are pixel comparisons (`magick compare -metric AE` on
  crops of the captures).  `magick compare` exits non-zero when the
  images *differ*: under the script's `set -euo pipefail` an unguarded
  compare kills the run silently — empty log, captures up to the
  assertion, nothing after.  Guard it with `|| true`.
* A widget the script clicked keeps keyboard focus in later captures and
  Adwaita draws a focus ring on it: compare a state change across
  captures that cannot differ in focus (busy vs finished), never idle vs
  finished for a clicked widget.
* Exit codes are not the evidence — read the idle/busy/finished captures.
  And read the script's own status without a pipe (`script > log 2>&1;
  echo $?`): `script | tail` reports the tail's status, not the script's.

### Releasing

1. Follow all steps listed in *Making changes safely*.
2. Check feature parity across the app's editions — the desktop binaries
   (Windows / Linux / macOS) and the Android APK: walk the shared
   `SPEC.md` sections (*Sync screen*, *Synchronization*) against every
   edition; every difference must be intentional and documented in the
   platform sections (*Desktop expectations*, *Android expectations*).
3. Bump the version in `Cargo.toml` (`[package] version`) — the single
   source of truth; the release pipeline refuses tags that do not match
   it. Rename the `## Unreleased` section of `CHANGES.md` to
   `## <version> — <date>`.
4. Stop for human review and ask the user before continuing.
5. Tag with a tag in the format `v<MAJOR>.<MINOR>.<MICRO>`.
   Use regular tag, not annotated one.
6. Push `master` and the tag to the `buildserver` remote — Jenkins's
   trigger; GitHub hears nothing from you.
7. The Jenkins job runs the `Jenkinsfile`: the `rust && android` agent
   builds the three supported editions — Linux (native, the GTK4 edition),
   Windows (cross-compiled, the egui edition) and Android (universal APK,
   aligned but unsigned) — and signs the APK with the keystore from the
   Jenkins secret store (that signing step is the only one ever seeing
   the key, on the node that has the Android SDK).
8. After a successful build and test, Jenkins pushes the `master` branch
   to GitHub, and pushes the release tag.  Feel free to watch `origin`
   during the run to see the commit and the tag appear, and the
   Actions that run the CI on GitHub succeed, although these are not
   the gates for release.
9. After those pushes, Jenkins then creates the draft GitHub release
   with the change-log notes anchored to the tag.  The `## <version>`
   section of `CHANGES.md` becomes the release notes; the pipeline falls
   back to a literal `Release <tag>.` line when the section is missing.
   Jenkins publishes the release once all assets are uploaded (no macOS:
   we have no CI runners for Mac in Jenkins — Mac users can build from
   source).  The tag portion of the pipeline run is re-run-safe
   (creates the release when missing, uploads with `--clobber`). The
   signing key lives only in Jenkins credentials
   (`android-release-keystore` + `android-release-keystore-pass`).

### CHANGES.md

`CHANGES.md` is the change log: concise, newest first, a few literal
lines per entry (what changed, no marketing). Work in progress is
recorded under `## Unreleased`; at release, that section is renamed to
`## <version> — <date>`. Do not rewrite existing entries.

### Verifying work

Verify with visible evidence before calling anything done: command
output and test counts, not "should work".  For front-end changes, drive
the app headlessly and look at the screenshots (Developer.md → *Manual GUI
testing of the desktop editions*); compiling and unit tests are not visible
evidence for UI behaviour.
