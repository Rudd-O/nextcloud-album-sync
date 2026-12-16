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

## Downloading and running

Prebuilt binaries for all platforms are attached to every
[Release](https://github.com/Rudd-O/nextcloud-album-sync/releases):

* `nextcloud-album-sync-<version>-linux-x86_64` — Linux x64
* `nextcloud-album-sync-<version>-windows-x86_64.exe` — Windows x64
* `nextcloud-album-sync-<version>-macos-arm64` — macOS, Apple Silicon (M-series)
* `nextcloud-album-sync-<version>-macos-x86_64` — macOS, Intel
* `nextcloud-album-sync-<version>-android.apk` — Android (any architecture)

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

### Android

Download the `.apk` (it is universal — it runs on any phone architecture)
and sideload it — open it with your phone's file manager or via
`adb install`; Android will ask you to
allow installing outside the store (the usual "unknown sources"
confirmation). The app is not on any store and is signed with a
self-made key — fine for sideloading; an update signed with a different
key would require reinstalling.

The Android app is a native Kotlin app with a Material Design 3 interface
that follows your system light/dark setting. It needs no permissions
beyond network access: the target folder is
picked with the system folder picker ("Choose folder…"), and Android
remembers the choice for the next sync — no "All files access" grant, no
typed paths. Pasting works like everywhere else on Android (long-press →
Paste, or the keyboard's clipboard).

Two Android caveats: the sync runs while the app is in the foreground
(Android may stop it in the background — a **Cancel** button stops it on
purpose), and only the system CA store is trusted (Android does not let
apps trust user-installed certificates by default, so a server with a
self-signed certificate needs the certificate added to the system store —
a device-admin/root operation — or the desktop build).

Either way the app opens a single window — the share-link and target-folder
steps are described under *Using it* below.

### Building from source

Building from source — all platforms, including the Android APK — the test
suite, and the code structure: see **[Developer.md](Developer.md)**.

## Using it

The app needs exactly two things: the album's **public share link** and a
folder on your device.  Then it's two steps.

### 1. Get the share link

If the album was shared with you, ask the sharer for the public link.  If
it's your album: open it in Nextcloud Memories → *Share* → enable the
public link and **copy the link**.  It looks like
`https://cloud.example.com/apps/memories/a/AbCdEf123`.

Only Memories **album** share links are supported, including Nextcloud
installs under a sub-directory (`.../index.php/apps/memories/a/<token>`);
Files-app public link shares (`/s/<token>`) are rejected with a hint.  The
link must stay valid — expired or password-protected links are not
supported.

### 2. Synchronize

Start the app (instructions for your platform under *Downloading and
running* above).  A window pops up with the share-link field and the
target-folder row:

1. **Paste** the share link into the field.
2. **Select** the target folder — a directory picker on desktop, the
   system folder picker on Android (no permissions needed; see *Android*
   above).

The **Synchronize** button below stays disabled — with a hint about what
is missing — until both are set; the link and the folder are validated
when you press it.

The app then lists the album and the target folder by name + size and
downloads — from byte 0, no resume — only what is missing or whose size
changed.  A progress bar shows the files synced and the bytes done out of
the album totals; the desktop bar also carries the percentage, a smoothed
transfer rate and an ETA (e.g. `34% · 78.4 MiB/s · ETA 4m10s`), the
Android screen shows them as labels below the bar.  The bar keeps moving
even during one big video, because it tracks in-flight bytes, not just
completed files.  A single failed download never interrupts the rest of
the sync: non-fatal errors are logged into a list that only appears when
an error occurred — a scrollable box on desktop, a scrollable list on
Android; fatal errors (album listing, target-folder inspection)
stop the sync and are logged the same way.  The sync ends with the
progress bar at 100% and a clear *Download finished* indication.

When the album grows, run the app again with the same link and folder:
only the new or changed files are downloaded.

### What to expect

* **Safe file names** — remote names are sanitized to be valid on FAT32 /
  NTFS / ext4 (forbidden characters replaced, trailing dots/spaces removed,
  reserved Windows device names prefixed, 255-byte limit).  Repeated or
  colliding names get unique ` (1)`, ` (2)`, … suffixes before the
  extension (`A.mp4`, `A (1).mp4`, …), assigned deterministically so
  re-runs stay incremental.
* **Stalled requests give up** — if no data arrives for 30 s during a
  listing or a download, that request is abandoned and the app moves on.
* **Closing the window is safe** — in-flight downloads are interrupted
  immediately, partial `.part` temp files are removed, and completed files
  are renamed atomically, so no half-written files are ever left behind.
  On Android the **Cancel** button does the same on purpose, and leaving
  the app (back button, home gesture) interrupts the sync too — the
  screen reminds you of that while a sync runs.

## License

GNU General Public License version 3, or any later version — see
[LICENSE](LICENSE).
