#!/usr/bin/env python3
"""AT-SPI driver for the GTK edition's headless e2e run.

The run drives the app through its accessible tree instead of synthetic
X events and pixel oracles: widgets are found by role and name, text is
set exactly (and read back to prove it landed), buttons are invoked
through the Action interface, and disabled/enabled is the SENSITIVE
state — theme- and metrics-independent, and immune to the dropped
keystrokes and missed coordinates that made the xdotool-driven run
fragile.  Needs the run to happen inside a session bus with the
at-spi2 registry running (scripts/gtk-e2e.sh sets both up).

Usage: gtk-e2e-driver.py <command> [args]
  wait-app            wait for the app's frame on the desktop
  set-url <url>       put <url> in the share-link entry, verify by read-back
  url                 print the share-link entry's text
  entry-state         print sensitive|insensitive for the share-link entry
  sync-state          print enabled|disabled for the Synchronize button
  invoke-sync         press Synchronize
  choose-folder       press the Choose/Change folder button
  labels              print every label's text under the app frame
  chooser-ready       wait for the folder chooser ('Select a Folder')
  chooser-set-path <p>  type <p> into the chooser's location entry, verified
  chooser-confirm     press the chooser's Select button
  chooser-gone        wait for the chooser to close
"""
import os
import sys
import time

import gi

gi.require_version("Atspi", "2.0")
from gi.repository import Atspi

APP_NAME = "nextcloud-album-sync"
CHOOSER_TITLE = "Select a Folder"
# The chooser's root node: the portal's backend exposes a 'file chooser',
# GTK's own in-process dialog a 'dialog'.
CHOOSER_ROLES = ("file chooser", "dialog", "frame", "window")


def init():
    Atspi.init()
    return Atspi.get_desktop(0)


def nodes(root):
    """Depth-first walk of a subtree."""
    stack = [root]
    while stack:
        node = stack.pop()
        yield node
        try:
            for i in range(node.get_child_count()):
                stack.append(node.get_child_at_index(i))
        except Exception:
            pass


def find_app(sub):
    d = init()
    for _ in range(60):
        for i in range(d.get_child_count()):
            c = d.get_child_at_index(i)
            if c and sub in (c.get_name() or ""):
                return c
        time.sleep(1)
    return None


def app_frame():
    app = find_app(APP_NAME)
    if app is None:
        return None
    for n in nodes(app):
        if n.get_role_name() == "frame":
            return n
    return None


def chooser_root(wait=60):
    """The folder chooser, wherever it lives: the portal's process or the
    app's own dialog.  Matched by role and title, not by process.  wait=0
    gives a single scan, for "is it gone yet" checks."""
    d = init()
    for _ in range(max(wait, 1)):
        for i in range(d.get_child_count()):
            for n in nodes(d.get_child_at_index(i)):
                if n.get_role_name() in CHOOSER_ROLES \
                        and n.get_name() == CHOOSER_TITLE:
                    return n
        if wait == 0:
            return None
        time.sleep(1)
    return None


def find_btn(frame, pred, tries=10):
    """Find a button, retrying: during the busy window the UI refreshes
    constantly and a subtree walk can transiently miss a live branch."""
    for _ in range(tries):
        n = pred()
        if n is not None:
            return n
        time.sleep(0.5)
    return None


def sync_button(frame):
    """The Synchronize button; while a run is in flight its label reads
    "Synchronizing…", which shares only the "Synchroniz" prefix."""
    for n in nodes(frame):
        if n.get_role_name() == "button" \
                and (n.get_name() or "").startswith("Synchroniz"):
            return n
    return None


def folder_button(frame):
    for n in nodes(frame):
        if n.get_role_name() == "button" \
                and n.get_name().startswith(("Choose", "Change")):
            return n
    return None


def by_role_name(root, role, name):
    for n in nodes(root):
        if n.get_role_name() == role and n.get_name() == name:
            return n
    return None


def first_text(root):
    for n in nodes(root):
        if n.get_role_name() in ("text", "entry", "password text"):
            return n
    return None


def location_entry(root):
    """The chooser's path entry: the text node under the 'Location Layer'
    (the portal's), or the focused text node.  Falls back to nothing —
    the in-process dialog hides its entry until Ctrl+L opens it, and
    grabbing the first text widget would hit a search entry and eat the
    path."""
    cands = [n for n in nodes(root)
             if n.get_role_name() in ("text", "entry", "password text")]
    for n in cands:
        p = n.get_parent()
        if p is not None and p.get_name() == "Location Layer":
            return n
    for n in cands:
        try:
            if n.get_state_set().contains(Atspi.StateType.FOCUSED):
                return n
        except Exception:
            pass
    return None


def open_path_entry_with_shortcut(root):
    """GTK's in-process dialog exposes no path entry until its Ctrl+L
    shortcut opens it; one synthetic shortcut key is far sturdier than
    typing or coordinates, and it is the documented way."""
    import subprocess
    import os
    dbg = bool(os.environ.get("NCAS_DRIVER_DEBUG"))
    try:
        out = subprocess.run(["xdotool", "search", "--name", CHOOSER_TITLE],
                             capture_output=True, text=True, timeout=10)
        parts = out.stdout.split()
        wid = parts[0] if parts else None
        if dbg:
            print(f"DBG search wid={wid!r} all={parts!r}", file=sys.stderr)
        if wid is None:
            return None
        # A real key event to the focused window (XTEST): synthetic
        # XSendEvent events are ignored by GTK, and --window alone would
        # send exactly those.
        subprocess.run(["xdotool", "windowfocus", wid],
                       capture_output=True, timeout=10)
        subprocess.run(["xdotool", "key", "ctrl+l"],
                       capture_output=True, timeout=10)
        if dbg:
            print("DBG key sent", file=sys.stderr)
    except Exception as e:
        if dbg:
            print(f"DBG shortcut failed: {e!r}", file=sys.stderr)
        return None
    # The entry appears a beat after the key; poll the tree for it.
    for _ in range(10):
        entry = first_text(root)
        if dbg:
            print(f"DBG poll entry={entry!r}", file=sys.stderr)
        if entry is not None:
            return entry
        time.sleep(0.5)
    return None


