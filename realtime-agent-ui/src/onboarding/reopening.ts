// Screen Recording is on, or the microphone that was refused before, and the app sees it only once it has
// opened again. macOS asks for that in a window of its own, "Quit & Reopen" or "Later", and whoever presses
// the first needs nothing of us: were the app to open again under that window, it would do so twice. So the
// app does it by itself only when macOS's window was answered with "Later", which shows in the user being
// back at the setup, or when nothing has come of it for a while; and never where something would be lost by it.

/** So long it is left to macOS's own window. */
export const LEFT_TO_MACOS_MS = 10_000;
/** Back at the setup, the user reads that it opens again before it does. */
export const AFTER_LATER_MS = 2500;
/** Still here so long after it was to open again: it did not. */
export const GONE_BY_MS = 8000;

/** What is known, in milliseconds of one clock. */
export interface IsOn {
  /** Seen to be on. */
  since: number;
  /** The user came back to the setup since then; null: not yet. */
  back: number | null;
  /** The app was told to open again; null: not yet. */
  told: number | null;
}

/** What to do at `now`: wait; open the app again; or give the user the button for it. `loses`: something would go
 * with the app, a question of the system's that is up, or a task. */
export const reopening = ({ since, back, told }: IsOn, now: number, loses: boolean): "wait" | "reopen" | "button" => {
  if (told !== null) return now - told < GONE_BY_MS ? "wait" : "button";
  const due = Math.min(since + LEFT_TO_MACOS_MS, back === null ? Infinity : back + AFTER_LATER_MS);
  if (now < due) return "wait";
  return loses ? "button" : "reopen";
};
