#!/usr/bin/env bash
# End-to-end run of the Android edition on a Waydroid VM reached through
# bombshell: pushes and starts the mock Memories server inside the VM,
# builds and installs the debug APK, launches the app, types the share
# link, presses Synchronize, waits for the screen to settle and keeps the
# captures; it also asserts the share-link field and the folder button grey
# out during the run and come back after.  Exits non-zero when a step fails.
#
# Usage: NCAS_ANDROID_E2E_VM=<bombshell vm> scripts/android-e2e.sh [artifacts-dir]
#        (default artifacts dir /tmp/ncas-android-e2e; E2E_PORT overrides the
#        mock port, default 67 — see the comment at its definition)
#
# The VM must have a running Waydroid session (docs/Android.md -> Starting and
# stopping the Android session) and the app's target folder must have been
# granted once by hand: the persistable grant survives reinstalls, but the
# script does not drive the system folder picker.  There is no network
# between the build machine and the VM, so the mock server runs inside the
# VM and the album link points at the VM's waydroid-bridge address — the
# address the Android container (own netns, own IP on the bridge) uses to
# reach the VM host; discovered at runtime, no env var for the album.
#
# Needs here: bombshell-client, base64, ImageMagick (`magick`), a JDK 17+
# and the Android SDK (ANDROID_HOME).  On the VM: python3, curl, xdotool,
# setxkbmap, ImageMagick (`import`), waydroid.  Tap coordinates assume the
# 1024x768 wlroots window of docs/android.png; re-measure them (capture +
# read) when the screen layout changes.
set -euo pipefail

REPO=$(cd "$(dirname "$0")/.." && pwd)
ART=${1:-/tmp/ncas-android-e2e}
VM=${NCAS_ANDROID_E2E_VM:-}
# Unprivileged port on purpose: ports below 1024 cannot be bound without
# root, and the waydroid firewall only lets container traffic through on
# 53/67 (53 is the VM's DNS proxy, 67 privileged) — so the e2e needs the
# one-line firewall rule for its port (docs/Android.md -> Networking).
# E2E_PORT overrides.
PORT=${E2E_PORT:-8899}
PKG=com.ruddo.nextcloudalbumsync
APK="$REPO/android/app/build/outputs/apk/debug/app-debug.apk"

[ -n "$VM" ] || { echo "NCAS_ANDROID_E2E_VM not set: the bombshell VM that runs the app" >&2; exit 1; }

rm -rf "$ART"
mkdir -p "$ART"

# bombshell ignores SIGTERM and runs the remote side without a shell.
bs() { timeout -s KILL 120 bombshell-client "$VM" sh -c "$1"; }
# Capture and verify: a base64 relay over bombshell can truncate mid-stream,
# so every transfer is fully decoded (identify only reads the header and
# passes on truncated files) and retried.
shot() {
    local i
    for i in 1 2 3 4 5; do
        bs "DISPLAY=:0 import -window $W /tmp/ncas-shot.png && base64 -w0 /tmp/ncas-shot.png" \
            | base64 -d > "$1" || true
        magick "$1" null: > /dev/null 2>&1 && return 0
        sleep 1
    done
    echo "capture $1 failed after 5 tries" >&2
    exit 1
}
# magick compare prints "<AE> (normalised)", and IM7 prints AE as a decimal
# ("7104.35 (0.009)"); keep the integer part, empty when it is not a number.
ae() { magick compare -metric AE "$1" "$2" null: 2>&1 | awk '$1 ~ /^[0-9.]+$/ {printf "%d\n", $1; exit}'; }
# Compare the screen region below the input fields: the (possibly blinking)
# text cursor lives above it and would alias against the poll interval.
crop() { magick "$1" -crop 1024x500+0+260 +repage "$2"; }

cleanup() {
    bs 'kill "$(cat /tmp/ncas-e2e-mock.pid 2>/dev/null)" 2>/dev/null || true; waydroid show-full-ui' \
        > /dev/null 2>&1 || true
}

# --- preflight: session, wlroots window ---
bs 'waydroid status' | grep -q RUNNING || {
    echo "no Waydroid session on $VM — start one first (docs/Android.md)" >&2; exit 1; }
W=$(bs 'DISPLAY=:0 xwininfo -root -tree 2>/dev/null' \
    | sed -n 's/^[[:space:]]*\(0x[0-9a-f]*\) "wlroots.*/\1/p' | head -1)
[ -n "$W" ] || { echo "no wlroots window on $VM" >&2; exit 1; }
trap cleanup EXIT

# The address the app must use: the VM's address on the waydroid bridge.
# The Android container sits on the same bridge with its own IP and reaches
# the VM host at the bridge address; the VM's eth0 silently drops the
# container's packets (2026-12-17: a SYN to eth0 never reached the
# listener and the app hung on the album listing).  Discovered at runtime;
# NCAS_ANDROID_E2E_HOST overrides.
BRIDGE=$(bs 'ip -4 -o addr show scope global dev waydroid0' \
    | awk '{print $4}' | cut -d/ -f1 | head -1)
