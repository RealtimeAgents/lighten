"""One model plans and acts. A small, quick one judges beside it: it ends the task as soon as the
screen shows that it is done, has you asked before a step that cannot be undone, and stops a plan
that the screen has overtaken.

For quick work with a main model that takes its time. The judge is asked at every step, so take one
that answers in a fraction of a second."""

import asyncio
from dataclasses import replace

from realtime_team import *

RISKY = (
    "Somebody works at this computer for its user and is about to do this: {line}\n"
    "Does it send something to other people, pay, delete for good or overwrite what cannot be restored?"
)
OLD = (
    "Somebody works at this computer on a task: {task}\n"
    "Looking at the first picture they decided to do this: {line}\n"
    "The second picture is the screen now. Has it changed so that this would be wrong or no longer needed?"
)


class JudgeBeside(Team):
    id = "judge-beside"
    title = {"en": "A quick judge beside the main model", "zh-Hans": "主模型旁边有个快的裁判"}
    info = {"en": "It sees when the task is done, when a step is risky and when a plan is out of date.", "zh-Hans": "它看任务做完没有、哪一步有风险、计划过时没有。"}

    worker = member(
        {"en": "Main model", "zh-Hans": "主模型"},
        {"en": "Looks at the screen, clicks and types.", "zh-Hans": "看屏幕、点击、打字。"},
    )
    judge = judge_model(
        {"en": "Judge", "zh-Hans": "裁判"},
        {"en": "Small and quick. You are asked where it cannot tell.", "zh-Hans": "又小又快。它拿不准的，就来问你。"},
    )
    sure = fraction(
        {"en": "How sure it must be that all is done", "zh-Hans": "有多大把握才算做完"},
        default=0.8,
    )

    def config(self):
        return TeamConfig(takes=["live+persistent"], blocks=[])

    async def think(self, info):
        self.task = " ".join([info.goal, *info.said])
        done = asyncio.create_task(self.done(info)) if info.steps else None
        try:
            async for step in unless(self.worker.think(info), done):
                if await info.means(step):
                    risky, old = await asyncio.gather(self.risky(info, step), self.old(info, step))
                    if old:
                        info.note(f"The screen changed before `{step.line}`, so that was not done.")
                        return
                    if risky and not step.ask:
                        step = replace(step, ask=f"May I do this? {step.line}")
                yield step
        finally:
            if done:
                done.cancel()

    async def done(self, info):
        answer = await info.yes(self.judge, f"Does the screen show that all of this is done? {self.task}")
        return bool(answer) and (answer.sure is None or answer.sure >= self.sure)

    async def risky(self, info, step):
        """Also when the judge cannot tell, or does not answer."""
        return (await info.yes(self.judge, RISKY.format(line=step.line))).said != "no"

    async def old(self, info, step):
        now = await info.newest()
        if now.picture == info.screen.picture:
            return False
        question = OLD.format(task=self.task, line=step.line)
        return await info.yes(self.judge, question, info.screen.picture, now.picture)
