#!/usr/bin/env python3
"""Summarize a session's records: per task, how it ended, the path of each action and each model
request, the questions put to the user, what the task's time went to and its longest pause, then
the sums over every file.

    tools/summarize.py RECORDS.jsonl [more...]

A records file is what the core writes for one session (`session-TIME.jsonl` in the configuration's
`records_dir`): one JSON object a line, among them the kinds `shell`, `core`, `model`, `action` and `task`.
The core's times (`*_core_ms`) and the shell's (`*_shell_us`) are two clocks; an action's stages are
shown on each from its own start, never one subtracted from the other.

What the time went to is read on the core's clock alone: each record's `core_ms` says when the core
wrote it, and the shell's messages are written as they arrive. A task's time, from its start to its
end, is cut into the parts in `PARTS`; where several hold at once (a hedge beside its request, a
guess at the user's words, a question inside its action's time), the moment goes to the first of
them in that order, so nothing counts twice. A pause is a stretch of one part other than acting.

Python 3.9 and its standard library only: it runs on the Mac as it comes.
"""

from __future__ import annotations

import argparse
import json
from pathlib import Path

# An action's stages on the core's clock, in ms after the model request was sent.
CORE_STAGES = [
    ("first byte", "first_byte_core_ms"),
    ("line", "line_core_ms"),
    ("act sent", "act_sent_core_ms"),
]
# And on the shell's clock, in ms after the shell received the action.
SHELL_STAGES = [
    ("checked", "checked_shell_us"),
    ("first event", "inject_start_shell_us"),
    ("last event", "inject_end_shell_us"),
    ("first change", "first_change_shell_us"),
    ("settled", "settled_shell_us"),
]

# What a task's time went to, in the order the parts take a moment that several hold: the user's
# word and the right to act stop everything; an action at the shell is not a pause; a model
# request holds up the next action more than a screen still settling from the last one does.
# Each part with its short name and what it means:
PARTS = [
    # A question shown, until its answer, its time running out, or its being taken back.
    ("confirmation", "waiting for the user's answer to a confirmation"),
    # The task shows `waiting_user` after the model's `ask`, until the user's reply.
    ("question", "waiting for the user's reply to a question"),
    # No agent holds the right to act: the user took it, a stop, or a request not granted yet.
    ("right to act", "waiting for the right to act (the user holds it, or a stop)"),
    # From the core sending an action to its last receipt: waiting in the gate's queue, its
    # events, a `wait`.
    ("acting", "acting"),
    # A model request of the task, from its sending to its end, or to when the core stopped
    # reading it if that came first: every agent's, hedges, done checks and guesses on the
    # user's words.
    ("model", "waiting for the model"),
    # An applied action, until the shell says its screen came to rest.
    ("settle", "waiting for the screen to settle"),
    ("rest", "the rest"),
]


def main() -> None:
    parser = argparse.ArgumentParser(description=(__doc__ or "").split("\n\n")[0])
    parser.add_argument("records", nargs="+", type=Path, help="a session's records file")
    files = parser.parse_args().records

    totals = Sums()
    pre_authorized = 0
    for path in files:
        records, cut = read(path)
        notes = []
        if any(
            record["kind"] == "shell"
            and record["message"]["type"] == "hello"
            and record["message"].get("pre_authorized")
            for record in records
        ):
            pre_authorized += 1
            notes.append("pre-authorized: every question counted as a yes given in advance")
        if cut:
            notes.append("the last line is cut off and left out")
        print(f"Records: {path}" + "".join(f" ({note})" for note in notes))
        for task in tasks(records):
            print()
            print_task(task)
            totals.add(task)
        print()
    noun = "file" if len(files) == 1 else "files"
    if pre_authorized:
        noun += f" ({pre_authorized} pre-authorized)"
    print(f"All time: {totals.parts_line()}")
    print(f"All: {len(files)} {noun}, {totals.tasks_line()}; {totals.line()}")


def read(path: Path) -> tuple[list[dict], bool]:
    """The file's records, and whether its last line was cut off: a session killed before it
    ended leaves the end of its last line unwritten."""
    lines = path.read_text().splitlines()
    records = [json.loads(line) for line in lines[:-1] if line.strip()]
    if lines and lines[-1].strip():
        try:
            records.append(json.loads(lines[-1]))
        except json.JSONDecodeError:
            return records, True
    return records, False


# What stopped a task, by the `stopped` of its end record.
STOPPED = {
    "takeover": "the user took over",
    "user": "the user stopped it",
    "permission": "a permission was taken away",
    "displays": "the displays changed",
    "input_unseen": "the user's input could no longer be told from the app's",
    "client": "a client outside the app stopped it",
    "broke": "code the user added failed",
    "limit": "it reached one of its limits",
    "screen_unseen": "the screen could not be seen",
}


