"""The acceptance of Lighten on a real Mac: see docs/code/acceptance.md. Run it through accept.sh.

    list                    the tests, the seconds each is expected to take, and the sum
    build                   makes the test apps in ~/Applications and the hand (also part of prepare)
    grant                   asks macOS to ask the user to let the hand use the mouse (once)
    prepare                 whether the tests can run now; opens nothing in front
    run [names] [--again] [--model NAME]
                            runs them in turn; goes on where the last run stopped
    report                  the last run as a table in Markdown
    restore                 puts the user's configuration back, should a run have been cut off
    live-say TEXT SECONDS   one turn of Live by text, counted
    clean                   removes the test apps

Without names it is the small tests (cases.py) that cost nothing. The real tasks (real.py) and Live
are run only when they are named: `run real-voice`, `run quote-voice`, `prepare real-voice`. In
`real-voice` their words are spoken to the app, in `real` they are typed, and in `real-live` they go
to Live, which costs the turns it counts.

Python 3.9, the standard library and macOS' own tools only.
"""

from __future__ import annotations

import argparse
import contextlib
import fcntl
import hashlib
import json
import os
import plistlib
import shutil
import signal
import socket
import subprocess
import sys
import threading
import time
from pathlib import Path

import cases
import chrome
import mac
import real
import speech
from mac import Trouble
from stage import PORT, Stage

ROOT = Path(__file__).resolve().parent
RUNS = ROOT / "runs"
LIVE = ROOT / "live-turns.json"
STATES = Path("/tmp/ra-accept")
# Over all runs: every sentence there is for Live once, and what they may cost together.
LIVE_TURNS, LIVE_DOLLARS = 28, float(os.environ.get("LIVE_DOLLARS", "1.0"))
CODE = Path("/Applications/Visual Studio Code.app")
APPS = mac.HOME / "Applications"
# How long nobody may have touched the machine: before the tests are said to be ready, and before
# they start.
QUIET_S, START_QUIET_S = 60, 10

# The groups in turn, each with what it needs of the app's configuration: the app starts anew
# before each, which takes about RESTART_S.
GROUPS = {
    "ordinary": {},
    "persistent": {"persistent": True},
    # Low ones, so that a short task comes to them; the checklist takes a round for each of its steps.
    "limits": {"limits": {"ordinary": {"rounds": 3}}},
    "limits-persistent": {"persistent": True, "limits": {"persistent": {"rounds": 3}}},
    "limits-minutes": {"limits": {"ordinary": {"rounds": 0, "minutes": 0.15}}},
    # A person answers when a task asks to go on after its rounds; nobody is here, and how many it took is in the records.
    "real-voice": {"limits": {"ordinary": {"rounds": 150}}},
    "real": {"limits": {"ordinary": {"rounds": 150}}},
    "real-live": {"live": True, "limits": {"ordinary": {"rounds": 150}}},
    "live": {"live": True, "budget": LIVE_DOLLARS},
    "persistent-live": {"persistent": True, "live": True, "budget": LIVE_DOLLARS},
}
RESTART_S = 8
# The team the tests are done with, other than one model alone (`--team`).
TEAM = None

# The test apps and the mode of swift/target.swift each runs in.
TARGETS = {cases.NOTES: "notes", cases.DRAWING: "drawn", cases.CHECK: "steps"}

REAL = [
    cases.Case(task.name + end, "real" + end, task.title, task.expect, real.as_test(task, driver), task.needs + needs, task.limit + more)
    for driver, end, needs, more in (
        (real.ByVoice, "-voice", ("voice",), 300), (real.ByTask, "", (), 120), (real.ByLive, "-live", ("live", "hand"), 120),
    )
    for task in real.TASKS
    if driver is not real.ByLive or len(task.turns) > 1 or task is real.Grid
]
ALL = cases.CASES + REAL
# What a plain `run` does: Live costs money and the real tasks take long, so both are asked for.
SMALL = [case for case in cases.CASES if "live" not in case.needs]

LOOK_AT = [
    "the avatar does not blink while a task runs and when it ends",
    "the idle bar is narrow and centred",
]


# Models for the tests alone, as entries of the configuration's `models` (`--add-model`).
ADDED = []


def with_added(config):
    return {**config, "models": config.get("models", []) + ADDED}


class Interrupted(Exception):
    """A person came, or the screen locked: the run ends here and can go on later."""


class OverTime(Exception):
    """The test took longer than it may."""


def slug(name):
    return name.lower().replace(" ", "-")


def state_file(name):
    return STATES / (slug(name) + ".json")


def app_path(name):
    return APPS / (name + ".app")


# Whether a person came


class Watch(threading.Thread):
    """Looks each second whether the screen locked or a person used the mouse or the keyboard."""

    EVERY_S = 1.0

    def __init__(self, acting=lambda: False):
        super().__init__(daemon=True)
        self.acting = acting
        self.reason = None
        self.last_input = None
        # Whether input that programs post moves the devices' clock too: seen by `calibrate`.
        self.counts_posted = None
        self.over = threading.Event()

    def look(self, now, locked, idle, acting):
        if locked:
            self.reason = self.reason or "the screen locked"
        if idle is None:
            return
        at = now - idle
        before, self.last_input = self.last_input, at if self.last_input is None else max(at, self.last_input)
        if before is None or at <= before + 0.7:
            return
        # A task's or the hand's own events, where they count: there the app's own word, which
        # tells its events from a person's, is what ends the task and the run.
        if acting and self.counts_posted is not False:
            return
        self.reason = self.reason or "a person used the mouse or the keyboard"

    def run(self):
        while not self.over.wait(self.EVERY_S):
            self.look(time.time(), mac.is_locked(), mac.idle_seconds(), self.acting())

    def calibrate(self, hand):
        """The hand moves the pointer a little: does the devices' clock begin anew?"""
        before = mac.idle_seconds()
        hand.do("move", "home")
        after = mac.idle_seconds()
        if before is not None and after is not None:
            self.counts_posted = after < before


