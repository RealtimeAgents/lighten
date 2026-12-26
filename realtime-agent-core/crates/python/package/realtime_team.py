"""Teams of models for Lighten, written in Python.

A file of yours has a :class:`Team`: what Settings asks the user for, and the code that says who
does what. Lighten runs it in a process of its own and brings this module along, so nothing
has to be installed; install it beside your editor only, for its hints (docs/extend/python.md).

    from realtime_team import Done, Team, judge_model, member

    class Coach(Team):
        id = "my-coach"
        title = "A driver and a coach"
        driver = member("Driver")
        coach = member("Coach")
        eyes = judge_model("Eyes")

        async def run(self, cx, goal):
            job = cx.work(self.driver, goal)
            async for screen in cx.changes(until=job):
                if await cx.ask(self.eyes, screen, "Is something about to go wrong?"):
                    await cx.work(self.coach, "Avoid what is about to go wrong")
            return await job

The names mean what they mean in the Rust crate ``ra_core``: ``member``, ``hand`` and ``round``.
What holds for a team there holds here, whatever this code does: a stop never waits for it, no
action goes without a permit of the session's, and each step has its time limit.
"""

from __future__ import annotations

import asyncio
import inspect
import io
import itertools
import json
import os
import selectors
import sys
import threading
import time
import traceback
import types
from contextvars import ContextVar
from dataclasses import dataclass, field, replace
from typing import Any, AsyncIterator, Dict, List, Optional, Sequence, Set, Tuple, Union, get_type_hints

__all__ = [
    "Acted", "Answer", "AskedAs", "Began", "Check", "Control", "Cx", "Done", "Earlier", "Effect",
    "Event", "Failing", "Goal", "Hand", "Info", "Job", "JobStep", "KeptPolicy", "Live", "LiveCall", "LiveCx",
    "LiveTool", "Look", "LookCx", "Looked", "Member", "NoAnswer",
    "OnPolicy", "Param", "Parts", "Past", "Permit", "Place", "Proposal", "Refused", "Remembered", "Reply",
    "Request", "Round", "RoundPlayed", "RoundView", "Running", "Said", "Screen", "Seconds", "Sent", "Step",
    "StepCx", "Stepped", "Team", "TeamConfig", "Tool", "Tried", "Turn", "Votes", "Who", "Words",
    "Worth", "Written", "back", "choice", "count", "flag", "fraction", "go_on", "judge_model", "member",
    "members", "model", "models", "number", "ordered_models", "patch", "picture_model", "policy",
    "seconds", "stop_policy", "take_policy", "text",
]  # fmt: skip

#: What the two processes speak. It goes up when one could misunderstand the other.
PROTOCOL = 1


class Refused(Exception):
    """Something was not done, and why. A step of a :class:`Hand` may raise it too: its action is
    not sent, and the model reads why."""


class NoAnswer(Exception):
    """A model gave no answer, and why. A step that lets it through counts as one that took too
    long, and work as work that failed. One of your own says what it is for with ``raise
    NoAnswer("...") from why``: then the task still waits for a network, say, that is not there."""

    #: How the request failed, as the app says it; none of one that you raise.
    _failure: Optional[Dict[str, Any]] = None


# ---- what Settings asks for ----


#: Words for the user: a text, or one for each language, ``{"en": "Coach", "zh-Hans": "教练"}``.
Text = Union[str, Dict[str, str]]


@dataclass
class Param:
    """A value the user fills in, as an attribute of a :class:`Team`: the instance has the value,
    or None for one that may be left out and was. The functions below make one of each kind."""

    kind: str
    title: Text
    info: Text = ""
    default: Any = None
    #: The word for leaving it out. With it the value is optional.
    none: Optional[Text] = None
    min: Optional[float] = None
    max: Optional[float] = None
    #: The name of a list beside it: it takes no more than there are in that one, votes of voters.
    max_of: Optional[str] = None
    choices: Sequence[str] = ()
    #: Of the kind "part", which one: "memory", "view", "finder" or "judge".
    of: Optional[str] = None


class Who(str):
    """Whoever does a part of the work: the name to give it work by."""

    #: The name of its model, to ask that one something with :meth:`Cx.ask`. None when the user picked
    #: another team for this part: ask a model that has a value of its own.
    model: Optional[str] = None
    #: That team, when it is one that thinks (:meth:`Team.think`).
    team: Optional[Team] = None
    #: What the user wrote for this one of several (:func:`members`). It goes with whatever the
    #: model is asked by this name.
    instruction: str = ""

    def think(self, info: Info) -> AsyncIterator[Step]:
        """The next steps as whoever stands here says them, for a :meth:`Team.think`: a model
        thinks as the part ``Model`` does, a team as it does."""
        return _given(self.team or Model(self.model), info.for_one(self))


def member(title: Text, info: Text = "", **more: Any) -> Any:
    """Who does a part of the work: a model the user picks, or another team, which is one
    member here all the same. The value is a :class:`Who`. With ``live=True`` it may be a Live
    model too, which works in a session of its own that stays open."""
    return Param("any_model" if more.pop("live", False) else "member", title, info, **more)


def members(title: Text, info: Text = "", **more: Any) -> Any:
    """Several of them, each with a name the user gives it, and an instruction if they like. The
    value is a list of :class:`Who`."""
    return Param("members", title, info, **more)


def model(title: Text, info: Text = "", **more: Any) -> Any:
    """A model, to ask with :meth:`Cx.write` or :meth:`StepCx.ask`."""
    return Param("model", title, info, **more)


def picture_model(title: Text, info: Text = "", **more: Any) -> Any:
    """A model that is asked about pictures of the screen."""
    return Param("picture_model", title, info, **more)


def judge_model(title: Text, info: Text = "", **more: Any) -> Any:
    """A model that answers yes or no, or which of a few, about a picture: for :meth:`Cx.ask`."""
    return Param("judge_model", title, info, **more)


def models(title: Text, info: Text = "", **more: Any) -> Any:
    """Several models, as a list."""
    return Param("models", title, info, **more)


def ordered_models(title: Text, info: Text = "", **more: Any) -> Any:
    """Several models whose order counts, each once."""
    return Param("ordered_models", title, info, **more)


def count(title: Text, info: Text = "", **more: Any) -> Any:
    return Param("count", title, info, **more)


def seconds(title: Text, info: Text = "", **more: Any) -> Any:
    return Param("seconds", title, info, **more)


def fraction(title: Text, info: Text = "", **more: Any) -> Any:
    """From 0 to 1."""
    return Param("fraction", title, info, **more)


def number(title: Text, info: Text = "", **more: Any) -> Any:
    return Param("number", title, info, **more)


def flag(title: Text, info: Text = "", **more: Any) -> Any:
    return Param("flag", title, info, **more)


def choice(title: Text, info: Text = "", **more: Any) -> Any:
    """One of ``choices``."""
    return Param("enum", title, info, **more)


def text(title: Text, info: Text = "", **more: Any) -> Any:
    """One line."""
    return Param("text", title, info, **more)


# ---- members ----


@dataclass(frozen=True)
class Goal:
    """What a member is to do."""

    #: In the words of whoever gives the work: the user's own for the outermost member.
    what: str
    #: The user's own words: the task, and what they said since. The session puts them in,
    #: whoever wrote the rest.
    user: Tuple[str, ...] = ()


@dataclass(frozen=True)
class Done:
    """What came of some work."""

    #: It is done; otherwise it failed, was stopped or was never begun.
    ok: bool
    text: str

    @staticmethod
    def yes(text: str) -> Done:
        return Done(True, text)

    @staticmethod
    def no(why: str) -> Done:
        return Done(False, why)


@dataclass
class Words:
    """Words that come to a member at work."""

    text: str
    #: The member whose words they are; None for the user's.
    by: Optional[str]
    #: They change what is to be done: what was ready under the old instructions is void already.
    instructs: bool
    _number: int = field(repr=False, default=0)


@dataclass(frozen=True)
class Control:
    """A control of the window in front, as the system names it."""

    #: The number a step may name it by: ``click #3 "Send"``.
    number: int
    #: What it is: ``button``, ``text_field`` and so on.
    role: str
    #: None for one that has no name.
    name: Optional[str]
    #: What it holds: the text of a field, say.
    value: Optional[str]
    enabled: bool
    #: Its left and top side, its width and its height, in the picture's pixels.
    rect: Tuple[float, float, float, float]
    #: What tells it from others of its name: the row it is in, say.
    within: Optional[str] = None
    #: It is scrolled out of the picture: a step that acts on it brings it into view.
    out_of_sight: bool = False

    @property
    def at(self) -> Tuple[float, float]:
        """Its middle."""
        x, y, w, h = self.rect
        return x + w / 2, y + h / 2


@dataclass(frozen=True)
class Screen:
    """The screen as a frame showed it."""

    frame: int
    #: A JPEG.
    picture: bytes = field(repr=False)
    #: What had changed since the frame before: ``{"kind": "nothing"}``, say. Of :class:`Cx` only;
    #: the rest is there in an :class:`Info`.
    changed: Dict[str, Any] = field(default_factory=dict)
    #: The picture's width and height, in pixels.
    size: Tuple[int, int] = (0, 0)
    #: The controls of the window in front, in the order of their numbers.
    controls: Tuple[Control, ...] = ()
    #: That window: ``{"app": "Notes", "title": …}``, as far as the system says.
    window: Optional[Dict[str, Any]] = None
    #: Where the pointer is, when it is on the picture.
    pointer: Optional[Tuple[float, float]] = None
    #: The controls in words, as our own agent is told them.
    text: str = field(repr=False, default="")


@dataclass(frozen=True)
class Votes:
    """Several models asked the same at once: what ``need`` of them say holds."""

    of: Sequence[str]
    need: int

    def __post_init__(self) -> None:
        if not 1 <= self.need <= len(self.of):
            raise ValueError(f"{self.need} of {len(self.of)} votes is no vote")


@dataclass(frozen=True)
class Answer:
    """A model's answer to :meth:`Cx.ask`. It is true in an ``if`` when it is a yes, or names one
    of the choices."""

    is_for: bool
    #: "yes", "no" or "unsure", or the choice; None when there is no answer to read.
    said: Optional[str]
    #: How sure the model is, from 0 to 1, when it says.
    sure: Optional[float]
    #: Its reason in its own words, or why there is no answer.
    why: str
    #: Nobody answered: the model failed, or the budget is spent.
    failed: bool = False
    #: Of a choice, how likely each is, from 0 to 1; empty when the model does not say.
    likely: Dict[str, float] = field(default_factory=dict)

    def __bool__(self) -> bool:
        return self.is_for


@dataclass(frozen=True)
class Event:
    """Something a job's member did, or one that works for it. ``kind`` says what, and which of
    the fields it has:

    - ``sent``: its model wrote an action that went to the gate, on the line ``text``.
    - ``round``: a reply its model wrote with the right to act is over, what it set off is known, and the
      screen is at rest after it: ``lines``, ``ran``, ``refused``, ``changed``, ``idle``. Its model
      is asked again only once this was read.
    - ``said``, ``asked``, ``reports``: it showed or asked the user, or reported, ``text``.
    - ``gave``: it gave the member ``to`` the work ``text``.
    - ``over``: work it had given to ``of`` is over, with ``done``.
    """

    who: str
    kind: str
    text: str = ""
    #: Each command with what became of it, in words.
    lines: Tuple[str, ...] = ()
    #: How many of its actions ran.
    ran: int = 0
    #: How many were not run since the last that did, for a reason that lies in the action.
    refused: int = 0
    #: One of them changed the screen.
    changed: bool = False
    #: It came to nothing: it changed nothing, its model learned nothing new, and nobody cut it
    #: short.
    idle: bool = False
    to: str = ""
    of: str = ""
    done: Optional[Done] = None


class Job:
    """Work given to a member. ``await job`` waits for its end and gives its :class:`Done`. It
    goes on when nobody waits, and ends at the latest with the work it was given for."""

    def __init__(self, cx: Cx, who: str, number: int, over: asyncio.Future):
        self._cx, self._number, self._over = cx, number, over
        #: The member that does it.
        self.who = who

    @property
    def running(self) -> bool:
        return not self._over.done()

    async def done(self) -> Done:
        answer, _ = await asyncio.shield(self._over)
        return Done(**answer)

    def __await__(self):
        return self.done().__await__()

    def events(self) -> Events:
        """What it does from now on; asked for the first time, from its beginning."""
        return Events(self._cx, self._cx._stream("events", job=self._number))

    def tell(self, text: str) -> None:
        """Tells it something it may use: it goes on with what it does."""
        self._cx._tell("tell", job=self._number, text=text)

    def instruct(self, text: str) -> None:
        """Gives it other instructions: what it had ready under the old ones is not carried out,
        and then it is told."""
        self._cx._tell("instruct", job=self._number, text=text)

    def stop(self) -> None:
        """Ends it, and all it gave out."""
        self._cx._tell("stop", job=self._number)


class _Stream:
    def __init__(self, cx: Cx, number: int):
        self._cx, self._number = cx, number
        # What was asked for and not taken: one who waits for this and something else at once
        # gives up the waiting, and not what comes of it.
        self._out: Optional[asyncio.Future] = None

    def _asked(self) -> asyncio.Future:
        if self._out is None:
            _, self._out = self._cx._ask("next", stream=self._number)
        return self._out

    async def _next(self) -> Tuple[Any, List[bytes]]:
        answer = await asyncio.shield(self._asked())
        self._out = None
        return answer


class Events(_Stream):
    """What a job does, as it goes, until it is over: ``async for event in job.events()``."""

    def __aiter__(self) -> AsyncIterator[Event]:
        return self

    async def __anext__(self) -> Event:
        event = await self.next()
        if event is None:
            raise StopAsyncIteration
        return event

    async def next(self) -> Optional[Event]:
        """None once the job is over and all of it was read."""
        event, _ = await self._next()
        if event is None:
            return None
        if "lines" in event:
            event["lines"] = tuple(event["lines"])
        if "done" in event:
            event["done"] = Done(**event["done"])
        return Event(**event)


