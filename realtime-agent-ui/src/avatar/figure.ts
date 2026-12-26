// What stands as the avatar: the seam between the page, which has the bubbles, the balloon, the menu
// and the gestures (main.ts), and a figure, which only shows how things are. Bolt is one (bolt/),
// a Live2D model another (live2d.ts); a user's own is a `figure.js`, which runs apart from the page
// and is told the same (own.ts; docs/code/bridge.md, "A figure of one's own").
import type { Box, Point } from "./bubbles";
import type { LiveMark } from "./live";
import type { Mood } from "./mood";
import type { Talk } from "./talk";

/** How things are now. A figure is told all of it whenever any of it changes. */
export interface Now {
  /** What the task does, `listening` while the user speaks to it; null before the first task. */
  mood: Mood | null;
  /** The mood is `waiting` because the task is paused, not because it asked something. */
  paused: boolean;
  talk: Talk["state"];
  live: LiveMark;
  /** Persistent is on. */
  persistent: boolean;
  /** The pointer is on the figure or on one of its bubbles. */
  noticed: boolean;
  /** The user is moving it. */
  held: boolean;
}

/** What happens at one moment and is over. A figure takes those it has something for. */
export type Moment =
  /** A task begins. */
  | { kind: "begin" }
  /** An action is done: there, as `look` has it, or where the pointer is with null. */
  | { kind: "act"; at: Point | null }
  /** The user, who holds it, moved it by so much. */
  | { kind: "moved"; x: number; y: number }
  /** The user clicked the figure. */
  | { kind: "click" }
  /** How loud the microphone is while the talk key listens, from 0 to 1. */
  | { kind: "loud"; level: number }
  /** A piece of what Live's model says, as text. */
  | { kind: "words"; text: string };

export interface Figure {
  /** The box it takes at rest, in its area, y down: the bubbles stand beside it. */
  bounds(): Box;
  /** The room over its area that it takes as it is now, in points: for a sign over its head. None without it. */
  over?(): number;
  show(now: Now): void;
  /** Where the pointer is, in points from the area's top-left corner, wherever it is. */
  look(x: number, y: number): void;
  moment?(moment: Moment): void;
}

/** What a figure gets to begin with. */
export interface Place {
  /** Its area, as wide as the panel and as tall as the user chose: it stands on the lower edge. */
  box: HTMLElement;
  /** The address of its first file in the folder the app serves for it; of the folder, for a user's own. */
  url: string;
  /** The expressions the app found in that folder (`avatar.ready`). */
  expressions: { name: string; file: string }[];
  /** Called with the face it puts on, or the move it makes: the page says it for the self-test. */
  tell(what: { expression?: string; motion?: string }): void;
}

export type Load = (place: Place) => Promise<Figure>;
