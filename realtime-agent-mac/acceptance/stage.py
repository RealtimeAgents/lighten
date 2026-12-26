"""The test pages' server: serves pages/page.html as many scenes, the pages of the real tasks
(pages/mail.html and so on, each a scene of its own), and keeps what was done to them.

Every page tells it each press and what it holds then; the tests read that here, and it is written
to a file as it comes. Only this machine can reach it. Python 3.9, the standard library only.
"""

from __future__ import annotations

import json
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import parse_qs, urlparse

PORT = 4402
PAGES = Path(__file__).resolve().parent / "pages"
PAGE = PAGES / "page.html"
KINDS = {".js": "text/javascript; charset=utf-8", ".html": "text/html; charset=utf-8"}
# How long a page's question whether to close waits for an answer.
WAIT_S = 20.0


class Stage:
    """What the pages said. A page is known by its key, `k` of its address."""

    def __init__(self, log=None, port=PORT):
        self.log = Path(log) if log else None
        self.events = []
        self.changed = threading.Condition()
        self.closing = set()
        # What a page begins with (its mails, its seed), by its key.
        self.given = {}
        self.port = port
        self.server = None

    # The server

    def start(self):
        stage = self

        class Handler(BaseHTTPRequestHandler):
            protocol_version = "HTTP/1.1"

            def log_message(self, *_):
                pass

            def answer(self, body, kind="application/json", status=200):
                data = body.encode() if isinstance(body, str) else body
                self.send_response(status)
                self.send_header("Content-Type", kind)
                self.send_header("Content-Length", str(len(data)))
                self.send_header("Cache-Control", "no-store")
                self.end_headers()
                try:
                    self.wfile.write(data)
                except OSError:
                    pass

            def do_GET(self):
                url = urlparse(self.path)
                if url.path.startswith("/s/"):
                    own = PAGES / (url.path.split("/")[-1] + ".html")
                    return self.answer((own if own in PAGES.iterdir() else PAGE).read_bytes(), KINDS[".html"])
                if url.path.startswith("/p/"):
                    file = PAGES / url.path.split("/")[-1]
                    if file in PAGES.iterdir():
                        return self.answer(file.read_bytes(), KINDS[file.suffix])
                if url.path == "/given":
                    # A page loaded again goes on from where it was.
                    key = parse_qs(url.query).get("k", [""])[0]
                    return self.answer(json.dumps({"given": stage.given.get(key), "last": stage.state(key) or None}))
                if url.path == "/wait":
                    key = parse_qs(url.query).get("k", [""])[0]
                    return self.answer(json.dumps({"close": stage.wait_to_close(key)}))
                if url.path == "/state":
                    return self.answer(json.dumps(stage.events, indent=1))
                self.answer("{}", status=404)

            def do_POST(self):
                body = self.rfile.read(int(self.headers.get("Content-Length") or 0))
                try:
                    stage.said(json.loads(body))
                except ValueError:
                    return self.answer("{}", status=400)
                self.answer("{}")

        class Server(ThreadingHTTPServer):
            daemon_threads = True

            def handle_error(self, *_):
                """A page that went away in the middle of an answer is no error."""

        self.server = Server(("127.0.0.1", self.port), Handler)
        threading.Thread(target=self.server.serve_forever, daemon=True).start()

    def stop(self):
        with self.changed:
            self.closing = None
            self.changed.notify_all()
        if self.server:
            self.server.shutdown()
            self.server.server_close()

    def address(self, scene, key, **options):
        more = "".join("&%s=%s" % item for item in options.items())
        return "http://127.0.0.1:%d/s/%s?k=%s%s" % (self.port, scene, key, more)

    # What the pages say

    def said(self, event):
        event["at"] = time.time()
        with self.changed:
            self.events.append(event)
            if self.log:
                with self.log.open("a") as log:
                    log.write(json.dumps(event, ensure_ascii=False) + "\n")
            self.changed.notify_all()

    def wait_to_close(self, key):
        with self.changed:
            self.changed.wait_for(lambda: self.closing is None or key in self.closing, WAIT_S)
            return self.closing is None or key in self.closing

    # What the tests read

    def of(self, key):
        with self.changed:
            return [event for event in self.events if event.get("k") == key]

    def state(self, key):
        """What the page holds now; {} before it said anything."""
        events = self.of(key)
        return events[-1]["state"] if events else {}

    def wait(self, key, enough, seconds):
        """Waits until `enough(state)`; whether it came to that."""
        with self.changed:
            def now():
                mine = [event for event in self.events if event.get("k") == key]
                return bool(mine) and bool(enough(mine[-1]["state"]))
            return self.changed.wait_for(now, seconds)

    def open_keys(self):
        """The pages that came and have not gone."""
        with self.changed:
            here = {}
            for event in self.events:
                here[event.get("k")] = event.get("what") != "left"
            return [key for key, there in here.items() if there]

    def gone(self, keys):
        """Pages whose browser was ended: they could not say so themselves."""
        for key in keys:
            if key in self.open_keys():
                self.said({"k": key, "what": "left", "state": self.state(key)})

    def close(self, keys=None, seconds=4.0):
        """Asks the pages to close themselves; those that did not."""
        keys = self.open_keys() if keys is None else [key for key in keys if key in self.open_keys()]
        with self.changed:
            self.closing.update(keys)
            self.changed.notify_all()
        until = time.time() + seconds
        while time.time() < until:
            left = [key for key in keys if key in self.open_keys()]
            if not left:
                return []
            time.sleep(0.05)
        return left


if __name__ == "__main__":
    stage = Stage()
    stage.start()
    print("http://127.0.0.1:%d/s/name (name two far canvas dead video menu field password box follow long)" % PORT)
    try:
        while True:
            time.sleep(3600)
    except KeyboardInterrupt:
        stage.stop()
