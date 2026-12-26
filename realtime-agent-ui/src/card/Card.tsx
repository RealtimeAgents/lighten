// The progress card. Its first line says how things stand, in whatever state: a dot in the colour of it
// (blinking red at work, yellow waiting for the user, green done, a red cross gone wrong, grey idle or
// stopped by the user), the one thing to know, and at the right end the Stop button while there is something
// to stop. What there is to answer stands under it, with the buttons at the bottom right: what does nothing
// left, what does it at the right end. Under all that, folded, the two views and their rows (model.ts), which
// the chevron or the card's hot key unfolds. While a task runs the app lets clicks through the card and shows
// its own Stop button over the room left for it; after, the card takes clicks. The card is as tall as what it
// shows. When the app says the bar is there without a task, the card rests on an idle line before the first
// task and after the × on a result: a click on it asks the app for the task input. The card is then the one
// panel under the avatar, and shows what the app says besides the task (panel.ts): a notice, the talk key's
// sign, the client that acts or Live's state on its line; the question before an action; and, while the
// avatar is hidden, a small whale (a bolt, when the avatar is he) at the line's left that brings her back.
// Under the line of a task under way stand that it is a persistent one and who works on it, as the core says
// it. What the user is asked about a policy, whether one is written and whether one that is over is kept,
// stands under the line too; the second also after the task, on the idle line as well, until it is answered
// or the next task begins. A task that is paused says why on its line, and under it what is left and what is
// done, the time it still waits, and End and Continue. One that is over shows its result first and whole, and
// what can be done with it: copied, done again, or, where the user or a missing answer stopped it, gone on
// with.
import React, { Fragment, useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore } from "react";
import { t } from "../i18n";
import { keyLabels } from "../keys";
import { system } from "../system";
import { didWell, keepWords } from "../policy";
import { MemoryAsk, MemoryLines } from "./Memory";
import { actionRows, allRows, head, lastDone, leftUndone, lineAt, moreWords, onceMore, openQuestion, troubleWords, seconds, taskOf, worked, type Pause, type PolicyAsk, type PolicyKeep, type Row, type Task } from "./model";
import { overLine, secondsLeft, timeLeft, workWords, type Asked, type Over } from "./panel";
import { coreNow, resting, type CardStore } from "./store";
import { Bolt } from "../Mark";
import { arrows, copy } from "../ui";
import { visible } from "../visible";
import { useLanguage } from "../Words";
import { wordsOf } from "./asks";

/** The rows shown while the task runs: the newest. After it, all of them, to scroll through. */
const SHOWN_WHILE_RUNNING = 8;

const useNow = (ticking: boolean) => {
  const [now, setNow] = useState(() => performance.now());
  useEffect(() => {
    if (!ticking) return;
    const timer = setInterval(() => setNow(performance.now()), 100);
    return () => clearInterval(timer);
  }, [ticking]);
  return ticking ? now : performance.now();
};

/** Yellow is for what waits for the user; what is under way by itself is red. */
const markOf = ({ kind, tone }: Row): string => (kind === "thinking" ? "thinking" : tone === "wait" && !["confirm", "ask", "pause"].includes(kind) ? "busy" : tone);

const RowLine: React.FC<{ row: Row; open?: boolean; onToggle?: () => void }> = ({ row, open, onToggle }) => {
  const body = (
    <>
      <Mark kind={markOf(row)} />
      {row.rows && <span className="fold" aria-hidden="true">{open ? "▾" : "▸"}</span>}
      <span className="title">{row.title}</span>
      {row.detail && <span className="detail">{row.detail}</span>}
    </>
  );
  if (row.rows)
    return (
      <button type="button" className="row group" data-row={row.kind} aria-expanded={open} onClick={onToggle}>
        {body}
      </button>
    );
  return (
    <div className={`row kind-${row.kind}${row.inner ? " inner" : ""}`} data-row={row.kind}>
      {body}
    </div>
  );
};