class Screens(_Stream):
    """The screen, again and again: ``async for screen in cx.changes()``. One who looks seldom
    gets the newest alone."""

    def __init__(self, cx: Cx, number: int, until: Optional[Job]):
        super().__init__(cx, number)
        self._until = until

    def __aiter__(self) -> AsyncIterator[Screen]:
        return self

    async def __anext__(self) -> Screen:
        if self._until is None:
            return await self.next()
        over, stale = self._until._over, self._is_stale()
        if not stale:
            await asyncio.wait({over, self._asked()}, return_when=asyncio.FIRST_COMPLETED)
        if over.done():
            raise StopAsyncIteration
        return await self.next() if stale else _screen(*await self._next())

    async def next(self) -> Screen:
        """The next one, however long that takes. It may be waited for beside something else."""
        if self._is_stale():
            self._out = None
            return await self._cx.screen()
        return _screen(*await self._next())

    def _is_stale(self) -> bool:
        """It came while nobody waited: the newest is another by now."""
        return self._out is not None and self._out.done()


def _screen(answer: Any, pictures: List[bytes]) -> Screen:
    return Screen(answer["frame"], pictures[0], answer["changed"])


class Cx:
    """The session, for one member at work. Nothing comes of it once the work is over, and while
    the task is paused whatever is asked here waits."""

    def __init__(self, bridge: _Bridge, call: int, who: str):
        self._bridge, self._call = bridge, call
        #: The member it is for.
        self.who = who

    # ---- work for others ----

    def work(self, member: str, goal: Union[str, Goal]) -> Job:
        """Gives ``member`` work, and the right to act with it, which goes back once the work is over. A
        member does one thing at a time: given more it refuses, and the job is over at once."""
        return self._give("work", member, goal)

    def start(self, member: str, goal: Union[str, Goal]) -> Job:
        """Gives ``member`` work without the right to act: several may so look and think at once. None of
        their actions is carried out before :meth:`let_act`."""
        return self._give("start", member, goal)

    def _give(self, how: str, member: str, goal: Union[str, Goal]) -> Job:
        what = goal.what if isinstance(goal, Goal) else goal
        return Job(self, member, *self._ask(how, member=member, goal=what))

    async def let_act(self, member: str) -> None:
        """Gives the right to act to ``member``, which has work from here. What the one that had it had
        ready is not carried out, and ``member`` looks at the newest screen. Raises
        :class:`Refused`."""
        await self._answer("let_act", member=member)

    def pass_on(self, words: Words) -> None:
        """Passes ``words`` on to all that work for this member now."""
        self._tell("pass_on", words=words._number, text=words.text)

    def report(self, text: str) -> None:
        """Tells the one that gave the work what it is about."""
        self._tell("report", text=text)

    # ---- the screen ----

    async def screen(self) -> Screen:
        """The newest frame, or the first when none has come yet."""
        return _screen(*await self._answer("screen"))

    def changes(self, until: Optional[Job] = None) -> Screens:
        """The screen each time something on it changes. ``until`` a job is over, when one is
        given; for ever otherwise."""
        return Screens(self, self._stream("changes"), until)

    def every(self, seconds: float, until: Optional[Job] = None) -> Screens:
        """The screen each time so many seconds have passed. The time a question or other work
        takes in between is not made up for."""
        if not 0.001 <= seconds < float("inf"):
            raise ValueError(f"every {seconds} seconds is no time")
        return Screens(self, self._stream("every", seconds=seconds), until)

    # ---- questions ----

    async def ask(
        self,
        whom: Union[str, Votes],
        screen: Screen,
        query: str,
        choices: Union[Dict[str, str], Sequence[str], None] = None,
    ) -> Answer:
        """Asks a model about ``screen``: a yes or a no, or which of ``choices``, each with what it
        stands for. The most it can cost is set aside of the budget first. A model that does not
        answer gives an :class:`Answer` that is not for it and ``failed``."""
        if isinstance(whom, Votes):
            asked = {"votes": list(whom.of), "need": whom.need}
        else:
            asked = {"votes": [whom], "need": 0}
        if choices is not None and not isinstance(choices, dict):
            choices = {name: name for name in choices}
        pictures = _Pictures()
        about = {"frame": screen.frame, "picture": pictures.put(screen.picture)}
        which = list((choices or {}).items())
        try:
            answer, _ = await self._answer(
                "ask", pictures, whom=asked, screen=about, text=query, choices=which
            )
        except NoAnswer as none:
            return Answer(False, None, None, str(none), failed=True)
        return Answer(**answer)

    async def write(self, model: str, screens: Union[Screen, Sequence[Screen]], text: str) -> str:
        """Has a model write something: a plan, what is wrong with some work. Raises
        :class:`NoAnswer`."""
        pictures = _Pictures()
        shown = [screens] if isinstance(screens, Screen) else screens
        about = [{"frame": one.frame, "picture": pictures.put(one.picture)} for one in shown]
        written, _ = await self._answer("write", pictures, model=model, screens=about, text=text)
        return written

    # ---- the user ----

    def say(self, text: str) -> None:
        """Shows the user a line."""
        self._tell("say", text=text)

    async def ask_user(self, text: str) -> str:
        """Asks the user, and waits for what they say next. The others work on meanwhile, and
        hear the words too; :meth:`Member.told` is called with them."""
        said, _ = await self._answer("ask_user", text=text)
        return said

    # ---- the way there ----

    def _ask(
        self, method: str, pictures: Sequence[bytes] = (), **params: Any
    ) -> Tuple[int, asyncio.Future]:
        return self._bridge.ask(self._call, method, params, pictures)

    async def _answer(
        self, method: str, pictures: Sequence[bytes] = (), **params: Any
    ) -> Tuple[Any, List[bytes]]:
        return await self._bridge.answer(self._call, method, params, pictures)

    def _tell(self, method: str, **params: Any) -> None:
        self._bridge.tell(method, {"call": self._call, **params})

    def _stream(self, method: str, **params: Any) -> int:
        number = next(self._bridge.numbers)
        self._tell(method, stream=number, **params)
        return number


class Member:
    """Takes work and brings it to an end. Its state is its own attributes: one object serves the
    whole session, and a new one after its process had to be started again."""

    def members(self) -> List[str]:
        """The members it gives work to, by their names. Read once, when the session starts; work
        given to one that is not named here is refused."""
        return []

    async def run(self, cx: Cx, goal: Goal) -> Done:
        """Does the work, and returns when it is over. It is cancelled where it waits when the
        work is stopped, and with it all it gave out."""
        raise NotImplementedError(f"{type(self).__name__} has no run")

    def told(self, cx: Cx, words: Words) -> None:
        """Words that come while it works: the user's, or of the member that gave it the work. It
        returns at once. Left alone, they go on to those who work for it."""
        cx.pass_on(words)


# ---- the hand ----


@dataclass
class Place:
    """Where an action lands, and how that was found out."""

    #: None for an action that points at nothing: text, keys, a wait.
    point: Optional[Tuple[float, float]] = None
    #: The control it lands on, when one is known: ``role``, ``name``, ``rect`` and so on.
    control: Optional[Dict[str, Any]] = None
    #: How it was found, in a few words.
    words: Optional[str] = None
    _number: Optional[int] = field(repr=False, default=None)
    _frame: Optional[int] = field(repr=False, default=None)

    @staticmethod
    def at(point: Sequence[float], frame: int) -> Place:
        """A place on the picture of ``frame``, in its pixels, that no control of the window
        vouches for."""
        x, y = point
        return Place((x, y), _frame=frame)

    def _sent(self) -> Dict[str, Any]:
        if self._number is not None:
            return {"number": self._number}
        return {"point": self.point, "frame": self._frame}


@dataclass(frozen=True)
class Check:
    """Whether an action goes: ``Check.GO``, ``Check.ask(question)``, ``Check.no(why)``."""

    kind: str
    text: str = ""

    GO = None  # type: Check

    @staticmethod
    def ask(question: str) -> Check:
        """Once the user has said yes to this question, or to the model's own when it asks one."""
        return Check("ask", question)

    @staticmethod
    def no(why: str) -> Check:
        """Not at all, and why, for the model."""
        return Check("no", why)


Check.GO = Check("go")


@dataclass(frozen=True)
class Effect:
    """What is different on the screen since an action that ran."""

    #: Whether anything is, but for what was changing before it.
    changed: bool
    #: What, in words for the model.
    text: str


@dataclass
class Proposal:
    """An action a member wrote, before it is sent."""

    #: The member that wrote it.
    who: str
    #: The line as its model wrote it.
    line: str
    #: What the line says: ``{"kind": "click", …}``. Where it lands is in its :class:`Place`.
    action: Dict[str, Any]
    #: The question the user is asked before it, if any.
    confirm: Optional[str]
    #: What the user wants: the task, and what they said since.
    goal: str
    #: The newest frame when the step was asked for, and its picture, a JPEG.
    frame: int
    picture: bytes = field(repr=False)

    def ask_first(self, question: str) -> None:
        """Has the user asked ``question`` before it, unless the model asks one of its own. There
        is no way to take a question back."""
        if self.confirm is None:
            self.confirm = question


@dataclass(frozen=True)
class Permit:
    """Leave of the session's to send one action, once. It is a number: the permit itself stays
    where it was made, and is void when the work changes, the right to act goes to another or its time
    is over."""

    _number: int


@dataclass(frozen=True)
class Ran:
    """What there is to see of an action that ran."""

    #: The last picture from before it, when that is still kept.
    before: Optional[bytes] = field(repr=False)
    #: The newest since.
    after: bytes = field(repr=False)
    #: What the base found different: what is told when a hand says nothing else.
    looks: Effect
    #: The lines of the other actions that ran since it did: a change may be their doing.
    beside: Tuple[str, ...]


@dataclass(frozen=True)
class Sent:
    """An action on its way to the gate, or carried out."""

    #: The action's number, as the records call it.
    id: str
    line: str
    #: As it was sent: at the place it was given.
    action: Dict[str, Any]
    #: None until it ran: :meth:`Hand.verify` is given one that has.
    ran: Optional[Ran]
    _number: int = field(repr=False, default=0)


@dataclass
class Turn:
    """One side's words in a :class:`Request`: ``parts`` are texts, and pictures as JPEG bytes."""

    #: "user" or "assistant".
    role: str
    parts: List[Union[str, bytes]]


@dataclass
class Request:
    """What a model is asked."""

    system: str
    turns: List[Turn]
    max_output_tokens: int = 1000
    #: How much the model reasons before it answers: "none", "minimal", "low", "medium", "high",
    #: "xhigh" or "max". None: as is set for the model.
    effort: Optional[str] = None

    @staticmethod
    def about(
        text: str,
        *pictures: bytes,
        system: str = "",
        max_output_tokens: int = 1000,
        effort: Optional[str] = None,
    ) -> Request:
        """``text`` after ``pictures``, in one turn."""
        return Request(system, [Turn("user", [*pictures, text])], max_output_tokens, effort)


class StepCx:
    """The session, for one step of a :class:`Hand` or a :class:`Round`."""

    def __init__(self, bridge: _Bridge, call: int, who: str):
        self._bridge, self._call = bridge, call
        #: The member whose action or round it is.
        self.who = who

    async def base_find(self, a: Proposal) -> Place:
        """Where the base finds the action to land. In :meth:`Hand.find` only."""
        return _place(await self._answer("base_find", confirm=a.confirm))

    async def base_act(self, a: Proposal, at: Place) -> Sent:
        """Carries the action out as the base does, asking the hand's ``check``. In
        :meth:`Hand.act` only."""
        return _sent(*await self._answers("base_act", confirm=a.confirm, at=at._sent()))

    async def base_check(self, a: Proposal, at: Place) -> Check:
        """The base's: ``Check.GO``. Whoever the configuration has to check actions is not asked for a
        hand of a team's own. In :meth:`Hand.check` and :meth:`Hand.act` only."""
        return Check(**await self._answer("base_check", confirm=a.confirm, at=at._sent()))

    async def permit(self, a: Proposal, at: Place) -> Permit:
        """Leave to send this action at this place, once. In :meth:`Hand.act` only."""
        return Permit(await self._answer("permit", confirm=a.confirm, at=at._sent()))

    async def send(self, permit: Permit) -> Sent:
        """Sends the action of ``permit`` to the gate."""
        return _sent(*await self._answers("send", permit=permit._number))

    async def effect(self, sent: Sent) -> Effect:
        """What is different on the screen after an action sent from this step, once that is known."""
        return Effect(**await self._answer("effect", sent=sent._number))

    async def base_decide(self, view: RoundView) -> Reply:
        """The whole reply of the member's own model to ``view``."""
        pictures = _Pictures()
        request = view._sent(pictures)
        text, _ = await self._bridge.answer(self._call, "base_decide", request, pictures)
        return Reply(text)

    async def let_act(self, member: str) -> None:
        """Gives the right to act to ``member``, at once, whoever has it. Raises :class:`Refused`."""
        await self._answer("let_act", member=member)

    async def ask(self, model: str, request: Request) -> str:
        """What a model of the session's replies. Raises :class:`NoAnswer`."""
        pictures = _Pictures()
        params = {"model": model, "request": _request_sent(request, pictures, ())}
        text, _ = await self._bridge.answer(self._call, "ask", params, pictures)
        return text

    async def screen(self) -> Screen:
        """The newest screen, with the controls of the window in front."""
        return _seen(*await self._answers("screen"))

    async def screens(self) -> List[Past]:
        """Older screens of the task, the oldest first: as many as somebody said to keep."""
        told, pictures = await self._answers("screens")
        return [Past(one["at_s"], one["frame"], pictures[one["picture"]["blob"]]) for one in told]

    async def zoom(self, x: float, y: float, w: float, h: float) -> bytes:
        """A close-up of this part of the newest screen, given in its pixels: a JPEG at the screen's
        full resolution. Raises :class:`Refused`."""
        _, pictures = await self._answers("zoom", part={"x": x, "y": y, "w": w, "h": h})
        return pictures[0]

    def say(self, text: str) -> None:
        """Shows the user a line."""
        self._bridge.tell("say", {"call": self._call, "text": text})

    async def _answers(self, method: str, **params: Any) -> Tuple[Any, List[bytes]]:
        return await self._bridge.answer(self._call, method, params, ())

    async def _answer(self, method: str, **params: Any) -> Any:
        answer, _ = await self._answers(method, **params)
        return answer


