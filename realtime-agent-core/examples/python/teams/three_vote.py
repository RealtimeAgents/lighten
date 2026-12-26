"""Several models look at the screen, each by itself, and say what to do next. What enough of them say
is done. When too few agree, nothing is done, and each hears what the others said before it looks again.

For tasks where a wrong click costs more than time: every step is a request to each of them. A voter
can be another team too."""

import asyncio
import math
import re

from realtime_team import *

#: Where a line says that it is for: the control's number, or a point.
PLACE = re.compile(r'\s*(?:#\d+(?:\s*"[^"]*")?|[\d.]+[\s,]+[\d.]+)')
#: Two points so many pixels from each other are the same place, where no control is known.
NEAR = 20
#: Commands that are no action, and are voted on too. Whatever else is no action is left out.
OTHERS = ("done", "fail", "ask", "find", "zoom", "recent")


class ThreeVote(Team):
    id = "three-vote"
    title = {"en": "Several vote on the next step", "zh-Hans": "几个模型投票定下一步"}
    info = {"en": "Each says by itself what is next, and what enough of them say is done.", "zh-Hans": "各说各的下一步，够多的模型说一样的才做。"}

    voters = members(
        {"en": "Who votes", "zh-Hans": "谁来投票"},
        {"en": "Each looks at the screen and says what it would do.", "zh-Hans": "每个都看屏幕，说自己会怎么做。"},
    )
    need = count(
        {"en": "Votes it needs", "zh-Hans": "要几票"},
        {"en": "How many have to say the same. If they disagree, nothing is done, and each looks again and is told what the others said.", "zh-Hans": "几个说一样的才算数。说法不一样就先不动，让每个模型知道别人怎么说，再看一遍。"},
        default=2, min=1, max_of="voters",
    )

    apart = ()

    def config(self):
        return TeamConfig(takes=["live+persistent"], blocks=[])

    async def think(self, info):
        heard = info.but(notes=[*info.notes, *self.apart])
        said = await asyncio.gather(*[self.says(one, heard) for one in self.voters])
        away = [steps for steps in said if isinstance(steps, NoAnswer)]
        said = [steps for steps in said if not isinstance(steps, NoAnswer)]
        if not said:
            raise NoAnswer("none of them answered") from away[0]
        self.apart, at = (), 0
        while True:
            left = [steps for steps in said if len(steps) > at]
            agree = [[other for other in left if same(one[at], other[at])] for one in left]
            most = max(agree, key=len, default=[])
            if len(most) < self.need:
                break
            said = most
            yield most[0][at][0]
            at += 1
        if at == 0:
            each = "; ".join(steps[0][0].line if steps else "no command" for steps in said)
            self.apart = [f"You vote with others, and nothing was done, for you did not agree: {each}"]

    async def says(self, one, info):
        """Its steps, each with what it comes down to, or why it does not answer."""
        try:
            steps = await whole(one.think(info))
        except NoAnswer as why:
            return why
        said = []
        for step in steps:
            means = await info.means(step)
            if means or step.verb in OTHERS:
                said.append((step, self.does(step, means), means))
        return said

    def does(self, step, means):
        """What it does, in words that do not say where."""
        if step.verb in ("done", "fail", "ask"):
            return step.verb
        rest = re.sub(r"^\s*(\(.*?\))?\W*\w+", "", step.line)
        if means and means["point"]:
            rest = PLACE.sub("", rest, count=1)
        return step.verb, *rest.split()


def same(one, other):
    """Whether two steps do the same, however each model writes it."""
    (_, does, means), (_, its, its_means) = one, other
    if does != its:
        return False
    point, its_point = (each and each["point"] for each in (means, its_means))
    if not point or not its_point:
        return point == its_point
    if means["control"] and its_means["control"]:
        return means["control"]["number"] == its_means["control"]["number"]
    return math.dist(point, its_point) <= NEAR