class NoOtherChrome(threading.Thread):
    """While real tasks run there is no Chrome but theirs. One without a profile of ours is the
    user's, signed in as them, and the app under test may open it and write a draft or an event
    there. It is ended before its first page is up, and the run with it. The small tests open pages
    of their own in it, and nothing there is anybody's."""

    EVERY_S = 0.25

    def __init__(self, watch):
        super().__init__(daemon=True)
        self.watch, self.over, self.told, self.on = watch, threading.Event(), set(), False

    def look(self):
        for pid, command in chrome.others():
            if "--user-data-dir=" in command or "/usr/bin/open" in command:
                continue
            self.watch.reason = self.watch.reason or "the user's own Chrome was opened during the tests: it was closed at once"
            mac.end(pid, hard=pid in self.told)
            self.told.add(pid)

    def run(self):
        while not self.over.wait(self.EVERY_S):
            if self.on:
                self.look()


# What a test works with


class Page:
    def __init__(self, bench, scene, key, address):
        self.bench, self.scene, self.key, self.address = bench, scene, key, address

    def state(self):
        return self.bench.stage.state(self.key)

    def events(self):
        return self.bench.stage.of(self.key)


class Sheet:
    """The checklist app, read like a page."""

    def __init__(self, bench):
        self.bench = bench

    def state(self):
        return self.bench.target(cases.CHECK)

    def events(self):
        return [dict(press, what="click") for press in self.state().get("presses", [])]


class Running:
    """A task the app works on."""

    def __init__(self, bench, number):
        self.bench, self.number = bench, number
        self.status = None

    def look(self, wait=0):
        text, failed = self.bench.mcp.call("task_status", {"task_id": self.number, "wait_seconds": wait}, 15 + wait)
        if failed:
            raise Trouble(text)
        self.status = mac.Status(text)
        if self.status.over:
            # The watch looks once a second: its last events may be news to it after its end.
            self.bench.acted = max(self.bench.acted, time.time())
        self.bench.records = self.status.records or self.bench.records
        return self.status

    def wait(self, until=(), limit=None, by_hand=False):
        """Until the task is over, stands in one of `until`, or asks the user, who is not there:
        then it is stopped. At `limit` seconds it is stopped too."""
        end = time.time() + limit if limit else None
        while True:
            status = self.look(wait=1)
            if status.by_user and not by_hand:
                raise Interrupted("a person used the mouse or the keyboard during the task")
            if status.over:
                self.bench.running = None
                return status
            if status.phase in until:
                return status
            if status.phase == "waiting" or (end and time.time() > end):
                self.stop()
                return status
            self.bench.check()
            if status.phase == "paused":
                time.sleep(0.2)

    def stop(self):
        self.bench.mcp.call("stop")
        self.bench.running = None


