# Android.md — remote Android testing on the Waydroid VM

Paths in this document are relative to the repository root.

How to run, watch and drive the Android (Waydroid) side on the Qubes VM
`android-app-tester` from a development machine, so the Android app in this
repository can be tested end to end. Every procedure below was verified on
2026-12-16 against the live VM unless marked otherwise. The VM itself is built
from the community guide *Waydroid template* (Qubes forum, topic 23356); a
condensed reference of that guide, including its troubleshooting notes, is at
the end of this document.

## Topology

- `android-app-tester` is a Qubes AppVM (Debian 13) based on the community
  waydroid template. It is reached from the development machine only through
  `bombshell-client` (qrexec service `qubes.VMShell`). The development machine
  is **not** dom0.
- Inside the VM: Waydroid 1.6.3 running rootless (session user `user`,
  uid 1000), an LXC container on the bridge `waydroid0`
  (192.168.240.0/24; the container holds 192.168.240.112), Android 13 with the
  MAINLINE vendor image.
- Display chain: Xorg `:0` (Qubes GUI agent) → nested `sway` (wlroots with the
  X11 backend, one X window titled `wlroots - X11-1`) →
  `WAYLAND_DISPLAY=wayland-1` → the Waydroid surface. The window is currently
  1024x768 and the Android surface fills it 1:1, so window coordinates and
  Android logical pixels coincide.
- `user` has **no passwordless sudo** on the VM, and the VM has **no netvm**:
  no internet inside the VM nor inside the container.
- Present in the VM: `sway`, `swaymsg`, `xdotool`, `xwininfo`, `xprop`,
  ImageMagick (`import`, `convert`), `python3`, `base64`, `waydroid`.
  Absent: `adb`, `grim`, `ydotool`, `wtype`.

## bombshell-client semantics

- Invocation: `bombshell-client <vm> <cmd> <arg> ...`. The arguments arrive on
  the remote side as an argv list and are executed **without a shell**: wrap
  pipes, redirections, globs and loops in `sh -c '...'`.
- stdout is relayed back and stdin is relayed in; both are binary safe (a
  4 KiB random blob pushed through `tee` matched md5 on both ends). stderr is
  relayed too.
- bombshell-client ignores SIGTERM; cap it with `timeout -s KILL` or the
  leftovers need SIGKILL.
- Everything runs as `user`.
- Because stdout carries payloads (images, base64), never let any other
  command in the same `sh -c` write to stdout: it corrupts the payload.
- Capture one-liner (see *Seeing the screen*):

      bombshell-client android-app-tester sh -c \
        'DISPLAY=:0 import -window <id> /tmp/s.png && base64 -w0 /tmp/s.png' \
        | base64 -d > shot.png

## Starting and stopping the Android session

- `/opt/bin/sway-waydroid.sh` (app-menu entry `Waydroid-Sway`) starts `sway`
  and `waydroid first-launch`, then waits while the X window
  `wlroots - X11-1` exists. When that window closes the script stops the
  waydroid session and kills its process tree. **Closing the wlroots window
  tears everything down** — do not close it while testing.
- Start it from here with
  `bombshell-client android-app-tester /opt/bin/sway-waydroid.sh`; the command
  lives for the whole session, so run it in the background.