class Hand:
    """The steps of an action. Each is the base's unless it is overridden, and ``super()`` has the
    base's: ``at = await super().find(cx, a)``. A step that is not overridden costs nothing: this
    process is not asked."""

    #: How many seconds a step may take, by its name: ``{"find": 10, "act": 30, "check": 10,
    #: "verify": 10}``, and ``permit``, how long one is good for. What holds then: ``find`` and
    #: ``act``, the action is not sent; ``check``, the user is asked before it; ``verify``, what
    #: the base found is told.
    limits: Dict[str, float] = {}

    #: Whether the rest of the reply waits until it is known what is different after an action, and
    #: is dropped when nothing is: for all, or for the kinds of action named here.
    wait_for_effect: Union[bool, Sequence[str]] = False

    async def find(self, cx: StepCx, a: Proposal) -> Place:
        """Where the action lands."""
        return await cx.base_find(a)

    async def act(self, cx: StepCx, a: Proposal, at: Place) -> Sent:
        """Carries the action out."""
        return await cx.base_act(a, at)

    async def check(self, cx: StepCx, a: Proposal, at: Place) -> Check:
        """Whether the action goes. The model's own ``confirm`` stands whatever this says."""
        return await cx.base_check(a, at)

    async def verify(self, cx: StepCx, sent: Sent) -> Effect:
        """What is different after an action that ran: told in place of what the base found."""
        return sent.ran.looks


# ---- rounds ----


@dataclass
class Reply:
    """A member's whole reply, in place of the one its model would have written."""

    text: str


class RoundView:
    """What a member's model is about to be asked in a :class:`Round`. ``request``, and ``backup``,
    the same for the model that stands in for it, or None, may be changed."""

    def __init__(self, bridge: _Bridge, call: int, answer: Any, pictures: List[bytes]):
        self._bridge, self._call = bridge, call
        self._take(answer, pictures)

    def _take(self, answer: Any, pictures: List[bytes]) -> None:
        #: The member whose round it is.
        self.who: str = answer["who"]
        #: Whether it is the one to act: another's actions are not carried out.
        self.acts: bool = answer["acts"]
        #: The name of the model it goes to.
        self.model: str = answer["model"]
        #: The frame it shows, and the part of it: ``x``, ``y``, ``w``, ``h`` in its pixels.
        self.frame: int = answer["frame"]
        self.shown: Dict[str, float] = answer["shown"]
        #: The numbered controls on what is shown: ``{"number": 1, "element": {…}}``.
        self.controls: List[Dict[str, Any]] = answer["controls"]
        self._had = pictures
        self.request: Request = _request(answer["request"], pictures)
        backup = answer["backup"]
        self.backup: Optional[Request] = backup and _request(backup, pictures)

    async def only(self, x: float, y: float, w: float, h: float) -> bool:
        """Shows only this part of the screen, in the frame's pixels: the picture is cut down to
        it, and the points the model answers with are read as points of the part. False, with
        nothing changed, when none of it is shown now or it cannot be cut."""
        pictures = _Pictures()
        params = {**self._sent(pictures), "part": {"x": x, "y": y, "w": w, "h": h}}
        answer, pictures = await self._bridge.answer(self._call, "only", params, pictures)
        if answer is None:
            return False
        self._take(answer, pictures)
        return True

    def _sent(self, pictures: _Pictures) -> Dict[str, Any]:
        backup = self.backup and _request_sent(self.backup, pictures, self._had)
        return {"request": _request_sent(self.request, pictures, self._had), "backup": backup}


class Round:
    """One round of a member: what it is shown, and what it answers. Each step is the base's
    unless it is overridden."""

    #: How many seconds a step may take: ``{"see": 5, "decide": 30}``. Then the member is shown
    #: what the base would have shown it, and its model counts as one that did not answer.
    limits: Dict[str, float] = {}

    async def see(self, cx: StepCx, view: RoundView) -> RoundView:
        """What the member is shown."""
        return view

    async def decide(self, cx: StepCx, view: RoundView) -> Union[Reply, str]:
        """What the member answers. The whole reply is there before its first line runs."""
        return await cx.base_decide(view)


# ---- a team that says the next step ----


@dataclass(frozen=True)
class Step:
    """The next step, with more to say of it than its line. A line alone does too."""

    #: A line of the command language (:attr:`Info.commands`), its points in pixels of the
    #: :attr:`Info.screen`: ``click 120 45``, ``type hello``, ``done``.
    line: str
    #: What the user is asked before it is done.
    ask: Optional[str] = None
    #: The model whose own way of writing points the line has.
    by: Optional[str] = None
    #: It is done though the place it is for has changed.
    anyway: bool = False
    #: When it is not done, the rest of this round still is.
    go_on: bool = False
    #: What becomes of the policy, for a step that :func:`policy` and its neighbours made: its
    #: line only names it then.
    policy: Optional[Tuple[str, Any]] = None

    @property
    def verb(self) -> str:
        """What the line does, as it is read: ``click`` for ``(Send button) Click 120 45``, ``done``
        for ``Done It is sent.``; empty for a line of nothing."""
        return (self._command() or [""])[0].lower()

    @property
    def words(self) -> str:
        """What follows the verb: ``It is sent.`` for ``Done It is sent.``"""
        return "".join(self._command()[1:]).strip()

    def _command(self) -> List[str]:
        """The first word and what follows it, without the words before a command:
        ``(Send button) click 120 45``."""
        line, depth = self.line.lstrip(), 0
        for at, letter in enumerate(line):
            depth += (letter in "(\uff08") - (letter in ")\uff09")
            if depth == 0:
                line = line[at + 1 :] if at else line
                break
        return line.split(maxsplit=1)


# ---- a step that goes on: a policy ----


def policy(source: str) -> Step:
    """A policy in JavaScript that acts on every frame, rounds or not, until its work is over or
    somebody ends it (docs/extend/python.md, "A policy: a step that goes on"). There is one at a time: a
    second takes the place of the first, and is given its state. While it runs the team looks on
    (:attr:`Info.policy`) and may change it or end it; a step that acts ends it too. A round that
    gives nothing lets it go on."""
    return Step("policy", policy=("whole", source))


def patch(source: str) -> Step:
    """Changes the policy: the functions in ``source`` take the place of those of the same names, or
    it names lines of :attr:`Running.source` by their numbers: ``// lines 41-43`` above what comes in
    their place, ``// after 43`` above what is put in there. The rest stays, and so does its state."""
    return Step("patch", policy=("patch", source))


def back(revision: int) -> Step:
    """The policy as it was at this revision (:attr:`Running.revision`)."""
    return Step(f"back {revision}", policy=("back", revision))


def take_policy(number: int) -> Step:
    """A policy of earlier times goes in whole: the one of this number, from 1, in
    :meth:`Info.kept_policies` as it was told last."""
    return Step(f"take {number}", policy=("take", number))


def go_on() -> Step:
    """The policy goes on as it is. It needs to be said only after it was held
    (:attr:`Running.held`)."""
    return Step("go on", policy=("go_on", None))


def stop_policy(why: str = "") -> Step:
    """Ends the policy."""
    return Step(f"stop policy {why}".rstrip(), policy=("stop", why))


@dataclass(frozen=True)
class Tried:
    """How a revision of a policy did. Its game may have begun before it, so what it reached is
    ``best - began``."""

    revision: int
    #: The score when it went in, and the highest while it ran.
    began: float
    best: float
    #: How long it ran, in seconds.
    ran_s: float


@dataclass(frozen=True)
class Acted:
    """An action of a policy."""

    line: str
    #: ``applied``, or what else became of it: ``rejected``, ``cancelled`` and so on.
    status: str
    #: Why it was not carried out.
    reason: Optional[str]
    #: How often: what it asked for again on every frame and was not sent is told once.
    times: int
    #: When, in seconds since the task began.
    at_s: float


@dataclass(frozen=True)
class Said:
    """Words of a policy for whoever looks on: what its tick returned as ``say``."""

    text: str
    #: How often it said the same.
    times: int
    #: When it did first, in seconds since the task began.
    at_s: float


@dataclass(frozen=True)
class Failing:
    """A policy whose ticks come to nothing: they throw, take too long or return nonsense."""

    why: str
    times: int
    #: Since when, in seconds since the task began.
    since_s: float


@dataclass(frozen=True)
class RoundPlayed:
    """One game or one try of a task that is played again and again: over because the policy said so
    (``over``), or because its score fell back."""

    #: The revisions it began and ended with, and the one that played most of it, by the first number
    #: that one had (:attr:`Running.same_as`).
    from_revision: int
    to_revision: int
    by: int
    #: The highest score in it; None when the policy says none.
    score: Optional[float]
    ran_s: float
    why: str
    #: When it was over, in the policy's own time (``env.now()``), in seconds: :meth:`Info.look_back`
    #: takes such times.
    over_s: float = 0.0
    #: The policy was held in it while the game went on: what came of it says nothing of a revision.
    held: bool = False


@dataclass(frozen=True)
class Worth:
    """What a revision of a policy is worth, by all the rounds there were. One round says little, and of
    many revisions with two rounds each there is always one that had luck. So they are taken together: a
    revision is worth about what the one it was made from is, until its own rounds say otherwise."""

    #: By its first number (:attr:`Running.same_as`), as :attr:`RoundPlayed.by`.
    revision: int
    score: float
    #: By so much it may well be more or less.
    error: float
    #: How sure it is that it is worth more than the one that is in, from 0 to 1.
    better: float
    #: How many rounds it played.
    rounds: int


@dataclass(frozen=True)
class Running:
    """The policy under way, and what it did since the last round."""

    #: Its number: each policy and each change of it has the next one.
    revision: int
    #: The first revision with this very source: one gone back to is no other.
    same_as: int
    source: str = field(repr=False)
    #: What its last tick kept.
    state: Any
    #: Nothing of it is done until the team says what becomes of it, for the task was paused or the
    #: user said something new: :func:`go_on`, a change, or :func:`stop_policy`.
    held: bool
    #: Its actions since the last round, the oldest first.
    did: Tuple[Acted, ...]
    said: Tuple[Said, ...]
    #: How well it does by its own measure, more is better; None when it does not say.
    score: Optional[float]
    #: How each revision did that said a score, the oldest first.
    tried: Tuple[Tried, ...]
    #: The rounds that are over of a task that is played again and again, the oldest first. How the
    #: last ones ended is in :attr:`text`.
    rounds: Tuple[RoundPlayed, ...]
    #: From the frame an action was decided on to its reaching the app, in ms, at the median; None
    #: until enough of them have.
    lag_ms: Optional[float]
    failing: Optional[Failing]
    #: What it did or began that cannot be taken back, in words.
    transactions: str
    #: The facts it holds about the screen, in words.
    facts: str
    #: How long it has run, in seconds.
    ran_s: float
    #: It is over, and why; None while it runs. It is there for the one round after its end.
    ended: Optional[str]
    #: All of this in words, with the source and the number of each line, as the built-in way tells its
    #: model.
    text: str = field(repr=False, default="")
    #: What belongs to :attr:`text`: the frames on which it said its last words, side by side under their
    #: numbers, and for each round that ended since the last look a picture of its last seconds.
    pictures: Tuple[bytes, ...] = field(repr=False, default=())
    #: What each revision that played one of :attr:`rounds` is worth, and the one that is in. The built-in
    #: way goes back to another one when it is three quarters sure that that one is worth more.
    worth: Tuple[Worth, ...] = ()


@dataclass(frozen=True)
class Tool:
    """A function that policies call as ``tools.NAME(...)``."""

    name: str
    #: How it is called, what it answers and what it costs.
    about: str
    #: ``shipped``, or the model that wrote it, the day and the task.
    by: str


@dataclass(frozen=True)
class KeptPolicy:
    """A policy of an earlier time (:meth:`Info.kept_policies`)."""

    #: What it was asked for.
    wanted: str
    #: The best it did, by its own measure; None when it had none.
    score: Optional[float]
    #: How long it ran, in seconds.
    ran_s: float
    #: The model that wrote it, and the day.
    by: str
    source: str


@dataclass(frozen=True)
class OnPolicy:
    """What a model wrote about a policy, as it was read (:meth:`Info.on_policy`)."""

    #: What becomes of the policy; None when nothing it wrote says so.
    step: Optional[Step]
    #: In how many seconds it wants to look again, when it says.
    again_s: Optional[float]
    #: The tool it wants to see before it says more (:meth:`Info.tool`).
    show: Optional[str]
    #: The seconds it wants to see again, one part or several (:meth:`Info.look_back`), and those over which
    #: :attr:`step` is to run before it goes in (:meth:`Info.try_policy`).
    look: Tuple["Seconds", ...] = ()
    tries: Optional["Seconds"] = None
    #: What it tried last goes in.
    put: bool = False
    #: What it found out about the task and is in no policy yet, a line each: for ``learned`` of the next
    #: :meth:`Info.on_policy`.
    learned: Tuple[str, ...] = ()


@dataclass(frozen=True)
class Seconds:
    """Some seconds of what is recorded of a policy, in its own time."""

    from_s: float
    to_s: float
    #: How far apart the frames are that are shown; some sixteen in all without.
    every_s: Optional[float] = None
    #: The part of the screen that is shown, ``(x, y, w, h)`` in its pixels; where anything moved without.
    part: Optional[Tuple[float, float, float, float]] = None


@dataclass(frozen=True)
class Looked:
    """What there was to be seen (:meth:`Info.look_back`, :meth:`Info.try_policy`)."""

    #: In words: what the policy held on each frame, what it did, and when that landed.
    text: str
    #: The frames side by side, each with its time.
    pictures: Tuple[bytes, ...] = field(repr=False, default=())
    #: The code that was tried ran; False when it did not load.
    ran: bool = False


class Written(str):
    """What a model wrote."""

    #: The model had more to say: the reply reached its length, or was cut by the provider.
    cut: bool = False


@dataclass(frozen=True)
class Stepped:
    """A step so far, and what came of it as far as it is known."""

    line: str
    #: It was carried out.
    ran: bool
    #: Whether the screen showed something of it; None while that is not known, and for a step that
    #: shows nothing.
    changed: Optional[bool]
    #: What came of it, or why it was not carried out.
    text: str
    #: When, in seconds since the task began.
    at_s: float
    #: The number of the round it was given in; 0 for one that somebody made up.
    round: int = 0


@dataclass(frozen=True)
class Past:
    """An older screen, of a moment when much had changed."""

    #: When, in seconds since the task began.
    at_s: float
    frame: int
    #: A JPEG.
    picture: bytes = field(repr=False)