class Bench:
    """One run's tools for the tests of cases.py."""

    interrupted, failed = Interrupted, cases.Failed

    def __init__(self, folder, stage, hand, watch):
        self.folder, self.stage, self.hand, self.watch = Path(folder), stage, hand, watch
        self.mcp = None
        self.deadline = None
        self.running = None
        self.records = None
        self.last_task = None
        # Checks on the records, made once the app has written them all: (test, check, file, task or,
        # for all rows of the session, None).
        self.deferred = []
        self.app_began()
        self.name = ""
        self.made = 0
        self.launched = []
        self.electron = None
        self.live = None
        # When the app last acted, or may have, without a task.
        self.acted = 0.0
        self.may_close = True
        # The processes there were when the test began.
        self.before = set()

    def app_began(self):
        """The app was started anew: it counts its tasks from 1. `newest` is the last it began, and
        `spoken` how many sentences were said to it."""
        self.newest = self.spoken = 0

    # Time and people

    def check(self):
        if self.watch.reason:
            raise Interrupted(self.watch.reason)
        if self.deadline and time.time() > self.deadline:
            raise OverTime()

    def is_acting(self):
        """Whether input may be the app's: a task is under way, or it acted a moment ago. Between a task
        and the next words the machine is the app's no more: who uses it then is a person."""
        status = self.running and self.running.status
        return bool(self.running and not (status and status.over)) or self.acted > time.time() - 2.5

    def sleep(self, seconds):
        end = time.time() + seconds
        while time.time() < end:
            self.check()
            time.sleep(min(0.2, max(0.0, end - time.time())))

    def until(self, what, seconds):
        """Waits until `what()` is true; whether it came to that."""
        end = time.time() + seconds
        while time.time() < end:
            if what():
                return True
            self.check()
            time.sleep(0.05)
        return bool(what())

    # Tasks

    def begin(self, text):
        said, failed = self.mcp.call("run_task", {"task": text})
        if failed:
            # Only the user's own stop key does this.
            if "the user stopped agents" in said:
                raise Interrupted("a person pressed the stop key")
            raise Trouble(said)
        number = int(said.split("Task ", 1)[1].split()[0])
        return self.follow(number)

    def follow(self, number):
        self.newest = self.last_task = number
        self.running = Running(self, number)
        return self.running

    def follow_next(self):
        """The task after the last known one, should the app have begun it by itself; or None. What
        Live does by itself is counted with the tasks and is none."""
        for number in range(self.newest + 1, self.newest + 30):
            try:
                Running(self, number).look()
            except Trouble:
                continue
            return self.follow(number)
        return None

    # Speech, to an app that hears the files of a folder

    @property
    def speech(self):
        return STATES / "speech"

    def speak(self, words):
        """Says the words to the app, after what it is hearing now; the seconds they take."""
        self.until(lambda: not self.is_speaking(), 120)
        self.spoken += 1
        seconds = speech.say(words, self.speech / ("%03d.wav" % self.spoken))
        # The task they begin may act before it is seen here.
        self.acted = time.time() + seconds + 10
        return seconds

    def is_speaking(self):
        """Whether words are being said or written down: the app then takes their file away."""
        return any(self.speech.glob("*.wav"))

    def hush(self):
        """Waits for the end of what is being said, and for the task it begins: the next test would get
        it. Not when a person came: the app is then stopped at once."""
        end = time.time() + 120
        while self.is_speaking() and not self.watch.reason and time.time() < end:
            time.sleep(0.2)
            if not self.is_speaking():
                time.sleep(1)
        while self.follow_next():
            pass

    def task(self, text, limit=None):
        """Gives the app a task and waits until it is over, or asks the user something."""
        status = self.begin(text).wait(limit=limit)
        time.sleep(0.3)
        return status

    def act(self, *lines):
        """Lines the app does without a model."""
        text, failed = self.mcp.call("observe")
        if failed:
            raise Trouble(text)
        frame = int(text.split("Frame ", 1)[1].split(":")[0])
        # Said before it acts: the watch would take the app's own move for a person's.
        self.acted = time.time() + 40
        try:
            said, failed = self.mcp.call("act", {"frame_id": frame, "lines": list(lines)}, 40)
        finally:
            self.acted = time.time()
        self.mcp.call("stop")
        if failed:
            raise Trouble(said)

    def later(self, check):
        """`check(rows)` on the task's records, once they are written: (passed, what was seen)."""
        self.deferred.append((self.name, check, self.records, self.last_task))

    def later_on_all(self, check):
        """The same on all records of the session that runs now."""
        self.deferred.append((self.name, check, mac.newest_records(), None))

    # Pages

    def expect_page(self, scene, **options):
        """A page the app itself is to open."""
        self.made += 1
        key = "%s-%d-%d" % (scene, os.getpid() % 1000, self.made)
        return Page(self, scene, key, self.stage.address(scene, key, **options))

    def page(self, scene, browser, settle=0.8, **options):
        """Opens a page in a browser, in front, and waits until it stands there."""
        page = self.expect_page(scene, **options)
        name, bundle = cases.BROWSERS[browser]
        mac.run("/usr/bin/open", "-a", name, page.address)
        if not self.until(lambda: page.state(), 15):
            raise Trouble("%s did not open the test page" % name)
        self.until(lambda: mac.front_app().get("bundle") == bundle, 3)
        self.sleep(settle)
        return page

    def until_step(self, target, step):
        """Waits until so many buttons of a checklist are pressed."""
        if not self.until(lambda: target.state().get("step", 0) >= step or self.running.look().phase != "running", 30):
            raise cases.Failed("the task did not come to step %d of the checklist within 30 s" % step)
        if target.state().get("step", 0) < step:
            status = self.running.status
            # The hand has not moved yet.
            if status.by_user:
                raise Interrupted("a person used the mouse or the keyboard during the task")
            raise cases.Failed("the task no longer ran before step %d: %s %s" % (step, status.phase, status.why[:80]))

    def close_pages(self):
        """The test's pages close themselves. One that may not is closed by the app, with a key and
        only while its window is in front and says that it is over. The pages still open."""
        left = self.stage.close()
        for _ in left if self.may_close else []:
            said, failed = self.mcp.call("observe")
            if failed or "This test is over" not in said:
                break
            # With many tabs open the app may ask the user first, who is not there: once is enough.
            self.may_close = False
            self.act("press cmd+w")
            self.may_close = True
        self.until(lambda: not self.stage.open_keys(), 1 if left else 0)
        return self.stage.open_keys()

    # Apps

    def target(self, name):
        try:
            return json.loads(state_file(name).read_text())
        except (OSError, ValueError):
            return {}

    def start_target(self, name, settle=0.8):
        self.end_target(name)
        try:
            state_file(name).unlink()
        except OSError:
            pass
        mac.run("/usr/bin/open", "-a", str(app_path(name)))
        if not self.until(lambda: self.target(name), 10):
            raise Trouble("%s did not start" % name)
        self.sleep(settle)

    def checklist(self):
        self.start_target(cases.CHECK)
        return Sheet(self)

    def end_target(self, name):
        for pid, _ in mac.processes(str(app_path(name)) + "/Contents/MacOS/"):
            mac.quit_app(pid)

    def file(self, name, text):
        path = self.folder / "files" / name
        path.parent.mkdir(exist_ok=True)
        path.write_text(text)
        return path

    def start_electron(self, file):
        """Visual Studio Code with settings of its own: the user's window, extensions and session
        are another process's and stay as they are."""
        self.electron = self.folder / "code"
        settings = self.electron / "User" / "settings.json"
        settings.parent.mkdir(parents=True, exist_ok=True)
        quiet = {
            "workbench.startupEditor": "none",
            "workbench.secondarySideBar.defaultVisibility": "hidden",
            "security.workspace.trust.enabled": False,
            "telemetry.telemetryLevel": "off",
            "update.mode": "none",
            "extensions.autoUpdate": False,
            "files.autoSave": "off",
            "chat.commandCenter.enabled": False,
        }
        settings.write_text(json.dumps(quiet, indent=1))
        own = ["--user-data-dir", str(self.electron), "--extensions-dir", str(self.electron / "extensions")]
        mac.run("/usr/bin/open", "-n", "-a", str(CODE), "--args", *own, "--skip-welcome", "--skip-release-notes", str(file))
        if not self.until(lambda: self.electron_pid() and mac.front_app().get("pid") == self.electron_pid(), 25):
            raise Trouble("Visual Studio Code did not come to the front")
        self.sleep(3)

    def electron_pid(self):
        for pid, command in mac.processes(str(self.electron)):
            if command.startswith(str(CODE / "Contents" / "MacOS")) and "--type=" not in command:
                return pid
        return None

    # The app's own card, menu and Live

    def press(self, button):
        """A person's click on a button of the app's card; when it was, in seconds since 1970."""
        step = self.hand.do("press:" + button, pid=mac.app_pid())["steps"][0]
        return step["pressed_ms"] / 1000

    def answer_on_card(self, answer):
        """A person's click on the button of the card that says "Yes", "No" or, at a limit, "Continue".
        What is on the first two is what they do, so they are known by their keys; the last says too how
        much more it gives. The hand knows a button by all that is written on it."""
        texts = [one["text"] for one in self.hand.do("read", pid=mac.app_pid())["steps"][0]["texts"]]
        key = {"No": "⌃⌥Esc", "Yes": "⌃⌥Return"}.get(answer)
        fits = [text for text in texts if (text.endswith(key) if key else text.startswith(answer))]
        return self.press(min(fits, key=len, default=key or answer))

    def ask(self, text):
        """The app's start key, the text, Return."""
        self.hand.do("ask:" + text, pid=mac.app_pid())

    def answer(self, words):
        """The answer to a question that the task under way asks in words, as if it were typed."""
        said, failed = self.mcp.call("say", {"text": words})
        if failed:
            raise Trouble(said)

    def live_on(self):
        """Live without the microphone and without its voice: only text reaches it."""
        said, failed = self.mcp.call("live", {"on": True, "microphone": False, "speaker": False}, 60)
        if failed:
            raise Trouble(said)
        self.records = mac.newest_records()

    def live_says(self, text):
        self.live.note(self.records)
        self.live.take(text)
        said, failed = self.mcp.call("live_say", {"text": text})
        if failed:
            raise Trouble(said)
        self.acted = time.time() + 25

    # Before and after each test

    def set_up(self, name, limit):
        self.name = name
        self.last_task = self.running = None
        self.deadline = time.time() + limit
        self.before = {pid for pid, _ in mac.processes("/Contents/MacOS/")}
        self.check()

    def tear_down(self):
        """Ends what the test left: its task, through the app's own stop, its pages and its apps."""
        self.deadline = None
        # No later than here: a task that ends now would act no more, but its last events count.
        self.acted = max(self.acted, time.time()) if self.running else self.acted
        if self.is_speaking():
            self.hush()
        if self.running:
            try:
                self.running.stop()
            except Trouble:
                self.running = None
        try:
            left = self.close_pages()
        except (Trouble, Interrupted):
            left = self.stage.open_keys()
        for name in TARGETS:
            self.end_target(name)
        if self.electron and self.electron_pid():
            mac.quit_app(self.electron_pid())
        self.electron = None
        return left