- If nothing is displayed, debug output (forum troubleshooting #1):

      bombshell-client android-app-tester sh -c \
        'sed "s|&>/dev/null||g" /opt/bin/sway-waydroid.sh | source /dev/stdin'

## Seeing the screen

1. Find the window id (it changes every boot). On this sway build
   `xdotool search --name wlroots` returns nothing — the wlroots X11 backend
   does not publish the name where xdotool matches it — so parse xwininfo:

       W=$(DISPLAY=:0 xwininfo -root -tree 2>/dev/null \
             | sed -n 's/^[[:space:]]*\(0x[0-9a-f]*\) "wlroots.*/\1/p' | head -1)
2. Capture: `DISPLAY=:0 import -window <id> /tmp/shot.png`.
3. Fetch: `bombshell-client android-app-tester base64 -w0 /tmp/shot.png |
   base64 -d > shot.png`, or use the one-liner above.

The capture is the window size (1024x768 at the time of writing) and equals
the Android screen one-to-one; tap coordinates below are in those pixels.

## Manipulating the screen

- **Tap** (verified):

      DISPLAY=:0 xdotool mousemove --window <id> X Y click 1

- **Swipe / drag** (same XTEST pointer path as tap; not separately verified on
  2026-12-16 — a drag that starts on the on-screen keyboard is
  indistinguishable from key presses; verify on first use):

      DISPLAY=:0 xdotool mousemove --window <id> X1 Y1
      DISPLAY=:0 xdotool mousedown 1
      DISPLAY=:0 xdotool mousemove --window <id> X2 Y2
      DISPLAY=:0 xdotool mouseup 1

- **Keyboard** (verified): first fix the keymap, then focus, then type.

      DISPLAY=:0 setxkbmap us
      DISPLAY=:0 xdotool windowfocus <id>
      DISPLAY=:0 xdotool type 'some text'

  The VM's X keymap ships as `us` + `colemak`. `xdotool type` translates
  keysyms to keycodes through the X keymap, while sway/wlroots decodes the
  resulting keycodes as QWERTY; with the colemak variant left in place the
  word `hello` arrived as `hkkuu;`. `setxkbmap us` removes the mismatch.
  `windowfocus` is required because keyboard events go to the X window that
  holds input focus, and tapping the window does not set it.
- **Special keys**: `Escape` and `Home` arrive as text-editing keys, not as
  Android back/home. The guest's nav strip shows a single centered back
  triangle (≈ (512,741) in the 1024x768 layout) — no home/recents glyphs.
  Synthetic clicks on it do reach Android (2026-12-17: with the soft
  keyboard open one click hides it; with the app in foreground and no
  keyboard open the same click finishes the activity to the launcher).
  An earlier note here claimed they never reach Android — wrong: the
  relaunch-state test had the soft keyboard open, so its back tap only
  dismissed the keyboard and the activity survived. Edge swipes for
  gesture-nav back still do not reach Android. Verify back behaviour from
  the code (no `BackHandler`: the default activity finish applies) or on a
  real device.
- **`waydroid app launch` and `waydroid app intent` hide the system UI
  by design**: both write the Android secure setting `policy_control` —
  `immersive.status=*` (status bar gone) or `immersive.full=*` (status
  and nav gone) when `persist.waydroid.multi_windows` is true —
  globally and persistently until reset
  (`/usr/lib/waydroid/tools/actions/app_manager.py`). The
  multi-window property also exposes each activity as its own Wayland
  surface (`app_id waydroid.<package>`), which sway's tiling layout
  arranges side by side; `swaymsg for_window "[app_id=\"^waydroid.\"]
  fullscreen enable"` (plus the same command without `for_window` for
  existing surfaces, `SWAYSOCK` from `/run/user/1000/sway-ipc*.sock`)
  stacks them fullscreen instead. A clean boot carries no policy, so
  the chrome is alive until the first CLI launch: manual opens keep it,
  CLI opens kill it, and taps on the "missing" nav buttons did nothing
  because the buttons were gone.
- **Reset without reboot**: `waydroid show-full-ui` writes
  `policy_control=null*` and expands/collapses the status bar; the
  three-button nav and the shade return (verified on 2026-12-16). For
  chrome-faithful runs launch apps by tapping the UI, never via the
  CLI; CLI launches stay fine for sync-function tests where the bars do
  not matter. Verified end to end: `show-full-ui`, tap the app icon in
  the drawer — chrome present with our app foregrounded — then the
  real back button exits to the launcher with chrome still present. `waydroid app list` enumerates LAUNCHER-category apps
  only, so a missing launcher entry there proves nothing. Leave an app
  with `waydroid app launch <package>`; reset the guest with
  `waydroid session stop` and `start`.
- Android-side input layout, if a different physical layout is ever needed:
  Settings → Languages & input → Physical keyboard → `wayland_keyboard`, add
  layouts, switch with Ctrl+Space (forum tip).

## waydroid CLI without root

Works as `user`: `waydroid status`, `waydroid app list`, `app install`,
`app remove`, `app launch`, `app intent`, `waydroid prop get`.

Refuses with "needs root access": `waydroid shell`, `waydroid logcat`,
`waydroid bugreport`. `waydroid prop set` was not tested as `user`.

There is no passwordless sudo on the VM; a human with the VM's root password
can run the three refused actions.

## The app under test

- Package id: `com.ruddo.nextcloudalbumsync` (android/app/build.gradle.kts).
- Build locally: `cd android && ./gradlew assembleDebug` produces
  `android/app/build/outputs/apk/debug/app-debug.apk`.
- Transfer to the VM (binary-safe stdin):

      cat android/app/build/outputs/apk/debug/app-debug.apk \
        | bombshell-client android-app-tester tee /home/user/app-debug.apk

  and always compare `md5sum` on both ends against the file as it is at push
  time (a concurrent build can replace it mid-session); 13,750,417 bytes take
  ~20 s and the md5s match. Without dom0 there is no faster route:
  `qvm-copy-to-vm` refuses from a non-dom0 machine.
- Install (not root-gated):

      bombshell-client android-app-tester waydroid-install-apk /home/user/app-debug.apk

  (`waydroid-install-apk` is a one-line wrapper around
  `waydroid app install`; `waydroid app install <path>` works directly too.)
- Launch (verified with `org.lineageos.jelly`):

      bombshell-client android-app-tester waydroid app launch com.ruddo.nextcloudalbumsync

  Both install and launch are **silent on success** — no output, exit 0;
  confirm with `waydroid app list` and a capture, not with their output.

- Observe and drive with the capture/tap/keyboard recipes above; type into
  the app's URL field through the keyboard path above.
- Clean restart without root: `waydroid app remove com.ruddo.nextcloudalbumsync`
  followed by install (wipes app data). `am force-stop` needs root
  (`sudo waydroid shell am force-stop …`) or adb once it works (below).

## android-e2e.sh

`scripts/android-e2e.sh` drives the whole flow on the VM headlessly:
`NCAS_ANDROID_E2E_VM=<bombshell vm>` names the VM; the mock Memories
server (`scripts/mock-memories.py`, shared with `scripts/gtk-e2e.sh`) is
pushed into the VM and started there — there is no network between the
build machine and the VM — listening on an unprivileged port (`E2E_PORT`,
default 8899) that needs the one firewall rule from *Networking* to be
reachable from the container; the debug APK is built, pushed, installed
and launched; the app's data is wiped first, so every run starts as a
fresh install; the run waits for a rendered, stable UI before tapping
anything, then drives the app the way a person would: Choose, create a
new folder in the system picker (CREATE NEW FOLDER, type the name, OK —
the picker lands inside it), USE THIS FOLDER, ALLOW on the grant dialog
(its vertical position varies, so the script locates its grey band by
row means and taps the button inside it), type the share link (us
keymap, `windowfocus`, one back tap to hide the soft keyboard),
Synchronize; then it changes folder through the picker again (a second,
distinct new folder), re-syncs, and checks on disk that both folders
hold the album — the change copies, it does not move.  The fresh, typed,
busy and finished screens land in `/tmp/ncas-android-e2e` and the run
fails loudly when a step does not land (pixel probes on the button, the
mock log proves the download — a hung listing also looks "settled", so
settling alone proves nothing).  The busy capture is also probed for the
disabled inputs — the share-link field's text brightness and the folder
button's pill colour — and the finished one for their re-enabling.
The VM needs Waydroid and one firewall rule for the
mock's port — container traffic to VM-local services is dropped outside
ports 53/67 (see *Networking*).  The script starts the session itself
when it is down (detached `/opt/bin/sway-waydroid.sh`, per *Starting and
stopping the Android session*) and waits for the wlroots window; a VM
without that launcher needs its session started by hand.  The firewall
rule is added by the script itself when missing, which needs passwordless
sudo on the VM; without sudo the rule is assumed in place by hand:
`sudo nft add rule ip qubes waydroid-input iifname "waydroid0" tcp
dport <port> accept` — ephemeral until a reboot or service restart.  The disk oracle reads the tree where it physically
lives, `~/.local/share/waydroid/data/media/0/<folder>` on the VM (the
container's `/data` is rbind-mounted from there), owned by Android uids,
so that check needs passwordless sudo.  `E2E_PORT` and
`NCAS_ANDROID_E2E_HOST` override port and address.
The suite is opt-in: without `NCAS_ANDROID_E2E_VM` it skips instead of
failing, and the Jenkins pipeline does not run it.  The busy window is
kept wide with `E2E_DELAY` (the per-16-KiB-chunk pause, default 0.2 s
here — ~80 KiB/s), so a run cannot finish before the busy capture.
Two further hardenings born of hung runs: the APK push is bounded (a
clogged qrexec channel used to hang it forever — it was the one remote
call without a timeout), and the busy shot is timed off the mock's first
stream request instead of a fixed sleep, so a missed tap or a stale
screen surfaces as a timeout there rather than a confusing pixel failure
further down.

## File transfer to and from Android

- Canonical directory (waydroid + forum), which is Android's `/sdcard` for
  user 0:

      /home/user/.local/share/waydroid/data/media/0/
- As of 2026-12-16 that tree is `drwxrwx--- 1023:1023`, so `user` cannot write
  into it. One-time fix by a human with root on the VM (an ACL keeps Android's
  ownership intact):

      sudo setfacl -R -m u:user:rwx -m d:u:user:rwx \
        /home/user/.local/share/waydroid/data/media

- Then, as `user`:

      cat photo.jpg | bombshell-client android-app-tester tee \
        /home/user/.local/share/waydroid/data/media/0/photo.jpg

      bombshell-client android-app-tester base64 -w0 \
        /home/user/.local/share/waydroid/data/media/0/photo.jpg | base64 -d > photo.jpg

- Alternatives: shared folders per the waydroid docs (needs root to mount), or
  `adb push`/`adb pull` once adb works (below).

## adb: current state, and the tunnel recipe

- The container's adbd (`/apex/com.android.adbd/bin/adbd`, host uid 2000)
  listens on 192.168.240.112:5555 — TCP accepts there while every other port
  refuses — but it never answers the ADB CNXN handshake: a raw python probe
  times out, and a real adb 1.0.41 client reaches the device only as
  `offline`. The adbd process sits in state S (sleeping), wchan 0.
- On ordinary waydroid hosts `adb connect 192.168.240.112` works out of the
  box (quoted from the forum thread), so this is an anomaly of this VM, not a
  protocol problem.
- Transport recipe (proven; the handshake still fails on the adbd side): run
  a local listener that relays every TCP connection through bombshell to a
  small python relay inside the VM, which dials adbd:

      python3 adbtunnel.py 15555 android-app-tester 192.168.240.112
      adb connect 127.0.0.1:15555

  The listener accepts connections on 127.0.0.1:15555 and, per connection,
  spawns `bombshell-client <vm> python3 -c <relay>`; bombshell's stdin/stdout
  relay carries the bytes. Both halves are plain python3 with no dependencies
  (keep a copy; `/tmp` does not survive):

      #!/usr/bin/env python3
      """Local ADB tunnel for the Waydroid VM.

      The Waydroid container's adbd (192.168.240.112:5555) is only reachable
      from inside the VM, and the VM has no route back to this machine.  This
      listener accepts TCP connections on 127.0.0.1:PORT and relays each one,
      byte for byte, through `bombshell-client <vm> python3 -c <relay>`
      (bombshell relays stdin and stdout of the remote command) to a tiny
      relay inside the VM that dials adbd.

      Usage: python3 adbtunnel.py [port] [vm] [container-ip]
      """
      import socket
      import subprocess
      import sys
      import threading

      PORT = int(sys.argv[1]) if len(sys.argv) > 1 else 15555
      VM = sys.argv[2] if len(sys.argv) > 2 else "android-app-tester"
      CONTAINER = sys.argv[3] if len(sys.argv) > 3 else "192.168.240.112"

      # Runs inside the VM: pipe stdin <-> adbd socket.
      RELAY = (
          "import socket,sys,threading\n"
          "s=socket.create_connection(('%s',5555),10)\n"
          "def pump(a,b):\n"
          "    try:\n"
          "        while True:\n"
          "            d=a.read(65536)\n"
          "            if not d: break\n"
          "            b.write(d)\n"
          "            b.flush()\n"
          "    except Exception:\n"
          "        pass\n"
          "    finally:\n"
          "        try: b.close()\n"
          "        except Exception: pass\n"
          "threading.Thread(target=pump,args=(sys.stdin.buffer,s),daemon=True).start()\n"
          "pump(s,sys.stdout.buffer)\n" % CONTAINER
      )


      def pump(src, dst):
          try:
              while True:
                  d = src.read(65536)
                  if not d:
                      break
                  dst.write(d)
                  dst.flush()
          except Exception:
              pass
          finally:
              try:
                  dst.close()
              except Exception:
                  pass


      def handle(conn, addr):
          print("[tunnel] connection from %s" % (addr,), flush=True)
          try:
              p = subprocess.Popen(
                  ["bombshell-client", VM, "python3", "-c", RELAY],
                  stdin=subprocess.PIPE,
                  stdout=subprocess.PIPE,
                  stderr=subprocess.DEVNULL,
              )
          except OSError as e:
              print("[tunnel] cannot launch bombshell: %s" % (e,), flush=True)
              conn.close()
              return
          t = threading.Thread(target=pump, args=(conn, p.stdin), daemon=True)
          t.start()
          pump(p.stdout, conn)
          p.terminate()
          conn.close()
          print("[tunnel] connection closed", flush=True)


      def main():
          srv = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
          srv.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
          srv.bind(("127.0.0.1", PORT))
          srv.listen(4)
          print("[tunnel] listening on 127.0.0.1:%d -> %s %s:5555"
                % (PORT, VM, CONTAINER), flush=True)
          while True:
              conn, addr = srv.accept()
              threading.Thread(target=handle, args=(conn, addr),
                               daemon=True).start()


      if __name__ == "__main__":
          main()
- Attempts to unblock, in order: toggle Settings → System → Developer options
  → USB debugging on the device; with root check `getprop service.adb.tcp.port`
  and the adbd process; restart the container (`sudo waydroid container stop`
  / `start`).
- If adb wakes up, prefer it over the X11 path for `input text`,
  `screencap -p`, `logcat`, `push`, `pull` and `install`. If it never does,
  logcat stays a human-with-root action (`sudo waydroid logcat`); everything
  else in this document covers app testing without it.

## Networking

- As of the evening of 2026-12-16 the VM has a netvm: default route via
  10.250.4.4 on eth0 (10.137.0.32/32), and `curl http://example.com` from the
  VM succeeds. All captures taken earlier the same day predate the netvm: the
  VM then had no route beyond `lxcbr0`/`waydroid0` and the browser inside
  Android showed `ERR_NAME_NOT_RESOLVED`.
- `waydroid-firewall.service` is enabled and active on the VM, so container
  traffic can NAT through the VM firewall. Without it, the forum's unit (nft
  rules for Qubes ≥ 4.2, iptables variant for 4.1; both verbatim in the
  reference below) is what makes container internet work.
- The development machine is isolated from the VM: different virtual networks
  (10.250.4.12/32 here vs 10.137.0.32/32 there); the VM pings this machine
  with 100% packet loss, and an HTTP server on this machine stayed unreachable
  from the VM even with the inbound port opened locally. All file movement
  therefore goes through bombshell/qrexec, which needs no networking at all.
- The adb tunnel above is unaffected by any of this: it is VM-internal.
- `waydroid-firewall.service` only accepts container traffic to the VM on
  ports 53 and 67 (tcp/udp): 53 is the VM's own DNS proxy (bound to
  192.168.240.1:53, which is how the container resolves names).  Anything
  else from the container to a VM-local address — bridge address or eth0 —
  is dropped silently: the SYN never arrives and the client hangs.  Neither
  allowed port can serve the e2e mock: 53 is taken by the DNS proxy and 67
  is privileged (a non-root bind fails with EACCES), so the mock listens on
  an unprivileged port and needs this one rule for it — ephemeral until a
  reboot or a service restart:
  `sudo nft add rule ip qubes waydroid-input iifname "waydroid0" tcp dport <port> accept`.

