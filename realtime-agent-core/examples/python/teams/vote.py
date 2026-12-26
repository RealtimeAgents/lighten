"""Before a task is over, several models look at the screen, and enough of them have to say that it
is done. Otherwise the main one is sent back."""

from realtime_team import *


class Vote(Team):
    id = "vote"
    title = {"en": "Several look before a task is over", "zh-Hans": "任务结束前，几个模型一起看"}
    info = {"en": "When too few of them say that it is done, the main model goes on.", "zh-Hans": "说做完了的不够多，主模型就接着做。"}

    worker = member(
        {"en": "Main model", "zh-Hans": "主模型"},
        {"en": "Looks at the screen, clicks and types.", "zh-Hans": "看屏幕、点击、打字。"},
    )
    judges = models(
        {"en": "Who looks", "zh-Hans": "谁来看"},
        {"en": "Each is sent a picture of the screen.", "zh-Hans": "每个都会收到一张截图。"},
    )
    need = count(
        {"en": "Votes it needs", "zh-Hans": "要几票"},
        {"en": "How many have to say that it is done.", "zh-Hans": "几个说做完了才算做完。"},
        default=2, min=1,
    )
    page = [
        {"title": {"en": "Models", "zh-Hans": "模型"}, "items": [{"param": "worker"}, {"param": "judges"}]},
        {"title": {"en": "The vote", "zh-Hans": "投票"}, "items": [{"param": "need"}]},
    ]

    def config(self):
        return TeamConfig(takes=["live+persistent"])

    async def run(self, cx, goal):
        self.task = [goal.what, *goal.user[1:]]
        what = goal.what
        need = min(self.need, len(self.judges))
        for _ in range(5):
            done = await cx.work(self.worker, what)
            if not done.ok:
                return done
            screen = await cx.screen()
            question = f"Is this done? {' '.join(self.task)}"
            answer = await cx.ask(Votes(self.judges, need), screen, question)
            if answer:
                return done
            what = f"{goal.what}\n\nIt is not done yet: {answer.why}"
        return Done.no(f"after five times it was still not done: {answer.why}")

    def told(self, cx, words):
        self.task.append(words.text)
        cx.pass_on(words)
