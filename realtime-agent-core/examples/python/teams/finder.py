"""One model works. Where its clicks land is asked of another, when no control of the window is
there: in a drawing or a game."""

import re

from realtime_team import *


class Finder(Hand):
    """Only one step is its own. The others are the usual ones, and cost nothing here."""

    limits = {"find": 20}

    def __init__(self, model):
        self.model = model

    async def find(self, cx, a):
        place = await super().find(cx, a)
        if place.point is None or place.control:
            return place
        question = (
            f"Somebody wants to do this on the picture: {a.line}\n"
            f"The task: {a.goal}\n"
            "Where exactly is the middle of it? Two numbers, x and y in pixels, such as: 120 45"
        )
        answer = await cx.ask(self.model, Request.about(question, a.picture))
        numbers = re.findall(r"\d+(?:\.\d+)?", answer)
        if len(numbers) != 2:
            return place
        return Place.at([float(number) for number in numbers], a.frame)


class OwnFinder(Team):
    """It has no `run`: the main model works as it does alone."""

    id = "finder"
    title = {"en": "A finder of one's own", "zh-Hans": "专门有个找位置的"}
    info = {"en": "Another model says where a click lands when the window has no control there.", "zh-Hans": "窗口没说那里有控件时，由另一个模型说该点哪里。"}

    worker = member(
        {"en": "Main model", "zh-Hans": "主模型"},
        {"en": "Looks at the screen, clicks and types.", "zh-Hans": "看屏幕、点击、打字。"},
    )
    finder = picture_model(
        {"en": "Finder", "zh-Hans": "找位置"},
        {"en": "Is sent a picture of the screen before such a click.", "zh-Hans": "这样点之前会收到一张截图。"},
    )

    def config(self):
        return TeamConfig(takes=["live+persistent"])

    def parts(self):
        return Parts(hand=Finder(self.finder))