/** The dot beside what stands on the line. */
const OVER_MARKS: Record<Over["kind"], string> = { listening: "listening", notice: "quiet", driver: "thinking", live: "thinking" };

/** The dot, or, while the microphone is open, bars that move. */
const Mark: React.FC<{ kind: string }> = ({ kind }) => (
  <span className={`mark mark-${kind}`} aria-hidden="true">
    {kind === "listening" && [0, 1, 2, 3].map((bar) => <i key={bar} />)}
  </span>
);

/** Where the app's Stop button goes, in a panel of its own that takes clicks. The arrow at its left is drawn
 * here, and while clicks go through the card the app has a clear panel over it: where the two stand and how large
 * they are is the same in realtime-agent-core/crates/shell/src/overlay/layout.rs. */
const StopRoom = () => <span className="stop-room" aria-hidden="true" />;

/** A small whale, for the avatar while she is hidden: its body with a fluke, an eye and a spout. */
const Whale: React.FC<{ bolt: boolean; onClick: () => void }> = ({ bolt, onClick }) => (
  <button type="button" className="whale" aria-label={t("card.show_avatar")} title={t("card.show_avatar")} data-testid="card-whale" onClick={onClick}>
    {bolt ? <Bolt size={18} /> : <WhaleDrawing />}
  </button>
);
const WhaleDrawing = () => (
  <svg viewBox="0 0 24 24" width="18" height="18" aria-hidden="true">
    <path
      fill="currentColor"
      d="M2.5 13.2c0-3.6 3.2-6.2 7.4-6.2 3.9 0 6.9 2.1 7.9 5.2.9-.2 1.7-.9 2-2 .3-.9 1.5-.9 1.7 0 .5 2.6-.9 5-3.4 5.9-1.2 1.9-3.5 3-6.4 3H9c-3.8 0-6.5-2.5-6.5-5.9z"
    />
    <circle cx="6.6" cy="12.6" r="0.9" fill="#1a1a1a" />
    <path d="M10.2 5.2V3.4M8.6 4.6 7.6 3.3M11.8 4.6l1-1.3" fill="none" stroke="currentColor" strokeWidth="1.1" strokeLinecap="round" />
  </svg>
);

/** What ends a line, in any of its forms. */
const BREAK = /\r\n|[\n\v\f\r\u0085\u2028\u2029]/;

/** Whether a text that scrolls has more below what is in sight. */
const useMore = <T extends HTMLElement>(text: string) => {
  const box = useRef<T>(null);
  const [more, setMore] = useState(false);
  const look = () => {
    const { scrollTop, clientHeight, scrollHeight } = box.current!;
    setMore(scrollHeight - scrollTop - clientHeight > 2);
  };
  useLayoutEffect(look, [text]);
  return { box, more, look };
};

/** The words of a question, all of them. A long text scrolls, as a job for a command-line agent
 * may be or what is to be typed, and that there is more is said until its end was in sight, so
 * that no yes is given to half of it unawares. A line's end is marked: a line that is only too
 * wide goes on below it too. */
const QuestionText: React.FC<{ text: string }> = ({ text }) => {
  const { box, more, look } = useMore<HTMLParagraphElement>(text);
  return (
    <div className="words">
      <p id="card-question-text" ref={box} onScroll={look}>
        {text.split(BREAK).map((line, k, lines) => (
          // The lines of one text never change their places.
          <Fragment key={k}>
            {visible(line)}
            {k + 1 < lines.length && (
              <>
                {line && <span className="break">↵</span>}
                {"\n"}
              </>
            )}
          </Fragment>
        ))}
      </p>
      {more && (
        <span className="more" data-testid="card-question-more">
          {t("card.scroll")}
        </span>
      )}
    </div>
  );
};

/** What stands under the line of a question before an action, whose headline is on the line: what goes
 * out, what else is to be known, and small what is pressed; or the words of the model that asks. The
 * time left, No and Yes with the keys that answer from anywhere; Escape says no. The press goes to the
 * app before the click: a yes counts only from the mouse itself, which the app sees at the press. */