@dataclass(frozen=True)
class Began:
    """The screen when the user began to say what the task is, or their last words."""

    #: A JPEG.
    picture: bytes = field(repr=False)
    pointer: Optional[Tuple[float, float]] = None
    #: The control under the pointer: ``role``, ``name`` and so on.
    control: Optional[Dict[str, Any]] = None


@dataclass(frozen=True)
class Earlier:
    """A task before this one."""

    #: What the user said in it.
    said: str
    #: How it ended.
    outcome: str
    #: What it did last, the oldest first: commands as they were written, points in pixels. The built-in
    #: way tells those of the newest task alone.
    steps: Tuple[str, ...] = ()


@dataclass(frozen=True)
class Remembered:
    """Something the user wants kept beyond a task (:attr:`Info.memories`)."""

    #: What a model calls it by.
    number: int
    #: In the user's words.
    text: str
    #: It goes with every task.
    always: bool
    #: The day it was kept, as ``2026-12-24``.
    made: str
    #: How many tasks it fitted that it went with.
    used: int
    #: It goes with this task: what our own agent is told, unless :meth:`Info.but` has others.
    told: bool


@dataclass(frozen=True)
class AskedAs:
    """What our own agent would ask a model now, in pieces: ``past``, then ``notes``, ``before`` and
    ``now`` in one turn, with ``task`` and ``older`` before the first text."""

    system: str
    #: The task, and what the user said since.
    task: str
    #: Its last replies and what came of them, the oldest first, and at the end what is new.
    past: List[Turn]
    notes: str
    #: The screen.
    now: Turn
    #: How long our own agent's reply may be.
    max_output_tokens: int = 300
    #: A line for each of its replies in the task before those in ``past``, the oldest first, under a
    #: heading; empty when there is none that did something.
    older: str = ""
    #: The app that was in front before, as it was when it was left: words and its last picture. None
    #: where there was no other, and for a model that takes no pictures.
    before: Optional[Turn] = None

    def request(self, add: str = "", effort: Optional[str] = None) -> Request:
        """The pieces as a whole: with nothing added, our own agent's request, byte for byte.
        ``add`` is the last text of it. With ``dataclasses.replace`` something else can stand in
        the place of a piece first."""
        turns: List[Turn] = []
        seen = [self.now] if self.before is None else [self.before, self.now]
        for turn in (*self.past, Turn("user", [self.notes]), *seen, Turn("user", [add])):
            parts = [part for part in turn.parts if part]
            if parts and (not turns or turns[-1].role != turn.role):
                turns.append(Turn(turn.role, []))
            for part in parts:
                into = turns[-1].parts
                if into and isinstance(part, str) and isinstance(into[-1], str):
                    into[-1] += part
                else:
                    into.append(part)
        first = next(turn for turn in turns if turn.role == "user").parts
        if isinstance(first[0], str):
            first[0] = self.task + self.older + first[0]
        else:
            first.insert(0, self.task + self.older)
        return Request(self.system, turns, self.max_output_tokens, effort)


class _Task:
    """One of the user's tasks, for a team that thinks: what there is to know of it as it was told
    last, and the way to ask for more. Whatever is asked while no round is under way is asked in the
    next."""

    def __init__(self, bridge: _Bridge, call: int, params: Dict[str, Any]):
        self._bridge, self._call = bridge, call
        self.commands: str = params["commands"]
        self._team: Optional[Team] = None
        #: Why there is none, until a round is there to say so.
        self._failed: Optional[Exception] = None
        #: How many older screens the session keeps for it: what it said when it was made.
        self.kept = 0
        try:
            self._team = bridge.team(params["team"])
            self.kept = keeps(self._team)
        except Exception as error:
            self._failed = error
        self.goal = ""
        self.said: List[str] = []
        self.began: Optional[Began] = None
        self.screen: Any = None
        self.steps: List[Stepped] = []
        #: How many replies there were when the round began.
        self.replies = 0
        self.notes: List[str] = []
        self.heard: List[str] = []
        self.screens: List[Past] = []
        self.earlier: List[Earlier] = []
        self.memories: List[Remembered] = []
        self.persistent = False
        self.policy: Optional[Running] = None
        #: The number of the round under way, and what thinks in it.
        self._round = 0
        self._thinks: Optional[asyncio.Task] = None
        #: The last that was cut short.
        self._cut = 0
        self._over = False
        #: Something was noted in this round.
        self.noted = False
        #: The tasks the team began itself.
        self._own: Set[asyncio.Task] = set()

    # ---- what the session tells ----

    def over(self) -> None:
        self._over = True
        self.cut()
        for one in list(self._own):
            one.cancel()

    def begins(self, params: Dict[str, Any], pictures: List[bytes]) -> None:
        self.goal, self.said, self.heard = params["goal"], params["said"], params["heard"]
        self.screen = _seen(params["screen"], pictures)
        self.knows(params["steps"])
        self.replies = len({one.round for one in self.steps})
        self.notes, self.noted = params["notes"], False
        self.earlier = [Earlier(**{**one, "steps": tuple(one.get("steps", ()))}) for one in params["earlier"]]
        self.memories = [Remembered(**one) for one in params["memories"]]
        self.persistent = params["persistent"]
        self.policy = _running(params["policy"], pictures)
        if "began" in params:
            began = params["began"]
            self.began = began and Began(
                pictures[began["picture"]["blob"]], _pair(began["pointer"]), began["control"]
            )
        before = {one.frame: one for one in self.screens}
        self.screens = [
            before[one["frame"]]
            if one["picture"] is None
            else Past(one["at_s"], one["frame"], pictures[one["picture"]["blob"]])
            for one in params["screens"]
        ]
        self._round = params["round"]
        # What is begun in it is of this task, also what goes on beside the rounds.
        mine = _MINE.set(self)
        loop = asyncio.get_running_loop()
        self._thinks = loop.create_task(self._think(self._round, self._thinks))
        self._own.discard(self._thinks)
        _MINE.reset(mine)

    def cut(self) -> None:
        """The round is cut short: what it waits for is broken off."""
        self._cut = self._round
        if self._thinks is not None:
            self._thinks.cancel()

    def begun(self, one: asyncio.Task) -> None:
        """The team began a task of its own: it ends with the user's at the latest, and when it
        fails that is said, which nobody would hear of otherwise."""
        self._own.add(one)
        one.add_done_callback(self._ended)

    def _ended(self, one: asyncio.Task) -> None:
        self._own.discard(one)
        # Whoever waits for it takes its exception in the next turns of the loop.
        loop = asyncio.get_running_loop()
        loop.call_soon(loop.call_soon, loop.call_soon, self._says_why, one)

    def _says_why(self, one: asyncio.Task) -> None:
        # As asyncio itself keeps in mind whether anybody took it, and without taking it here.
        if not one._log_traceback or self._over:
            return
        if isinstance(one._exception, NoAnswer) and not self._thinks.done():
            # A model that is away is no mistake in the code, and the round may ask for it yet.
            self._thinks.add_done_callback(lambda _: self._says_why(one))
            return
        one._log_traceback = False
        self._tells("failed", error=_error(one._exception))

    def knows(self, steps: Dict[str, Any]) -> None:
        self.steps[steps["from"] :] = [Stepped(**one) for one in steps["new"]]

    async def _think(self, number: int, before: Optional[asyncio.Task]) -> None:
        if before is not None:
            # One that was cut closes first what it had open.
            await asyncio.wait({before})
        error = None
        if self._failed is not None:
            error = _error(self._failed)
        else:
            given = _given(self._team, Info(self, {}))
            try:
                async for step in given:
                    await self._asks("step", round=number, step=_plain(step))
                    if step.verb == "remember":
                        self.notes = [*self.notes, *(text.strip() for text in step._command()[1:])]
            except asyncio.CancelledError:
                if self._cut == number:
                    raise
                error = _error(RuntimeError("something it waited for was cancelled"))
            except Exception as failed:
                error = _error(failed)
            finally:
                await given.aclose()
        self._tells("rounded", round=number, error=error)

    # ---- what the team asks ----

    def _tells(self, method: str, **params: Any) -> None:
        self._bridge.tell(method, {"call": self._call, **params})

    async def _asks(
        self, method: str, pictures: Sequence[bytes] = (), **params: Any
    ) -> Tuple[Any, List[bytes]]:
        self._goes_on()
        return await self._bridge.answer(self._call, method, params, pictures)

    def _goes_on(self) -> None:
        """What the team left running asks nobody once the user's task is over: it ends there."""
        if self._over:
            raise asyncio.CancelledError

    def note(self, text: str) -> None:
        self.notes = [*self.notes, text]
        # The session has it a moment later than the next question may come.
        self.noted = True
        self._tells("note", text=text)

    async def looks(self, how: str) -> Screen:
        self.screen = _seen(*await self._asks(how))
        return self.screen

    async def newest(self) -> Screen:
        return _seen(*await self._asks("newest"))

    async def settled(self) -> None:
        await self._asks("settled")

    async def zoom(self, x: float, y: float, w: float, h: float) -> bytes:
        _, pictures = await self._asks("zoom", part={"x": x, "y": y, "w": w, "h": h})
        return pictures[0]

    async def means(self, step: Union[str, Step]) -> Optional[Dict[str, Any]]:
        means, _ = await self._asks("means", step=_plain(_step(step)))
        if means is not None:
            means["point"] = _pair(means["point"])
        return means

    async def policy_said(self) -> None:
        await self._asks("policy_said")

    async def policy_due(self) -> None:
        await self._asks("policy_due")

    async def policy_writing(self) -> str:
        text, _ = await self._asks("policy_writing")
        if not text:
            raise ValueError("policies are switched off: turn them on in Settings, on the Team page")
        return text

    async def on_policy(self, said: str) -> OnPolicy:
        read, _ = await self._asks("on_policy", said=said)
        seconds = lambda told: Seconds(**{**told, "part": told["part"] and tuple(told["part"])})  # noqa: E731
        look = tuple(seconds(one) for one in read.get("look") or ())
        tries = read.get("tries") and seconds(read["tries"])
        learned = tuple(read.get("learned") or ())
        step = _policy_step(read["give"])
        return OnPolicy(step, read["again_s"], read["show"], look, tries, read.get("put", False), learned)

    async def looked(self, how: str, part: Seconds, **more: Any) -> Looked:
        told, pictures = await self._asks(
            how, from_s=part.from_s, to_s=part.to_s, every_s=part.every_s, part=part.part, **more
        )
        return Looked(told["text"], tuple(pictures[one["blob"]] for one in told["pictures"]), told["ran"])

    async def tools(self) -> Tuple[Tool, ...]:
        return tuple(Tool(**one) for one in (await self._asks("tools"))[0])

    async def tool(self, name: str) -> Optional[str]:
        return (await self._asks("tool", name=name))[0]

    async def kept_policies(self) -> Tuple[KeptPolicy, ...]:
        return tuple(KeptPolicy(**one) for one in (await self._asks("kept_policies"))[0])

    async def asked_as(self, model: str, others: Dict[str, Any]) -> AskedAs:
        asked, pictures = await self._asks("asked_as", model=_model(model), **others)
        asked["past"] = [_turn(turn, pictures) for turn in asked["past"]]
        asked["now"] = _turn(asked["now"], pictures)
        asked["before"] = asked["before"] and _turn(asked["before"], pictures)
        return AskedAs(**asked)

    async def asks(
        self, model: str, question: str, choices: Dict[str, str], pictures: Sequence[bytes]
    ) -> Answer:
        shown = _Pictures()
        blobs = [shown.put(picture) for picture in pictures]
        which = list(choices.items())
        try:
            answer, _ = await self._asks(
                "ask", shown, model=_model(model), text=question, choices=which, about=blobs
            )
        except NoAnswer as none:
            return Answer(False, None, None, str(none), failed=True)
        return Answer(**answer)

    async def pieces(self, model: str, request: Request, ends: List[bool]) -> AsyncIterator[str]:
        """Its pieces as they come. After the last ``ends`` has whether the reply was cut."""
        self._goes_on()
        pictures = _Pictures()
        asked = {"model": _model(model), "request": _request_sent(request, pictures, ())}
        async for piece in self._bridge.pieces(self._call, "pieces", asked, pictures, ends):
            yield piece


