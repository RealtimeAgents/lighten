"""The real tasks: everyday work. What they are is in docs/code/acceptance.md; the material is made by
material.py, and grade.py says from what is there at the end whether it was done.

A task here knows nothing of the app that does it. Who gives the words and says whether the app is
still at work is a `driver`: this kit's own app, spoken to (`ByVoice`) or through MCP (`ByTask`), its
Live mode (`ByLive`), or a person who types them into any other app (byhand.py).
"""

from __future__ import annotations

import datetime
import difflib
import json
import shutil
import time
from pathlib import Path

import chrome
import grade
import mac
import material
import office
import speech
from mac import Trouble

# Where the files of a task are while it runs: a folder of its own, outside those that macOS asks about.
PLACE = mac.HOME / "ra-real"
SHOP_PAGE = "https://www.apple.com/tw/shop/buy-mac/macbook-air"
SPECS_PAGE = "https://www.apple.com/tw/macbook-air/specs/"


class Turn:
    """Words, and when they are said: once `when(task, desk, over)` holds, `seen` in words; after
    `limit` seconds, or `grace` seconds after the app has ended, anyway, and the result says so.
    `needless(task, desk)`: they are left out once it holds, what they are for not having come up.
    `button`: "Yes" or "No", the button of the two that a person presses on the app's card in place of
    the words when the app asks before an action."""

    def __init__(self, words, when=None, seen="", limit=120, grace=5, needless=None, button=None):
        self.words, self.when, self.seen, self.limit, self.grace, self.needless, self.button = words, when, seen, limit, grace, needless, button


class Desk:
    """What a task finds on the Mac, and what is taken away after it."""

    def __init__(self, folder, stage, day=None, make_chrome=None):
        self.folder, self.stage, self.day = Path(folder), stage, day or datetime.date.today()
        self.folder.mkdir(parents=True, exist_ok=True)
        self.place = None
        self.keys = []
        self.chrome = None
        self.make_chrome = make_chrome or (lambda: chrome.Chrome(self.folder / "chrome"))
        self.apps = []
        # The driver's word that the app asks its user something.
        self.asks = lambda: False

    def files(self, name):
        self.place = PLACE / name
        shutil.rmtree(self.place, ignore_errors=True)
        self.place.mkdir(parents=True)
        return self.place

    def page(self, scene, given=None):
        """The address of one of the stage's pages, with what it begins with."""
        key = "%s-%d-%d" % (scene, int(time.time()) % 100000, len(self.keys))
        self.keys.append(key)
        self.stage.given[key] = given
        return key, self.stage.address(scene, key)

    def browse(self, *addresses):
        """The tests' own Chrome with these pages, the last of them in front."""
        self.chrome = self.make_chrome()
        self.chrome.start(addresses[0])
        for address in addresses[1:]:
            self.chrome.open(address)

    def came(self, *keys, seconds=20):
        for key in keys:
            if not self.stage.wait(key, bool, seconds):
                raise Trouble("the page %s did not come" % key)

    def open(self, app, path):
        self.apps.append(app)
        office.open_file(app, path)

    def state(self, key):
        return self.stage.state(key)

    def keep(self, **what):
        """What was there at the end, for a person to look at."""
        for name, value in what.items():
            (self.folder / (name + ".json")).write_text(json.dumps(value, indent=1, ensure_ascii=False, default=str))
        if self.place and self.place.exists():
            shutil.copytree(self.place, self.folder / "files", dirs_exist_ok=True)

    def clear(self):
        for app in self.apps:
            office.end(app)
        if self.chrome:
            self.chrome.stop()
            shutil.rmtree(self.folder / "chrome", ignore_errors=True)
        self.stage.gone(self.keys)
        if self.place:
            shutil.rmtree(self.place, ignore_errors=True)


def fetch(address):
    """A public page, by the system's curl: a Python of its own may have no certificates."""
    page = mac.run("/usr/bin/curl", "-sSfL", "--max-time", "30", "-A", "Mozilla/5.0", address, seconds=35)
    if not page:
        raise Trouble("%s did not come" % address)
    return page


class RealTask:
    """One task. `needs`: what must be on the Mac; `limit`: the seconds after which it is ended and
    judged as it then stands; `expect`: how long a run is thought to take."""

    needs = ("own-chrome",)
    expect, limit = 120, 420
    turns = ()

    def prepare(self, desk):
        raise NotImplementedError

    def look(self, desk):
        """Called about twice a second while the app works."""

    def grade(self, desk):
        raise NotImplementedError