class Task:
    def __init__(self, start: dict, holding: bool):
        self.number = start["task"]
        self.text = start["text"]
        self.start_ms = start["core_ms"]
        # Whether an agent held the right to act when the task began.
        self.holding = holding
        self.events: list[dict] = []
        self.actions: list[dict] = []
        # Older records may hold one reply twice: at its end, and again when its stream closed
        # while its lines still waited. Merged by reply, in the order they first came.
        self.requests: dict[str, dict] = {}
        # Every record from its start to the next task's start.
        self.records: list[dict] = []

    def end_ms(self) -> float:
        """When it ended on the core's clock; for one that did not end, its last record."""
        end = next((event for event in self.events if event["event"] == "end"), None)
        if end is not None:
            return end["core_ms"]
        return max([self.start_ms] + [record["core_ms"] for record in self.records])

    def ended(self) -> str:
        """How the task ended, and when on the core's clock."""
        end = next((event for event in self.events if event["event"] == "end"), None)
        if end is not None:
            how = "done" if end["ok"] else "fail"
            if "stopped" in end:
                how = f"stopped ({STOPPED.get(end['stopped'], end['stopped'])})"
            how += f": {end['text']}" if end["text"] else ""
            return f"{how} ({end['core_ms'] - self.start_ms:.1f} ms after it began, core clock)"
        # In older records a take-over or a stop paused the task, and it had no end unless it
        # went on.
        if self.events and self.events[-1]["event"] == "pause":
            pause = self.events[-1]
            return (
                f"paused (the user took over or stopped it) "
                f"({pause['core_ms'] - self.start_ms:.1f} ms after it began, core clock)"
            )
        return "not ended: the session stopped while it ran"

    def outcome(self) -> str:
        """One word for the sums."""
        end = next((event for event in self.events if event["event"] == "end"), None)
        if end is not None:
            if "stopped" in end:
                return "stopped"
            return "done" if end["ok"] else "fail"
        if self.events and self.events[-1]["event"] == "pause":
            return "paused"
        return "not ended"


def tasks(records: list[dict]) -> list[Task]:
    """The records of each task: those from its start to the next task's start."""
    found: list[Task] = []
    holding = False
    for record in records:
        kind = record["kind"]
        if kind == "shell" and record["message"]["type"] == "holder":
            holding = record["message"]["holder"]["kind"] == "agent"
        if kind == "task" and record["event"] == "start":
            found.append(Task(record, holding))
            continue
        if not found:
            continue
        found[-1].records.append(record)
        if kind == "task":
            found[-1].events.append(record)
        elif kind == "action":
            found[-1].actions.append(record)
        elif kind == "model":
            merged = found[-1].requests.setdefault(record["reply_id"], {})
            merged.update({key: value for key, value in record.items() if value is not None})
    for task in found:
        # A policy's are named after it, `p1-1`.
        task.actions.sort(key=lambda action: action["received_shell_us"])
    return found


