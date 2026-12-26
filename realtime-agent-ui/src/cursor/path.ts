// Where the blue cursor is and what it draws, worked out from the core's steps of the latest task
// (ra_core::Progress, one per `cursor.progress` event, docs/code/bridge.md), the real pointer and the
// avatar: plain functions of the steps and the time, so the page and its tests read them the same
// way. There is one pointer, the real one, and it is blue for as long as an agent works it: a light flies
// out of the avatar and onto it, and back when the mouse is the user's again. All points are global points (the main display's top-left corner is 0, 0; y grows
// downward), times are the page's clock in milliseconds. It only draws: nothing here waits for it.
import type { Step } from "../card/model";

export interface Pt {
  x: number;
  y: number;
}

/** Where the real pointer and the avatar are now. */
export interface Where {
  pointer: Pt;
  /** Where the cursor comes out of the avatar and goes back into it. */
  home: Pt;
}

/** A ripple at a click, a trail along a drag, or a puff where it leaves the avatar and goes back in, from `start` on. */
export interface Mark {
  kind: "ripple" | "trail" | "puff";
  points: Pt[];
  start: number;
  /** A click of the real pointer's, which the light dips with. */
  here?: boolean;
}

export interface CursorState {
  /** Its flight out of the avatar to the pointer, or back from `from`; it is on the pointer after the one
   * and gone after the other. Null: no light. */
  flight: { start: number; back: boolean; from: Pt | null } | null;
  marks: Mark[];
  /** The actions under way until their results, by id. */
  actions: Record<string, { kind: string; points: Pt[] }>;
  /** What has the mouse, by number: a task, and what Live or a client does beside it. */
  runs: number[];
  /** Those that wait for the user, or for a policy that is being written: the mouse is the user's meanwhile. */
  waits: number[];
  /** Those that a policy acts for. */
  policies: number[];
  /** Live is on: the light stays out between the things it does. */
  live: boolean;
}

/** Out of the avatar to the pointer, and back. */
export const FLY_MS = 420;
export const RIPPLE_MS = 600;
export const TRAIL_MS = 900;
export const PUFF_MS = 280;
/** How long the light dips as it clicks. */
const PRESS_MS = 220;
/** What the shell's reason for a way says of a click that took the pointer and put it back (realtime-agent-core/crates/shell/src/executor.rs). */
const BORROWED = "the pointer was borrowed";

export const noCursor: CursorState = { flight: null, marks: [], actions: {}, runs: [], waits: [], policies: [], live: false };

const PRESSES = new Set(["click", "mouse_down", "mouse_up"]);
const LASTS = { ripple: RIPPLE_MS, trail: TRAIL_MS, puff: PUFF_MS };

const isOut = (state: CursorState) => state.flight !== null && !state.flight.back;

/** Out of the avatar, unless it is out already. */
const comeOut = (state: CursorState, now: number, where: Where): CursorState =>
  isOut(state) ? state : { ...state, flight: { start: now, back: false, from: null }, marks: [...state.marks, { kind: "puff", points: [where.home], start: now }], actions: {} };

/** Nothing has the mouse any more, and Live is off: back into the avatar. */
const goBack = (state: CursorState, now: number, where: Where): CursorState => {
  if (!isOut(state) || state.runs.length || state.live) return state;
  const puff: Mark = { kind: "puff", points: [where.home], start: now + FLY_MS };
  return { ...state, marks: [...state.marks, puff], flight: { start: now, back: true, from: positionAt(state, now, where) } };
};

/** Live was turned on or off. */
export const setLive = (state: CursorState, live: boolean, now: number, where: Where): CursorState =>
  live ? comeOut({ ...state, live }, now, where) : goBack({ ...state, live }, now, where);

/** What a policy's step says of who acts: it does from here on, or no longer; null when it says nothing of it. */
const POLICY_ACTS: Record<string, boolean> = { began: true, changed: true, back: true, resumed: true, held: false, ended: false };

/** The light after one step at `now`. It is on the real pointer and nowhere else, so that there is one
 * pointer on the screen and never two: a click in the background, or with the pointer borrowed for it, which
 * is back at the user's hand by then, only ripples where it was. While the task waits for the user, and
 * while a policy is only being written, the mouse is theirs, and has no light. */
