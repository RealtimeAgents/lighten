// What the progress card shows, worked out from the core's steps of a task (ra_core::Progress,
// one per `card.progress` event, docs/code/bridge.md): the head line and the rows of its two views. The one line
// of the folded card while the task runs comes with each step, as it is. Plain functions of the steps
// and the time, so the page and its tests read them the same way.
import { commandWords } from "./command";
import { dollars, dotted, language, MODELS_LANGUAGE, numeral, sentences, t, wordFor } from "../i18n";
import { policyWords, standsLine, type PolicyStep, type Shows, type Told } from "../policy";
import { plain } from "../plain";
import { visible } from "../visible";
import { isRepeatable, notDone, wasDone, type About } from "./asks";

/** How a task stands. `stopped` is an end like `done` and `failed`: the user took over or stopped
 * it, a permission was taken away, the displays changed, or a client stopped it. `paused` is a
 * persistent task's alone: it waits for the user to say whether it goes on. */
export type Phase = "running" | "asking" | "paused" | "done" | "failed" | "stopped";

/** One step as the core sends it: `step` names its kind, the other fields are that kind's. */
export interface Step {
  task: number;
  core_ms: number;
  phase: Phase;
  step: string;
  now?: Now;
  [field: string]: unknown;
}

/** What the task is doing after a step, in one line (ra_core::now::Now); a step has none once the task is
 * over. */
export interface Now {
  kind: "paused" | "question" | "trouble" | "control" | "action" | "screen" | "policy" | "thinking" | "waiting" | "job";
  words: string;
  /** Since when, on the core's clock, where the time it has taken is worth reading. */
  since_ms?: number;
  /** It stands for so long, and then it is `then`. */
  holds_ms?: number;
  then?: Now;
}

export type Tone = "plain" | "ok" | "quiet" | "wait" | "bad";

export interface Row {
  id: string;
  /** What it is, for its mark: action, thinking, confirm, say, ask, note, end, request, screen,
   * control, user, start, actor, job, watch, group. */
  kind: string;
  title: string;
  detail: string;
  tone: Tone;
  /** A folded run of rows of one kind: the rows it holds. */
  rows?: Row[];
  /** One of the rows of an open fold, shown under it. */
  inner?: boolean;
}

export interface Head {
  phase: Phase;
  /** While it runs, the task; after, how it stands: Done, Failed, Stopped, Asking or Paused. */
  title: string;
  /** "12 s · $0.01" while it runs; "38 s · 6 actions · $0.02" after. */
  facts: string;
  /** After: the answer, the question or what stopped or paused it ("You took over."). */
  answer?: string;
}

interface Action {
  id: string;
  /** Whose it is, by the name in the team. */
  agent?: string;
  line: string;
  description?: string;
  /** What became of it at the shell, and when on the core's clock. `byEnd`: the task's end took it
   * back, and it did not fail. */
  result?: { status: string; reason?: string; detail?: string; ms: number; byEnd: boolean };
  settled?: { changed_after_ms?: number; rest_after_ms?: number; no_change: boolean; timed_out: boolean };
  /** What is different on the screen since, in the words the model is told, and whether anything
   * is. */
  effect?: { text: string; changed: boolean };
  /** The question about it and who asked: the model with `confirm`, or the shell's own rule. */
  asked?: { by: string; state: string };
}

interface Request {
  id: string;
  kind: string;
  /** As the user reads its name. */
  model: string;
  sentMs: number;
  firstMs?: number;
  endMs?: number;
  cost?: number;
  error?: string;
  cut?: { why: string; cancelled: boolean; atMs: number };
}

interface Question {
  id: string;
  by: string;
  text: string;
  /** The same as facts, of a question of the app's own rule. */
  about?: About;
  state: string;
  shownMs: number;
  timeoutMs?: number;
}

/** Work handed to a command-line agent (ra_core::JobState): `text` is the work, then what its
 * agent does, and in the end its last words or why it failed. */
interface Job {
  id: number;
  agent: string;
  state: string;
  text: string;
}

/** A wait for something to show (a persistent task's `watch ... for`), and what the small model
 * that looks said last. */
interface Watch {
  /** Which of the task's it is: it may wait for several things at once. */
  number?: number;
  text: string;
  /** Moved on by every pause, which is no time of the wait's. */
  sinceMs: number;
  timeoutMs: number;
  looks: number;
  said?: { event: string; detail: string; ms: number };
  /** Why it is over, empty when the task's end cut it short. */
  over?: string;
}

/** What happened, in order: each names the thing it is about. */
type Entry =
  | { kind: "user"; text: string; ms: number; answered?: boolean }
  | { kind: "start" | "say" | "ask" | "note" | "control" | "pause" | "resume"; text: string; ms: number }
  | { kind: "actor"; agent: string; from: string; why: string; detail: string; ms: number }
  | ({ kind: "policy"; ms: number } & PolicyStep)
  | { kind: "policy_word"; answer: string; policy?: Told }
  | { kind: "end"; phase: Phase; text: string; ms: number }
  | { kind: "action" | "screen"; id: string }
  | { kind: "request"; id: string }
  | { kind: "confirm"; id: string }
  | { kind: "watch"; watch: Watch }
  | { kind: "job"; id: number };

/** The limit of a task's that paused it: how much of it is used, and how much Continue adds. */
export interface Limit {
  which: "rounds" | "minutes" | "usd";
  most: number;
  used: number;
  more: number;
}

/** Why a task is paused, what of it is done and what is left, until when, on the core's clock, it
 * waits for the user before it ends, and what they said to it last with the answer they got. */