## Waydroid template reference (condensed from the forum thread)

Source: https://forum.qubes-os.org/t/waydroid-template/23356 (by
*apparatus*, with replies by *ludovic*, *brainchild059*, *scales*,
*PostedPortal*, *n1ete*). The VM `android-app-tester` follows this guide.

**Template creation.** Install and update `debian-13-minimal` with the Qubes
Template Manager, clone it as `d13m-waydroid`. In dom0, add the app-menu
entry for qubes based on the template:

    qvm-features d13m-waydroid default-menu-items "Waydroid-Sway.desktop debian-xterm.desktop"

Configure from a root terminal in the template (`qvm-run -u root d13m-waydroid xterm &`).

**Packages.** `sway` (Wayland compositor), `qubes-core-agent-networking`,
`waydroid` from `trixie-backports`, `pipewire-pulse` (required for waydroid),
plus, for the convenience items: `xclip wl-clipboard x11-utils thunar
qubes-core-agent-thunar pip python3-venv build-essential libx11-dev
libxtst-dev curl unzip`. The backports source block:

    Types: deb deb-src
    URIs: http://deb.debian.org/debian
    Suites: trixie-backports
    Components: main
    Enabled: yes
    Signed-By: /usr/share/keyrings/debian-archive-keyring.gpg

