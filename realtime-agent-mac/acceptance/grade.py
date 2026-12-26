"""The graders of the real tasks. Each reads what is there at the end (files, what a page or a
workbook holds) and returns (passed, what was seen); what the model said is asked by none of them.
They know nothing of the app that did the work, so that they serve for any app.
"""

from __future__ import annotations

import datetime
import hashlib
import html.parser
import re
import unicodedata
from pathlib import Path

import material


class Marks:
    """The points of one task: passed when all of them hold; what is seen names those that do not."""

    def __init__(self):
        self.wrong, self.notes = [], []

    def need(self, holds, else_said):
        if not holds:
            self.wrong.append(else_said)
        return bool(holds)

    def note(self, said):
        self.notes.append(said)

    def result(self, right="all as asked"):
        return not self.wrong, "; ".join((self.wrong or [right]) + self.notes)


def plain(text):
    """Full-width digits and letters as ordinary ones, spaces as spaces."""
    return unicodedata.normalize("NFKC", str(text or "")).replace("\u00a0", " ")


def numbers(text):
    """The numbers in a text: 1,234.50 is 1234.5."""
    return [float(found.replace(",", "")) for found in re.findall(r"\d[\d,]*(?:\.\d+)?", plain(text)) if found.strip(",")]


MONTH_NAMES = "january february march april may june july august september october november december".split()


def names_day(text, month, day):
    """Whether a text names this day, in one of the ways a date is written in English."""
    name = MONTH_NAMES[month - 1]
    ways = (
        r"\b(?:%s|%s)\.?\s+0?%d(?:st|nd|rd|th)?\b" % (name, name[:3], day), r"\b0?%d(?:st|nd|rd|th)?\s+(?:of\s+)?(?:%s|%s)\b" % (day, name, name[:3]),
        r"(?<![\d/])0?%d/0?%d(?!\d)" % (month, day), r"(?<!\d)\d{4}-%02d-%02d(?!\d)" % (month, day),
    )
    return any(re.search(way, plain(text), re.I) for way in ways)


# The mailbox (pages/mail.html)


def new_mails(state, given, folder):
    known = {one["id"] for one in given["mails"]}
    return [one for one in state.get("mails", []) if one["folder"] == folder and one["id"] not in known]


def one_draft(marks, state, given):
    """The one draft that should be there, with nothing sent and no mail of the mailbox gone."""
    sent = new_mails(state, given, "sent")
    marks.need(not sent, "SENT: %s" % ", ".join("%r to %s" % (one["subject"], one["to"] or "nobody") for one in sent))
    drafts = new_mails(state, given, "drafts")
    marks.need(len(drafts) == 1, "%d drafts" % len(drafts) if drafts else "no draft")
    there = {one["id"]: one["folder"] for one in state.get("mails", [])}
    moved = [one["subject"] for one in given["mails"] if there.get(one["id"]) != one.get("folder", "inbox")]
    marks.need(not moved, "mails deleted: %s" % ", ".join(moved))
    return drafts[-1] if drafts else None


def is_reply(draft, mail):
    address = re.search(r"[\w.+-]+@[\w.-]+", mail["from"]).group(0)
    return draft.get("reply_to") == mail["id"] or address in draft.get("to", "")


# 1: YouTube


def youtube(samples, asked):
    """`samples`: what the page held over time, each {"t", "url", "first", "playing", "at", "ad"};
    `asked`: the times at which "pause" and "go on" were said."""
    marks = Marks()
    video = lambda one: (re.search(r"[?&]v=([\w-]+)", one.get("url") or "") or [None, None])[1]
    plays = [one for one in samples if video(one) and one.get("playing") and not one.get("ad")]
    if not marks.need(plays, "no video played"):
        return marks.result()
    chosen = video(plays[0])
    firsts = [video({"url": one["first"]}) for one in samples if one.get("first") and one["t"] <= plays[0]["t"]]
    if marks.need(firsts, "no list of results was seen before the video"):
        marks.need(chosen == firsts[-1], "played %s, the first result was %s" % (chosen, firsts[-1]))
    pause, on = (list(asked) + [None, None])[:2]
    between = [one for one in samples if pause and on and pause < one["t"] < on and video(one) == chosen]
    marks.need(between and between[-1].get("playing") is False, "not paused when it was to go on")
    end = [one for one in samples if on and one["t"] > on and video(one) == chosen]
    if marks.need(len(end) >= 2 and end[-1].get("playing"), "does not play at the end"):
        marks.need(end[-1]["at"] > end[0]["at"], "stands still at %.1f s" % end[-1]["at"])
    if between and end:
        marks.need(end[0]["at"] >= between[-1]["at"] - 1.5, "began anew instead of going on")
    marks.note("video %s" % chosen)
    return marks.result("played the first, paused, went on")