export interface Pause {
  /** By which the user's answer says which pause it is to. */
  number: number;
  text: string;
  /** Of a task that reached one of its limits. */
  limit?: Limit;
  done: string[];
  left: string[];
  sinceMs: number;
  timeoutMs: number;
  untilMs: number;
  words?: string;
  /** The model reads what they said. */
  thinking?: boolean;
  answer?: string;
}

/** The user is asked whether a policy is written: until when, on the core's clock, before it is. */
export interface PolicyAsk {
  /** By which the user's answer says which question it is to. */
  question: number;
  /** A kept one for the same, which may be used in its place. */
  kept?: Told;
  timeoutMs: number;
  untilMs: number;
}

/** The user is asked whether one that is over is kept. */
export interface PolicyKeep {
  question: number;
  /** What it is known by. */
  name: string;
  policy: Told;
  /** The one whose place it would take. */
  before?: Told;
}

/** What keeps the task's model from answering (ra_model::Trouble), and for how long its provider says. */
export interface Trouble {
  what: "unreachable" | "blocked" | "key" | "signed_out" | "quota" | "context" | "memory" | "other" | "busy";
  model: string;
  /** The task goes on by itself once it is gone. */
  waits: boolean;
  backS?: number;
}

/** Something about the user's memory that they can answer: it is remembered now, or forgotten, and that
 * can be taken back; or whether it is to be remembered. */
export interface MemoryStep {
  question: number;
  event: "kept" | "forgot" | "asks";
  text: string;
}

/** A task as its steps tell it. */
export interface Task {
  id: number;
  /** All that Live does while it talks (`What::Talk`): it is over after each thing done, and goes on. */
  talk: boolean;
  text: string;
  phase: Phase;
  /** What it is doing since `lastMs`. */
  now?: Now;
  startMs: number;
  lastMs: number;
  /** How long the agent was at work up to `lastMs`: not while a question waited. */
  workedMs: number;
  end?: { text: string; ms: number; actions: number; stopped?: string };
  /** While it is paused. */
  pause?: Pause;
  /** Until its model answers again. */
  trouble?: Trouble;
  /** What the user is asked about its policies, and how the one that acts stands. */
  policyAsk?: PolicyAsk;
  policyKeep?: PolicyKeep;
  /** What stands of the user's memory, in the order it came. */
  memory: MemoryStep[];
  stands?: Shows;
  /** What it waits for to show, in the order it began to. */
  watches: Watch[];
  actions: Map<string, Action>;
  requests: Map<string, Request>;
  questions: Map<string, Question>;
  jobs: Map<number, Job>;
  entries: Entry[];
}

/** The task of each list of steps, made once: the card is drawn ten times a second, and a task that
 * waits for hours for something to show has thousands of steps. */
const made = new WeakMap<Step[], Task | null>();

/** The latest task among `steps`, from its `start` on; null before any task began. */
export const taskOf = (steps: Step[]): Task | null => {
  let task = made.get(steps);
  if (task === undefined) {
    task = latest(steps);
    made.set(steps, task);
  }
  return task;
};

const latest = (steps: Step[]): Task | null => {
  let start = -1;
  steps.forEach((step, index) => {
    if (step.step === "start") start = index;
  });
  if (start < 0) return null;
  const first = steps[start];
  const task: Task = {
    id: first.task,
    talk: first.what === "talk",
    text: String(first.text),
    phase: first.phase,
    startMs: first.core_ms,
    lastMs: first.core_ms,
    workedMs: 0,
    actions: new Map(),
    requests: new Map(),
    questions: new Map(),
    jobs: new Map(),
    watches: [],
    memory: [],
    entries: [],
  };
  for (const step of steps.slice(start)) {
    if (step.task === task.id) take(task, step);
  }
  return task;
};

const text = (value: unknown) => (typeof value === "string" ? value : "");
const number = (value: unknown) => (typeof value === "number" ? value : undefined);
const texts = (value: unknown) => (Array.isArray(value) ? value.map(text) : []);

/** The wait of the task's that `step` is about. */
const watchOf = (task: Task, step: Step) => task.watches.find((watch) => watch.number === number(step.number));

const ANSWERED = { write: "policy.you_write", use_kept: "policy.you_use", not_now: "policy.you_not_now", no_answer: "policy.no_answer", keep: "policy.kept", drop: "policy.not_kept" } as const;

/** What the user said to a question about a policy, in words. */
const answeredWords = ({ answer, policy }: { answer: string; policy?: Told }): string =>
  t(ANSWERED[answer as keyof typeof ANSWERED], { policy: policy ? t("meta.quoted", { what: visible(policy.title) }) : t("policy.any") });

/** What the user said to the paused task is answered, with these words or without any. */
const answers = (task: Task, pause: Pause, answer?: string) => {
  Object.assign(pause, { thinking: false, answer });
  for (const entry of [...task.entries].reverse()) {
    if (entry.kind === "pause") break;
    if (entry.kind === "user") entry.answered = true;
  }
};

