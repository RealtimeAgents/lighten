"""Works at the desktop, in the background browser and in the terminal at once: before the first step a
model hands out the parts of the task that need no screen, and the main model does the rest meanwhile.

For tasks of several parts, such as: look up what these three books cost, put them into the sheet that is
open, and draw a chart of them. The background browser has to be on (Settings, General), or a command-line
agent has to be there (Settings, Models); without them it works like one model."""

import re

from realtime_team import *

SPLIT = (
    "Do not act now. Somebody else works on the screen. You only say which parts of the task the helpers "
    "you were told of can do meanwhile, in the background browser or in a terminal. Write one line for each "
    "such part: `job NAME: WORK`. The helper gets nothing but WORK: so say all in it that it needs, and what "
    "to answer with. Leave out what needs the screen or a window that is open there, what has to wait for "
    "another part, and what is under way already. When there is nothing for them, write only: none"
)
#: However it is marked: "- job browser: …", "1. `job browser: …`".
JOB = re.compile(r"[\W\d]*(job\s.+)", re.IGNORECASE)


class ThreePlaces(Team):
    id = "three-places"
    title = {"en": "Desktop, browser and terminal at once", "zh-Hans": "桌面、浏览器、终端一起干"}
    info = {"en": "What needs no screen goes to the background browser and the coding agents, while the main model works at the desktop.", "zh-Hans": "不用看屏幕的部分交给后台浏览器和写代码的帮手，主模型同时在桌面上干活。"}

    worker = member(
        {"en": "Main model", "zh-Hans": "主模型"},
        {"en": "Looks at the screen, clicks and types.", "zh-Hans": "看屏幕、点击、打字。"},
    )
    planner = model(
        {"en": "Who hands out the parts", "zh-Hans": "谁来分活"},
        {"en": "Is asked once, before the first step. It may be the main model too.", "zh-Hans": "开始前问它一次。也可以就用主模型。"},
    )

    handed_out = False

    def config(self):
        return TeamConfig(takes=["live+persistent"], blocks=["cli_agents"])

    async def think(self, info):
        if not self.handed_out:
            asked = await info.asked_as(self.planner)
            # The instructions have this line only where there is somebody to hand work to.
            if "job NAME: WORK" in asked.system:
                try:
                    async for line in info.lines(self.planner, asked.request(add=SPLIT)):
                        if job := JOB.match(line):
                            yield job[1]
                except NoAnswer:
                    pass  # The main model can hand out work too.
            self.handed_out = True
        async for step in self.worker.think(info):
            yield step
