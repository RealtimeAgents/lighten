"""What the real tasks read of the Mac's other apps, and do to them: Excel's open workbooks
(through Apple events: the user allows that once, `accept.sh grant`), Finder's selection, and the
end of an app without saving. Files are opened as a double click would.
"""

from __future__ import annotations

import json
import time
from pathlib import Path

import mac
from mac import Trouble

EXCEL, WORD, PREVIEW = "Microsoft Excel", "Microsoft Word", "Preview"
PLACES = {EXCEL: "/Applications/Microsoft Excel.app", WORD: "/Applications/Microsoft Word.app", PREVIEW: "/System/Applications/Preview.app"}

# Each open workbook with its sheets: their rows as far as they are used, and their charts.
BOOKS = """
const excel = Application("Microsoft Excel");
const read = (what, other) => { try { const it = what(); return it === undefined || it === null ? other : it; } catch (error) { return other; } };
JSON.stringify(excel.workbooks().map((book) => ({
  name: book.name(),
  sheets: book.worksheets().map((sheet) => ({
    name: sheet.name(), rows: read(() => sheet.usedRange.value(), []),
    charts: read(() => sheet.chartObjects(), []).map((one) => ({
      kind: String(read(() => one.chart.chartType(), "")), title: String(read(() => one.chart.chartTitle.caption(), "")),
    })),
  })),
})))
"""


def script(words, *, javascript=False, seconds=6):
    return mac.run("/usr/bin/osascript", *(("-l", "JavaScript") if javascript else ()), "-e", words, seconds=seconds).strip()


def pid_of(app):
    path = PLACES[app] + "/Contents/MacOS/"
    return next((pid for pid, command in mac.processes(path)), None)


def books():
    """Excel's workbooks; None while it does not answer, as when a cell is being typed in."""
    if not pid_of(EXCEL):
        return []
    try:
        found = json.loads(script(BOOKS, javascript=True))
    except ValueError:
        return None
    for book in found:
        for sheet in book["sheets"]:
            rows = sheet["rows"]
            # A sheet with one cell in use answers with that cell, one with a single row with a row.
            rows = rows if isinstance(rows, list) else [[rows]]
            sheet["rows"] = rows if all(isinstance(row, list) for row in rows) else [rows]
    return found


def save_book(name):
    said = script('tell application "%s" to save workbook "%s"\nreturn "saved"' % (EXCEL, name.replace('"', "")), seconds=20)
    if said != "saved":
        raise Trouble("Excel did not save %s when the test asked: what the task did to it cannot be read (is a cell still open, or Automation not allowed?)" % name)


def open_file(app, path, seconds=30):
    """Opens a file in an app and waits until the app is in front."""
    mac.run("/usr/bin/open", "-a", app, str(path), seconds=20)
    until = time.time() + seconds
    while time.time() < until:
        if mac.front_app().get("name") == app:
            return
        time.sleep(0.3)
    raise Trouble("%s did not come to the front" % app)


def end(app):
    """Ends an app the tests started, without saving."""
    pid = pid_of(app)
    if not pid:
        return
    script('tell application "%s" to quit saving no' % app, seconds=8)
    until = time.time() + 6
    while time.time() < until and pid_of(app):
        time.sleep(0.2)
    if pid_of(app):
        mac.quit_app(pid)


def show_folder(folder):
    mac.run("/usr/bin/open", str(folder))


def select(files):
    """A Finder window with these files selected. Of a folder made a moment ago Finder may show the
    one above it instead, so their folder is opened first."""
    paths = json.dumps([str(file) for file in files])
    script('ObjC.import("AppKit"); $.NSWorkspace.sharedWorkspace.openURL($.NSURL.fileURLWithPath(%s));' % json.dumps(str(Path(files[0]).parent)), javascript=True)
    time.sleep(1)
    words = 'ObjC.import("AppKit"); $.NSWorkspace.sharedWorkspace.activateFileViewerSelectingURLs(%s.map((path) => $.NSURL.fileURLWithPath(path)));'
    script(words % paths, javascript=True)


def finder_windows():
    """The numbers and sizes of Finder's windows on the screen."""
    return {
        window.get("kCGWindowNumber"): (window.get("kCGWindowBounds") or {}).get("Width", 0)
        for window in mac.windows() if window.get("kCGWindowOwnerName") in ("Finder", "访达", "訪達") and window.get("kCGWindowAlpha", 1) > 0
    }


def finder_asks(before):
    """Whether a small window of Finder's came that was not there: its question about a file."""
    return any(number not in before and 0 < width < 620 for number, width in finder_windows().items())
