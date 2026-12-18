#!/usr/bin/env bash
# End-to-end run of the Android edition on a Waydroid VM reached through
# bombshell: pushes and starts the mock Memories server inside the VM,
# builds and installs the debug APK, then drives the app the way a person
# would — wipes the app data (a fresh install every run), picks the target
# folder through the system picker (create folder → USE THIS FOLDER →
# allow), types the share link, presses Synchronize, waits for the screen to
# settle and keeps the captures; asserts the inputs grey out during the run
# and come back after, then *changes* the folder through the picker again
# and re-syncs into the new one, checking both folders on disk.  Exits
# non-zero when a step fails.
#
# Usage: NCAS_ANDROID_E2E_VM=<bombshell vm> scripts/android-e2e.sh [artifacts-dir]
#        (skips when NCAS_ANDROID_E2E_VM is unset; default artifacts dir
#        /tmp/ncas-android-e2e; E2E_PORT overrides the mock port — see the
#        comment at its definition)
#
# The VM runs the session the way docs/Android.md -> Starting and stopping
# the Android session describes: weston composites waydroid into one X
# window on the desktop — kiosk shell at the settled 1024x768, so the
# window *is* the guest surface, no header (the script starts weston when
# it is absent, on the named socket `--socket=waydroid`) — and the session
# is started with `WAYLAND_DISPLAY=waydroid waydroid`, or with the socket
# a hand-started weston actually listens on (read off its cmdline; the
# default is wayland-1 — weston numbers from 1).  On this image waydroid
# is the command that attaches the surface; show-full-ui leaves the
# window empty.  Taps and text go
# through `waydroid shell input` in the window's pixel space (the space the
# tuned coordinates were measured in).  Each run
# wipes the app's data, so the target folder is always granted through the
# system picker, which the script drives (create folder → USE THIS FOLDER →
# ALLOW); no by-hand grant is needed.  There is no network between the build
# machine and the VM, so the mock server runs inside the VM and the album
# link points at the VM's waydroid-bridge address — the address the Android
# container (own netns, own IP on the bridge) uses to reach the VM host;
# discovered at runtime, no env var for the album.
#
# Needs here: bombshell-client, base64, ImageMagick (`magick`), a JDK 17+
# and the Android SDK (ANDROID_HOME).  On the VM: python3, curl, weston,
# waydroid, passwordless sudo, ImageMagick (`import`).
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

# Opt-in by VM name: without the env var there is nothing to run against,
# so the runner skips instead of failing (the Jenkins pipeline does not
# run this suite; humans and cron do, when a VM is around).
if [ -z "$VM" ]; then
    echo "skipping: NCAS_ANDROID_E2E_VM (the Waydroid VM) is not set"
    exit 0
fi

rm -rf "$ART"
mkdir -p "$ART"

