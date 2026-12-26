"""A large model writes a list of steps ahead, also for screens that are not there yet, and a quick one
does them as they are written: it finds each thing once it shows, and waits for it.

For tasks whose way is known, such as a menu, then a dialog, then a button: no look of the large
model is waited for in between."""

import asyncio
import re

from realtime_team import *

AHEAD = (
    "This time write the steps ahead: all that you can foresee, one a line, also those on screens that "
    "are not there yet. Somebody else finds each thing when it shows, and waits for it. So write no "
    "numbers of controls and no points, only what it is, by the label it has or will have, and what to do: "
    "`(Send button) click`, `(Search box) type weather in Austin\\n`. End the list where you have to see "
    "the screen to know what comes next: you are asked again then. When the screenshot shows that the "
    "task is finished, write only `done` and your answer to the user."
)
#: `(Send button) click`, also as an item of a list.
NAMED = re.compile(r"[\s`]*(?:[-*]|\d+[.)])?[\s`]*\((.+?)\)\s*(\w+)(.*)")


class ListAndDoer(Team):
    id = "list-and-doer"
    title = {"en": "One writes a list, another does it", "zh-Hans": "一个列步骤，一个照着做"}
    info = {"en": "The list goes on to screens that are not there yet, and each step waits for its thing.", "zh-Hans": "步骤可以写到还没出现的画面，每一步等到要找的东西出现再做。"}

    planner = model(
        {"en": "Main model", "zh-Hans": "主模型"},
        {"en": "Writes the list of steps.", "zh-Hans": "把步骤列出来。"},
    )
    finds = finder(
        {"en": "Who finds each thing", "zh-Hans": "谁来找每样东西"},
        {"en": "Says where on the screen the thing is, once it is there.", "zh-Hans": "东西出现以后，说它在屏幕的哪里。"},
    )
    patience_s = seconds(
        {"en": "Wait at most", "zh-Hans": "最多等"},
        {"en": "For a thing to show. Then the main model looks.", "zh-Hans": "等东西出现。等不到就由主模型来看。"},
        default=10, min=1,
    )

    def config(self):
        return TeamConfig(takes=["live+persistent"], blocks=[])

    async def think(self, info):
        asked = await info.asked_as(self.planner)
        todo = asyncio.Queue()

        async def plans():
            try:
                async for line in info.lines(self.planner, asked.request(add=AHEAD)):
                    todo.put_nowait(line)
            finally:
                todo.put_nowait(None)

        planning = asyncio.create_task(plans())
        try:
            while (line := await todo.get()) is not None:
                named = NAMED.match(line)
                if named:
                    what, verb, rest = named.groups()
                    # `double click`, or a full stop.
                    rest = "" if rest.strip(" .`").lower() in ("", "click") else rest
                    place = await self.there(info, what)
                    if place is None:
                        info.note(f"{what} did not show in {self.patience_s:g} seconds.")
                        return
                    if verb.lower() == "type":
                        yield f"({what}) click {place}"
                        line = f"type{rest}"
                    else:
                        line = f"({what}) {verb} {place}{rest}"
                yield line
            await planning
        finally:
            planning.cancel()

    async def there(self, info, what):
        """Where it is, once it is there."""

        async def shows():
            # The step before may bring another screen.
            await info.settled()
            await info.look()
            while not (at := await self.finds.find(info, what)):
                await info.changed()
            return f"{at[0]:.0f} {at[1]:.0f}"

        try:
            return await asyncio.wait_for(shows(), self.patience_s)
        except asyncio.TimeoutError:
            return None
