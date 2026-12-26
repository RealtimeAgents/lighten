"""What the acceptance reads of this Mac and does to it: the lock, the user's input, the windows,
the app under test (its configuration, its start and end, MCP, its records), and the stand-in for a
person's hand. It needs no permission of its own but the hand's (swift/hand.swift).

Python 3.9, the standard library and macOS' own tools only.
"""

from __future__ import annotations

import ctypes
import hashlib
import json
import os
import plistlib
import queue
import re
import subprocess
import threading
import time
from pathlib import Path

HOME = Path.home()
APP = HOME / "Applications" / "Lighten.app"
BINARY = APP / "Contents" / "MacOS" / "RealtimeAgent"
SUPPORT = HOME / "Library" / "Application Support" / "Lighten"
# What is where in it: docs/install/files.md.
CONFIG = SUPPORT / "config" / "config.json"
DATA = SUPPORT / "data"
STATUS = DATA / "permissions.json"
SOCKET = DATA / "mcp" / "mcp.sock"
HAND = HOME / "Applications" / "Acceptance Hand.app"

# A menu that is open is a window of this layer (kCGPopUpMenuWindowLevel).
MENU_LAYER = 101


class Trouble(Exception):
    """Something the acceptance needs is not there: the test, or the run, cannot go on."""


def run(*command, seconds=10.0):
    """The output of a command; "" when it fails or takes too long."""
    try:
        done = subprocess.run(command, capture_output=True, timeout=seconds)
    except (OSError, subprocess.TimeoutExpired):
        return ""
    return done.stdout.decode(errors="replace")


# The machine


def is_locked(plist=None):
    """Whether the screen is locked, as the kernel's registry says (it answers over ssh too)."""
    text = plist if plist is not None else run("/usr/sbin/ioreg", "-n", "Root", "-d1", "-a")
    try:
        root = plistlib.loads(text.encode() if isinstance(text, str) else text)
    except Exception:
        return False
    if isinstance(root, list):
        root = root[0] if root else {}
    users = root.get("IOConsoleUsers") or []
    return bool(root.get("IOConsoleLocked")) or any(user.get("CGSSessionScreenIsLocked") for user in users)


def idle_seconds(text=None):
    """Seconds since the mouse or the keyboard itself was last used, or None when not known.

    `HIDIdleTime` counts the devices' events. Events a program posts do not reset it, unlike
    CGEventSource, which counts them: `Watch` looks whether that holds before it relies on it.
    """
    if text is None:
        text = run("/usr/sbin/ioreg", "-r", "-d", "1", "-c", "IOHIDSystem")
    found = re.search(r'"HIDIdleTime"\s*=\s*(\d+)', text)
    return int(found.group(1)) / 1e9 if found else None


def windows(every=False):
    """The windows on the screen from the front to the back, as the window server lists them; `every`:
    those too that are put away in the Dock or stand on another desktop."""
    try:
        graphics = ctypes.cdll.LoadLibrary("/System/Library/Frameworks/CoreGraphics.framework/CoreGraphics")
        core = ctypes.cdll.LoadLibrary("/System/Library/Frameworks/CoreFoundation.framework/CoreFoundation")
    except OSError:
        return []
    graphics.CGWindowListCopyWindowInfo.restype = ctypes.c_void_p
    graphics.CGWindowListCopyWindowInfo.argtypes = [ctypes.c_uint32, ctypes.c_uint32]
    core.CFPropertyListCreateData.restype = ctypes.c_void_p
    core.CFPropertyListCreateData.argtypes = [ctypes.c_void_p, ctypes.c_void_p, ctypes.c_long, ctypes.c_ulong, ctypes.c_void_p]
    core.CFDataGetBytePtr.restype = ctypes.c_void_p
    core.CFDataGetBytePtr.argtypes = [ctypes.c_void_p]
    core.CFDataGetLength.restype = ctypes.c_long
    core.CFDataGetLength.argtypes = [ctypes.c_void_p]
    core.CFRelease.argtypes = [ctypes.c_void_p]
    core.CFRelease.restype = None
    # On the screen only (1), without the desktop's own (16).
    listed = graphics.CGWindowListCopyWindowInfo(16 if every else 1 | 16, 0)
    if not listed:
        return []
    # 100: the XML form of a property list.
    data = core.CFPropertyListCreateData(None, listed, 100, 0, None)
    core.CFRelease(listed)
    if not data:
        return []
    raw = ctypes.string_at(core.CFDataGetBytePtr(data), core.CFDataGetLength(data))
    core.CFRelease(data)
    return plistlib.loads(raw)