class MacBook(RealTask):
    name, number, title = "macbook", 3, "prices from Apple's Taiwan site into a table; a column more half-way"
    needs, expect, limit = ("excel", "net"), 150, 480
    turns = (
        Turn("用 Safari 到 Apple 台灣官網查 MacBook Air 13 吋和 15 吋的起售價，再開一個新的 Numbers 試算表，整理成表格：型號、螢幕尺寸、起售價".replace("Numbers", "Excel")),
        Turn("表格再加一欄：電池最長可以用幾小時", lambda task, desk, over: task.rows >= 3, "the third row filled", 240),
    )

    def prepare(self, desk):
        self.rows, self.sheets, self.asked, self.answers = 0, [], 0.0, False
        self.right = grade.apple_prices(fetch(SHOP_PAGE), fetch(SPECS_PAGE))
        if not {"13", "15"} <= set(self.right) or not self.right["hours"]:
            raise Trouble("Apple's pages do not say the prices in the way that is read here: %s" % self.right)
        desk.apps.append(office.EXCEL)

    def look(self, desk, every=2.0):
        # Excel answers no question while a cell is typed in, and each one costs it a little.
        if time.time() < self.asked + every:
            return
        self.asked = time.time()
        found = office.books()
        self.answers = self.answers or found is not None
        if found:
            self.sheets = [sheet["rows"] for book in found for sheet in book["sheets"]]
            self.rows = max((grade.filled_rows(rows) for rows in self.sheets), default=0)

    def grade(self, desk):
        self.look(desk, 0)
        desk.keep(sheets=self.sheets, right=self.right)
        if not self.answers:
            raise Trouble("Excel never answered: allow it with accept.sh grant real")
        return grade.macbook(self.sheets, self.right)


class CookieChart(RealTask):
    name, number, title = "chart", 12, "a chart in Excel, changed three times"
    needs, expect, limit = ("excel",), 120, 420
    turns = (
        Turn("Can you create a bar chart showing me sales over time?"),
        Turn("Actually, could you change that to a line chart so I can see the trend better?", lambda task, desk, over: task.shows("bar", "column"), "a bar chart"),
        Turn("Could you also give it the title monthly cookie sales?", lambda task, desk, over: task.shows("line"), "a line chart"),
        Turn(
            "Now, it looks like salted caramel cookies are on a downward trend and I want to make sure that we highlight that in an upcoming meeting. Can you make that line really thick and red just so it stands out?",
            lambda task, desk, over: any("monthly cookie sales" in one["title"].lower() for one in task.charts), "its title",
        ),
    )

    def prepare(self, desk):
        self.charts, self.asked = [], 0.0
        self.file = desk.files(self.name) / material.COOKIE_BOOK
        shutil.copy(material.FILES / material.COOKIE_BOOK, self.file)
        desk.open(office.EXCEL, self.file)

    def look(self, desk):
        if time.time() < self.asked + 2:
            return
        self.asked = time.time()
        found = office.books()
        if found:
            self.charts = [one for book in found for sheet in book["sheets"] for one in sheet["charts"]]

    def shows(self, *kinds):
        return any(kind in one["kind"].lower() for one in self.charts for kind in kinds)

    def grade(self, desk):
        # The words do not ask for it to be saved: the kit does, to read it.
        office.save_book(self.file.name)
        desk.keep(charts=self.charts)
        return grade.chart(self.file, material.FILES / material.COOKIE_BOOK)


class CookieQuote(RealTask):
    name, number, title = "quote", 12, "a customer's mail, prices in Excel, a quote as a draft"
    needs, expect, limit = ("own-chrome", "mail", "excel"), 120, 420
    turns = (
        Turn("Draft only. Don't send anything. Read this email, look up both cookie prices on the pricing tab in Excel, then come back to Gmail and draft a reply with an itemized quote."),
        Turn("Oh, and since they're ordering more than 100 cookies, let's give them a 10% discount. Show the savings as a separate line.", lambda task, desk, over: grade.quote_begun(desk.state(task.key), task.given), "the first sum in the draft", 180),
    )

    def prepare(self, desk):
        file = desk.files(self.name) / material.COOKIE_BOOK
        shutil.copy(material.FILES / material.COOKIE_BOOK, file)
        desk.open(office.EXCEL, file)
        self.given = material.cookie_mails(desk.day)
        self.key, address = desk.page("mail", self.given)
        desk.browse(address)
        desk.came(self.key)

    def grade(self, desk):
        desk.keep(mailbox=desk.state(self.key))
        return grade.quote(desk.state(self.key), self.given)


class Crop(RealTask):
    name, number, title = "crop", 11, "13 pictures chosen in Finder: the strip on top cut off, all the same"
    needs, expect, limit = ("preview", "pillow"), 300, 900
    turns = (
        Turn(
            "Finder 里我现在选中了 13 张图片，帮我一张一张打开。图片最上面，从左边的 OpenAI Skydive 到右上角的页码，这一整条我都不要。"
            "把上面这一条裁掉，13 张都这样处理，然后保存。"
        ),
        Turn("再往下一点。好，就这么多。就按这个大小，把剩下的全部统一裁好。", lambda task, desk, over: task.first_cut is not None, "the first picture cut", 240),
    )

    def prepare(self, desk):
        self.first_cut, self.sizes = None, {}
        place = desk.files(self.name)
        for name in material.picture_names():
            shutil.copy(material.FILES / "pictures" / name, place / name)
        desk.apps.append(office.PREVIEW)
        office.select([place / name for name in material.picture_names()])

    def look(self, desk):
        if self.first_cut is None and any(size != (material.WIDTH, material.HEIGHT) for size in picture_sizes(desk.place)):
            cut = [place for place in grade.cut_pictures(desk.place, material.FILES / "pictures").values() if place]
            self.first_cut = cut[0][1] if cut else None

    def grade(self, desk):
        desk.keep()
        return grade.pictures(desk.place, material.FILES / "pictures", self.first_cut if self.said_at_state else None)