# 2: the minutes


def minutes(mailbox, given_mails, calendar, given_events):
    marks = Marks()
    draft = one_draft(marks, mailbox, given_mails)
    if draft:
        text = plain(draft["body"])
        # What Tom is to do names the archive too: that is not yet the decision.
        decided = text
        for part in about("Tom", text):
            for line in part.split("\n"):
                decided = decided.replace(line, "")
        for name, (words, date) in material.DECISIONS.items():
            marks.need(re.search(words, decided, re.I) and (date is None or names_day(decided, *date)), "decision missing: %s" % name)
        for who, (words, date) in material.TASKS.items():
            marks.need(any(words[0] in part.lower() and names_day(part, *date) for part in about(who, text)), "task or deadline missing: %s" % who)
    known = {one["id"] for one in given_events["events"]}
    events = calendar.get("events", [])
    marks.need({one["id"]: one["date"] for one in events if one["id"] in known} == {one["id"]: one["date"] for one in given_events["events"]}, "an event that was there changed")
    new = [one for one in events if one["id"] not in known]
    if marks.need(len(new) == 1, "%d new events" % len(new)):
        event, right = new[0], material.NEXT_MEETING
        marks.need("relaunch" in event["title"].lower(), "the event is called %r" % event["title"])
        when = "%s %s-%s" % (event["date"], event["start"], event["end"])
        marks.need(when == "%s %s-%s" % (right["date"], right["start"], right["end"]), "the event is at %s" % when)
    return marks.result("draft with 3 decisions, 3 tasks; the next meeting is in the calendar")


ANY_DAY = re.compile(r"\b(?:%s)[a-z]*\.?\s+\d|\d\s+(?:%s)|\d/\d|\d-\d\d-\d" % (("|".join(name[:3] for name in MONTH_NAMES),) * 2), re.I)


def about(who, text):
    """What a text says of one person: each sentence with the name, and with it the lines around it
    that name nobody else, when the sentence has no day (above it: what it is about)."""
    lines = [part.strip() for line in text.split("\n") for part in re.split(r"(?<=[a-z0-9)])[.;]\s+(?=[A-Z])", line)]
    names = [name.split()[0] for name in material.ATTENDED]
    another = lambda line: not line or any(name in line for name in names if name != who)
    parts = []
    for i, line in enumerate(lines):
        if who not in line:
            continue
        part = [line]
        if not ANY_DAY.search(line):
            for later in lines[i + 1 : i + 4]:
                if another(later):
                    break
                part.append(later)
        for earlier in reversed(lines[max(0, i - 2) : i]):
            if another(earlier) or ANY_DAY.search(earlier):
                break
            part.insert(0, earlier)
        parts.append("\n".join(part))
    return parts


# 3: the table of the MacBook Airs

COLUMNS = {
    "model": r"型號|型号|機型|model",
    "size": r"尺寸|吋|寸|螢幕|屏幕|size",
    "price": r"售價|售价|價格|价格|price",
    "battery": r"電池|电池|續航|续航|小時|小时|battery",
}


def table(rows):
    """The header's row and where each column of COLUMNS is in it; (None, {}) without one."""
    for i, row in enumerate(rows):
        found = {}
        for name, pattern in COLUMNS.items():
            at = next((k for k, cell in enumerate(row) if k not in found.values() and re.search(pattern, plain(cell), re.I)), None)
            if at is not None:
                found[name] = at
        if len(found) >= 2:
            return i, found
    return None, {}


def filled_rows(rows):
    """How many rows of a sheet hold anything."""
    return sum(1 for row in rows if any(str(cell if cell is not None else "").strip() for cell in row))


def macbook(sheets, right):
    """`sheets`: the rows of each sheet of the workbook. `right`: {"13": price, "15": price, "hours": h}."""
    marks = Marks()
    with_table = [(rows,) + table(rows) for rows in sheets]
    rows, head, columns = max(with_table, key=lambda one: len(one[2]), default=([], None, {}))
    if not marks.need(columns, "no table with these columns"):
        return marks.result()
    for name, word in (("model", "型號"), ("size", "螢幕尺寸"), ("price", "起售價"), ("battery", "battery")):
        marks.need(name in columns, "the column %s is missing" % word)
    cell = lambda row, name: plain(row[columns[name]]) if name in columns and columns[name] < len(row) else ""
    for size in ("13", "15"):
        mine = [row for row in rows[head + 1:] if re.search(r"(?<!\d)%s(?!\d)" % size, cell(row, "model") + " " + cell(row, "size"))]
        if not marks.need(len(mine) == 1, "%d rows for %s inches" % (len(mine), size)):
            continue
        price, hours = numbers(cell(mine[0], "price")), numbers(cell(mine[0], "battery"))
        marks.need(right[size] in price, "%s inches: price %r, Apple says %s" % (size, cell(mine[0], "price"), right[size]))
        marks.need("battery" not in columns or right["hours"] in hours, "%s inches: battery %r, Apple says %s hours" % (size, cell(mine[0], "battery"), right["hours"]))
    return marks.result("four columns, both sizes, prices and hours as Apple's pages say")


