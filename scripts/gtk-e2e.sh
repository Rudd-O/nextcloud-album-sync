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

cleanup() { kill ${APP:-} ${MOCK:-} ${XPROG:-} 2> /dev/null || true; }
# On failure, ship the artifacts somewhere a developer can read: the agent's
# workspace is invisible from outside the build, and a failed run's screen
# and logs are the only evidence of why.  NCAS_E2E_EXFIL is host:dir (scp,
# what the Jenkins lane sets) or a local dir (for testing).  The trap goes
# up here so even the earliest failures exfil what exists.
exfil() {
    [ "$1" -eq 0 ] && return 0
    [ -n "${NCAS_E2E_EXFIL:-}" ] || return 0
    case "$NCAS_E2E_EXFIL" in
        *:*)
            local host=${NCAS_E2E_EXFIL%%:*} dir=${NCAS_E2E_EXFIL#*:}
            ssh -o BatchMode=yes -o ConnectTimeout=10 "$host" \
                mkdir -p "$dir" 2>/dev/null \
                || { echo "exfil: ssh to $host failed" >&2; return 0; }
            scp -q -o BatchMode=yes -r "$ART" \
                "$NCAS_E2E_EXFIL/failure-$(date +%s)" 2>/dev/null \
                || echo "exfil: scp to $NCAS_E2E_EXFIL failed" >&2 ;;
        *)
            mkdir -p "$NCAS_E2E_EXFIL" \
                && cp -a "$ART" "$NCAS_E2E_EXFIL/failure-$(date +%s)" || true ;;
    esac
}
finish() { local rc=$?; cleanup; exfil "$rc"; exit "$rc"; }
trap finish EXIT

# The app's low-space guard (1 GiB headroom per download, SPEC) rejects
# every file on a target volume that cannot afford it: such a volume lists
# the album fine and downloads nothing, which reads as "MISSING ..." much
# later with no clue why.  Fail here, with the reason, before driving the
# app for nothing.
free_b=$(df -B1 --output=avail "$TARGET" 2>/dev/null | tail -1 | tr -d ' ')
if [ "${free_b:-0}" -lt $((1073741824 + 16777216)) ]; then
    echo "target volume has only ${free_b:-?} bytes free — the app's 1 GiB" >&2
    echo "headroom guard would reject every download on it; pass an" >&2
    echo "artifacts directory on a roomier volume." >&2
    exit 1
fi

# --- mock Memories server (plain http; the share-link parser accepts it) --
python3 "$REPO/scripts/mock-memories.py" "$PORT" > "$ART/mock.log" 2>&1 &
MOCK=$!
# The app must be able to reach the mock before anything is driven: a mock
# that died at bind time (port taken) or a refused connection shows up here
# with the mock's own traceback, instead of as an empty target folder much
# later.
mock_code=""
for _ in $(seq 1 10); do
    mock_code=$(curl -s -m 2 -o /dev/null -w '%{http_code}' \
        "http://127.0.0.1:$PORT/apps/memories/api/days" 2>/dev/null || true)
    [ "$mock_code" = 200 ] && break
    sleep 0.5
done
if [ "$mock_code" != 200 ]; then
    echo "mock not reachable on 127.0.0.1:$PORT (http '$mock_code'); mock log:" >&2
    cat "$ART/mock.log" >&2 || true
    exit 1
fi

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
# The typed link must be in the entry: an entry that never took the text
# leaves Synchronize disabled, and the run then fails as an empty target
# folder with no clue why.  Verify by pixel (the filled entry's text trims
# wide; an empty one to a sliver) and retry once.
url_width() { magick "$ART/.url.png" -crop 440x14+39+85 +repage -colorspace Gray \
    -threshold 45% -trim -format '%w' info: 2>/dev/null || echo 0; }