**Container must not start in templates.**

    mkdir -p /etc/systemd/system/waydroid-container.service.d
    cat << 'EOF' | tee /etc/systemd/system/waydroid-container.service.d/override.conf > /dev/null
    [Unit]
    ConditionPathExists=!/run/qubes/this-is-templatevm
    EOF

**Initialise.** `waydroid init` (vanilla image) or `waydroid init -s GAPPS`;
through the template proxy:
`https_proxy=http://127.0.0.1:8082 http_proxy=http://127.0.0.1:8082 waydroid init`.
Then in dom0: `qvm-sync-appmenus d13m-waydroid`.

**Clipboard sync between X11 and Wayland.** Build `clipnotify` from
cdown/clipnotify (into `/opt/bin`), install `xclip wl-clipboard`, and have
sway run a sync loop:

    echo "exec /opt/bin/x11-wl-clip.sh" > /etc/sway/config.d/99-x11-wl-clip.conf
    # /opt/bin/x11-wl-clip.sh:
    #!/bin/bash
    x11_wl='while DISPLAY=":0" clipnotify -s clipboard; do xclip -d ":0" -selection clipboard -o | wl-copy; done'
    wl_x11='wl-paste -nw xclip -d ":0" -selection clipboard'
    eval "${x11_wl}" &>/dev/null &
    eval "${wl_x11}" &>/dev/null
    pstree -A -p $$ | grep -Eow "[0-9]+" | xargs kill &>/dev/null