def print_task(task: Task) -> None:
    print(f"Task {task.number}: {task.text}")
    print(f"  ended: {task.ended()}")
    if task.actions:
        print()
        print(
            "  Actions: core clock in ms after the model request was sent | "
            "shell clock in ms after the shell received the action"
        )
        rows = [
            ["id", "line", "status"]
            + [name for name, _ in CORE_STAGES]
            + ["|"]
            + [name for name, _ in SHELL_STAGES]
        ]
        for action in task.actions:
            status = action["status"] or "no result"
            if action.get("reason"):
                status += f": {action['reason']}"
            core = [ms(action[field], action["request_sent_core_ms"]) for _, field in CORE_STAGES]
            shell = [
                ms(action[field], action["received_shell_us"], per_ms=1000)
                for _, field in SHELL_STAGES
            ]
            rows.append([action["action_id"], action["line"], status] + core + ["|"] + shell)
        table(rows, numbers_from=3)
    if task.requests:
        print()
        print("  Model requests: core clock in ms after the request was sent")
        rows = [
            [
                "reply",
                "agent",
                "model",
                "first byte",
                "end",
                "input",
                "cached",
                "output",
                "cost",
                "stop",
            ]
        ]
        for reply, request in task.requests.items():
            sent = request.get("sent_core_ms")
            if "error" in request:
                stop = f"error: {request['error']['kind']}"
            elif request.get("cancelled"):
                stop = "cancelled"
            else:
                stop = request.get("stop", "-")
            rows.append(
                [
                    reply,
                    request["agent"],
                    request["model"],
                    ms(request.get("first_byte_core_ms"), sent),
                    ms(request.get("end_core_ms"), sent),
                    count(request.get("input_tokens")),
                    count(request.get("cached_input_tokens")),
                    count(request.get("output_tokens")),
                    dollars(request.get("cost_usd")),
                    stop,
                ]
            )
        table(rows, numbers_from=3, last_text=True)
    asked = [
        record
        for record in task.records
        if record["kind"] == "shell" and record["message"]["type"] == "confirmation"
    ]
    if asked:
        print()
        print("  Questions: core clock in ms after the task began")
        rows = [["action", "by", "how", "shown", "ended", "question"]]
        shown: dict[str, dict] = {}
        for record in asked:
            message = record["message"]
            if message["state"] == "shown":
                shown[message["action_id"]] = record
                continue
            put = shown.pop(message["action_id"], None)
            rows.append(question_row(task, message, put, record))
        for put in shown.values():
            rows.append(question_row(task, put["message"], put, None))
        table(rows, numbers_from=3, last_text=True)
    sums = Sums()
    sums.add(task)
    split = Split(task)
    print()
    print(f"  time: {split.total / 1000:.3f} s from the task's start to its end, core clock")
    table([[f"  {meaning}", f"{split.parts[name] / 1000:.3f} s"] for name, meaning in PARTS], 1)
    if split.longest is not None:
        name, began, length = split.longest
        meaning = dict(PARTS)[name]
        print(
            f"  longest pause: {length / 1000:.3f} s {meaning}, "
            f"{(began - task.start_ms) / 1000:.3f} s after the task began"
        )
    print()
    print(f"  sums: {sums.line()}")


def question_row(task: Task, message: dict, put: dict | None, ended: dict | None) -> list[str]:
    """A row of the questions table: `put` is the record of its showing, `ended` of its end."""
    def at(record: dict | None) -> str:
        return ms(record["core_ms"], task.start_ms) if record is not None else "-"

    how = message["state"] if ended is not None else "unanswered"
    return [message["action_id"], message["by"], how, at(put), at(ended), message["text"]]


class Split:
    """A task's time cut into the parts in `PARTS`, and its longest pause."""

    def __init__(self, task: Task):
        start, end = task.start_ms, task.end_ms()
        self.total = end - start
        spans = spans_of(task, end)
        # Each span opens a part at its start and closes it at its end; between two such times
        # the first part open, in the order of `PARTS`, has the moment.
        changes: dict[float, list[tuple[str, int]]] = {}
        for name, found in spans.items():
            for since, until in found:
                since, until = max(since, start), min(until, end)
                if since < until:
                    changes.setdefault(since, []).append((name, 1))
                    changes.setdefault(until, []).append((name, -1))
        open_parts = {name: 0 for name, _ in PARTS}
        runs: list[list] = []
        at = start
        for when in sorted(changes) + [end]:
            if when > at:
                name = next(name for name, _ in PARTS if open_parts[name] or name == "rest")
                if runs and runs[-1][0] == name:
                    runs[-1][2] += when - at
                else:
                    runs.append([name, at, when - at])
                at = when
            for name, step in changes.get(when, []):
                open_parts[name] += step
        self.parts = {name: 0.0 for name, _ in PARTS}
        for name, _, length in runs:
            self.parts[name] += length
        pauses = [run for run in runs if run[0] != "acting"]
        self.longest = tuple(max(pauses, key=lambda run: run[2])) if pauses else None