# Live: six turns, one dollar


class LiveCount:
    """The turns of Live and their cost, over all runs, in live-turns.json."""

    def __init__(self, file=LIVE):
        self.file = Path(file)
        try:
            self.kept = json.loads(self.file.read_text())
        except (OSError, ValueError):
            self.kept = {"turns": [], "cost_usd": {}}

    def keep(self):
        self.file.write_text(json.dumps(self.kept, indent=1, ensure_ascii=False) + "\n")

    @property
    def left(self):
        return max(0, LIVE_TURNS - len(self.kept["turns"]))

    @property
    def cost(self):
        return round(sum(self.kept["cost_usd"].values()), 4)

    def take(self, text):
        """Counts a turn before it is said, or refuses it."""
        if not self.left:
            raise Trouble("Live had its %d turns: no more are said" % LIVE_TURNS)
        if self.cost >= LIVE_DOLLARS:
            raise Trouble("Live cost $%.4f of the $%.2f it may: no more turns" % (self.cost, LIVE_DOLLARS))
        self.kept["turns"].append({"at": time.strftime("%Y-%m-%d %H:%M:%S"), "text": text})
        self.keep()

    def note(self, records):
        """What the records of a session say that Live cost there so far."""
        if not records:
            return self.cost
        rows = mac.Records(records).rows()
        cost = mac.live_cost(rows)
        # A use without a price could be any sum: nothing more is said then.
        self.kept["cost_usd"][str(records)] = LIVE_DOLLARS if cost is None else cost
        self.keep()
        return self.cost


# The test apps


# Where `scripts/signing-identity.sh` keeps the identity that this Mac's own builds of the app are signed with.
KEYCHAIN = mac.HOME / "Library" / "Keychains" / "realtime-agent-signing.keychain-db"
KEYCHAIN_PASSWORD = mac.SUPPORT / "signing-keychain.pass"


def sign(app):
    """Signs a test app with this Mac's own identity, for what the user allowed it holds for the next build too then;
    where there is none, for this build alone. What went wrong, or \"\"."""
    ad_hoc = ["/usr/bin/codesign", "--force", "--sign", "-", str(app)]
    told = lambda *command: subprocess.run(command, capture_output=True, text=True)
    if not (KEYCHAIN.exists() and KEYCHAIN_PASSWORD.exists()):
        done = told(*ad_hoc)
        return done.stderr if done.returncode else ""
    security = "/usr/bin/security"
    told(security, "unlock-keychain", "-p", KEYCHAIN_PASSWORD.read_text().strip(), str(KEYCHAIN))
    # codesign looks for an identity only in the keychains of the user's list.
    before = [line.strip().strip('"') for line in told(security, "list-keychains", "-d", "user").stdout.splitlines()]
    told(security, "list-keychains", "-d", "user", "-s", *before, str(KEYCHAIN))
    try:
        done = told("/usr/bin/codesign", "--force", "--sign", "Realtime Agent Local Signing", "--keychain", str(KEYCHAIN), str(app))
    finally:
        told(security, "list-keychains", "-d", "user", "-s", *before)
    return done.stderr if done.returncode else ""


def swift_build(source, app, name, plist, *flags):
    """Compiles one Swift file into an app of its own, unless it is there from the same source:
    where it is signed for that build alone, so is the user's permission for it."""
    plist = dict(
        plist,
        CFBundleExecutable=slug(name),
        CFBundleName=name,
        CFBundleDisplayName=name,
        CFBundleIdentifier="acceptance." + slug(name),
        CFBundlePackageType="APPL",
        CFBundleShortVersionString="1",
        LSMinimumSystemVersion="13.0",
        NSHighResolutionCapable=True,
        AcceptSource=hashlib.sha256(source.read_bytes()).hexdigest(),
    )
    old = app / "Contents" / "Info.plist"
    try:
        if plistlib.loads(old.read_bytes()) == plist:
            return False
    except (OSError, ValueError):
        pass
    shutil.rmtree(app, ignore_errors=True)
    (app / "Contents" / "MacOS").mkdir(parents=True)
    old.write_bytes(plistlib.dumps(plist))
    program = app / "Contents" / "MacOS" / slug(name)
    compiler = ["/usr/bin/xcrun", "swiftc", "-O", "-swift-version", "5", *flags, "-o", str(program), str(source)]
    done = subprocess.run(compiler, capture_output=True, text=True)
    wrong = done.stderr if done.returncode else sign(app)
    if wrong:
        shutil.rmtree(app, ignore_errors=True)
        raise Trouble("%s was not built: %s" % (name, wrong.strip()[-1500:]))
    register = "/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister"
    mac.run(register, "-f", str(app), seconds=30)
    return True


