#!/usr/bin/env bash
# Headless end-to-end run of the GTK4 edition: a nested X session (Xephyr
# when there is a desktop to nest into, so a human can watch; Xvfb
# otherwise) inside a private D-Bus session, a mock Memories server, and
# the app driven through its AT-SPI accessible tree by
# scripts/gtk-e2e-driver.py — widgets by role and name, text set exactly
# and read back, buttons invoked, disabled/enabled read as the SENSITIVE
# state.  No synthetic keystrokes, no click coordinates, no pixel state
# guessing: the layers that made the xdotool-driven run fragile are gone.
# Screenshots still land in the artifacts dir as human evidence, and the
# mock's log, the target folder and the app's own labels carry the
# assertions.  Exits non-zero when a step fails.
#
# Usage: scripts/gtk-e2e.sh [artifacts-dir]     (default:
#        ${XDG_CACHE_HOME:-$HOME/.cache}/ncas-gtk-e2e)
#        NCAS_GTK_E2E_BIN overrides the app under test (the Jenkins linux
#        lane points it at the lane's release build); E2E_DISPLAY overrides
#        the nested-X display number.
#
# Needs: a session bus (the script re-execs itself under dbus-run-session),
# the at-spi2 stack (at-spi2-core: the registry binary and the
# accessibility.conf the run's own accessibility bus is started from),
# python3 with gi and the Atspi typelib, Xephyr or Xvfb, ImageMagick
# (`import`), xdotool (only for the in-process chooser's Ctrl+L shortcut),
# and a built `target/release/nextcloud-album-sync`.
set -euo pipefail

REPO=$(cd "$(dirname "$0")/.." && pwd)
# The app under test: the lane's release build on the build agent, or a
# local cargo build by default.
BIN=${NCAS_GTK_E2E_BIN:-$REPO/target/release/nextcloud-album-sync}
DRIVER="$REPO/scripts/gtk-e2e-driver.py"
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
URL="http://127.0.0.1:$PORT/apps/memories/a/e2e-token"

# Everything the run activates — the session bus, the portal and its gtk
# backend, the gvfs helpers (the wsdd listeners among them), X, the
# registries — hangs off the session bus, not off this script, so a kill
# list of direct children cannot reach them and they outlive the run as
# orphans.  Run the whole thing as its own session leader: one process
# group then covers the script and everything it starts, and finish() has
# that group reaped a moment after the script exits.
if [ -z "${NCAS_E2E_SETSID:-}" ]; then
    export NCAS_E2E_SETSID=1
    exec setsid bash "$0" "$@"
fi

# The re-exec above made this shell its own process group leader (PID =
# PGID = SID): publish the group number for finish()'s reaper.  The shell
# below the dbus-run-session re-exec is a member of this group but not its
# leader, so its $$ is not the number to kill by.  The leader check keeps
# a hand-set NCAS_E2E_SETSID from publishing the caller's own group.
if [ "$(ps -o pgid= -p $$ | tr -d ' ')" = "$$" ]; then
    export NCAS_E2E_PGID=$$
fi

# AT-SPI needs one session bus shared by the app, the registry and the
# driver; a fresh dbus session also keeps the run off the developer's real
# one.  Re-exek ourselves inside it, once.
if [ -z "${NCAS_E2E_DBUS:-}" ]; then
    export NCAS_E2E_DBUS=1
    exec dbus-run-session -- bash "$0" "$@"
fi

rm -rf "$ART"
mkdir -p "$RT" "$TARGET"

cleanup() { kill ${APP:-} ${MOCK:-} ${XPROG:-} ${REG:-} ${A11Y:-} 2> /dev/null || true; }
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
FINISHED=0
finish() {
    # Read the status FIRST: the guard and the assignment below would
    # otherwise reset $? before it is taken, and a failing run would
    # exit 0 — a green lane over a red e2e.
    local rc=${1:-$?}
    if [ "$FINISHED" = 1 ]; then return 0; fi
    FINISHED=1
    cleanup
    exfil "$rc"
    # The activated helpers are not on the kill list above and outlive us
    # otherwise: they hang off the session bus, and when the bus dies they
    # are reparented, not killed.  The run's whole process group — the one
    # the setsid re-exec created, whose number the leader published — goes
    # down with a detached reaper outside it, a moment after we exit, so
    # the exit code reaches the caller first.  The group number is the
    # leader's $$, not this shell's: this shell is a member, not the leader.
    if [ -n "${NCAS_E2E_PGID:-}" ]; then
        setsid sh -c "sleep 2; kill -TERM -- -$NCAS_E2E_PGID 2>/dev/null; sleep 2; kill -KILL -- -$NCAS_E2E_PGID 2>/dev/null" \
            </dev/null >/dev/null 2>&1 &
        disown 2>/dev/null || true
    fi
    exit "$rc"
}
trap finish EXIT
# bash does not run the EXIT trap on signals it does not trap itself:
# without these, a killed run leaks everything cleanup() would have killed
# (Xvfb, the registries, the mock — the leftovers observed on 2026-12-17).
trap 'finish 143' TERM
trap 'finish 130' INT
trap 'finish 129' HUP