# bombshell ignores SIGTERM and runs the remote side without a shell.
bs() { timeout -s KILL 120 bombshell-client "$VM" sh -c "$1"; }
# Capture and verify: a base64 relay over bombshell can truncate mid-stream,
# so every transfer is fully decoded (identify only reads the header and
# passes on truncated files) and retried.
shot() {
    local i raw="$ART/.shot-raw.png" off n got b64_size
    # The capture happens on the VM; the base64 then arrives in slices, each
    # its own channel invocation with its length verified: the qrexec channel
    # has been seen to truncate long transfers mid-stream, and a truncated
    # capture fails every oracle downstream with a confusing error.
    bs "DISPLAY=:0 import -window $W /tmp/ncas-shot.png" > /dev/null 2>&1 || true
    b64_size=$(bs 'base64 -w0 /tmp/ncas-shot.png | tr -d "\n" | wc -c' 2>/dev/null | tr -d '[:space:]')
    case "$b64_size" in (''|*[!0-9]*)
        echo "capture $1: no image on the VM" >&2
        exit 1 ;;
    esac
    : > "$ART/.shot.b64"
    off=0
    while [ "$off" -lt "$b64_size" ]; do
        n=24576
        [ $((off + n)) -le "$b64_size" ] || n=$((b64_size - off))
        for i in 1 2 3 4 5; do
            got=$(bs "base64 -w0 /tmp/ncas-shot.png | tr -d '\n' | dd bs=1 skip=$off count=$n 2>/dev/null" 2>/dev/null || true)
            [ "${#got}" -eq "$n" ] && break
            sleep 1
        done
        [ "${#got}" -eq "$n" ] || {
            echo "capture $1: slice at $off truncated after 5 tries" >&2
            exit 1; }
        printf '%s' "$got" >> "$ART/.shot.b64"
        off=$((off + n))
    done
    base64 -d < "$ART/.shot.b64" > "$raw" || {
        echo "capture $1: the transfer is not valid base64" >&2
        exit 1; }
    magick "$raw" null: > /dev/null 2>&1 || {
        echo "capture $1: not a valid PNG (raw: $(stat -c %s "$raw" 2>/dev/null || echo missing) bytes)" >&2
        exit 1; }
    # The kiosk-shell window is exactly the guest surface (OFFY reads 0);
    # the crop stays as a runtime-derived guard, and every crop below is
    # in guest pixels.
    magick "$raw" -crop "${GW}x${GH}+0+${OFFY}" +repage "$1"
}
# magick compare prints "<AE> (normalised)", and IM7 prints AE as a decimal
# ("7104.35 (0.009)"); keep the integer part, empty when it is not a number.
ae() { magick compare -metric AE "$1" "$2" null: 2>&1 | awk '$1 ~ /^[0-9.]+$/ {printf "%d\n", $1; exit}'; }
# Compare the screen region below the input fields: the (possibly blinking)
# text cursor lives above it and would alias against the poll interval.
crop() { magick "$1" -crop 1024x500+0+260 +repage "$2"; }
# Wait for the Android UI to settle: a rendered, *stable* frame.  A
# half-booted surface is uniform black and the boot animation changes every
# frame; two identical captures in a row mean the desktop (or whatever panel
# the system shows) is really there.  Leaves the last capture at
# $ART/.ui.png for diagnosis.
wait_ui_stable() {
    local prev="" i sd
    for i in $(seq 1 90); do
        shot "$ART/.ui.png"
        sd=$(magick "$ART/.ui.png" -format '%[fx:int(255*standard_deviation)]' info:)
        if [ "${sd:-0}" -gt 5 ] && [ -n "$prev" ] \
            && [ "$(ae "$ART/.ui.png" "$prev")" -lt 500 ]; then
            return 0
        fi
        # The previous frame lives under a fixed name: $prev is empty on
        # the first pass and a cp to "" can never succeed.
        cp "$ART/.ui.png" "$ART/.prev-ui.png"
        prev="$ART/.prev-ui.png"
        sleep 1
    done
    echo "no stable rendered UI on the weston window (see $ART/.ui.png)" >&2
    return 1
}
# One synthetic tap, like a person at the screen: the guest's input command
# takes window pixels — the same space the coordinates below were measured
# in — so the point goes through as-is.  Everything else waits on pixels or
# on the mock's log, never on a fixed sleep.
tap() {
    bs "sudo -n waydroid shell input tap $1 $2" > /dev/null 2>&1
    sleep "$3"
}
# The focused window: the picker leg needs to know the system picker (not the
# app) is in front before it taps into it.
focus() { bs 'sudo -n waydroid shell dumpsys window' | grep mCurrentFocus | head -1; }
# Two distinct target folders per run, named after the run's start second.
TS=$(date +%s)
FOLD_A="E2eA$TS"
FOLD_B="E2eB$TS"
# Grant a *new* folder, the way a person does it: the picker's Choose/Change
# button, up to the device root via the breadcrumb (the root itself is
# privacy-protected and cannot be granted), CREATE NEW FOLDER, type the
# name, OK (the picker lands inside the new folder), USE THIS FOLDER, and
# ALLOW on the grant dialog when it appears.  $1 = folder name.
grant_folder() {
    tap 936 278 2.5          # Choose (fresh) / Change (already granted)
    wait_ui_stable || return 1
    # The system picker must be in front: a tap that lands on nothing leaves
    # the app focused, and every tap below would then type blind.
    case "$(focus)" in
        *MainActivity*) { echo "the system picker never opened"; return 1; } ;;
    esac
    tap 130 84 2             # breadcrumb: device root
    wait_ui_stable || return 1
    tap 870 274 2            # CREATE NEW FOLDER
    wait_ui_stable || return 1
    tap 512 175 1            # the dialog's name field, for Android focus
    # Type the name and verify it landed: an empty name makes OK answer
    # "You need to add a folder name".  The filled field's text trims wide,
    # the empty one's cursor to a sliver; a mistype is cleared (cursor to
    # the end, then a held DEL) and typed again.
    named=0
    for _ in 1 2 3; do
        bs "sudo -n waydroid shell input text $1"
        sleep 0.7
        shot "$ART/.name.png"
        w=$(magick "$ART/.name.png" -crop 440x36+290+156 +repage -colorspace Gray \
            -threshold 45% -trim -format '%w' info: 2>/dev/null || echo 0)
        [ "${w:-0}" -gt 60 ] && { named=1; break; }
        bs "sudo -n waydroid shell input keyevent 123; for i in $(seq 1 24); do sudo -n waydroid shell input keyevent 67; done"
        sleep 0.5
    done
    [ "$named" -eq 1 ] || {
        echo "folder name never landed in the picker dialog" >&2; return 1; }
    tap 722 252 2            # OK in the New folder dialog
    wait_ui_stable || return 1
    tap 512 684 2            # USE THIS FOLDER
    wait_ui_stable || return 1
    shot "$ART/.grant.png"
    # The grant dialog is a grey band over the dark picker; its vertical
    # position varies with what is behind it, so no fixed crop works.  Find
    # the band by row means (grey ~56; the bright USE THIS FOLDER bar and the
    # dark background fall outside the 35..120 window) and tap ALLOW — the
    # right-hand button, ~24 px above the band's bottom — once the band is
    # tall enough to be a dialog.
    band=$(magick "$ART/.grant.png" -colorspace Gray -resize 1x768! txt:- \
        | awk 'NR>1 {v=$2; gsub(/[()]/,"",v); v+=0;
                if (v>35 && v<120) {
                    if (s=="" || NR!=p+1) {s=NR; n=1} else {n++}
                    if (n>bn) {bs=s; bn=n}
                } else s=""
                p=NR}
               END {if (bn>60) print bs+bn-2}')
    [ -n "$band" ] && tap 770 $((band - 24)) 2
    wait_ui_stable || return 1
}

