// How things stand in the session, as the core says it (`standing`) at its start and each time it
// changes: the task under way with who works on it, and the two switches, Live and Persistent. The
// app hands it to the avatar, the card and Settings as it came (docs/code/bridge.md, "How things stand").

export interface Standing {
  /** Null when no task is under way. */
  task: StandingTask | null;
  live: Switched;
  persistent: Switched;
  /** No task is under way and none is being said; Live may be on. */
  idle: boolean;
}

export interface StandingTask {
  id: number;
  /** An operation is a small thing at once, of Live's or another program's, and no task of its own. */
  what: "goal" | "operation";
  phase: "running" | "asking" | "paused";
  /** The number of the pause it stands in. */
  pause: number | null;
  /** Who may act now, and its model; null when nobody works. A team that says the next step itself
   * has no model but its title. */
  agent: string | null;
  model: string | null;
  title?: string | null;
  rounds: number;
}

export interface Switched {
  on: boolean;
  /** One sentence on why it cannot be turned on now; null when it can. */
  why_not: string | null;
}