Waydroid also needs `pyclip`: a venv at `/opt/venv/pyclip` with `pip install
pyclip`, plus `PATH` and `PYTHONPATH` exports in `/etc/profile.d/`.

**Firewall for the container** (outbound NAT; systemd oneshot tied to
`waydroid-container.service` and `qubes-iptables.service`). Qubes ≥ 4.2
(nftables):

    ExecStart=/usr/bin/bash -c "if (nft create chain ip qubes waydroid-input) &>/dev/null; then nft add rule ip qubes custom-input jump waydroid-input; fi"
    ExecStart=/usr/bin/bash -c "if (nft create chain ip qubes waydroid-forward) &>/dev/null; then nft add rule ip qubes custom-forward jump waydroid-forward; fi"
    ExecStart=/usr/sbin/nft add rule ip qubes waydroid-input iifname "waydroid0" meta l4proto {tcp, udp} th dport { 53, 67 } accept
    ExecStart=/usr/sbin/nft add rule ip qubes waydroid-forward iifname "waydroid0" oifgroup 1 accept
    ExecStart=/usr/sbin/nft add rule ip qubes waydroid-forward oifname "waydroid0" iifgroup 1 accept
    ExecStop=/usr/sbin/nft flush chain ip qubes waydroid-input
    ExecStop=/usr/sbin/nft flush chain ip qubes waydroid-forward