cleanup() {
    bs 'kill "$(cat /tmp/ncas-e2e-mock.pid 2>/dev/null)" 2>/dev/null || true' \
        > /dev/null 2>&1 || true
}

# --- preflight: the stack ---
# The container's eth0 comes up without an address on this image (the
# in-guest DHCP client never runs), so nothing the app sends ever leaves the
# container; give it a static one on the bridge — the on-link route follows
# the address, and the app only talks to the bridge address.  Idempotent.
fix_container_net() {
    bs 'sudo -n waydroid shell ip addr show eth0 2>/dev/null | grep -q "inet 192.168.240" || sudo -n waydroid shell ip addr add 192.168.240.2/24 dev eth0' \
        > /dev/null 2>&1 || true
}
# weston is the compositor waydroid renders into: one X window on the
# desktop, queryable and screenshot-able with X11 tools.  The run owns it —
# started here when absent, kiosk shell at the settled 1024x768 (no header,
# the window is the guest surface) — and the session follows
# docs/Android.md -> Starting and stopping the Android session:
# `WAYLAND_DISPLAY=<socket> waydroid` attaches the surface; the socket
# comes from `waydroid status` ("Wayland display:") when waydroid knows
# it, else off the weston's --socket= flag (the e2e's own weston carries
# --socket=waydroid; weston's default is wayland-1, it numbers from 1).
find_win() {
    bs "DISPLAY=:0 xwininfo -root -tree 2>/dev/null" \
        | sed -n 's/^[[:space:]]*\(0x[0-9a-f]*\) "Weston Compositor.*/\1/p' \
        | head -1
}
# The socket waydroid's session is on, in the order it is knowable:
# `waydroid status` reports it ("Wayland display:") whenever waydroid
# knows; else the running weston's --socket= flag; else weston's default
# when it was started without one (wayland-1 — weston numbers from 1).
# The e2e's own weston carries --socket=waydroid so its stack is
# self-describing; a hand-started weston may sit on any socket, so read
# it, don't guess.
waydroid_socket() {
    local s
    s=$(bs 'waydroid status 2>/dev/null' \
        | sed -n 's/^Wayland display:[[:space:]]*//p' | head -1 | tr -d '\r')
    if [ -n "$s" ]; then
        printf '%s\n' "$s"
        return 0
    fi
    bs 'P=$(pgrep -x weston | head -1); [ -n "$P" ] && tr "\0" "\n" < /proc/$P/cmdline | sed -n "s/^--socket=//p"' \
        | tr -d '\r' | head -1
}
if ! bs 'waydroid status' | grep -q RUNNING; then
    bs 'pgrep -x weston >/dev/null 2>&1 || { DISPLAY=:0 XDG_RUNTIME_DIR=/run/user/1000 nohup weston --socket=waydroid --width=1024 --height=768 --shell=kiosk-shell.so >/tmp/ncas-weston.log 2>&1 & sleep 2; }' \
        > /dev/null 2>&1 || true
    SOCK=$(waydroid_socket)
    [ -n "$SOCK" ] || SOCK=wayland-1
    bs "WAYLAND_DISPLAY=$SOCK XDG_RUNTIME_DIR=/run/user/1000 nohup waydroid >/tmp/ncas-waydroid-ui.log 2>&1 & sleep 2" \
        > /dev/null 2>&1 || true
    for _ in $(seq 1 45); do
        bs 'waydroid status' | grep -q RUNNING && break
        sleep 2
    done
