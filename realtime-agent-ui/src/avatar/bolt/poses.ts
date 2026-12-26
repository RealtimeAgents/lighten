// What Bolt does: a pose for each thing he shows (`stateOf`), the short moves that go over one
// (`MOVES`), where he points (`aimed`) and how his mouth goes with words (`talking`). Plain values
// and functions of time, so that the page and its tests read them the same way. How he gets from
// one to the next is index.ts's.
import type { Now } from "../figure";
import { isOn } from "../live";
import { LASTS, isEnd } from "../mood";
import { FOOT, SHOULDER, TIP, type Hands, type Look } from "./drawing";

export type Pose = Partial<Look> & { gloves?: Partial<Omit<Hands, "taps">> };

/** Himself, with nothing to do. Every pose says only what is different from this. */
export const REST: Look = {
  x: 0,
  y: 0,
  lean: -4,
  bend: 0,
  tall: 1,
  turn: 0,
  nod: 0,
  gazeX: 0,
  gazeY: 0,
  open: 1,
  smiling: -0.4,
  lid: 0,
  slope: 0,
  brow: 0,
  browUp: 0,
  browSlope: 0,
  wide: 46,
  mouth: 0,
  smile: 1,
  round: 0,
  blush: 0,
  leftX: 108,
  leftY: 590,
  leftTurn: 196,
  rightX: 736,
  rightY: 594,
  rightTurn: 166,
  band: 0,
  spark: 0,
};

/** The numbers of his face: all that changes while the user wants less motion. */
export const FACE: ReadonlySet<keyof Look> = new Set<keyof Look>(["open", "smiling", "lid", "slope", "brow", "browUp", "browSlope", "wide", "mouth", "smile", "round", "blush", "band"]);

export const POSES = {
  rest: {},
  /** The pointer is on him. */
  noticed: { lean: -2, tall: 1.02, open: 1.1, wide: 62, mouth: 0.8, blush: 1 },
  /** He leans in, a hand where an ear would be. */
  listening: { lean: -9, bend: 5, tall: 0.985, turn: -14, nod: 6, open: 1.14, brow: 1, browUp: 0.3, wide: 34, smile: 0.8, rightX: 772, rightY: 428, rightTurn: -24, gloves: { right: "open" } },
  /** His chin on his hand. Not on one finger: that one, by itself on a small hand, says something else. */
  thinking: { lean: 2, turn: 16, nod: -14, gazeX: 0.8, gazeY: -1, brow: 1, browUp: 0.1, browSlope: -4, wide: 24, smile: -0.2, leftX: 250, leftY: 618, leftTurn: 34 },
  /** His pointing arm is `aimed`'s. */
  working: { wide: 40, mouth: 0.25, brow: 1, browSlope: -8 },
  asking: { lean: -1, tall: 1.03, nod: -8, open: 1.12, brow: 1, browUp: 0.9, wide: 22, mouth: 0.42, round: 0.5, smile: 0, rightX: 772, rightY: 250, rightTurn: 6, gloves: { right: "open" } },
  /** He sits back, his eyes on the user. */
  paused: { lean: 9, bend: -4, tall: 0.95, nod: 8, wide: 40, smile: 0.7, leftX: 176, leftY: 588, leftTurn: 60, rightX: 640, rightY: 560, rightTurn: -60 },
  done: { lean: -4, wide: 66, mouth: 1, open: 0, smiling: 1, blush: 0.7, rightX: 780, rightY: 356, rightTurn: 78, gloves: { right: "thumb" } },
  failed: { lean: 4, bend: 7, tall: 0.93, nod: 26, gazeY: 0.9, lid: 0.34, slope: 16, brow: 1, browUp: 0.1, browSlope: 18, wide: 34, smile: -1, leftX: 132, leftY: 600, leftTurn: 184, rightX: 696, rightY: 584, rightTurn: 178 },
  /** Hands off. */
  stopped: { lean: 3, tall: 0.985, open: 1.08, wide: 26, smile: 0, brow: 1, browUp: 0.6, leftX: 96, leftY: 320, leftTurn: -16, rightX: 762, rightY: 340, rightTurn: 14, gloves: { left: "open", right: "open" } },
  /** One moment: the finger as on the app's icon. */
  connecting: { lean: -6, turn: 12, nod: -8, gazeX: 0.7, gazeY: -0.8, wide: 26, smile: 0.5, rightX: 786, rightY: 330, rightTurn: 8, gloves: { right: "point" } },
  live: { lean: -7, bend: 3, open: 1.06, wide: 46, mouth: 0.28 },
  /** What his mouth does is `talking`'s. */
  speaking: { lean: -5, wide: 44, mouth: 0.4, rightX: 784, rightY: 446, rightTurn: 42, gloves: { right: "open" } },
  /** He hears nothing: his hands are on his ears. */
  muted: { lean: -4, brow: 1, browUp: 0.4, wide: 26, smile: 0.2, leftX: 78, leftY: 420, leftTurn: 14, rightX: 772, rightY: 432, rightTurn: -26, gloves: { left: "open", right: "open" } },
  held: { y: -40, lean: 6, tall: 1.08, open: 1.16, wide: 26, mouth: 0.6, round: 0.8, smile: 0, brow: 1, browUp: 0.9, leftX: 100, leftY: 520, leftTurn: 230, rightX: 740, rightY: 540, rightTurn: 130, gloves: { left: "open", right: "open" } },
  asleep: { lean: 7, bend: 4, tall: 0.96, nod: 20, open: 0, smiling: -0.7, wide: 18, mouth: 0.22, round: 0.7, smile: 0, leftX: 120, leftY: 606, rightX: 706, rightY: 584 },
} satisfies Record<string, Pose>;
export type State = keyof typeof POSES;

