#!/usr/bin/env bash
# Headless end-to-end run of the GTK4 edition: a nested X session (Xephyr
# when there is a desktop to nest into, so a human can watch; Xvfb
# otherwise), a mock Memories server, and the app driven with xdotool
# while screenshots land in an artifacts directory; it also asserts the
# share-link entry and the folder button grey out during the run and come
# back after.  Exits non-zero when a step fails.
#
# Usage: scripts/gtk-e2e.sh [artifacts-dir]     (default:
#        ${XDG_CACHE_HOME:-$HOME/.cache}/ncas-gtk-e2e)
#        NCAS_GTK_E2E_BIN overrides the app under test (the Jenkins linux
#        lane points it at the lane's release build); E2E_DISPLAY overrides
#        the nested-X display number.
#
# Needs: xdotool, ImageMagick (`import`), Xephyr or Xvfb, python3, and a
# built `target/release/nextcloud-album-sync`.  The click coordinates below
# assume the default 520x400 window without an in-screen heading; re-measure
# them (screenshot + read) when the layout changes — the script fails loudly
# if a click lands nowhere.
set -euo pipefail

REPO=$(cd "$(dirname "$0")/.." && pwd)
# The app under test: the lane's release build on the build agent, or a
# local cargo build by default.
BIN=${NCAS_GTK_E2E_BIN:-$REPO/target/release/nextcloud-album-sync}
# Default artifacts dir in the user cache, not /tmp: the sync target lives
# under it and the engine's low-space guard refuses targets whose volume
# has less than 1 GiB free — a tmpfs-backed /tmp can be smaller than that.
ART=${1:-${XDG_CACHE_HOME:-$HOME/.cache}/ncas-gtk-e2e}
RT="$ART/rt"          # empty XDG_RUNTIME_DIR: keeps the app off the
                      # developer session bus, so the folder dialog stays
                      # in-session instead of popping up on a real desktop
TARGET="$ART/target"  # the sync target folder
PORT=${E2E_PORT:-8899}
DISP=${E2E_DISPLAY:-:1}

rm -rf "$ART"
mkdir -p "$RT" "$TARGET"

# --- mock Memories server (plain http; the share-link parser accepts it) --
python3 "$REPO/scripts/mock-memories.py" "$PORT" > "$ART/mock.log" 2>&1 &
MOCK=$!

# --- nested X session: Xephyr into the desktop when there is one (a human
# --- can watch the run), Xvfb otherwise (CI, bare consoles) ---
if command -v Xephyr > /dev/null && [ -n "${DISPLAY:-}" ]; then
    Xephyr "$DISP" -screen 1024x768 -ac > "$ART/xephyr.log" 2>&1 &
else
    Xvfb "$DISP" -screen 0 1024x768x24 > "$ART/xvfb.log" 2>&1 &
fi
XPROG=$!
sleep 1.5

# --- the app, off every session bus ---
env -u DBUS_SESSION_BUS_ADDRESS XDG_RUNTIME_DIR="$RT" DISPLAY="$DISP" \
    NO_AT_BRIDGE=1 "$BIN" \
    > "$ART/app.log" 2>&1 &
APP=$!
cleanup() { kill "$APP" "$MOCK" "$XPROG" 2> /dev/null || true; }
trap cleanup EXIT

wait_for() {  # wait_for <window-name> <tries>
    local id="" i
    for i in $(seq 1 "$2"); do
        id=$(xdotool search --name "$1" | head -1)
        [ -n "$id" ] && { echo "$id"; return 0; }
        sleep 1
    done
    echo "no window named '$1'" >&2
    return 1
}

# AE between the same crop of two screenshots.  IM7 prints AE as a decimal
# ("7104.35 (0.009)"); keep the integer part.  `magick compare` exits
# non-zero when the images differ, and the script runs with pipefail — the
# `|| true` keeps that out of the pipeline's status.
cropdiff() {
    local out
    out=$(magick compare -metric AE \
        <(magick "$1" -crop "$3" +repage png:-) \
        <(magick "$2" -crop "$3" +repage png:-) null: 2>&1 || true)
    printf '%s\n' "$out" | awk '$1 ~ /^[0-9.]+$/ {printf "%d\n", $1; exit}'
}