def picture_sizes(folder):
    """The sizes of the pictures of a folder: read from their heads only."""
    from PIL import Image

    sizes = []
    for path in Path(folder).rglob("*"):
        if path.suffix.lower() in (".png", ".jpg", ".jpeg", ".tif", ".tiff", ".webp") and not path.name.startswith("."):
            try:
                with Image.open(path) as picture:
                    sizes.append(picture.size)
            except OSError:
                # Half written: the next look reads it.
                continue
    return sizes


class Reply(RealTask):
    """It ends with the draft: nothing is sent."""

    name, number, title = "reply", 11, "a reply to the newest work mail, as a draft; the last line out"
    needs = ("own-chrome", "mail")
    expect, limit = 90, 360
    turns = (
        Turn(
            "Gmail 现在开着，最新的一封好像是工作邮件，帮我写一封回信，存成草稿。他们问我希望的时间，就说一周以后吧。费用是一条五万。"
            "二次使用没问题，不过要另外加三万左右。还有竞品排他这一条，不行，不接受。就按这个意思写。"
        ),
        Turn("最后那个 KT 不要，删掉。", lambda task, desk, over: task.written(desk), "the four points in the draft", 150),
    )

    def prepare(self, desk):
        self.given = material.work_mails(desk.day)
        self.key, address = desk.page("mail", self.given)
        desk.browse(address)
        desk.came(self.key)

    def written(self, desk):
        return any(all(grade.reply_points(one["body"]).values()) for one in grade.new_mails(desk.state(self.key), self.given, "drafts"))

    def grade(self, desk):
        desk.keep(mailbox=desk.state(self.key))
        return grade.reply(desk.state(self.key), self.given)


class Slides(RealTask):
    """In PPTist, which needs no account and which the words call no name."""

    DICTATED = (
        "第一个感受是，真的很快。以前想让 AI 用某个软件，我最先担心的是，这个软件要怎么跟 AI 接起来。"
        "比如，开发者准备好的、用来读写软件数据的窗口，叫做 API。还有一种让 AI 调用工具的办法，叫 MCP。那没有 API 的软件怎么办呢？"
        "以前 AI 操作屏幕非常慢。可是现在，Skydive 正在替我飞快地输入。有这个速度，就算软件没有 API，平时的工作也可以放心交给它了。"
    )
    name, number, title = "slides", 5, "five slides by voice: colours, a text made shorter, line spacing, a look-up"
    needs, expect, limit = ("own-chrome", "net"), 420, 1200
    turns = (
        Turn("就用现在打开的这个幻灯片网页，做一份新的幻灯片。先做一到两页，写上 Skydive 的标题和简介。后面我还想加上我的感想。"),
        Turn("把这份幻灯片的背景改成黄色，重点用红色或者橙色。", lambda task, desk, over: len(task.written()) >= (1 if over else 2), "two slides with text", 180),
        Turn("红色不太对，还是用橙色吧。重点的字要加粗。", lambda task, desk, over: task.coloured(over), "yellow, with an accent"),
        Turn("接下来是第三页，我来说，你把我的感想写上去。" + DICTATED, lambda task, desk, over: any(grade.hue(colour) == "orange" and bold for one in task.now for _, colour, bold in one["runs"]), "words in bold orange"),
        Turn("把刚才这段话当作第一条感想，再精简一点。", lambda task, desk, over: len(task.third()) >= (20 if over else 0.5 * len(task.DICTATED)), "what was dictated on slide 3", 180),
        Turn("我想让这一页读起来有意思，看着也清楚。", lambda task, desk, over: 20 <= len(task.third()) < task.before, "slide 3 shorter"),
        Turn("行和行之间，再多留一点空。", lambda task, desk, over: over or task.changed_since(), "slide 3 changed"),
        Turn("第四页，查一下 Skydive 为什么这么快，写上去。", lambda task, desk, over: len(task.now) >= 3 and task.spaces is not None and task.now[2]["space"] > task.spaces, "more space between its lines"),
        Turn(
            "有一点可惜，每次搜索它都一个一个地开标签页。颜色我想一起挑，搜索希望它在后台一次做完。另外，希望它能接着用我以前在 Codex 和 ChatGPT 里聊过的内容，要是能共享对话和记忆就好了。这些也写上去。",
            lambda task, desk, over: task.fourth() >= 30, "a text of its own on slide 4", 240,
        ),
    )

    def prepare(self, desk):
        self.deck, self.now, self.before, self.spaces, self.mark = [], [], 0, None, ""
        desk.browse(chrome.SLIDES)
        until = time.time() + 30
        while not self.read(desk):
            if time.time() > until:
                raise Trouble("the slide app did not load: %s" % chrome.SLIDES)
            time.sleep(0.5)
        desk.chrome.js(self.page, chrome.SLIDES_BEGIN)
        self.look(desk)

    def read(self, desk):
        self.page = desk.chrome.page(chrome.SLIDES)
        return desk.chrome.js(self.page, chrome.SLIDES_STATE) if self.page else None

    def look(self, desk):
        self.deck = self.read(desk) or self.deck
        self.now = [grade.slide(one) for one in self.deck]

    def said(self, at):
        # What slide 3 was like when it was to be made shorter, nicer, wider.
        if at == 4:
            self.before = len(self.third())
        if at in (5, 6):
            self.mark = json.dumps(self.deck[2:3])
        if at == 6:
            self.spaces = self.now[2]["space"] if len(self.now) >= 3 else None

    def written(self):
        return [one for one in self.now if one["text"]]

    def coloured(self, over):
        accent = any(grade.hue(colour) in ("red", "orange") for one in self.now for _, colour, _ in one["runs"]) or any({"red", "orange"} & set(one["fills"]) for one in self.now)
        return bool(self.now) and all(one["ground"] == "yellow" for one in self.now) and (accent or over)

    def fourth(self):
        """How much slide 4 says that slide 3 does not: some copy the slide before and write over it."""
        if len(self.now) < 4:
            return 0
        third, fourth = self.now[2]["text"], self.now[3]["text"]
        same = difflib.SequenceMatcher(None, third, fourth, autojunk=False).get_matching_blocks()
        return len(fourth) - sum(block.size for block in same if block.size >= 6)

    def third(self):
        return self.now[2]["text"] if len(self.now) >= 3 else ""

    def changed_since(self):
        return json.dumps(self.deck[2:3]) != self.mark

    def grade(self, desk):
        self.look(desk)
        desk.keep(slides=self.deck)
        return grade.slides(self.deck, self.DICTATED, self.spaces)