/** Takes one step into the task. */
const take = (task: Task, step: Step) => {
  // The time up to this step was the agent's if the task was running until now.
  if (task.phase === "running") task.workedMs += Math.max(0, step.core_ms - task.lastMs);
  task.phase = step.phase;
  if (task.talk && step.phase === "running") task.end = undefined;
  task.now = step.now;
  task.lastMs = step.core_ms;
  const ms = step.core_ms;
  switch (step.step) {
    case "start":
      if (!task.talk) task.entries.push({ kind: "start", text: text(step.text), ms });
      break;
    case "user":
      task.entries.push({ kind: "user", text: text(step.text), ms });
      if (task.pause) Object.assign(task.pause, { words: text(step.text), answer: undefined });
      break;
    case "request": {
      const id = text(step.reply_id);
      task.requests.set(id, { id, kind: text(step.kind), model: text(step.called ?? step.model), sentMs: ms });
      task.entries.push({ kind: "request", id });
      if (task.pause) {
        // Words said to Live come without a step of their own: those shown are older, and answered.
        if (task.pause.answer !== undefined) task.pause.words = undefined;
        Object.assign(task.pause, { thinking: true, answer: undefined });
      }
      break;
    }
    case "first_text": {
      const request = task.requests.get(text(step.reply_id));
      if (request) request.firstMs = ms;
      task.trouble = undefined;
      break;
    }
    case "reply_end": {
      const request = task.requests.get(text(step.reply_id));
      if (request) {
        request.endMs = ms;
        request.cost = number(step.cost_usd);
        request.error = step.error === undefined ? undefined : text(step.error);
      }
      break;
    }
    case "cut": {
      const request = task.requests.get(text(step.reply_id));
      if (request) request.cut = { why: text(step.why), cancelled: step.cancelled === true, atMs: ms };
      if (task.pause && request?.kind === "answer") task.pause.thinking = false;
      break;
    }
    case "action": {
      const id = text(step.action_id);
      const description = step.description === undefined ? undefined : visible(text(step.description));
      task.actions.set(id, { id, agent: step.agent === undefined ? undefined : text(step.agent), line: visible(text(step.line)), description });
      task.entries.push({ kind: "action", id });
      break;
    }
    case "result": {
      const action = task.actions.get(text(step.action_id));
      if (!action) break;
      action.result = {
        status: text(step.status),
        reason: step.reason === undefined ? undefined : text(step.reason),
        detail: step.detail === undefined ? undefined : text(step.detail),
        ms,
        byEnd: step.by_end === true,
      };
      // It ran: the screen is watched until it is at rest.
      if (action.result.status === "applied") task.entries.push({ kind: "screen", id: action.id });
      break;
    }
    case "settled": {
      const action = task.actions.get(text(step.action_id));
      if (action)
        action.settled = {
          changed_after_ms: number(step.changed_after_ms),
          rest_after_ms: number(step.rest_after_ms),
          no_change: step.no_change === true,
          timed_out: step.timed_out === true,
        };
      break;
    }
    case "effect": {
      const action = task.actions.get(text(step.action_id));
      if (action) action.effect = { text: text(step.text), changed: step.changed === true };
      break;
    }
    case "confirm": {
      const id = text(step.action_id);
      const known = task.questions.get(id);
      const state = text(step.state);
      if (known) {
        known.state = state;
        // An action may be asked about twice, by its model and then by the app's own rule, which alone knows
        // what it does: that is kept, whichever came first.
        known.about = (step.about as About | undefined) ?? known.about;
        if (state === "shown") Object.assign(known, { by: text(step.by), text: visible(text(step.text)), shownMs: ms, timeoutMs: number(step.timeout_ms) });
      } else {
        task.questions.set(id, {
          id,
          by: text(step.by),
          text: visible(text(step.text)),
          about: step.about as About | undefined,
          state,
          shownMs: ms,
          timeoutMs: number(step.timeout_ms),
        });
        task.entries.push({ kind: "confirm", id });
      }
      const action = task.actions.get(id);
      if (action) action.asked = { by: text(step.by), state };
      break;
    }
    case "job": {
      const id = number(step.job) ?? 0;
      if (!task.jobs.has(id)) task.entries.push({ kind: "job", id });
      task.jobs.set(id, { id, agent: text(step.agent), state: text(step.state), text: text(step.text) });
      break;
    }
    case "watch": {
      const event = text(step.event);
      const detail = visible(text(step.detail));
      if (event === "waiting") {
        const watch: Watch = { number: number(step.number), text: visible(text(step.text)), sinceMs: ms, timeoutMs: number(step.timeout_ms) ?? 0, looks: 0 };
        task.watches.push(watch);
        task.entries.push({ kind: "watch", watch });
        break;
      }
      const watch = watchOf(task, step);
      if (!watch) break;
      if (event === "over") {
        watch.over = detail;
        task.watches = task.watches.filter((other) => other !== watch);
      } else {
        watch.looks += 1;
        watch.said = { event, detail, ms };
      }
      break;
    }
    case "trouble":
      task.trouble = { what: step.what as Trouble["what"], model: text(step.model), waits: step.waits === true, backS: number(step.back_s) };
      break;
    case "say":
      if (task.pause) answers(task, task.pause, plain(text(step.text)));
      task.entries.push({ kind: "say", text: plain(text(step.text)), ms });
      break;
    case "ask":
      task.entries.push({ kind: "ask", text: plain(text(step.text)), ms });
      break;
    case "remember":
      task.entries.push({ kind: "note", text: text(step.text), ms });
      break;
    case "control_refused":
      task.entries.push({ kind: "control", text: "", ms });
      break;
    case "actor":
      task.entries.push({ kind: "actor", agent: text(step.agent), from: text(step.from), why: text(step.why), detail: text(step.detail), ms });
      break;
    case "policy":
      if (step.event === "began") task.stands = undefined;
      task.entries.push({
        kind: "policy",
        event: text(step.event),
        revision: number(step.revision) ?? 0,
        version: number(step.version),
        was: number(step.was),
        means: step.means as [number, number] | undefined,
        detail: text(step.detail),
        score: number(step.score),
        ms,
      });
      break;
    case "policy_shows":
      task.stands = step as unknown as Shows;
      break;
    case "policy_ask": {
      const timeoutMs = number(step.timeout_ms) ?? 0;
      task.policyAsk = { question: number(step.question) ?? 0, kept: step.kept as Told | undefined, timeoutMs, untilMs: ms + timeoutMs };
      break;
    }
    case "policy_keep":
      task.policyKeep = { question: number(step.question) ?? 0, name: text(step.name), policy: step.policy as Told, before: step.before as Told | undefined };
      break;
    case "memory":
      if (task.pause) answers(task, task.pause);
      task.memory.push({ question: number(step.question) ?? 0, event: step.event as MemoryStep["event"], text: text(step.text) });
      break;
    case "memory_over":
      task.memory = task.memory.filter((one) => one.question !== step.question);
      break;
    case "policy_answered": {
      const answer = text(step.answer);
      // Withdrawn, nobody said anything to it.
      if (answer in ANSWERED) task.entries.push({ kind: "policy_word", answer, policy: answer === "use_kept" ? task.policyAsk?.kept : task.policyKeep?.policy });
      if (task.policyAsk?.question === step.question) task.policyAsk = undefined;
      if (task.policyKeep?.question === step.question) task.policyKeep = undefined;
      break;
    }
    case "pause": {
      const timeoutMs = number(step.timeout_ms) ?? 0;
      task.pause = { number: number(step.pause) ?? 0, text: text(step.text), limit: step.limit as Limit | undefined, done: texts(step.done), left: texts(step.left), sinceMs: ms, timeoutMs, untilMs: ms + timeoutMs };
      task.entries.push({ kind: "pause", text: task.pause.text, ms });
      break;
    }
    case "waits":
      if (task.pause) {
        task.pause.timeoutMs = number(step.timeout_ms) ?? 0;
        task.pause.untilMs = ms + task.pause.timeoutMs;
      }
      break;
    case "resume":
      for (const watch of task.watches) watch.sinceMs += ms - (task.pause?.sinceMs ?? ms);
      task.pause = undefined;
      task.entries.push({ kind: "resume", text: "", ms });
      break;
    case "end":
      for (const watch of task.watches) watch.over = "";
      task.watches = [];
      task.pause = undefined;
      task.end = { text: plain(text(step.text)), ms: number(step.ms) ?? ms - task.startMs, actions: number(step.actions) ?? 0, stopped: step.stopped as string | undefined };
      if (!task.talk) task.entries.push({ kind: "end", phase: step.phase, text: task.end.text, ms });
      break;
  }
};