def set_text(node, text):
    Atspi.EditableText.set_text_contents(node, text)
    got = Atspi.Text.get_text(node, 0, -1)
    return got == text


def sensitive(node):
    try:
        return node.get_state_set().contains(Atspi.StateType.SENSITIVE)
    except Exception:
        return False


def click(node):
    Atspi.Action.do_action(node, 0)


def action_index(node, want):
    for i in range(Atspi.Action.get_n_actions(node)):
        if Atspi.Action.get_action_name(node, i) == want:
            return i
    return -1


def die(msg):
    print(msg, file=sys.stderr)
    sys.exit(1)


def main():
    cmd = sys.argv[1] if len(sys.argv) > 1 else ""

    if cmd == "wait-app":
        sys.exit(0 if app_frame() else 1)

    if cmd in ("set-url", "url", "entry-state"):
        frame = app_frame()
        if frame is None:
            die("no app frame")
        entry = first_text(frame)
        if entry is None:
            die("no share-link entry in the app tree")
        if cmd == "set-url":
            if not set_text(entry, sys.argv[2]):
                die("share-link entry did not take the text")
            sys.exit(0)
        if cmd == "url":
            print(Atspi.Text.get_text(entry, 0, -1))
            sys.exit(0)
        print("sensitive" if sensitive(entry) else "insensitive")
        sys.exit(0)

    if cmd in ("sync-state", "invoke-sync"):
        frame = app_frame()
        if frame is None:
            die("no app frame")
        btn = find_btn(frame, lambda: sync_button(frame))
        if btn is None:
            names = [n.get_name() for n in nodes(frame)
                     if n.get_role_name() == "button"]
            die(f"no Synchronize button in the app tree (buttons: {names!r})")
        if cmd == "sync-state":
            print("enabled" if sensitive(btn) else "disabled")
            sys.exit(0)
        click(btn)
        sys.exit(0)

    if cmd == "choose-folder":
        frame = app_frame()
        if frame is None:
            die("no app frame")
        btn = find_btn(frame, lambda: folder_button(frame))
        if btn is None:
            die("no folder button in the app tree")
        click(btn)
        sys.exit(0)

    if cmd == "labels":
        frame = app_frame()
        if frame is None:
            die("no app frame")
        for n in nodes(frame):
            if n.get_role_name() == "label":
                try:
                    t = Atspi.Text.get_text(n, 0, -1)
                except Exception:
                    t = None
                if t:
                    print(t)
        sys.exit(0)

    if cmd == "chooser-ready":
        sys.exit(0 if chooser_root(int(sys.argv[2]) if len(sys.argv) > 2
                                  else 60) else 1)

    if cmd == "chooser-set-path":
        root = chooser_root()
        if root is None:
            die("no folder chooser on the desktop")
        # Open the location entry through its own action when the widget
        # offers one; otherwise take the first text widget as-is.
        widget = by_role_name(root, "file chooser", "File Chooser Widget")
        if widget is not None:
            idx = action_index(widget, "show_location")
            if idx >= 0:
                Atspi.Action.do_action(widget, idx)
                time.sleep(0.5)
        entry = location_entry(root)
        if entry is None:
            entry = open_path_entry_with_shortcut(root)
        if entry is None:
            die("no location entry in the chooser")
        if not set_text(entry, sys.argv[2]):
            die("the chooser's location entry did not take the path")
        if os.environ.get("NCAS_DRIVER_DEBUG"):
            print(f"DBG set parent={entry.get_parent().get_name()!r} "
                  f"text={Atspi.Text.get_text(entry, 0, -1)!r}",
                  file=sys.stderr)
        # Commit the path the way Enter would, so Select confirms the
        # typed folder and not the one on screen.
        idx = action_index(entry, "activate")
        if idx >= 0:
            Atspi.Action.do_action(entry, idx)
            time.sleep(0.5)
        sys.exit(0)

    if cmd == "chooser-confirm":
        root = chooser_root(0)
        if root is None:
            # The location entry's activate already committed the choice;
            # a gone chooser is a successful confirm.
            sys.exit(0)
        btn = by_role_name(root, "button", "Select")
        if os.environ.get("NCAS_DRIVER_DEBUG"):
            print(f"DBG confirm root found, btn={btn.get_name() if btn else None!r}",
                  file=sys.stderr)
        if btn is None:
            die("no Select button in the chooser")
        click(btn)
        sys.exit(0)

    if cmd == "chooser-gone":
        for _ in range(30):
            if chooser_root(0) is None:
                sys.exit(0)
            time.sleep(1)
        sys.exit(1)

    if cmd == "dump":
        d = init()
        for i in range(d.get_child_count()):
            c = d.get_child_at_index(i)
            print(c.get_name() if c else None)
        app = find_app(APP_NAME)
        if app is not None:
            print("-- app subtree:")
            for n in list(nodes(app))[:150]:
                print(f"{n.get_role_name()} | {n.get_name()!r}")
        sys.exit(0)

    die(f"unknown command {cmd!r}")


if __name__ == "__main__":
    main()