[ -n "$BRIDGE" ] || { echo "no waydroid0 bridge address on $VM" >&2; exit 1; }
HOST=${NCAS_ANDROID_E2E_HOST:-$BRIDGE}
URL="http://$HOST:$PORT/apps/memories/a/e2e-token"

# Ensure the firewall rule for the mock's port: waydroid-firewall drops
# container traffic to VM-local services outside 53/67 (docs/Android.md ->
# Networking).  Adding it needs passwordless sudo on the VM; without sudo
# the rule is assumed to be in place by hand and the oracle below catches a
# missing one.  Ephemeral: gone after a reboot or a service restart.
chain=$(bs "sudo -n /usr/sbin/nft list chain ip qubes waydroid-input 2>/dev/null" || true)
if [ -n "$chain" ] && ! printf '%s\n' "$chain" | grep -q "dport $PORT"; then
    bs "sudo -n /usr/sbin/nft add rule ip qubes waydroid-input iifname \"waydroid0\" tcp dport $PORT accept" \
        > /dev/null 2>&1 || true
fi

# --- mock Memories server inside the VM (three small files, throttled) ---
base64 -w0 "$REPO/scripts/mock-memories.py" \
    | bombshell-client "$VM" sh -c 'base64 -d > /tmp/ncas-e2e-mock.py'
bs 'if [ -f /tmp/ncas-e2e-mock.pid ]; then kill "$(cat /tmp/ncas-e2e-mock.pid)" 2>/dev/null || true; fi'
bs "nohup python3 /tmp/ncas-e2e-mock.py $PORT 0.0.0.0 >/tmp/ncas-e2e-mock.log 2>&1 </dev/null & echo \$! > /tmp/ncas-e2e-mock.pid"
sleep 1
code=$(bs "curl -s -m 5 -o /dev/null -w '%{http_code}' 'http://$HOST:$PORT/apps/memories/api/days'" || true)
if [ "$code" != 200 ]; then
    echo "mock not reachable on $VM at $HOST (got '$code'); mock log:" >&2
    mlog=$(bs 'cat /tmp/ncas-e2e-mock.log 2>/dev/null' || true)
    printf '%s\n' "$mlog" >&2
    case "$mlog" in
        *PermissionError*) echo "port $PORT is privileged (< 1024) and cannot be" >&2
            echo "bound without root; use an unprivileged E2E_PORT." >&2 ;;
    esac
    exit 1
fi

# --- build, push, install, launch ---
export JAVA_HOME=${JAVA_HOME:-/usr/lib/jvm/java-25-openjdk}
export ANDROID_HOME=${ANDROID_HOME:-$REPO/.android-sdk}
(cd "$REPO/android" && ./gradlew assembleDebug --console=plain -q)
cat "$APK" | bombshell-client "$VM" tee /home/user/app-debug.apk > /dev/null
bs 'waydroid-install-apk /home/user/app-debug.apk'
bs "waydroid app launch $PKG"
sleep 4

# --- type the share link; the keymap must be us or the guest decodes colemak ---
bs 'DISPLAY=:0 setxkbmap us'
bs "DISPLAY=:0 xdotool mousemove --window $W 512 167 click 1"
sleep 0.5
bs "DISPLAY=:0 xdotool windowfocus $W"
bs "DISPLAY=:0 xdotool type --delay 20 '$URL'"
sleep 0.5

# Tapping the field opens the soft keyboard over the lower screen.  One tap
# on the guest's back key hides it again (synthetic back taps do reach
# Android — docs/Android.md); with the app in foreground and no keyboard open the
# same tap would finish the activity, so both steps are verified by pixel:
# the keyboard's key row is mid-grey (~60), the app background near-black
# (~20).
patch_r() { magick "$1" -crop 20x20+502+590 +repage -resize 1x1 -format '%[fx:int(255*r)]' info:; }
shot "$ART/.ime.png"
[ "$(patch_r "$ART/.ime.png")" -gt 40 ] || {
    echo "soft keyboard did not open after tapping the source field" >&2; exit 1; }
bs "DISPLAY=:0 xdotool mousemove --window $W 512 741 click 1"
sleep 0.7
shot "$ART/01-typed.png"
[ "$(patch_r "$ART/01-typed.png")" -lt 40 ] || {
    echo "back tap did not hide the soft keyboard" >&2; exit 1; }
rm -f "$ART/.ime.png"

# The filled Synchronize button is light purple when enabled (M3 dark
# primary); a dark patch means the link was not accepted or the folder
# grant is missing.
# (`info:` prints no trailing newline, so read from a here-string, not from
# a process substitution: read would die on EOF under `set -e`.)
read -r r g b <<< "$(magick "$ART/01-typed.png" -crop 120x20+200+336 +repage \
    -resize 1x1 -format '%[fx:int(255*r)] %[fx:int(255*g)] %[fx:int(255*b)]' info:)"