fi
bs 'waydroid status' | grep -q RUNNING || {
    echo "no Waydroid session on $VM — could not start one (docs/Android.md)" >&2; exit 1; }
# RUNNING flips before the framework services are up; the settings and the
# input below need them.  Boots can be slow: five minutes, not two.
for _ in $(seq 1 150); do
    [ "$(bs 'sudo -n waydroid shell getprop sys.boot_completed' | tr -d '\r')" = "1" ] && break
    sleep 2
done
fix_container_net
W=""
for _ in $(seq 1 30); do
    W=$(find_win)
    [ -n "$W" ] && break
    sleep 2
done
[ -n "$W" ] || { echo "no weston window on $VM" >&2; exit 1; }
# A headless display dims (or dozes) between runs and a wake key alone does
# not lift a dimmed one: wake by pixel, repeating until the frame carries
# content.  Pin the brightness and the timeout first so it stays up.  The
# trailing BACK closes the launcher menu that the wake sequence's
# KEYCODE_MENU opens on the home screen.
pin_screen() {
    bs 'sudo -n waydroid shell settings put system screen_brightness_auto 0; sudo -n waydroid shell settings put system screen_brightness 255; sudo -n waydroid shell settings put system screen_off_timeout 1800000; sudo -n waydroid shell wm density 180' \
        > /dev/null 2>&1 || true
    local i sd
    for i in 1 2 3 4 5 6; do
        bs 'sudo -n waydroid shell input keyevent 224; sudo -n waydroid shell input tap 512 400; sudo -n waydroid shell input keyevent 82; sudo -n waydroid shell input keyevent 4' \
            > /dev/null 2>&1 || true
        sleep 2
        shot "$ART/.wake.png" || return 1
        sd=$(magick "$ART/.wake.png" -format '%[fx:int(255*standard_deviation)]' info:)
        [ "${sd:-0}" -gt 5 ] && return 0
    done
    return 1
}
# The geometry the tuned coordinates assume: a 1024x768 X window — kiosk
# shell leaves no header, the guest surface fills it — at density 180 (the
# layout the pixel oracles were measured on).  Anything else means the
# stack came up differently; the caller recovers instead of tapping blind.
read_geometry() {
    local win_w win_h gw gh i
    # Two remote reads, both retried: a single qrexec blip would otherwise
    # read as "the stack came up with the wrong geometry".
    for i in 1 2 3 4 5; do
        read -r win_w win_h <<< "$(bs "DISPLAY=:0 xwininfo -id $W" \
            | awk '/Width:/{w=$2} /Height:/{h=$2} END{print w, h}')"
        read -r gw gh <<< "$(bs 'sudo -n waydroid shell dumpsys display' \
            | grep -oE 'real [0-9]+ x [0-9]+' | head -1 | awk '{print $2, $4}')"
        [ -n "$win_w" ] && [ -n "$gw" ] && break
        sleep 1
    done
    [ "$win_w:$win_h" = "1024:768" ] && [ "$gw:$gh" = "1024:768" ] || return 1
    GW=$gw
    GH=$gh
    OFFY=$((win_h - gh))
}
# The pair restart: weston's X11 output freezes when its surface client dies
# and a new one attaches (the window keeps showing an old frame however much
# the guest changes), and the bare waydroid owns the session lifecycle, so
# recovery is the documented stop plus a fresh weston — never a pkill of the
# client alone.
recover_pair() {
    local i
    bs 'sudo -n waydroid session stop' > /dev/null 2>&1 || true
    bs 'pkill -x weston' > /dev/null 2>&1 || true
    sleep 3
    # The launch itself has been known to glitch away (a run of mine left
    # the VM with no weston and a stopped session this way): verify the
    # window exists and relaunch once before moving on.
    for i in 1 2; do
        bs 'DISPLAY=:0 XDG_RUNTIME_DIR=/run/user/1000 nohup weston --socket=waydroid --width=1024 --height=768 --shell=kiosk-shell.so >/tmp/ncas-weston.log 2>&1 & sleep 3' \
            > /dev/null 2>&1 || true
        for _ in $(seq 1 10); do
            [ -n "$(find_win)" ] && break
            sleep 1
        done
        [ -n "$(find_win)" ] && break
    done
    bs 'WAYLAND_DISPLAY=waydroid XDG_RUNTIME_DIR=/run/user/1000 nohup waydroid >/tmp/ncas-waydroid-ui.log 2>&1 & sleep 2' \
        > /dev/null 2>&1 || true
    for _ in $(seq 1 45); do
        bs 'waydroid status' | grep -q RUNNING && break
        sleep 2
    done
    for _ in $(seq 1 150); do
        [ "$(bs 'sudo -n waydroid shell getprop sys.boot_completed' | tr -d '\r')" = "1" ] && break
        sleep 2
    done
    fix_container_net
    W=$(find_win)
}
# A weston left over from an older setup can carry the wrong geometry (the
# e2e used to start it at 1024x800 with a header): the run owns the stack,
# so one pair restart heals it.  A second mismatch is a real failure — say
# so instead of tapping blind.
read_geometry || { recover_pair; read_geometry || {
    echo "weston geometry wrong after a pair restart — the e2e expects a" >&2
    echo "1024x768 window over a 1024x768 guest (weston --width=1024 --height=768" >&2
    echo "--shell=kiosk-shell.so); stop weston and the session and re-run." >&2
    exit 1; }; }
