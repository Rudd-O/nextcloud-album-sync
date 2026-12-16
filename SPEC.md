# Nextcloud album sync: specification

This application is a single-window cross-platform application: on the
desktops (Windows / Linux / macOS) a Rust + egui binary; on Android a
native Kotlin + Jetpack Compose app (Material 3) built from the `android/`
Gradle project. Both perform the same one-way *incremental* synchronization
of a Nextcloud Memories album (shared to the user as a hyperlink) to a
local folder.

The goal of the application is to facilitate the one-way *incremental* synchronization
of a Nextcloud Memories album (shared to the user as a hyperlink) from the remote server
to the user's computer (in a folder).

The desktop app should be shippable as a Rust compiled binary that will run on Linux x64 when
compiled for that architecture, a Rust compiled EXE that will run on Windows x64
when compiled for that architecture, or a Rust compiled binary that will run on
macOS (Apple Silicon and Intel) when compiled for those architectures.  It should
be possible to cross-compile the binary on Linux to target Windows so I can ship
test binaries to my users.  The macOS binaries are built natively on macOS CI
runners and ship unsigned and un-notarized (see README.md → Downloading and
running).  The Android APK is built with Gradle on Linux CI runners and ships
signed with a self-made key for sideloading (see README.md → Downloading and
running).

## Sync screen 

The sync screen is the only screen in the application.  Upon startup, when it appears,
the user is prompted with two fields to enter:

1. Paste the Nextcloud share link (text field).
2. Select target folder for synchronization (button that pops up a directory selection dialog).

The button "Synchronize" appears below.

**Synchronize button gating:** the button cannot be pushed until a share link
has been pasted into the text field *and* a target folder has been selected;
until then it stays visibly disabled with a hint about what is missing.
Validation that the pasted text really is a Memories album share link (and
that the selected folder exists) happens when the button is pushed.

When the button is pushed, the button is hidden and then synchronization begins
(see *Synchronization* below), and a progress bar appears where the button was, indicating
the progress of the synchronization, with a label within / below that indicates the
already-done / total byte count, and the already-done / total file count.

The byte count behind the bar counts bytes already present locally *and* bytes
in flight (received by an unfinished download), so the bar moves continuously
during large downloads instead of freezing until a file completes. Inside the
bar the app shows the percentage, a smoothed transfer rate (2-second
exponential moving average over received bytes), and an ETA — remaining bytes
divided by the current rate — once a positive rate has been measured and bytes
remain, e.g. `50% · 78.4 MiB/s · ETA 12m30s`. While synchronizing, the UI
repaints several times per second so these values stay live.

As errors occur, they must be logged in a text box below the progress bar (this should
only appear when an error took place).

When synchronization finishes, the progress bar must show 100% and indicate clearly
that the download finished (e.g. stop animating).

Synchronization can be canceled by simply closing the application, upon which it must
interrupt all tasks and exit cleanly.

## Synchronization

The synchronization process is straightforward:

* List all files of the album by file name, and sizes.
* List all local files in the user's selected directory, and sizes.

Once the listing is complete, for every mismatch between local and remote file name + size,
a download is started (at byte 0, we do not resume downloads), and the file is saved locally
with the remote file name.  As the download proceeds, the progress must be updated with how
many files have been successfully downloaded, how many bytes are used locally, how many bytes
and files the album contains, and with that it's easy to deduce how many files are still to
be synced and how many bytes must be downloaded.

Caveat: file names to be used on the local host must be made compatible with FAT32 / NTFS / ext4
so clients don't experience errors attempting to open invalid file names.

Reasonable timeouts for each network request need to be in place (e.g. if no data is seen in
30 seconds during a listing or download request, then that request should time out and the
app should move on).

Sync *download* errors are not fatal, and they should not interrupt the whole download process,
but file listing and info gathering requests should be fatal (and logged as per the previous section).

**Conflict resolution when two file names repeat on the server side:** it is possible for a Nextcloud
album to contain two different files with the same name.  In this case, the application should
generate unique file names for the second, third, fourth (and so on) files that have the same name,
such that if an album lists two `A.mp4` and `A.mp4`, the first file gets saved as `A.mp4` on disk,
the second one gets saved as `A (1).mp4` on disk, and so on and so forth.

## Android

On Android the app is a separate native application — pure Kotlin +
Jetpack Compose (Material 3), built with Gradle/AGP from the `android/`
project — shipped as a sideloaded universal APK (no app-native code; the
only native libraries are AndroidX's small graphics-path libs, bundled
for every ABI, so the APK runs on any device architecture). The Rust core
stays desktop-only. Platform behavior:

* The app requests no permissions at all beyond `INTERNET` (network): the
  target folder is picked through the system Storage Access Framework
  picker (`ACTION_OPEN_DOCUMENT_TREE`), and the picker's persistable URI
  grant is what authorizes reading and writing the folder — across app
  restarts.
* The target folder is a SAF tree, not a filesystem path: listing,
  creating, writing, renaming and deleting go through the document
  provider (`DocumentsContract` / `ContentResolver`). There is no path
  text field; the folder is shown by the name the picker provides. The
  picked folder is re-validated on startup; when the grant is gone the UI
  asks for it to be picked again.
* The UI is Material Design 3 and follows the system light/dark setting.
  The sync screen has the same inputs and gating as the desktop screen
  (share-link field with the native IME paste, folder button, gated
  Synchronize button with a hint about what is missing), plus a Cancel
  button while a sync runs. Progress shows file and byte counts, transfer
  rate and ETA below a determinate bar (indeterminate while listing);
  errors are listed below that.
* The sync runs as a coroutine in the app's foreground ViewModel; there is
  no background service yet. Cancel aborts in-flight downloads and removes
  their temp files; the run dies with the app process.
* TLS trusts the system CA store (OkHttp defaults).
* Everything else — the incremental sync semantics, safe file names, name
  conflict resolution, non-fatal download errors, fatal listing/local-scan
  errors, the 30-second no-data idle timeout, the `OCS-APIRequest` header,
  the `.<name>.<fileid>.part` temp-file scheme with size verification —
  is as specified above. The Kotlin port keeps the same behavior and is
  covered by JVM unit tests (see Developer.md).
