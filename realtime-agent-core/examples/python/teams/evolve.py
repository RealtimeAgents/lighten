"""Several models write policies for the same thing, each its own, and none sees what the others wrote.
They take turns: a model's policy plays, and the model looks on and makes it better. After the turns the
best policy of all, by its score, plays on.

For what can be played again and again, such as a game. The first policy of one and the same model is
now good and now poor, so three tries of one model are worth it too. SIGame compared this on 170 games:
the best of four that worked apart did better than four that reviewed each other. It needs the switch
for policies in Settings, on the page Policies."""

import asyncio
import math

from realtime_team import *

#: What each is told besides the instructions of the built-in way.
TURNS = (
    "Several write policies for this in turns, each its own, and the one with the best `score` is kept. So "
    "return as `score` what the task itself counts, such as the points on the screen, and no measure of your "
    "own: the scores are compared, less what the game had when your turn began. In your next turn your best "
    "policy goes on, with a new state."
)


class Line:
    """The policies of one model: the best of them, and how many points it made itself."""

    def __init__(self, writer):
        self.writer = writer
        #: By their revisions.
        self.sources = {}
        self.reached, self.best = -math.inf, None
        #: What it found out, until it goes into its policy with a change.
        self.learned = ()

    def saw(self, running):
        self.sources[running.revision] = running.source
        if self.reached == -math.inf:
            self.best = running.source
        began = math.inf
        for one in running.tried:
            # What the game had when its turn began is another's.
            began = min(began, one.began)
            if one.best - began > self.reached:
                self.reached, self.best = one.best - began, self.sources[one.revision]


class Evolve(Team):
    id = "evolve"
    title = {"en": "Several write policies, and the best one plays", "zh-Hans": "几个模型写策略，最好的上场"}
    info = {"en": "For games. Each improves its own, in turns. Policies have to be on, below.", "zh-Hans": "玩游戏用。几个轮流改自己写的策略。下面的“策略”要打开。"}

    worker = member(
        {"en": "Main model", "zh-Hans": "主模型"},
        {"en": "Clicks and types, and says when a policy is needed.", "zh-Hans": "点击、打字，需要策略时说一声。"},
    )
    writers = models(
        {"en": "Who writes policies", "zh-Hans": "谁写策略"},
        {"en": "Each by itself. One model can be there several times.", "zh-Hans": "各写各的。同一个模型可以放几次。"},
    )
    turns = count(
        {"en": "Turns for each", "zh-Hans": "每个轮几次"},
        default=3, min=1, max=50,
    )
    turn_s = seconds(
        {"en": "Length of a turn", "zh-Hans": "一次多久"},
        {"en": "How long its policy plays.", "zh-Hans": "它的策略玩这么久。"},
        default=120, min=1, max=3600,
    )
    longest = count(
        {"en": "Most it may write", "zh-Hans": "最多写多长"},
        {"en": "In tokens. A whole policy is long.", "zh-Hans": "按 token 算。一整个策略很长。"},
        default=16000, min=1000,
    )
    page = [
        {"title": {"en": "Models", "zh-Hans": "模型"}, "items": [{"param": "worker"}, {"param": "writers"}]},
        {"title": {"en": "Turns", "zh-Hans": "轮流"}, "items": [{"param": "turns"}, {"param": "turn_s"}, {"param": "longest"}]},
    ]

    #: What the main model wants a policy for, while there is to be one, and whose turn it is.
    wanted = line = None
    #: Why the one whose turn it is wrote none.
    no_use = None

    def config(self):
        return TeamConfig(takes=["live+persistent"], blocks=["policy"])

    async def think(self, info):
        running = info.policy
        if not self.wanted:
            async for step in self.worker.think(info):
                if step.verb == "policy":
                    self.wanted, running = step.words or info.goal, None
                    await info.look()
                    break
                yield step
            else:
                return
            self.lines, self.line = [Line(one) for one in self.writers], None
            # After the turns, that of the best.
            self.left = [*self.lines * self.turns, None]
        if self.line is None:
            await asyncio.gather(*[self.begins(info, line) for line in self.lines])
        elif running:
            self.line.saw(running)
        if self.line is None or self.no_use or running and self.is_over(running):
            if not self.left:
                info.note(f"The policy for `{self.wanted}` is over: {self.no_use or running.ended}")
                self.wanted = None
                return
            if running and running.ended is None:
                yield stop_policy("its turn is over")
            self.line = self.left.pop(0) or max(self.lines, key=lambda line: line.reached)
            self.no_use = running = None
            if self.line.best:
                yield policy(self.line.best)
                return
        answer = await self.look(info, self.line, running)
        if answer.step:
            yield answer.step
            what, value = answer.step.policy
            if what == "stop" and not running:
                self.no_use = value or "no policy is of use here"
        await info.policy_said(within_s=answer.again_s or 0)

    def is_over(self, running):
        """This turn. The last one ends with its policy."""
        return running.ended is not None or self.left and running.ran_s > self.turn_s

    async def begins(self, info, line):
        """All write their first policy at once, before the first turn."""
        try:
            answer = await self.look(info, line, None)
        except NoAnswer:
            return  # It is asked again in its turn.
        if answer.step and answer.step.verb == "policy":
            _, line.best = answer.step.policy

    async def look(self, info, line, running):
        now = running.text if running else "There is no policy of yours yet: write it."
        text = f"{info.told()}\nThe policies are for this: {self.wanted}\n{TURNS}\n\n{now}"
        pictures = running.pictures if running else ()
        shown = [Turn("user", [info.screen.picture, *pictures, text])]
        asked = Request(await info.policy_writing(), shown, self.longest)
        answer = await info.on_policy(line.writer, asked, learned=line.learned)
        line.learned = answer.learned
        return answer
