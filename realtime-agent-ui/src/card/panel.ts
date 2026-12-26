// What the panel under the avatar shows besides a task, as the app says it (docs/code/bridge.md, "The
// progress card"): words of the app's or the core's own that no step carries, on its line for a
// while; the talk key's sign; the client that acts through MCP; Live's state while she is not
// there to wear its mark; and the question before an action, with the time left. Plain values
// and functions, so the page and its tests read them the same way.
import { t } from "../i18n";
import type { Standing } from "../standing";
import type { About } from "./asks";
import type { Task } from "./model";

/** What the app says of the talk key: off, listening (with Talk held or not), or writing down. */
export interface Talk {
  state: "off" | "listening" | "writing";
  /** Talk is held, and letting go of it sends what was said. */
  held: boolean;
}

/** `card.question`: the question before an action, as the app sends it. */
export interface Question {
  text: string;
  /** The same as facts, when the app asks by a rule of its own; a model's question has its text alone. */
  about: About | null;
  timeout_ms: number;
  /** The keys that answer it from anywhere, as the menus write them. */
  allow_key: string;
  deny_key: string;
  /** Where the work it is about would be done, which the user may change first. */
  folder: string | null;
}

/** The question on the panel, with when its time is up on the page's clock. The app keeps the
 * time and ends the question; the page only shows what is left. */
export interface Asked {
  text: string;
  about: About | null;
  allowKey: string;
  denyKey: string;
  folder: string | null;
  timeoutMs: number;
  untilMs: number;
}

/** What the app says that goes on the panel's line. */
export interface Panel {
  /** Words of the app's or the core's own, for a while; null when none. */
  notice: string | null;
  talk: Talk;
  /** The MCP client that holds the right to act, by its name; null when none does. */
  driver: string | null;
  /** Live's state in words, while Live is on and she is not on the screen to wear its mark. */
  live: string | null;
}

/** What stands on the line in place of the card's own words. */
export interface Over {
  kind: "listening" | "notice" | "driver" | "live";
  text: string;
}

/** The talk key's sign in words; null while it is off. */
export const listeningWords = (talk: Talk): string | null =>
  talk.state === "listening"
    ? t(talk.held ? "card.listening_held" : "card.listening")
    : talk.state === "writing"
      ? t("card.writing")
      : null;

/** What stands on the panel's line over the card's own words, if anything: the talk key's sign
 * while it listens or writes down; else a notice; else, on the idle line (`resting`) only, the
 * client that acts or Live's state. A task's line stays the task's under those two. */
export const overLine = (panel: Panel, resting: boolean): Over | null => {
  const listening = listeningWords(panel.talk);
  if (listening) return { kind: "listening", text: listening };
  if (panel.notice) return { kind: "notice", text: panel.notice };
  if (!resting) return null;
  if (panel.driver) return { kind: "driver", text: t("card.works", { name: panel.driver }) };
  if (panel.live) return { kind: "live", text: t("card.live", { words: panel.live }) };
  return null;
};

/** What stands under the line of a task under way, as the core says it: that the task is a
 * persistent one, and who works on it with its model, which may be Live's after Live was turned
 * off. Null when there is neither to say. */
export const workWords = (task: Task, standing: Standing | null): { persistent: boolean; who: string | null } | null => {
  const now = standing?.task;
  if (!now || now.id !== task.id || task.end) return null;
  // The model by its maker's name for it. A team that thinks has no model of its own: it is named by its
  // title.
  const name = now.agent === null ? null : (now.title ?? now.model);
  const who = name && now.model !== null ? t("card.works", { name }) : name;
  return standing.persistent.on || who ? { persistent: standing.persistent.on, who } : null;
};

/** How long a notice stays: long enough to read, never long. */
export const noticeMs = (text: string): number => Math.min(12_000, Math.max(3000, 2500 + text.length * 60));

/** The time a paused task still waits for the user, "4:56". */
export const timeLeft = (ms: number): string => {
  const s = Math.max(0, Math.ceil(ms / 1000));
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
};

/** The whole seconds a question has left at `nowMs` on the page's clock. */
export const secondsLeft = (asked: Asked, nowMs: number): number => Math.max(0, Math.ceil((asked.untilMs - nowMs) / 1000));
