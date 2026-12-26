// The avatar's mood: what the task is doing now, worked out from the core's steps of the latest
// task (ra_core::Progress, one per `avatar.progress` event, docs/code/bridge.md) and whether the talk key is
// held; and the face each mood wears.
import type { Step } from "../card/model";

/** What the task is doing, as the avatar shows it. */
export type Mood = "listening" | "thinking" | "acting" | "waiting" | "stopped" | "done" | "failed";

/**
 * Each mood's face: one of the model's expressions, by its name, and one of its motion groups,
 * played once as the mood begins; null for none; and whether something of it stands over her head,
 * out of her area. The names are the bundled whale-girl's: a model
 * the user chose that has none of them keeps its plain face and its idle motion.
 */
export const FACES: Record<Mood, { expression: string | null; motion: string | null; over?: true }> = {
  // "!": she hears you.
  listening: { expression: "感叹号", motion: null, over: true },
  // A drop of sweat: working it out.
  thinking: { expression: "流汗", motion: null },
  acting: { expression: "星星眼", motion: null },
  // "?": she asked, and waits for your answer.
  waiting: { expression: "问号", motion: null, over: true },
  // The user took over, or it was stopped: the task is over, and she looks blank.
  stopped: { expression: "呆呆眼", motion: null },
  // Happy, and a selfie (自拍) with it: the work is over.
  done: { expression: "开心兴奋", motion: "selfie" },
  // Dizzy, from a bonk on the head (挨打了).
  failed: { expression: "晕晕", motion: "aidale", over: true },
};

/** How long a figure makes the face of a task that is over, in milliseconds, before it turns to something else. */
export const LASTS = { done: 4200, failed: 15_000, stopped: 2600 };
export const isEnd = (mood: Mood | null): mood is keyof typeof LASTS => mood !== null && mood in LASTS;

/** Her face while the pointer is on her and she takes clicks: a blush. */
export const HOVER_EXPRESSION = "脸红";

/** The move as a task begins: the whale spouts (喷水), and the blue cursor comes out of her. */
export const START_MOTION = "splash";

/** The mood of the task whose steps these are; null before a task. */
export const moodOf = (steps: Step[], listening: boolean): Mood | null => {
  if (listening) return "listening";
  const last = steps[steps.length - 1];
  if (!last) return null;
  switch (last.phase) {
    case "done":
      return "done";
    case "failed":
      return "failed";
    case "stopped":
      return "stopped";
    case "asking":
    case "paused":
      return "waiting";
    case "running":
      break;
  }
  // Actions from their step until the screen is at rest after them, or until a result that says
  // they did not run; questions from when they are shown until they end.
  const acting = new Set<string>();
  const asked = new Set<string>();
  // Something asked in words, while the rest of the task goes on, until the user says something.
  let open = false;
  for (const s of steps) {
    const id = s.action_id as string;
    if (s.step === "ask") open = true;
    else if (s.step === "start" || (s.step === "user" && s.phase !== "paused")) open = false;
    else if (s.step === "action") acting.add(id);
    else if (s.step === "result" && s.status !== "applied") acting.delete(id);
    else if (s.step === "settled") acting.delete(id);
    else if (s.step === "confirm") {
      if (s.state === "shown") asked.add(id);
      else asked.delete(id);
    }
  }
  if (asked.size || open) return "waiting";
  return acting.size ? "acting" : "thinking";
};
