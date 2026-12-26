// Bolt, alive: the character of the app's icon as the avatar. This file moves him; drawing.ts
// draws him and poses.ts says what he does. Each number of his look is a spring to where the pose
// wants it, so that one pose can follow another at any moment without a jump, and his hands are
// springs in the picture, so that they come after him. CSS and the Web Animations API cannot do the
// arms: a hose is a path that is another at every frame, and in Safari the CSS property `d` has no
// effect.
//
// Nothing runs while nothing moves: frames are asked for until the springs are at rest, and between
// moves a slow timer lets him breathe (a transform of the whole picture, which is not drawn anew for
// it), blink and fall asleep.
import type { Box, Point } from "../bubbles";
import type { Figure, Load, Moment, Now } from "../figure";
import { LASTS } from "../mood";
import { BOX, VIEW, drawing, placed, type Hands, type Look } from "./drawing";
import { FACE, FOLLOWS, MOVES, POSES, REST, aimed, stateOf, talkMs, talking, type Move, type Pose, type State } from "./poses";

/** Each number's spring: how many times a second it would swing, and how soon it stops (1: at once). */
const SPRINGS: Partial<Record<keyof Look, [number, number]>> = {
  x: [7, 0.9],
  y: [9, 0.9],
  lean: [2.4, 0.55],
  bend: [2.8, 0.5],
  tall: [4.2, 0.5],
  turn: [3, 0.85],
  nod: [3, 0.85],
  gazeX: [6, 1],
  gazeY: [6, 1],
  open: [13, 1],
  smiling: [14, 1],
  mouth: [11, 1],
  blush: [3, 1],
  band: [5, 0.6],
  spark: [11, 1],
};
const OTHERS: [number, number] = [7, 0.85];
const HAND: [number, number] = [3.4, 0.62];
const HAND_TURNS: [number, number] = [3.4, 0.6];
const NAMES = Object.keys(REST) as (keyof Look)[];
/** The hands' places are springs of their own, in the picture. */
const PLACES = ["leftX", "leftY", "rightX", "rightY"];
const SPRUNG = NAMES.filter((name) => !PLACES.includes(name));
/** The numbers in degrees and in units of the picture; the others go from 0 to about 1. Each is at
 * rest once no pixel would be another. */
const LARGE: ReadonlySet<keyof Look> = new Set<keyof Look>(["x", "y", "lean", "bend", "turn", "nod", "slope", "browSlope", "wide", "leftTurn", "rightTurn"]);

/** A beat of the timer between moves: his breath moves his head by less than half a point in one. */
const BEAT_MS = 280;
/** Between two frames while only his eyes or his balance move; a move has all the display gives. */
const CALM_MS = 24;
/** One breath asleep, and of how many one has Zs. */
const SLEEPS_MS = 5200;
const ZS = 4;
/** With nothing to do and the pointer away from him this long, he falls asleep. */
const AWAKE_MS = 4 * 60_000;
/** The pointer this near to him, in points, is for him: it keeps him awake and wakes him. */
const NEAR = 120;
/** After an action he goes on working this long, so that his arm does not come and go between two. */
const AFTER_MS = 1100;
/** His eyes go after the pointer once it is this much further, of all they can turn. */
const GLANCE = 0.08;

const between = (low: number, high: number) => low + Math.random() * (high - low);

