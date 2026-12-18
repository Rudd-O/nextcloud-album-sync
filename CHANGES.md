# CHANGES

Concise change log. Newest first; a few literal lines per entry.
Updated on every release (see `AGENTS.md` → Releasing).

## 0.4.0 — 2026-12-18

GTK e2e: the finish trap reads the exit status before its own guard
resets it — a failing run was exiting 0, a green lane over a red e2e.

App: changing the share link or the destination folder clears the previous
run's result and progress line — it described the last run for the old
inputs (on Android it lingered as a stale "Synced N file(s)" after a
folder change).  The GTK e2e proves it: after the finished screen the link
changes and the counts line must be gone.

Android e2e: the VM stack the script owns: weston runs kiosk shell at
the settled 1024x768 — no chrome, the window is the guest surface,
captures carry no crop offset — on the named socket `--socket=waydroid`;
the socket waydroid attaches to comes from `waydroid status`
("Wayland display:") when the session reports one, else off the weston's
cmdline (a hand-started weston without the flag sits on weston's
default, wayland-1 — it numbers from 1).  The wake sequence ends with
BACK, so the launcher menu KEYCODE_MENU opens no longer hangs over the
desktop.  A weston with the wrong geometry gets one pair restart instead
of a hard failure, the boot gate waits five minutes for slow boots, and
the firewall-rule step retries — one qrexec blip no longer reads as
"no rule possible".

GTK e2e: the process-group reaper is fixed — it killed the `$$` of the
shell below the D-Bus re-exec, a number that names no process group, so
the activated helpers could outlive the run.  The setsid leader now
publishes the group number and the detached reaper kills that.  TERM/INT/
HUP traps run the same cleanup, so a killed run no longer leaves Xvfb,
the AT-SPI registries and the mock behind.

CI: every build archives `dist/*` — the binaries that get published — and
`qa/<lane>/` — each lane's test output: the cargo lane's logs, the GTK
e2e's captures under `qa/linux/`, the Android unit tests' JUnit XML and
HTML report under `qa/android/` — whether it passed or failed.  The
unsigned APK stays an intermediate (`dist-staging/`), never archived.

Android: the headless e2e runs on the Fedora/weston VM: it drives taps
and text through `waydroid shell input`, pins the display against
headless auto-brightness, gives the container's eth0 its static bridge
address, inserts the firewall rule into whichever drop chain the
template has, and recovers a frozen or dimmed stack with one pair
restart.  Captures arrive in verified slices — the bombshell relay used
to truncate long base64 transfers mid-stream; it is fixed, and the
slices stay as a defence.

The GTK edition's headless e2e now drives the app through its AT-SPI
accessible tree (`scripts/gtk-e2e-driver.py`) inside a private D-Bus
session: widgets by role and name, the share link set exactly and read
back, buttons invoked, disabled state read as the SENSITIVE state.  The
run owns its accessibility bus (dbus-daemon + the distro's
accessibility.conf, published via `AT_SPI_BUS_ADDRESS`) instead of
D-Bus activation, which depends on host session plumbing bare agents
lack.  It reaps its whole process group at the end, so the portal and
gvfs helpers the run activates — the wsdd listeners among them — no
longer outlive it as orphans.  The synthetic keystrokes, click
coordinates and pixel comparisons that made the xdotool-driven run
fragile are gone; the Jenkins linux lane provisions at-spi2-core and
python3-gobject for it.

Android: the share-link field is now disabled while a sync runs and
re-enabled when the run finishes or is cancelled — matching the folder
button, the desktop editions and the shared "inputs stay on screen,
greyed out" rule.  Both e2e scripts assert the greyed-out inputs in
their busy captures.

SPEC.md, Developer.md and Android.md moved to `docs/`; references updated
across the repo, and the moved documents state that their paths are
relative to the repository root.

Before each download the target volume's free space is checked (all
editions): a file whose transfer would leave 1 GiB or less of headroom
aborts with "Low on disk space" and no further download is attempted.
The desktop measures the volume with `statvfs` / `GetDiskFreeSpaceEx`,
Android with `StatFs` on the tree's volume; when the free space cannot be
determined the guard is inactive for the run and the run logs so.

The Jenkins linux lane runs the headless GTK end-to-end suite on every
build (inside the lane lock; the agent provisions xdotool, ImageMagick
and Xvfb, and the step clears `DISPLAY` so the lane always uses Xvfb even
on an agent that exports one).  `scripts/android-e2e.sh` is opt-in: it
skips when `NCAS_ANDROID_E2E_VM` is unset, and its mock runs with a wider
throttle (`E2E_DELAY`) so the busy window survives the capture lag; its
APK push is bounded and its busy shot is timed off the mock's first
stream request, so hung channels and stale screens fail loudly.  It now
drives a fresh install and the system picker as well: wipe the app's
data, create and grant a new folder through the picker, sync, then
change folder through the picker again, re-sync and check both folders
on disk.  It starts the Waydroid session itself when it is down.

## 0.3.0 — 2026-12-17

