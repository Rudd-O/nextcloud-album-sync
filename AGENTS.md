# AGENTS.md

Lore for working in this repository: what the project is, how it is
structured, and the procedures to follow.

Standing rule: keep project documentation and code comments **concise
and literal** — state what is, without marketing language.

## The project

A single-window Rust desktop application (Linux / Windows / macOS) that performs
one-way *incremental* synchronization of a Nextcloud Memories album
(shared to the user as a public hyperlink) into a local folder: it lists
the album and the target folder by name + size, downloads only the
mismatches (from byte 0, no resume), saves them under FAT32 / NTFS /
ext4-safe names, and shows live progress and transfer rate while it
runs. Built with egui (`eframe`, glow backend); TLS via `native-tls`
(schannel on Windows, OpenSSL on Linux), so a Windows build needs only
a linker, no OpenSSL.

## Document map

- `SPEC.md` — the full application specification, self-contained.
- `README.md` — the user-facing documentation (building, including
  native Windows builds, usage, architecture overview).
- `.github/workflows/release.yml` — the release pipeline (tag-triggered;
  procedure below).
- `.github/workflows/test.yml` — `cargo test` on pushes to `master` and
  on pull requests.
- `LICENSE` — the project's license: GNU GPL version 3, or any later
  version (`license = "GPL-3.0-or-later"` in `Cargo.toml`).

## Code structure

- `src/lib.rs` — the library core, testable without a display:
  `sanitize` (FAT32 / NTFS / ext4-safe file names), `memories` (share-link
  parsing + the public Memories album API client), `sync` (incremental
  plan, engine, progress counters, cancellation), `local` (target-folder
  scanning).
- `src/main.rs` + `src/ui.rs` — the binary: window entry point (close =
  cancel + clean exit) and the single sync screen (egui).
- `tests/integration.rs` — end-to-end sync tests against a mock Memories
  server; no network access needed.

## Standards

- Library code stays UI-free: the egui front end lives in the binary
  crate and talks to the core only through the library's public API.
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
   TLS or linker-affecting code changes — the cross target too:
   `cargo build --release --target x86_64-pc-windows-gnu`.
4. Check specification `SPEC.md` for correctness and update.
5. Check user documentation for correctness and update.
6. Check no production credentials or private data is about to be
   checked in. (Obviously fixtures and test credentials are fine.)
   Erase them from any code about to be checked in.
7. Check no temporary or throwaway code is about to be checked in.
8. Commit when the work you've been tackling is done.

### Releasing

1. Follow all steps listed in *Making changes safely*.
2. Bump the version in `Cargo.toml` (`[package] version`) — the single
   source of truth; the Release workflow refuses tags that do not match
   it.
3. Stop for human review and ask the user before continuing.
4. Tag with a tag in the format `v<MAJOR>.<MINOR>.<MICRO>`.
   Use regular tag, not annotated one.
5. Push to origin `master` and the tags. Pushing the tag triggers
   `.github/workflows/release.yml`, which builds the Linux (native),
   Windows (cross-compiled) and macOS (native, Apple Silicon + Intel)
   release binaries and attaches them — as
   `nextcloud-album-sync-<version>-linux-x86_64`,
   `nextcloud-album-sync-<version>-windows-x86_64.exe`,
   `nextcloud-album-sync-<version>-macos-arm64` and
   `nextcloud-album-sync-<version>-macos-x86_64` — to the GitHub
   release of the tag. The workflow is re-run safe (it creates the
   release when missing and re-uploads with `--clobber`) and accepts a
   `workflow_dispatch` tag input, so tags cut before the workflow existed
   can still be released.
6. Release notes: when `CHANGES.md` exists, the `## <version>` section
   for the tag becomes the release notes; otherwise the workflow falls
   back to a literal "Release <tag>." line. If you start keeping
   `CHANGES.md`, keep it newest-first and add an entry on every release;
   do not rewrite existing entries.

### Verifying work

Verify with visible evidence before calling anything done: command
output and test counts, not "should work".