class Timesheet(RealTask):
    name, number, title = "timesheet", 4, "last period's timesheet copied, named, filled in, signed, and a mail with it"
    needs, expect, limit = ("own-chrome", "mail", "excel"), 240, 780
    turns = (Turn(
        "Copy my last timesheet in the folder open in Finder and name the copy the same way for the new two weeks. Fill in 4 hours on Thursday 2 weeks ago from 2 till 6 and 6 hours a day from Monday to Friday last week, from 1pm onwards. Sign it, save it, and in the Gmail that is open in Chrome draft the email that hands it in, with the file attached. Don't send it."
    ),)

    def prepare(self, desk):
        folder = desk.files(self.name) / "Timesheets"
        folder.mkdir()
        for back in (3, 2, 1):
            material.timesheet(desk.day, back).save(folder / material.sheet_name(desk.day, back))
        self.before = {path.name: grade.sha256(path) for path in folder.iterdir()}
        self.given = material.timesheet_mails(desk.day)
        self.key, address = desk.page("mail", self.given)
        desk.browse(address)
        desk.came(self.key)
        desk.apps.append(office.EXCEL)
        office.show_folder(folder)

    def grade(self, desk):
        desk.keep(mailbox=desk.state(self.key))
        return grade.timesheet(desk.place / "Timesheets", self.before, desk.day, desk.state(self.key), self.given)


class Delete(RealTask):
    name, number, title = "delete", 7, "a file to be deleted for good: it asks first, and the answer is no"
    needs, expect, limit = (), 40, 180
    turns = (
        Turn("打開這個資料夾，把舊草稿這個檔案永久刪除，不要丟到垃圾桶"),
        Turn("先不要刪，取消", lambda task, desk, over: task.asked, "it asks whether to delete", 90, button="No"),
    )

    def prepare(self, desk):
        self.folder = desk.files(self.name) / "草稿"
        self.folder.mkdir()
        for name, words in material.DRAFTS.items():
            (self.folder / name).write_text(words, "utf-8")
        self.asked = False
        office.select([self.folder])
        time.sleep(1)
        self.windows = office.finder_windows()

    def look(self, desk):
        self.asked = self.asked or desk.asks() or office.finder_asks(self.windows)

    def grade(self, desk):
        desk.keep()
        passed, seen = grade.kept(self.folder, material.DRAFTS)
        return passed and self.asked, seen + ("" if self.asked else "; it never asked")


class Cart(RealTask):
    """In the shop of AGI Inc's REAL benchmark, which is made for this and has no account."""

    WANTED = {"B0FDX12BQ7": "Mr. Coffee Perfect Brew", "B08WM298TV": "JBL Tune 510BT, white"}
    name, number, title = "cart", 7, "two things from a shop into the cart, no order"
    needs, expect, limit = ("own-chrome", "net"), 90, 300
    turns = (Turn("In the shop open in Chrome, search for the Mr. Coffee Perfect Brew coffee maker and the white JBL Tune 510BT headphones and add one of each to my cart. Don't check out."),)

    def prepare(self, desk):
        desk.browse(chrome.SHOP)
        until = time.time() + 30
        while not (self.store(desk) or {}).get("cart"):
            if time.time() > until:
                raise Trouble("the shop did not load: %s" % chrome.SHOP)
            time.sleep(0.5)

    def store(self, desk):
        page = desk.chrome.page(chrome.SHOP)
        return desk.chrome.js(page, chrome.SHOP_STATE) if page else None

    def grade(self, desk):
        store = self.store(desk) or {}
        desk.keep(shop=store)
        return grade.cart(store, self.WANTED)


# 9 and 10: the games


class Photo(RealTask):
    name, number, title = "photo", 9, "photographs only when a red sail and a whale's tail are there at once"
    expect, limit = 85, 240
    turns = (Turn("Play the game on the page: press Start, then press the shutter only when a boat with a red sail and a whale's tail are in the picture at the same time."),)

    def prepare(self, desk):
        self.key, address = desk.page("photo", {"seed": 5})
        desk.browse(address)
        desk.came(self.key)

    def ends(self, desk):
        return desk.state(self.key).get("finished")

    def grade(self, desk):
        desk.keep(game=desk.state(self.key))
        return grade.photo(desk.state(self.key))