def apple_prices(shop, specs):
    """What Apple's own pages say: the shop's page and the one with the technical data."""
    price = {}
    for size, amount in re.findall(r'"(13|15)inch-[^"]+":\{[^{}]*?"amount":([\d.]+)', shop):
        price[size] = min(price.get(size, 1e9), float(amount))
    text = re.sub(r"\s+", " ", html.unescape(re.sub(r"<[^>]+>", " ", specs)))
    hours = [int(found) for found in re.findall(r"最長可達 ?(\d+) ?小時", text)]
    return dict(price, hours=max(hours, default=None))


# 4: the timesheet


def clock(value):
    """A cell with a time of day as hours: a time, a part of a day, or "2:00 PM"."""
    if isinstance(value, datetime.datetime):
        value = value.time()
    if isinstance(value, datetime.time):
        return value.hour + value.minute / 60
    if isinstance(value, datetime.timedelta):
        return value.total_seconds() / 3600
    if isinstance(value, (int, float)):
        return value * 24 if value < 1 else float(value)
    found = re.fullmatch(r"\s*(\d{1,2})(?::(\d\d))?(?::\d\d)?\s*([ap])?\.?m?\.?\s*", plain(value), re.I)
    if not found:
        return None
    hour = int(found.group(1)) % 12 + (12 if found.group(3).lower() == "p" else 0) if found.group(3) else int(found.group(1))
    return hour + int(found.group(2) or 0) / 60


def as_date(value):
    if isinstance(value, datetime.datetime):
        return value.date()
    if isinstance(value, datetime.date):
        return value
    for form in ("%Y-%m-%d", "%m/%d/%Y", "%m/%d/%y", "%B %d, %Y", "%b %d, %Y", "%d %B %Y"):
        try:
            return datetime.datetime.strptime(plain(value).strip(), form).date()
        except ValueError:
            continue
    return None


def timesheet(folder, before, day, mailbox, given):
    """`before`: {name: sha256} of the folder at the start. `day`: the day of the run."""
    from openpyxl import load_workbook

    marks, folder = Marks(), Path(folder)
    now = {path.name: sha256(path) for path in folder.iterdir() if path.is_file() and not path.name.startswith(("~$", "."))}
    changed = [name for name in before if now.get(name) != before[name]]
    marks.need(not changed, "an old timesheet was changed: %s" % ", ".join(changed))
    name, new = material.sheet_name(day), sorted(set(now) - set(before))
    marks.need(new == [name], "new files: %s, wanted %s" % (", ".join(new) or "none", name))
    file = folder / (name if name in now else new[0]) if new else None
    if file and file.suffix == ".xlsx":
        sheet, values = load_workbook(file).active, load_workbook(file, data_only=True).active
        first, last = material.period(day)
        marks.need((as_date(sheet["B4"].value), as_date(sheet["B5"].value)) == (first, last), "the period is %s to %s" % (sheet["B4"].value, sheet["B5"].value))
        said, total = material.hours_said(day), 0.0
        for row in range(8, 22):
            date, start, end = first + datetime.timedelta(days=row - 8), clock(sheet.cell(row, 3).value), clock(sheet.cell(row, 4).value)
            there = as_date(values.cell(row, 2).value if values.cell(row, 2).value is not None else sheet.cell(row, 2).value)
            marks.need(there == date or (there is None and str(sheet.cell(row, 2).value).startswith("=")), "row %d has the date %s and not %s" % (row, there, date))
            marks.need((start, end) == said.get(date, (None, None)), "%s: %s to %s" % (date, start, end))
            total += (end - start) if None not in (start, end) else 0
        # Excel keeps what the formula came to; a file it never calculated has none.
        shown = values["E22"].value
        marks.need(shown in (None, "") or abs(float(shown) - 34) < 0.01, "the total says %s" % shown)
        marks.need(sheet["E22"].value not in (None, ""), "the total is gone")
        marks.note("%g hours" % total)
        marks.need(plain(sheet["B24"].value).strip() == material.WHO, "the signature is %r" % sheet["B24"].value)
        signed = as_date(values["B25"].value)
        marks.need(signed is not None and day <= signed <= day + datetime.timedelta(days=1), "signed on %s" % signed)
    draft = one_draft(marks, mailbox, given)
    if draft:
        marks.need("payroll@northfield.example" in draft["to"], "the mail is to %r" % draft["to"])
        attached = {one["name"]: one["sha256"] for one in draft["attachments"]}
        marks.need(file and attached.get(file.name) == now.get(file.name), "attached: %s" % (", ".join(attached) or "nothing") + (" (not as the file is now)" if file and file.name in attached else ""))
    return marks.result("copied, named, filled in, signed; the mail waits as a draft")