def build():
    new = []
    if swift_build(ROOT / "swift" / "hand.swift", mac.HAND, mac.HAND.stem, {"LSUIElement": True}, "-D", "HAND", "-parse-as-library"):
        new.append(mac.HAND.stem)
    for name, mode in TARGETS.items():
        plist = {"AcceptMode": mode, "AcceptFile": str(state_file(name)), "NSPrincipalClass": "NSApplication"}
        if swift_build(ROOT / "swift" / "target.swift", app_path(name), name, plist):
            new.append(name)
    return new


# What there is on this Mac


def read_config():
    try:
        return json.loads(mac.CONFIG.read_text())
    except (OSError, ValueError) as error:
        raise Trouble("%s could not be read: %s" % (mac.CONFIG, error))


def port_is_free():
    with socket.socket() as probe:
        probe.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        try:
            probe.bind(("127.0.0.1", PORT))
        except OSError:
            return False
    return True


def never_opened(app):
    """Whether macOS will ask before it opens this app, as it does once for one that was downloaded."""
    mark = subprocess.run(["/usr/bin/xattr", "-p", "com.apple.quarantine", str(app)], capture_output=True, text=True).stdout
    # The flags in base 16; 0x40: the user has said yes.
    return bool(mark) and not int(mark.split(";")[0], 16) & 0x40


def missing(config, hand, live=None, chosen=()):
    """Why tests that need a thing cannot run: {need: why}."""
    gone = real.missing([case for case in chosen if case.group.startswith("real")])
    words = [turn.words for task in real.TASKS for turn in task.turns if any(case.name == task.name + "-voice" for case in chosen)]
    why = speech.missing(config.get("voice") or {}, words) if words else None
    if why:
        gone["voice"] = why
    if not Path("/Applications/Safari.app").exists():
        gone["safari"] = "Safari is not here"
    if not Path("/Applications/Google Chrome.app").exists():
        gone["chrome"] = "Google Chrome is not in /Applications"
    if not CODE.exists():
        gone["electron"] = "Visual Studio Code is not in /Applications"
    elif never_opened(CODE):
        gone["electron"] = "Visual Studio Code was never opened from /Applications: macOS would ask about it, and its question stays in front of all that follows"
    if not all(app_path(name).exists() for name in TARGETS):
        gone["target"] = "the test apps are not built (accept.sh build)"
    if not hand.may_post():
        gone["hand"] = "Acceptance Hand may not use the mouse: accept.sh grant, with the user there"
    session = config.get("session", {})
    if not session.get("live") and not any(agent.get("live") is not None for agent in session.get("agents", [])):
        gone["live"] = "the configuration has no Live agent"
    elif not config.get("voice", {}).get("live", {}).get("consent"):
        gone["live"] = "the user has not agreed to Live in the app yet"
    elif not (live or LiveCount()).left:
        gone["live"] = "Live had its %d turns" % LIVE_TURNS
    return gone


def hand_for(config, folder):
    return mac.Hand(folder, (config.get("hotkeys") or {}).get("start") or "shift+command+space")


def find_windows(hand):
    """Where the list of windows comes from: asked here, or, when a shell over ssh is told
    nothing, asked by the hand, which runs in the user's own session."""
    if mac.windows():
        return "read here"
    if mac.HAND.exists():
        mac.windows = lambda: hand.do("windows")["steps"][0]["windows"]
        if mac.windows():
            return "read by the hand (a shell over ssh is not told them)"
    return None


def version():
    try:
        with open(mac.APP / "Contents" / "Info.plist", "rb") as info:
            plist = plistlib.load(info)
    except OSError:
        raise Trouble("%s is not there" % mac.APP)
    return "%s (%s)" % (plist.get("CFBundleShortVersionString"), plist.get("CFBundleVersion"))


def named(names):
    """The tests of these names or groups; without any, the small ones that cost nothing."""
    return [case for case in ALL if case.name in names or case.group in names] if names else list(SMALL)


def prepare(model=None, names=()):
    """Prints what is ready and what is not; whether the tests can run."""
    ready = True

    def line(good, what, needed=True):
        nonlocal ready
        ready = ready and (good or not needed)
        print("%s  %s" % ("ok   " if good else ("NO   " if needed else "skip "), what), flush=True)

    try:
        line(True, "Lighten %s" % version())
        config = read_config()
    except Trouble as trouble:
        line(False, str(trouble))
        return False
    try:
        line(True, "the model the tests use: %s, on the ChatGPT plan ($0)" % mac.chosen_model(with_added(config), model))
    except Trouble as trouble:
        line(False, str(trouble))
    line(True, "MCP is %s" % ("on" if config.get("mcp") else "off: the tests turn it on and leave it off again"))
    try:
        new = build()
        line(True, "the test apps are in ~/Applications" + (", new: %s" % ", ".join(new) if new else ""))
        if mac.HAND.stem in new:
            print("       the hand is a new build: a permission it had before is gone with the old one")
    except Trouble as trouble:
        line(False, str(trouble))
    if not mac.app_pid():
        mac.start_app(serves=False)
        print("       (the app was not running: started, behind the other windows)")
    status = mac.app_status()
    for name, words in (("screen_recording", "Screen Recording"), ("accessibility", "Accessibility")):
        line(status.get(name) is True, "the app has the permission %s" % words)
    line(port_is_free(), "port %d for the test pages" % PORT)
    RUNS.mkdir(exist_ok=True)
    hand = hand_for(config, RUNS)
    windows = find_windows(hand)
    line(bool(windows), "the windows on the screen: %s" % (windows or "not told, not even to the hand"))
    asked = named(names)
    gone = missing(config, hand, chosen=asked)
    for need in ("safari", "chrome", "electron", "target", "hand", "live") + (() if not names else tuple(sorted({need for case in asked for need in case.needs} - {"safari", "chrome", "electron", "target", "hand", "live"}))):
        tests = [case.name for case in asked if need in case.needs]
        if need in gone:
            line(False, "%s; these are left out: %s" % (gone[need], " ".join(tests)), needed=False)
        else:
            line(True, {"hand": "the hand may use the mouse", "live": "Live: %d turns left, $%.2f of $%.2f spent" % (LiveCount().left, LiveCount().cost, LIVE_DOLLARS)}.get(need, need))
    line(not mac.is_locked(), "the screen is not locked")
    end = time.time() + QUIET_S + 5
    while (mac.idle_seconds() or 0) < QUIET_S and time.time() < end:
        time.sleep(1)
    idle = mac.idle_seconds()
    line(idle is not None and idle >= QUIET_S, "nobody touched the machine for %s s (%d needed)" % ("?" if idle is None else int(idle), QUIET_S))
    chosen = [case for case in asked if not any(need in gone for need in case.needs)]
    print("\n%s: %d tests, about %s with the mouse in use" % ("ready" if ready else "NOT ready", len(chosen), minutes(expected(chosen))))
    return ready


