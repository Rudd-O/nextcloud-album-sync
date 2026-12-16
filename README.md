# Nextcloud Album Sync

A self-contained application (Windows / Linux / macOS / Android) that performs **one-way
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

Prebuilt binaries for all platforms are attached to every
[Release](https://github.com/Rudd-O/nextcloud-album-sync/releases):

* `nextcloud-album-sync-<version>-linux-x86_64` — Linux x64
* `nextcloud-album-sync-<version>-windows-x86_64.exe` — Windows x64
* `nextcloud-album-sync-<version>-macos-arm64` — macOS, Apple Silicon (M-series)
* `nextcloud-album-sync-<version>-macos-x86_64` — macOS, Intel
* `nextcloud-album-sync-<version>-android-arm64.apk` — Android (arm64 phones)

There is **no installer** — the app is a single portable binary you can
run directly: download the asset for your platform and run it.

### Windows x64

Download the `.exe` and double-click it. It is
self-contained (TLS via the Windows schannel API, OpenGL loaded at
runtime); the only prerequisite is a graphics driver. The binary is not
code-signed, so SmartScreen may show a warning — choose *More info* →
*Run anyway*.

### Linux x64

Download the binary, make it executable and run it:

```sh
chmod +x nextcloud-album-sync-*-linux-x86_64
./nextcloud-album-sync-*-linux-x86_64
```

The Linux binary is dynamically linked against the system OpenSSL and
glibc (built on Ubuntu 24.04 / glibc 2.39), so any recent mainstream
distribution works; it runs under both X11 and Wayland.

### Mac OS (Apple Silicon or Intel)

Download the binary for your Mac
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

### Android (arm64)

Download the `.apk` and sideload it — open it with
your phone's file manager or via `adb install`; Android will ask you to
allow installing outside the store (the usual "unknown sources"
confirmation). The app is not on any store and is signed with a
self-made key — fine for sideloading; an update signed with a different
key would require reinstalling.

Before the first sync, grant the app **"All files access"**:
*Settings → Apps → Nextcloud Album Sync → Files and media → All files
access*. Android requires this special permission for writing into shared
folders, and the app cannot raise the grant dialog itself. Then type the
full path of the target folder in the app (e.g.
`/storage/emulated/0/Download/Album`) — there is no folder picker on
Android yet.

Two Android caveats: the sync runs while the app is in the foreground
(Android may stop it in the background), and only the system CA store is
trusted (user-installed certificates are not visible to the pure-Rust
app).

Either way the app opens a single window — the share-link and target-folder
steps are described under *Using it* below.

### Building from source

Building from source — all platforms, including the Android APK — the test
suite, and the code structure: see **[Developer.md](Developer.md)**.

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

## License

GNU General Public License version 3, or any later version — see
[LICENSE](LICENSE).
