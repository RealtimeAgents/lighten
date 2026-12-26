// What the card page keeps: the steps of the latest task as the app delivered them, whether its
// steps show under its head, the view chosen, the folded rows opened, where the core's clock is
// now, whether the bar is there when no task runs, with the × that goes back to its idle line,
// and what the app says besides the task (panel.ts): a notice, the talk key's sign, a question
// before an action, the client that acts, Live's state, and that the avatar is hidden; and how
// things stand in the session, as the core said last.
import type { Standing } from "../standing";
import { taskOf, type Step } from "./model";
import type { Asked, Panel, Question, Talk } from "./panel";

export type View = "actions" | "all";

export interface CardState extends Panel {
  steps: Step[];
  /** The steps show under the head; folded, the card is its head and the answer. */
  expanded: boolean;
  /** How long a task has been at work stands on its line. */
  timed: boolean;
  view: View;
  /** The folded rows of the All view that are open, by id. */
  open: ReadonlySet<string>;
  /** The hot key that switches the view during a task, as docs/code/bridge.md writes keys; null without one. */
  viewKey: string | null;
  /** The bar is there when no task runs, as the app says: its idle line, which opens the task
   * input. Without it the card shows nothing before a task, and the app takes it away at ×. */
  idle: boolean;
  /** The hot key that opens the task input, shown on the idle line; null without one. */
  startKey: string | null;
  /** The user closed the last task's result with ×. */
  closed: boolean;
  /** The question before an action that waits for the user's yes or no; null when none does. */
  question: Asked | null;
  /** The avatar is hidden: the mark that brings her back shows at the line's left. */
  avatarHidden: boolean;
  /** She is Bolt. */
  avatarBolt: boolean;
  /** Null until the core has said it. */
  standing: Standing | null;
  /** The newest step's time on the core's clock, and this page's clock when it came: the core's
   * clock now is that time plus what this page's clock has run since. */
  anchor: { coreMs: number; pageMs: number } | null;
}

export interface CardStore {
  get(): CardState;
  subscribe(listener: () => void): () => void;
  /** A step: one of a new task leaves the last task's behind, and opens on the Actions view. */
  add(step: Step): void;
  /** The card's hot key: folded, Actions, All, and folded again. */
  switchView(): void;
  /** The chevron. */
  toggleExpanded(): void;
  /** As the app remembers it, untold. */
  setExpanded(expanded: boolean): void;
  setTimed(timed: boolean): void;
  setView(view: View): void;
  toggle(id: string): void;
  setViewKey(key: string | null): void;
  /** As the app says: whether the bar is there when no task runs, and its start hot key. */
  setIdle(idle: boolean, startKey: string | null): void;
  /** The ×: the last task's result is put away. */
  close(): void;
  /** The last task's result again (her menu's Card). */
  reopen(): void;
  /** Words of the app's or the core's own, for the line; null takes them away. */
  setNotice(text: string | null): void;
  setTalk(talk: Talk): void;
  setDriver(name: string | null): void;
  setLive(words: string | null): void;
  setAvatarHidden(hidden: boolean, bolt?: boolean): void;
  setStanding(standing: Standing): void;
  /** A question before an action, timed from now on the page's clock; null when the app ends it. */
  ask(question: Question | null): void;
}

export const createCardStore = (pageNow: () => number): CardStore => {
  /** How a task's card begins, as Settings has it. What the user folds or unfolds holds for the task on it. */
  let unfolded = false;
  let state: CardState = {
    steps: [],
    expanded: false,
    timed: false,
    view: "actions",
    open: new Set(),
    viewKey: null,
    idle: false,
    startKey: null,
    closed: false,
    anchor: null,
    notice: null,
    talk: { state: "off", held: false },
    driver: null,
    live: null,
    question: null,
    avatarHidden: false,
    avatarBolt: false,
    standing: null,
  };
  const listeners = new Set<() => void>();
  const set = (next: CardState) => {
    state = next;
    listeners.forEach((listener) => listener());
  };
  return {
    get: () => state,
    subscribe(listener) {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    add(step) {
      const fresh = step.step === "start";
      // How a policy stands is said once a second: the last one is all there is to it.
      const again = step.step === "policy_shows" && state.steps[state.steps.length - 1]?.step === "policy_shows";
      set({
        ...state,
        steps: fresh ? [step] : [...(again ? state.steps.slice(0, -1) : state.steps), step],
        expanded: fresh ? unfolded : state.expanded,
        view: fresh ? "actions" : state.view,
        open: fresh ? new Set() : state.open,
        closed: fresh ? false : state.closed,
        anchor: { coreMs: step.core_ms, pageMs: pageNow() },
      });
    },
    switchView() {
      if (!state.expanded) {
        set({ ...state, expanded: true, view: "actions" });
      } else if (state.view === "actions") {
        set({ ...state, view: "all" });
      } else {
        set({ ...state, expanded: false, view: "actions" });
      }
    },
    toggleExpanded: () => set({ ...state, expanded: !state.expanded }),
    setExpanded(on) {
      unfolded = on;
      set({ ...state, expanded: on });
    },
    setTimed: (timed) => set({ ...state, timed }),
    setView: (view) => set({ ...state, view }),
    toggle(id) {
      const open = new Set(state.open);
      if (open.has(id)) open.delete(id);
      else open.add(id);
      set({ ...state, open });
    },
    setViewKey: (viewKey) => set({ ...state, viewKey }),
    setIdle: (idle, startKey) => set({ ...state, idle, startKey }),
    close: () => set({ ...state, closed: true }),
    reopen: () => set({ ...state, closed: false }),
    setNotice: (notice) => set({ ...state, notice }),
    setTalk: (talk) => set({ ...state, talk }),
    setDriver: (driver) => set({ ...state, driver }),
    setLive: (live) => set({ ...state, live }),
    setAvatarHidden: (avatarHidden, avatarBolt = false) => set({ ...state, avatarHidden, avatarBolt }),
    setStanding: (standing) => set({ ...state, standing }),
    ask: (question) =>
      set({
        ...state,
        question: question && {
          text: question.text,
          about: question.about,
          allowKey: question.allow_key,
          denyKey: question.deny_key,
          folder: question.folder,
          timeoutMs: question.timeout_ms,
          untilMs: pageNow() + question.timeout_ms,
        },
      }),
  };
};

/** Whether the card rests on its idle line: the bar is there when no task runs, or something is on it
 * that is never hidden, Live's state or a question, which an instant command asks without a task; and
 * there is no task yet or the user closed the last one's result. */
export const resting = (state: CardState): boolean => (state.idle || state.live !== null || state.question !== null) && (state.closed || taskOf(state.steps) === null);

/** The core's clock now, as the page reckons it from the newest step: that step's time at the
 * least, though the page's own `pageMs` was read a moment before the step came. */
export const coreNow = (state: CardState, pageMs: number): number =>
  state.anchor ? state.anchor.coreMs + Math.max(0, pageMs - state.anchor.pageMs) : 0;