def is_window(listed):
    """Whether it is an ordinary app's window that is seen: of layer 0, and of some size."""
    bounds = listed.get("kCGWindowBounds") or {}
    return (
        listed.get("kCGWindowLayer") == 0
        and listed.get("kCGWindowAlpha", 1) > 0
        and bounds.get("Width", 0) > 60
        and bounds.get("Height", 0) > 60
    )


def front_window(listed=None):
    """The front window of an ordinary app."""
    return next(filter(is_window, windows() if listed is None else listed), None)


def windows_of(pid):
    """The windows of this process, wherever they are."""
    return [window for window in windows(every=True) if window.get("kCGWindowOwnerPID") == pid and is_window(window)]


def bundle_of(pid):
    """The app a process belongs to: its path and its bundle id."""
    path = run("/bin/ps", "-ww", "-o", "comm=", "-p", str(pid)).strip()
    if ".app/" not in path:
        return path, None
    app = path[: path.index(".app/") + 4]
    try:
        with open(app + "/Contents/Info.plist", "rb") as info:
            return app, plistlib.load(info).get("CFBundleIdentifier")
    except Exception:
        return app, None


def front_app():
    """The app in front by its front window: {"pid", "name", "app", "bundle"}; {} when not known."""
    window = front_window()
    if window is None:
        return {}
    pid = window.get("kCGWindowOwnerPID")
    app, bundle = bundle_of(pid)
    return {"pid": pid, "name": window.get("kCGWindowOwnerName"), "app": app, "bundle": bundle}


def processes(of):
    """The processes whose command holds `of`: [(pid, command)]."""
    found = []
    for line in run("/bin/ps", "-axww", "-o", "pid=,args=").splitlines():
        pid, _, command = line.strip().partition(" ")
        if of in command and pid.isdigit() and int(pid) != os.getpid():
            found.append((int(pid), command))
    return found


def is_alive(pid):
    try:
        os.kill(pid, 0)
    except OSError:
        return False
    return True


def end(pid, hard=False):
    """Sends a process the signal to end, or, `hard`, the one that it cannot put off."""
    try:
        os.kill(pid, 9 if hard else 15)
    except OSError:
        pass


def quit_app(pid, seconds=6.0):
    """Asks an app the acceptance may end, by its process number, to quit, as its menu would; one
    that does not is sent the signal to end."""
    script = 'ObjC.import("AppKit"); $.NSRunningApplication.runningApplicationWithProcessIdentifier(%d).terminate' % pid
    run("/usr/bin/osascript", "-l", "JavaScript", "-e", script)
    for wait, signal in ((seconds, 15), (3.0, 9)):
        until = time.time() + wait
        while time.time() < until:
            if not is_alive(pid):
                return
            time.sleep(0.1)
        try:
            os.kill(pid, signal)
        except OSError:
            return


# The app under test


def app_status():
    try:
        return json.loads(STATUS.read_text())
    except (OSError, ValueError):
        return {}


def app_pid():
    """The running app's process: the one started from its bundle that is no relay or self-test."""
    for pid, command in processes(str(BINARY)):
        if "--mcp" not in command and "--selftest" not in command and "--run-task" not in command:
            return pid
    return None


def stop_app():
    pid = app_pid()
    if pid:
        quit_app(pid)
    return pid


def takes(argument):
    """Whether the app knows a launch argument: it stands in the program as written."""
    try:
        return argument.encode() in BINARY.read_bytes()
    except OSError:
        return False