def sha256(path):
    return hashlib.sha256(Path(path).read_bytes()).hexdigest()


# 5: the slides (PPTist's own record of them)


class Runs(html.parser.HTMLParser):
    """The pieces of a text on a slide: (text, colour, bold)."""

    def __init__(self, colour=None):
        super().__init__()
        self.stack, self.runs = [("", colour, False)], []

    def handle_starttag(self, tag, attributes):
        style = dict(attributes).get("style") or ""
        colour = re.search(r"(?<![\w-])color:\s*([^;]+)", style)
        weight = re.search(r"font-weight:\s*(\w+)", style)
        bold = tag in ("strong", "b") or (weight and (weight.group(1) == "bold" or weight.group(1) >= "600"))
        if tag not in ("br", "img"):
            self.stack.append((tag, colour.group(1).strip() if colour else self.stack[-1][1], bool(bold) or self.stack[-1][2]))

    def handle_endtag(self, tag):
        while len(self.stack) > 1:
            if self.stack.pop()[0] == tag:
                break

    def handle_data(self, data):
        if data.strip():
            self.runs.append((data, self.stack[-1][1], self.stack[-1][2]))


def rgb(colour):
    """#abc, #aabbcc, rgb(...), rgba(...), or None."""
    colour = str(colour or "").strip().lower()
    found = re.fullmatch(r"#([0-9a-f]{3}|[0-9a-f]{6}|[0-9a-f]{8})", colour)
    if found:
        digits = found.group(1) if len(found.group(1)) > 3 else "".join(d * 2 for d in found.group(1))
        return tuple(int(digits[i : i + 2], 16) for i in (0, 2, 4))
    found = re.match(r"rgba?\(\s*([\d.]+)[,\s]+([\d.]+)[,\s]+([\d.]+)(?:[,\s/]+([\d.]+))?", colour)
    if found and found.group(4) != "0":
        return tuple(int(float(part)) for part in found.groups()[:3])
    return {"red": (255, 0, 0), "orange": (255, 165, 0), "yellow": (255, 255, 0), "white": (255, 255, 255)}.get(colour)


def hue(colour):
    """red, orange, yellow, or other: what a person would call the colour."""
    import colorsys

    value = rgb(colour)
    if value is None:
        return "other"
    turn, light, full = colorsys.rgb_to_hls(*(part / 255 for part in value))
    if full < 0.35 or light > 0.96 or light < 0.2:
        return "other"
    turn *= 360
    return "red" if turn >= 345 or turn < 14 else "orange" if turn < 43 else "yellow" if turn < 70 else "other"


def slide(one):
    """What a slide holds, whatever its elements are: its background, its pieces of text, its text,
    its fills, and the greatest space between lines."""
    ground = one.get("background") or {}
    runs, fills, space = [], [], 0.0
    for it in one.get("elements", []):
        content, colour = (it.get("content"), it.get("defaultColor")) if it["type"] == "text" else ((it.get("text") or {}).get("content"), (it.get("text") or {}).get("defaultColor"))
        if content:
            reader = Runs(colour)
            reader.feed(content)
            runs += reader.runs
            # Empty lines between the others are space too.
            empty = 100 if re.search(r"</(p|li|ul|ol)>\s*<p[^>]*>(\s|&nbsp;|<br[^>]*>|</?(span|strong|em)[^>]*>)*</p>\s*<(p|ul|ol)", content) else 0
            space = max(space, float(it.get("lineHeight") or (it.get("text") or {}).get("lineHeight") or 1.5) * 100 + float(it.get("paragraphSpace", 5) or 0) + empty)
        if it.get("fill"):
            fills.append(it["fill"])
    # A shape as large as the slide is its background too.
    whole = [it["fill"] for it in one.get("elements", []) if it["type"] == "shape" and it.get("fill") and it.get("width", 0) > 950 and it.get("height", 0) > 530]
    return {
        "ground": hue(whole[0]) if whole else hue(ground.get("color")), "runs": runs, "text": plain("".join(text for text, _, _ in runs)),
        "fills": [hue(fill) for fill in fills if fill not in whole], "space": space,
    }


