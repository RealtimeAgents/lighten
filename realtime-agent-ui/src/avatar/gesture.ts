// What a press on the avatar means, from the pointer's events on her page: a click opens the task
// box, holding still is the talk key, moving with the button down drags her, a right click (or a
// control-click, as on the Mac) opens the menu. A plain function of the events, so the page and its
// tests read them the same way.

/** Held still this long, a press is the talk key. */
export const HOLD_MS = 350;
/** Moved this far with the button down, a press is a drag. */
export const DRAG_PX = 4;

export type Gesture = "open" | "menu" | "talk" | "talk_end" | "drag";

export type PointerEvent =
  | { kind: "down"; button: number; ctrl?: boolean; x: number; y: number; at: number }
  | { kind: "move"; x: number; y: number }
  /** Time passed with nothing else: a hold is told by it. */
  | { kind: "tick"; at: number }
  | { kind: "up"; at: number };

/** The press under way, if any. */
export interface Press {
  down: { x: number; y: number; at: number } | null;
  talking: boolean;
  dragging: boolean;
}

export const idle: Press = { down: null, talking: false, dragging: false };

/** The press after one event, and what the event made of it. */
export const press = (state: Press, event: PointerEvent): { state: Press; gestures: Gesture[] } => {
  switch (event.kind) {
    case "down":
      if (event.button === 2 || event.ctrl) return { state: idle, gestures: ["menu"] };
      if (event.button !== 0) return { state, gestures: [] };
      return { state: { down: { x: event.x, y: event.y, at: event.at }, talking: false, dragging: false }, gestures: [] };
    case "move": {
      const { down } = state;
      if (!down || state.talking || state.dragging || Math.hypot(event.x - down.x, event.y - down.y) <= DRAG_PX) return { state, gestures: [] };
      return { state: { ...state, dragging: true }, gestures: ["drag"] };
    }
    case "tick":
      if (!state.down || state.talking || state.dragging || event.at - state.down.at < HOLD_MS) return { state, gestures: [] };
      return { state: { ...state, talking: true }, gestures: ["talk"] };
    case "up":
      if (!state.down) return { state, gestures: [] };
      return { state: idle, gestures: state.talking ? ["talk_end"] : state.dragging ? [] : ["open"] };
  }
};