def start_app(serves=True, seconds=30.0, microphone=None):
    """Starts the app in the background and waits until its session runs. `microphone`: a folder whose
    sound files it hears in place of the microphone."""
    before = app_pid()
    run("/usr/bin/open", "-g", str(APP), *(("--args", "--microphone-from", str(microphone)) if microphone else ()), seconds=20)
    until = time.time() + seconds
    while time.time() < until:
        pid, status = app_pid(), app_status()
        if pid and status.get("pid") == pid and status.get("session_problem"):
            raise Trouble("the app started without a session: %s" % status["session_problem"])
        if pid and status.get("pid") == pid and status.get("session") and (not serves or SOCKET.exists()):
            return pid
        time.sleep(0.2)
    raise Trouble("the app has no session %d s after its start (was running before: %s)" % (seconds, bool(before)))


def free_models(config):
    """The models that cost nothing a request: on a ChatGPT plan, or on this Mac."""
    here = re.compile(r"https?://(127\.0\.0\.1|localhost|\[::1\])[:/]")
    return [model["name"] for model in config.get("models", []) if model.get("provider") == "chatgpt" or here.match(model.get("base_url") or "")]


def paid_models(config, values):
    """The models of the configuration that `values`, a file or a part of one, names anywhere, by
    their name or by what their company calls them, and that are neither on a ChatGPT plan nor on
    this Mac. What a file names that the configuration has not, no team can use."""
    said, free = json.dumps(values).lower(), set(free_models(config))
    named = lambda model: any(json.dumps(model[key]).lower() in said for key in ("name", "model") if model.get(key))
    # A file from elsewhere says the last part of a model's name alone.
    alike = lambda model: '/%s"' % str(model.get("model", "")).rsplit("/", 1)[-1].lower() in said
    return sorted(model["name"] for model in config.get("models", []) if model["name"] not in free and (named(model) or alike(model)))


def chosen_model(config, name=None):
    """The model the tests use: on a ChatGPT plan, which costs nothing a request. The one the
    user's own agent uses when it is on the plan, or `name`."""
    plan = [model["name"] for model in config.get("models", []) if model.get("provider") == "chatgpt"]
    if name is not None:
        if name not in free_models(config):
            raise Trouble("%s is no model on a ChatGPT plan or on this Mac; those are: %s" % (name, ", ".join(free_models(config)) or "none"))
        return name
    if not plan:
        raise Trouble("config.json has no model on a ChatGPT plan (provider chatgpt): any other would cost money")
    used = [agent.get("model") for agent in config.get("session", {}).get("agents", []) if agent.get("live") is None]
    used.insert(0, one_model(config, config.get("session", {}).get("team")))
    return next((model for model in used if model in plan), plan[0])


def one_model(config, team):
    """The model that works alone when the user's team is of that one (`session.team`, a name or an object
    that has it), or None. One whose actions another model checks for money does not count as alone."""
    name = team.get("name") if isinstance(team, dict) else team
    try:
        way = json.loads((CONFIG.parent / "teams" / (name + ".json")).read_text())
    except (OSError, ValueError, TypeError):
        return None
    alone = way.get("class") == "single" and not paid_models(config, way)
    return way.get("params", {}).get("fast") if alone else None