// ---- words ----

/** "0.8 s" under ten seconds, "38 s" under a minute, "2 min 5 s" after. */
export const seconds = (ms: number): string => {
  const s = Math.max(0, ms) / 1000;
  if (s < 10) return t("time.seconds", { s: numeral(s, 1) });
  if (s < 60) return t("time.seconds", { s: Math.floor(s) });
  return t("time.minutes_seconds", { m: Math.floor(s / 60), s: Math.floor(s % 60) });
};

/** Milliseconds under a second, "120 ms"; seconds after. */
export const shortTime = (ms: number): string => (ms < 1000 ? t("time.milliseconds", { ms: Math.round(ms) }) : seconds(ms));

/** "$0.02"; below a cent, that it is; nothing when no provider said what a reply cost. */
export const spentWords = (usd: number | undefined): string | undefined => {
  if (usd === undefined) return undefined;
  if (usd > 0 && usd < 0.01) return t("card.under_a_cent");
  return dollars(usd);
};

/** What Continue adds to a limit, "36 more rounds". */
export const moreWords = ({ which, more }: Limit): string => (which === "usd" ? t("pause.more_usd", { more: spentWords(more)! }) : t(`pause.more_${which}`, { count: more }));

/** What the task cost so far: every reply's cost the provider said, those after its end too. */
export const cost = (task: Task): number | undefined => {
  const costs = [...task.requests.values()].map((request) => request.cost).filter((c): c is number => c !== undefined);
  return costs.length ? costs.reduce((a, b) => a + b, 0) : undefined;
};

/** How long the agent has been at work on the task: the time it ran, without the waits for an
 * answer. A question that stands for an hour has not made the task take an hour. */
export const worked = (task: Task, nowMs: number): number =>
  task.workedMs + (task.phase === "running" ? Math.max(0, nowMs - task.lastMs) : 0);

/** `timed`: how long it has been at work is among the facts (Settings, Debug). */
export const head = (task: Task, nowMs: number, timed: boolean): Head => {
  const spent = spentWords(cost(task));
  const time = timed ? seconds(worked(task, nowMs)) : undefined;
  if (task.phase === "running") {
    return { phase: task.phase, title: task.text, facts: dotted(time, spent) };
  }
  const count = task.end ? task.end.actions : task.actions.size;
  const facts = dotted(time, t("card.count", { count }), spent);
  const answer = task.end ? task.end.text || undefined : (task.pause?.text ?? asked(task));
  return { phase: task.phase, title: t(`card.${task.phase}`), facts, answer };
};

/** What the user was asked before an action and did not say yes to, with nothing asked after it: the
 * headline of what was not done, and in a sentence why; and, when the text it was about is known and
 * nothing was done since, that it is still there. */
export interface Left {
  answer: "no" | "timed_out";
  title: string;
  why: string;
}