Qubes 4.1 (iptables, confirmed working by a forum reply):

    ExecStart=/usr/sbin/iptables -I INPUT -i waydroid0 -p tcp -m multiport --dports 53,67 -j ACCEPT
    ExecStart=/usr/sbin/iptables -I INPUT -i waydroid0 -p udp -m multiport --dports 53,67 -j ACCEPT
    ExecStart=/usr/sbin/iptables -I FORWARD 2 -o eth0 -i waydroid0 -j ACCEPT
    ExecStart=/usr/sbin/iptables -I FORWARD 2 -i eth0 -o waydroid0 -j ACCEPT
    ExecStop=/usr/sbin/iptables -D INPUT -i waydroid0 -p tcp -m multiport --dports 53,67 -j ACCEPT
    ExecStop=/usr/sbin/iptables -D INPUT -i waydroid0 -p udp -m multiport --dports 53,67 -j ACCEPT
    ExecStop=/usr/sbin/iptables -D FORWARD -o eth0 -i waydroid0 -j ACCEPT
    ExecStop=/usr/sbin/iptables -D FORWARD -i eth0 -o waydroid0 -j ACCEPT

followed by `systemctl daemon-reload && systemctl enable waydroid-firewall.service`.
On Qubes 4.1 a further fix exists for `waydroid-net.sh` preferring broken
backends (forum reply, unpatched here).