const QuestionBlock: React.FC<{ asked: Asked; nowMs: number } & Pick<CardActions, "onPress" | "onAnswer" | "onFolder">> = ({ asked, nowMs, onPress, onAnswer, onFolder }) => {
  const words = asked.about && wordsOf(asked.about);
  useEffect(() => {
    const press = (event: KeyboardEvent) => event.key === "Escape" && onAnswer("no");
    window.addEventListener("keydown", press);
    return () => window.removeEventListener("keydown", press);
  }, [onAnswer]);
  return (
    <div className="question" data-testid="card-question" role="alertdialog" aria-labelledby={words ? "card-line" : "card-question-text"}>
      {words ? (
        <>
          {words.amount && <blockquote>{words.amount}</blockquote>}
          {words.sends !== undefined && (
            <blockquote>
              <QuestionText text={words.sends} />
            </blockquote>
          )}
          {words.notes.map(({ text, warns }) => (
            <p key={text} className={warns ? "note warns" : "note"}>
              {text}
            </p>
          ))}
          <p className="where" data-testid="card-question-where">
            {words.where}
          </p>
        </>
      ) : (
        <QuestionText text={asked.text} />
      )}
      {asked.folder && (
        <p className="folder" data-testid="card-question-folder">
          <span title={visible(asked.folder)}>{t("asks.folder", { folder: visible(asked.folder) })}</span>
          <button type="button" className="quiet" onClick={onFolder}>
            {t("asks.other_folder")}
          </button>
        </p>
      )}
      <Time left={(asked.untilMs - nowMs) / asked.timeoutMs} />
      <div className="answers">
        <span className="left" data-testid="card-question-left">
          {t("asks.left", { time: t("time.seconds", { s: secondsLeft(asked, nowMs) }), no: words?.no ?? t("card.no") })}
        </span>
        {asked.about?.whole_task && (
          <button type="button" className="quiet" onMouseDown={onPress} onClick={() => onAnswer("yes_for_task")}>
            {t("asks.whole_task")}
          </button>
        )}
        <span className="pair">
          <button type="button" className="no" onMouseDown={onPress} onClick={() => onAnswer("no")}>
            {words?.no ?? t("card.no")} <kbd>{asked.denyKey}</kbd>
          </button>
          <button type="button" className="yes" onMouseDown={onPress} onClick={() => onAnswer("yes")}>
            {words?.yes ?? t("card.yes")} <kbd>{asked.allowKey}</kbd>
          </button>
        </span>
      </div>
    </div>
  );
};

/** The part of a time that is left, from 1 down to 0. */
const Time: React.FC<{ left: number }> = ({ left }) => (
  <div className="time" aria-hidden="true">
    <i style={{ width: `${Math.max(0, Math.min(1, left)) * 100}%` }} />
  </div>
);

/** Whether a result, or why a task is paused, has room on the card's line, on two rows of it at the most: a letter of Chinese or
 * Japanese is as wide as two of others. */
const fitsTheLine = (text: string): boolean => !BREAK.test(text) && [...text].reduce((wide, c) => wide + (/[\u1100-\uffff]/.test(c) ? 2 : 1), 0) <= 64;

/** What the agent asks and waits for: all of its words, and the way to answer. The task input goes
 * over the card's line, so the question stands under it, folded or not. */
const AskBlock: React.FC<{ text: string; startKey: string | null; onInput: () => void }> = ({ text, startKey, onInput }) => (
  <div className="question asks">
    <div data-testid="card-answer">
      <QuestionText text={text} />
    </div>
    <div className="answers">
      <button type="button" className="yes" onClick={onInput}>
        {t("card.answer")} {startKey && <kbd>{keyLabels(startKey).join(system.joint)}</kbd>}
      </button>
    </div>
  </div>
);

/** What a task came to, all of it. */
const Answer: React.FC<{ text: string }> = ({ text }) => {
  const { box, more, look } = useMore<HTMLDivElement>(text);
  return (
    <div className="ends">
      <div className="answer ended" data-testid="card-answer" ref={box} onScroll={look}>
        {text}
      </div>
      {more && (
        <span className="more" data-testid="card-answer-more">
          {t("card.scroll")}
        </span>
      )}
    </div>
  );
};