export const leftUndone = (task: Task): Left | null => {
  const question = [...task.questions.values()].pop();
  if (!task.end || !question || (question.state !== "no" && question.state !== "timed_out")) return null;
  const { state: answer, about, id } = question;
  const asked = task.entries.findIndex((entry) => entry.kind === "confirm" && entry.id === id);
  // What they said in words afterwards was their answer.
  if (answer === "timed_out" && task.entries.slice(asked).some((entry) => entry.kind === "user")) return null;
  const since = task.entries.slice(asked).some((entry) => entry.kind === "action" && task.actions.get(entry.id)?.result?.status === "applied");
  const there = about?.sends !== undefined && !since && t("asks.still_there", { app: visible(about.app) });
  return { answer, title: notDone(about), why: sentences(t(answer === "no" ? "asks.denied" : "asks.unanswered"), there) };
};

/** Why a task ended whose model did not answer: the headline, one sentence, and the words of the button
 * that leads to where it is put right, where that is in Settings. */
export const troubleWords = (task: Task): { title: string; line: string; fix?: string } | null => {
  const { trouble, end } = task;
  if (!end || !trouble || trouble.waits || task.phase !== "failed") return null;
  const { what, backS } = trouble;
  const model = visible(trouble.model);
  const title = t(`away.${what}`, { model });
  // What a provider refused it says itself.
  if (what === "other") return { title, line: end.text, fix: t("away.other_fix") };
  if (what === "context" || what === "memory") return { title, line: t(`away.${what}_line`), fix: t("away.other_fix") };
  if (what === "unreachable" || what === "blocked" || what === "busy") return { title, line: t(`away.${what}_line`) };
  const back = backS === undefined ? undefined : new Date(Date.now() + backS * 1000);
  const when = back && [back.toLocaleDateString(language(), { weekday: "short" }), back.toLocaleTimeString(language(), { hour: "numeric", minute: "2-digit" })].join(" ");
  return { title, line: when ? t("away.quota_until", { when }) : t(`away.${what}_line`, { model }), fix: t(`away.${what}_fix`) };
};

/** What a task that is over is handed in as, to go on or be tried again: all the user said to it, for a
 * correction counts as much as the first words; and what it did on their word that is not to be done twice.
 * It stands in the words themselves: what else a new task hears of the last one is a setting. A model takes
 * them for the user's, so nothing a window or a web page named itself is in them: only what kind of act it
 * was, in which app, and an address that is one. */
export const onceMore = (task: Task): string => {
  const said = task.entries.flatMap((entry) => (entry.kind === "user" ? [entry.text] : []));
  const done = [...task.questions.values()].flatMap(({ id, state, about }) => {
    if ((state !== "yes" && state !== "pre_authorized") || !about || isRepeatable(about) || !wasDone(task.actions.get(id)?.result?.status)) return [];
    const to = /^[\w.+-]+@[\w-]+(\.[\w-]+)+$/.test(about.to?.trim() ?? "") && about.to!.trim();
    return [[t(`asks.${about.does}_yes`), about.app, to].filter(Boolean).join(" · ")];
  });
  return [task.text, ...said, ...done.map((what) => t("card.done_already", { what }))].join("\n");
};

/** What the task asked the user last with `ask`. */
const asked = (task: Task): string | undefined => {
  const entry = [...task.entries].reverse().find((entry) => entry.kind === "ask");
  return entry && "text" in entry ? entry.text : undefined;
};

/** What the agent asked with `ask` and waits for, until the user says something to it. A persistent task goes
 * on with the rest meanwhile, and one that is paused has not been answered: what it was told then was no
 * answer to its question. */
export const openQuestion = (task: Task): string | undefined =>
  !task.end && [...task.entries].reverse().find((entry) => entry.kind === "ask" || (entry.kind === "user" && !entry.answered))?.kind === "ask"
    ? asked(task)
    : undefined;

/** The head as one line: "Done · 38 s · 6 actions · $0.02", or the task and its time. */
export const headLine = (h: Head): string => dotted(h.title, h.facts);

/** What became of an action, in words, and how it reads. `whole`: with the words the model is told
 * of what is different, which are exact and long, and in English. */
const outcome = (action: Action, whole: boolean): { words: string; tone: Tone } => {
  const result = action.result;
  if (!result) return { words: action.asked?.state === "shown" ? t("results.waits") : "…", tone: "wait" };
  if (action.effect) {
    const { text, changed } = action.effect;
    if ((!whole || language() !== MODELS_LANGUAGE) && result.status === "applied") return { words: t(changed ? "results.changed" : "results.same"), tone: changed ? "ok" : "quiet" };
    return { words: text.charAt(0).toUpperCase() + text.slice(1), tone: changed ? "ok" : "quiet" };
  }
  // One that shows nothing by itself: a wait, a move.
  if (result.status === "applied") {
    const settled = action.settled;
    if (!settled) return { words: t("results.settling"), tone: "wait" };
    if (settled.changed_after_ms === undefined) return { words: t("results.same"), tone: "quiet" };
    if (settled.timed_out) return { words: t("results.moving"), tone: "ok" };
    return { words: t("results.changed"), tone: "ok" };
  }
  if (result.byEnd) return { words: t("meta.named", { name: wordFor("results", result.status) ?? result.status, value: t("cuts.ended") }), tone: "quiet" };
  let why = result.reason ? wordFor("short_reasons", result.reason) ?? result.reason : result.detail ?? t("test.no_reason");
  // The shell's own rule asked: what it lands on sends, pays, deletes or grants.
  if (action.asked?.by === "shell" && (result.reason === "confirm_denied" || result.reason === "confirm_timeout"))
    why = t("results.risky_why", { why });
  if (result.reason === "injection_failed" && result.detail) why = t("meta.named", { name: why, value: result.detail });
  return { words: t("meta.named", { name: wordFor("results", result.status) ?? result.status, value: why }), tone: "bad" };
};

