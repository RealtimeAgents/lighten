// Live mode on the avatar: the mark she wears while it is on, with its state, and both sides' words
// in her balloon (docs/code/bridge.md, "The avatar": `avatar.live` and `avatar.live.words`). Plain functions,
// so the page and its tests read them the same way.
import { dollars, t } from "../i18n";

/** Live's state, as the core says it. */
export type LiveState = "off" | "connecting" | "listening" | "speaking" | "acting" | "error";

/** `avatar.live`: what her mark shows. */
export interface LiveMark {
  state: LiveState;
  /** Why Live stopped by itself, with `error`. */
  reason: string | null;
  /** This computer hears the user speaking now. */
  hearing: boolean;
  /** The user muted the microphone: Live is on and hears nothing. */
  muted: boolean;
  /** What Live has cost since it was turned on; null until the model reports it. */
  cost_usd: number | null;
}

export const OFF: LiveMark = { state: "off", reason: null, hearing: false, muted: false, cost_usd: null };

/** Whether Live is on: the microphone is open, unless it is muted, and the screen is sent. */
export const isOn = (mark: LiveMark): boolean => mark.state !== "off" && mark.state !== "error";

/** The state in words, as her mark writes it: muted, each says so (`LiveMark.words` of the app). */
export const markWords = (mark: LiveMark): string => {
  if (mark.state === "listening") return t(mark.muted ? "avatar.muted" : mark.hearing ? "avatar.hearing" : "avatar.listening");
  const state = t(`avatar.${mark.state}`);
  return isOn(mark) && mark.muted ? t("avatar.state_muted", { state }) : state;
};

/** What her Talk bubble is: Talk, or while Live is on what a press of it does to Live's microphone. */
export const talkFace = (mark: LiveMark): { label: "talk" | "mute" | "unmute"; icon: "talk" | "muted" } =>
  !isOn(mark) ? { label: "talk", icon: "talk" } : mark.muted ? { label: "unmute", icon: "muted" } : { label: "mute", icon: "talk" };

/** "$0.13"; nothing while no cost is known. */
export const costWords = (usd: number | null): string => (usd == null ? "" : dollars(usd));

/** One side's words so far in one utterance. */
export interface Utterance {
  id: string;
  text: string;
}

/** The utterance after another piece: the piece appended when it has the same id, else a new one. */
export const withPiece = (said: Utterance | null, piece: Utterance): Utterance =>
  said && said.id === piece.id ? { id: said.id, text: said.text + piece.text } : { id: piece.id, text: piece.text };

/** The most characters of an utterance her balloon shows. */
export const LIVE_CHARS = 160;

/** The text, or the end of one longer than `most`: from the start of a word when one is near, behind an ellipsis. */
export const tailOf = (text: string, most: number): string => {
  const whole = text.trim();
  if (whole.length <= most) return whole;
  const cut = whole.slice(whole.length - (most - 1));
  const space = cut.indexOf(" ");
  // A space not too far in; a text without spaces is cut where it is.
  return `…${space >= 0 && space < most * 0.4 ? cut.slice(space + 1) : cut}`;
};

/** `avatar.live.action`: what became of one command of Live's. */
export interface LiveAction {
  /** The command as the model wrote it: `(Send) click 494 213`. */
  line: string;
  /** `applied` when it ran. */
  status: string;
  /** The gate's reason by its name, when the gate did not run it. */
  reason: string | null;
  /** Why the core refused it before the gate, in words for the user; when it ran, that the screen does not show that it worked. */
  detail: string | null;
}
