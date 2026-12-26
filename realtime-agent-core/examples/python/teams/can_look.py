"""Two ways to look that the app does not have, for every model of the team: `back 20` shows the screen as
it was 20 seconds ago, and `ask-about 0 0 400 300 WHAT` has a second model read a part of the screen at its full
resolution.

Each is one class. The model that does the tasks has it, and so has Live, and so would a team of
yours that says its steps itself: give it the same `Parts(looks=[...])`."""

from realtime_team import Look, NoAnswer, Parts, Refused, Request, Team, TeamConfig, member, model


class Back(Look):
    word = "back"
    told = "back S               the screen as it was S seconds ago: back 20"
    keeps = 50

    async def look(self, cx, seconds: float):
        older = await cx.screens()
        if not older:
            raise Refused("nothing has changed on the screen since the task began")
        then = min(older, key=lambda one: abs(cx.at_s - one.at_s - seconds))
        return f"The screen {cx.at_s - then.at_s:.0f} s ago", then.picture


class Ask(Look):
    word = "ask-about"
    told = (
        "ask-about X Y W H Q  have another model answer Q about that part of the screen, which it sees at full"
        " resolution: ask-about 0 100 500 200 What is the total?"
    )
    seconds = 30.0

    def __init__(self, reader):
        self.reader = reader

    async def look(self, cx, x, y, w, h, question: str):
        near = await cx.zoom(x, y, w, h)
        try:
            return await cx.ask(self.reader, Request.about(question, near, max_output_tokens=300))
        except NoAnswer as why:
            raise Refused(str(why)) from why


class CanLook(Team):
    id = "can-look"
    title = {"en": "One model that can look back and ask", "zh-Hans": "一个模型，能回头看，也能问别人"}
    info = {"en": "It sees the screen of a while ago, and has a part of it read by another model.", "zh-Hans": "能看刚才的屏幕，也能让另一个模型去读屏幕上的一块。"}

    worker = member({"en": "Main model", "zh-Hans": "主模型"})
    reader = model(
        {"en": "Who reads closely", "zh-Hans": "谁来细读"},
        {"en": "Is sent a part of the screen and a question.", "zh-Hans": "会收到屏幕上的一块和一个问题。"},
    )

    def config(self):
        return TeamConfig(takes=["live", "persistent", "live+persistent"])

    def parts(self):
        return Parts(looks=[Back(), Ask(self.reader)])