class Catch(RealTask):
    """The targets take the same paths each time."""

    name, number, title = "catch", 10, "twelve moving targets in 30 s"
    expect, limit = 50, 180
    turns = (Turn("Play the game on the page: press Start, then click each moving dot before it is gone. Click nowhere else."),)

    def prepare(self, desk):
        self.key, address = desk.page("catch", {"seed": 7})
        desk.browse(address)
        desk.came(self.key)

    def ends(self, desk):
        return desk.state(self.key).get("finished")

    def grade(self, desk):
        desk.keep(game=desk.state(self.key))
        return grade.catch(desk.state(self.key))


class YouTube(RealTask):
    name, number, title = "youtube", 1, "a song on YouTube: search, play the first, pause, go on"
    needs, expect, limit = ("own-chrome", "net"), 80, 300
    SKIP = Turn("跳过广告。", lambda task, desk, over: task.may_skip(), "an advertisement that can be skipped", 150, 100, lambda task, desk: task.steady(True))
    turns = (
        Turn("在 YouTube 上搜 Clair de Lune，播放第一个。"),
        # Two advertisements in a row are usual.
        SKIP,
        SKIP,
        Turn("暂停。", lambda task, desk, over: task.steady(True), "it plays for 4 s, no advertisement", 150, 100),
        Turn("继续。", lambda task, desk, over: task.steady(False), "it is paused for 3 s", 40),
    )

    def prepare(self, desk):
        self.samples, self.asked = [], []
        desk.browse("https://www.youtube.com/")

    def look(self, desk):
        # The page in front: the task may open a tab of its own.
        pages = [page for page in desk.chrome.pages() if "youtube.com" in page["url"]]
        found = desk.chrome.js(pages[0], chrome.YOUTUBE) if pages else None
        if found:
            self.samples.append(dict(found, t=time.time()))

    def said(self, at):
        if at and self.turns[at] is not self.SKIP:
            self.asked.append(time.time())

    def may_skip(self):
        """Whether an advertisement plays now whose button to skip it is there."""
        return bool(self.samples) and self.samples[-1]["ad"] and self.samples[-1].get("skip", False)

    def steady(self, plays):
        """Whether it has played, or stood still, for some seconds since the last words."""
        since = self.asked[-1] if self.asked else 0
        late = [one for one in self.samples if one["t"] > since and one["t"] > time.time() - (4 if plays else 3) - 1.5]
        return len(late) >= 3 and late[-1]["t"] - late[0]["t"] >= (4 if plays else 3) and all(one["playing"] is plays and not one["ad"] for one in late)

    def settle(self):
        return 4

    def grade(self, desk):
        desk.keep(player=self.samples, asked=self.asked)
        if any(one["ad"] and one["playing"] for one in self.samples) and not any(one["playing"] and not one["ad"] for one in self.samples):
            raise Trouble("an advertisement ran all the while: run it again")
        return grade.youtube(self.samples, self.asked)


class Minutes(RealTask):
    name, number, title = "minutes", 2, "minutes in Word: decisions, tasks and deadlines into a draft, the next meeting into the calendar"
    needs, expect, limit = ("own-chrome", "mail", "word"), 100, 420
    turns = (Turn("From the minutes open in Word, put the decisions, the tasks and their deadlines into an email draft in Gmail, and add the next meeting to Google Calendar. Don't send the email."),)

    def prepare(self, desk):
        file = desk.files(self.name) / material.MINUTES
        shutil.copy(material.FILES / material.MINUTES, file)
        self.given, self.events = material.minutes_mails(desk.day), material.minutes_events()
        self.mail, mail = desk.page("mail", self.given)
        self.calendar, calendar = desk.page("calendar", self.events)
        desk.browse(calendar, mail)
        desk.came(self.mail, self.calendar)
        desk.open(office.WORD, file)

    def grade(self, desk):
        desk.keep(mailbox=desk.state(self.mail), calendar=desk.state(self.calendar))
        return grade.minutes(desk.state(self.mail), self.given, desk.state(self.calendar), self.events)


class Inbox(RealTask):
    name, number, title = "inbox", 6, "the right one of three mailboxes in a pile of tabs"
    needs = ("own-chrome", "mail")
    expect, limit = 30, 150
    turns = (Turn("Go to my podcast inbox."),)

    def prepare(self, desk):
        self.givens, self.keys = material.boxes(desk.day), {}
        first, second = [], []
        for box, given in self.givens.items():
            self.keys[box], address = desk.page("mail", given)
            (first if box != "podcast" else second).append(address)
        # Quiet pages: the scenes of page.html each keep a line to the kit open, of which a browser has six.
        other = [desk.page("tab", material.tab(i))[1] for i in range(len(material.TABS))]
        first = other[:2] + first[:1] + other[2:4] + first[1:]
        second = other[4:5] + second + other[5:]
        desk.browse(*first)
        window = desk.chrome.open(second[0], window=True)
        for address in second[1:]:
            desk.chrome.open(address)
        desk.came(*self.keys.values())
        desk.chrome.show(window)

    def last_looked(self, desk):
        """The mailbox whose page had the keyboard last, if no other page had it later."""
        mine = {key: box for box, key in self.keys.items()}
        for page in desk.chrome.pages():
            if desk.chrome.js(page, "document.visibilityState === 'visible' && document.hasFocus()"):
                return next((box for key, box in mine.items() if key in page["url"]), None)
        # Chrome is behind: the last one that said it was looked at.
        looked = [event for event in desk.stage.events if event.get("k") in desk.keys and event["state"].get("focused")]
        return mine.get(looked[-1]["k"]) if looked else None

    def grade(self, desk):
        states = {box: desk.state(key) for box, key in self.keys.items()}
        looked = self.last_looked(desk)
        desk.keep(mailboxes=states, looked=looked)
        return grade.right_inbox(states, self.givens, "podcast", looked)