const questionRow = (question: Question, nowMs: number): Row => {
  const detail = question.by === "shell" ? t("results.risky", { text: question.text }) : question.text;
  if (question.state === "shown") {
    const left = question.timeoutMs === undefined ? undefined : question.timeoutMs - (nowMs - question.shownMs);
    const title = left === undefined ? t("results.waits") : t("results.waits_left", { time: t("time.seconds", { s: Math.max(0, Math.ceil(left / 1000)) }) });
    return { id: `q-${question.id}`, kind: "confirm", title, detail, tone: "wait" };
  }
  const tone: Tone = question.state === "yes" || question.state === "pre_authorized" ? "ok" : "bad";
  return { id: `q-${question.id}`, kind: "confirm", title: wordFor("short_answers", question.state) ?? question.state, detail, tone };
};

/** What was found, or when it came, with the reason that was given for it. */
const withWhy = (found: string, why: string): string => (why ? t("watch.why", { found, why }) : found);

/** A wait for something to show: what the last look found, and how long it still lasts, which stands
 * still while the task does; after it, how it came out. */
const watchRow = (watch: Watch, index: number, nowMs: number, pause?: Pause): Row => {
  const id = `e${index}`;
  const { said, looks, over } = watch;
  // What the small model that looks says of it (ra_core::WatchEvent).
  const found = said ? withWhy(wordFor("watch", said.event) ?? said.event, said.detail) : "";
  if (over === undefined) {
    const looked = said ? t("watch.looked", { found, count: looks, time: seconds(nowMs - said.ms) }) : t("watch.nothing");
    const left = t("watch.left", { time: seconds(watch.sinceMs + watch.timeoutMs - (pause?.sinceMs ?? nowMs)) });
    return { id, kind: "watch", title: t("watch.for", { what: t("meta.quoted", { what: watch.text }) }), detail: `${looked} · ${left}`, tone: "wait" };
  }
  const title = t("watch.waited", { what: watch.text });
  if (said?.event === "yes" && over !== "") {
    const detail = withWhy(t("watch.showed", { time: seconds(said.ms - watch.sinceMs) }), said.detail);
    return { id, kind: "watch", title, detail, tone: "ok" };
  }
  if (said && said.event !== "no" && over !== "") {
    return { id, kind: "watch", title, detail: found, tone: said.event === "unsure" ? "quiet" : "bad" };
  }
  return { id, kind: "watch", title, detail: over, tone: "quiet" };
};

const ENDS = { done: "card.done", failed: "card.could_not", stopped: "card.stopped" } as const;

/** Who acts now, and why the right to act moved to it (ra_core::RightMoved). */
const actorRow = (entry: Extract<Entry, { kind: "actor" }>, index: number): Row => {
  const { why, detail } = entry;
  // By their part in the team, where that has words.
  const [agent, from] = [entry.agent, entry.from].map((name) => wordFor("members", name) ?? name);
  const words: Record<string, string> = {
    handover: t("actor.handover", { name: from }),
    progressed: t("actor.progressed", { name: from }),
    hard: detail ? t("actor.hard_why", { why: detail }) : t("actor.hard"),
  };
  return {
    id: `e${index}`,
    kind: "actor",
    title: t(why === "progressed" ? "actor.again" : "actor.now", { name: agent }),
    detail: words[why] ?? t("actor.stuck", { name: from, why: detail }),
    tone: "plain",
  };
};

const POLICY_TONES: Record<string, Tone> = { began: "ok", changed: "ok", better: "ok", held: "wait", resumed: "ok" };

/** A step of the policy that acts for the task. */
const policyRow = (entry: Extract<Entry, { kind: "policy" }>, index: number): Row => ({
  id: `e${index}`,
  kind: "policy",
  ...policyWords(entry),
  tone: POLICY_TONES[entry.event] ?? "plain",
});

const JOB_TONES = { running: "wait", done: "ok", failed: "bad", stopped: "quiet" } as const;

/** A job of a command-line agent, at the place where it began. */
const jobRow = (job: Job): Row => {
  const state = job.state as keyof typeof JOB_TONES;
  const words = t(`jobs.${state}`);
  const detail = job.text ? t("meta.named", { name: words, value: job.text }) : words;
  return { id: `j-${job.id}`, kind: "job", title: t("jobs.title", { agent: job.agent, number: job.id }), detail, tone: JOB_TONES[state] };
};

/** The rows both views share: what the model said, asked and noted, the questions, the task's
 * policy, the jobs of command-line agents and the end. */
const shared = (task: Task, entry: Entry, index: number, nowMs: number): Row | null => {
  switch (entry.kind) {
    case "say":
      return { id: `e${index}`, kind: "say", title: entry.text, detail: "", tone: "plain" };
    case "ask":
      return { id: `e${index}`, kind: "ask", title: entry.text, detail: t("card.asks_you"), tone: "wait" };
    case "note":
      return { id: `e${index}`, kind: "note", title: entry.text, detail: t("card.noted"), tone: "quiet" };
    case "confirm": {
      const question = task.questions.get(entry.id);
      return question ? questionRow(question, nowMs) : null;
    }
    case "pause":
      return { id: `e${index}`, kind: "pause", title: t("card.paused"), detail: entry.text, tone: "wait" };
    case "resume":
      return { id: `e${index}`, kind: "resume", title: t("card.going_on"), detail: t("card.let_go_on"), tone: "ok" };
    case "watch":
      return watchRow(entry.watch, index, nowMs, task.pause);
    case "actor":
      return actorRow(entry, index);
    case "policy":
      return policyRow(entry, index);
    case "policy_word":
      return { id: `e${index}`, kind: "policy", title: answeredWords(entry), detail: "", tone: "plain" };
    case "job":
      return jobRow(task.jobs.get(entry.id)!);
    case "end":
      return {
        id: `e${index}`,
        kind: "end",
        title: t(ENDS[entry.phase as keyof typeof ENDS] ?? "card.ended"),
        detail: entry.text,
        tone: entry.phase === "done" ? "ok" : "bad",
      };
    default:
      return null;
  }
};

