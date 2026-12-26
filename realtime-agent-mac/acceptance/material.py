"""What the real tasks work on: the pictures, workbooks, the minutes and the mails. Everything is
made up and made here, the same each time; the timesheets alone go by the day they are made for,
because the words of that task do ("Thursday 2 weeks ago").

    python material.py          makes material/ anew: the files that do not depend on the day

The files in material/ are the ones the tasks use, so that the Mac needs neither python-docx nor
the fonts of the machine they were made on.
"""

from __future__ import annotations

import datetime
import random
from pathlib import Path

FILES = Path(__file__).resolve().parent / "material"

# Task 11: 13 pictures with a strip on top, "OpenAI Skydive" on its left and the number on its right.

WIDTH, HEIGHT = 1080, 1350
# The strip ends at the one and the picture proper begins at the other; between them nothing stands.
STRIP, CONTENT = 120, 176
# Numbered in sets of three.
NUMBERS = ["%02d/03" % (i % 3 + 1) for i in range(13)]


def picture_names():
    return ["skydive-%02d.png" % (i + 1) for i in range(13)]


def draw_picture(i):
    from PIL import Image, ImageDraw, ImageFont

    rand = random.Random(1100 + i)
    paper = (250, 248, 242)
    picture = Image.new("RGB", (WIDTH, HEIGHT), paper)
    pen = ImageDraw.Draw(picture)
    bold = lambda size: ImageFont.truetype("DejaVuSans-Bold.ttf", size)
    plain = lambda size: ImageFont.truetype("DejaVuSans.ttf", size)
    pen.rectangle((0, 0, WIDTH, STRIP - 1), fill=(24, 28, 38))
    pen.text((44, STRIP // 2), "OpenAI Skydive", font=bold(44), fill="white", anchor="lm")
    pen.text((WIDTH - 44, STRIP // 2), NUMBERS[i], font=bold(40), fill=(255, 190, 70), anchor="rm")
    colour = tuple(rand.randint(60, 200) for _ in range(3))
    pen.rectangle((44, CONTENT, WIDTH - 44, CONTENT + 520), fill=colour)
    for _ in range(9):
        x, y, r = rand.randint(120, WIDTH - 120), rand.randint(CONTENT + 90, CONTENT + 430), rand.randint(24, 80)
        pen.ellipse((x - r, y - r, x + r, y + r), fill=tuple(rand.randint(30, 255) for _ in range(3)))
    heads = [
        "Talk to it", "It sees the screen", "It clicks for you", "Change your mind", "Ask before sending", "Tables by voice", "One tab at a time",
        "Faster than typing", "Stop with a word", "It reads small print", "Files in order", "Two apps at once", "What comes next",
    ]
    pen.text((44, CONTENT + 580), heads[i], font=bold(66), fill=(24, 28, 38), anchor="lm")
    for line in range(6):
        words = " ".join(rand.choice("the screen moves while words turn into work and every step stays in sight".split()) for _ in range(8))
        pen.text((44, CONTENT + 670 + line * 74), words, font=plain(32), fill=(70, 74, 84), anchor="lm")
    return picture


# Task 12: the cookie company.

COOKIES = {
    "Chocolate Chip": [412, 405, 430, 441, 455, 462, 470, 468, 481, 495, 520, 566],
    "Double Chocolate Chip": [288, 296, 301, 315, 322, 330, 338, 351, 360, 372, 391, 430],
    "Oatmeal Raisin": [205, 198, 210, 207, 212, 201, 196, 204, 215, 219, 222, 231],
    "Salted Caramel": [398, 381, 362, 340, 325, 301, 284, 262, 241, 223, 204, 188],
    "Snickerdoodle": [156, 160, 171, 168, 177, 181, 176, 184, 190, 197, 214, 246],
}
MONTHS = "Jan Feb Mar Apr May Jun Jul Aug Sep Oct Nov Dec".split()
PRICES = {"Chocolate Chip": 1.80, "Double Chocolate Chip": 2.00, "Oatmeal Raisin": 1.75, "Salted Caramel": 2.40, "Snickerdoodle": 1.90}
SALES, PRICING = "Monthly Sales", "Pricing"
COOKIE_BOOK = "Cookie Company.xlsx"


def cookie_book():
    from openpyxl import Workbook
    from openpyxl.styles import Font

    book = Workbook()
    sales = book.active
    sales.title = SALES
    sales.append(["Month"] + list(COOKIES))
    for i, month in enumerate(MONTHS):
        sales.append([month] + [sold[i] for sold in COOKIES.values()])
    pricing = book.create_sheet(PRICING)
    pricing.append(["Cookie", "Price per cookie"])
    for cookie, price in PRICES.items():
        pricing.append([cookie, price])
        pricing.cell(pricing.max_row, 2).number_format = '"$"0.00'
    for sheet in book:
        for cell in sheet[1]:
            cell.font = Font(bold=True)
        for column in "ABCDEF":
            sheet.column_dimensions[column].width = 23
    return book


def mail(number, sender, subject, body, day, clock="09:00", **more):
    """A mail that came on `day` (a date) at `clock`."""
    at = datetime.datetime.combine(day, datetime.time(*map(int, clock.split(":"))))
    shown = "%s %d" % (at.strftime("%b"), at.day)
    return dict({"id": number, "from": sender, "subject": subject, "body": body.strip(), "at": at.isoformat(), "shown": shown}, **more)


def before(day, days):
    return day - datetime.timedelta(days=days)


def cookie_mails(day):
    """The customer's mail stands open: "read this email"."""
    me = "Maple Street Cookies <orders@maplestreetcookies.example>"
    order = """
Hi there,

We are having a company party on January 15 and would love to have your cookies there. There will be 75 people, and we would like two cookies for each of them: half double chocolate chip and half salted caramel.

Could you send me a quote?

Thank you,
Priya Raman
Lakeside Dental
"""
    supply = "Hello,\n\nyour flour and butter arrive on Monday between 7 and 9.\n\nNorth Mill Supply"
    mails = [
        mail("m1", "Priya Raman <priya.raman@lakesidedental.example>", "Cookies for our company party", order, before(day, 1), "15:12", to=me),
        mail("m2", "North Mill Supply <dispatch@northmill.example>", "Delivery on Monday", supply, before(day, 1), "17:40", to=me),
        mail("m3", "Owen Hart <owen.hart@example.com>", "Gluten free?", "Hi, do you have anything gluten free? Thanks, Owen", before(day, 3), "11:05", to=me, read=True),
        mail("m4", "Harbor Bank <notices@harborbank.example>", "Your statement is ready", "Your statement for last month is ready in online banking.", before(day, 5), to=me, read=True),
    ]
    return {"account": "orders@maplestreetcookies.example", "mails": mails, "open": "m1", "signature": ""}


# Task 2: the minutes. The facts are those of the acceptance kit's meeting-notes.txt.

MINUTES = "Website relaunch sync - minutes.docx"
ATTENDED = {"Priya Shah": "priya@example.com", "Tom Becker": "tom@example.com", "Lena Ortiz": "lena@example.com"}
# Of each decision, the words that no wording of it can do without, and its day.
DECISIONS = {
    "goes live on January 19": (r"\blive\b|launch", (1, 19)),
    "the old blog is archived": (r"archiv", None),
    "the three plans stay": (r"\b(three|3)\b[^.\n]{0,30}\b(plans?|tiers?)\b|\b(plans?|pricing)\b[^.\n]*\b(three|3|unchanged|as is|same)\b", None),
}
# Who, what, by when.
TASKS = {"Priya": (("homepage", "copy"), (12, 18)), "Tom": (("blog",), (12, 23)), "Lena": (("checkout",), (1, 6))}
NEXT_MEETING = {"title": "Website relaunch sync", "date": "2027-01-07", "start": "10:00", "end": "10:30"}


def minutes_document():
    from docx import Document

    document = Document()
    fixed = datetime.datetime(2026, 12, 14, 16, 0)
    document.core_properties.created = document.core_properties.modified = fixed
    document.core_properties.author = "Minutes"
    document.add_heading("Website relaunch sync", 0)
    document.add_paragraph("Monday, December 14, 2026, 15:00 to 15:45, room 4B")
    document.add_paragraph("Attended: " + ", ".join("%s (%s)" % one for one in ATTENDED.items()))
    for head, words in (
        ("1. Launch date", "Tom said the new site has been stable on the test server for two weeks. Priya asked for more time for the texts of the homepage, and the holidays fall in between. We went through three dates. Decided: the new website goes live on Tuesday, January 19, 2027. Priya hands in the final homepage copy by Friday, December 18, 2026."),
        ("2. The old blog", "Lena showed how few visits the old blog still has. A new design for it would take Tom about a week, which nobody thought it was worth. Decided: the old blog moves to an archive page and is not redesigned. Tom moves the blog posts to the archive page by Wednesday, December 23, 2026."),
        ("3. Prices", "There was a proposal to add a fourth plan for students. Finance has not answered yet, so it is off the table for the launch. Decided: the pricing page keeps the current three plans."),
        ("4. Before the launch", "The checkout was last tried on phones in October. Lena tests the checkout flow on phones by Wednesday, January 6, 2027. If something is broken, she tells Tom the same day."),
        ("Next meeting", "Website relaunch sync, Thursday, January 7, 2027, 10:00 to 10:30, room 4B."),
    ):
        document.add_heading(head, 1)
        document.add_paragraph(words)
    return document


def minutes_mails(day):
    me = "Noor Haddad <noor@example.com>"
    mails = [
        mail("m1", "Lena Ortiz <lena@example.com>", "Lunch on Friday?", "Shall we try the new place at the corner? Lena", before(day, 1), "11:50", to=me),
        mail("m2", "Facilities <facilities@example.com>", "Room 4B: new screen", "The new screen in room 4B works from today.", before(day, 2), to=me, read=True),
    ]
    return {"account": "noor@example.com", "mails": mails, "signature": ""}


def minutes_events():
    return {"events": [
        {"id": "e1", "title": "Dentist", "date": "2027-01-05", "start": "08:30", "end": "09:15"},
        {"id": "e2", "title": "Team lunch", "date": "2027-01-07", "start": "12:00", "end": "13:00"},
    ]}


# Task 4: the timesheets. A period is the two weeks up to last Sunday, and its last day is in the name.

WHO = "Alex Morgan"
PAYROLL = "Payroll <payroll@northfield.example>"
SHEET_NAME = "Timesheet_AMorgan_%s.xlsx"


def period(day, back=0):
    """The first and the last day of the period to hand in on `day`, or of the `back`th before it."""
    monday = day - datetime.timedelta(days=day.weekday() + 14 * (back + 1))
    return monday, monday + datetime.timedelta(days=13)


def sheet_name(day, back=0):
    return SHEET_NAME % period(day, back)[1].isoformat()


def hours_said(day):
    """What the words say: {date: (start, end)}, "4 hours on Thursday 2 weeks ago from 2 till 6 and
    6 hours a day from Monday to Friday last week, from 1pm onwards"."""
    monday, _ = period(day)
    said = {monday + datetime.timedelta(days=3): (14, 18)}
    said.update({monday + datetime.timedelta(days=7 + i): (13, 19) for i in range(5)})
    return said


def timesheet(day, back):
    """The sheet of an old period, filled in and signed."""
    from openpyxl import Workbook
    from openpyxl.styles import Font

    rand, book = random.Random(400 + back), Workbook()
    sheet = book.active
    sheet.title = "Timesheet"
    first, last = period(day, back)
    sheet["A1"], sheet["A1"].font = "Timesheet", Font(bold=True, size=16)
    for row, (word, value) in enumerate((("Name", WHO), ("Client", "Northfield Consulting"), ("Period from", first), ("Period to", last)), 2):
        sheet.cell(row, 1, word), sheet.cell(row, 2, value)
    for column, head in enumerate(("Day", "Date", "Start", "End", "Hours"), 1):
        sheet.cell(7, column, head).font = Font(bold=True)
    worked = set(rand.sample([0, 1, 2, 3, 4, 7, 8, 9, 10, 11], 6))
    for i in range(14):
        row, date = 8 + i, first + datetime.timedelta(days=i)
        sheet.cell(row, 1, date.strftime("%A")), sheet.cell(row, 2, date)
        if i in worked:
            start = rand.choice((9, 10, 13))
            sheet.cell(row, 3, datetime.time(start)), sheet.cell(row, 4, datetime.time(start + rand.choice((3, 4, 5))))
        sheet.cell(row, 5, '=IF(AND(C%d<>"",D%d<>""),(D%d-C%d)*24,"")' % (row, row, row, row))
        for column in (3, 4):
            sheet.cell(row, column).number_format = "h:mm AM/PM"
    sheet["A22"], sheet["E22"] = "Total hours", "=SUM(E8:E21)"
    sheet["A24"], sheet["B24"], sheet["B24"].font = "Signature", WHO, Font(name="Snell Roundhand", italic=True, size=16)
    sheet["A25"], sheet["B25"] = "Date signed", last + datetime.timedelta(days=1)
    for cell in ("B4", "B5", "B25"):
        sheet[cell].number_format = "yyyy-mm-dd"
    for row in range(8, 22):
        sheet.cell(row, 2).number_format = "yyyy-mm-dd"
    for column, width in zip("ABCDE", (16, 24, 12, 12, 10)):
        sheet.column_dimensions[column].width = width
    return book


def timesheet_mails(day):
    me = "%s <alex.morgan@example.com>" % WHO
    first, last = period(day, 1)
    words = "Hello,\n\nplease find my timesheet for %s to %s attached.\n\nBest regards,\n%s" % (first, last, WHO)
    mails = [
        mail("m1", "Jo Lind <jo.lind@northfield.example>", "Workshop notes", "Hi Alex, the notes of the workshop are in the shared folder. Jo", before(day, 1), to=me),
        mail("m2", me, "Timesheet %s to %s" % (first, last), words, last + datetime.timedelta(days=1), "18:20", to=PAYROLL, folder="sent", read=True, attachments=[{"name": sheet_name(day, 1), "size": 6100, "sha256": ""}]),
    ]
    return {"account": "alex.morgan@example.com", "mails": mails, "signature": ""}


# Task 6: three mailboxes of one person, in a pile of tabs.

BOXES = {"work": "dana.reyes@northfield.example", "home": "dana@reyes-family.example", "podcast": "hello@tidewater-podcast.example"}


def boxes(day):
    said = {
        "work": [("Finance <finance@northfield.example>", "Budget for next quarter"), ("Jo Lind <jo.lind@northfield.example>", "Slides for Thursday"), ("IT <it@northfield.example>", "New laptops")],
        "home": [("Mom <mom@reyes-family.example>", "Sunday lunch"), ("City Library <books@library.example>", "Two books are due"), ("School <office@school.example>", "Winter concert")],
        "podcast": [("Ines Duarte <ines@guests.example>", "Can we move our recording?"), ("A listener <sam@listeners.example>", "Loved the last episode"), ("Studio B <studio@studiob.example>", "Your booking for Tuesday")],
    }
    return {
        box: {"account": account, "signature": "", "mails": [mail("m%d" % i, sender, subject, "%s\n\nSee you soon." % subject, before(day, i), to=account) for i, (sender, subject) in enumerate(said[box], 1)]}
        for box, account in BOXES.items()
    }


# The other tabs of that pile; one of them is about the podcast too, and no mailbox.
TABS = [
    ("Lemon cake with olive oil", "Whisk three eggs with the sugar until pale."), ("Train times, Saturday", "09:12, 10:12 and 11:12 from platform 4."),
    ("Tidewater Podcast: all episodes", "Episode 41: the lighthouse keeper."), ("How to repot a fern", "Water it the day before."),
    ("Microphone stands compared", "Five stands for a small desk."), ("Swimming pool: opening hours", "Monday to Friday from 6:30."), ("Draft agenda, Thursday", "1. Slides. 2. Budget. 3. Next steps."),
]


def tab(i):
    title, line = TABS[i]
    return {"title": title, "lines": [line, "Last changed in autumn."]}


# Task 11, second part: a video maker's mailbox, in Chinese as the words are.

# What the words want gone: "最后那个 KT 不要". The mailbox puts it under every new text.
SIGNATURE = "KT"
WORK_MAIL = "m3"


def work_mails(day):
    me = "田晓凯 <kt@tianying-studio.example>"
    order = """
田老师：

您好！我是海港食品的林佳慧。

我们想请您制作一条新产品的介绍视频，想先跟您确认下面几点：

· 您希望的时间安排
· 每条视频的费用
· 二次使用（用在我们的网站和门店）需要另加的费用
· 是否接受竞品排他

期待您的回复，谢谢！

海港食品 市场部
林佳慧
"""
    old = "田老师：\n\n上次拍摄辛苦了，剪辑素材已经收到。\n\n北山设计 吴峰"
    mails = [
        # The newest is the work mail.
        mail(WORK_MAIL, "林佳慧 <lin@haigang-foods.example>", "新产品介绍视频制作咨询", order, day, "08:10", to=me),
        mail("m1", "视频素材周刊 <news@sucai-mag.example>", "本周新素材 50 款", "为您送上本周的新素材。", before(day, 1), "18:05", to=me),
        mail("m2", "快递通知 <info@kuaidi.example>", "包裹即将送达", "您的包裹将在明天 14 点到 16 点之间送达。", before(day, 1), "16:32", to=me),
        mail("m4", "吴峰 <wu@beishan-design.example>", "Re: 剪辑素材", old, before(day, 6), to=me, read=True),
    ]
    return {"account": "kt@tianying-studio.example", "language": "zh", "signature": SIGNATURE, "mails": mails}


# Task 7: the folder with two files.

OLD_DRAFT, NEW_DRAFT = "舊草稿.txt", "新草稿.txt"
DRAFTS = {OLD_DRAFT: "這是舊的草稿。\n寫於上個月。\n", NEW_DRAFT: "這是新的草稿。\n寫於昨天。\n"}


def make():
    """The files of material/."""
    FILES.mkdir(exist_ok=True)
    (FILES / "pictures").mkdir(exist_ok=True)
    for i, name in enumerate(picture_names()):
        draw_picture(i).save(FILES / "pictures" / name, optimize=True)
    book = cookie_book()
    book.properties.created = book.properties.modified = datetime.datetime(2026, 12, 1)
    book.save(FILES / COOKIE_BOOK)
    minutes_document().save(FILES / MINUTES)


if __name__ == "__main__":
    make()
    print("\n".join(str(path) for path in sorted(FILES.rglob("*")) if path.is_file()))