**Fullscreen sway.** `echo "default_border none" > /etc/sway/config.d/94-disable-window-titlebar.conf` and remove the `bar{}` block from `/etc/sway/config`.

**Session script** `/opt/bin/sway-waydroid.sh` (start sway, `waydroid
first-launch` with `WAYLAND_DISPLAY=wayland-1 XDG_SESSION_TYPE=wayland
DISPLAY=:1`, wait for the `wlroots - X11-1` window, then stop the session and
kill the tree) and its app-menu entry
`/usr/share/applications/Waydroid-Sway.desktop` (`Exec=/opt/bin/sway-waydroid.sh`,
`Categories=X-WayDroid-App;`). Helpers in `/opt/bin`: `waydroid-install-apk`
(`waydroid app install $1` with the same env) and `waydroid-upgrade`
(`waydroid upgrade` through the proxy). Put such helpers in `/opt/bin`, not
`/etc/skel`: template updates do not propagate skel copies.

**Sound.** `pipewire-qubes` + `wireplumber` (Qubes 4.3) in the template;
optionally clone the template as `d13m-waydroid-sound` and add the packages
only there, choosing sound per AppVM.

**Kernel fingerprinting.** Apps in Waydroid see the qube kernel; the dom0
kernel string reveals Qubes. The easy-path config switches to an in-VM kernel
(`sudo qubes-dom0-update grub2-xen-pvh` in dom0;
`apt install linux-image-amd64 linux-headers-amd64 grub2 qubes-kernel-vm-support`
in the template; `qvm-prefs <template> kernel pvgrub2-pvh` in dom0; then
re-run `waydroid init -f`).

**Installing apps.** Download an APK in a DisposableVM, `qvm-copy` it to the
waydroid AppVM, run `waydroid-install-apk <path>` there.

**Troubleshooting (forum).**
1. `Waydroid-Sway` from the app menu shows nothing: open an xterm and run the
   session script with the `&>/dev/null` redirects stripped to see debug
   output.
2. Leaving the AppVM: dom0 Qubes tray → Shutdown for that AppVM.
3. New AppVMs need Settings → Applications → refresh to pick up
   `Waydroid-Sway`.

