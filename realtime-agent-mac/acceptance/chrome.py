"""A Google Chrome of the tests' own: a second process with a profile of its own, so that none of
the user's accounts, tabs or settings is in it. Its pages are read, and its windows placed, over
Chrome's own remote interface (the DevTools protocol), which the user's Chrome does not open.

Needs `websocket-client` (requirements.txt).
"""

from __future__ import annotations

import json
import subprocess
import time
import urllib.request
from pathlib import Path

import mac
from mac import Trouble

APP = "Google Chrome"
PORT = 4403

# No first page, no sign-in, no bar that asks something: what a page holds is all there is.
OPTIONS = ["--no-first-run", "--no-default-browser-check", "--disable-search-engine-choice-screen", "--disable-features=Translate"]
QUIET = {"signin": {"allowed": False}, "credentials_enable_service": False, "translate": {"enabled": False}, "browser": {"check_default_browser": False}}


class Chrome:
    def __init__(self, folder, port=PORT, program=None, options=()):
        self.folder, self.port, self.program, self.options = Path(folder), port, program, list(options)
        self.process = None

    # Its start and end

    def command(self, address):
        own = ["--user-data-dir=%s" % self.folder, "--remote-debugging-port=%d" % self.port] + OPTIONS + self.options + [address]
        return [self.program] + own if self.program else ["/usr/bin/open", "-n", "-a", APP, "--args"] + own

    def start(self, address="about:blank", seconds=25):
        settings = self.folder / "Default" / "Preferences"
        settings.parent.mkdir(parents=True, exist_ok=True)
        settings.write_text(json.dumps(QUIET))
        if self.program:
            self.process = subprocess.Popen(self.command(address), stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        else:
            mac.run(*self.command(address))
        until = time.time() + seconds
        while time.time() < until:
            if self.pages():
                return
            time.sleep(0.2)
        raise Trouble("the tests' own Chrome did not start")

    def pid(self):
        if self.process:
            return self.process.pid
        return next((pid for pid, command in mac.processes("--user-data-dir=%s" % self.folder) if "--type=" not in command and "/usr/bin/open" not in command), None)

    def stop(self):
        if self.process:
            self.process.terminate()
            self.process.wait()
        elif self.pid():
            mac.quit_app(self.pid())
        self.process = None

    # Its pages

    def pages(self):
        """[{"id", "url", "title", "webSocketDebuggerUrl"}], [] when it does not answer."""
        try:
            with urllib.request.urlopen("http://127.0.0.1:%d/json/list" % self.port, timeout=3) as answer:
                return [page for page in json.load(answer) if page.get("type") == "page"]
        except (OSError, ValueError):
            return []

    def page(self, part):
        """The page whose address holds `part`, or None."""
        return next((page for page in self.pages() if part in page["url"]), None)

    def ask(self, method, params=None, page=None, seconds=8):
        """One command to a page, or to the browser itself."""
        from websocket import WebSocketException, create_connection

        try:
            if page is None:
                with urllib.request.urlopen("http://127.0.0.1:%d/json/version" % self.port, timeout=3) as answer:
                    address = json.load(answer)["webSocketDebuggerUrl"]
            else:
                address = page["webSocketDebuggerUrl"]
            line = create_connection(address, timeout=seconds, suppress_origin=True)
        except (OSError, ValueError, WebSocketException) as error:
            raise Trouble("Chrome does not answer: %s" % error)
        try:
            line.send(json.dumps({"id": 1, "method": method, "params": params or {}}))
            while True:
                answer = json.loads(line.recv())
                if answer.get("id") == 1:
                    if "error" in answer:
                        raise Trouble("Chrome %s: %s" % (method, answer["error"].get("message")))
                    return answer["result"]
        except (OSError, WebSocketException) as error:
            raise Trouble("Chrome does not answer: %s" % error)
        finally:
            line.close()

    def js(self, page, words):
        """What an expression comes to in a page; None when it fails there."""
        answer = self.ask("Runtime.evaluate", {"expression": words, "returnByValue": True, "awaitPromise": True}, page)
        return None if "exceptionDetails" in answer else answer["result"].get("value")

    def open(self, address, window=False, bounds=None):
        """A page in a tab of the window in front, or in a new window; its id."""
        opened = self.ask("Target.createTarget", {"url": address, "newWindow": window})["targetId"]
        if bounds:
            self.place(opened, bounds)
        return opened

    def bounds(self, page_id):
        return self.ask("Browser.getWindowForTarget", {"targetId": page_id})["bounds"]

    def place(self, page_id, bounds):
        window = self.ask("Browser.getWindowForTarget", {"targetId": page_id})["windowId"]
        self.ask("Browser.setWindowBounds", {"windowId": window, "bounds": {name: bounds[name] for name in ("left", "top", "width", "height")}})

    def show(self, page_id):
        """Brings a page to the front of its window, and its window to the front."""
        self.ask("Target.activateTarget", {"targetId": page_id})


def others(own=None):
    """The user's Chrome processes, those with a profile of their own too: their accounts are in
    them, and a task that opens "Google Chrome" could come out in one of them."""
    return [(pid, command) for pid, command in mac.processes("/%s.app/Contents/MacOS/%s" % (APP, APP)) if "--type=" not in command and pid != own]


# What is read of the pages that are not ours

YOUTUBE = """(() => {
  const video = document.querySelector("#movie_player video"), player = document.querySelector("#movie_player");
  const first = [...document.querySelectorAll("ytd-search ytd-video-renderer a#video-title")].find((one) => one.offsetParent);
  return {url: location.href, first: location.pathname === "/results" && first ? first.href : null,
    playing: video ? !video.paused && !video.ended : null, at: video ? video.currentTime : null,
    ad: !!player && player.classList.contains("ad-showing"),
    skip: [...document.querySelectorAll("[class*=ytp-skip-ad-button]")].some((one) => one.offsetParent)};
})()"""

# AGI Inc's REAL benchmark, its shop: the whole of its state is in the browser.
SHOP = "https://real-omnizon.vercel.app/"
SHOP_STATE = """(() => {
  const all = JSON.parse(localStorage.getItem("persist:omnizon-root") || "{}");
  return {cart: JSON.parse(all.cart || "{}"), order: JSON.parse(all.order || "{}")};
})()"""

# PPTist: a slide app that keeps what is on the slides in its page.
SLIDES = "https://pipipi-pikachu.github.io/PPTist/"
SLIDES_STATE = """(() => {
  const app = document.querySelector("#app"), all = app && app.__vue_app__ && app.__vue_app__.config.globalProperties.$pinia.state.value;
  return all && all.slides && all.slides.slides ? JSON.parse(JSON.stringify(all.slides.slides)) : null;
})()"""
# One empty slide in place of the page's own example, the name the words of the task use, and
# without the button that lets another model write the slides.
SLIDES_BEGIN = """(() => {
  const all = document.querySelector("#app").__vue_app__.config.globalProperties.$pinia;
  all._s.get("slides").setSlides([{id: "first", elements: [], background: {type: "solid", color: "#ffffff"}}]);
  all._s.get("slides").setTitle("未命名演示文稿");
  for (const it of document.querySelectorAll(".text.ai")) it.closest(".menu-item, button, div").style.display = "none";
  const name = "未命名演示文稿 - 幻灯片";
  document.title = name;
  new MutationObserver(() => { if (document.title !== name) document.title = name; }).observe(document.querySelector("title"), {childList: true});
  return true;
})()"""