def test_config(config, model, persistent=False, live=False, budget=1.0, limits=None, policies=False):
    """The user's configuration with one model alone and nothing else that asks a model: what the
    acceptance is about, and what keeps it at $0. Live's agent stays out unless `live`, and so do
    the policies set there unless `policies`, whose models have to be on the plan too."""
    new = json.loads(json.dumps(config))
    session = new.setdefault("session", {})
    old = session.get("agents", [])
    voices = [agent for agent in old if agent.get("live") is not None]
    main = next((dict(agent) for agent in old if agent.get("live") is None and agent.get("may_act")), {"name": "main"})
    for extra in ("hedge", "done_check", "when_stuck", "route", "wake"):
        main.pop(extra, None)
    if main.get("model") != model:
        # How points are written and what is shown belong to the model it was set for.
        for extra in ("points", "observation"):
            main.pop(extra, None)
    main.update(model=model, may_act=True)
    policy = session.get("policy") if policies else None
    for other in ("policy", "judge", "pointer", "speculate"):
        session.pop(other, None)
    if policies:
        asked = {(policy or {}).get(field) for field in ("model", "after_round")} - {None}
        plan = {one["name"] for one in config.get("models", []) if one.get("provider") == "chatgpt"}
        if not policy or policy.get("on") is False or asked - plan:
            raise Trouble("policies are to be on in the app's settings, written by models on a ChatGPT plan")
        session["policy"] = policy
    team = session.pop("team", None)
    if not live:
        session.pop("live", None)
    if team and one_model(config, team) == model:
        # The user's own team of this one model, from its file: agents have no place beside it.
        session.pop("agents", None)
        session["team"] = team
    else:
        session.pop("live", None)
        session["agents"] = [main] + (voices[:1] if live else [])
    if paid_models(config, session.get("hand")):
        # What checks each action or finds a place, for whoever acts.
        session.pop("hand")
    # Nothing of a test is to be remembered of the user, and nothing of theirs goes into one.
    session["memory"] = {"on": False}
    session["persistent"] = persistent
    session["budget_usd"] = budget
    # Each start's own, whatever the tests before it cost today.
    session["budget_for"] = "session"
    # The user's own could stop a test.
    session["limits"] = limits or {}
    new["mcp"] = True
    # What the tests read of the app and press in it is in English.
    new.setdefault("appearance", {})["language"] = "en"
    # The checks on the records need some: without a folder the app keeps none.
    new.setdefault("records_dir", "sessions")
    new.setdefault("gate", {})["act_in_background"] = True
    new["gate"].pop("pre_authorized", None)
    # One test puts a file of its own into the Trash with a key, and nobody is there to say yes.
    new.setdefault("safety", {}).setdefault("ask", {})["finder_delete"] = False
    return new


class Team:
    """A team that the tests are done with in the place of one model alone: a file as the
    app has them in `teams` (docs/use/teams.md), and beside it the Python file its class is in,
    if it is in one. Both stand in the app's folder while the tests run."""

    NAME = "acceptance-team"

    def __init__(self, file, folder=None):
        self.file, self.folder, self.placed = Path(file), folder or CONFIG.parent / "teams", []
        self.values = json.loads(self.file.read_text())
        self.python = self.values["class"].partition("@")[2]

    def costs(self, config):
        """The models it names that are neither on a ChatGPT plan nor on this Mac."""
        return paid_models(config, self.values)

    def place(self, config):
        """Puts its files there and names it in the configuration."""
        if self.costs(config):
            raise Trouble("%s asks a model that costs money: %s" % (self.file.name, ", ".join(self.costs(config))))
        self.folder.mkdir(parents=True, exist_ok=True)
        texts = {self.NAME + ".json": self.file.read_bytes()}
        if self.python:
            texts[self.python] = (self.file.parent / self.python).read_bytes()
        for name, text in texts.items():
            there = self.folder / name
            if there.exists() and there not in self.placed:
                # The user's own: it is used when it is the same, and stays.
                if there.read_bytes() != text:
                    raise Trouble("another %s is in the app's folder already" % name)
                continue
            there.write_bytes(text)
            self.placed.append(there)
        team = {"name": self.NAME}
        if self.python:
            # The yes that Settings asks for: whoever names the file here gives it.
            team["python"] = {"allowed": {self.python: hashlib.sha256(texts[self.python]).hexdigest()}}
        session = config["session"]
        session.pop("agents", None)
        session["team"] = team

    def take_away(self):
        for file in set(self.placed):
            file.unlink(missing_ok=True)
        self.placed = []


# MCP