class Info:
    """What there is to know in a round of :meth:`Team.think`: the same for one model, for three that
    vote and for a team in a team. It is kept up to date: after a ``yield`` the step is in
    :attr:`steps`, with what came of it as far as it is known.

    What ``think`` waits for here is broken off when its round is cut short. What a task of the
    team's own (``asyncio.create_task``) asks goes on until the user's task is over, from round to
    round; while that is paused, nothing new is asked."""

    #: The facts that :meth:`but` can put others in the place of.
    _FACTS = (
        "goal", "said", "began", "screen", "steps", "notes", "heard", "screens", "earlier",
        "memories", "persistent", "policy",
    )  # fmt: skip

    def __init__(self, task: _Task, others: Dict[str, Any], instructions: Tuple[str, ...] = ()):
        self._task, self._others = task, others
        #: What the user wrote for whoever has this one: it goes with all that is asked.
        self._instructions = instructions

    def _fact(self, name: str) -> Any:
        return self._others[name] if name in self._others else getattr(self._task, name)

    # ---- the facts ----

    @property
    def goal(self) -> str:
        """What is to be done, in the user's words."""
        return self._fact("goal")

    @property
    def said(self) -> Tuple[str, ...]:
        """What they said since, the oldest first."""
        return tuple(self._fact("said"))

    @property
    def began(self) -> Optional[Began]:
        return self._fact("began")

    @property
    def screen(self) -> Screen:
        """The screen the steps are meant for: that of the round's beginning, or that of the last
        :meth:`look` or :meth:`changed`."""
        return self._fact("screen")

    @property
    def steps(self) -> Tuple[Stepped, ...]:
        """Every step of the task so far, the oldest first."""
        return tuple(self._fact("steps"))

    @property
    def replies(self) -> int:
        """How many replies there were before this round: the rounds so far that gave a step."""
        return self._task.replies

    @property
    def notes(self) -> Tuple[str, ...]:
        """What is to be remembered: from :meth:`note`, and from a step ``remember TEXT``."""
        return tuple(self._fact("notes"))

    @property
    def heard(self) -> Tuple[str, ...]:
        """What others and the session told the team in this task, the oldest first: a watcher's
        advice, new instructions of whoever gave it its work, that the task was paused."""
        return tuple(self._fact("heard"))

    @property
    def screens(self) -> Tuple[Past, ...]:
        """Older screens, the oldest first: as many as the team or a part of it says it needs
        (``keeps``), and none otherwise."""
        return tuple(self._fact("screens"))

    @property
    def kept(self) -> int:
        """How many of these are kept at most."""
        return self._task.kept

    @property
    def earlier(self) -> Tuple[Earlier, ...]:
        """The tasks before this one, the oldest first."""
        return tuple(self._fact("earlier"))

    @property
    def memories(self) -> Tuple[Remembered, ...]:
        """What the user wants kept beyond a task, all that is on, in the order it was kept. Our own
        agent is told of those that have ``told``; ``info.but(memories=...)`` has it told of others,
        so a team can choose them its own way."""
        return tuple(self._fact("memories"))

    @property
    def persistent(self) -> bool:
        """The task goes on until its goal is reached."""
        return self._fact("persistent")

    @property
    def policy(self) -> Optional[Running]:
        """The policy the team gave (:func:`policy`), as it stands at the beginning of this round,
        with what it did since the last one; None when there is none. In the round after its end it is
        there once more, with :attr:`Running.ended`."""
        return self._fact("policy")

    @property
    def commands(self) -> str:
        """How steps are written, for a model that is to write some."""
        return self._task.commands

    def but(self, **others: Any) -> Info:
        """The same with other facts in the place of these, for one who is to think about something
        else: ``info.but(goal="open the menu")``. What our own agent would be asked
        (:meth:`asked_as`) has them too."""
        unknown = [name for name in others if name not in self._FACTS]
        if unknown:
            raise TypeError(f"info has no {unknown[0]}: there are {', '.join(self._FACTS)}")
        return Info(self._task, {**self._others, **others}, self._instructions)

    def for_one(self, who: str) -> Info:
        """The same for one of several (:func:`members`): what the user wrote for them goes with
        everything that is asked with it."""
        told = self._told(who)
        return self if told == self._instructions else Info(self._task, self._others, told)

    def _told(self, who: str) -> Tuple[str, ...]:
        more = who.instruction if isinstance(who, Who) else ""
        same = not more or more in self._instructions
        return self._instructions if same else (*self._instructions, more)

    def note(self, text: str) -> None:
        """Has it remembered for the rest of the task."""
        if "notes" in self._others:
            self._others["notes"] = [*self._others["notes"], text]
        self._task.note(text)

    def told(self, steps: int = 12) -> str:
        """The task, what the user said since, what others told the team, the notes and the last
        ``steps`` with what came of each, in words: for a model that does not act and has
        instructions of its own."""
        text = [f"Task: {self.goal}"]
        text += [f"The user said since: {words}" for words in self.said]
        text += [f"You were told: {words}" for words in self.heard]
        kept = [one for one in self.memories if one.told or "memories" in self._others]
        if kept:
            text += ["The user's memory, from before this task:", *(f"- {one.text}" for one in kept)]
        if self.notes:
            text += ["To remember:", *(f"- {note}" for note in self.notes)]
        did = self.steps[-steps:] if steps else ()
        if did:
            text += ["The last steps:", *(f"- {one.line} -> {one.text}" for one in did)]
        return "\n".join(text)

    # ---- the screen ----

    async def look(self) -> Screen:
        """The newest screen. The steps from here on are meant for it."""
        return await self._task.looks("look")

    async def changed(self) -> Screen:
        """The next screen, once something has changed. The steps from here on are meant for it."""
        return await self._task.looks("changed")

    async def newest(self) -> Screen:
        """The newest screen, and the steps go on being meant for :attr:`screen`: to judge whether a
        plan is out of date, and for one that looks on."""
        return await self._task.newest()

    async def zoom(self, x: float, y: float, w: float, h: float) -> bytes:
        """A close-up of this part of the newest screen, given in its pixels: a JPEG at the screen's
        full resolution. Raises :class:`Refused`."""
        return await self._task.zoom(x, y, w, h)

    async def settled(self) -> Tuple[Stepped, ...]:
        """:attr:`steps`, once it is known what came of each."""
        await self._task.settled()
        return self.steps

    async def means(self, step: Union[str, Step]) -> Optional[Dict[str, Any]]:
        """What a step says, as it would be read, and nothing is done: ``{"kind": "click", "point":
        (120, 45), "control": {"number": 3, "name": "Send"}}``, the point in pixels of
        :attr:`screen`, whoever's way of writing points it has. So the steps of different models can
        be compared. None for one that is no action, or cannot be read."""
        return await self._task.means(step)

    # ---- policies ----

    async def policy_said(self, within_s: Optional[float] = None) -> bool:
        """Waits until the policy says something, begins to fail or ends, for one who does not want
        to look before; no longer than ``within_s``, when that is given. Whether it did. The next
        round has what it was."""
        try:
            await asyncio.wait_for(self._task.policy_said(), within_s)
        except asyncio.TimeoutError:
            return False
        return True

    async def policy_due(self) -> None:
        """Waits until the policy is to be looked at again, as the built-in writer does: while it
        has not said that a round of its task is over at once; then when a round ended that it may be judged by, and
        a change has played as many as that takes. Sooner when it does nothing, is held or over, or the
        last change did not go in."""
        await self._task.policy_due()

    async def policy_writing(self) -> str:
        """The instructions of the built-in way for a model that writes policies and looks on: what a
        policy is and can use, with the list of tools, and how the model answers."""
        return await self._task.policy_writing()

    async def look_back(
        self,
        from_s: float,
        to_s: float,
        every_s: Optional[float] = None,
        part: Optional[Tuple[float, float, float, float]] = None,
    ) -> Looked:
        """These seconds of the team's policy again, in its own time: its frames side by side, and beside
        each what it held then and did. All of it is recorded while the task lasts."""
        return await self._task.looked("look_back", Seconds(from_s, to_s, every_s, part))

    async def try_policy(
        self, step: Step, from_s: float, to_s: float, every_s: Optional[float] = None
    ) -> Looked:
        """Runs :func:`policy`, :func:`patch` or :func:`back` over these seconds, from the state the policy
        held when they began. Nothing it does is sent; what it would have done is told beside what the
        policy did. Code whose tick only measures and says what it finds is good for finding out."""
        return await self._task.looked("try_policy", Seconds(from_s, to_s, every_s), step=_plain(step))

    async def on_policy(
        self,
        model: str,
        request: Request,
        proven_on: Optional[Seconds] = None,
        looks: int = 12,
        learned: Sequence[str] = (),
    ) -> OnPolicy:
        """Asks a model with these instructions what becomes of the policy. What it wants to see or to try
        first it is shown, ``looks`` times at most: a tool, some seconds of the recording, a change over
        them. ``proven_on``: a change runs over these seconds first, such as the end of a round that was
        lost, and goes in when the model has seen that and answers ``put``. What the model finds out goes
        into the policy with the change it gives, and so does ``learned``, what it found before. Raises
        :class:`NoAnswer`."""
        turns = list(request.turns)
        tried: Optional[Step] = None
        found = list(learned)
        for shown in range(looks + 1):
            said = await self.write(model, replace(request, turns=turns))
            answer = await self.read_on_policy(said)
            found += [one for one in answer.learned if one not in found]
            if shown == looks:
                break
            over = answer.tries or proven_on
            changes = answer.step is not None and answer.step.policy[0] in ("whole", "patch")
            if answer.look:
                parts = [await self._task.looked("look_back", one) for one in answer.look[:6]]
                pictures = tuple(picture for one in parts for picture in one.pictures)
                seen = Looked("\n".join(one.text for one in parts), pictures)
            elif answer.show is not None and answer.step is None:
                tool = await self.tool(answer.show) or "There is none of that name."
                seen = Looked(f"The tool {answer.show}:\n{tool}")
            elif changes and over is not None and (answer.tries is not None or answer.step != tried):
                seen = await self._task.looked("try_policy", over, step=_plain(answer.step))
                tried = answer.step if seen.ran else None
                seen = replace(seen, text=seen.text + "\n`put` lets it in as it is.") if seen.ran else seen
            else:
                break
            last = "\nThat was the last look: answer now what becomes of the policy." * (shown + 1 == looks)
            turns += [Turn("assistant", [said]), Turn("user", [seen.text + last, *seen.pictures])]
        step = tried if answer.put and tried is not None else answer.step
        if step is not None and step.policy[0] in ("whole", "patch"):
            # What was only to be tried is not for the screen.
            step = None if answer.tries and not answer.put else _with_learned(step, found)
            found = [] if step else found
        return replace(answer, step=step, learned=tuple(found))

    async def read_on_policy(self, said: str) -> OnPolicy:
        """What such an answer says, read as the built-in way reads it: a policy or a patch in the
        middle of other words, ``Go on.``, ``back 3``, ``stop WHY``, or nothing."""
        return await self._task.on_policy(said)

    async def tools(self) -> Tuple[Tool, ...]:
        """What policies may call: the tools that come with the app, and then those that models wrote,
        the newest first."""
        return await self._task.tools()

    async def tool(self, name: str) -> Optional[str]:
        """The source of one; None when there is none of that name."""
        return await self._task.tool(name)

    async def kept_policies(self) -> Tuple[KeptPolicy, ...]:
        """The policies of earlier times, the newest first, ten at most: each is kept when it is over,
        the revision that did best. :func:`take_policy` gives one, or :func:`policy` with its
        source."""
        return await self._task.kept_policies()

    # ---- questions ----

    async def lines(self, model: str, request: Request) -> AsyncIterator[str]:
        """What a model writes, each line as soon as it is written. A last line that was cut in the
        middle, as the reply reached its length, is left out. Raises :class:`NoAnswer`."""
        rest, ends = "", []
        async for piece in self._pieces(model, request, ends):
            *lines, rest = (rest + piece).split("\n")
            for line in lines:
                yield line
        if rest and ends == [False]:
            yield rest

    async def write(self, model: str, request: Request) -> Written:
        """All that a model writes; its ``cut`` says when that is not all it had to say. Raises
        :class:`NoAnswer`."""
        ends: List[bool] = []
        pieces = [piece async for piece in self._pieces(model, request, ends)]
        written = Written("".join(pieces))
        written.cut = ends != [False]
        return written

    def _pieces(self, model: str, request: Request, ends: List[bool]) -> AsyncIterator[str]:
        request = replace(request, system=_with(request.system, self._told(model)))
        return self._task.pieces(model, request, ends)

    async def yes(self, model: str, question: str, *pictures: bytes) -> Answer:
        """Asks a model for a yes or a no about ``pictures``, or about :attr:`screen` without any.
        The answer is true in an ``if`` when it is a yes. A decision model can be asked too. One
        that does not answer gives an :class:`Answer` that is not for it and ``failed``."""
        return await self._asks(model, question, {}, pictures)

    async def choose(
        self,
        model: str,
        question: str,
        choices: Union[Dict[str, str], Sequence[str]],
        *pictures: bytes,
    ) -> Answer:
        """The same for which of ``choices`` it is: their names, or each with what it stands for.
        :attr:`Answer.said` is the one, :attr:`Answer.likely` how likely each is."""
        if not isinstance(choices, dict):
            choices = {name: name for name in choices}
        return await self._asks(model, question, choices, pictures)

    async def _asks(
        self, model: str, question: str, choices: Dict[str, str], pictures: Sequence[bytes]
    ) -> Answer:
        question = _with("", (*self._told(model), question))
        return await self._task.asks(model, question, choices, pictures or (self.screen.picture,))

    async def asked_as(self, model: str, whole: Optional[int] = None) -> AskedAs:
        """What our own agent with this model would be asked now, in pieces. It shows the screen the
        round is on: with another in :meth:`but` it cannot be asked. ``whole`` is how many of the
        newest :attr:`replies` are told whole, and as many as the app is set to without it; of
        those before there is a line each. Steps of your own in :meth:`but` are all told whole."""
        if "screen" in self._others:
            raise ValueError(
                "with a screen of your own in `but` nobody can be asked as our agent would be: give "
                "`Model` a View that shows it, or put it into a Request"
            )
        asked = {name: self._others[name] for name in ("goal", "said", "notes") if name in self._others}
        if self._task.noted:
            asked.setdefault("notes", self._task.notes)
        if "memories" in self._others:
            asked["memories"] = [one.number for one in self._others["memories"]]
        if "steps" in self._others:
            asked["steps"] = [vars(one) for one in self._others["steps"]]
        if whole is not None:
            asked["whole"] = whole
        asked = await self._task.asked_as(model, asked)
        return replace(asked, system=_with(asked.system, self._told(model)))


def _step(given: Union[str, Step]) -> Step:
    """What was given as a step; a line alone is one."""
    return Step(given) if isinstance(given, str) else _is(given, Step, "think")


def _steps(given: Union[str, Step]) -> List[Step]:
    """The same for all of what a model wrote: each line is one, without the last that was cut."""
    if not isinstance(given, str):
        return [_step(given)]
    lines = given.split("\n")
    if isinstance(given, Written) and given.cut:
        lines.pop()
    return [Step(line) for line in lines if line.strip()]


def _plain(step: Step) -> Dict[str, Any]:
    policy = step.policy and {step.policy[0]: step.policy[1]}
    return {**vars(step), "by": getattr(step.by, "model", step.by), "policy": policy}


def _with_learned(step: Step, found: Sequence[str]) -> Step:
    """The policy or the patch with these lines under its first one, its title or why it is made."""
    what, source = step.policy
    lines = source.split("\n")
    at = 1 if lines[0].lstrip().startswith("//") else 0
    lines[at:at] = [f"// learned: {one}" for one in found]
    return replace(step, policy=(what, "\n".join(lines)))


def _policy_step(told: Optional[Dict[str, Any]]) -> Optional[Step]:
    """The other way round: a step from what the session calls it."""
    if told is None:
        return None
    ((what, value),) = told.items()
    if what == "go_on":
        return go_on()
    steps = {"whole": policy, "patch": patch, "back": back, "take": take_policy}
    return {**steps, "stop": stop_policy}[what](value)