/** The states in which his eyes go after the pointer. */
export const FOLLOWS: ReadonlySet<State> = new Set<State>(["rest", "noticed", "done", "live", "speaking", "muted"]);
/** What he shows of how things are; `ms` since the mood and since Live's state last changed. */
export const stateOf = (now: Now, ms: { mood: number; live: number }, asleep: boolean): State => {
  const { mood, live, talk } = now;
  if (now.held) return "held";
  if (mood === "listening") return "listening";
  if (mood === "waiting") return now.paused ? "paused" : "asking";
  if (mood === "acting" || live.state === "acting") return "working";
  if (mood === "thinking" || talk === "writing") return "thinking";
  if (isEnd(mood) && ms.mood < LASTS[mood]) return mood;
  if (live.state === "error" && ms.live < LASTS.failed) return "failed";
  if (now.noticed) return "noticed";
  if (live.state === "speaking" || live.state === "connecting") return live.state;
  if (isOn(live)) return live.muted ? "muted" : "live";
  return asleep ? "asleep" : "rest";
};

/** His arm and his face towards a point of the picture, the arm at its side; up and to the left,
 * where most of a screen is from its corner, with none. */
export const aimed = (at: { x: number; y: number } | null): Pose & { taps: "left" | "right" } => {
  const from = { x: FOOT.x + 30, y: FOOT.y - 400 };
  const [dx, dy] = at ? [at.x - from.x, at.y - from.y] : [-1, -0.6];
  const taps = dx < 0 ? "left" : "right";
  const out = dx < 0 ? -1 : 1;
  // Beside him and never across his face.
  const up = Math.min(58, Math.max(-20, (Math.atan2(-dy, Math.abs(dx)) * 180) / Math.PI));
  const [sin, cos] = [Math.sin((up * Math.PI) / 180), Math.cos((up * Math.PI) / 180)];
  const shoulder = SHOULDER[taps];
  const arm = { x: shoulder.x + out * (185 * cos + 5), y: shoulder.y + 20 - 185 * sin, turn: out * (90 - up) };
  const face = { turn: out * 20, nod: -14 * sin, gazeX: out, gazeY: -sin, lean: -4 + out * 4, bend: -out * 3 };
  return taps === "left"
    ? { ...face, leftX: arm.x, leftY: arm.y, leftTurn: arm.turn, gloves: { left: "point" }, taps }
    : { ...face, rightX: arm.x, rightY: arm.y, rightTurn: arm.turn, gloves: { right: "point" }, taps };
};

/** What a move goes over: what his numbers want to be without it, and the hand that taps. */
interface Under {
  want: Look;
  taps: "left" | "right";
}
const wave = (ms: number, times: number, each = 360) => (ms < times * each ? Math.sin((ms / each) * 2 * Math.PI) : 0);