export const load: Load = async ({ box, tell }) => {
  const { svg, draw, doze } = drawing(box);
  svg.classList.add("bolt");
  const still = matchMedia("(prefers-reduced-motion: reduce)");

  let now: Now | null = null;
  let state: State = "rest";
  let changedAt = 0;
  let task: Now["mood"] = null;
  const since = { mood: -Infinity, live: -Infinity };
  let awakeAt = performance.now();
  let asleep = false;
  /** Until when he goes on working though he only thinks; 0 while he does not. */
  let worksUntil = 0;
  let move: { name: Move; at: number } | null = null;
  const due = { blink: performance.now() + 2500, shift: performance.now() + 9000, again: 0 };
  let blinkUntil = 0;
  let sway = 0;
  /** While he thinks: which side he looks to. */
  let wanders = 1;
  let pointer: Point | null = null;
  const gaze = { x: 0, y: 0 };
  let aim: Point | null = null;
  /** When his finger taps next: his arm must be out first. */
  let tapAt = 0;
  let level = 0;
  /** What he is saying, from `at` on. */
  let speech = { text: "", at: 0 };

  const look: Look = { ...REST };
  const speed = Object.fromEntries(NAMES.map((name) => [name, 0])) as Record<keyof Look, number>;
  const at = { left: placed(REST).at(REST.leftX, REST.leftY), right: placed(REST).at(REST.rightX, REST.rightY) };
  const pace = { left: { x: 0, y: 0 }, right: { x: 0, y: 0 } };
  let hands: Hands = { left: "fist", right: "fist", taps: "right" };

  /** Points of his area for one unit of the picture. */
  const scale = () => Math.min(box.clientWidth / VIEW.w, box.clientHeight / VIEW.h);
  /** The point of his area in the picture. */
  const inPicture = ({ x, y }: Point): Point => ({ x: (x - box.clientWidth / 2) / scale() + VIEW.w / 2, y: (y - box.clientHeight) / scale() + VIEW.h });

  const go = (name: Move) => {
    move = { name, at: performance.now() };
    tell({ motion: name });
  };

  const stateAt = (time: number): State => (now ? stateOf(now, { mood: time - since.mood, live: time - since.live }, asleep) : "rest");
  /** What he does, from how things are; a change begins its move. */
  const settle = (time: number) => {
    const wanted = stateAt(time);
    if (wanted !== "rest" && wanted !== "asleep") [awakeAt, asleep] = [time, false];
    if (wanted === "thinking" && state === "working") {
      worksUntil ||= time + AFTER_MS;
      if (time < worksUntil) return;
    }
    worksUntil = 0;
    if (wanted === state) return;
    const was = state;
    state = wanted;
    changedAt = time;
    tell({ expression: state });
    if (was === "asleep") go("startle");
    else if (was === "held") go("land");
    else if (state === "noticed") go("hello");
    else if (state === "done") go("hop");
    else if (state === "failed") go("sigh");
    if (state !== "working") aim = null;
    [due.again, wanders] = [time + 1400, 1];
  };

  /** Where every number wants to be now. */
  const wantedAt = (time: number): { pose: Look; gloves: Hands } => {
    const pose: Pose = POSES[state];
    const gloves: Hands = { left: "fist", right: "fist", taps: hands.taps, ...pose.gloves };
    const want: Look = { ...REST, ...pose };
    if (now?.persistent) want.band = 1;
    if (state === "working") {
      const target = aim ?? pointer;
      const { gloves: g, taps, ...arm } = aimed(target && inPicture(target));
      Object.assign(want, arm);
      Object.assign(gloves, { left: "fist", right: "fist" }, g, { taps });
    } else if (FOLLOWS.has(state)) {
      want.gazeX += gaze.x;
      want.gazeY += gaze.y;
      want.turn += gaze.x * 20;
      want.nod += gaze.y * 12;
    }
    if (state === "rest" || state === "live") want.lean += sway;
    if (state === "thinking") [want.gazeX, want.turn] = [want.gazeX * wanders, want.turn * wanders];
    if (state === "listening" && !still.matches) {
      want.open += 0.1 * level;
      want.browUp += 0.5 * level;
      want.tall += 0.02 * level;
    }
    if (now?.noticed && state !== "listening") want.blush = 1;
    if (now?.live.state === "speaking" && !still.matches) Object.assign(want, talking(speech.text, time - speech.at));
    if (state === "speaking") {
      want.rightTurn += 12 * Math.sin(time / 520);
      want.rightY += 16 * Math.sin(time / 390);
    }
    if (move) {
      const over: Pose | null = MOVES[move.name](time - move.at, { want, taps: gloves.taps });
      if (over) {
        const { gloves: g, ...numbers } = over;
        Object.assign(want, numbers);
        Object.assign(gloves, g);
      } else move = null;
    }
    if (time < blinkUntil) want.open = 0;
    // Under the band there is less room for his brows.
    if (want.band > 0) want.browUp = Math.min(want.browUp, 0.3);
    return { pose: want, gloves };
  };

  /** One step of a spring of `[times a second, damping]` towards `to`: its new place and speed. */
  const spring = (from: number, v: number, to: number, [f, z]: [number, number], dt: number): [number, number] => {
    const w = 2 * Math.PI * f;
    const faster = v + (w * w * (to - from) - 2 * z * w * v) * dt;
    return [from + faster * dt, faster];
  };

  /** The frame that is asked for, and the timer that runs: one of the two at most. */
  let frame = 0;
  let beat = 0;
  let last = 0;
  /** Moves all by the time since the last frame; false once all is where it wants to be. */
  const step = (time: number): boolean => {
    settle(time);
    if (tapAt && time >= tapAt) {
      tapAt = 0;
      if (state === "working") go("tap");
    }
    const { pose, gloves } = wantedAt(time);
    hands = gloves;
    if (still.matches) {
      // Only his face changes, at once.
      for (const name of NAMES) look[name] = FACE.has(name) ? pose[name] : REST[name];
      hands = { left: "fist", right: "fist", taps: "right" };
      const body = placed(look);
      [at.left, at.right] = [body.at(REST.leftX, REST.leftY), body.at(REST.rightX, REST.rightY)];
      move = null;
      draw(look, hands, at);
      return false;
    }
    // Steps short enough for the quickest spring, whatever the display's rate.
    let left = Math.min(0.05, Math.max(0.001, (time - last) / 1000));
    last = time;
    let moves = move !== null || time < blinkUntil;
    while (left > 0) {
      const dt = Math.min(left, 1 / 160);
      left -= dt;
      for (const name of SPRUNG) {
        if (look[name] === pose[name] && speed[name] === 0) continue;
        const kind = SPRINGS[name] ?? (name.endsWith("Turn") ? HAND_TURNS : OTHERS);
        [look[name], speed[name]] = spring(look[name], speed[name], pose[name], kind, dt);
      }
      const body = placed(look);
      for (const side of ["left", "right"] as const) {
        const to = body.at(pose[`${side}X`], pose[`${side}Y`]);
        for (const axis of ["x", "y"] as const) [at[side][axis], pace[side][axis]] = spring(at[side][axis], pace[side][axis], to[axis], HAND, dt);
      }
    }
    // What is as good as there is there, and is not drawn anew while something else still moves.
    for (const name of SPRUNG) {
      const small = LARGE.has(name) ? 0.15 : 0.004;
      if (Math.abs(pose[name] - look[name]) > small || Math.abs(speed[name]) > small * 8) moves = true;
      else [look[name], speed[name]] = [pose[name], 0];
    }
    const body = placed(look);
    for (const side of ["left", "right"] as const) {
      const to = body.at(pose[`${side}X`], pose[`${side}Y`]);
      if (Math.hypot(to.x - at[side].x, to.y - at[side].y) > 0.4 || Math.hypot(pace[side].x, pace[side].y) > 3) moves = true;
      else [at[side], pace[side]] = [to, { x: 0, y: 0 }];
    }
    draw(look, hands, at);
    return moves;
  };

  const breathe = (time: number) => {
    if (still.matches) return;
    const [period, depth] = state === "asleep" ? [SLEEPS_MS, 0.02] : [3900, 0.011];
    // To a thousandth of his height: a beat that would move him by less makes no new picture.
    const breath = Math.round(depth * Math.sin((time / period) * 2 * Math.PI) * 1000) / 1000;
    const slept = (time - (awakeAt + AWAKE_MS)) / SLEEPS_MS;
    doze(state === "asleep" && !move && Math.floor(slept) % ZS === 0 ? slept % 1 : null);
    svg.style.transform = `scale(${(1 - breath * 0.45).toFixed(4)}, ${(1 + breath).toFixed(4)})`;
  };

  /** Asks for the next frame, or for one a little later when little moves. */
  const again = (calm: boolean) => {
    if (calm) beat = window.setTimeout(() => (frame = requestAnimationFrame(run)), CALM_MS);
    else frame = requestAnimationFrame(run);
  };
  const run = (time: number) => {
    frame = 0;
    breathe(time);
    const speaks = now?.live.state === "speaking" && !still.matches;
    if (step(time) || speaks || worksUntil || tapAt) again(!move && !speaks && time - changedAt > 1000);
    else rest();
  };
  /** Moves from now on, until all is at rest again. */
  const wake = () => {
    clearTimeout(beat);
    if (frame || document.hidden) return;
    last = performance.now() - 16;
    frame = requestAnimationFrame(run);
  };

  /** The time between moves: he breathes, and now and then something small. */
  const rest = () => {
    clearTimeout(beat);
    if (document.hidden) return;
    if (still.matches) {
      // Nothing to do but to see a state end.
      if (state in LASTS) beat = window.setTimeout(wake, 1000);
      return;
    }
    beat = window.setTimeout(() => {
      const time = performance.now();
      breathe(time);
      const quiet = state === "rest";
      if (quiet && time - awakeAt > AWAKE_MS) {
        asleep = true;
        go("yawn");
      } else if (stateAt(time) !== state) {
        // A state that ends by itself is over.
      } else if (time > due.blink && look.open > 0.5) {
        blinkUntil = time + 95;
        // Now and then twice.
        due.blink = time + (Math.random() < 0.15 ? 260 : between(3200, 7500));
      } else if (time > due.shift && (quiet || state === "live")) {
        sway = sway > 0 ? between(-3, -1) : between(2, 5);
        due.shift = time + between(11_000, 26_000);
      } else if (time > due.again && state === "asking") {
        go("wave");
        due.again = time + 6500;
      } else if (time > due.again && state === "thinking") {
        go("ponder");
        wanders = -wanders;
        due.again = time + 2600;
      } else return rest();
      wake();
    }, BEAT_MS);
  };
  document.addEventListener("visibilitychange", () => (document.hidden ? (cancelAnimationFrame(frame), (frame = 0), clearTimeout(beat)) : wake()));
  still.addEventListener("change", () => {
    svg.style.transform = "";
    doze(null);
    wake();
  });

  const figure: Figure = {
    bounds(): Box {
      const s = scale();
      return { x: box.clientWidth / 2 + (BOX.x - VIEW.w / 2) * s, y: box.clientHeight + (BOX.y - VIEW.h) * s, w: BOX.w * s, h: BOX.h * s };
    },
    show(to) {
      const time = performance.now();
      // The task's mood goes on behind his listening: heard, he is not sorry again for what failed before.
      if (to.mood !== "listening" && to.mood !== task) [task, since.mood] = [to.mood, time];
      if (to.live.state !== now?.live.state) {
        since.live = time;
        speech = { text: "", at: time };
      }
      if (now && to.persistent && !now.persistent) go("flex");
      now = { ...to, live: { ...to.live } };
      if (to.talk !== "listening") level = 0;
      wake();
    },
    look(x, y) {
      pointer = { x, y };
      const { left, top } = { left: box.clientWidth / 2, top: box.clientHeight + (440 - VIEW.h) * scale() };
      if (Math.hypot(x - left, y - top) < NEAR) {
        awakeAt = performance.now();
        if (asleep) {
          asleep = false;
          wake();
        }
      }
      // Far off or near, a turn of the same kind: more the further, never past all he can.
      const to = { x: Math.tanh((x - left) / 260), y: Math.tanh((y - top) / 260) };
      if (Math.hypot(to.x - gaze.x, to.y - gaze.y) < GLANCE) return;
      Object.assign(gaze, to);
      if (FOLLOWS.has(state) || (state === "working" && !aim)) wake();
    },
    moment(moment: Moment) {
      const time = performance.now();
      if (moment.kind === "begin") go("ready");
      else if (moment.kind === "click") go("boop");
      else if (moment.kind === "moved") {
        // Held by his head: his foot comes after.
        speed.lean = Math.max(-160, Math.min(160, speed.lean + moment.x * 7));
        speed.y = Math.max(-900, Math.min(900, speed.y - moment.y * 14));
      } else if (moment.kind === "act") {
        aim = moment.at;
        tapAt = time + (state === "working" ? 60 : 300);
      } else if (moment.kind === "loud") level = moment.level;
      else {
        // What is still to be said goes on with this.
        const said = talkMs(speech.text);
        speech = time - speech.at > said ? { text: moment.text, at: time } : { text: speech.text + moment.text, at: speech.at };
      }
      wake();
    },
  };
  tell({ expression: state });
  wake();
  return figure;
};