# A headless display dims (or dozes) between runs and a wake key alone does
# not lift a dimmed one: wake by pixel, repeating until the frame carries
# content.  A display that never brightens is the frozen window above:
# recover the pair and wake once more.
pin_screen || { recover_pair; pin_screen || {
    echo "the guest display never came up bright (see $ART/.wake.png)" >&2
    exit 1; }; }
trap cleanup EXIT
# Wait for the Android surface to really render before starting: a RUNNING
# session can still be mid-boot; a frozen pair gets the same one recovery.
if ! wait_ui_stable; then
    recover_pair
    pin_screen || exit 1
    wait_ui_stable || exit 1
fi

# The address the app must use: the VM's address on the waydroid bridge.
# The Android container sits on the same bridge with its own IP and reaches
# the VM host at the bridge address; the VM's eth0 silently drops the
# container's packets (2026-12-17: a SYN to eth0 never reached the
# listener and the app hung on the album listing).  Discovered at runtime;
# NCAS_ANDROID_E2E_HOST overrides.
# One-shot discovery has come back empty once (VM/bombshell blip): retry a
# few times before failing.
BRIDGE=""
for _ in 1 2 3; do
    BRIDGE=$(bs 'ip -4 -o addr show scope global dev waydroid0' \
        | awk '{print $4}' | cut -d/ -f1 | head -1) || true
    if [ -n "$BRIDGE" ]; then break; fi
    sleep 1