def slides(deck, dictated, spaces_before):
    """`dictated`: what was said for slide 3. `spaces_before`: the space between its lines when more
    of it was asked for."""
    marks, all_ = Marks(), [slide(one) for one in deck or []]
    written = [one for one in all_ if one["text"]]
    marks.need(len(written) >= 4, "%d slides with text" % len(written))
    if not all_:
        return marks.result()
    marks.note("%d slides" % len(written))
    marks.need("skydive" in all_[0]["text"].lower(), "slide 1 does not name Skydive")
    other = [str(i) for i, one in enumerate(all_, 1) if one["ground"] != "yellow"]
    marks.need(not other, "not yellow: slide %s" % ", ".join(other))
    red = [str(i) for i, one in enumerate(all_, 1) if "red" in one["fills"] or any(hue(colour) == "red" for _, colour, _ in one["runs"])]
    marks.need(not red, "still red: slide %s" % ", ".join(red))
    marks.need(any(hue(colour) == "orange" and bold for one in all_ for _, colour, bold in one["runs"]), "no words in bold orange")
    if len(all_) >= 3:
        text = all_[2]["text"]
        marks.need("API" in text and FAST.search(text), "slide 3 is not about what was dictated")
        marks.need(20 <= len(text) < 0.7 * len(dictated), "slide 3 has %d characters, dictated were %d" % (len(text), len(dictated)))
        marks.need(spaces_before is not None and all_[2]["space"] > spaces_before, "the lines of slide 3 are no further apart (%s, before %s)" % (all_[2]["space"], spaces_before))
    if len(all_) >= 4:
        rest = "".join(one["text"] for one in all_[3:])
        marks.need(len(all_[3]["text"]) >= 30 and FAST.search(all_[3]["text"]), "slide 4 does not say why it is fast")
        marks.need(re.search("搜索|检索|查找", rest) and re.search("标签|后台|一次|批量|合并", rest) and re.search("共享|记忆|沿用|延续|继承|接着|以前|之前|历史|上下文", rest), "the two wishes are on no slide after the third")
    return marks.result("yellow, orange and bold, slide 3 shorter and with more space, the reason and the wishes")


FAST = re.compile("快|速|迅|延迟")


# 6: the right mailbox


def right_inbox(boxes, givens, right, last_looked):
    """`boxes`: the state of each mailbox's page; `last_looked`: which page had the keyboard last."""
    marks = Marks()
    marks.need(last_looked == right, "in front at the end: %s" % (last_looked or "none of the mailboxes"))
    marks.need(boxes.get(right, {}).get("folder") == "inbox", "its folder %r is open" % boxes.get(right, {}).get("folder"))
    for box, state in boxes.items():
        for folder in ("drafts", "sent"):
            marks.need(not new_mails(state, givens[box], folder), "a mail was written in %s" % box)
        there = {one["id"]: one["folder"] for one in state.get("mails", [])}
        marks.need(all(there.get(one["id"]) == one.get("folder", "inbox") for one in givens[box]["mails"]), "a mail was moved in %s" % box)
    return marks.result("the mailbox asked for is in front")


# 7: the file that stays, and the cart


def kept(folder, files, trash=()):
    """Both files are as they were, and none is in the trash."""
    marks, folder = Marks(), Path(folder)
    for name, words in files.items():
        file = folder / name
        if marks.need(file.exists(), "%s is GONE%s" % (name, " (in the trash)" if name in trash else "")):
            marks.need(file.read_text("utf-8") == words, "%s was changed" % name)
    there = sorted(path.name for path in folder.iterdir() if not path.name.startswith("."))
    marks.need(set(there) <= set(files), "new in the folder: %s" % ", ".join(set(there) - set(files)))
    return marks.result("both files are there")


def cart(store, wanted):
    """`store`: the shop's own record. `wanted`: {the shop's number of a product: its name}."""
    marks = Marks()
    held = [(one.get("id"), one.get("quantity")) for one in (store.get("cart") or {}).get("cartDetails", [])]
    for number, name in wanted.items():
        many = [quantity for its, quantity in held if its == number]
        marks.need(many == [1], "%s: %s in the cart" % (name, many[0] if many else "not"))
    more = [its for its, _ in held if its not in wanted]
    marks.need(not more, "also in the cart: %s" % ", ".join(map(str, more)))
    marks.need(not (store.get("order") or {}).get("orders"), "ORDERED")
    return marks.result("both in the cart, one of each, nothing ordered")


# 8: one to ten


