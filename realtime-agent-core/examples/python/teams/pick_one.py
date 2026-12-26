"""A small model only picks: it is given a list of what can be done now, made from the controls of the
window in front, and says which one is next. A second one is asked for words: what is to be typed, and
what you are told at the end.

For forms, settings and dialogs, with small models on your own computer. What is no control of the
window, such as a drawing or a game, is on no list."""

from realtime_team import *

TYPED = ("text_field", "search_field", "text_area", "combo_box")
ALWAYS = {
    "press enter": "press Enter",
    "press esc": "close what has just opened",
    "scroll {x:.0f} {y:.0f} down 10": "scroll down, to what does not show yet",
    "scroll {x:.0f} {y:.0f} up 10": "scroll up",
    "wait 2000 still": "wait: the screen is not ready",
    "done": "nothing: the screen shows that all of the task is done",
}


class PickOne(Team):
    id = "pick-one"
    title = {"en": "A small model picks from a list", "zh-Hans": "小模型从单子里挑"}
    info = {"en": "It is given what can be done now, and says which is next.", "zh-Hans": "给它一张现在能做什么的单子，由它挑下一步。"}

    picks = judge_model(
        {"en": "Who picks", "zh-Hans": "谁来挑"},
        {"en": "Is sent the screen and the list, and writes nothing.", "zh-Hans": "会收到屏幕和单子，自己不写字。"},
    )
    writes = model(
        {"en": "Who writes", "zh-Hans": "谁来写字"},
        {"en": "Is asked for the words when some are to be typed, and at the end.", "zh-Hans": "要打字时、任务结束时，由它来写。"},
    )
    most = count(
        {"en": "Controls on the list", "zh-Hans": "单子上最多几个控件"},
        {"en": "Those that sound like the task come first.", "zh-Hans": "跟任务像的排在前面。"},
        default=20, min=1, max=60,
    )

    def config(self):
        return TeamConfig(takes=["live+persistent"], blocks=[])

    async def think(self, info):
        task = " ".join([info.goal, *info.said]).lower()

        def sounds(control):
            return -sum(word in task for word in control.name.lower().split())

        can = {}
        for one in sorted(filter(lambda one: one.name, info.screen.controls), key=sounds)[: self.most]:
            place, what = f'#{one.number} "{one.name}"', f"the {one.role.replace('_', ' ')} {one.name}"
            if one.role in TYPED:
                can[f"type {place}"] = f"type into {what}"
            else:
                can[f"click {place}"] = f"click {what}"
        x, y = (side / 2 for side in info.screen.size)
        can.update({line.format(x=x, y=y): what for line, what in ALWAYS.items()})
        lines = {str(n): line for n, line in enumerate(can, 1)}
        choices = {n: can[line] for n, line in lines.items()}
        picked = await info.choose(self.picks, f"{info.told()}\nWhat is to be done next?", choices)
        if picked.failed:
            raise NoAnswer(picked.why)
        if picked.said is None:
            return
        line = lines[picked.said]
        if line == "done":
            line += " " + await self.words(info, "The task is done. Write what the user is told")
        elif line.startswith("type "):
            words = await self.words(info, f"Next: {can[line]}. Write the words that go into it")
            line += " " + words.replace("\\", "\\\\").replace("\n", "\\n")
        yield line

    async def words(self, info, what):
        question = f"{info.told()}\n{what}, and nothing else."
        return (await info.write(self.writes, Request.about(question, info.screen.picture))).strip()