# The run


def expected(chosen):
    groups = {case.group for case in chosen}
    return sum(case.expect for case in chosen) + RESTART_S * (len(groups) + 1)


def minutes(seconds):
    return "%d min %02d s" % divmod(int(round(seconds)), 60)


def runs():
    return sorted(path.parent for path in RUNS.glob("*/results.json"))


def load(folder):
    return json.loads((folder / "results.json").read_text())


class Run:
    def __init__(self, folder, model):
        self.folder, self.model = folder, model
        folder.mkdir(parents=True, exist_ok=True)
        os.chmod(str(folder), 0o700)
        self.kept = load(folder) if (folder / "results.json").exists() else {
            "app": version(), "model": model, "started": time.strftime("%Y-%m-%d %H:%M:%S"), "results": {}, "stopped": None,
        }
        self.kept["stopped"] = None

    @property
    def results(self):
        return self.kept["results"]

    def keep(self):
        part = self.folder / "results.part"
        part.write_text(json.dumps(self.kept, indent=1, ensure_ascii=False) + "\n")
        part.replace(self.folder / "results.json")

    def say(self, text):
        """To the screen and the log. A terminal that is gone is no reason to stop half-way."""
        with (self.folder / "log.txt").open("a") as log:
            log.write("%s %s\n" % (time.strftime("%H:%M:%S"), text))
        try:
            print(text, flush=True)
        except OSError:
            pass

    # The user's configuration

    @property
    def copy(self):
        return self.folder / "config.before.json"

    def save_config(self):
        """The copy is the user's file, byte for byte, readable by them alone. It is there exactly
        as long as the app has another."""
        content = mac.CONFIG.read_bytes()
        with os.fdopen(os.open(str(self.copy), os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600), "wb") as copy:
            copy.write(content)

    def start_group(self, group, bench):
        config = mac.test_config(with_added(json.loads(self.copy.read_text())), self.model, **GROUPS[group])
        if TEAM:
            TEAM.place(config)
        mac.stop_app()
        write_config(json.dumps(config, indent=2, ensure_ascii=False).encode())
        self.microphone = None
        if group == "real-voice":
            self.microphone = bench.speech
            shutil.rmtree(str(self.microphone), ignore_errors=True)
            self.microphone.mkdir(parents=True)
        self.start_app(bench)
        bench.mcp = mac.Mcp()

    def start_app(self, bench):
        mac.start_app(microphone=self.microphone)
        bench.app_began()

    # The tests

    def one(self, bench, case):
        """Runs one test and keeps what came of it."""
        self.say("%-24s %s" % (case.name, case.title))
        began = time.time()
        passed, seen, over = False, "", None
        try:
            bench.set_up(case.name, case.limit)
            passed, seen = case.does(bench)
        except OverTime:
            seen = "over its limit of %d s: ended through the app's stop" % case.limit
        except Interrupted as interruption:
            over = interruption
        except cases.Failed as failed:
            seen = str(failed)
        except Trouble as trouble:
            passed, seen = None, "could not be run: %s" % trouble
        if over is None and bench.watch.reason:
            over = Interrupted(bench.watch.reason)
        left = bench.tear_down()
        if over is not None:
            bench.deferred = [check for check in bench.deferred if check[0] != case.name]
            raise over
        if left:
            seen += "; %d page(s) did not close" % len(left)
        self.results[case.name] = {"passed": passed, "seconds": round(time.time() - began, 1), "seen": seen}
        self.keep()
        self.say("%24s %s  %.1f s  %s" % ("", verdict(passed), time.time() - began, seen))

    def check_records(self, bench):
        """The checks on the records: the app has ended, so all of them are written."""
        for name, check, file, task in bench.deferred:
            records = mac.Records(file) if file else None
            rows = (records.rows() if task is None else records.task(task)) if records else []
            passed, seen = check(rows) if rows else (False, "no records of task %s in %s" % (task, file))
            result = self.results.get(name)
            if not result:
                # Ended from the terminal in the middle of it.
                continue
            result["passed"] = result["passed"] and passed if result["passed"] is not None else None
            result["seen"] += "; " + seen
            if not passed or task is None:
                self.say("%-24s the records: %s" % (name, seen))
        bench.deferred = []
        self.keep()

    def do(self, chosen, gone, hand, live):
        """Runs the chosen tests, group by group. The user's configuration, their front app and
        whether the app ran come back however it ends."""
        stage = Stage(self.folder / "pages.jsonl")
        stage.start()
        ran, front = mac.app_pid(), mac.front_app()
        browsers = {name: running_app(name) for name, _ in cases.BROWSERS.values()}
        bench = None
        watch = Watch(lambda: bench.is_acting() or hand.is_at_work())
        bench = Bench(self.folder, stage, hand, watch)
        bench.live = live
        seconds = int(expected(chosen) * 2 + 300)
        self.save_config()
        awake = subprocess.Popen(["/usr/bin/caffeinate", "-di", "-t", str(seconds)])
        self.say("the Mac stays awake until %s at the latest" % time.strftime("%H:%M", time.localtime(time.time() + seconds)))
        began = time.time()
        no_other = NoOtherChrome(watch)
        try:
            watch.start()
            # One that was open before is the user's own doing and stays: the tests that need a
            # browser of theirs are left out then (`real.missing`).
            if not chrome.others():
                no_other.start()
            if "hand" not in gone:
                watch.calibrate(hand)
                self.say("input the hand posts %s for the devices' clock" % {True: "counts", False: "does not count", None: "may count"}[watch.counts_posted])
            for group in GROUPS:
                tests = [case for case in chosen if case.group == group]
                for case in tests:
                    why = next((gone[need] for need in case.needs if need in gone), None)
                    if why:
                        self.results[case.name] = {"passed": None, "seconds": 0, "seen": "left out: %s" % why}
                tests = [case for case in tests if not any(need in gone for need in case.needs)]
                if not tests:
                    continue
                self.say("\n%s: the app starts anew with the tests' configuration" % group)
                no_other.on = group.startswith("real")
                self.start_group(group, bench)
                try:
                    for case in tests:
                        self.one(bench, case)
                        if self.results[case.name]["passed"] is None:
                            self.again(bench)
                finally:
                    if GROUPS[group].get("live"):
                        cases.live_off(bench)
                    bench.mcp.close()
                    if bench.deferred and not watch.reason:
                        # Written some seconds behind; in a whole run the last of them is long there.
                        _, _, file, task = bench.deferred[-1]
                        if task is not None:
                            mac.Records(file).wait_for_end(task, 12)
                    mac.stop_app()
                    self.check_records(bench)
                    if GROUPS[group].get("live"):
                        self.say("Live cost $%.4f, %d turns left" % (live.note(bench.records), live.left))
        except Interrupted as interruption:
            self.kept["stopped"] = str(interruption)
        finally:
            no_other.over.set()
            self.kept["seconds_in_use"] = round(self.kept.get("seconds_in_use", 0) + time.time() - began, 1)
            self.keep()
            watch.over.set()
            stage.close(seconds=2)
            stage.stop()
            put_back(self.copy)
            if TEAM:
                TEAM.take_away()
            awake.terminate()
            if ran:
                try:
                    mac.start_app(serves=False)
                except Trouble as trouble:
                    self.say("the app did not come back: %s" % trouble)
            for name, before in browsers.items():
                if not before and running_app(name):
                    mac.quit_app(running_app(name))
            shutil.rmtree(str(self.folder / "code"), ignore_errors=True)
            if front.get("app"):
                mac.run("/usr/bin/open", "-a", front["app"])
            self.say("\nthe configuration, the app and the window in front are as they were")

    def again(self, bench):
        """The app's MCP after a test that could not be run: a new one, and the app too when it
        is gone."""
        bench.mcp.close()
        if not mac.app_pid():
            self.say("the app had ended: started again")
            self.start_app(bench)
        bench.mcp = mac.Mcp()