export const take = (before: CursorState, step: Step, now: number, where: Where): CursorState => {
  const others = <T extends number>(all: T[]) => all.filter((run) => run !== step.task);
  const acts = step.step === "policy" ? POLICY_ACTS[step.event as string] : undefined;
  const policies = acts === undefined ? before.policies : acts ? [...others(before.policies), step.task] : others(before.policies);
  const state = { ...before, marks: before.marks.filter((m) => now - m.start < LASTS[m.kind]), policies };
  if (step.step === "end" || step.step === "pause") return goBack({ ...state, runs: others(state.runs), waits: others(state.waits), policies: others(policies) }, now, where);
  const waits = step.phase === "asking" || step.now?.kind === "question" || (step.now?.kind === "policy" && !policies.includes(step.task));
  // What comes after the end is of something that is over, but for an action: what Live does goes on with it.
  const known = [...state.runs, ...state.waits].includes(step.task) || step.step === "start" || step.step === "resume" || step.step === "action";
  if (!known) return state;
  if (waits) return goBack({ ...state, runs: others(state.runs), waits: [...others(state.waits), step.task] }, now, where);
  const { marks, ...out } = comeOut({ ...state, runs: [...others(state.runs), step.task], waits: others(state.waits) }, now, where);
  switch (step.step) {
    case "action": {
      const points = ((step.points as [number, number][] | undefined) ?? []).map(([x, y]) => ({ x, y }));
      return { ...out, marks, actions: { ...out.actions, [step.action_id as string]: { kind: step.kind as string, points } } };
    }
    case "result": {
      const { [step.action_id as string]: action, ...actions } = out.actions;
      const way = step.way as { by: string; why?: string } | undefined;
      const [target] = action?.points ?? [];
      if (target && step.status === "applied" && (way?.by === "pointer" || way?.by === "accessibility")) {
        const here = way.by === "pointer" && !way.why?.includes(BORROWED);
        if (PRESSES.has(action.kind)) marks.push({ kind: "ripple", points: [target], start: now, here });
        if (action.kind === "drag") marks.push({ kind: "trail", points: action.points, start: now });
      }
      return { ...out, marks, actions };
    }
    default:
      return { ...out, marks };
  }
};

const clamp = (u: number) => Math.min(1, Math.max(0, u));

/** As a hand moves: away gently, fastest before the middle, and slowly onto the target. */
const ease = (u: number) => {
  const v = u ** 0.8;
  return v * v * v * (10 - 15 * v + 6 * v * v);
};

/** Where the light is at `t`; null when it is not on the screen. */
export const positionAt = (state: CursorState, t: number, where: Where): Pt | null => {
  const { flight } = state;
  if (!flight || (flight.back && t >= flight.start + FLY_MS)) return null;
  const [from, to] = flight.back ? [flight.from ?? where.pointer, where.home] : [where.home, where.pointer];
  const u = ease(clamp((t - flight.start) / FLY_MS));
  // It arcs upward, as if thrown: the arc is greatest halfway and gone at both ends.
  const lift = Math.min(160, Math.hypot(to.x - from.x, to.y - from.y) * 0.25) * 4 * u * (1 - u);
  return { x: from.x + (to.x - from.x) * u, y: from.y + (to.y - from.y) * u - lift };
};

export interface Look extends Pt {
  /** 1 is its full size, on the pointer. */
  scale: number;
  opacity: number;
  /** How blue the pointer is: not at all while the light is on its way. */
  blue: number;
  /** Where it was in the last moments, the latest first. */
  tail: Pt[];
}

const TAIL_MS = 130;

/** How it looks at `t`: a light that grows out of the avatar, flies with a tail behind it, and makes the
 * pointer blue where it lands, until it goes back; it dips as the pointer clicks. Null when it is not on
 * the screen. */
export const lookAt = (state: CursorState, t: number, where: Where): Look | null => {
  const at = positionAt(state, t, where);
  if (!at || !state.flight) return null;
  const done = clamp((t - state.flight.start) / FLY_MS);
  /** How much of the way from the avatar to the pointer it is, by the time. */
  const near = state.flight.back ? 1 - done : done;
  const grown = 1 - (1 - clamp(near / 0.4)) ** 3;
  // In the last seventh of the time it is a pointer's size away or less.
  const blue = clamp((near - 0.82) / 0.18);
  const dip = state.marks
    .filter((m) => m.here && t >= m.start && t < m.start + PRESS_MS)
    .reduce((dip, m) => Math.max(dip, Math.sin((Math.PI * (t - m.start)) / PRESS_MS)), 0);
  const tail = [];
  for (let back = 13; back <= TAIL_MS; back += 13) tail.push(positionAt(state, t - back, where)!);
  return { ...at, scale: (0.5 + 0.5 * blue) * (1 - 0.2 * dip), opacity: grown, blue, tail };
};

/** The marks to draw at `t`, each with how far into its life it is, 0 to 1. */
export const marksAt = (state: CursorState, t: number): (Mark & { age: number })[] =>
  state.marks.map((m) => ({ ...m, age: (t - m.start) / LASTS[m.kind] })).filter((m) => m.age >= 0 && m.age < 1);

/** Whether something of it still moves at `t`, or will. */
export const movesAt = (state: CursorState, t: number) =>
  (state.flight !== null && t < state.flight.start + FLY_MS + TAIL_MS) || state.marks.some((m) => t < m.start + LASTS[m.kind]);
