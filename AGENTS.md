# AGENTS.md

Lore for working in this repository: what the project is, how it is
structured, and the procedures to follow.

Standing rule: keep project documentation and code comments **concise
and literal** — state what is, without marketing language.

## The project

A single-window Rust application (Linux / Windows / macOS / Android) that performs
one-way *incremental* synchronization of a Nextcloud Memories album
(shared to the user as a public hyperlink) into a local folder: it lists
the album and the target folder by name + size, downloads only the
mismatches (from byte 0, no resume), saves them under FAT32 / NTFS /
ext4-safe names, and shows live progress, transfer rate and ETA while it
runs. On Android the target folder is a Storage Access Framework tree
picked through the system picker — the app requests no storage permissions
at all — and the UI uses a Material Design 3 dark palette. Built with egui
(`eframe`, glow backend). Desktop TLS via
`native-tls` (schannel on Windows, OpenSSL on Linux), so a Windows build
needs only a linker, no OpenSSL; Android uses `rustls` with roots read
from the Android system CA store (see `Developer.md`).

## Document map

- `SPEC.md` — the full application specification, self-contained.
- `README.md` — the user-facing documentation (downloading and running
  the prebuilt binaries, usage).
- `Developer.md` — developer documentation: building from source (all
  platforms, including the Android APK), tests, code structure.
- `CHANGES.md` — the change log (procedure below).
- `.github/workflows/release.yml` — the release pipeline (tag-triggered;
  procedure below).
- `.github/workflows/test.yml` — `cargo test` on pushes to `master` and
  on pull requests.
- `LICENSE` — the project's license: GNU GPL version 3, or any later
  version (`license = "GPL-3.0-or-later"` in `Cargo.toml`).

## Code structure

- `src/lib.rs` + `src/ui.rs` — the library: the UI-free core
  (`sanitize` — FAT32 / NTFS / ext4-safe file names, `memories` —
  share-link parsing + the public Memories album API client, `storage` —
  the `FileSystem` trait for the target folder: `native` plain file I/O
  and, Android-only, `saf` over the Storage Access Framework via JNI,
  `sync` — incremental plan, engine, progress counters, cancellation,
  `local` — target-folder scanning on top of `storage`, `theme` — the
  Android-only Material Design 3 palette) plus the `ui` module (the
  single sync screen, egui) and the app entry points (`run_app`;
  `android_main` for the Android cdylib). The front end lives in the
  library crate because the Android build packages the lib's cdylib.
- `src/main.rs` — the thin desktop entry point.
- `tests/integration.rs` — end-to-end sync tests against a mock Memories
  server; no network access needed.
- `android/AndroidManifest.xml`, `scripts/setup-android.sh`,
  `scripts/build-android.sh` — the Android APK build (see `Developer.md`).
- `android/java/com/ruddo/nextcloudalbumsync/` — the Java helpers the APK
  packages: `Safer` (SAF document operations), `PickerActivity` (the
  system folder picker + persistable URI grant), `NativePicker` (the JNI
  callback); compiled with ECJ + `d8` by `scripts/build-android.sh`.

## Standards

- The core modules (`memories`, `storage`, `sync`, `sanitize`, `local`)
  stay UI-free and testable without a display; the egui front end
  (`src/ui.rs`) lives in the library crate because the Android build
  packages the lib's cdylib, and the desktop binary is a thin wrapper
  around it.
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
   TLS or linker-affecting code changes — the other targets too:
   `cargo build --release --target x86_64-pc-windows-gnu` and
   `./scripts/build-android.sh` (the APK; needs `scripts/setup-android.sh`
   once).
4. Check specification `SPEC.md` for correctness and update.
5. Check user documentation for correctness and update.
6. Check no production credentials or private data is about to be
   checked in. (Obviously fixtures and test credentials are fine.)
   Erase them from any code about to be checked in.
7. Check no temporary or throwaway code is about to be checked in.
8. Add a `CHANGES.md` entry under `## Unreleased` (see below).
9. Commit when the work you've been tackling is done.

### Releasing

1. Follow all steps listed in *Making changes safely*.
2. Bump the version in `Cargo.toml` (`[package] version`) — the single
   source of truth; the Release workflow refuses tags that do not match
   it. Rename the `## Unreleased` section of `CHANGES.md` to
   `## <version> — <date>`.
3. Stop for human review and ask the user before continuing.
4. Tag with a tag in the format `v<MAJOR>.<MINOR>.<MICRO>`.
   Use regular tag, not annotated one.
5. Push to origin `master` and the tags. Pushing the tag triggers
   `.github/workflows/release.yml`, which builds the Linux (native),
   Windows (cross-compiled), macOS (native, Apple Silicon + Intel) and
   Android (arm64 APK) release binaries and attaches them — as
   `nextcloud-album-sync-<version>-linux-x86_64`,
   `nextcloud-album-sync-<version>-windows-x86_64.exe`,
   `nextcloud-album-sync-<version>-macos-arm64`,
   `nextcloud-album-sync-<version>-macos-x86_64` and
   `nextcloud-album-sync-<version>-android-arm64.apk` — to the GitHub
   release of the tag. The workflow is re-run safe (it creates the
   release when missing and re-uploads with `--clobber`) and accepts a
   `workflow_dispatch` tag input, so tags cut before the workflow existed
   can still be released.
6. Release notes: the `## <version>` section of `CHANGES.md` becomes the
   release notes; the workflow falls back to a literal "Release <tag>."
   line when the section is missing.

### CHANGES.md

`CHANGES.md` is the change log: concise, newest first, a few literal
lines per entry (what changed, no marketing). Work in progress is
recorded under `## Unreleased`; at release, that section is renamed to
`## <version> — <date>`. Do not rewrite existing entries.

### Verifying work

Verify with visible evidence before calling anything done: command
output and test counts, not "should work".