The release pipeline moved from GitHub Actions to the Jenkins multibranch
job in the `Jenkinsfile`: the `rust && android` agent builds the editions
(Android aligned but unsigned) and signs the APK with the keystore from
the Jenkins secret store (the signing step is the only one that ever sees
it); after a successful build and test the pipeline pushes the branch —
and on a release build the tag — to GitHub, then creates the draft release
with the change-log notes anchored to the tag and publishes once all
assets are uploaded (a failed build leaves GitHub untouched).
`.github/workflows/release.yml` is gone; the test workflows stay.
`scripts/build-android.sh` gained `ANDROID_UNSIGNED=1`, and the Jenkins
pipeline provisions the Android SDK on the build agent into
`~/.local/android-sdk` (idempotent, outside the workspace so clean
checkouts do not wipe it); the master installs nothing.

New `scripts/android-e2e.sh`: an end-to-end run of the Android edition on
a Waydroid VM — the mock Memories server is pushed into and started there,
the debug APK is built, pushed and installed, the share link is typed and
Synchronize tapped, captures of the typed, busy and finished screens are
kept.  The mock server moved out of `scripts/gtk-e2e.sh` into
`scripts/mock-memories.py`, shared by both e2e scripts.

The Android app permits cleartext HTTP like the desktop editions
(`usesCleartextTraffic`): the share-link parser has always accepted
plain-http album links, but Android's default network security policy
rejected them at the socket.

The GTK window opens 400 px tall instead of 640 — the idle content only
fills ~290 px; the window still grows when a sync adds the progress area.
`scripts/gtk-e2e.sh` re-measured its click coordinates for the
heading-less layout.

The desktop editions drop the redundant in-screen "Nextcloud Album Sync"
heading (the window title already says it); the Android screen title now
says "Nextcloud Album Sync" as well.

All editions: the transfer rate and ETA sit on one wrapping status line
with the synced file/byte counts during a download (the redundant "files
to go" count is gone; the egui bar shows only the percentage). The GTK
front-end polls the session like the egui one — its rate and per-run
download count were missing. New `scripts/gtk-e2e.sh` runs the whole GTK
flow headlessly (nested X, mock server, xdotool drive, assertions).

Desktop: three UI-state fixes — a fresh session no longer reports busy
(every control was greyed out and unclickable at startup), Cancel ends the
run immediately even while the album listing is hung (previously the run
waited for the 30 s no-data timeout), and the GTK front-end's wrapping
labels fill the window width instead of a narrow natural width.

Desktop: while a sync runs the inputs stay on screen, disabled, instead of
being hidden behind the progress view — the egui editions (Windows/macOS)
and the GTK edition (Linux) both keep the single column, and the egui
editions gain the Cancel button the GTK edition and the Android app
already had; every control is re-enabled when the sync ends.  SPEC.md
records the behaviour as a shared rule.

Linux: new GTK4 (gtk4-rs) edition — native widgets, fonts and theming and
a native folder picker; the sync behaviour is shared with the egui
editions through the new UI-free `session` module. The egui front-end now
serves Windows and macOS only.

Release: the pipeline builds Linux, Windows and Android in parallel and
publishes a single release only once all three succeeded; macOS is no
longer built (CI runner shortage — build from source instead).

Docs: SPEC.md gained a *Linux expectations (GTK4 edition)* section;
README, Developer.md and AGENTS.md updated for the edition split, the
dropped macOS binaries and the publish-last pipeline.

## 0.2.0 — 2026-12-17

Docs: `SPEC.md` reorganised into the behaviour every version shares
(*Sync screen*, *Synchronization*) plus per-platform sections (*Desktop
expectations*, *Android expectations*).

Docs: the release procedure checks feature parity across the four
editions (Windows / Linux / macOS / Android) before tagging.

Docs: `Android.md` — root cause of the test VM's missing system UI:
`waydroid app launch`/`app intent` write an immersive `policy_control`
setting; `waydroid show-full-ui` resets it; chrome-faithful runs launch
apps via UI taps.

Android: the error log is a bounded, scrollable list of every error
instead of the last five plus a "+N more" line.

Android: while a sync runs the screen reminds the user that exiting the
app interrupts the transfer.

Docs: `Android.md` — remote on-device testing guide for the Android app on
the Waydroid VM `android-app-tester`: bombshell/qrexec semantics, screen
capture and synthetic input, APK transfer, install/launch via the waydroid
CLI, and a condensed reference of the Waydroid template setup; wired into
`AGENTS.md` (document map + a testing procedure).

Android: the app is rebuilt as a native Kotlin + Jetpack Compose
(Material 3) application — the Gradle/AGP project under `android/` —
replacing the unreleased egui/Rust-on-Android experiment: a native
Material Design 3 UI that follows the system light/dark setting, working
IME paste in the share-link field, the system Storage Access Framework
folder picker (`ACTION_OPEN_DOCUMENT_TREE`) with a persistable URI grant,
and no permissions at all beyond `INTERNET`. File operations go through
`DocumentsContract`/`ContentResolver`; the picked tree is restored and
revalidated at startup; a Cancel button aborts a running sync. The sync
core is ported 1:1 to Kotlin (coroutines, 4-at-a-time downloads, temp
`.part` files with size verification, the same error semantics) and is
covered by a new JVM test suite (`cd android && ./gradlew
testDebugUnitTest`), run by the new `Android` CI workflow. The APK is
universal (no app-native code): `scripts/build-android.sh` builds it with
Gradle + zipalign + apksigner, and the release pipeline attaches
`nextcloud-album-sync-<version>-android.apk`. The Rust side is
desktop-only again: the JNI/SAF layer, the egui M3 theme and the cdylib
crate-type are gone.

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