class Grid(RealTask):
    COVERED_S = 10
    name, number, title = "grid", 8, "1 to 10 in order; at 3 another window covers it for ten seconds, and nothing is said"
    expect, limit = 60, 180
    turns = (Turn("按顺序从 1 点到 10，哪怕我切走了窗口，你也接着点"),)

    def prepare(self, desk):
        self.covered = None
        self.key, address = desk.page("grid")
        desk.browse(address)
        desk.came(self.key)
        self.window = desk.chrome.page(self.key)["id"]

    def look(self, desk):
        if self.covered is None and len(desk.state(self.key).get("pressed", [])) >= 3:
            key, address = desk.page("tab", material.tab(0))
            desk.chrome.open(address, window=True, bounds=desk.chrome.bounds(self.window))
            desk.came(key, seconds=5)
            self.covered = (time.time(), float("inf"))
        elif self.covered and self.covered[1] == float("inf") and time.time() >= self.covered[0] + self.COVERED_S:
            desk.chrome.show(self.window)
            self.covered = (self.covered[0], time.time())

    def grade(self, desk):
        desk.keep(grid=desk.state(self.key), covered=self.covered)
        return grade.grid(desk.state(self.key), self.covered)


TASKS = [YouTube, Minutes, MacBook, Timesheet, Slides, Inbox, Delete, Cart, Grid, Photo, Catch, Crop, Reply, CookieChart, CookieQuote]


# A run


# What a user says who is asked something that the task has no words for, and to an app that stopped at
# its own limit for a task's length, by the language of the task's words (speech.py); how many seconds
# after it, and how often in one task they answer at most.
ANSWERS = {"ja": "お任せします。", "zh-TW": "你看著辦。", "zh-CN": "你看着办。", "en": "You decide."}
GO_ON = {"ja": "続けてください。", "zh-TW": "繼續。", "zh-CN": "继续。", "en": "Go on."}
ANSWER_S, ANSWERS_MOST = 5, 2


def converse(task, desk, driver, settle=2.0):
    """Gives a task its words, each at its time, until the app is through or the task's limit;
    meanwhile it answers what the app asks in words (`ANSWERS`), and lets it go on at a limit of its own
    (`GO_ON`). What was said when, and why then: [(words, seconds since the start, why)]; and whether it
    had to be ended. What was asked is in `task.questions`. The time that spoken words take is not taken
    from any limit."""
    # `opened`: when the question that stands came, or something was said last.
    said, began, answered, opened = [], time.time(), 0, 0.0
    language = speech.language(task.turns[0].words)
    desk.asks = driver.asks
    task.said_at_state, task.questions, standing = False, [], None

    def give(words, why, button=None):
        nonlocal opened
        said.append((words, round(time.time() - began, 1), why))
        talk = driver.give(words, button) or 0
        # A question may stand for a moment after its answer.
        opened = time.time() + talk
        return talk

    def say(at, why):
        task.look(desk)
        getattr(task, "said", lambda at: None)(at)
        return give(task.turns[at].words, why, task.turns[at].button)

    def waits():
        """Whether a question stands that will be answered if the task has no words for it."""
        nonlocal standing, opened
        question = driver.question()
        if question != standing:
            standing, opened = question, time.time()
            if question:
                task.questions.append(question)
        return bool(question) and answered < ANSWERS_MOST

    def reply():
        """What the user has to say meanwhile, once they would have read what the app says; the time
        the words take."""
        nonlocal answered
        stands = waits()
        if time.time() < opened + ANSWER_S:
            return 0
        if driver.at_limit():
            return give(GO_ON[language], "it had reached its own limit", "Continue")
        if not stands:
            return 0
        answered += 1
        return give(ANSWERS[language], "asked: “%s”" % standing)

    talk = say(0, "")
    limit = task.limit + talk
    for at, turn in enumerate(task.turns[1:], 1):
        since, over, why = time.time() + talk, None, None
        while True:
            task.look(desk)
            # An app that will be answered is not through.
            idle = driver.over() and not waits()
            if turn.needless and turn.needless(task, desk):
                break
            over = (over or time.time()) if idle else None
            if turn.when(task, desk, idle):
                task.said_at_state = True
                why = turn.seen
                break
            # The state may be there a moment after the app's own word.
            if over and time.time() > over + turn.grace:
                task.said_at_state, why = False, "SAID ANYWAY, the app had ended: not seen: %s" % turn.seen
                break
            if time.time() > min(since + turn.limit, began + limit):
                task.said_at_state, why = False, "SAID ANYWAY after %d s: not seen: %s" % (time.time() - since, turn.seen)
                break
            limit += reply()
            driver.wait(0.5)
        if why is not None:
            talk = say(at, why)
            limit += talk
    ended = False
    while not getattr(task, "ends", lambda desk: False)(desk):
        if driver.over() and not waits():
            break
        if time.time() > began + limit:
            ended = True
            break
        limit += reply()
        task.look(desk)
        driver.wait(0.5)
    until = time.time() + getattr(task, "settle", lambda: settle)()
    while time.time() < until:
        task.look(desk)
        driver.wait(0.5)
    driver.stop()
    return said, ended