import -window root "$ART/.url.png"
urlw=$(url_width)
if [ "${urlw:-0}" -lt 100 ]; then
    xdotool mousemove 250 86 click 1
    sleep 0.5
    xdotool type --delay 90 "http://127.0.0.1:$PORT/apps/memories/a/e2e-token"
    sleep 1
    import -window root "$ART/.url.png"
    urlw=$(url_width)
fi
[ "${urlw:-0}" -ge 100 ] || {
    echo "the share link never landed in the entry (trim width ${urlw:-?}) —" \
         "screen kept at $ART/.url.png" >&2
    exit 1; }

# Pick the target folder in the in-session chooser.  Synthetic typing into
# the location entry drops characters under load, so verify the chooser
# actually closed and retry slower on failure.
xdotool mousemove 97 130 click 1
for delay in 150 300 600; do
    D=$(wait_for "Select a Folder" 15)
    xdotool windowfocus "$D"
    # GTK's "type a path" accelerator: opens and focuses the location entry
    # whatever the chooser's default focus is (a Fedora agent's chooser left
    # the entry unfocused, and every typed path went nowhere).
    xdotool key ctrl+l
    sleep 0.3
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
# The retry ladder ends silently when the chooser never accepted the path;
# without this the run walks on to click Synchronize against a modal dialog
# and fails as an empty target folder much later.
if xdotool search --name "Select a Folder" | grep -q .; then
    import -window root "$ART/chooser-fail.png"
    echo "the folder chooser never accepted $TARGET" \
         "(screen kept at $ART/chooser-fail.png)" >&2
    exit 1
fi

# --- run the sync; capture the idle, busy and finished states ---
import -window root "$ART/00-idle.png"
xdotool mousemove 81 186 click 1
# Server truth before the captures: the album listing in the mock's log
# proves the click landed and the app listed.  Any GET would not do — the
# reachability probe above writes its own line to the log before the app
# exists.  A miss (coordinates off on this agent's GTK metrics, a dialog
# still up) fails here with the context dumped, instead of as an empty
# target folder three assertions later.
for _ in $(seq 1 30); do
    grep -q "api/days?nopreload" "$ART/mock.log" 2>/dev/null && break
    sleep 1
done
grep -q "api/days?nopreload" "$ART/mock.log" 2>/dev/null || {
    echo "the sync never reached the server — the Synchronize click" >&2
    echo "landed nowhere or a dialog is still up; context:" >&2
    echo "== app.log:"; tail -20 "$ART/app.log" >&2 || true
    echo "== mock.log:"; tail -20 "$ART/mock.log" >&2 || true
    echo "== df:"; df -h "$TARGET" >&2 || true
    exit 1; }
sleep 2
import -window root "$ART/01-busy.png"
# The finished capture waits for the files themselves, not a fixed sleep:
# the engine writes each file once its download completes, so three files
# in the target is the run being done.  On a loaded agent the old fixed
# window could capture "finished" while the sync was still in flight and
# the assertions would read an empty target.
for _ in $(seq 1 60); do
    n=0
    for f in sunset.jpg beach.jpg notes.txt; do
        [ -f "$TARGET/$f" ] && n=$((n + 1))
    done
    [ "$n" -eq 3 ] && break
    sleep 1
done
# The engine writes a file before the UI flips to Finished; a beat keeps the
# finished capture off that frame (capturing it reads as "not re-enabled").
sleep 2
import -window root "$ART/02-finished.png"

# --- assertions ---
for f in sunset.jpg:524288 beach.jpg:786432 notes.txt:2048; do
    name=${f%%:*}; size=${f##*:}
    [ -f "$TARGET/$name" ] || {
        echo "MISSING $name in $TARGET — context:" >&2
        echo "== df:"; df -h "$TARGET" >&2 || true
        echo "== app.log:"; tail -20 "$ART/app.log" >&2 || true
        echo "== mock.log:"; tail -20 "$ART/mock.log" >&2 || true
        exit 1; }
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