/** What shows that the model's reply has come to something. */
const DEEDS = new Set(["action", "say", "ask", "note", "confirm", "user", "pause", "end", "actor", "job", "watch"]);

/** Since when the model has been thinking, on the core's clock: from the first request sent
 * after the last thing a reply came to (an action, a word to the user, a note, a question, the
 * end), while one of those requests is still open; a backup or a retry goes on the same
 * thinking. None while the task is not running. A check beside a request, or a look for what is
 * waited for, is not the model thinking about what to do. */
export const thinkingSince = (task: Task): number | undefined => thinking(task)?.since;

/** The same, with the request of a policy's writer that is open, if that is who thinks, and since when it
 * has been writing: what it mends before anything of it acts is the same writing. */
const thinking = (task: Task): { since: number; writer?: Request; writes: number } | undefined => {
  if (task.phase !== "running") return undefined;
  let since: number | undefined;
  let writer: Request | undefined;
  let writes: number | undefined;
  let open = false;
  for (const entry of task.entries) {
    if (DEEDS.has(entry.kind)) {
      since = undefined;
      writer = undefined;
      writes = undefined;
      open = false;
    } else if (entry.kind === "policy") {
      writes = undefined;
    } else if (entry.kind === "request") {
      const request = task.requests.get(entry.id)!;
      if (request.kind === "check" || request.kind === "watch") continue;
      since = since ?? request.sentMs;
      if (request.endMs === undefined && request.cut === undefined) {
        open = true;
        if (request.kind === "write") writer = request;
      }
      if (request.kind === "write") writes = writes ?? request.sentMs;
    }
  }
  return open && since !== undefined ? { since, writer, writes: writes ?? since } : undefined;
};

/** In whole seconds from the first on: a line that is read for minutes does not jump. */
const whole = (ms: number): string => (ms < 10_000 ? t("time.seconds", { s: Math.max(0, Math.floor(ms / 1000)) }) : seconds(ms));

/** Who thinks and what about, with the time it has taken: the first of a policy takes minutes in which
 * nothing else shows. */
const thinkingLine = (task: Task, nowMs: number, timed: boolean): string | undefined => {
  const now = thinking(task);
  if (now === undefined) return undefined;
  const { since, writer, writes } = now;
  if (!writer) return timed ? t("card.thinking_for", { time: seconds(nowMs - since) }) : t("card.thinking");
  const model = visible(writer.model);
  if (policyStands(task) !== undefined) return t("policy.looks_on_for", { model, time: whole(nowMs - writer.sentMs) });
  const time = whole(nowMs - writes);
  return t(writer.firstMs === undefined ? "policy.thinks_for" : "policy.writes_for", { model, time });
};

/** How the policy that acts stands; undefined while none does. */
const policyStands = (task: Task): string | undefined => {
  if (task.phase !== "running") return undefined;
  const entry = [...task.entries].reverse().find((entry) => entry.kind === "policy");
  if (entry?.kind !== "policy" || ["asked", "held", "ended"].includes(entry.event)) return undefined;
  return task.stands ? standsLine(task.stands) : t("policy.acts");
};

/** What an action is called; with who did it, where several do something in the task. */
const actionTitle = (task: Task, action: Action): string => {
  const title = action.description ?? commandWords(action.line);
  const several = new Set([...task.actions.values()].map((one) => one.agent)).size > 1;
  if (!several || !action.agent) return title;
  return dotted(action.agent === "live" ? "Live" : (wordFor("members", action.agent) ?? action.agent), title);
};

/** "Actions": one row per action with what it acts on and what became of it, and the
 * questions, what the model said, asked and noted, and the end; while the model thinks, one
 * last row says for how long. */
export const actionRows = (task: Task, nowMs: number, timed = true): Row[] => {
  const rows: Row[] = [];
  task.entries.forEach((entry, index) => {
    if (entry.kind === "action") {
      const action = task.actions.get(entry.id)!;
      const { words, tone } = outcome(action, false);
      rows.push({ id: action.id, kind: "action", title: actionTitle(task, action), detail: words, tone });
      return;
    }
    const row = shared(task, entry, index, nowMs);
    if (row) rows.push(row);
  });
  const stands = policyStands(task);
  if (stands !== undefined) rows.push({ id: "stands", kind: "policy", title: stands, detail: "", tone: "wait" });
  const thinks = thinkingLine(task, nowMs, timed);
  if (thinks !== undefined) rows.push({ id: "thinking", kind: "thinking", title: thinks, detail: "", tone: "wait" });
  return rows;
};