/** What there is to do with a task that is over: its result copied, and the task again, which for one
 * that did not get to its end goes on from there: a new task is told what the last ones did. */
const Next: React.FC<{ task: Task; unanswered: boolean; /** The way out of what kept its model from answering, in Settings. */ fix?: string } & Pick<CardActions, "onAgain" | "onModels">> = ({ task, unanswered, fix, onAgain, onModels }) => {
  const [copied, setCopied] = useState(false);
  const done = task.phase === "done";
  const again = unanswered ? "card.ask_again" : task.phase === "stopped" ? "card.go_on" : "card.try_again";
  return (
    <div className="next" data-testid="card-next">
      {done && task.end!.text && (
        <button type="button" onClick={() => setCopied(copy(task.end!.text))}>
          {t(copied ? "common.copied" : "common.copy")}
        </button>
      )}
      {(!done || unanswered) && (
        <button type="button" className={fix ? undefined : "yes"} onClick={() => onAgain(onceMore(task))}>
          {t(again)}
        </button>
      )}
      {fix && (
        <button type="button" className="yes" onClick={onModels}>
          {fix}
        </button>
      )}
    </div>
  );
};

/** What the user reads and answers while a task is paused, and `why` it is where the card's line has no
 * room for that. */
const PauseBlock: React.FC<{ pause: Pause; why?: string; nowMs: number; onPause: CardActions["onPause"] }> = ({ pause, why, nowMs, onPause }) => {
  const left = pause.untilMs - nowMs;
  const items = (which: "left" | "done", list: string[]) =>
    list.length > 0 && (
      <>
        <p className="count">{t(`pause.${which}`, { count: list.length })}</p>
        <ul className={`items-${which}`} aria-label={t(`pause.${which}`, { count: list.length })}>
          {list.map((item, index) => (
            <li key={index}>{item}</li>
          ))}
        </ul>
      </>
    );
  return (
    <div className="question pause" data-testid="card-pause" role="group" aria-label={t("pause.title")}>
      {why && <p>{why}</p>}
      {(pause.words !== undefined || pause.thinking || pause.answer !== undefined) && (
        <div className="talk" data-testid="card-pause-talk" role="status">
          {pause.words !== undefined && <p className="words">{pause.words}</p>}
          <p>{pause.answer ?? (pause.thinking && t("card.thinking"))}</p>
        </div>
      )}
      {pause.left.length + pause.done.length > 0 && (
        <div className="items" data-testid="card-pause-items">
          {items("left", pause.left)}
          {items("done", pause.done)}
        </div>
      )}
      <Time left={left / pause.timeoutMs} />
      <div className="answers">
        <span className="left" data-testid="card-pause-left">
          {t("pause.ends_in", { time: timeLeft(left) })}
        </span>
        <button type="button" onClick={() => onPause(pause.number, "end")}>
          {t("pause.end")}
        </button>
        <button type="button" className="yes" onClick={() => onPause(pause.number, "continue")}>
          {t("pause.continue")}{pause.limit && <span className="more-of"> {moreWords(pause.limit)}</span>}
        </button>
      </div>
    </div>
  );
};

/** Whether a policy is written: with no answer in time it is. */
const PolicyAskBlock: React.FC<{ ask: PolicyAsk; nowMs: number; onPolicy: CardActions["onPolicy"] }> = ({ ask, nowMs, onPolicy }) => {
  const { question, kept } = ask;
  const left = Math.max(0, ask.untilMs - nowMs);
  const well = kept && didWell(kept);
  return (
    <div className="question policy" data-testid="card-policy-ask" role="group" aria-label={t("policy.write_label")}>
      <p>{t("policy.write")}</p>
      <Time left={left / ask.timeoutMs} />
      <div className="answers">
        <span className="left">{t("policy.write_left", { time: t("time.seconds", { s: Math.ceil(left / 1000) }) })}</span>
        <button type="button" onClick={() => onPolicy(question, "not_now")}>
          {t("policy.not_now")}
        </button>
        {kept && (
          <button type="button" className="kept" title={visible(kept.wanted)} onClick={() => onPolicy(question, "use_kept")}>
            {t("policy.use", { title: visible(kept.title) })}{well && <span className="more-of">{t("policy.use_well", { well })}</span>}
          </button>
        )}
        <button type="button" className="yes" onClick={() => onPolicy(question, "write")}>
          {t("policy.write_it")}
        </button>
      </div>
    </div>
  );
};

