"""One model works, and another looks now and then and tells it what to do better."""

import asyncio

from realtime_team import *


class Coach(Team):
    id = "coach"
    title = {"en": "A coach beside the main model", "zh-Hans": "主模型旁边有个教练"}
    info = {"en": "It looks now and then, and tells the main one what to do better.", "zh-Hans": "隔一会儿看一眼，告诉主模型怎样做得更好。"}

    worker = member(
        {"en": "Main model", "zh-Hans": "主模型"},
        {"en": "Looks at the screen, clicks and types.", "zh-Hans": "看屏幕、点击、打字。"},
    )
    coach = model(
        {"en": "Coach", "zh-Hans": "教练"},
        {"en": "Is sent a picture of the screen each time it looks.", "zh-Hans": "每次看都会收到一张截图。"},
    )
    every_s = seconds(
        {"en": "Look every", "zh-Hans": "多久看一次"},
        {"en": "How often it looks.", "zh-Hans": "隔这么久看一眼。"},
        default=10, min=1, max=600,
    )

    def config(self):
        return TeamConfig(takes=["live+persistent"])

    async def run(self, cx, goal):
        self.task = [goal.what, *goal.user[1:]]
        job = cx.work(self.worker, goal)
        coaching = asyncio.create_task(self.coaches(cx, job))
        done = await job
        coaching.cancel()
        return done

    def told(self, cx, words):
        self.task.append(words.text)
        cx.pass_on(words)

    async def coaches(self, cx, job):
        async for screen in cx.every(self.every_s, until=job):
            question = (
                f"Somebody works at this computer on a task: {' '.join(self.task)}\n"
                "What should they do differently? One sentence, or OK when all is well."
            )
            try:
                advice = await cx.write(self.coach, screen, question)
            except NoAnswer:
                continue
            if advice.strip().rstrip(".") != "OK":
                job.tell(advice)