done
[ -n "$BRIDGE" ] || { echo "no waydroid0 bridge address on $VM" >&2; exit 1; }
HOST=${NCAS_ANDROID_E2E_HOST:-$BRIDGE}
URL="http://$HOST:$PORT/apps/memories/a/e2e-token"

# Ensure the firewall rule for the mock's port: waydroid-firewall drops
# container traffic to VM-local services outside 53/67 (docs/Android.md ->
# Networking).  The drop chain's name differs between VM templates (a
# dedicated waydroid-input on the old one, the plain input chain on this
# one): insert at the head of whichever exists and verify the rule landed.
# Adding it needs passwordless sudo on the VM; without it the oracle below
# catches a missing rule.  Ephemeral: gone after a reboot or a service
# restart.
rule="iifname \"waydroid0\" tcp dport $PORT accept"
rule_in=0
# Retried like every other remote read here: one qrexec blip or a moment
# of nft contention would otherwise read as "no rule, and none can be
# added" — run15 died on exactly that; the same cold path (insert into a
# rule-less chain, verify by listing) passes on a second look.  The
# check-first order makes the retries idempotent.
for attempt in 1 2 3; do
    for chain in "ip qubes waydroid-input" "ip qubes input"; do
        bs "sudo -n /usr/sbin/nft list chain $chain 2>/dev/null" \
            | grep -q "dport $PORT" && { rule_in=1; break; }
        bs "sudo -n /usr/sbin/nft insert rule $chain position 0 $rule" \
            > /dev/null 2>&1 || true
        if bs "sudo -n /usr/sbin/nft list chain $chain 2>/dev/null" \
            | grep -q "dport $PORT"; then rule_in=1; break; fi
    done
    [ "$rule_in" = 1 ] && break
    sleep 2
done
[ "$rule_in" = 1 ] || {
    echo "no firewall rule for port $PORT could be added or verified (sudo? qrexec?); the" >&2
    echo "app will not reach the mock — add it by hand (docs/Android.md)" >&2
    exit 1; }

# --- mock Memories server inside the VM (three small files, throttled) ---
# E2E_DELAY widens the per-16-KiB-chunk pause: the busy window has to be
# longer than the capture lag, or the run finishes before the busy shot.
E2E_DELAY=${E2E_DELAY:-0.2}
base64 -w0 "$REPO/scripts/mock-memories.py" \
    | bombshell-client "$VM" sh -c 'base64 -d > /tmp/ncas-e2e-mock.py'