/** Whether a policy that is over is kept. */
const PolicyKeepBlock: React.FC<{ keep: PolicyKeep; onPolicy: CardActions["onPolicy"] }> = ({ keep, onPolicy }) => {
  const { question, name, policy, before } = keep;
  const { how, asks } = keepWords(policy, before);
  return (
    <div className="question policy" data-testid="card-policy-keep" role="group" aria-label={t("policy.keep_label")}>
      <p>{how}</p>
      <p className="asks-it">{asks}</p>
      <div className="answers">
        <button type="button" onClick={() => onPolicy(question, "drop", name)}>
          {t(before ? "policy.no_replace" : "policy.no_keep")}
        </button>
        <button type="button" className="yes" onClick={() => onPolicy(question, "keep", name)}>
          {t(before ? "policy.yes_replace" : "policy.yes_keep")}
        </button>
      </div>
    </div>
  );
};

export interface CardActions {
  onClose: () => void;
  onHistory: () => void;
  /** A click on the idle line, or on Answer: the task input. */
  onInput: () => void;
  /** A press on the question's No or Yes, then the answer. */
  onPress: () => void;
  onAnswer: (answer: "yes" | "yes_for_task" | "no") => void;
  /** The user wants the work the question is about done in another folder: the app opens the system's
   * picker, and asks again with what was chosen. */
  onFolder: () => void;
  /** The same words as a new task. */
  onAgain: (text: string) => void;
  /** Settings on its Models page: a key, the sign-in, another model. */
  onModels: () => void;
  /** What becomes of a paused task: the answer to the pause of that number. */
  onPause: (pause: number, answer: "continue" | "end") => void;
  /** What the user says to the question of that number about a policy, and whether one is kept with its
   * name. */
  onPolicy: (question: number, answer: "write" | "use_kept" | "not_now" | "keep" | "drop" | "never", policy?: string) => void;
  /** A click on the whale: the avatar back. */
  onShowAvatar: () => void;
}

