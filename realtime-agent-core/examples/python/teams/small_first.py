"""A small model says the next step. When it is sure of it, that is done; when it is not, or when its
last step came to nothing or it does not answer, the large one is asked for this step.

For long tasks with many easy steps: the large model is paid for the hard ones only."""

from realtime_team import *


class SmallFirst(Team):
    id = "small-first"
    title = {"en": "A small model first, the large one when needed", "zh-Hans": "先用小模型，需要时才用大的"}
    info = {"en": "The large one is asked only for the steps the small one is not sure of.", "zh-Hans": "小模型拿不准的步骤，才去问大模型。"}

    large = member(
        {"en": "Main model", "zh-Hans": "主模型"},
        {"en": "Is asked when the small one is not sure.", "zh-Hans": "小模型拿不准时才问它。"},
    )
    small = member(
        {"en": "Small model", "zh-Hans": "小模型"},
        {"en": "Is asked first, at every step.", "zh-Hans": "每一步都先问它。"},
    )
    judge = judge_model(
        {"en": "Who says whether it is sure", "zh-Hans": "谁说它有没有把握"},
        {"en": "Is shown the small one's step and the screen.", "zh-Hans": "会看到小模型的那一步和屏幕。"},
    )
    sure = fraction(
        {"en": "How sure it must be", "zh-Hans": "要有多大把握"},
        default=0.8,
    )

    def config(self):
        return TeamConfig(takes=["live+persistent"], blocks=[])

    async def think(self, info):
        last = info.steps[-1] if info.steps else None
        if not last or (last.ran and last.changed is not False):
            try:
                steps = await whole(self.small.think(info))
            except NoAnswer:
                steps = ()
            if steps and await self.right(info, steps):
                for step in steps:
                    yield step
                return
        async for step in self.large.think(info):
            yield step

    async def right(self, info, steps):
        lines = "\n".join(step.line for step in steps)
        question = f"{info.told()}\nThis is to be done next:\n{lines}\nIs it surely right?"
        answer = await info.yes(self.judge, question)
        return bool(answer) and (answer.sure is None or answer.sure >= self.sure)