bs 'if [ -f /tmp/ncas-e2e-mock.pid ]; then kill "$(cat /tmp/ncas-e2e-mock.pid)" 2>/dev/null || true; fi'
# Kill orphans too: a mock left over from a crashed run would answer on the
# port with whatever throttle it was started with.  The bracket in the
# pattern keeps pkill from matching the shell that runs it (whose command
# line carries the pattern) — without it the remote shell kills itself and
# the bombshell channel dies with it.
bs "pkill -f 'ncas-e2e[-]mock.py' 2>/dev/null || true"
bs "nohup python3 /tmp/ncas-e2e-mock.py $PORT 0.0.0.0 $E2E_DELAY >/tmp/ncas-e2e-mock.log 2>&1 </dev/null & echo \$! > /tmp/ncas-e2e-mock.pid"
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
# Bounded: a clogged qrexec channel used to hang this forever — it was the
# one remote call without a timeout — while the VM sat on a stale screen.
timeout -s KILL 300 bombshell-client "$VM" tee /home/user/app-debug.apk < "$APK" > /dev/null
bs 'waydroid app install /home/user/app-debug.apk'
# A fresh install every run: no folder grant and no leftover state, so the
# picker leg below always exercises the first-run path.
bs "sudo -n waydroid shell pm clear $PKG"
bs "waydroid app launch $PKG"
sleep 4

# The app UI has to settle the same way the desktop did before we tap it.
wait_ui_stable || exit 1

# Fresh-install oracle: nothing granted, so Synchronize is a dark disabled
# pill.  A bright pill here would mean the wipe did not happen.
shot "$ART/00-fresh.png"
read -r fr fg fb <<< "$(magick "$ART/00-fresh.png" -crop 120x20+200+336 +repage \
    -resize 1x1 -format '%[fx:int(255*r)] %[fx:int(255*g)] %[fx:int(255*b)]' info:)"
[ "$fr" -lt 100 ] || {
    echo "fresh state wrong: Synchronize pill bright (rgb $fr $fg $fb) —" \
         "the app still has a folder grant; pm clear failed?" >&2
    exit 1; }

# --- grant the target folder through the system picker ---
grant_folder "$FOLD_A" || { echo "folder grant leg failed (see $ART/.ui.png)" >&2; exit 1; }

# --- type the share link: tap the field (focus, keyboard opens), then put
# the text in with the guest's own input — no host keymap in the path ---
tap 512 167 1
bs "sudo -n waydroid shell input text '$URL'"
sleep 0.5

# Tapping the field opened the soft keyboard over the lower screen.  One
# back key hides it again.  The keyboard's key row is mid-grey (~60), the
# app background near-black (~20): verify the keyboard was there and is
# gone again.
patch_r() { magick "$1" -crop 20x20+502+590 +repage -resize 1x1 -format '%[fx:int(255*r)]' info:; }
shot "$ART/.ime.png"
[ "$(patch_r "$ART/.ime.png")" -gt 40 ] || {
    echo "soft keyboard did not open after tapping the source field" >&2
    exit 1; }
bs "sudo -n waydroid shell input keyevent 4"
sleep 0.7
shot "$ART/01-typed.png"
[ "$(patch_r "$ART/01-typed.png")" -lt 40 ] || {
    echo "back key did not hide the soft keyboard" >&2; exit 1; }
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

# The granted folder was just created empty, so the run always exercises the
# download path (an unchanged target would be an incremental no-op).

