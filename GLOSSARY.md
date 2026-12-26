# Lighten

A desktop agent that sees the user's screen, talks with them and acts with their mouse and keyboard. These are the words of its code, its documents and its settings: one for each thing.

## Who works

**Team** (团队):
A file that says which models do the user's tasks and how they work together. One model alone is a team too, as the one called Default.
_Avoid_: arrangement, way of working, mode, strategy, setup

**Class** (类):
What a team is made from: code that declares the values a team's file fills in.
_Avoid_: preset, template, kind of team

**Member** (成员):
Whoever does a part of a team's work: an agent, Live, code, a command-line agent or another team.
_Avoid_: worker, participant, node

**Agent** (模型; 智能体 in texts for researchers):
A member that is a model. It is given the screen and says what to do next.
_Avoid_: bot, assistant

**Live** (Live):
A voice model that the user talks with while it sees the screen. It is a member like the others.
_Avoid_: streaming mode, voice mode, front

**Helper** (辅助模型; in Settings: Helper model):
A small model that finds something on the screen or checks something, for whoever asks. It does no work of its own.
_Avoid_: tool, sub-agent

**Judge** (检查的模型):
The helper that says whether a task is done, and other yes or no about the screen.
_Avoid_: verifier, critic, reviewer

**Command-line agent** (命令行助手):
Another program's agent, such as Codex or Claude Code, that is handed jobs which need no screen.
_Avoid_: sub-agent, external agent

**Connector** (连接程序):
The small program through which a command-line agent speaks the app's protocol, where it does not itself. It comes with the app; the agent is the user's own.
_Avoid_: adapter, plugin, for this

## Who may act, and how

**Right to act** (动手权):
The leave to use the mouse and the keyboard. One holds it at a time, and the user takes it back by touching either.
_Avoid_: hand, lock, lease, control

**Need** (要动手的事):
What somebody wants the right to act for: an agent's work in a task, an instant command, what Live does in conversation.
_Avoid_: claim, demand, for the request that is made of the shell

**Hand** (手):
How a member's action is carried out: find the place, check, act, and look what came of it.
_Avoid_: executor, for the right to act

**Checks** (动手前的检查):
Which models are asked about an action, before it or after it, and how many have to agree.
_Avoid_: plan, review rules, team

**Ask first** (先问你):
The app's own rule that the user has to say yes before something is sent, paid, shared, deleted or run.
_Avoid_: judge, confirm rule, risk rule

**Question** (问题):
What the user is asked on the card, whoever asks it, and answers there or in words.
_Avoid_: prompt, confirmation, inquiry (what a helper is asked)

## A piece of work

**Task** (任务):
What the user asked for, from their words until it ends.
_Avoid_: job, session, run

**Saying** (一段话):
What the user says or types in one go, to the agents or in talking with Live, up to where a task begins with it.
_Avoid_: utterance, words, prompt, turn

**Goal** (目标):
One item of the list that a persistent task keeps of what is to be reached.
_Avoid_: subtask, todo

**Job** (活):
Work that one member gives another.
_Avoid_: task, delegation

**Round** (轮):
One time that a team is given the screen and says what comes next. The user reads “step” for it (步), on the pages
and on the card: it looks at the screen and acts once.
_Avoid_: turn, iteration, loop

**Request** (请求):
One time that a model is asked, whoever asks it, until it is known what that cost: for a round of an agent, for a guess at the user's words, for what a helper finds or checks.
_Avoid_: query, prompt, completion

**Step** (步骤):
What a round says to do: one line. A step that touches the desktop is an **action** (操作).
_Avoid_: command, move

**Command** (命令):
How a step is written: a word that the app knows at the beginning of a line, and what follows it. A line without one is **prose** (闲话).
_Avoid_: verb, instruction, order

**Family** (命令族):
The commands that one part of the app reads and carries out: the common ones, those for a task's goals, for jobs, for the memory.
_Avoid_: kind, group, category

**Now** (现在在做什么):
What a task is doing at this moment, or waits for, in one line: the same on the card, on the phone and in the terminal.
_Avoid_: status, state, current step, activity

**Persistent** (长任务):
A switch: a task goes on by itself, without the user, until its goals are reached.
_Avoid_: autonomous mode, unattended, resident

## What a model is given

**Observation** (看到什么):
The form in which a model is given the screen: a picture, the list of controls, or both.
_Avoid_: sees, view, input mode

**Look** (看):
A line of a model's that only shows it something: a close-up, a control looked for by its name, what flashed by, or
one that a team brings.
_Avoid_: query, tool (the policies have those), observation (what it is shown without asking)

**Task memory** (任务里的记忆):
What a model is told of what happened earlier in the same task. A team can bring its own.
_Avoid_: history, context

**Memory** (记忆):
What the user wants kept beyond a task.
_Avoid_: notes, preferences, profile

**Records** (记录):
What a session writes down of all that happened, on this computer.
_Avoid_: logs, traces, transcript

## When a model is too slow

**Policy** (策略):
A small program that a model wrote and that acts on every frame, while the model looks on.
_Avoid_: script, program, macro, strategy

**Tool** (工具):
A function that policies may call, shipped with the app or written by a model.
_Avoid_: helper, library

**Self-evolving** (自进化):
A model betters its own policies and tools between rounds, from what it sees they did.
_Avoid_: training, self-improvement

## The app

**Bolt** (闪电):
The figure on the screen that the user talks to and clicks. Remarks in the code say "she" of whichever figure stands there, the whale girl or one of the user's own, and "he" of Bolt himself.
_Avoid_: mascot, pet, avatar for this figure alone

**Card** (面板):
What shows a task's progress and asks the user, beside Bolt.
_Avoid_: popup, notification; in English the user reads "panel"

**Overlay** (小窗口):
The app's small windows over other programs while it works: the card, Bolt, the blue cursor, the text field and Stop. One set of rules says when each is there and where.
_Avoid_: HUD, widgets, small windows (in code)

**Update** (更新):
A newer version of the app that is published, from when the app knows of it until it is in the old one's place.
_Avoid_: upgrade, release (the page and files it comes from), patch

**Shell** (外壳):
The part of the app that knows one system: it captures, draws and does the input.
_Avoid_: client, front end

**Core** (核心):
The part that is the same on every system: it runs the session, the teams and their models.
_Avoid_: engine, back end, server