# The app's low-space guard (1 GiB headroom per download, SPEC) rejects
# every file on a target volume that cannot afford it: such a volume lists
# the album fine and downloads nothing, which reads as "MISSING ..." much
# later with no clue why.  Fail here, with the reason, before driving the
# app for nothing.
free_b=$(df -B1 --output=avail "$TARGET" 2>/dev/null | tail -1 | tr -d ' ')
# Sanitised rather than defaulted inside the test: a df hiccup must not turn
# into a shell syntax error at the check (an agent run reported
# "[: missing ']'" here).  1 GiB headroom plus a margin for the artifacts.
case "$free_b" in
    (*[!0-9]*|"") free_b=0 ;;
esac
NEED_B=1090519040
if [ "$free_b" -lt "$NEED_B" ]; then
    echo "target volume has only ${free_b:-?} bytes free — the app's 1 GiB" >&2
    echo "headroom guard would reject every download on it; pass an" >&2
    echo "artifacts directory on a roomier volume." >&2
    exit 1
fi

# --- mock Memories server (plain http; the share-link parser accepts it) --
# The chunk delay keeps a run in flight long enough for the busy capture
# and the disabled-input oracle to see it (the android suite uses the same
# throttle for the same reason).
python3 "$REPO/scripts/mock-memories.py" "$PORT" 127.0.0.1 0.2 \
    > "$ART/mock.log" 2>&1 &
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

# --- the AT-SPI stack, owned by the run: the accessibility bus and the
# --- registry.  The a11y bus is normally D-Bus-activated (org.a11y.Bus ->
# --- at-spi-bus-launcher), but that path depends on the host's session
# --- plumbing — a user systemd manager, a launcher binary that execs — and
# --- a bare agent has neither in a form this run can use (the Jenkins agent
# --- answered the activation with "Permission denied").  So start the bus
# --- by hand exactly as the launcher would: dbus-daemon with the distro's
# --- accessibility config, and point every AT-SPI client at it with
# --- AT_SPI_BUS_ADDRESS, which libatspi honours.  The activation
# --- environment carries the address to processes the bus starts later (the
# --- portal and its gtk backend), so a portal-shaped folder chooser is
# --- reachable as well.
A11Y_CONF=/usr/share/defaults/at-spi2/accessibility.conf
[ -f "$A11Y_CONF" ] || {
    echo "no $A11Y_CONF — install at-spi2-core" >&2; exit 1; }
REG_BIN=$(command -v at-spi2-registryd 2>/dev/null \
    || echo /usr/libexec/at-spi2-registryd)
[ -x "$REG_BIN" ] || {
    echo "no at-spi2 registry binary — install at-spi2-core" >&2; exit 1; }
dbus-daemon --config-file="$A11Y_CONF" --print-address \
    > "$ART/a11y.addr" 2> "$ART/a11y.log" &
A11Y=$!
for _ in $(seq 1 20); do
    [ -s "$ART/a11y.addr" ] && break
    sleep 0.5
done
A11Y_ADDR=$(cat "$ART/a11y.addr" 2>/dev/null || true)
[ -n "$A11Y_ADDR" ] || {
    echo "the accessibility bus never published an address:" >&2
    cat "$ART/a11y.log" >&2 || true
    exit 1; }
export AT_SPI_BUS_ADDRESS="$A11Y_ADDR"
dbus-update-activation-environment AT_SPI_BUS_ADDRESS "$A11Y_ADDR" \
    > /dev/null 2>&1 || true
# The registry itself has no D-Bus activation file: start it by hand too.
"$REG_BIN" > "$ART/registry.log" 2>&1 &
REG=$!

# --- nested X session: Xephyr into the desktop when there is one (a human
# --- can watch the run), Xvfb otherwise (CI, bare consoles) ---
if command -v Xephyr > /dev/null && [ -n "${DISPLAY:-}" ]; then
    Xephyr "$DISP" -screen 1024x768 -ac > "$ART/xephyr.log" 2>&1 &
else
    Xvfb "$DISP" -screen 0 1024x768x24 > "$ART/xvfb.log" 2>&1 &
fi
XPROG=$!
sleep 1.5
# Screenshots and the driver's one synthetic shortcut key need the nested
# display in our own environment (the lane clears DISPLAY).  After the
# Xephyr/Xvfb choice above, which keys off whether one was set.
export DISPLAY="$DISP"

# --- the app, off every session bus but the run's own ---
env XDG_RUNTIME_DIR="$RT" DISPLAY="$DISP" "$BIN" \
    > "$ART/app.log" 2>&1 &
APP=$!

drv() { python3 "$DRIVER" "$@"; }
fail() { echo "$1" >&2; exit 1; }

drv wait-app || fail "the app's window never appeared on the desktop"

# Fresh-state oracle: nothing granted, so Synchronize is disabled and the
# folder label says so.
[ "$(drv sync-state)" = "disabled" ] \
    || fail "fresh state wrong: Synchronize already enabled"