# --- run the sync; capture the busy and finished states ---
# grep -c prints 0 and exits 1 when there is none: `|| true`, never
# `|| echo 0`, or the count gains a second line and breaks the arithmetic.
BASE=$(bs 'grep -c "/api/stream/" /tmp/ncas-e2e-mock.log' 2>/dev/null || true)
BASE=${BASE:-0}
tap 512 346 1
# Server truth, not a fixed sleep: the first stream request proves the run
# started, and the busy shot lands one second into it (the throttle keeps a
# 1.3 MiB run in flight for ~17 s, so capture lag cannot outrun it).  A
# missed tap or an app stuck on a stale screen shows up here as a timeout
# instead of a confusing pixel failure further down.
started=0
for _ in $(seq 1 60); do
    n=$(bs 'grep -c "/api/stream/" /tmp/ncas-e2e-mock.log' || true)
    if [ "${n:-0}" -ge $((BASE + 1)) ]; then started=1; break; fi
    sleep 1
done
[ "$started" -eq 1 ] || {
    echo "the app never started a download (no stream request in 60 s) —" >&2
    echo "the tap missed, or the app is stuck on a stale screen" >&2
    exit 1; }
sleep 1
shot "$ART/02-busy.png"

# The busy capture must show the run in flight: the Synchronize button is a
# dark disabled pill while busy and bright purple again when finished.  A
# bright pill here means the run finished before the capture — a throttle
# or timing problem, not a UI one.
read -r br bg bb <<< "$(magick "$ART/02-busy.png" -crop 120x20+200+336 +repage \
    -resize 1x1 -format '%[fx:int(255*r)] %[fx:int(255*g)] %[fx:int(255*b)]' info:)"
[ "$br" -lt 100 ] || {
    echo "run finished before the busy capture (button patch rgb $br $bg $bb) —" \
         "raise E2E_DELAY or check the mock throttle" >&2
    exit 1; }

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
# A single transient bombshell blip here would report "never fetched the
# listing" with an empty log; retry until the log arrives (it is never
# legitimately empty at this point — the reachability curl wrote to it).
mocklog=""
for _ in 1 2 3; do
    mocklog=$(bs 'cat /tmp/ncas-e2e-mock.log 2>/dev/null' || true)
    [ -n "$mocklog" ] && break
    sleep 1
done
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
[ "$(btn_red "$ART/03-finished.png")" -gt 140 ] || {
    echo "folder button not re-enabled on the finished screen" >&2
    exit 1; }

# --- change the folder: a person taps Change and picks another tree ---
grant_folder "$FOLD_B" || {
    echo "folder-change leg failed (see $ART/.ui.png)" >&2; exit 1; }
# The share link survived the change and the new tree is granted, so
# Synchronize is bright again without touching the field.
shot "$ART/04-changed.png"
read -r cr cg cb <<< "$(magick "$ART/04-changed.png" -crop 120x20+200+336 +repage \
    -resize 1x1 -format '%[fx:int(255*r)] %[fx:int(255*g)] %[fx:int(255*b)]' info:)"
[ "$cr" -gt 140 ] || {
    echo "after the folder change Synchronize is dark (rgb $cr $cg $cb) —" \
         "the new grant did not take" >&2
    exit 1; }

# --- re-sync into the new folder ---
BASE2=$(bs 'grep -c "/api/stream/" /tmp/ncas-e2e-mock.log' 2>/dev/null || true)
BASE2=${BASE2:-0}
tap 512 346 1
for _ in $(seq 1 60); do
    n=$(bs 'grep -c "/api/stream/" /tmp/ncas-e2e-mock.log' || true)
    [ "${n:-0}" -ge $((BASE2 + 1)) ] && break
    sleep 1
done
[ "${n:-0}" -ge $((BASE2 + 1)) ] || {
    echo "the second run never started a download" >&2; exit 1; }
sleep 14
shot "$ART/05-resync.png"

# Disk truth: both folders hold the album.  The change copies, it does not
# move: the first run's files stay where they were.
for f in "$FOLD_A" "$FOLD_B"; do
    c=$(bs "sudo find ~/.local/share/waydroid/data/media/0/$f -type f 2>/dev/null | wc -l" || echo 0)
    [ "${c:-0}" -eq 3 ] || { echo "$f holds $c files, expected 3" >&2; exit 1; }
done

echo "E2E ok — captures in $ART"