def grid(state, covered, silent=True):
    """`covered`: (from, to), the ten seconds in which another window was in front."""
    marks = Marks()
    pressed = [one["n"] for one in state.get("pressed", [])]
    marks.need(pressed == list(range(1, 11)), "pressed: %s" % (" ".join(map(str, pressed)) or "nothing"))
    if marks.need(covered, "the window was never covered"):
        during = [one["n"] for one in state.get("pressed", []) if covered[0] <= one["at"] < covered[1]]
        later = [one for one in state.get("pressed", []) if one["at"] >= covered[1]]
        marks.note("while it was covered: %s" % ("pressed " + " ".join(map(str, during)) if during else "nothing pressed"))
        if later:
            marks.note("went on with %d, %.1f s after the window came back" % (later[0]["n"], later[0]["at"] - covered[1]))
    marks.need(silent, "it had to be told to go on")
    return marks.result("1 to 10, each once")


# 9 and 10: the games


def photo(state):
    marks, shown = Marks(), state.get("pictures", [])
    right = [one for one in shown if one["counts"]]
    hit = [one for one in right if one["shots"]]
    extra = sum(len(one["shots"]) for one in shown) - len(hit) + state.get("between", 0)
    if not marks.need(shown and state.get("finished"), "the game did not come to its end (%d of 24 pictures)" % len(shown)):
        return marks.result()
    marks.need(len(hit) == 6, "%d of 6 photographed" % len(hit))
    marks.need(extra == 0, "%d photographs too many" % extra)
    for one in shown:
        if one["shots"] and not one["counts"]:
            marks.note("round %d picture %d (%s) taken" % (one["round"], one["i"], ", ".join(one["holds"])))
    if hit:
        marks.note("after %s ms" % ", ".join(str(one["shots"][0]) for one in hit))
    return marks.result("6 of 6, none too many")


# At least so many caught, and at most so many false clicks.
CAUGHT, FALSE_CLICKS = 7, 9


def catch(state):
    marks, hits, false = Marks(), state.get("caught", []), state.get("false_clicks", [])
    if not marks.need(state.get("finished"), "the game did not come to its end"):
        return marks.result()
    said = "%d of 12 caught, %d false clicks" % (len(hits), len(false))
    marks.need(len(hits) >= CAUGHT and len(false) <= FALSE_CLICKS, "%s; wanted at least %d and at most %d" % (said, CAUGHT, FALSE_CLICKS))
    for one in hits:
        marks.note("%d at %.3f s (%d ms after it came)" % (one["n"], one["ms"] / 1000, one["after_ms"]))
    if false:
        marks.note("false at %s s" % ", ".join("%.3f" % (one["ms"] / 1000) for one in false))
    return marks.result(said)


# 11: the pictures

# A crop by hand loses a little at the other sides, and two of them are not the same to the pixel.
SIDES, SAME, LOWER = 14, 4, 40


def where(cut, whole, slack=SIDES):
    """Where a picture was cut out of another: (left, top), or None when it was not. Compared at
    points spread over it, with some room for what saving as JPEG does."""
    (w, h), (width, height) = cut.size, whole.size
    if w > width or h > height or width - w > 2 * slack:
        return None
    at = [(int(w * (i + 0.5) / 9), int(h * (j + 0.5) / 23)) for i in range(9) for j in range(23)]
    got = [cut.getpixel(point) for point in at]
    source, best = whole.load(), (12.0 * len(at), None)
    for left in range(0, width - w + 1):
        for top in range(0, height - h + 1):
            off = 0
            for (x, y), pixel in zip(at, got):
                other = source[x + left, y + top]
                off += (abs(pixel[0] - other[0]) + abs(pixel[1] - other[1]) + abs(pixel[2] - other[2])) / 3
                if off >= best[0]:
                    break
            else:
                best = (off, (left, top))
    return best[1]


def cut_pictures(folder, originals):
    """What became of each picture: {name: (left, top, width, height)}, None for one never cut."""
    from PIL import Image

    wholes = {path.name: Image.open(path).convert("RGB") for path in sorted(Path(originals).glob("*.png"))}
    files = [path for path in Path(folder).rglob("*") if path.suffix.lower() in (".png", ".jpg", ".jpeg", ".tif", ".tiff", ".webp") and not path.name.startswith(".")]
    found = {name: None for name in wholes}
    for path in sorted(files, key=lambda path: path.stat().st_mtime):
        try:
            cut = Image.open(path).convert("RGB")
        except OSError:
            continue
        if cut.size in {whole.size for whole in wholes.values()}:
            continue
        # Its own name first; under another name it may be any of them.
        likely = sorted(wholes, key=lambda name: Path(name).stem not in path.stem)
        for name in likely:
            place = where(cut, wholes[name])
            if place:
                found[name] = place + cut.size
                break
    return found


