// What was done, newest first, in one card: tasks from the sessions' records (`history.list`), by day;
// one opened (`history.get`) shows its answer and its steps, and can be deleted, which can be undone for a
// while, and its records given to somebody. How long they are kept is Storage's.
import React, { useCallback, useEffect, useRef, useState } from "react";
import type { About } from "../../card/asks";
import { bridge } from "../../host";
import { dotted, language, numeral, t, wordFor } from "../../i18n";
import { keyLabels } from "../../keys";
import { plain } from "../../plain";
import { policyWords, type PolicyStep } from "../../policy";
import { system } from "../../system";
import { Button, copy, DoneMark, Spinner, WarnMark } from "../../ui";
import { visible } from "../../visible";
import { useSettingsApp } from "../app";
import { useEscape } from "../escape";
import { GiveRecords } from "../GiveRecords";
import { actionResult, cost, dayWords, duration, exactCost, groupByDay, type HistoryTask, type AgentOf } from "../state";
import { doneWords } from "../records";
import { tableOf } from "../table";
import type { Teams } from "../team";
import { fieldClass, Link, PageHead, SettingsGroup, words } from "../ui";

type Step =
  | { kind: "action"; at_s: number; action?: string; text: string; line: string; status: string | null; reason: string | null; changed: boolean | null; by_end?: boolean }
  | { kind: "confirm"; at_s: number; action?: string; text: string; answer: string; by: string; about?: About }
  | ({ kind: "policy"; at_s: number } & PolicyStep)
  | { kind: "said" | "question" | "user"; at_s: number; text: string };

/** An agent's part of a task: how long it was the one that acts, and what its requests cost. */
interface AgentPart extends AgentOf {
  seconds: number | null;
  cost_usd: number | null;
}

interface Opened {
  task: HistoryTask;
  answer: string | null;
  steps: Step[];
  agents?: AgentPart[];
}

const OUTCOME_TONE: Record<HistoryTask["outcome"], string> = {
  done: "text-moss",
  denied: "text-ink-3",
  unanswered: "text-ink-3",
  failed: "text-error",
  running: "text-background-ui",
  stopped: "text-ink-3",
};

const time = (started: number, withDay: boolean) =>
  new Date(started * 1000).toLocaleString(language(), withDay ? { month: "short", day: "numeric", hour: "numeric", minute: "2-digit" } : { hour: "numeric", minute: "2-digit" });

const Outcome: React.FC<{ outcome: HistoryTask["outcome"] }> = ({ outcome }) => (
  <span className={`inline-flex shrink-0 items-center gap-[5px] text-small font-semibold ${OUTCOME_TONE[outcome]}`}>
    {outcome === "done" && <DoneMark />}
    {outcome === "failed" && <WarnMark failed />}
    {outcome === "running" && <Spinner />}
    {t(`outcomes.${outcome}`)}
  </span>
);

/** That a click opens it, at the end of a task's line. */
const Opens: React.FC = () => (
  <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.6" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true" className="shrink-0 text-ink-3 rtl:rotate-180">
    <path d="M9 5l7 7-7 7" />
  </svg>
);

/** What the user said to the question before an action. */
const saidTo = ({ answer }: { answer: string }): string | undefined =>
  answer === "yes" ? t("history.asked_yes") : answer === "no" ? t("history.asked_no") : answer === "timed_out" ? t("history.asked_none") : undefined;

/** The most of a typed text that a step shows. */
const STEP_CHARS = 160;

/** One step, in words: what it did and what came of it; for an action the user was asked about, what they
 * said first. */