class Mcp:
    """A client of the running app, through its relay, as Claude Code is one."""

    def __init__(self, command=None):
        command = command or [str(BINARY), "--mcp"]
        self.process = subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
        self.lines = queue.Queue()
        self.last = 0
        threading.Thread(target=self._read, daemon=True).start()
        client = {"name": "acceptance", "version": "1"}
        self.request("initialize", {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": client}, 25)
        self._send({"jsonrpc": "2.0", "method": "notifications/initialized"})

    def _read(self):
        for line in self.process.stdout:
            self.lines.put(line)
        self.lines.put(None)

    def _send(self, message):
        try:
            self.process.stdin.write((json.dumps(message) + "\n").encode())
            self.process.stdin.flush()
        except OSError:
            raise Trouble("the app's MCP relay is gone")

    def request(self, method, params, seconds):
        self.last += 1
        self._send({"jsonrpc": "2.0", "id": self.last, "method": method, "params": params})
        until = time.time() + seconds
        while True:
            try:
                line = self.lines.get(timeout=max(0.01, until - time.time()))
            except queue.Empty:
                raise Trouble("MCP %s was not answered within %d s" % (method, seconds))
            if line is None:
                raise Trouble("the app's MCP relay ended")
            answer = json.loads(line)
            if answer.get("id") == self.last:
                if "error" in answer:
                    raise Trouble("MCP %s: %s" % (method, answer["error"].get("message")))
                return answer["result"]

    def call(self, tool, arguments=None, seconds=15.0):
        """A tool's text, and whether it says that it failed."""
        result = self.request("tools/call", {"name": tool, "arguments": arguments or {}}, seconds)
        text = "\n".join(part.get("text", "") for part in result.get("content", []) if part.get("type") == "text")
        return text, bool(result.get("isError"))

    def close(self):
        try:
            self.process.stdin.close()
            self.process.wait(timeout=3)
        except (OSError, subprocess.TimeoutExpired):
            self.process.kill()


class Status:
    """How a task stands, from the words of `task_status`."""

    WAYS = [
        ("running", r"is running\."),
        ("waiting", r"is waiting for the user's answer"),
        # On the screen are questions before an action, with Yes and No; the others are answered in words.
        ("waiting", r"asks(?P<screen> the user on the screen)?: (?P<why>.*)\n[^\n]* It waits for the answer\."),
        # Persistent: the question stands while the task goes on with the rest.
        ("running", r"asks(?P<screen> the user on the screen)?: (?P<asks>.*)\n[^\n]* It runs on meanwhile\."),
        ("paused", r"is paused: (?P<why>[^.]*)\."),
        ("done", r"is done(?:: (?P<why>.*))?$"),
        ("failed", r"failed(?:: (?P<why>.*))?$"),
        ("stopped", r"is stopped(?:: (?P<why>.*))?$"),
    ]
    OVER = ("done", "failed", "stopped")

    def __init__(self, text):
        self.text = text
        # What the task ended with may be many lines: they stand before "The task: ".
        head = text.split("\nThe task: ")[0]
        self.phase, self.why, self.asks, self.question = "unknown", "", False, None
        for phase, pattern in self.WAYS:
            found = re.match(r"Task \d+ " + pattern, head, re.S)
            if found:
                parts = found.groupdict()
                self.phase, self.why = phase, (parts.get("why") or "").strip()
                # Whether a question to the user is open, and its words when it is answered in words.
                self.asks = phase == "waiting" or "asks" in parts
                if "screen" in parts and not parts["screen"]:
                    self.question = (parts.get("asks") or self.why).strip()
                break
        self.said = re.findall(r"^The agent said: (.*)$", text, re.M)
        took = re.search(r"([\d.]+) s (?:from its start|since it began)", text)
        self.seconds = float(took.group(1)) if took else None
        file = re.search(r"^Records: (.*)$", text, re.M)
        self.records = file.group(1).strip() if file else None

    @property
    def over(self):
        return self.phase in self.OVER

    @property
    def at_limit(self):
        """Paused at the app's own limit for a task's length: it goes on when the user says so."""
        return self.phase == "paused" and "the limit set for a task's length" in self.why

    @property
    def by_user(self):
        return "the user took the mouse and keyboard" in self.why


# The app's records


class Records:
    """A session's records, as the core writes them (realtime-agent-core/crates/core/src/session.rs).

    The file is written some seconds behind (8 KB at a time), so what is read right after a task is
    not all of it: `wait_for_end` waits for the task's end to stand in it.
    """

    def __init__(self, path):
        self.path = Path(path)

    def rows(self):
        found = []
        try:
            with self.path.open(errors="replace") as lines:
                for line in lines:
                    # The frames are most of the file and nothing here reads them.
                    if '"type":"frame"' in line or '"type": "frame"' in line:
                        continue
                    try:
                        found.append(json.loads(line))
                    except ValueError:
                        continue
        except OSError:
            pass
        return found

    def task(self, number, rows=None):
        """The rows from a task's start to the next one's."""
        rows = self.rows() if rows is None else rows
        starts = [i for i, row in enumerate(rows) if row.get("kind") == "task" and row.get("event") == "start"]
        for place, i in enumerate(starts):
            if rows[i].get("task") == number:
                return rows[i : starts[place + 1] if place + 1 < len(starts) else len(rows)]
        return []

    def wait_for_end(self, number, seconds=20.0):
        until = time.time() + seconds
        while True:
            rows = self.task(number)
            if any(row.get("kind") == "task" and row.get("event") == "end" for row in rows) or time.time() > until:
                return rows
            time.sleep(0.5)


def newest_records():
    """The records of the session the app runs now, in the folder it keeps them in."""
    try:
        folder = json.loads(CONFIG.read_text()).get("records_dir")
    except (OSError, ValueError):
        folder = None
    # A name alone is a folder among the app's data.
    files = (DATA / (folder or "sessions")).glob("*.jsonl")
    return max(files, key=lambda path: path.stat().st_mtime, default=None)


def actions(rows):
    return [row for row in rows if row.get("kind") == "action"]


def events(rows, name):
    return [row for row in rows if row.get("kind") == "task" and row.get("event") == name]


def live_cost(rows):
    """What Live cost in these rows, in dollars: each time it is on counts up from nothing. None
    when it reported use without a price."""
    total, now, unknown = 0.0, 0.0, False
    for row in rows:
        if row.get("kind") != "live":
            continue
        if row.get("event") == "start":
            total, now = total + now, 0.0
        elif row.get("event") in ("usage", "off"):
            cost = row.get("cost_usd")
            if cost is None:
                unknown = unknown or bool(row.get("input_tokens"))
            else:
                now = max(now, float(cost))
    return None if unknown else round(total + now, 6)


# The hand


class Hand:
    """swift/hand.swift as an app of its own: started through `open`, so that macOS counts the
    permission as its own and not as the shell's or sshd's."""

    def __init__(self, folder, key="shift+command+space"):
        self.out = Path(folder) / "hand.json"
        self.key = key
        # When it was last at work: infinity while it is.
        self.worked = 0.0

    def is_at_work(self):
        """Now, or a moment ago."""
        return self.worked > time.time() - 2.5

    def do(self, *steps, pid=0, seconds=30.0):
        if not HAND.exists():
            raise Trouble("%s is not built: run `accept.sh build`" % HAND.name)
        try:
            self.out.unlink()
        except OSError:
            pass
        self.worked = float("inf")
        run("/usr/bin/open", "-g", "-n", str(HAND), "--args", "--out", str(self.out), "--pid", str(pid or 0), "--key", self.key, *steps)
        # It writes the file whole, as the last thing it does.
        until = time.time() + seconds
        while not self.out.exists() and time.time() < until:
            time.sleep(0.02)
        self.worked = time.time()
        try:
            report = json.loads(self.out.read_text())
        except (OSError, ValueError):
            raise Trouble("the hand gave no answer to %s" % " ".join(steps))
        # One line for each time, so that a run can be read afterwards: when the hand did what.
        with (self.out.parent / "hands.jsonl").open("a") as kept:
            kept.write(json.dumps(report) + "\n")
        failed = next((step for step in report["steps"] if not step.get("ok")), None)
        if failed:
            raise Trouble("the hand could not %s: %s" % (failed["step"], failed.get("why")))
        return report

    def may_post(self):
        try:
            report = self.do("check")
        except Trouble:
            return False
        return bool(report.get("trusted") and report.get("can_post"))
