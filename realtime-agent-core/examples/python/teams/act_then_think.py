"""One model does both: it acts quickly, without thinking, for a few steps, and then stops to think:
what came of them, is the task done, what is next. It thinks sooner when a step comes to nothing.

For a model that can answer with and without thinking first: most steps take a second, and it still
notices when it is on the wrong way."""

import re

from realtime_team import *

THINK = (
    "Do not act now: think. Look at the screenshot and at what came of your last steps. When the task is "
    "finished and the screenshot shows it, write `done` and your answer to the user. When it cannot be "
    "done in any way, write `fail` and why. Otherwise write `plan:`, and after it how far you are, what did "
    "not work and why, and what you do next, in at most five short lines."
)
#: However it is marked: `Done.`, `**done** Sent`.
ENDS = re.compile(r"^\W*(done|fail)\b\W*", re.IGNORECASE | re.MULTILINE)
PLAN = re.compile(r"^\W*plan\b", re.IGNORECASE | re.MULTILINE)


class ActThenThink(Team):
    id = "act-then-think"
    title = {"en": "Acts first, thinks after", "zh-Hans": "先动手，再想"}
    info = {"en": "One model acts quickly for a few steps, then looks at what came of them and plans.", "zh-Hans": "一个模型先快速做几步，再看做成什么样、想下一步。"}

    worker = model(
        {"en": "Main model", "zh-Hans": "主模型"},
        {"en": "Looks at the screen, clicks and types.", "zh-Hans": "看屏幕、点击、打字。"},
    )
    most = count(
        {"en": "Steps before it thinks", "zh-Hans": "做几步想一次"},
        default=12, min=1, max=40,
    )

    plan = None
    acted = 0

    def __init__(self, **values):
        super().__init__(**values)
        self.quick = Model(self.worker, effort="none")

    def config(self):
        return TeamConfig(takes=["live+persistent"], blocks=[])

    async def think(self, info):
        last = info.steps[-1] if self.acted else None
        if self.acted < self.most and not (last and (not last.ran or last.changed is False)):
            notes = [*info.notes, f"What you thought last: {self.plan}"] if self.plan else info.notes
            before = self.acted
            async for step in self.quick.think(info.but(notes=notes)):
                # Whether it is done is not said without thinking.
                if step.verb in ("done", "fail"):
                    break
                self.acted += 1
                yield step
            if self.acted > before:
                return
        self.acted = 0
        asked = await info.asked_as(self.worker)
        self.plan = (await info.write(self.worker, asked.request(add=THINK, effort="low"))).strip()
        ends = ENDS.search(self.plan)
        if ends and not PLAN.search(self.plan):
            yield f"{ends[1].lower()} {self.plan[ends.end() :]}"