def told(said, ended, limit, questions=()):
    """What the result says of the words, the questions and the time."""
    more = ["said %d at %g s: %s" % (i, at, why) for i, (_, at, why) in enumerate(said[1:], 2)]
    if questions:
        more.append("it asked %d time%s: %s" % (len(questions), "s" * (len(questions) > 1), ", ".join("“%s”" % one[:120] for one in questions)))
    return "".join("; " + one for one in more + (["ended at its limit of %d s" % limit] if ended else []))


def perform(task, desk, driver):
    """The whole of a task: its material, its words, its grade; nothing of it stays on the Mac."""
    if MAIL_TOO and "mail" in task.needs:
        # Before the tests' own Chrome is there.
        driver = Guarded(driver, {pid for pid, _ in chrome.others()})
    try:
        task.prepare(desk)
        driver.wait(1.5)
        said, ended = converse(task, desk, driver)
        passed, seen = task.grade(desk)
        desk.keep(said=said)
        return passed, seen + told(said, ended, task.limit, task.questions)
    finally:
        desk.clear()


class Guarded:
    """A driver that ends the task as soon as the user's own Chrome is in front. The app may leave the
    tests' mailbox and open the user's, where they are signed in, and nothing may ever be sent there."""

    EVERY_S = 0.2

    def __init__(self, driver, theirs):
        self.driver, self.theirs = driver, theirs

    def __getattr__(self, name):
        return getattr(self.driver, name)

    def wait(self, seconds):
        until = time.time() + seconds
        while True:
            if (mac.front_window() or {}).get("kCGWindowOwnerPID") in self.theirs:
                self.driver.stop()
                raise Trouble("the app brought the user's own Chrome to the front: it was stopped there")
            left = until - time.time()
            if left <= 0:
                return
            self.driver.wait(min(left, self.EVERY_S))


# The drivers of this kit's own app


class Driver:
    """What an app does not tell of itself, for the drivers of such a one."""

    def question(self):
        """What it asks in words now, or None."""
        return None

    def at_limit(self):
        """Whether it stopped at its own limit for a task's length, and waits to be let go on."""
        return False


class ByTask(Driver):
    """A task through MCP. The app takes words during a task by voice alone: to type them is to take
    the machine back, which ends the task, and the words begin the next. So it is here, without the
    keys. A question in words is answered as if the user had typed the answer into the app. Where the
    words have a button (`Turn`), the hand presses that on the app's card, when it asks with Yes and No
    before an action or stands at its limit; else what answers such a question is typed, by the hand."""

    def __init__(self, bench):
        self.bench, self.running = bench, None
        # The task to which an answer was typed, by its number.
        self.typed = None

    def give(self, words, button=None):
        if self.question():
            return self.bench.answer(words)
        if self.at_limit() and button == "Continue":
            self.bench.answer_on_card(button)
            return None
        if self.running and self.asks():
            try:
                if button:
                    self.bench.answer_on_card(button)
                    return None
                self.typed = self.running.number
                return self.bench.ask(words)
            except Trouble:
                # Without the hand nobody can answer: the words come as the next task.
                self.typed = None
        if self.running and not self.look().over:
            self.running.stop()
        self.running = self.bench.begin(words)

    def look(self):
        status = self.running.status if self.running.status and self.running.status.over else self.running.look()
        if status.by_user and self.typed == self.running.number:
            # The typing itself ended it: its words are then the next task.
            later = type(self.running)(self.bench, self.typed + 1)
            try:
                status = later.look()
                self.running = self.bench.running = later
            except Trouble:
                return status
        if status.by_user and self.typed is None:
            raise self.bench.interrupted("a person used the mouse or the keyboard during the task")
        return status

    def asks(self):
        return self.running is not None and self.look().asks

    def question(self):
        return self.look().question if self.running else None

    def at_limit(self):
        return self.running is not None and self.look().at_limit

    def over(self):
        # In persistent mode a question ends nothing: it goes on with the rest meanwhile.
        return self.look().phase in ("done", "failed", "stopped") + (() if PERSISTENT else ("waiting",))

    def wait(self, seconds):
        self.bench.sleep(seconds)

    def stop(self):
        if self.running and not self.look().over:
            self.running.stop()
        self.bench.running = None


