"""One real task given to any other app, by a person who types (or speaks) the words into it:

    python byhand.py list
    python byhand.py quote

It lays the material out, prints the first words, and says NOW SAY with the next ones when what is
on the screen has come so far. In this window, Return means that the app is through, and `a` and
Return that it asks something. At the end it reads what is there and prints whether it passed.
The app this kit is for is left alone, with its settings; nothing is posted and nothing is clicked.
"""

from __future__ import annotations

import sys
import threading
import time

import accept
import real
from mac import Trouble


class ByHand(real.Driver):
    """A driver (real.py) for a person at the keyboard, who says that the app asks and not what: where
    the task has no words for it they answer themselves."""

    def __init__(self, lines=sys.stdin, say=print):
        self.say, self.count, self.through, self.asked = say, 0, False, False
        threading.Thread(target=self.read, args=(lines,), daemon=True).start()

    def read(self, lines):
        for line in lines:
            if line.strip().lower() == "a":
                self.asked = True
            else:
                self.through = True

    def give(self, words, button=None):
        self.count += 1
        self.through = self.asked = False
        self.say("\n%s\n\n    %s\n" % ("SAY:" if self.count == 1 else "NOW SAY:", words), flush=True)

    def asks(self):
        return self.asked

    def over(self):
        return self.through

    def wait(self, seconds):
        time.sleep(seconds)

    def stop(self):
        """The app is the person's to stop."""


def run(name, driver=None):
    task = next((task for task in real.TASKS if task.name == name), None)
    if not task:
        raise Trouble("no task %s: byhand.py list" % name)
    gone = real.missing([task])
    if gone:
        raise Trouble("; ".join(gone.values()))
    if not accept.port_is_free():
        raise Trouble("port %d is taken: another run is going on" % accept.PORT)
    folder = accept.RUNS / ("byhand-%s-%s" % (time.strftime("%Y%m%d-%H%M%S"), name))
    folder.mkdir(parents=True)
    stage = accept.Stage(folder / "pages.jsonl")
    stage.start()
    try:
        passed, seen = real.perform(task(), real.Desk(folder, stage), driver or ByHand())
    finally:
        stage.stop()
    print("\n%s: %s\n%s\n%s" % (name, "passed" if passed else "NOT PASSED", seen, folder))
    return 0 if passed else 1


def main():
    if len(sys.argv) != 2 or sys.argv[1] in ("-h", "--help"):
        print(__doc__)
        return 2
    if sys.argv[1] == "list":
        for task in real.TASKS:
            print("%-14s %4d s  %s" % (task.name, task.expect, task.title))
        return 0
    return run(sys.argv[1])


if __name__ == "__main__":
    try:
        sys.exit(main())
    except Trouble as trouble:
        print("byhand: %s" % trouble, file=sys.stderr)
        sys.exit(2)
