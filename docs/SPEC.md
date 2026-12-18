# Nextcloud album sync: specification

Paths in this document are relative to the repository root.

This application is a single-window cross-platform application: on Windows
and macOS a Rust + egui binary, on Linux a Rust + GTK4 (`gtk4-rs`) binary
with native widgets and theming; on Android a native Kotlin + Jetpack
Compose app (Material 3) built from the `android/` Gradle project. All
editions perform the same one-way *incremental* synchronization of a
Nextcloud Memories album (shared to the user as a hyperlink) into a local
folder.

The goal of the application is to facilitate the one-way *incremental* synchronization
of a Nextcloud Memories album (shared to the user as a hyperlink) from the remote server
to the user's computer (in a folder).

The desktop app should be shippable as a Rust compiled binary that will run on Linux x64 when
compiled for that architecture, a Rust compiled EXE that will run on Windows x64
when compiled for that architecture, or a Rust compiled binary that will run on
macOS (Apple Silicon and Intel) when compiled for those architectures.  It should
be possible to cross-compile the binary on Linux to target Windows so I can ship
test binaries to my users.  macOS gets no prebuilt binaries: the CI macOS
runners are in short supply and a release must not gate on them; Mac users
build from source (see README.md → Building from source).  The Android APK
is built with Gradle on Linux CI runners and ships signed with a self-made
key for sideloading (see README.md → Downloading and running).

The specification is organized as the behavior and function every version
shares — *Sync screen* and *Synchronization* — followed by the
platform-specific expectations: *Windows and macOS expectations (egui
edition)*, *Linux expectations (GTK4 edition)* and *Android expectations*.

## Sync screen (all platforms)

The sync screen is the only screen in the application.  The app name
lives in the window title on desktop; the Android screen carries it as
its heading.  Upon startup, when it appears,
the user is prompted with two fields to enter:

1. Paste the Nextcloud share link (text field).
2. Select target folder for synchronization (button that pops up a
   directory selection dialog — which one, see the platform sections).

The button "Synchronize" appears below.

**Share-link rules:** only Memories *album* share links are accepted,
including Nextcloud installs under a sub-directory
(`.../index.php/apps/memories/a/<token>`); a missing `https://` scheme is
tolerated and a plain `http://` link is accepted on every edition (Android
permits cleartext traffic — see *Android expectations*); query strings
after the token are ignored.  Files-app public
link shares (`/s/<token>`) are rejected with a hint explaining the
difference.  Empty or unparseable input is rejected with a message.  Expired or
password-protected links are not supported.

**Synchronize button gating:** the button cannot be pushed until a share link
has been pasted into the text field *and* a target folder has been selected;
until then it stays visibly disabled with a hint about what is missing.
Validation that the pasted text really is a Memories album share link (and
that the selected folder still exists and is usable) happens when the button
is pushed.

When the button is pushed, synchronization begins (see *Synchronization*).
The screen is one column that never switches pages: the share-link field
and the target-folder control stay on screen for the whole run — visibly
disabled, never hidden or replaced — Synchronize itself stays visible,
disabled and labelled "Synchronizing…", and the progress area appears
below the controls: a progress bar and one wrapping status line carrying
the already-done / total file count, the already-done / total byte count
and, while downloading, the transfer rate and — once a positive rate has
been measured and bytes remain — an ETA (remaining bytes divided by the
current rate), e.g.
`2 / 3 file(s) · 1.1 MiB / 1.3 MiB · 331.5 KiB/s · ETA 4s`.
While synchronizing, the UI refreshes several times per second so these
values stay live.

The byte count behind the bar counts bytes already present locally *and* bytes
in flight (received by an unfinished download), so the bar moves continuously
during large downloads instead of freezing until a file completes.

While a sync runs it can be canceled: a **Cancel** button appears next to
the Synchronize button on every platform.  Pressing it ends the run —
cancellation must interrupt all in-flight downloads, remove their partial
files and leave no half-written files behind.  Leaving the app also
cancels a running sync: closing the window on desktop, the back button on
Android (see the platform sections).