drv labels | grep -q "no folder selected" \
    || fail "fresh state wrong: the folder label does not say the app has no folder"

# --- drive the run the way a person would, minus the fragile parts ---
drv set-url "$URL" || fail "the share link did not land in the entry"
[ "$(drv url)" = "$URL" ] || fail "the share-link entry reads back wrong"

# Grant the folder, retrying the whole sequence: the portal backend may
# still be coming up when the first press lands (the app then reports "No
# such interface org.freedesktop.portal.FileChooser" and no dialog opens),
# and confirming a dialog whose tree was still settling can close it
# without the app adopting — a person would just pick again.
adopted=0
for attempt in 1 2 3 4; do
    drv choose-folder > /dev/null 2>&1 || true
    chooser_open=0
    for _ in 1 2 3; do
        if drv chooser-ready 10; then chooser_open=1; break; fi
        sleep 2
        drv choose-folder > /dev/null 2>&1 || true
    done
    [ "$chooser_open" -eq 1 ] || {
        sleep 2
        continue
    }
    drv chooser-set-path "$TARGET" || continue
    drv chooser-confirm || continue
    drv chooser-gone || continue
    if ! drv labels 2>/dev/null | grep -q "no folder selected"; then
        adopted=1
        break
    fi
    sleep 1
done
if [ "$adopted" -ne 1 ]; then
    drv dump > "$ART/desktop.txt" 2>/dev/null || true
    fail "the folder was never adopted (desktop: see $ART/desktop.txt)"
fi
[ "$(drv sync-state)" = "enabled" ] \
    || fail "Synchronize still disabled with link and folder in place"

# --- run the sync; capture the idle, busy and finished states ---
import -window root "$ART/00-idle.png"
drv invoke-sync || fail "Synchronize could not be invoked"
sleep 1
import -window root "$ART/01-busy.png"
# Server truth before the captures: the album listing in the mock's log
# proves the press landed and the app listed.  Any GET would not do — the
# reachability probe above writes its own line to the log before the app
# exists.
for _ in $(seq 1 30); do
    grep -q "api/days?nopreload" "$ART/mock.log" 2>/dev/null && break
    sleep 1
done
grep -q "api/days?nopreload" "$ART/mock.log" 2>/dev/null \
    || fail "the sync never reached the server — Synchronize did nothing"
# The busy capture must show the run in flight: the inputs lose their
# SENSITIVE state while it runs and regain it after (state, not pixels).
[ "$(drv sync-state)" = "disabled" ] \
    || fail "Synchronize not disabled while the run is busy"
[ "$(drv entry-state)" = "insensitive" ] \
    || fail "the share-link entry not greyed out while busy"

# The finished capture waits for the files themselves, not a fixed sleep:
# the engine writes each file once its download completes, so three files
# in the target is the run being done.
for _ in $(seq 1 60); do
    n=0
    for f in sunset.jpg beach.jpg notes.txt; do
        [ -f "$TARGET/$f" ] && n=$((n + 1))
    done
    [ "$n" -eq 3 ] && break
    sleep 1
done
# The engine writes a file before the UI flips to Finished; a beat keeps the
# finished capture off that frame.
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
[ "$(drv sync-state)" = "enabled" ] \
    || fail "Synchronize not re-enabled after the run"
[ "$(drv entry-state)" = "sensitive" ] \
    || fail "the share-link entry not re-enabled after the run"
# The finished screen's counts line (the shared status_line) proves the
# run reported itself; the mock log and the target folder carry the
# stronger proof.
drv labels | grep -q "file(s)" \
    || fail "no counts line on the finished screen"
# The finished result describes the last run for the inputs as they were:
# changing the share link must clear the result and the progress area
# (session.clear_results / SyncViewModel.stale), so the counts line must
# be gone a moment later.  Polled: the accessible tree trails the repaint
# by a frame or two.
drv set-url "${URL}edited" || fail "the share link could not be changed"
cleared=0
for _ in 1 2 3 4 5 6 7 8 9 10; do
    sleep 1
    if ! drv labels | grep -q "file(s)"; then cleared=1; break; fi
done
import -window root "$ART/03-cleared.png"
if [ "$cleared" != 1 ]; then
    drv labels > "$ART/labels-after-change.txt" 2>/dev/null || true
    fail "the previous run's result survived a share-link change"
fi
if grep -q "focus-out" "$ART/app.log"; then
    echo "Gtk-WARNING focus-out in app.log (refresh loop stole focus)" >&2
    exit 1
fi
# The mock log is the oracle for what the server saw: the listing proves
# the run reached it, the streams prove the download (a run against an
# unchanged target folder is an incremental no-op without streams — a
# success, not a failure; the target starts empty, so this run downloads).
mocklog=$(cat "$ART/mock.log" 2>/dev/null || true)
case "$mocklog" in
    *"/api/stream/"*) echo "run downloaded the album (streams in the mock log)" ;;
    *)                echo "run was an incremental no-op — target already up to date" ;;
esac

echo "E2E ok — screenshots and logs in $ART"