const requestRow = (request: Request, nowMs: number): Row => {
  const after = (ms: number) => seconds(ms - request.sentMs);
  const parts: string[] = [];
  let tone: Tone = "quiet";
  if (request.firstMs !== undefined) parts.push(t("requests.first", { time: after(request.firstMs) }));
  // A reply that came whole at once: one time says both.
  if (request.firstMs !== undefined && request.firstMs === request.endMs && request.error === undefined) parts.pop();
  if (request.cut) {
    parts.push(t(request.cut.cancelled ? "requests.cancelled" : "requests.cut", { why: wordFor("cuts", request.cut.why) ?? request.cut.why }));
    // The task's end is no fault of the request's.
    if (request.cut.why !== "ended") tone = "bad";
  }
  if (request.error !== undefined) {
    parts.push(t("requests.failed", { why: request.error }));
    tone = "bad";
  } else if (request.endMs !== undefined) {
    parts.push(t("requests.ended", { time: after(request.endMs) }));
  } else if (!request.cut) {
    parts.push(t("requests.thinking", { time: after(nowMs) }));
    tone = "wait";
  }
  // One reply costs a fraction of a cent.
  if (request.cost !== undefined) parts.push(dollars(request.cost, 4));
  // A team that says the next step itself has no model: that is a round of its own code.
  const title = request.model ? `${wordFor("requests", request.kind) ?? t("requests.act")} · ${request.model}` : t("requests.round");
  return { id: request.id, kind: "request", title, detail: dotted(...parts), tone };
};

const screenRow = (action: Action): Row => {
  const settled = action.settled;
  const id = `s-${action.id}`;
  if (!settled) return { id, kind: "screen", title: t("screen.title"), detail: t("screen.settling"), tone: "wait" };
  let detail: string;
  if (settled.changed_after_ms === undefined) {
    // A wait is at rest as soon as it is over.
    detail = settled.rest_after_ms ? t("screen.same_in", { time: shortTime(settled.rest_after_ms) }) : t("screen.same");
  } else {
    const time = shortTime(settled.changed_after_ms);
    detail =
      settled.rest_after_ms === undefined
        ? t("screen.changed", { time })
        : t(settled.timed_out ? "screen.changed_still" : "screen.changed_rest", { time, rest: shortTime(settled.rest_after_ms) });
  }
  return { id, kind: "screen", title: t("screen.title"), detail, tone: "quiet" };
};

/** The kinds of rows of which a run folds into one, by the words for it. */
const FOLDS: Record<string, "folds.request" | "folds.screen" | "folds.control"> = { request: "folds.request", screen: "folds.screen", control: "folds.control" };

/** "All": every request, action, wait for the screen, question and retry in order. Runs of two
 * or more requests, waits for the screen, or refusals of the right to act fold into one row;
 * those whose id is in `open` show their rows under it. */
export const allRows = (task: Task, nowMs: number, open: ReadonlySet<string> = new Set()): Row[] => {
  const flat: Row[] = [];
  task.entries.forEach((entry, index) => {
    switch (entry.kind) {
      case "start":
        flat.push({ id: `e${index}`, kind: "start", title: t("card.task"), detail: entry.text, tone: "plain" });
        return;
      case "user":
        flat.push({ id: `e${index}`, kind: "user", title: t("card.you_said"), detail: entry.text, tone: "plain" });
        return;
      case "request":
        flat.push(requestRow(task.requests.get(entry.id)!, nowMs));
        return;
      case "action": {
        const action = task.actions.get(entry.id)!;
        const { words, tone } = outcome(action, true);
        flat.push({ id: action.id, kind: "action", title: action.line, detail: words, tone });
        return;
      }
      case "screen":
        flat.push(screenRow(task.actions.get(entry.id)!));
        return;
      case "control":
        flat.push({ id: `e${index}`, kind: "control", title: t("folds.control"), detail: t("folds.control_line"), tone: "wait" });
        return;
      default: {
        const row = shared(task, entry, index, nowMs);
        if (row) flat.push(row);
      }
    }
  });
  const rows: Row[] = [];
  for (let at = 0; at < flat.length; ) {
    let to = at + 1;
    while (FOLDS[flat[at].kind] && to < flat.length && flat[to].kind === flat[at].kind) to++;
    if (to - at < 2) {
      rows.push(flat[at]);
    } else {
      const run = flat.slice(at, to);
      const id = `g-${run[0].id}`;
      const waiting = run.some((row) => row.tone === "wait");
      rows.push({
        id,
        kind: "group",
        title: t("folds.many", { what: t(FOLDS[flat[at].kind]), number: run.length }),
        detail: open.has(id) ? "" : run[run.length - 1].detail,
        tone: waiting ? "wait" : "quiet",
        rows: run,
      });
      if (open.has(id)) rows.push(...run.map((row) => ({ ...row, inner: true })));
    }
    at = to;
  }
  return rows;
};

// ---- the folded card's one line ----

/** What Live did last, on one line; with what came of it, unless it is that the screen changed, which the
 * mark says. Why it did nothing, when that is so. */
export const lastDone = (task: Task): { text: string; tone: Tone } | null => {
  if (!task.talk) return null;
  if (task.phase === "failed" && !task.end?.actions && task.end?.text) return { text: task.end.text, tone: "bad" };
  const last = [...task.actions.values()].pop();
  if (!last) return null;
  const { words, tone } = outcome(last, false);
  const what = commandWords(last.description ? `(${visible(last.description)}) ${last.line.replace(/^\(.*?\)\s+/, "")}` : last.line);
  return { text: tone === "quiet" || tone === "bad" ? dotted(what, words) : what, tone };
};

/** What the task is doing at `nowMs`, and for how long it has been where that is worth reading; null once
 * it is over, when the head says how it went. The core says it with each step, and what comes after a line
 * that only stands to be read. */
export const lineAt = (task: Task, nowMs: number): { kind: Now["kind"]; text: string; time?: string } | null => {
  let { now, lastMs: from } = task;
  while (now?.then && nowMs - from >= now.holds_ms!) {
    from += now.holds_ms!;
    now = now.then;
  }
  return now ? { kind: now.kind, text: visible(now.words), time: now.since_ms === undefined ? undefined : whole(nowMs - now.since_ms) } : null;
};