As errors occur, they must be logged and shown below the progress area (this
should only appear when an error took place).

When synchronization finishes, the progress area must indicate clearly that
it ended (e.g. a full, non-animating bar) and state the outcome: how many
files and bytes were synced, or that the album is up to date, plus how many
errors occurred if any.  When the run ends — finished, failed or cancelled —
every control is enabled again, ready for the next sync.

The result and progress lines describe the last run for the inputs as they
were when it ran: changing the share link or the destination folder clears
them, so a finished run's line never outlives the configuration it
described.

## Synchronization (all platforms)

The synchronization process is straightforward:

* List all files of the album by file name, and sizes.
* List all local files in the user's selected directory, and sizes.

Once the listing is complete, for every mismatch between local and remote file name + size,
a download is started (at byte 0, we do not resume downloads), and the file is saved locally
with the remote file name.  A re-run with the same link and folder therefore
downloads only what is missing or whose size changed.  As the download
proceeds, the progress must be updated with how many files have been
successfully downloaded, how many bytes are used locally, how many bytes and
files the album contains, and with that it's easy to deduce how many files
are still to be synced and how many bytes must be downloaded.

Downloads run a few at a time (currently four); each enforces the no-data
timeout below and can be canceled mid-stream.  Every request to the Memories
API carries the `OCS-APIRequest: true` header — Nextcloud answers API calls
without it with *412 CSRF check failed*.  Album listing is batched (the days
that contain photos, then the photos per batch of days); the album is
de-duplicated by server file id and processed in a deterministic order
(name, then file id).

**Safe file names:** file names to be used on the local host must be made
compatible with FAT32 / NTFS / ext4 so clients don't experience errors
attempting to open invalid file names: forbidden characters (`< > : " / \ |
? *` and control characters) become `_`, trailing dots and spaces are
stripped, the result is capped at 255 bytes (extension preserved) and
reserved Windows device names (`CON`, `NUL`, `COM1`, …) get a `_` prefix.
The mapping is deterministic, so re-runs stay incremental.

**Conflict resolution when two file names repeat on the server side:** it is possible for a Nextcloud
album to contain two different files with the same name.  In this case, the application should
generate unique file names for the second, third, fourth (and so on) files that have the same name,
such that if an album lists two `A.mp4` and `A.mp4`, the first file gets saved as `A.mp4` on disk,
the second one gets saved as `A (1).mp4` on disk, and so on and so forth.

**Atomic saves:** each download streams into a hidden temp file named
`.<local name>.<fileid>.part`, verifies the transferred size against the
server-reported size (when the server reported one), closes the file and
only then renames it to the final name.  On any failure or cancellation the
temp file is removed, so no half-written file is ever left behind under the
final name.

Reasonable timeouts for each network request need to be in place (e.g. if no data is seen in
30 seconds during a listing or download request, then that request should time out and the
app should move on).

Sync *download* errors are not fatal, and they should not interrupt the whole download process,
but file listing and info gathering requests should be fatal (and logged as per the previous section).

**Low-space guard:** before each download the app evaluates the free space
of the volume holding the target (`statvfs`'s available blocks on unix,
`GetDiskFreeSpaceEx`'s available bytes on Windows, `StatFs` on the tree's
volume on Android).  When the free space is at or below 1 GiB + the file's
size, that transfer aborts with the error "Low on disk space", no further
transfer is attempted and the run is marked failed — a sync must never
fill a device's disk.  When the free space cannot be determined (an
Android tree whose provider does not map to a real path) the guard is
inactive for the run and the run logs so.

## Windows and macOS expectations (egui edition)

* The app is a Rust + egui binary (eframe, glow backend; TLS via
  `native-tls` — schannel on Windows, OpenSSL on Linux, OS trust stores);
  it keeps the egui default visuals (a native-look restyle was discussed
  and deferred).
* The target folder is picked with the native directory dialog and is *not*
  remembered between runs — it is chosen again every run.
