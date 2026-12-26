"""One model with a memory and a view that are written in this file, to begin your own from: it is
shown every step that changed something, however long ago, and the place around the pointer enlarged.

Both are in the menus of other teams too, once this file may run."""

from realtime_team import *


class WithParts(Team):
    id = "with-parts"
    title = {"en": "A memory and a view of one's own", "zh-Hans": "自己写的记忆和看法"}
    info = {"en": "One model with the two parts of this file.", "zh-Hans": "一个模型，用这个文件里写的两个部分。"}

    worker = model(
        {"en": "Main model", "zh-Hans": "主模型"},
        {"en": "Looks at the screen, clicks and types.", "zh-Hans": "看屏幕、点击、打字。"},
    )

    def __init__(self, **values):
        super().__init__(**values)
        self.one = Model(self.worker, memory=WhatChanged(), view=AroundPointer())

    def config(self):
        return TeamConfig(takes=["live+persistent"], blocks=[])

    async def think(self, info):
        async for step in self.one.think(info):
            yield step


class WhatChanged(Memory):
    id = "what_changed"
    title = {"en": "Every step that changed something", "zh-Hans": "有变化的每一步"}
    info = {"en": "However long ago it was, and the last few whatever came of them.", "zh-Hans": "不管过了多久都告诉它；最近几步不管有没有变化都说。"}

    last = count(
        {"en": "The last few", "zh-Hans": "最近几步"},
        {"en": "So many are told in any case.", "zh-Hans": "这么多步总会告诉它。"},
        default=6, min=1, max=50,
    )

    async def give(self, info, model):
        long_ago = [step for step in info.steps[: -self.last] if step.changed]
        steps = [*long_ago, *info.steps[-self.last :]]
        # Told as usual, with points as this model writes them.
        return await super().give(info.but(steps=steps), model)


class AroundPointer(View):
    id = "around_pointer"
    title = {"en": "The screen, and enlarged what is around the pointer", "zh-Hans": "整个屏幕，再放大鼠标周围"}
    info = {"en": "For small things that a model reads badly on a picture of the whole screen.", "zh-Hans": "整张截图上看不清的小东西，这样看得清。"}

    size = count(
        {"en": "How large a part", "zh-Hans": "放大多大一块"},
        {"en": "Its width in pixels of the picture.", "zh-Hans": "在截图上的宽度，按像素算。"},
        default=300, min=50, max=1000,
    )

    async def show(self, info, model):
        usual = await super().show(info, model)
        if info.screen.pointer is None:
            return usual
        size = min(self.size, *info.screen.size)
        sides = zip(info.screen.pointer, info.screen.size)
        x, y = (max(0, min(at - size / 2, side - size)) for at, side in sides)
        what = "And this is the part around the pointer, enlarged. Write points of the whole screenshot.\n"
        return Turn("user", [*usual.parts, what, await info.zoom(x, y, size, size)])
