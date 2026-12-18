# Nextcloud Album Sync

A self-contained application (Windows / Linux / macOS / Android) that performs **one-way
incremental synchronization** of a [Nextcloud Memories](https://memories.gallery/)
album — shared to you as a public hyperlink — from the remote server to a
folder on your computer.

| Linux (GTK 4) | Android |
| ------------- | ------- |
| <img src="docs/gtk.png" alt="GTK sync screen (Linux)" width="390"> | <img src="docs/android.png" alt="Android sync screen" width="390"> |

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

Prebuilt binaries are attached to every
[Release](https://github.com/Rudd-O/nextcloud-album-sync/releases):

* `nextcloud-album-sync-<version>-linux-x86_64` — Linux x64
* `nextcloud-album-sync-<version>-windows-x86_64.exe` — Windows x64
* `nextcloud-album-sync-<version>-android.apk` — Android (any architecture)

macOS has no prebuilt binaries: the CI macOS runners are in short supply and
a release cannot wait on them. Build it on your own Mac instead — see
*Building from source* below and [Developer.md](docs/Developer.md).

There is **no installer** — the app is a single portable binary you can
run directly: download the asset for your platform and run it.

### Windows x64

Download the `.exe` and double-click it.

The program is not code-signed, so Windows SmartScreen may show a warning
— choose *More info* → *Run anyway*.

### Linux x64

Download the binary, make it executable and run it:

```sh
chmod +x nextcloud-album-sync-*-linux-x86_64
./nextcloud-album-sync-*-linux-x86_64
```

You need to have GTK 4 installed on your system (most Linux distros
carry it by default) and OpenSSL.  In general any Linux distribution
after Ubuntu 24.04 should work.  It runs under both X11 and Wayland.

### macOS (Apple Silicon or Intel)

There is no prebuilt macOS binary: the CI macOS runners are in short supply
and a release must not gate on them. Build it on your Mac instead (see
*Building from source* below and [Developer.md](docs/Developer.md)):

```sh
cargo build --release
./target/release/nextcloud-album-sync
```

The locally built binary is unsigned and un-notarized, and — built on your
machine rather than downloaded — carries no quarantine flag, so it runs
without any Gatekeeper dance.

### Android

The quickest way is to use [Obtainium](https://obtainium.imranr.dev/) —
point Obtainium to this repository's URL, then add the repository.
You should be able to install it in the next step, and later get
updates automatically.

#### Manual installation

Download the `.apk` (it is universal — it runs on any phone architecture)
and sideload it — open it with your phone's file manager or via
`adb install`;

Android will ask you to allow installing outside the store (the usual
"unknown sources" confirmation). The app is not on any store and is signed
with a self-made key — fine for sideloading; an update signed with a
different key would require reinstalling.

#### Verification info

- Package name: `com.ruddo.nextcloudalbumsync`
- SHA-256 hash of the signing certificate:
  `02:CC:1B:C3:11:09:A2:84:6B:C8:E4:0A:59:DC:3E:7A:1A:12:BE:8A:63:A5:EF:43:A9:BA:9C:DC:E8:FF:19:52`

Verify a downloaded APK against that hash with `apksigner` (Android
build-tools):

```sh
apksigner verify --print-certs nextcloud-album-sync-0.3.0-android.apk
```

Its `SHA-256 digest` line must match the hash above (apksigner prints it
as one lowercase hex string; `keytool -list -v` prints the colon-separated
form shown here). An APK signed with any other key is not ours and cannot
update our installs.

The Android app needs no permissions beyond network access: the target
folder is picked with the system folder picker and remembered for the
next sync.

Two Android caveats:

1. The sync runs while the app is in the foreground (Android may stop it
   in the background — a **Cancel** button stops it on purpose),
2. Only the system CA store is trusted (Android does not let apps trust
   user-installed certificates by default, so a server with a self-signed
   certificate needs the certificate added to the system store).

### Building from source

Building from source — all platforms, including the Android APK — the test
suite, and the code structure: see **[Developer.md](docs/Developer.md)**.

## Using the application

The app needs exactly two things: the album's **public share link** and a
folder on your device.  Then it's two steps.

### 1. Get the share link

If the album was shared with you, ask the sharer for the public link.  If
it's your album: open it in Nextcloud Memories → *Share* → enable the
public link and **copy the link**.  It looks like
`https://cloud.example.com/apps/memories/a/AbCdEf123`.

Only Memories **album** share links are supported; links that expired or
are password-protected are not.

### 2. Synchronize

Start the app (instructions for your platform under *Downloading and
running* above).  A window pops up with the share-link field and the
target-folder row:

1. **Paste** the share link into the field.
2. **Select** the target folder — a directory picker on desktop, the
   system folder picker on Android (no permissions needed; see *Android*
   above).

The **Synchronize** button stays disabled until both are set.  While the
sync runs the inputs stay on screen, greyed out, and a **Cancel** button
appears next to it; everything is editable again when the sync ends.
Changing the share link or the target folder clears the previous run's
result and progress from the screen.

Before each download the app checks the target folder's free space: a
transfer that would leave less than 1 GiB of headroom is refused with the
error `Low on disk space` and no further transfer is attempted, so a sync
can never fill the device's disk.

The app then lists the album and the target folder and downloads only
what is missing or whose size changed; run it again later with the same
link and folder and only the new or changed files come down.  The
progress bar shows the files synced and the bytes done, with the transfer
rate and an ETA.

Individual download failures never interrupt the rest of the sync — they
are listed on screen — and only fatal errors (the album listing or the
target folder) stop the process.

## License

GNU General Public License version 3, or any later version — see
[LICENSE](LICENSE).