def _running(told: Optional[Dict[str, Any]], pictures: List[bytes]) -> Optional[Running]:
    if told is None:
        return None
    did = tuple(Acted(**one) for one in told["did"])
    said = tuple(Said(**one) for one in told["said"])
    failing = told["failing"] and Failing(**told["failing"])
    tried = tuple(Tried(**one) for one in told["tried"])
    rounds = tuple(RoundPlayed(**one) for one in told["rounds"])
    worth = tuple(Worth(**one) for one in told["worth"])
    shown = tuple(pictures[one["blob"]] for one in told["pictures"])
    parts = {"did": did, "said": said, "failing": failing, "tried": tried, "rounds": rounds, "worth": worth}
    parts["pictures"] = shown
    return Running(**{**told, **parts})


def _model(name: str) -> str:
    """The name of the model that is asked: of whoever the user picked, that of theirs."""
    if not isinstance(name, Who):
        return name
    if name.model is None:
        raise ValueError(f"{name} is a team and no model: it has a `think` to ask")
    return name.model


def _with(text: str, instructions: Sequence[str]) -> str:
    """With what the user wrote for the one that is asked after it, as our own agent has it: once,
    as what our agent is asked (:meth:`Info.asked_as`) has it already."""
    new = [one for one in instructions if f"\n\n{one}" not in f"\n\n{text}"]
    return "\n\n".join([*filter(None, [text]), *new])


#: The user's task that is thought about where this is read.
_MINE: ContextVar[Optional[_Task]] = ContextVar("mine", default=None)


def _begins(loop: asyncio.AbstractEventLoop, coro: Any, **more: Any) -> asyncio.Task:
    """Begins each asyncio task here; those that a team begins are known to be its own."""
    task = asyncio.Task(coro, loop=loop, **more)
    mine = _MINE.get()
    if mine is not None:
        mine.begun(task)
    return task


async def _given(team: Any, info: Info) -> AsyncIterator[Step]:
    """What a ``think`` gives, however it does: one after the other, one, or all at once."""
    given = team.think(info)
    if inspect.isawaitable(given):
        given = await given
    if given is None:
        return
    if isinstance(given, (str, Step)):
        for one in _steps(given):
            yield one
    elif hasattr(given, "__aiter__"):
        try:
            async for some in given:
                for one in _steps(some):
                    yield one
        finally:
            await given.aclose()
    else:
        for some in given:
            for one in _steps(some):
                yield one


# ---- what a file declares ----


#: What a :class:`Live` may rewrite.
_EVENTS = ("speaks", "silent", "heard", "typed", "said", "called", "step", "policy")


@dataclass
class LiveTool:
    """A tool the Live model may call, which :meth:`Live.called` answers."""

    name: str
    description: str
    #: What it takes, as JSON Schema with the types in capitals: ``{"type": "OBJECT", ...}``.
    parameters: Dict[str, Any] = field(default_factory=lambda: {"type": "OBJECT", "properties": {}})
    #: The model waits for the answer, and the user speaking takes the call back.
    blocking: bool = True


@dataclass(frozen=True)
class LiveCall:
    """A tool call of the Live model's."""

    id: str
    name: str
    arguments: Dict[str, Any]
    _text: str = field(repr=False, default="{}")


@dataclass(frozen=True)
class JobStep:
    """A step of the task that others do while the user talks with Live."""

    #: ``start``, ``action``, ``effect``, ``result``, ``ask``, ``say``, ``pause``, ``resume``, ``end`` and so
    #: on.
    kind: str
    text: Optional[str]
    #: The Live model handed the task over.
    handed_over: bool
    #: All that is known of it, as ``lighten watch --json`` prints it.
    all: Dict[str, Any] = field(repr=False, default_factory=dict)


class LiveCx:
    """The session, for a :class:`Live`: what is asked here is done in the order it is asked, and
    nothing here waits."""

    def __init__(self, bridge: _Bridge, call: int, told: Dict[str, Any]):
        self._bridge, self._call, self._event = bridge, call, told["event"]
        #: Nothing kept the model from acting when this happened: none of its calls was open, the
        #: user did not speak and had not stopped it, and nobody else was at a task.
        self.free: bool = told["free"]
        #: In how many of its calls the model had acted since the user last said something. What was not
        #: carried out does not count, nor a look.
        self.acted: int = told["acted"]
        #: How many of its calls that were to act came to nothing, one after the other: none of their
        #: commands ran, or nothing on the screen was different after them.
        self.in_vain: int = told["in_vain"]

    def usual(self) -> None:
        """What the app's own Live does when this happens."""
        self._tell("usual")

    # ---- what the model is told ----

    def turn(self, text: str) -> None:
        """The model is told this and answers: aloud, or with a tool."""
        self._tell("turn", text=text)

    def say(self, text: str) -> None:
        """The model says this to the user, in its own words, as soon as neither of the two speaks."""
        self._tell("say", text=text)

    def note(self, text: str, at_once: bool = False) -> None:
        """The model is told this and does not answer. Notes go to it together every few seconds,
        or ``at_once``."""
        self._tell("note", text=text, at_once=at_once)

    def wake(self, text: str, last: bool = False) -> None:
        """The model is told this and may answer with a tool. What it says is not played, unless this
        is the ``last`` of its kind."""
        self._tell("wake", text=text, last=last)

    # ---- a call of the model's ----

    def run(self, call: LiveCall) -> None:
        """Does what the call says, for one of the app's own tools, and answers it."""
        self._tell("run", id=call.id, name=call.name, text=call._text)

    def answer(self, call: LiveCall, text: str) -> None:
        self._tell("answer", id=call.id, text=text)

    def act(self, call: LiveCall, *commands: str) -> None:
        """Runs commands, three at most, such as ``click 10 20``. The call is answered with what became
        of each, and with the screen as they left it."""
        self._tell("act", id=call.id, commands=list(commands))

    def hand_over(self, call: LiveCall, job: str) -> None:
        """Hands ``job`` to those who do the tasks, or passes it on to them when they are at one."""
        self._tell("hand_over", id=call.id, text=job)

    def stop_job(self, call: LiveCall) -> None:
        """Stops the task under way."""
        self._tell("stop_job", id=call.id)

    # ---- the task under way ----

    def hold(self, seconds: Optional[float] = None) -> None:
        """Holds the next action of the task under way back, for what the user is saying may be about
        it: until :meth:`let_go`, or, said again with ``seconds``, until these have passed."""
        self._tell("hold", seconds=seconds)

    def let_go(self) -> None:
        self._tell("let_go")

    def _tell(self, method: str, **params: Any) -> None:
        self._bridge.tell(method, {"call": self._call, "event": self._event, **params})


class Live:
    """How Live works for a team: given to it as :attr:`Parts.live`. The sound goes straight between
    the user and the model. What else happens calls one of the methods here, one after the other, and
    what is to be done about it is asked of the :class:`LiveCx`. A method that is left alone does what
    the app's own Live does, without this process; one that is rewritten may still ask for that with
    :meth:`LiveCx.usual`. Each may be an ``async def``.

        class Brief(Live):
            instructions = "{usual}\\nAnswer in ten words at most."

            def step(self, cx, step):
                if step.kind in ("ask", "end"):
                    cx.usual()  # and says nothing of the others
    """

    #: What the model is told. ``{usual}`` stands for what the app's own is told with the same
    #: :attr:`tools`: how it writes commands, and when it hands a job over; without ``"act"``, that it hands
    #: over all there is to do.
    instructions: str = "{usual}"
    #: What it may call: the app's ``"act"``, ``"delegate"`` and ``"policy"``, and any :class:`LiveTool`.
    #: None: the app's.
    tools: Optional[Sequence[Union[str, LiveTool]]] = None

    def speaks(self, cx: LiveCx) -> Any:
        """The user begins to speak. What the model was saying is not played any more."""
        cx.usual()

    def silent(self, cx: LiveCx) -> Any:
        """The user is silent again."""
        cx.usual()

    def heard(self, cx: LiveCx, text: str) -> Any:
        """What the user says, as it is written down: a piece of it."""
        cx.usual()

    def typed(self, cx: LiveCx, text: str) -> Any:
        """Words typed for the user, which the model has already."""
        cx.usual()

    def said(self, cx: LiveCx, text: str) -> Any:
        """The model has said this, and nobody spoke over it."""
        cx.usual()

    def called(self, cx: LiveCx, call: LiveCall) -> Any:
        """The model calls a tool and waits for the answer."""
        cx.usual()

    def step(self, cx: LiveCx, step: JobStep) -> Any:
        """A step of the task under way, which others do."""
        cx.usual()

    def policy(self, cx: LiveCx, text: str, over: bool) -> Any:
        """Something the model's policy says; ``over``: it has ended."""
        cx.usual()


class LookCx(StepCx):
    """The session, for a :class:`Look`. Each model writes places in its own way, in pixels or from 0
    to 1000: what stands in its line goes to :meth:`zoom` as it is, or through :meth:`pixels`."""

    def __init__(self, bridge: _Bridge, call: int, told: Dict[str, Any], written: str):
        super().__init__(bridge, call, told["who"])
        #: When the model asked, in seconds since the task began, as :attr:`Past.at_s` is counted.
        self.at_s: float = told["at_s"]
        self._image, self._written_in = told["image"], told["written_in"]
        self._written = written

    def pixels(self, x: float, y: float) -> Tuple[float, float]:
        """A place as the model wrote it, in the pixels of :meth:`screen`."""
        try:
            return (
                float(x) * self._image[0] / self._written_in[0],
                float(y) * self._image[1] / self._written_in[1],
            )
        except (TypeError, ValueError):
            raise _not_so(self._written) from None

    async def zoom(self, x: float, y: float, w: float, h: float) -> bytes:
        """A close-up of this part of the screen, given as the model wrote it: a JPEG at the screen's
        full resolution. Raises :class:`Refused`."""
        return await super().zoom(*self.pixels(x, y), *self.pixels(w, h))


class Look:
    """A way to look that every model of the team has beside the app's ``zoom``, ``find`` and ``recent``:
    those that do the tasks, Live, and what a :meth:`Team.think` asks or gives as a step. A model asks for it
    in a line of its own, and has what it shows with the next screen, or in the answer to its call. It does
    nothing on the screen. Given to the team as :attr:`Parts.looks`.

        class Back(Look):
            word = "back"
            told = "back S               the screen as it was S seconds ago: back 20"
            keeps = 50

            async def look(self, cx, seconds):
                then = min(await cx.screens(), key=lambda one: abs(cx.at_s - one.at_s - seconds))
                return f"The screen {cx.at_s - then.at_s:.0f} s ago:", then.picture
    """

    #: What its line begins with: small letters, digits, ``-`` and ``_``, and no command of the app's.
    word: str = ""
    #: What the models are told of it: how it is written, some spaces, and what it shows.
    told: str = ""
    #: How many older screens it needs (:meth:`StepCx.screens`).
    keeps: int = 0
    #: Then the model is told that it did not answer.
    seconds: float = 10.0

    async def look(self, cx: LookCx, *given: Any) -> Any:
        """What the model is told and shown: a text, a picture as the bytes of a JPEG, or several of them. Its
        parameters are what stands after the word, a word each, and the last is all that is left. A number
        comes as a number; a parameter declared a ``float``, an ``int`` or a ``str`` is one, or the
        model is told how the line is written. Raise :class:`Refused` to tell it why there is nothing to
        see."""
        raise NotImplementedError(f"{type(self).__name__} has no look")


def _not_so(told: str) -> Refused:
    return Refused(f"it is written so: {' '.join(told.split())}")


def _after_the_word(look: Look, text: str) -> List[Any]:
    """What stands after the word of its line, for the parameters of its ``look``."""
    takes = list(inspect.signature(look.look).parameters.values())[1:]
    try:
        kinds = get_type_hints(look.look)
    except Exception:
        kinds = {}
    given: List[Any] = []
    left = text.strip()

    def next_of(kind: Any, all_of_it: bool) -> Any:
        nonlocal left
        end = left.find('"', 1) if left.startswith('"') else -1
        if end > 0 and (not all_of_it or end == len(left) - 1):
            word, left = left[1:end], left[end + 1 :].strip()
        elif all_of_it:
            word, left = left, ""
        else:
            word, _, left = left.partition(" ")
            left = left.strip()
        if kind is str:
            return word
        try:
            number = float(word)
        except ValueError:
            if kind in (int, float):
                raise _not_so(look.told) from None
            return word
        return int(number) if number.is_integer() and kind is not float else number

    for at, one in enumerate(takes):
        kind = kinds.get(one.name)
        if one.kind is one.VAR_POSITIONAL:
            while left:
                given.append(next_of(kind, False))
        elif one.kind in (one.POSITIONAL_ONLY, one.POSITIONAL_OR_KEYWORD):
            if not left:
                if one.default is one.empty:
                    raise _not_so(look.told)
                break
            given.append(next_of(kind, at == len(takes) - 1))
    if left:
        raise _not_so(look.told)
    return given


def _arguments(text: str) -> Dict[str, Any]:
    try:
        given = json.loads(text)
    except ValueError:
        return {}
    return given if isinstance(given, dict) else {}


@dataclass
class Parts:
    """What a team works with besides its own ``run``."""

    #: The hand all share.
    hand: Optional[Hand] = None
    #: A hand or a round of its own for the member of this name.
    hands: Dict[str, Hand] = field(default_factory=dict)
    rounds: Dict[str, Round] = field(default_factory=dict)
    #: Other members in code, by the names they are given work by.
    written: Dict[str, Member] = field(default_factory=dict)
    #: How Live works for the team. None: as the app's own does.
    live: Optional[Live] = None
    #: Ways to look that all its models have, Live too.
    looks: Sequence[Look] = ()


#: The two switches of the app, and both on at once, by what a team calls them.
_SWITCHES = ("live", "persistent", "live+persistent")

#: What the app has for every team that wants it, by the names it has in a file.
_BLOCKS = ("hand", "policy", "cli_agents")