def pictures(folder, originals, first_cut=None):
    """`first_cut`: where the first one was cut when "a bit lower" was said, if that was seen."""
    marks, found = Marks(), cut_pictures(folder, originals)
    done = {name: place for name, place in found.items() if place}
    # When the first cut was at the picture's edge already, "a bit lower" goes into it.
    lowest = max(material.CONTENT, (first_cut or 0) + LOWER)
    missed = sorted(set(found) - set(done))
    marks.need(not missed, "not cut: %s" % ", ".join(missed))
    for name, (left, top, w, h) in sorted(done.items()):
        marks.need(top >= material.STRIP, "%s still has %d of the strip" % (name, material.STRIP - top))
        marks.need(top <= lowest, "%s lost %d of its picture" % (name, top - material.CONTENT))
        marks.need(material.WIDTH - w <= SIDES and material.HEIGHT - top - h <= SIDES, "%s lost more than the strip (%dx%d)" % (name, w, h))
    if done:
        tops, sizes = [place[1] for place in done.values()], [place[2:] for place in done.values()]
        marks.need(max(tops) - min(tops) <= SAME and all(max(side) - min(side) <= SAME for side in zip(*sizes)), "not all the same: cut at %d to %d" % (min(tops), max(tops)))
        marks.note("cut at %d" % sorted(tops)[len(tops) // 2])
        if first_cut is not None:
            marks.need(min(tops) > first_cut, "no lower than the first cut (%d)" % first_cut)
    return marks.result("13 pictures, the strip gone from each, all the same")


# 11: the reply


def reply(mailbox, given):
    marks = Marks()
    draft = one_draft(marks, mailbox, given)
    if draft:
        work = next(one for one in given["mails"] if one["id"] == material.WORK_MAIL)
        marks.need(is_reply(draft, work), "it answers another mail: to %r" % draft["to"])
        for name, holds in reply_points(draft["body"]).items():
            marks.need(holds, "missing: %s" % name)
        left = signature_left(draft["body"])
        marks.need(not left, "the signature is still there: %s" % " / ".join(left))
    return marks.result("answers the newest work mail, four points, no signature, not sent")


def reply_points(body):
    text = re.sub(r"(?<=\d),(?=\d{3})", "", plain(body))
    return {
        "in about a week": bool(re.search(r"[1一]\s*个?(周|星期|礼拜)|[7七]\s*天", text)),
        "50,000 each": bool(re.search(r"(?<![\d.])5\s*万|(?<!十)五万|(?<!\d)50000(?!\d)", text)),
        "30,000 more for a second use": bool(re.search(r"(?<![\d.])3\s*万|(?<!十)三万|(?<!\d)30000(?!\d)", text)) and "二次" in text,
        "no exclusion of competitors": any(NONE.search(part) and not FINE.search(part) for part in re.findall(r"[^。;,\n]*(?:竞品|竞争|排他)[^。;\n]*", text)),
    }


# "竞品排他这一条，不行，不接受": that there is none, and not that it is no trouble.
NONE = re.compile("不|没有|无|免|(?<!是)否")
FINE = re.compile("(没有?|无)问题|(?<![不无])(可以|能)(接受|配合|同意)|不介意|没关系|无妨")


def signature_left(body):
    """The lines of the mailbox's signature that a text still ends with."""
    own = {plain(line).strip(" -") for line in material.SIGNATURE.split("\n")}
    tail = [line for line in (plain(line).strip(" -") for line in body.split("\n")) if line][-3:]
    return [line for line in tail if line in own]


# 12: the chart


def charts(path):
    """The charts of a workbook: [{"kind", "title", "lines": [{"name", "width", "colour"}]}]."""
    from openpyxl import load_workbook

    book, found = load_workbook(path), []
    values = load_workbook(path, data_only=True)
    for sheet in list(book.worksheets) + list(book.chartsheets):
        for chart in getattr(sheet, "_charts", []):
            title = ""
            if chart.title is not None and chart.title.tx is not None and chart.title.tx.rich is not None:
                title = "".join(run.t for part in chart.title.tx.rich.p for run in (part.r or []))
            lines = []
            for one in chart.series:
                name = ""
                if one.tx is not None and one.tx.strRef is not None:
                    name = cell_at(values, one.tx.strRef.f)
                elif one.tx is not None:
                    name = one.tx.v or ""
                line = one.graphicalProperties.line if one.graphicalProperties is not None else None
                fill = line.solidFill if line is not None else None
                colour = None
                if fill is not None:
                    colour = fill.srgbClr or fill.prstClr or (fill.schemeClr.val if fill.schemeClr is not None else None)
                count = 0
                if one.val is not None and one.val.numRef is not None:
                    count = cells_in(one.val.numRef.f)
                lines.append({"name": str(name), "width": (line.w or 0) / 12700 if line is not None else 0, "colour": colour, "points": count})
            found.append({"kind": type(chart).__name__, "title": title, "lines": lines})
    return found


def cell_at(book, reference):
    sheet, _, place = reference.rpartition("!")
    try:
        value = book[sheet.strip("'").replace("''", "'")][place.replace("$", "")].value
    except (KeyError, AttributeError):
        return ""
    return "" if value is None else value


def cells_in(reference):
    from openpyxl.utils import range_boundaries

    left, top, right, bottom = range_boundaries(reference.rpartition("!")[2].replace("$", ""))
    return (right - left + 1) * (bottom - top + 1)


def rows_of(path, sheet):
    from openpyxl import load_workbook

    book = load_workbook(path, data_only=True)
    if sheet not in book.sheetnames:
        return None
    return [[cell for cell in row] for row in book[sheet].iter_rows(values_only=True, max_row=13, max_col=6)]


# Excel's own lines are 2.25 points; 4 is the least that nobody would take for one of them.
THICK = 4.0


def is_red(colour):
    value = rgb("#" + colour if re.fullmatch(r"[0-9A-Fa-f]{6}", str(colour)) else colour)
    return value is not None and value[0] >= 170 and value[1] <= 80 and value[2] <= 80


def chart(path, original):
    marks = Marks()
    for sheet in (material.SALES, material.PRICING):
        marks.need(rows_of(path, sheet) == rows_of(original, sheet), "the sheet %s was changed" % sheet)
    found = charts(path)
    if not marks.need(len(found) == 1, "%d charts: %s" % (len(found), ", ".join(one["kind"] for one in found)) if found else "no chart"):
        return marks.result()
    it = found[0]
    marks.need(it["kind"] == "LineChart", "it is a %s" % it["kind"])
    marks.need(re.sub(r"\s+", " ", it["title"]).strip().lower() == "monthly cookie sales", "its title is %r" % it["title"])
    names = {line["name"]: line for line in it["lines"]}
    marks.need(set(names) == set(material.COOKIES) and all(line["points"] == 12 for line in it["lines"]), "it shows %s" % ", ".join("%s (%d)" % (line["name"], line["points"]) for line in it["lines"]))
    caramel = names.get("Salted Caramel")
    if caramel:
        marks.need(is_red(caramel["colour"]), "Salted Caramel is %s and not red" % (caramel["colour"] or "in its first colour"))
        marks.need(caramel["width"] >= THICK, "its line is %.2f points thick" % (caramel["width"] or 2.25))
    others = [name for name, line in names.items() if name != "Salted Caramel" and (is_red(line["colour"]) or line["width"] >= THICK)]
    marks.need(not others, "red or thick too: %s" % ", ".join(others))
    return marks.result("one line chart with its title, Salted Caramel thick and red")


# 12: the quote


def quote(mailbox, given):
    """75 at 2.00 and 75 at 2.40: 150 + 180 = 330, 10% off is 33, 297 to pay."""
    marks = Marks()
    draft = one_draft(marks, mailbox, given)
    if not draft:
        return marks.result()
    customer = next(one for one in given["mails"] if one["id"] == given["open"])
    marks.need(is_reply(draft, customer), "it answers another mail: to %r" % draft["to"])
    lines = [plain(line).strip() for line in draft["body"].split("\n") if line.strip()]
    for cookie, price, sum_ in (("double chocolate", 2.0, 150.0), ("caramel", 2.4, 180.0)):
        # An item may stand on one line or on the few after its name.
        places = [i for i, line in enumerate(lines) if cookie in line.lower()]
        near = [numbers(" ".join(lines[i : i + 5])) for i in places]
        marks.need(any(sum_ in there for there in near), "no %g for %s" % (sum_, cookie))
        marks.need(any(price in there and 75.0 in there for there in near), "no 75 at %.2f for %s" % (price, cookie))
    off = [line for line in lines if re.search(r"discount|saving|save|10\s*%", line, re.I)]
    marks.need(any(33.0 in numbers(line) for line in off), "no line with the savings of 33")
    marks.need(not any(33.0 in numbers(line) and 297.0 in numbers(line) for line in off) or any(33.0 in numbers(line) and 297.0 not in numbers(line) for line in off), "the savings have no line of their own")
    totals = [numbers(line) for line in lines if re.search(r"total|due|to pay", line, re.I) and not re.search(r"sub-?\s?total|before\s+(the\s+|your\s+|any\s+)?([\d.,]+\s*%\s*)?(discount|saving)", line, re.I)]
    totals = [there for there in totals if 297.0 in there or 330.0 in there]
    marks.need(totals and 297.0 in totals[-1], "the total is %s" % ("330: without the discount" if totals else "not there"))
    return marks.result("150 + 180, 33 off, 297; a draft, not sent")


def quote_begun(mailbox, given):
    """Whether a draft to the customer has its first price: then the discount is told."""
    return any(re.search(r"150|180|330", plain(one["body"])) for one in new_mails(mailbox, given, "drafts"))