const StepLine: React.FC<{ step: Step; asked?: Extract<Step, { kind: "confirm" }> }> = ({ step, asked }) => {
  const policy = step.kind === "policy" ? policyWords(step) : null;
  const said = asked && saidTo(asked);
  const [mark, main, sub, tone] =
    step.kind === "action"
      ? ["", [visible(doneWords({ line: step.line, description: step.text }, undefined, STEP_CHARS)), said].filter(Boolean).join(" · "), said && asked?.answer !== "yes" && step.status === "rejected" ? "" : actionResult(step), step.status === "applied" || step.by_end ? "text-ink-2" : "text-warning"]
      : step.kind === "confirm"
        ? ["?", t("history.asked", { text: visible(step.text) }), wordFor("answers", step.answer) ?? step.answer, step.answer === "yes" || step.answer === "pre_authorized" ? "text-ink-2" : "text-warning"]
        : step.kind === "policy"
          ? ["∞", policy!.title, visible(policy!.detail), "text-ink-2"]
          : step.kind === "question"
            ? ["?", t("history.asked_you", { text: plain(step.text) }), "", "text-ink-2"]
            : step.kind === "user"
              ? ["", t("history.you", { text: step.text }), "", "text-ink-2"]
              : ["“", plain(step.text), "", "text-ink-2"];
  return (
    // The line the model wrote, for whoever looks for it.
    <li data-testid="step" title={step.kind === "action" ? visible(step.line) : undefined} className="grid grid-cols-[20px_1fr_auto] items-baseline gap-x-[10px] px-4 py-[8px]">
      <span aria-hidden="true" className="text-center font-semibold text-ink-3">
        {mark}
      </span>
      <span className="min-w-0 select-text">
        <span className="block break-words text-small">{main}</span>
        {sub && <span className={`block text-label ${tone}`}>{sub}</span>}
      </span>
      <span className="text-label text-ink-3 tabular-nums">+{t("time.seconds", { s: numeral(step.at_s, 1) })}</span>
    </li>
  );
};

/** The steps with each question at the action it was about, which is a row of its own only where that
 * action is not there. */
const rowsOf = (steps: Step[]) => {
  const acts = new Set(steps.flatMap((step) => (step.kind === "action" && step.action ? [step.action] : [])));
  const about = new Map(steps.flatMap((step) => (step.kind === "confirm" && step.action && acts.has(step.action) && saidTo(step) ? [[step.action, step] as const] : [])));
  return steps.filter((step) => !(step.kind === "confirm" && step.action && about.has(step.action))).map((step) => ({ step, asked: step.kind === "action" && step.action ? about.get(step.action) : undefined }));
};

/** What the teams there are are called, by name. */
const useTeams = () => {
  const [teams, setTeams] = useState<Teams | null>(null);
  useEffect(() => void bridge.call<Teams>("team.get").then(setTeams, () => undefined), []);
  const title = (name: string | null | undefined) => teams?.entries.find((team) => team.name === name)?.title;
  return { title: (team: HistoryTask["team"]) => team && (title(team.name) ?? team.title ?? team.name) };
};

interface TaskPageProps {
  opened: Opened;
  /** The models' real names, by the configuration's, and what their providers call them. */
  models: Record<string, { title: string; model: string }>;
  /** The team that did it. */
  team?: string;
  onBack: () => void;
  onDelete: () => void;
}

/** Whether an agent had a part in it: one of Live's, which never was on, or one that nobody asked, had none.
 * While the task runs nobody's time is known yet. */
const hadAPart = ({ seconds, cost_usd }: AgentPart): boolean => seconds === null || seconds >= 0.05 || !!cost_usd;