@dataclass
class TeamConfig:
    """What a team states of itself. What it does not state is not there."""

    #: Which switches the user may turn on with it: ``"live"``, for tasks while they talk with a
    #: Live model; ``"persistent"``, for tasks that go on until the goal is reached; and
    #: ``"live+persistent"`` for each of them and both at once. State what you have tried.
    takes: Sequence[str] = ()
    #: What of the app's own it has beside its values: ``"hand"``, the small models that find things
    #: and check what its members do; ``"policy"``, that these can ask for a policy; ``"cli_agents"``, that
    #: they can hand work to the command-line agents. Settings shows those with it, and what is not
    #: named is not there for it. None: all three. How long it may take holds for every team, and what
    #: happens while Live is on for each that takes it.
    blocks: Optional[Sequence[str]] = None

    def __post_init__(self) -> None:
        for name, there, known in (
            ("takes", self.takes, _SWITCHES),
            ("blocks", self.blocks or (), _BLOCKS),
        ):
            unknown = [one for one in there if one not in known]
            if unknown:
                raise ValueError(f"{name} is of {', '.join(known)}, and {unknown[0]!r} is none")

    def _takes(self) -> Dict[str, bool]:
        both = "live+persistent" in self.takes
        return {
            "live": both or "live" in self.takes,
            "persistent": both or "persistent" in self.takes,
            "both": both,
        }


class Team(Member):
    """A team, as Settings offers it. A subclass has an ``id`` and a ``title``,
    and what the user fills in as attributes made by :func:`member`, :func:`judge_model`,
    :func:`seconds` and so on.

    It has a :meth:`think`, which says the next step round after round, or a ``run``, which gives
    work to others. Without either the agents do the tasks, as they do without a team, with what
    :meth:`parts` gives them."""

    #: What a file with its values calls it, with ``@`` and this file's name after it. Letters,
    #: digits and dashes, and no other class in the file has it.
    id: str = ""
    #: It goes up when a value changes its meaning or goes away.
    version: int = 1
    title: Text = ""
    info: Text = ""
    #: How Settings shows the values: sections, as docs/use/teams.md has them. None: the models, and
    #: then the others, in the order they are declared.
    page: Optional[List[Dict[str, Any]]] = None
    #: How many older screens it needs (:attr:`Info.screens`).
    keeps: int = 0

    def __init__(self, **values: Any):
        """With the user's values by name; one that is not given has its default. A team made in
        :meth:`parts` is given its own this way."""
        for name, param in _params(type(self)):
            value = values.pop(name, param.default)
            setattr(self, name, _parts()._made(param.of, value) if param.kind == "part" else value)
        if values:
            raise TypeError(f"{type(self).__name__} has no value called {next(iter(values))}")

    def members(self) -> List[str]:
        """Left alone, whoever was chosen for a value of the kind ``member`` or ``members``."""
        named: List[str] = []
        for name, param in _params(type(self)):
            value = getattr(self, name)
            if param.kind in ("member", "any_model") and value:
                named.append(value)
            elif param.kind == "members" and value:
                named.extend(value)
        return list(dict.fromkeys(named))

    async def think(self, info: Info) -> AsyncIterator[Union[str, Step]]:
        """The next steps, for the screen as it is: asked anew each round, until one of them is
        ``done`` or ``fail WHY``. An async generator: each step is done as soon as it is given, and
        the next is asked for once it went out, not once its effect is known. It may also return a
        line, a :class:`Step`, a list of them, or None. New words of the user's, a pause and Stop
        close it where it waits. The team is made anew for each task, so what it keeps in ``self`` is
        of this one."""
        raise NotImplementedError(f"{type(self).__name__} has no think")
        yield

    def config(self) -> TeamConfig:
        """What it states of itself, with the user's values filled in. It is asked in a process of
        its own, before a session starts and for Settings, which shows teams whose values are not
        all there yet: those are None. Left alone, the team takes neither switch."""
        return TeamConfig()

    def parts(self) -> Parts:
        """A hand, rounds and other members of its own. Read when the session starts, and like
        :meth:`config` for Settings, which says beside a team with a hand of its own that what is
        set there to find and check things is not for it."""
        return Parts()


def _parts() -> Any:
    """The module with the parts, which needs all that is here first."""
    import realtime_parts

    return realtime_parts


def _params(team: type) -> List[Tuple[str, Param]]:
    found: Dict[str, Param] = {}
    for one in reversed(team.__mro__):
        for name, value in vars(one).items():
            if isinstance(value, Param):
                found[name] = value
    return list(found.items())


# ---- the other end ----


class _Pictures(List[bytes]):
    """The pictures that go with a message, each once."""

    def put(self, picture: bytes) -> Dict[str, int]:
        for at, one in enumerate(self):
            if one is picture:
                return {"blob": at}
        if not isinstance(picture, (bytes, bytearray, memoryview)):
            raise TypeError(f"a picture is the bytes of a JPEG, not {type(picture).__name__}")
        self.append(picture)
        return {"blob": len(self) - 1}


def _pair(point: Any) -> Optional[Tuple[float, float]]:
    return None if point is None else (point[0], point[1])


def _seen(answer: Any, pictures: List[bytes]) -> Screen:
    """A screen of an :class:`Info`."""

    def control(one: Any) -> Control:
        of = one["element"]
        rect = of["rect"]
        return Control(
            one["number"], of["role"], of.get("name"), of.get("value"), of["enabled"],
            (rect["x"], rect["y"], rect["w"], rect["h"]), of.get("within"),
            of.get("out_of_sight", False),
        )  # fmt: skip

    return Screen(
        answer["frame"],
        pictures[answer["picture"]["blob"]],
        size=tuple(answer["size"]),
        controls=tuple(control(one) for one in answer["controls"]),
        window=answer["window"],
        pointer=_pair(answer["pointer"]),
        text=answer["text"],
    )


def _place(answer: Any) -> Place:
    point = answer["point"] and tuple(answer["point"])
    return Place(point, answer["control"], answer["words"], answer["number"])


def _sent(answer: Any, pictures: List[bytes]) -> Sent:
    ran = answer["ran"]
    if ran is not None:
        before = ran["before"] and pictures[ran["before"]["blob"]]
        after = pictures[ran["after"]["blob"]]
        ran = Ran(before, after, Effect(**ran["looks"]), tuple(ran["beside"]))
    return Sent(answer["id"], answer["line"], answer["action"], ran, answer["number"])


def _turn(turn: Any, pictures: List[bytes]) -> Turn:
    parts = [one if isinstance(one, str) else pictures[one["blob"]] for one in turn["parts"]]
    return Turn(turn["role"], parts)


def _request(answer: Any, pictures: List[bytes]) -> Request:
    turns = [_turn(turn, pictures) for turn in answer["turns"]]
    return Request(answer["system"], turns, answer["max_output_tokens"], answer["effort"])


def _request_sent(request: Request, pictures: _Pictures, had: Sequence[bytes]) -> Dict[str, Any]:
    """Pictures the other side `had` go back as their numbers."""

    def part(one: Union[str, bytes]) -> Any:
        if isinstance(one, str):
            return one
        for at, picture in enumerate(had):
            if one is picture:
                return {"had": at}
        return pictures.put(one)

    if not isinstance(request, Request):
        raise TypeError(f"a model is asked a Request, not {type(request).__name__}")
    turns = [{"role": turn.role, "parts": [part(one) for one in turn.parts]} for turn in request.turns]
    return {
        "system": request.system,
        "turns": turns,
        "max_output_tokens": request.max_output_tokens,
        "effort": request.effort,
    }


_RAISED, _REFUSED, _NO_ANSWER = -32000, -32001, -32002


class _Work:
    """A call of the other side's under way."""

    def __init__(self) -> None:
        self.task: Optional[asyncio.Task] = None
        self.told = None  # type: Any
        #: What :meth:`Member.told` raised.
        self.raised: Optional[BaseException] = None
        #: What came for a :class:`Live` before it listened.
        self.early: List[Dict[str, Any]] = []