export DISPLAY="$DISP"
W=$(wait_for "Nextcloud Album Sync" 10)

# Type the share link.
xdotool windowfocus "$W"
xdotool mousemove 250 86 click 1
sleep 1
xdotool type --delay 45 "http://127.0.0.1:$PORT/apps/memories/a/e2e-token"
sleep 1

# Pick the target folder in the in-session chooser.  Synthetic typing into
# the location entry drops characters under load, so verify the chooser
# actually closed and retry slower on failure.
xdotool mousemove 97 130 click 1
for delay in 150 300 600; do
    D=$(wait_for "Select a Folder" 15)
    xdotool windowfocus "$D"
    xdotool key ctrl+a
    xdotool key Delete
    sleep 0.3
    xdotool type --delay "$delay" "$TARGET"
    sleep 0.4
    xdotool key Return
    sleep 1.5
    if ! xdotool search --name "Select a Folder" | grep -q .; then
        break
    fi
    # Failed attempt: dismiss any error popup, then retry slower.
    xdotool key Escape
    sleep 0.5
done

# --- run the sync; capture the idle, busy and finished states ---
import -window root "$ART/00-idle.png"
xdotool mousemove 81 186 click 1
sleep 2
import -window root "$ART/01-busy.png"
sleep 5
import -window root "$ART/02-finished.png"

# --- assertions ---
for f in sunset.jpg:524288 beach.jpg:786432 notes.txt:2048; do
    name=${f%%:*}; size=${f##*:}
    [ -f "$TARGET/$name" ] || { echo "MISSING $name in $TARGET" >&2; exit 1; }
    got=$(stat -c %s "$TARGET/$name")
    [ "$got" = "$size" ] || { echo "$name: expected $size bytes, got $got" >&2; exit 1; }
done
if grep -q "focus-out" "$ART/app.log"; then
    echo "Gtk-WARNING focus-out in app.log (refresh loop stole focus)" >&2
    exit 1
fi

# --- inputs greyed out while the sync runs, re-enabled after ---
# The busy capture must differ from idle in the share-link entry and the
# folder button (disabled rendering); the finished capture must show them
# enabled again.  Measured disabled difference: ~640 changed pixels in the
# entry, ~310 in the button; thresholds keep a wide margin and stay above
# the caret noise.  The entry's re-enable check is idle-vs-finished (both
# enabled, same text); the button's is busy-vs-finished, because the button
# still holds keyboard focus (focus ring) in the idle capture — the ring is
# a capture artefact, not a state difference.
ENTRY="450x16+34+84"
FOLDER="124x24+33+129"
e_busy=$(cropdiff "$ART/00-idle.png" "$ART/01-busy.png" "$ENTRY")
e_done=$(cropdiff "$ART/00-idle.png" "$ART/02-finished.png" "$ENTRY")
f_busy=$(cropdiff "$ART/00-idle.png" "$ART/01-busy.png" "$FOLDER")
f_back=$(cropdiff "$ART/01-busy.png" "$ART/02-finished.png" "$FOLDER")
[ "${e_busy:-0}" -gt 300 ] || { echo "share-link entry not greyed out while busy (AE $e_busy)" >&2; exit 1; }
[ "${f_busy:-0}" -gt 60 ] || { echo "folder button not greyed out while busy (AE $f_busy)" >&2; exit 1; }
[ "${e_done:-999999}" -lt 100 ] || { echo "share-link entry not re-enabled after the run (AE $e_done)" >&2; exit 1; }
[ "${f_back:-0}" -gt 60 ] || { echo "folder button not re-enabled after the run (AE $f_back)" >&2; exit 1; }

echo "E2E ok — screenshots and logs in $ART"