#!/usr/bin/env python3
"""Mock Memories server for the e2e scripts (gtk-e2e.sh, android-e2e.sh).

Serves a three-file album over plain http (the share-link parser accepts
it): /apps/memories/api/days listing, /api/days/<ids> metadata and a
throttled /api/stream/<id>.  Usage: mock-memories.py [port] [bind]
[chunk-delay] (defaults: port 8899, bind 127.0.0.1, delay 0.05 s per
16 KiB chunk — ~320 KiB/s; the Android e2e raises it to keep its busy
window wide).
"""
import datetime
import json
import sys
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

PORT = int(sys.argv[1]) if len(sys.argv) > 1 else 8899
BIND = sys.argv[2] if len(sys.argv) > 2 else "127.0.0.1"
DELAY = float(sys.argv[3]) if len(sys.argv) > 3 else 0.05
FILES = [(101, "sunset.jpg", 512 * 1024), (102, "beach.jpg", 768 * 1024),
         (103, "notes.txt", 2 * 1024)]
CHUNK = 16 * 1024  # visible progress under the throttle


class Handler(BaseHTTPRequestHandler):
    def log_message(self, fmt, *args):
        stamp = datetime.datetime.now().strftime("%H:%M:%S.%f")[:-3]
        print("%s %s %s" % (stamp, self.command, self.path), flush=True)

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


ThreadingHTTPServer((BIND, PORT), Handler).serve_forever()