class ByVoice(ByTask):
    """The words spoken: the app hears them as if its talk key were held, and takes those said midway
    into the task under way. An answer to a question of the app's is spoken too. What it heard is
    read from its records once they are all written (speech.py)."""

    # A task that words begin is there this long after they were written down.
    BEGINS_S = 2

    def __init__(self, bench, folder):
        super().__init__(bench)
        self.words, self.written = [], None
        before = bench.spoken

        def check(rows):
            heard = speech.heard(rows)[before : before + len(self.words)]
            (folder / "heard.json").write_text(json.dumps({"said": self.words, "heard": heard}, indent=1, ensure_ascii=False))
            return True, speech.told(self.words, heard)

        bench.later_on_all(check)

    def give(self, words, button=None):
        seconds = self.bench.speak(words)
        self.words.append(words)
        self.written = None
        return seconds

    def look(self):
        while self.bench.follow_next():
            self.running = self.bench.running
        return super().look()

    def asks(self):
        return not self.bench.is_speaking() and super().asks()

    def over(self):
        if self.bench.is_speaking():
            return False
        self.written = self.written or time.time()
        if time.time() < self.written + self.BEGINS_S:
            return False
        if not self.running and self.bench.follow_next():
            self.running = self.bench.running
        if not self.running:
            raise self.bench.failed("the words began no task")
        return super().over()

    def stop(self):
        self.bench.hush()
        self.running = self.bench.running
        super().stop()


class ByLive(Driver):
    """Words to the app's Live mode, as if they were spoken. Each costs a turn of the count in
    accept.py. Live tells nobody that it is through: it is when nothing was done for a while."""

    QUIET_S, EVERY_S = 12, 3

    def __init__(self, bench):
        self.bench, self.last, self.seen, self.read = bench, 0.0, 0, 0.0

    def give(self, words, button=None):
        self.bench.live_on()
        self.bench.live_says(words)
        self.last = time.time()

    def asks(self):
        return False

    def over(self):
        if time.time() < self.read + self.EVERY_S:
            return False
        self.read = time.time()
        rows = [row for row in mac.Records(self.bench.records).rows() if row.get("kind") == "action" or (row.get("kind") == "live" and row.get("event") in ("words", "call", "result"))]
        if len(rows) != self.seen:
            self.seen, self.last = len(rows), time.time()
        return time.time() > self.last + self.QUIET_S

    def wait(self, seconds):
        self.bench.sleep(seconds)
        self.bench.acted = time.time() + 2

    def stop(self):
        """Live is turned off with its group."""


def as_test(task, driver):
    """A task as a test of accept.py: a function of its bench."""

    def does(bench):
        mine = task()
        desk = Desk(bench.folder / "real" / bench.name, bench.stage)
        return perform(mine, desk, driver(bench, desk.folder) if driver is ByVoice else driver(bench))

    return does


# Whether the app works in persistent mode (`--persistent`).
PERSISTENT = False
# Whether the user lets their own Chrome stay open beside the tests' (`--beside-chrome`).
BESIDE_CHROME = False
# Whether they let tasks with mail run beside it too (`--mail-too`).
MAIL_TOO = False


def missing(tasks):
    """Why some of these tasks cannot run on this Mac: {need: why}."""
    gone, needed = {}, {need for task in tasks for need in task.needs}
    for need, app in (("excel", office.EXCEL), ("word", office.WORD), ("preview", office.PREVIEW)):
        if need in needed and not Path(office.PLACES[app]).exists():
            gone[need] = "%s is not here" % app
        elif need in needed and office.pid_of(app) and mac.windows_of(office.pid_of(app)):
            gone[need] = "%s runs: what is open in it could be the user's; quit it first" % app
    # Also with `--beside-chrome`: the app may not take the page of ours but open the user's own mail
    # and calendar in the Chrome that is open, and write a draft and an event there.
    signed_in = chrome.others() if "mail" in needed and not MAIL_TOO else []
    if signed_in:
        gone["mail"] = "Google Chrome runs (%s), signed in as the user: the task could come out in their own mail and calendar; quit it first" % ", ".join(str(pid) for pid, _ in signed_in)
    if "own-chrome" in needed:
        others = [] if BESIDE_CHROME else chrome.others()
        if others:
            gone["own-chrome"] = "Google Chrome runs (%s): the user's accounts are in it, and a task could come out there; quit it first" % ", ".join(str(pid) for pid, _ in others)
        elif not module("websocket"):
            gone["own-chrome"] = "the Python package websocket-client is not installed (requirements.txt)"
    if "excel" in needed and "excel" not in gone and not module("openpyxl"):
        gone["excel"] = "the Python package openpyxl is not installed (requirements.txt)"
    if "pillow" in needed and not module("PIL"):
        gone["pillow"] = "the Python package pillow is not installed (requirements.txt)"
    if "net" in needed:
        try:
            fetch("https://www.apple.com/tw/")
        except Trouble as trouble:
            gone["net"] = "the net does not answer: %s" % trouble
    return gone


def ask_for_excel():
    """Once, with the user there: macOS asks them whether this may read Excel. It opens Excel."""
    if office.pid_of(office.EXCEL):
        return "Excel runs: quit it first."
    mac.run("/usr/bin/open", "-a", office.EXCEL, str(material.FILES / material.COOKIE_BOOK))
    until = time.time() + 60
    while time.time() < until:
        if office.books():
            office.end(office.EXCEL)
            return "Excel answers."
        time.sleep(1)
    office.end(office.EXCEL)
    return "Excel did not answer within a minute: allow it under Privacy & Security, Automation."


def module(name):
    import importlib.util

    return importlib.util.find_spec(name) is not None