class _Bridge:
    """The way to the session and back: messages of JSON-RPC 2.0, one a line. ``blobs`` says how
    many bytes of pictures follow the line, and ``settle`` asks to be told when all this message
    set off here has been done."""

    def __init__(self, out: io.BufferedWriter):
        self.numbers = itertools.count(1)
        self._out = out
        # What was asked and is not answered: by its number, with the call it is for.
        self._asked: Dict[int, Tuple[int, asyncio.Future]] = {}
        self._works: Dict[int, _Work] = {}
        # The tasks that are thought about, by the call each is.
        self._tasks: Dict[int, _Task] = {}
        # What was asked for in pieces: where they go.
        self._pieces: Dict[int, asyncio.Queue] = {}
        self._settles: List[Any] = []
        self._pings: List[int] = []
        self._objects: List[Any] = []
        self._teams: Dict[str, type] = {}

    # ---- out ----

    def send(self, message: Dict[str, Any], pictures: Sequence[bytes] = ()) -> None:
        message = {"jsonrpc": "2.0", **message}
        if pictures:
            message["blobs"] = [len(picture) for picture in pictures]
        line = json.dumps(message, separators=(",", ":"), allow_nan=False)
        self._out.write(line.encode() + b"\n")
        for picture in pictures:
            self._out.write(picture)
        self._out.flush()

    def tell(self, method: str, params: Dict[str, Any]) -> None:
        self.send({"method": method, "params": params})

    def ask(
        self, call: int, method: str, params: Dict[str, Any], pictures: Sequence[bytes]
    ) -> Tuple[int, asyncio.Future]:
        number = next(self.numbers)
        self.send({"id": number, "method": method, "params": {"call": call, **params}}, pictures)
        answer = asyncio.get_running_loop().create_future()
        self._asked[number] = (call, answer)
        return number, answer

    async def answer(
        self, call: int, method: str, params: Dict[str, Any], pictures: Sequence[bytes]
    ) -> Tuple[Any, List[bytes]]:
        number, answer = self.ask(call, method, params, pictures)
        try:
            return await answer
        except asyncio.CancelledError:
            if self._asked.pop(number, None):
                self.tell("$/cancelRequest", {"call": call, "id": number})
            raise

    async def pieces(
        self,
        call: int,
        method: str,
        params: Dict[str, Any],
        pictures: Sequence[bytes],
        ends: List[bool],
    ) -> AsyncIterator[str]:
        """An answer as it comes. Its end goes into ``ends``: whether it was cut."""
        number, over = self.ask(call, method, params, pictures)
        pieces = self._pieces[number] = asyncio.Queue()
        over.add_done_callback(lambda _: pieces.put_nowait(None))
        try:
            while (piece := await pieces.get()) is not None:
                yield piece
            ends.append(over.result()[0]["cut"])
        finally:
            del self._pieces[number]
            if self._asked.pop(number, None):
                self.tell("$/cancelRequest", {"call": call, "id": number})

    def idle(self) -> None:
        """All that could run has run."""
        settles, self._settles = self._settles, []
        for settle in settles:
            self.tell("settled", settle)
        pings, self._pings = self._pings, []
        for ping in pings:
            self.send({"id": ping, "result": None})

    # ---- in ----

    async def read(self, into: asyncio.StreamReader) -> None:
        while True:
            line = await into.readline()
            if not line:
                # The session is over.
                os._exit(0)
            message = json.loads(line)
            pictures = [await into.readexactly(size) for size in message.get("blobs", ())]
            self.take(message, pictures)

    def take(self, message: Dict[str, Any], pictures: List[bytes]) -> None:
        if "settle" in message:
            self._settles.append(message["settle"])
        number, method = message.get("id"), message.get("method")
        params = message.get("params") or {}
        if method is None:
            _, answer = self._asked.pop(number, (0, None))
            if answer is None or answer.done():
                return
            error = message.get("error")
            if error is None:
                answer.set_result((message.get("result"), pictures))
            else:
                kind = Refused if error["code"] == _REFUSED else NoAnswer
                why = kind(error["message"])
                if isinstance(why, NoAnswer):
                    why._failure = (error.get("data") or {}).get("failure")
                answer.set_exception(why)
        elif method == "ping":
            self._pings.append(number)
        elif method == "$/cancelRequest":
            self._ends(params["id"])
        elif method == "told":
            self._told(params)
        elif method == "happens":
            work = self._works.get(params["call"])
            if work is not None:
                (work.told or work.early.append)(params)
        elif method == "piece":
            pieces = self._pieces.get(params["of"])
            if pieces is not None:
                pieces.put_nowait(params["text"])
        elif method in ("round", "cut", "steps"):
            task = self._tasks.get(params["call"])
            if task is None:
                return
            if method == "round":
                task.begins(params, pictures)
            elif method == "steps":
                task.knows(params["steps"])
            else:
                task.cut()
        else:
            work = self._works[number] = _Work()
            code = getattr(self, "_on_" + method)(work, number, params, pictures)
            work.task = asyncio.get_running_loop().create_task(self._serve(work, number, code))

    def _ends(self, number: int) -> None:
        work = self._works.pop(number, None)
        if work is not None:
            work.task.cancel()
            self._forget(number)

    def _forget(self, call: int) -> None:
        """Whatever still waits for something of a call that is over ends."""
        for number, (of, answer) in list(self._asked.items()):
            if of == call:
                del self._asked[number]
                answer.cancel()

    def _told(self, params: Dict[str, Any]) -> None:
        work = self._works.get(params.pop("call"))
        if work is None:
            return
        try:
            work.told(Words(params["text"], params["by"], params["instructs"], params["number"]))
        except Exception as error:
            work.raised = error
            work.task.cancel()

    async def _serve(self, work: _Work, number: int, code: Any) -> None:
        try:
            result, pictures = await code
            # Otherwise nobody wants it any more.
            if number in self._works:
                self.send({"id": number, "result": result}, pictures)
        except (Exception, asyncio.CancelledError) as error:
            if number in self._works:
                self.send({"id": number, "error": _error(work.raised or error)})
        if self._works.pop(number, None):
            self._forget(number)

    async def _on_load(self, _work: Any, _number: int, params: Any, pictures: List[bytes]) -> Any:
        """Runs the user's file, and says which teams and parts it declares, and which parts there
        are without it."""
        module = types.ModuleType(params["name"])
        module.__file__ = params["path"]
        _FILES.append(params["path"])
        sys.modules[params["name"]] = module
        exec(compile(pictures[0], params["path"], "exec"), module.__dict__)
        declared = []
        for one in list(vars(module).values()):
            ours = isinstance(one, type) and issubclass(one, Team)
            if ours and one.__module__ == params["name"] and one.id:
                self._teams[one.id] = one
                # As the configuration calls it, for one in the place of a member of another file's.
                self._teams[f"{one.id}@{os.path.basename(params['path'])}"] = one
                declared.append(_declared(one))
        parts = _parts()._add(vars(module), params["name"], os.path.basename(params["path"]))
        return {
            "teams": declared,
            "parts": [_declared_part(one) for one in parts],
            "ready": [_declared_part(one) for one in _parts()._READY],
        }, ()

    def team(self, params: Any) -> Team:
        """The team with the user's values."""
        kind = self._teams[params["id"]]

        def who(name: str) -> Who:
            one = Who(name)
            one.model = params["models"].get(name)
            return one

        def whoever(of: Any, name: Optional[str] = None) -> Who:
            """In a team that thinks: a model by its name, or another such team."""
            if isinstance(of, str):
                one = Who(name or of)
                one.model = of
            else:
                one = Who(name or of["class"])
                one.team = self.team({"id": of["class"], "values": of["params"], "models": {}})
            return one

        values = dict(params["values"])
        if _thinks(kind):
            for name, param in _params(kind):
                if param.kind in ("member", "any_model") and values.get(name):
                    values[name] = whoever(values[name])
                elif param.kind == "members" and values.get(name):
                    several = [(whoever(one["model"], one["name"]), one) for one in values[name]]
                    for who_, one in several:
                        who_.instruction = one.get("instruction") or ""
                    values[name] = [who_ for who_, _ in several]
            return kind(**values)
        for name, param in _params(kind):
            if param.kind in ("member", "any_model") and values.get(name):
                values[name] = who(values[name])
            elif param.kind == "members" and values.get(name):
                values[name] = [who(one) for one in values[name]]
        return kind(**values)

    async def _on_config(self, _work: Any, _number: int, params: Any, _: Any) -> Any:
        """What the team states of itself."""
        team = self.team(params)
        config = _is(team.config(), TeamConfig, "config")
        try:
            parts = team.parts()
            hand, hands = parts.hand is not None, list(parts.hands)
        except Exception:
            # Settings asks before all values are there too. When a session starts it is told.
            hand, hands = False, []
        blocks = None if config.blocks is None else list(config.blocks)
        return {"takes": config._takes(), "hand": hand, "hands": hands, "blocks": blocks}, ()

    async def _on_make(self, _work: Any, _number: int, params: Any, _: Any) -> Any:
        """Makes the team, and says what it works with."""
        team = self.team(params)
        parts = _is(team.parts(), Parts, "parts")
        runs = type(team).run is not Member.run
        thinks = {"name": type(team).__name__, "keeps": keeps(team)} if _thinks(team) else None
        return {
            "thinks": thinks,
            "team": self._member(team) if runs else None,
            "hand": parts.hand and self._steps(parts.hand, Hand, ("find", "act", "check", "verify")),
            "hands": {
                name: self._steps(hand, Hand, ("find", "act", "check", "verify"))
                for name, hand in parts.hands.items()
            },
            "rounds": {
                name: self._steps(one, Round, ("see", "decide"))
                for name, one in parts.rounds.items()
            },
            "written": {name: self._member(one) for name, one in parts.written.items()},
            "live": parts.live and self._live(parts.live),
            "looks": [self._look(one) for one in parts.looks],
        }, ()

    def _look(self, look: Look) -> Dict[str, Any]:
        _is(look, Look, "a look")
        if not look.told.strip().startswith(look.word):
            raise ValueError(f"told of {type(look).__name__} begins with its word: {look.word} …")
        return {
            "object": self._object(look),
            "word": look.word,
            "told": look.told,
            "keeps": look.keeps,
            "seconds": look.seconds,
        }

    async def _on_look(self, _work: Any, number: int, params: Any, _: Any) -> Any:
        look = self._objects[params["object"]]
        shown = look.look(LookCx(self, number, params, look.told), *_after_the_word(look, params["with"]))
        shown = await shown if inspect.isawaitable(shown) else shown
        texts, pictures = [], _Pictures()
        named = []
        for one in shown if isinstance(shown, (list, tuple)) else [shown]:
            if isinstance(one, str):
                texts.append(one)
            elif one is not None:
                named.append(pictures.put(one))
        return {"text": "\n".join(texts), "pictures": named}, pictures

    def _live(self, live: Live) -> Dict[str, Any]:
        _is(live, Live, "a live")
        own = [name for name in _EVENTS if getattr(type(live), name) is not getattr(Live, name)]
        tools = live.tools
        return {
            "object": self._object(live),
            "rewritten": own,
            "instructions": live.instructions,
            "tools": tools and [one if isinstance(one, str) else vars(one) for one in tools],
        }

    def _object(self, one: Any) -> int:
        self._objects.append(one)
        return len(self._objects) - 1

    def _member(self, one: Member) -> Dict[str, Any]:
        _is(one, Member, "a member")
        if inspect.iscoroutinefunction(one.told):
            raise TypeError(f"told of {type(one).__name__} returns at once: it is no async function")
        told = type(one).told is not Member.told
        return {"object": self._object(one), "members": list(one.members()), "told": told}

    def _steps(self, one: Any, base: type, steps: Sequence[str]) -> Dict[str, Any]:
        _is(one, base, f"a {base.__name__.lower()}")
        own = [step for step in steps if getattr(type(one), step) is not getattr(base, step)]
        unknown = set(one.limits) - {*steps, *(("permit",) if base is Hand else ())}
        if unknown:
            raise ValueError(f"limits of {type(one).__name__} has no step {sorted(unknown)[0]}")
        made = {
            "object": self._object(one),
            "name": type(one).__name__,
            "steps": own,
            "limits": one.limits,
        }
        if base is Hand:
            waits = one.wait_for_effect
            made["waits"] = waits if isinstance(waits, bool) else list(waits)
        return made

    def _on_think(self, _work: Any, number: int, params: Any, _: Any) -> Any:
        """Has a team think about one of the user's tasks, until that is over."""
        self._tasks[number] = _Task(self, number, params)

        async def until_over() -> Any:
            try:
                await asyncio.Future()
            finally:
                self._tasks.pop(number).over()

        return until_over()

    async def _on_live(self, work: _Work, number: int, params: Any, _: Any) -> Any:
        """Tells one of the file's own what happens while Live is on, one thing after the other."""
        live = self._objects[params["object"]]
        events: asyncio.Queue = asyncio.Queue()
        for told in work.early:
            events.put_nowait(told)
        work.told = events.put_nowait
        while True:
            told = await events.get()
            cx = LiveCx(self, number, told)
            name, given = told["name"], told["with"]
            if name == "called":
                arguments = given[0]["arguments"]
                given = [LiveCall(given[0]["id"], given[0]["name"], _arguments(arguments), arguments)]
            elif name == "step":
                step = given[0]["step"]
                given = [JobStep(step["step"], step.get("text"), given[0]["handed_over"], step)]
            done = getattr(live, name)(cx, *given)
            if inspect.isawaitable(done):
                await done

    def _on_run(self, work: _Work, number: int, params: Any, _: Any) -> Any:
        team = self._objects[params["object"]]
        cx = Cx(self, number, params["who"])
        work.told = lambda words: team.told(cx, words)
        goal = Goal(params["what"], tuple(params["user"]))

        async def run() -> Any:
            try:
                done = _is(await team.run(cx, goal), Done, "run")
            except (NoAnswer, Refused) as why:
                done = Done.no(str(why))
            return {"ok": done.ok, "text": done.text}, ()

        return run()

    async def _on_find(self, _work: Any, number: int, params: Any, pictures: List[bytes]) -> Any:
        hand, cx, a = self._step(number, params, pictures)
        return _is(await hand.find(cx, a), Place, "find")._sent(), ()

    async def _on_act(self, _work: Any, number: int, params: Any, pictures: List[bytes]) -> Any:
        hand, cx, a = self._step(number, params, pictures)
        sent = _is(await hand.act(cx, a, _place(params["at"])), Sent, "act")
        return {"sent": sent._number}, ()

    async def _on_check(self, _work: Any, number: int, params: Any, pictures: List[bytes]) -> Any:
        hand, cx, a = self._step(number, params, pictures)
        check = _is(await hand.check(cx, a, _place(params["at"])), Check, "check")
        # The question may have been put with `ask_first` as well.
        if check.kind == "go" and a.confirm != params["a"]["confirm"]:
            check = Check.ask(a.confirm)
        return {"kind": check.kind, "text": check.text}, ()

    async def _on_verify(self, _work: Any, number: int, params: Any, pictures: List[bytes]) -> Any:
        hand = self._objects[params["object"]]
        cx = StepCx(self, number, params["who"])
        effect = _is(await hand.verify(cx, _sent(params["sent"], pictures)), Effect, "verify")
        return {"changed": effect.changed, "text": effect.text}, ()

    async def _on_see(self, _work: Any, number: int, params: Any, pictures: List[bytes]) -> Any:
        one = self._objects[params["object"]]
        view = RoundView(self, number, params["view"], pictures)
        view = _is(await one.see(StepCx(self, number, view.who), view), RoundView, "see")
        pictures = _Pictures()
        return view._sent(pictures), pictures

    async def _on_decide(self, _work: Any, number: int, params: Any, pictures: List[bytes]) -> Any:
        one = self._objects[params["object"]]
        view = RoundView(self, number, params["view"], pictures)
        reply = await one.decide(StepCx(self, number, view.who), view)
        return reply if isinstance(reply, str) else _is(reply, Reply, "decide").text, ()

    def _step(self, number: int, params: Any, pictures: List[bytes]) -> Tuple[Any, StepCx, Proposal]:
        hand, a = self._objects[params["object"]], params["a"]
        return hand, StepCx(self, number, a["who"]), Proposal(**{**a, "picture": pictures[0]})


def _is(one: Any, kind: type, what: str) -> Any:
    if not isinstance(one, kind):
        raise TypeError(f"{what} is to give a {kind.__name__}, not {type(one).__name__}")
    return one


def _thinks(team: Any) -> bool:
    kind = team if isinstance(team, type) else type(team)
    return kind.think is not Team.think


def _declared(team: type) -> Dict[str, Any]:
    if _thinks(team) and team.run is not Member.run:
        raise TypeError(f"{team.__name__} has a think and a run: a team has one of the two")
    return {
        "id": team.id,
        "version": team.version,
        "title": team.title,
        "info": team.info,
        "params": _declared_params(team),
        "page": team.page,
        "config": team.config is not Team.config or team.parts is not Team.parts,
        "thinks": _thinks(team),
    }


def _declared_part(part: Any) -> Dict[str, Any]:
    return {
        "of": part.of,
        "id": part.id,
        "title": part.title,
        "info": part.info,
        "params": _declared_params(part),
        "page": part.page,
    }


def _declared_params(one: type) -> List[Dict[str, Any]]:
    return [
        {
            "name": name,
            "kind": param.kind,
            "title": param.title,
            "info": param.info,
            "default": param.default,
            "none": param.none,
            "min": param.min,
            "max": param.max,
            "max_of": param.max_of,
            "choices": list(param.choices),
            "of": param.of,
        }
        for name, param in _params(one)
    ]


def _error(error: BaseException) -> Dict[str, Any]:
    if isinstance(error, Refused):
        return {"code": _REFUSED, "message": str(error)}
    if isinstance(error, NoAnswer):
        of: Optional[BaseException] = error
        while isinstance(of, NoAnswer) and of._failure is None:
            of = of.__cause__
        failure = of._failure if isinstance(of, NoAnswer) else None
        return {"code": _NO_ANSWER, "message": str(error), "data": {"line": None, "failure": failure}}
    traceback.print_exception(type(error), error, error.__traceback__)
    last = " ".join(traceback.format_exception_only(type(error), error)[-1].split())
    # The place in the user's own files, the innermost.
    frames = traceback.extract_tb(error.__traceback__)
    places = [(frame.filename, frame.lineno) for frame in frames if frame.filename in _FILES]
    if isinstance(error, SyntaxError):
        places.append((error.filename, error.lineno))
    file, line = places[-1] if places else (None, None)
    return {"code": _RAISED, "message": last, "data": {"line": line, "file": file and os.path.basename(file)}}


#: The user's files that run here.
_FILES: List[str] = []


class _Selector(selectors.DefaultSelector):
    """Says when the loop is about to wait: then all that could run has run."""

    idle = staticmethod(lambda: None)

    def select(self, timeout: Optional[float] = None) -> Any:
        if timeout is None or timeout > 0:
            self.idle()
        return super().select(timeout)


def _serve(into: int, out: int, hello: int) -> None:
    """Answers the program at the other end of these two descriptors until it goes, its ``hello``
    first."""

    def ends_with_the_app() -> None:
        # Code that only computes does not see that nobody is at the other end any more.
        while os.getppid() == app:
            time.sleep(1)
        os._exit(0)

    def reads(loop: asyncio.AbstractEventLoop, reader: asyncio.StreamReader) -> None:
        # On Windows no loop that waits for a selector reads a pipe, and a process keeps the number
        # of a parent that is gone: this thread reads, and sees the other end close.
        while data := os.read(into, 1 << 16):
            loop.call_soon_threadsafe(reader.feed_data, data)
        os._exit(0)

    app = os.getppid()
    if sys.platform != "win32":
        threading.Thread(target=ends_with_the_app, daemon=True).start()

    async def main() -> None:
        loop = asyncio.get_running_loop()
        reader = asyncio.StreamReader(limit=1 << 26)
        if sys.platform == "win32":
            threading.Thread(target=reads, args=(loop, reader), daemon=True).start()
        else:
            await loop.connect_read_pipe(lambda: asyncio.StreamReaderProtocol(reader), os.fdopen(into, "rb", 0))
        bridge = _Bridge(os.fdopen(out, "wb", 1 << 16))
        selector.idle = bridge.idle
        version = ".".join(str(part) for part in sys.version_info[:3])
        bridge.send({"id": hello, "result": {"protocol": PROTOCOL, "python": version}})
        await bridge.read(reader)

    selector = _Selector()
    loop = asyncio.SelectorEventLoop(selector)
    loop.set_task_factory(_begins)
    asyncio.set_event_loop(loop)
    try:
        loop.run_until_complete(main())
    except BrokenPipeError:
        # The session is over.
        os._exit(0)


# The parts, which are made with what is above, go to whoever imports this.
from realtime_parts import *  # noqa: E402, F401, F403
from realtime_parts import __all__ as _more  # noqa: E402

__all__ += _more
