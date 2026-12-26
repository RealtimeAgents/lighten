// The talk key's sign on her Talk bubble: what the app says of the talk key (`avatar.listening`),
// the line beside the bubble for it, and how tall each of the bubble's bars stands for how loud
// the microphone is (`avatar.level`). Plain values, so the page and its tests read them the same
// way. When a press of Talk is a tap or a hold is the app's to say: it gets each press and each
// release, of her bubble and of the hot key alike.

import { t } from "../i18n";

/** What the app says of the talk key: off, listening (with Talk held or not), or writing down. */
export interface Talk {
  state: "off" | "listening" | "writing";
  /** Talk is held, and letting go of it sends what was said. */
  held: boolean;
}

export const SILENT: Talk = { state: "off", held: false };

/** The line beside her Talk bubble; null while the talk key is off. */
export const signOf = (talk: Talk): string | null =>
  talk.state === "listening" ? t(talk.held ? "avatar.release" : "avatar.click_again") : talk.state === "writing" ? t("avatar.writing") : null;

/** The bars, by how much of the sound's height each takes: the middle one all of it. */
export const BARS = [0.5, 0.8, 1, 0.7, 0.45];
/** A bar in silence, in points. */
const LOW = 4;
/** The tallest bar at full scale. */
const TALL = 24;

/** How tall bar `i` stands, in points, for a level from 0 (silence) to 1 (full scale). */
export const barOf = (level: number, i: number): number => LOW + Math.min(1, Math.max(0, level)) * BARS[i] * (TALL - LOW);