export const CardView: React.FC<{ store: CardStore } & CardActions> = ({ store, onClose, onHistory, onInput, onPress, onAnswer, onFolder, onAgain, onModels, onPause, onPolicy, onShowAvatar }) => {
  useLanguage();
  const state = useSyncExternalStore(store.subscribe, store.get);
  const task = taskOf(state.steps);
  const running = task?.phase === "running";
  // The page's clock runs for the task's time and for a question's.
  const pageNow = useNow((task !== null && !task.end) || state.question !== null);
  const list = useRef<HTMLDivElement>(null);
  const nowMs = coreNow(state, pageNow);

  const rows = task ? (state.view === "actions" ? actionRows(task, nowMs, state.timed) : allRows(task, nowMs, state.open)) : [];
  const shown = running ? rows.slice(-SHOWN_WHILE_RUNNING) : rows;

  // The newest row in sight as rows come; after the task, from the bottom until the user scrolls.
  useLayoutEffect(() => {
    if (running && list.current) list.current.scrollTop = list.current.scrollHeight;
  });
  const lastPhase = useRef(task?.phase);
  useLayoutEffect(() => {
    if (task?.phase !== lastPhase.current && list.current) list.current.scrollTop = list.current.scrollHeight;
    lastPhase.current = task?.phase;
  });

  const rest = resting(state);
  const over = overLine(state, rest);
  const whale = state.avatarHidden && <Whale bolt={state.avatarBolt} onClick={onShowAvatar} />;
  // Each question is a new one on the page: its text begins at its first line, however far the
  // last one was scrolled.
  const question = state.question && <QuestionBlock key={state.question.untilMs} asked={state.question} nowMs={pageNow} onPress={onPress} onAnswer={onAnswer} onFolder={onFolder} />;
  // One question at a time: this one waits as long as it takes, and the others do not.
  const others = task?.policyAsk || task?.pause || state.question;
  const keep = task?.policyKeep && !others && <PolicyKeepBlock key={task.policyKeep.question} keep={task.policyKeep} onPolicy={onPolicy} />;
  const asked = task?.memory.find((one) => one.event === "asks");
  const remember = asked && !others && !keep && <MemoryAsk key={asked.question} ask={asked} onAnswer={onPolicy} />;
  if (rest)
    return (
      <div className={over || question || keep || remember ? "card" : "card slim"} data-testid="card">
        <div className="head">
          {whale}
          <button type="button" className="idle" data-testid="card-idle" onClick={onInput}>
            <Mark kind={over ? OVER_MARKS[over.kind] : "quiet"} />
            {over ? (
              <span className="over" data-testid="card-over">
                {over.text}
              </span>
            ) : (
              <span className="idle-words" data-testid="card-words">
                {t("card.idle")}
              </span>
            )}
            {!over && state.startKey && (
              <span className="idle-key" data-testid="card-key">
                {keyLabels(state.startKey).join(system.joint)}
              </span>
            )}
          </button>
          {/* The app's Stop button: for a client that acts through MCP, and for the user's own words. */}
          {(state.driver || state.talk.state !== "off") && <StopRoom />}
        </div>
        {question}
        {keep}
        {remember}
      </div>
    );
  if (!task) return <div className="card empty" />;
  const h = head(task, nowMs, state.timed);
  /** At the end of the line: with the steps under it what they came to, else the time alone. */
  const facts = state.expanded ? h.facts : state.timed && seconds(worked(task, nowMs));
  const work = workWords(task, state.standing);
  // Also while a persistent task goes on beside its question, and while that is paused: the question stays
  // where it is, whole, with the way to answer it.
  const asks = !state.question && !task.policyAsk ? openQuestion(task) : undefined;
  const left = leftUndone(task);
  const trouble = troubleWords(task);
  // A result that has room on the line is the line; a longer one stands under it.
  const last = lastDone(task);
  const short = task.end && !left && !trouble && !last && h.answer !== undefined && fitsTheLine(h.answer);
  const answer = trouble ? trouble.line : task.end && !short && !task.talk ? h.answer : undefined;
  const byUser = task.end?.stopped === "takeover" || task.end?.stopped === "user";
  const why = task.pause && task.now && !fitsTheLine(task.now.words) ? task.now.words : undefined;
  // While the task is under way: what is being done now, or what the user is asked.
  const now: { kind: string; text: string; time?: string } | null = state.question
    ? { kind: "question", text: state.question.about ? wordsOf(state.question.about).title : t("asks.it_asks") }
    : asks
      ? { kind: "question", text: t("card.asking") }
      : why
        ? { kind: "paused", text: t("card.paused") }
        : last
          ? { kind: "action", text: last.text }
          : state.expanded && running
            ? null
            : lineAt(task, nowMs);
  const wraps = (!running && !last) || (now !== null && ["question", "policy", "trouble"].includes(now.kind));
  const mark = over
    ? OVER_MARKS[over.kind]
    : now?.kind === "question" || now?.kind === "trouble" || task.pause
      ? "wait"
      : now?.kind === "control"
        ? "quiet"
        : running
          ? "thinking"
          : byUser || left || last?.tone === "quiet"
            ? "quiet"
            : task.phase === "done"
              ? "ok"
              : "bad";
  const tab = (view: "actions" | "all", label: string) => (
    <button
      type="button"
      role="tab"
      aria-selected={state.view === view}
      className={state.view === view ? "tab on" : "tab"}
      onClick={() => store.setView(view)}
    >
      {label}
    </button>
  );
  return (
    <div className={`card phase-${task.phase}${asks ? " asks" : ""}`} data-testid="card">
      <div className="head" data-testid="card-head">
        {whale}
        <Mark kind={mark} />
        {over ? (
          <span className="over" data-testid="card-over">
            {over.text}
          </span>
        ) : now ? (
          <span id="card-line" className={wraps ? "head-title wraps" : state.timed && now.time ? "head-title lasts" : "head-title"} data-testid={asks ? "card-title" : "card-now"}>
            <span className="what">{now.text}</span>
            {state.timed && now.time && <span className="time-of"> · {now.time}</span>}
          </span>
        ) : (
          <span className="head-title wraps" data-testid={short ? "card-answer" : "card-title"}>
            {left ? left.title : trouble ? trouble.title : short ? h.answer : h.title}
          </span>
        )}
        {/* While the user is asked, the time that runs is the question's; and on one row there is no room for two. */}
        {facts && !state.question && !asks && !task.talk && (over || wraps || !now?.time) && (
          <span className="head-facts" data-testid="card-facts">
            {facts}
          </span>
        )}
        <button
          type="button"
          className={state.expanded ? "chevron open" : "chevron"}
          aria-label={t(state.expanded ? "card.hide_steps" : "card.show_steps")}
          aria-expanded={state.expanded}
          onClick={() => store.toggleExpanded()}
        >
          <svg viewBox="0 0 24 24" width="16" height="16" aria-hidden="true">
            <path d="M6 9.5l6 6 6-6" fill="none" stroke="currentColor" strokeWidth="2.4" strokeLinecap="round" strokeLinejoin="round" />
          </svg>
        </button>
        {/* With the bar there without a task, × is for a result: it goes back to the idle line. */}
        {task.end && state.talk.state === "off" ? (
          <button type="button" className="close" aria-label={t("common.close")} onClick={onClose}>
            ×
          </button>
        ) : (
          <StopRoom />
        )}
      </div>
      {/* The task input goes over the line, and the question is to be read right under it. */}
      {work && !asks && (
        <div className="work" data-testid="card-work">
          {work.persistent && <span className="persistent">{t("bubbles.persistent")}</span>}
          {work.who && <span className="who">{work.who}</span>}
        </div>
      )}
      {question}
      {task.policyAsk && <PolicyAskBlock ask={task.policyAsk} nowMs={nowMs} onPolicy={onPolicy} />}
      {asks && <AskBlock text={asks} startKey={state.startKey} onInput={onInput} />}
      {task.pause && <PauseBlock pause={task.pause} why={why} nowMs={nowMs} onPause={onPause} />}
      {answer && <Answer text={answer} />}
      {left && (
        <p className={left.answer === "no" ? "undone" : "undone warns"} data-testid="card-undone">
          {left.why}
        </p>
      )}
      <MemoryLines lines={task.memory.filter((one) => one.event !== "asks")} onAnswer={onPolicy} />
      {task.end && !task.talk && <Next key={task.id} task={task} unanswered={left?.answer === "timed_out"} fix={trouble?.fix} onAgain={onAgain} onModels={onModels} />}
      {keep}
      {remember}
      {state.expanded && (
        <>
          <div className="tabs" role="tablist" onKeyDown={arrows(true)}>
            {tab("actions", t("card.actions"))}
            {tab("all", t("card.all"))}
            {running && state.viewKey && <span className="hint">{t("card.switches", { keys: keyLabels(state.viewKey).join(system.joint) })}</span>}
            {!running && (
              <button type="button" className="history" onClick={onHistory}>
                {t("pages.history")}
              </button>
            )}
          </div>
          <div className={running ? "rows" : "rows scrolls"} ref={list} data-testid="card-rows">
            {shown.map((row) => (
              <RowLine key={row.id} row={row} open={state.open.has(row.id)} onToggle={() => store.toggle(row.id)} />
            ))}
          </div>
        </>
      )}
    </div>
  );
};
