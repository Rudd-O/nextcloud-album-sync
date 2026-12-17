#!/usr/bin/env bash
# Headless end-to-end run of the GTK4 edition: a nested X session (Xephyr
# when there is a desktop to nest into, otherwise Xvfb), a mock Memories
# server, and the app driven with xdotool while screenshots land in an
# artifacts directory.  Exits non-zero when a step fails.
#
# Usage: scripts/gtk-e2e.sh [artifacts-dir]     (default /tmp/ncas-e2e)
#
# Needs: xdotool, ImageMagick (`import`), Xephyr or Xvfb, python3, and a
# built `target/release/nextcloud-album-sync`.  The click coordinates below
# assume the default 520x400 window without an in-screen heading; re-measure
# them (screenshot + read) when the layout changes — the script fails loudly
# if a click lands nowhere.
set -euo pipefail

REPO=$(cd "$(dirname "$0")/.." && pwd)
ART=${1:-/tmp/ncas-e2e}
RT="$ART/rt"          # empty XDG_RUNTIME_DIR: keeps the app off the
                      # developer session bus, so the folder dialog stays
                      # in-session instead of popping up on a real desktop
TARGET="$ART/target"  # the sync target folder
PORT=${E2E_PORT:-8899}
DISP=${E2E_DISPLAY:-:1}

rm -rf "$ART"
mkdir -p "$RT" "$TARGET"

# --- mock Memories server (plain http; the share-link parser accepts it) --
cat > "$ART/mock_memories.py" <<'PY'
import json
import sys
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

PORT = int(sys.argv[1]) if len(sys.argv) > 1 else 8899
FILES = [(101, "sunset.jpg", 512 * 1024), (102, "beach.jpg", 768 * 1024),
         (103, "notes.txt", 2 * 1024)]
CHUNK, DELAY = 16 * 1024, 0.05  # ~320 KiB/s: visible progress


class Handler(BaseHTTPRequestHandler):
    def log_message(self, fmt, *args):
        print("%s %s" % (self.command, self.path), flush=True)

    def _json(self, obj):
        body = json.dumps(obj).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        path = self.path.split("?", 1)[0]
        if path == "/apps/memories/api/days":
            self._json([{"dayid": 1, "count": len(FILES)}])
        elif path.startswith("/apps/memories/api/days/"):
            ids = [int(i) for i in path.rsplit("/", 1)[1].split(",")]
            self._json([{"fileid": f, "basename": n, "size": s}
                        for f, n, s in FILES] if 1 in ids else [])
        elif path.startswith("/apps/memories/api/stream/"):
            fid = int(path.rsplit("/", 1)[1])
            size = next(s for f, n, s in FILES if f == fid)
            self.send_response(200)
            self.send_header("Content-Length", str(size))
            self.end_headers()
            sent = 0
            while sent < size:
                n = min(CHUNK, size - sent)
                self.wfile.write(b"x" * n)
                sent += n
                time.sleep(DELAY)
        else:
            self.send_response(404)
            self.send_header("Content-Length", "0")
            self.end_headers()


ThreadingHTTPServer(("127.0.0.1", PORT), Handler).serve_forever()
PY
python3 "$ART/mock_memories.py" "$PORT" > "$ART/mock.log" 2>&1 &
MOCK=$!

# --- nested X session ---
if command -v Xephyr > /dev/null && [ -n "${DISPLAY:-}" ]; then
    Xephyr "$DISP" -screen 1024x768 -ac > "$ART/xephyr.log" 2>&1 &
else
    Xvfb "$DISP" -screen 0 1024x768x24 > "$ART/xvfb.log" 2>&1 &
fi
XPROG=$!
sleep 1.5

# --- the app, off every session bus ---
env -u DBUS_SESSION_BUS_ADDRESS XDG_RUNTIME_DIR="$RT" DISPLAY="$DISP" \
    NO_AT_BRIDGE=1 "$REPO/target/release/nextcloud-album-sync" \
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

# Run the sync; capture the busy and finished states.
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
echo "E2E ok — screenshots and logs in $ART"