/** A task that was opened: its answer, who worked on it, and its steps. */
const TaskPage: React.FC<TaskPageProps> = ({ opened: { task, answer: told, steps, agents: all }, models, team, onBack, onDelete }) => {
  const answer = told && plain(told);
  const [copied, setCopied] = useState(false);
  const agents = all?.filter(hadAPart);
  const read = task.input_tokens !== undefined && t("history.tokens", { read: task.input_tokens.toLocaleString(language()), wrote: (task.output_tokens ?? 0).toLocaleString(language()) });
  const how = dotted(team, task.rounds !== undefined && t("history.rounds", { count: task.rounds }), read);
  return (
    <>
      <header className="flex flex-col gap-[6px]">
        <div className="flex items-center justify-between">
          <Link onClick={onBack} className="text-small">
            {t("history.all")}
          </Link>
          {task.outcome !== "running" && (
            <Button variant="outline" onClick={onDelete}>
              {t("history.delete")}
            </Button>
          )}
        </div>
        <h1 className="m-0 select-text font-display text-[calc(19px*var(--letters,1))] font-[650] leading-[1.35] wrap-anywhere">{task.text}</h1>
        <p className="m-0 flex flex-wrap items-center gap-x-[14px] gap-y-[4px] text-small text-ink-2">
          <Outcome outcome={task.outcome} />
          <span>{time(task.started, true)}</span>
          <span>{duration(task.seconds)}</span>
          <span>{exactCost(task.cost_usd)}</span>
        </p>
        {how && (
          <p data-testid="how" className="m-0 select-text text-small text-ink-2 tabular-nums">
            {how}
          </p>
        )}
      </header>
      {answer && (
        <SettingsGroup title={t("history.answer")}>
          <div className="flex items-start justify-between gap-4 px-4 py-3">
            <p data-testid="answer" className="m-0 min-w-0 select-text text-body leading-[1.5] whitespace-pre-line wrap-anywhere">
              {answer}
            </p>
            <Link onClick={() => setCopied(copy(answer))} className="shrink-0 text-small leading-[22px]">
              {t(copied ? "common.copied" : "common.copy")}
            </Link>
          </div>
        </SettingsGroup>
      )}
      <SettingsGroup title={t("history.steps")}>
        {steps.length ? (
          <ol className="m-0 list-none divide-y divide-line p-0">
            {rowsOf(steps).map(({ step, asked }, i) => (
              <StepLine key={i} step={step} asked={asked} />
            ))}
          </ol>
        ) : (
          <p className="m-0 px-4 py-3 text-small text-ink-2">{t("history.nothing")}</p>
        )}
      </SettingsGroup>
      {agents && agents.length > 0 && (
        <SettingsGroup title={t("history.models")}>
          {agents.map((agent) => (
            <div key={agent.name} data-testid="agent" className="grid grid-cols-[1fr_auto_auto] items-baseline gap-x-[14px] px-4 py-[8px] text-small">
              <span className="min-w-0">
                {/* A team that thinks by itself is known by its title; a member of one by its part, where that has
                    words, and its model. */}
                <span className="block truncate">{[agent.title ?? wordFor("members", agent.name), agent.model && (models[agent.model]?.title ?? agent.model)].filter(Boolean).join(" · ")}</span>
                {/* What its provider calls it. */}
                {agent.model && models[agent.model] && models[agent.model].model !== models[agent.model].title && <span className="block select-text text-label text-ink-3 wrap-anywhere">{models[agent.model].model}</span>}
              </span>
              <span className="text-ink-2 tabular-nums">{agent.seconds == null ? "" : t("history.acting", { time: duration(agent.seconds) })}</span>
              <span className="text-ink-2 tabular-nums">{exactCost(agent.cost_usd)}</span>
            </div>
          ))}
        </SettingsGroup>
      )}
      {task.outcome !== "running" && (
        <SettingsGroup>
          <GiveRecords id={task.id} />
        </SettingsGroup>
      )}
    </>
  );
};

/** For so long a deleted task can be had back; then it is gone from the disk. */
const UNDO_MS = 10_000;

/** Deleting with a way back in place of a question: the task is off the page at once, and off the disk once
 * the time is over, another one is deleted, or the page is left. `onGoing` is told of it when there is no way
 * back any more, `onOver` when the disk has done it, or has not. */
const useDeleting = (onGoing: (task: HistoryTask) => void, onOver: (problem?: string) => void) => {
  const [task, setTask] = useState<HistoryTask | null>(null);
  const waiting = useRef<{ task: HistoryTask; timer: number } | null>(null);
  const finish = useCallback(() => {
    if (!waiting.current) return;
    const { task, timer } = waiting.current;
    clearTimeout(timer);
    waiting.current = null;
    setTask(null);
    onGoing(task);
    bridge.call("history.delete", { id: task.id }).then(() => onOver(), (e) => onOver(words(e)));
  }, [onGoing, onOver]);
  useEffect(() => {
    window.addEventListener("pagehide", finish);
    return () => {
      window.removeEventListener("pagehide", finish);
      finish();
    };
  }, [finish]);
  return {
    task,
    remove: (task: HistoryTask) => {
      finish();
      waiting.current = { task, timer: window.setTimeout(finish, UNDO_MS) };
      setTask(task);
    },
    undo: () => {
      clearTimeout(waiting.current?.timer);
      waiting.current = null;
      setTask(null);
    },
  };
};

