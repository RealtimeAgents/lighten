"""The main model works as it does alone. Where it asks for a policy, code that acts by itself, another
writes it and looks on while it runs: again and again it says go on, changes it or ends it.

For what moves faster than a model can answer, such as a game. The app does the same by itself. Change here
how often it looks (`think`), what it is shown (`shown`) or who writes. They
are switched on in Settings, on the page Policies."""

from realtime_team import *


class LookOn(Team):
    id = "look-on"
    title = {"en": "A policy acts, and a model looks on", "zh-Hans": "策略动手，模型在旁边看"}
    info = {"en": "For what moves fast. Another model writes it. Policies have to be on, below.", "zh-Hans": "画面动得快时用。策略由另一个模型写。下面的“策略”要打开。"}

    worker = member(
        {"en": "Main model", "zh-Hans": "主模型"},
        {"en": "Clicks and types, and says when a policy is needed.", "zh-Hans": "点击、打字，需要策略时说一声。"},
    )
    writer = model(
        {"en": "Who writes the policy", "zh-Hans": "谁写策略"},
        {"en": "Is sent the screen each time it looks.", "zh-Hans": "每次看都会收到屏幕。"},
    )
    every_s = seconds(
        {"en": "Look again after", "zh-Hans": "隔多久再看"},
        {"en": "Or when it says so itself.", "zh-Hans": "它自己说要看时也看。"},
        none={"en": "As soon as it has answered", "zh-Hans": "答完马上看"}, max=600,
    )
    longest = count(
        {"en": "Most it may write", "zh-Hans": "最多写多长"},
        {"en": "In tokens. A whole policy is long.", "zh-Hans": "按 token 算。一整个策略很长。"},
        default=16000, min=1000,
    )
    page = [
        {"title": {"en": "Models", "zh-Hans": "模型"}, "items": [{"param": "worker"}, {"param": "writer"}]},
        {"title": {"en": "Looking on", "zh-Hans": "在旁边看"}, "items": [{"param": "every_s"}, {"param": "longest"}]},
    ]
    wanted = None  # what the main model asked a policy for
    learned = ()  # what the writer found out, until it goes into the policy with a change

    def config(self):
        return TeamConfig(takes=["live+persistent"], blocks=["policy"])

    async def think(self, info):
        running = info.policy
        if self.wanted and running and running.ended is not None:
            self.is_over(info, running.ended)
        if not self.wanted:
            running = None
            async for step in self.worker.think(info):
                if step.verb == "policy":
                    self.wanted = step.words or info.goal
                    await info.look()
                    break
                yield step
            else:
                return
        asked = Request(await info.policy_writing(), [Turn("user", self.shown(info, running))], self.longest)
        answer = await info.on_policy(self.writer, asked, learned=self.learned)
        self.learned = answer.learned
        if answer.step:
            yield answer.step
            what, value = answer.step.policy
            if what == "stop":
                self.is_over(info, value)
        await info.policy_said(within_s=answer.again_s or self.every_s or 0)

    def shown(self, info, running):
        now = running.text if running else "There is no policy yet: write it."
        text = f"{info.told()}\nThe policy is for this: {self.wanted}\n\n{now}"
        return [info.screen.picture, *(running.pictures if running else ()), text]

    def is_over(self, info, why):
        info.note(f"The policy for `{self.wanted}` is over: {why}")
        self.wanted = None