/** The moves, each by the milliseconds since it began; null once it is over. */
export const MOVES = {
  /** A task begins: he makes himself ready. */
  ready: (ms: number) => (ms < 170 ? { tall: 0.86, open: 0.9 } : ms < 460 ? { tall: 1.08, y: -14, open: 1.15, browUp: 0.6 } : null),
  /** His finger, at each action. */
  tap: (ms: number, { want, taps }: Under) => {
    if (ms > 420) return null;
    const by = ms < 90 ? -46 : ms < 230 ? 96 : 0;
    const angle = ((taps === "left" ? want.leftTurn : want.rightTurn) * Math.PI) / 180;
    const [dx, dy] = [Math.sin(angle) * by, -Math.cos(angle) * by];
    const spark = ms > 150 && ms < 330 ? 1 : 0;
    return taps === "left" ? { leftX: want.leftX + dx, leftY: want.leftY + dy, spark } : { rightX: want.rightX + dx, rightY: want.rightY + dy, spark };
  },
  /** He goes on thinking: his hand taps his chin. */
  ponder: (ms: number, { want }: Under) => (ms < 620 ? { leftY: want.leftY + (Math.floor(ms / 155) % 2 ? 0 : 30) } : null),
  /** The user clicked him. */
  boop: (ms: number) => (ms < 110 ? { tall: 0.84, open: 0.1 } : ms < 260 ? { tall: 1.05 } : null),
  /** The pointer came on him: the bubbles go out of his mouth, and he waves. */
  hello: (ms: number) =>
    ms > 1500
      ? null
      : {
          ...(ms < 260 ? { wide: 20, mouth: 0.4, round: 1, smile: 0, tall: 1.04 } : {}),
          rightX: 772,
          rightY: 306,
          rightTurn: 10 + 20 * wave(ms - 200, 3),
          gloves: { right: "open" as const },
        },
  /** It is done: down, up and down again. */
  hop: (ms: number) => {
    if (ms > 760) return null;
    if (ms < 150) return { tall: 0.8, rightX: 736, rightY: 594, rightTurn: 150, gloves: { right: "fist" as const } };
    const up = Math.min(1, (ms - 150) / 420);
    // Tall as he leaves and himself at the top, where his area ends just over his head.
    return up < 1 ? { y: -68 * 4 * up * (1 - up), tall: up < 0.3 ? 1.04 : 0.97, rightY: 372 } : { tall: 0.86 };
  },
  sigh: (ms: number) => (ms < 500 ? { nod: 4, tall: 1.02, lid: 0, browUp: 0.5 } : ms < 1700 ? { tall: 0.88 } : null),
  /** Asked and not answered yet: his hand once more. */
  wave: (ms: number, { want }: Under) => (ms < 1100 ? { rightTurn: want.rightTurn + 18 * wave(ms, 3), rightY: want.rightY - 14 } : null),
  /** Persistent is on. */
  flex: (ms: number) =>
    ms < 160 ? { tall: 0.88 } : ms < 1100 ? { tall: 1.05, wide: 58, mouth: 0.7, brow: 1, browSlope: -10, rightX: 800, rightY: 352, rightTurn: -4, gloves: { right: "fist" as const } } : null,
  yawn: (ms: number) => (ms < 1900 ? { tall: 1.05, lean: -1, nod: -10, wide: 28, mouth: 0.95, round: 1, smile: 0, open: 0, brow: 1, browUp: 0.5, rightX: 772, rightY: 330, rightTurn: -8, gloves: { right: "fist" as const } } : null),
  startle: (ms: number) => (ms < 420 ? { y: ms < 180 ? -34 : 0, tall: 1.08, open: 1.24, brow: 1, browUp: 0.9, wide: 22, mouth: 0.4, round: 0.8, smile: 0 } : null),
  /** Let go of. */
  land: (ms: number) => (ms < 150 ? { tall: 0.8, open: 0.2 } : ms < 320 ? { tall: 1.05 } : null),
} satisfies Record<string, (ms: number, under: Under) => Pose | null>;
export type Move = keyof typeof MOVES;

/** One opening of the mouth, in milliseconds. */
const SYLLABLE = 165;
/** The text as beats: a sign that is a syllable by itself, up to three letters, or what stands between words. */
const beats = (text: string) => text.match(/[\p{Ideographic}\p{Script=Hiragana}\p{Script=Katakana}\p{Script=Hangul}]|[\p{L}\p{M}\p{N}]{1,3}|[^\p{L}\p{M}\p{N}]+/gu) ?? [];
const spoken = (beat: string) => /[\p{L}\p{M}\p{N}]/u.test(beat);
const msOf = (beat: string) => (spoken(beat) ? SYLLABLE : beat.trim() ? 300 : 45);
/** How long it takes him to say the text. */
export const talkMs = (text: string): number => beats(text).reduce((ms, beat) => ms + msOf(beat), 0);
/** From 0 to 1, by chance and always the same for one number. */
const chance = (seed: number) => {
  const x = Math.sin(seed * 12.9898) * 43758.5453;
  return x - Math.floor(x);
};

/** His mouth `ms` into saying `text`: open for each syllable, more for one than for another, and
 * shut between sentences. Nothing tells the page how loud the voice is; its words it has. Past
 * their end, while the voice goes on, he goes on too. */
export const talking = (text: string, ms: number): Pose => {
  let left = ms;
  const all = beats(text);
  let i = all.findIndex((beat) => (left -= msOf(beat)) < 0);
  let seed = i < 0 ? 0 : [...all[i]].reduce((sum, c) => sum * 7 + c.codePointAt(0)!, i);
  let into = i < 0 ? 0 : 1 + left / msOf(all[i]);
  if (i < 0) {
    i = Math.floor(left / SYLLABLE);
    [seed, into] = [i + 1, (left % SYLLABLE) / SYLLABLE];
  }
  const silent = all[i] !== undefined && ms < talkMs(text) ? !spoken(all[i]) : i % 9 === 8;
  if (silent) return { mouth: 0.06, wide: 38, round: 0, smile: 0.6 };
  const opens = Math.sin(Math.min(1, into * 1.25) * Math.PI);
  const rounded = chance(seed + 5) > 0.68;
  return { mouth: 0.14 + opens * (0.3 + 0.55 * chance(seed)), wide: rounded ? 24 : 40 + 16 * chance(seed + 9), round: rounded ? 0.6 : 0, smile: 0.7 };
};