**Reply notes.** Aurora Store newer than 4.2.5 crashes on Waydroid (4.2.5
works; reachable via the F-Droid archive in Droid-ify). Window size vs screen
scaling is an open question in the thread (sway scaling and
`waydroid shell wm density` change one or the other; multi-window mode is
mentioned upstream). On Qubes 4.1 the iptables firewall variant above was
confirmed working.

## Verification log (2026-12-16)

All of the following were observed on the live VM, not assumed:

- `bombshell-client android-app-tester whoami` → `user`; qrexec channel works.
- `waydroid status` → session and container RUNNING, MAINLINE vendor, IP
  192.168.240.112; `waydroid --version` → 1.6.3;
  `waydroid prop get ro.build.version.release` → 13.
- `waydroid shell`, `waydroid logcat`, `waydroid bugreport` refuse without
  root; `waydroid app list`, `app install` (reached the file-exists check),
  `app launch org.lineageos.jelly`, `prop get` all work as `user`.
- X11 access from a bombshell session: `xwininfo -root -tree` lists
  `wlroots - X11-1` 1024x768; `import -window` captures it; the PNGs show the
  Android home screen, the recents overview, the browser and typed text.
- `xdotool` tap on the recents button opened the overview; tap on the browser
  URL bar focused it and raised the on-screen keyboard; `xdotool type` after
  `setxkbmap us` + `windowfocus` put `hello_world_123` verbatim into the URL
  bar; before the keymap fix the same input arrived as `hkkuu;`.
- Binary stdin relay verified by md5 over a 4 KiB random blob pushed with
  `tee`.
- The adb tunnel transport works: listener + VM relay established, and the
  bytes flowed far enough for adb to register the device — which then stayed
  `offline` because adbd never answers CNXN.
- End-to-end against the app under test (2026-12-16): APK
  pushed with matching md5 (`4d1f622f2d50c3edb8f0dbbdde1a0d58` both ends),
  `waydroid app install` and `waydroid app launch com.ruddo.nextcloudalbumsync`
  exit 0 silently, the capture shows the Album Sync screen, and a tap plus
  `xdotool type` put `https://cloud.example.com/s/AbCdEf12` verbatim into the
  source field.
- `xdotool search --name wlroots` returns nothing on this sway build; the
  xwininfo/sed parse is the working window-id source.
- bombshell-client ignores SIGTERM (two orphaned relays needed SIGKILL);
  `timeout -s KILL` is the reliable cap.
- Port scan of the container: 5555 accepts TCP, 22/5037/5556/12345 refuse;
  CNXN and SYNC to 5555 receive no reply within 12 s; local adb 1.0.41 through
  the bombshell tunnel reports the device `offline`.
- No netvm (before the evening netvm attachment): `ping 8.8.8.8` and raw TCP
  to 1.1.1.1 failed with "Network is unreachable"; only `lxcbr0` (linkdown)
  and `waydroid0` routes existed.
- `media/0` under `/home/user/.local/share/waydroid/data/` is
  `drwxrwx--- 1023:1023`; touching inside it as `user` fails with
  Permission denied.
- End-to-end sync of the Compose app (evening of 2026-12-16): the system
  picker rejects the storage root itself ("Can't use this folder" —
  Android's privacy guard), so a fresh folder was created in the picker,
  granted with the persistable URI grant, and a 17-file / 603 MiB album
  listed over the network and fully downloaded at ~38 MiB/s with live
  counts/rate/ETA; the re-run reported "Album is up to date". The first
  attempt exposed a real bug: `DocumentsContract.createDocument` had been
  passed the tree URI, but the provider resolves its `EXTRA_URI` through
  `getDocumentId`, which rejects `/tree/…` URIs with "Invalid URI" —
  every download failed at creation until `SafStorage.create` passed the
  parent's document URI instead.
- Ctrl+V pastes the X11 clipboard into the share-link field (the
  clipboard bridge works). `xdotool key` needs `windowfocus` first (a tap
  does not set X input focus), and a synthetic XTEST long-press did not
  raise the selection toolbar on this wlroots backend.