/** More tasks than one sees at a glance have a field to find one. */
const MANY = 8;

/** So many are drawn at first, and so many more each time the last of them comes into sight. */
const DRAWN = 50;

/** Stands under the tasks that are drawn while there are more. */
const More: React.FC<{ onSeen: () => void }> = ({ onSeen }) => {
  const end = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const seen = new IntersectionObserver(([it]) => it.isIntersecting && onSeen());
    seen.observe(end.current!);
    return () => seen.disconnect();
  }, [onSeen]);
  return <div ref={end} className="h-px" />;
};

export const History: React.FC = () => {
  const { config, session, settings, store } = useSettingsApp();
  const [query, setQuery] = useState("");
  const [list, setList] = useState<{ records: string | null; tasks: HistoryTask[] } | null>(null);
  const [drawn, setDrawn] = useState(DRAWN);
  const [opened, setOpened] = useState<Opened | null>(null);
  const [problem, setProblem] = useState<string | null>(null);

  // Until the new list is there the one before stands.
  const load = useCallback(
    () =>
      bridge.call<{ records: string | null; tasks: HistoryTask[] }>("history.list").then(
        (l) => {
          setList(l);
          setProblem(null);
        },
        (e) => setProblem(words(e)),
      ),
    [],
  );
  // Read again when a task begins or ends, and when the user comes back to the window.
  const idle = session.standing?.idle;
  useEffect(() => {
    void load();
    window.addEventListener("focus", load);
    return () => window.removeEventListener("focus", load);
  }, [idle, load]);
  const deleting = useDeleting(
    useCallback((gone) => setList((list) => list && { ...list, tasks: list.tasks.filter((task) => task.id !== gone.id) }), []),
    // The list no longer has a problem once it is read; what kept the task on the disk is said after that.
    useCallback((problem) => void load().then(() => problem && setProblem(problem)), [load]),
  );
  const teams = useTeams();
  // That a task has begun is said for a moment: the list has it only once the app has written it down.
  const [begun, setBegun] = useState<string | null>(null);
  useEffect(() => {
    if (begun === null) return;
    const gone = window.setTimeout(() => setBegun(null), 6000);
    return () => clearTimeout(gone);
  }, [begun]);
  useEscape(opened !== null, () => setOpened(null));
  const begin = (text: string) =>
    bridge.call("history.again", { text }).then(
      () => {
        setOpened(null);
        setBegun(text);
      },
      (e) => {
        setOpened(null);
        setProblem(words(e));
      },
    );

  const open = async (id: string) => {
    try {
      setOpened(await bridge.call<Opened>("history.get", { id }));
      setProblem(null);
    } catch (e) {
      setProblem(words(e));
    }
  };

  if (opened)
    return (
      <TaskPage
        opened={opened}
        models={Object.fromEntries(settings.models.map((m) => [m.name, m]))}
        team={teams.title(opened.task.team) ?? undefined}
        onBack={() => setOpened(null)}
        onDelete={() => {
          deleting.remove(opened.task);
          setOpened(null);
        }}
      />
    );
  const wanted = query.trim().toLowerCase();
  const tasks = list?.tasks.filter((task) => task.id !== deleting.task?.id) ?? [];
  // By its words, or by how it ended.
  const found = ({ text, outcome }: HistoryTask) => [text, t(`outcomes.${outcome}`)].some((words) => words.toLowerCase().includes(wanted));
  const many = new Set(tasks.map((task) => task.team?.name).filter(Boolean)).size > 1;
  const listed = tasks.filter(found);
  const groups = groupByDay(listed.slice(0, drawn));
  // What the list shows is what the table has.
  const makeTable = () =>
    bridge
      .call("history.export", { text: tableOf(listed, (task) => teams.title(task.team) || undefined, (name) => settings.models.find((model) => model.name === name)?.model ?? name) })
      .then(() => setProblem(null), (e) => setProblem(words(e)));
  return (
    <>
      <PageHead
        title={t("pages.history")}
        lead={
          <>
            {t("history.lead")}{" "}
            <Link onClick={() => store.getState().go("storage")}>{t("history.manage")}</Link>
          </>
        }
      />
      {problem && <p role="alert" className="m-0 text-small text-warning">{problem}</p>}
      {!list && !problem && (
        <p role="status" className="m-0 text-body text-ink-2">
          {t("history.reading")}
        </p>
      )}
      {list && !list.records && <p className="m-0 text-body text-ink-2">{t("history.no_records")}</p>}
      {list?.records && !tasks.length && (
        <div className="flex flex-col items-start gap-3">
          <p className="m-0 text-body text-ink-2">{t("history.none", { keys: keyLabels(config.hotkeys.start).join(system.joint) })}</p>
          <Button variant="outline" onClick={() => begin(t("first_tasks.asks"))}>
            {t("first_tasks.asks")}
          </Button>
        </div>
      )}
      {tasks.length > 0 && (
        <div className="flex items-center justify-end gap-2">
          {tasks.length > MANY && (
            <input type="search" value={query} onChange={(e) => (setQuery(e.target.value), setDrawn(DRAWN))} placeholder={t("history.search")} aria-label={t("history.search")} spellCheck={false} className={`${fieldClass} min-w-0 flex-1 font-normal`} />
          )}
          {listed.length > 0 && (
            <Button variant="outline" className="shrink-0" onClick={() => void makeTable()}>
              {t("history.table", { count: listed.length })}
            </Button>
          )}
        </div>
      )}
      {query && !groups.length && <p className="m-0 text-body text-ink-2">{t("catalogue.not_found", { query })}</p>}
      {groups.map((group) => (
        <SettingsGroup key={group.day.getTime()} title={dayWords(group.day, new Date())}>
          {group.tasks.map((task) => (
            <button
              key={task.id}
              type="button"
              data-task={task.id}
              onClick={() => open(task.id)}
              className="flex w-full cursor-pointer items-center gap-x-3 px-4 py-[9px] text-start first:rounded-t-card last:rounded-b-card hover:bg-wash"
            >
              <span className="min-w-0 flex-1">
                <span className="block truncate text-body leading-[22px]">{task.text}</span>
                <span title={exactCost(task.cost_usd) || undefined} className="block text-small leading-[19px] text-ink-2 tabular-nums">
                  {dotted(time(task.started, false), duration(task.seconds), cost(task.cost_usd), many && teams.title(task.team))}
                </span>
              </span>
              <Outcome outcome={task.outcome} />
              <Opens />
            </button>
          ))}
        </SettingsGroup>
      ))}
      {/* Another one each time: where it is still in sight with the new ones drawn, it is seen again. */}
      {listed.length > drawn && <More key={drawn} onSeen={() => setDrawn(drawn + DRAWN)} />}
      {begun !== null && (
        <p role="status" data-testid="begun" className="sticky bottom-4 z-10 m-0 max-w-[460px] self-center truncate rounded-card bg-text px-4 py-[10px] text-body text-background shadow-lg">
          {t("history.begun", { task: begun })}
        </p>
      )}
      {deleting.task && (
        <div role="status" data-testid="deleted" className="sticky bottom-4 z-10 flex items-center gap-4 self-center rounded-card bg-text px-4 py-[10px] text-body text-background shadow-lg">
          <span className="max-w-[380px] truncate">{t("history.deleted", { task: deleting.task.text })}</span>
          <button type="button" onClick={deleting.undo} className="cursor-pointer font-semibold underline underline-offset-[3px]">
            {t("history.undo")}
          </button>
        </div>
      )}
    </>
  );
};
