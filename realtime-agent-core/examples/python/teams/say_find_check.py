"""Three models share each step: one says what to do and to what, one finds where that is on the
screen, and one compares the screen before and after and says whether it worked.

For a main model that knows what to do and points badly, with a small one that points well, which may
run on your own computer."""

from realtime_team import *


class SayFindCheck(Team):
    id = "say-find-check"
    title = {"en": "One says what, one finds it, one checks", "zh-Hans": "一个说做什么，一个找，一个查"}
    info = {"en": "For a main model that knows what to do and points badly.", "zh-Hans": "主模型知道做什么，但指不准位置时用。"}

    worker = model(
        {"en": "Main model", "zh-Hans": "主模型"},
        {"en": "Says what to do next, and to what.", "zh-Hans": "说下一步做什么、对什么做。"},
    )
    finds = finder(
        {"en": "Who finds it", "zh-Hans": "谁来找"},
        {"en": "Says where on the screen the thing is that was named.", "zh-Hans": "说那样东西在屏幕的哪里。"},
    )
    checks = judge_model(
        {"en": "Who checks", "zh-Hans": "谁来查"},
        {"en": "Compares the screen before and after each action.", "zh-Hans": "每一步前后的画面对比着看。"},
    )

    def __init__(self, **values):
        super().__init__(**values)
        self.one = Model(self.worker, finder=self.finds)

    def config(self):
        return TeamConfig(takes=["live+persistent"], blocks=[])

    async def think(self, info):
        before = info.screen.picture
        async for step in self.one.think(info):
            yield step
            if not await info.means(step):
                continue
            await info.settled()
            after = (await info.newest()).picture
            question = (
                f"On this computer somebody did this: {step.line}\n"
                "The first picture is from before it, the second from after. Did it do what it was for?"
            )
            answer = await info.yes(self.checks, question, before, after)
            if answer.said == "no":
                info.note(f"`{step.line}` did not work: {answer.why}")
            # What comes next is to be said for the new screen.
            return