def spans_of(task: Task, end: float) -> dict[str, list[tuple[float, float]]]:
    """When each part held during the task, on the core's clock; what is still open at the
    task's end runs to it."""
    spans: dict[str, list[tuple[float, float]]] = {name: [] for name, _ in PARTS}
    asked: dict[str, float] = {}
    acting: dict[str, float] = {}
    settling: dict[str, float] = {}
    waiting_user = None
    not_held = None if task.holding else task.start_ms
    for record in task.records:
        at = record["core_ms"]
        message = record.get("message", {})
        kind = (record["kind"], message.get("type"))
        if kind == ("shell", "confirmation"):
            if message["state"] == "shown":
                asked[message["action_id"]] = at
            elif message["action_id"] in asked:
                spans["confirmation"].append((asked.pop(message["action_id"]), at))
        elif kind == ("core", "show") and message.get("state"):
            if message["state"] == "waiting_user" and waiting_user is None:
                waiting_user = at
            elif message["state"] != "waiting_user" and waiting_user is not None:
                spans["question"].append((waiting_user, at))
                waiting_user = None
        elif kind == ("shell", "holder"):
            held = message["holder"]["kind"] == "agent"
            if held and not_held is not None:
                spans["right to act"].append((not_held, at))
                not_held = None
            elif not held and not_held is None:
                not_held = at
            # What the change of holder voided ends here, whenever its receipt comes.
            for action_id in message["dropped"]:
                if action_id in acting:
                    spans["acting"].append((acting.pop(action_id), at))
        elif kind == ("core", "act"):
            acting[message["action_id"]] = at
        elif kind == ("shell", "receipt") and message["status"] != "queued":
            if message["action_id"] in acting:
                spans["acting"].append((acting.pop(message["action_id"]), at))
            if message["status"] == "applied":
                settling[message["action_id"]] = at
        elif kind == ("shell", "settled") and message["action_id"] in settling:
            spans["settle"].append((settling.pop(message["action_id"]), at))
    for name, still in [
        ("confirmation", asked.values()),
        ("acting", acting.values()),
        ("settle", settling.values()),
        ("question", [waiting_user] if waiting_user is not None else []),
        ("right to act", [not_held] if not_held is not None else []),
    ]:
        spans[name].extend((since, end) for since in still)
    for request in task.requests.values():
        sent = request.get("sent_core_ms")
        stops = [request[key] for key in ("read_until_core_ms", "end_core_ms") if key in request]
        if sent is not None:
            spans["model"].append((sent, min(stops) if stops else request["core_ms"]))
    return spans


def ms(at: float | None, origin: float | None, per_ms: int = 1) -> str:
    if at is None or origin is None:
        return "-"
    return f"{(at - origin) / per_ms:.1f}"


def count(value: int | None) -> str:
    return "-" if value is None else str(value)


def dollars(value: float | None) -> str:
    return "-" if value is None else f"${value:.4f}"


def table(rows: list[list[str]], numbers_from: int, last_text: bool = False) -> None:
    """Prints rows in columns: text to the left, numbers from column `numbers_from` on to the
    right; with `last_text`, the last column is text again."""
    widths = [max(len(row[i]) for row in rows) for i in range(len(rows[0]))]
    for row in rows:
        cells = []
        for i, cell in enumerate(row):
            right = i >= numbers_from and not (last_text and i == len(row) - 1)
            cells.append(cell.rjust(widths[i]) if right else cell.ljust(widths[i]))
        print("  " + "  ".join(cells).rstrip())


class Sums:
    def __init__(self):
        self.outcomes: dict[str, int] = {}
        self.statuses: dict[str, int] = {}
        self.requests = 0
        self.input = 0
        self.cached = 0
        self.output = 0
        self.cost = 0.0
        self.cost_unknown = 0
        self.parts = {name: 0.0 for name, _ in PARTS}

    def add(self, task: Task) -> None:
        self.outcomes[task.outcome()] = self.outcomes.get(task.outcome(), 0) + 1
        for name, length in Split(task).parts.items():
            self.parts[name] += length
        for action in task.actions:
            status = action["status"] or "no result"
            self.statuses[status] = self.statuses.get(status, 0) + 1
        for request in task.requests.values():
            self.requests += 1
            self.input += request.get("input_tokens", 0)
            self.cached += request.get("cached_input_tokens", 0)
            self.output += request.get("output_tokens", 0)
            if "cost_usd" in request:
                self.cost += request["cost_usd"]
            else:
                self.cost_unknown += 1

    def parts_line(self) -> str:
        return ", ".join(f"{name} {length / 1000:.3f} s" for name, length in self.parts.items())

    def tasks_line(self) -> str:
        tasks = sum(self.outcomes.values())
        outcomes = ", ".join(f"{name} {n}" for name, n in sorted(self.outcomes.items()))
        return f"{tasks} {'task' if tasks == 1 else 'tasks'}" + (
            f" ({outcomes})" if outcomes else ""
        )

    def line(self) -> str:
        actions = sum(self.statuses.values())
        statuses = ", ".join(f"{name} {n}" for name, n in sorted(self.statuses.items()))
        parts = [
            f"{actions} {'action' if actions == 1 else 'actions'}"
            + (f" ({statuses})" if statuses else ""),
            f"{self.requests} {'request' if self.requests == 1 else 'requests'}",
            f"{self.input} input ({self.cached} cached), {self.output} output tokens",
        ]
        cost = f"${self.cost:.4f}"
        if self.cost_unknown:
            cost += f", cost unknown for {self.cost_unknown} " + (
                "request" if self.cost_unknown == 1 else "requests"
            )
        return "; ".join(parts + [cost])


if __name__ == "__main__":
    main()