if [ "$r" -lt 140 ] || [ "$b" -lt 200 ]; then
    echo "Synchronize still disabled after typing (button patch rgb $r $g $b):" \
         "share link not accepted, or the target folder grant is missing —" \
         "grant it once by hand (docs/Android.md) and re-run" >&2
    exit 1
fi

# Empty our own mock artifacts from the granted target folder so every run
# exercises the download path instead of an incremental no-op.  The SAF tree
# physically lives in the container's media tree under ~/.local/share/waydroid
# on the VM, owned by Android uids — needs passwordless sudo there; without
# it the run stays a no-op and the oracle below reports that (docs/Android.md).
bs 'sudo find ~/.local/share/waydroid/data/media -type f \( -name sunset.jpg -o -name beach.jpg -o -name notes.txt \) -delete 2>/dev/null' \
    || true

# --- run the sync; capture the busy and finished states ---
bs "DISPLAY=:0 xdotool mousemove --window $W 512 346 click 1"
sleep 2
shot "$ART/02-busy.png"

# --- wait for the screen to settle (three identical captures in a row) ---
stable=0
for _ in $(seq 1 100); do   # 100 * 3 s = 300 s cap
    sleep 3
    shot "$ART/poll.png"
    crop "$ART/poll.png" "$ART/.cur.png"
    if [ -f "$ART/.prev.png" ]; then
        d=$(ae "$ART/.prev.png" "$ART/.cur.png" || true)
        if [ "${d:-999999}" -lt 500 ]; then stable=$((stable + 1)); else stable=0; fi
    else
        stable=0
    fi
    cp "$ART/.cur.png" "$ART/.prev.png"
    [ "$stable" -ge 2 ] && break
done
[ "$stable" -ge 2 ] || { echo "screen never settled within 300 s" >&2; exit 1; }
cp "$ART/poll.png" "$ART/03-finished.png"

# A hung listing is static too, so settling alone proves nothing: the mock
# log is the oracle.  The app's own listing request proves the run reached
# the server; streams then prove the download.  A run against an unchanged
# target folder is an incremental no-op ("Album is up to date") without
# streams — a success, not a failure (empty the folder to force downloads).
mocklog=$(bs 'cat /tmp/ncas-e2e-mock.log 2>/dev/null' || true)
case "$mocklog" in
    *"/api/days?nopreload"*) ;;
    *)  echo "the app never fetched the album listing; mock log:" >&2
        printf '%s\n' "$mocklog" >&2
        echo "if the screen hung on listing, the VM firewall drops container" >&2
        echo "traffic — the script adds the rule when sudo allows, else add it" >&2
        echo "by hand (docs/Android.md -> Networking)" >&2
        exit 1 ;;
esac
case "$mocklog" in
    *"/api/stream/"*) echo "run downloaded the album (streams in the mock log)" ;;
    *)                echo "run was an incremental no-op — target already up to date" ;;
esac
rm -f "$ART/poll.png" "$ART/.cur.png" "$ART/.prev.png"

# Sanity: the finished screen must differ from the typed-idle screen.
d=$(ae "$ART/01-typed.png" "$ART/03-finished.png" || true)
[ "${d:-0}" -gt 500 ] || { echo "nothing happened after tapping Synchronize" >&2; exit 1; }

# --- inputs greyed out while the sync runs, re-enabled after ---
# The share-link field's text is white when enabled and grey (Material 3
# disabled state, ~38% opacity) when disabled: threshold the text crop and
# report the bright-pixel fraction.  The folder button is a light-purple
# pill when enabled, a dark-grey one when disabled (mean red channel).
# Measured on the 1024x768 window: enabled text ~42/255 bright, disabled
# ~0; button red 185 enabled / 43 disabled.
text_bright() {
    magick "$1" -crop 460x22+40+157 +repage -colorspace Gray \
        -threshold 55% -format '%[fx:int(255*mean)]' info:
}
btn_red() {
    magick "$1" -crop 108x44+896+256 +repage -resize 1x1 \
        -format '%[fx:int(255*r)]' info:
}
tb_typed=$(text_bright "$ART/01-typed.png")
tb_busy=$(text_bright "$ART/02-busy.png")
tb_done=$(text_bright "$ART/03-finished.png")
{ [ "$tb_typed" -gt 20 ] && [ "$tb_done" -gt 20 ]; } || {
    echo "share-link text not bright when enabled (typed $tb_typed, finished $tb_done)" >&2
    exit 1; }
[ "$tb_busy" -lt 10 ] || {
    echo "share-link field not greyed out while busy (bright $tb_busy)" >&2
    exit 1; }
for shot in "$ART/01-typed.png" "$ART/03-finished.png"; do
    [ "$(btn_red "$shot")" -gt 140 ] || {
        echo "folder button not enabled in $shot" >&2
        exit 1; }
done
[ "$(btn_red "$ART/02-busy.png")" -lt 100 ] || {
    echo "folder button not greyed out while busy" >&2
    exit 1; }

echo "E2E ok — captures in $ART"