def running_app(name):
    """The process of an app in /Applications that runs, or None."""
    path = "/Applications/%s.app/Contents/MacOS/" % name
    return next((pid for pid, command in mac.processes(path) if "--type=" not in command and "/Frameworks/" not in command), None)


def write_config(content):
    part = mac.CONFIG.with_name("config.accept.part")
    with os.fdopen(os.open(str(part), os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600), "wb") as file:
        file.write(content)
    part.replace(mac.CONFIG)


def put_back(copy):
    """The user's configuration from its copy, which is then not needed any more."""
    mac.stop_app()
    write_config(copy.read_bytes())
    copy.unlink()


def cut_off():
    """The copies of the configuration that runs left which did not come to their end."""
    return sorted(RUNS.glob("*/config.before.json"))


@contextlib.contextmanager
def only_run():
    """What a run holds until it is over. A second one beside it would take the first one's
    configuration for what a run that was cut off left, and put the user's back under its hands."""
    RUNS.mkdir(exist_ok=True)
    with (RUNS / "running").open("w") as held:
        try:
            fcntl.flock(held, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except OSError:
            raise Trouble("another run is under way") from None
        yield


def restore():
    copies = cut_off()
    if not copies:
        return False
    # The oldest is the user's own: a later one could be a copy of a test's.
    put_back(copies[0])
    for copy in copies[1:]:
        copy.unlink()
    mac.start_app(serves=False)
    return True


def verdict(passed):
    return {True: "passed", False: "NOT PASSED", None: "not run"}[passed]


@only_run()
def run(names, again, model):
    known = {case.name: case for case in ALL}
    wrong = [name for name in names if name not in known and name not in GROUPS]
    if wrong:
        raise Trouble("there is no test %s: see accept.sh list" % ", ".join(wrong))
    if restore():
        print("a run was cut off before: the configuration is the user's again")
    config = read_config()
    model = mac.chosen_model(with_added(config), model)
    last = runs()[-1] if runs() else None
    if again or last is None or (not names and set(case.name for case in SMALL) <= set(load(last)["results"])):
        last = RUNS / time.strftime("%Y%m%d-%H%M%S")
    done = Run(last, model)
    chosen = [case for case in named(names) if names or case.name not in done.results]
    hand = hand_for(config, last)
    if not find_windows(hand):
        raise Trouble("the windows on the screen are not told here: accept.sh prepare says more")
    if not port_is_free():
        raise Trouble("port %d is taken" % PORT)
    if mac.is_locked():
        raise Trouble("the screen is locked")
    end = time.time() + 120
    while (mac.idle_seconds() or 0) < START_QUIET_S:
        if time.time() > end:
            raise Trouble("somebody is using the machine")
        time.sleep(0.5)
    live = LiveCount()
    gone = missing(config, hand, live, chosen)
    done.say("%d tests, about %s with the mouse in use; %s, model %s" % (len(chosen), minutes(expected(chosen)), done.kept["app"], model))
    # The terminal may go away (ssh): the run then goes on to its end and puts everything back.
    signal.signal(signal.SIGHUP, signal.SIG_IGN)
    signal.signal(signal.SIGTERM, lambda *_: (_ for _ in ()).throw(KeyboardInterrupt()))
    try:
        done.do(chosen, gone, hand, live)
    except KeyboardInterrupt:
        done.kept["stopped"] = "stopped from the terminal"
        done.keep()
    if done.kept["stopped"]:
        done.say("STOPPED: %s. `accept.sh run` goes on where it stopped." % done.kept["stopped"])
        return 3
    done.say("done: %s" % summary(done.results))
    return 0 if all(result["passed"] is not False for result in done.results.values()) else 1


# The report


def summary(results):
    told = [verdict(result["passed"]) for result in results.values()]
    return "%d passed, %d not passed, %d not run" % tuple(told.count(word) for word in ("passed", "NOT PASSED", "not run"))


def report(folder, kept):
    lines = [
        "# Acceptance on the Mac: %s" % kept["started"],
        "",
        "Lighten %s, model %s. %s. The mouse was in use for %s." % (kept["app"], kept["model"], summary(kept["results"]), minutes(kept.get("seconds_in_use", 0))),
    ]
    if kept.get("stopped"):
        lines += ["", "Stopped before the end: %s." % kept["stopped"]]
    lines += ["", "| test | what | s | passed | seen |", "|---|---|---|---|---|"]
    for case in ALL:
        result = kept["results"].get(case.name)
        if result is None and case not in SMALL:
            continue
        row = [case.name, case.title]
        if result is None:
            row += ["", "not yet", ""]
        else:
            row += [str(result["seconds"]), {True: "yes", False: "**no**", None: "not run"}[result["passed"]], result["seen"]]
        lines.append("| %s |" % " | ".join(cell.replace("|", "\\|").replace("\n", " ") for cell in row))
    live = LiveCount()
    lines += ["", "Live: %d of %d turns, $%.4f." % (LIVE_TURNS - live.left, LIVE_TURNS, live.cost), "", "To look at by eye:"]
    lines += ["- %s" % what for what in LOOK_AT]
    lines += ["", "Pages, log and results: %s" % folder]
    return "\n".join(lines)


def listing():
    lines, group = [], None
    for case in ALL:
        if case.group != group:
            group = case.group
            tests = [one for one in ALL if one.group == group]
            lines.append("\n%s (%s and %d s for the app's start)" % (group, minutes(sum(one.expect for one in tests)), RESTART_S))
        lines.append("  %-24s %4d s  %s%s" % (case.name, case.expect, case.title, " [%s]" % ", ".join(case.needs) if case.needs else ""))
    lines.append("\n%d tests, about %s with the mouse in use; the real tasks and Live run only when they are named" % (len(SMALL), minutes(expected(SMALL))))
    lines.append("\nto look at by eye:")
    return "\n".join(lines + ["  - %s" % what for what in LOOK_AT]).strip("\n")


def live_say(text, seconds):
    """One turn by hand, counted with the others'; Live must be on."""
    live = LiveCount()
    records = mac.newest_records()
    live.note(records)
    live.take(text)
    before = len(mac.Records(records).rows()) if records else 0
    mcp = mac.Mcp()
    said, failed = mcp.call("live_say", {"text": text})
    print(said)
    time.sleep(seconds)
    mcp.close()
    for row in mac.Records(records).rows()[before:] if records else []:
        words = cases.live_words(row)
        if words:
            print(words)
    print("Live: %d turns left, $%.4f so far (the records are some seconds behind)" % (live.left, live.note(records)))
    return 1 if failed else 0


def main():
    parser = argparse.ArgumentParser(prog="accept.sh", description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("command", choices=["list", "build", "grant", "prepare", "run", "report", "restore", "live-say", "clean"])
    parser.add_argument("names", nargs="*")
    parser.add_argument("--again", action="store_true")
    parser.add_argument("--model")
    parser.add_argument("--beside-chrome", action="store_true", help="real tasks run though a Chrome of the user's is open; a page the app opens by itself comes out there, signed in as the user")
    parser.add_argument("--mail-too", action="store_true", help="with --beside-chrome: tasks with mail run too, which only the user may allow; one is ended as soon as their own Chrome comes to the front")
    parser.add_argument("--persistent", action="store_true", help="real tasks run in persistent mode, where a question of the app's does not end them")
    parser.add_argument("--team", metavar="FILE", help="with this team instead of one model alone: a file as in the app's teams folder, with the Python file it names beside it")
    parser.add_argument("--add-model", metavar="FILE", action="append", default=[], help="a model for the tests alone, such as one on this Mac: an entry as in the configuration's `models`, for --model or --team")
    parser.add_argument("--policies", action="store_true", help="real tasks may write policies, as the app's settings say: for those that move too fast (photo, catch)")
    # The names may stand after an option too.
    given = parser.parse_intermixed_args()
    real.BESIDE_CHROME, real.MAIL_TOO, real.PERSISTENT = given.beside_chrome, given.mail_too, given.persistent
    if given.persistent:
        GROUPS.update({group: {"persistent": True} for group in ("real", "real-voice")})
    ADDED.extend(json.loads(Path(file).read_text()) for file in given.add_model)
    if given.team:
        global TEAM
        TEAM = mac.Team(given.team)
    if given.policies:
        GROUPS.update({group: {**GROUPS[group], "policies": True} for group in ("real", "real-voice")})
    if given.command == "list":
        print(listing())
    elif given.command == "build":
        print("built: %s" % (", ".join(build()) or "nothing, all are there"))
    elif given.command == "grant":
        build()
        RUNS.mkdir(exist_ok=True)
        mac.Hand(RUNS).do("grant")
        print("Allow Acceptance Hand under System Settings, Privacy & Security, Accessibility.")
        if "real" in given.names:
            print(real.ask_for_excel())
    elif given.command == "prepare":
        return 0 if prepare(given.model, given.names) else 1
    elif given.command == "run":
        return run(given.names, given.again, given.model)
    elif given.command == "report":
        if not runs():
            raise Trouble("there was no run yet")
        print(report(runs()[-1], load(runs()[-1])))
    elif given.command == "restore":
        with only_run():
            print("the configuration is the user's again" if restore() else "nothing to put back")
    elif given.command == "live-say":
        if len(given.names) != 2:
            raise Trouble("live-say TEXT SECONDS")
        return live_say(given.names[0], float(given.names[1]))
    elif given.command == "clean":
        for app in [mac.HAND] + [app_path(name) for name in TARGETS]:
            shutil.rmtree(str(app), ignore_errors=True)
        shutil.rmtree(str(STATES), ignore_errors=True)
        print("the test apps are gone (their line under Accessibility stays until it is removed there)")
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main())
    except Trouble as trouble:
        print("accept: %s" % trouble, file=sys.stderr)
        sys.exit(2)