* While a sync runs the Synchronize button stays visible, disabled and
  labelled "Synchronizing…", a Cancel button appears next to it and the
  progress area appears below the controls (the shared single-column rule:
  nothing is hidden or page-swapped).  The bar carries the percentage;
  the status line below it carries the counts, the smoothed transfer rate
  (2-second exponential moving average over received bytes) and the ETA,
  wrapping when too wide.  Errors appear in a scrollable text box below.
* On finish the bar fills (green) and reports the album totals and the files
  downloaded this run.
* Cancellation is closing the window: the entry point interrupts the running
  sync, waits a bounded grace period (5 s) for the worker to abort
  in-flight downloads and remove partial temp files, then exits.

## Linux expectations (GTK4 edition)

* The app is a Rust + GTK4 (`gtk4-rs`) binary built against the system
  GTK4: Linux builds need the GTK4 development packages, and the shipped
  binary needs the GTK4 runtime libraries (mainstream desktops ship them).
* Native widgets, fonts and theming: the UI follows the system light/dark
  setting automatically, and the target folder is picked with the native
  GTK folder dialog.
* The target folder is *not* remembered between runs — it is chosen again
  every run, as on the egui editions.
* Progress: a bar (pulsing while listing) above one wrapping status line
  carrying the file and byte counts, with the transfer rate and ETA
  appended to that same line while downloading; errors appear in a
  bounded-height scrollable list below that.
* While a sync runs the inputs stay on screen, disabled, and a Cancel
  button plus a reminder that exiting interrupts the transfer are shown;
  closing the window cancels with the same bounded grace period (5 s) as
  the egui editions.
* The layout is a single vertical column, so the window stays usable at
  narrow sizes.
* Sync behaviour is shared with the egui editions through the `session`
  module: the front-ends differ in widgets, never in behaviour.

## Android expectations

* The app is pure Kotlin + Jetpack Compose (Material 3), built with
  Gradle/AGP from `android/`; it ships as a sideloaded universal APK (the
  only native libraries are AndroidX's small graphics-path libs, bundled
  for every ABI).  The Rust core stays desktop-only.
* The app requests no permissions at all beyond `INTERNET` (network): the
  target folder is picked through the system Storage Access Framework
  picker (`ACTION_OPEN_DOCUMENT_TREE`), and the picker's persistable URI
  grant is what authorizes reading and writing the folder — across app
  restarts.
* Cleartext HTTP is permitted (`usesCleartextTraffic` in the manifest):
  the share-link rules accept plain-`http://` album links and the desktop
  editions honour them, so the platform's default block on cleartext
  traffic would break parity for http albums.
* The target folder is a SAF tree, not a filesystem path: listing,
  creating, writing, renaming and deleting go through the document
  provider (`DocumentsContract` / `ContentResolver`).  There is no path
  text field; the folder is shown by the name the picker provides.  The
  picked folder is persisted and re-validated on startup and again when
  Synchronize is pressed; when the grant is gone the UI asks for it to be
  picked again.
* The UI is Material Design 3 and follows the system light/dark setting.
  The share-link field is a native text field (IME paste works).  Progress
  shows the file and byte counts and the rate/ETA as labels below a
  determinate bar (indeterminate while listing); errors appear in a
  bounded-height scrollable list below that, so every entry stays
  reachable.
* While a sync runs the inputs stay on screen, disabled, the Synchronize
  button stays visible, disabled and labelled "Synchronizing…", and a
  Cancel button appears next to it; pressing Cancel ends the run with the
  general cancellation semantics and re-enables the controls.  A reminder
  states that exiting the app interrupts the transfer.  The system back
  button is not intercepted: on the single screen it exits the app as
  anywhere else, which cancels a running sync the same way.  The sync runs as a coroutine
  in the app's foreground ViewModel; there is no background service yet.
* TLS trusts the system CA store (OkHttp defaults); user-installed
  certificates are not trusted by apps on Android by default.
* The Kotlin port keeps the shared behavior above and is covered by JVM
  unit tests (see docs/Developer.md).