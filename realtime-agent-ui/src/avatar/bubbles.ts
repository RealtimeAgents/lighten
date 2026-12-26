// The bubbles beside the figure: her menu, of the items the user chose (Settings, Appearance). They are a
// layer of their own beside whatever figure stands there, the whale-girl, another model or Bolt, placed from
// its drawn bounds: a column at its side, which she blows out of her mouth. Plain functions, so the page and
// its tests place them the same way. Boxes and points are in the figure's own area: its top-left corner is 0,
// 0, it is as wide as her panel without her bubbles, y grows downward. A bubble beside a figure that fills
// its area is outside it: x under 0 at the left, and over her head y under 0; the app makes her panel larger
// by the room they need (`roomOf`).

export interface Box {
  x: number;
  y: number;
  w: number;
  h: number;
}

export type Item =
  | { name: "type" | "talk" | "menu" | "stop" | "settings" | "history" | "card" | "live" | "persistent" }
  | { name: "task"; label: string; task: string };

export interface Point {
  x: number;
  y: number;
}

/** The side of the figure the column stands at. */
export type Side = "left" | "right";

/** A bubble's width and height, in points. */
export const BUBBLE = 42;
/** The most bubbles shown: a column about as tall as she is. */
export const MOST = 4;

/** Where a figure's face is, taken from its bounds alone: the middle of its upper half. */
export const faceOf = (figure: Box): Box => ({
  x: figure.x + figure.w * 0.3,
  y: figure.y + figure.h * 0.12,
  w: figure.w * 0.4,
  h: figure.h * 0.48,
});

/** Where her mouth is: low in the middle of her face. The bubbles come out of it. */
export const mouthOf = (figure: Box): Point => {
  const face = faceOf(figure);
  return { x: face.x + face.w / 2, y: face.y + face.h * 0.8 };
};

/** The items to show of those chosen: Stop only while a task is under way, four at most. While the
 * talk key is on (`talking`), Talk is among them, first when the user chose none: its sign needs
 * a bubble. */
export const itemsShown = (items: Item[], underWay: boolean, talking = false): Item[] =>
  (talking && !items.some((item) => item.name === "talk") ? [{ name: "talk" } as Item, ...items] : items)
    .filter((item) => item.name !== "stop" || underWay)
    .slice(0, MOST);

/** Between one bubble and the next under it. */
const BETWEEN = 8;
/** The radius of the arc the column stands on: a slight one. */
const ARC = 240;
/** Between the figure's bounds and the bubble nearest to them. */
const NEAR = 6;
/** Around a bubble, for its shadow and its growing under the pointer. */
const AROUND = 8;
/** Around a bubble's circle, where the app still takes a click for it: it bobs 3 points and grows
 * by a tenth under the pointer, and what is drawn of it must not be outside (a click there, on
 * a bubble that stands outside her own area, would go to the app under her). */
export const RIM = 6;

/** Where the app takes a click for the bubble at `place`: x, y, width, height and the corners'
 * radius of its circle with the rim, as `avatar.balloon` gives a spot. */
export const spotOf = (place: Point): number[] => [
  place.x - BUBBLE / 2 - RIM,
  place.y - BUBBLE / 2 - RIM,
  BUBBLE + 2 * RIM,
  BUBBLE + 2 * RIM,
  BUBBLE / 2 + RIM,
];

/** Beside a bubble, away from her: the room for its caption, the label and the hot key and, under
 * them, what it does. */
export const CAPTION = 196;
/** The same for the talk key's sign beside her Talk bubble, a line longer than a caption. */
export const SIGN = 236;

/** The centres of `n` bubbles in a column at the `side` of `figure`, top to bottom, evenly apart on
 * an arc around her: the ends are nearest to her. */
export const column = (n: number, figure: Box, side: Side = "left"): Point[] => {
  const out = side === "left" ? -1 : 1;
  const step = (BUBBLE + BETWEEN) / ARC;
  const end = ((n - 1) / 2) * step;
  const line = (side === "left" ? figure.x : figure.x + figure.w) + out * (NEAR + BUBBLE / 2);
  // Centred on her mouth's height; the lowest never under her feet, so a tall column grows upward.
  const middle = Math.min(mouthOf(figure).y, figure.y + figure.h - BUBBLE / 2 - ARC * Math.sin(end));
  return Array.from({ length: n }, (_, i) => {
    const angle = i * step - end;
    return { x: line + out * ARC * (Math.cos(angle) - Math.cos(end)), y: middle + ARC * Math.sin(angle) };
  });
};

/** The room the bubbles at `places` need outside her area, `width` wide: `over` its top edge, and
 * `beside` it at their `side`, with `caption` points beside a bubble for what is written there.
 * 0 where her area holds them. */
export const roomOf = (places: Point[], width: number, side: Side, caption = CAPTION): { over: number; beside: number } => {
  const reach = BUBBLE / 2 + caption + AROUND;
  const beside = side === "left" ? reach - Math.min(...places.map((p) => p.x)) : Math.max(...places.map((p) => p.x)) + reach - width;
  const over = BUBBLE / 2 + AROUND - Math.min(...places.map((p) => p.y));
  return { over: Math.max(0, Math.ceil(over)), beside: Math.max(0, Math.ceil(beside)) };
};
