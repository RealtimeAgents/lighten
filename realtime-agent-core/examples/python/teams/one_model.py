"""One model does the work, as it does alone, and each part of it is yours to choose: what it is told
of what was before, what it is shown of the screen, who finds a place and who says that the task is
done. A second model goes on when the first cannot be reached.

To begin an experiment from: change one of these, here or in a file, and all else stays."""

from realtime_team import *


class OneModel(Team):
    id = "one-model"
    title = {"en": "One model, with parts of your choice", "zh-Hans": "一个模型，各部分自己挑"}
    info = {"en": "What it remembers and sees, who finds a place and who says that it is done.", "zh-Hans": "记住什么、看到什么、谁找位置、谁说做完了，都能选。"}

    worker = model(
        {"en": "Main model", "zh-Hans": "主模型"},
        {"en": "Looks at the screen, clicks and types.", "zh-Hans": "看屏幕、点击、打字。"},
    )
    backup = model(
        {"en": "Second model", "zh-Hans": "第二个模型"},
        {"en": "Goes on when the first does not answer.", "zh-Hans": "第一个不回答时，由它接着做。"},
        none={"en": "None", "zh-Hans": "不用"},
    )
    memory = memory(
        {"en": "Memory", "zh-Hans": "记忆"},
        {"en": "What it is told of what was before.", "zh-Hans": "告诉它之前发生过什么。"},
    )
    view = view(
        {"en": "View", "zh-Hans": "看法"},
        {"en": "What it is shown of the screen.", "zh-Hans": "给它看屏幕的什么。"},
    )
    finder = finder(
        {"en": "Finder", "zh-Hans": "找位置"},
        {"en": "Who finds the place of what it names.", "zh-Hans": "它说出名字，由谁去找位置。"},
    )
    judge = judge(
        {"en": "Judge", "zh-Hans": "裁判"},
        {"en": "Who looks whether it is so when it says that the task is done.", "zh-Hans": "它说做完了，由谁来看是不是真的。"},
    )

    def __init__(self, **values):
        super().__init__(**values)
        self.one = Model(
            self.worker, self.memory, self.view, finder=self.finder, judge=self.judge, backup=self.backup
        )

    def config(self):
        return TeamConfig(takes=["live+persistent"], blocks=["policy", "cli_agents"])

    async def think(self, info):
        async for step in self.one.think(info):
            yield step
