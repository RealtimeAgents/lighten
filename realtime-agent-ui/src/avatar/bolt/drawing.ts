// Bolt, the character of the app's icon, drawn from numbers: `draw(look)` puts him on the page as
// `look` says. His outline is the icon's (brand/bolt.svg); his face, his two arms, which are hoses
// that bend with the hands, and his gloves are made here in the same lines, so that every number
// between two looks is a picture too. A white rim behind all of it keeps the black lines apart from
// a dark desktop, as on a sticker.
import icon from "../../brand/bolt.svg?raw";

/** What he looks like. Lengths are in the icon's units, of which he is 680 tall; angles in degrees,
 * clockwise; y goes down. */
export interface Look {
  /** Off the place he stands at. */
  x: number;
  y: number;
  /** Turned about the tip he stands on. */
  lean: number;
  /** The same as a shear: his feet stay, his head goes. */
  bend: number;
  /** How tall he is; the taller, the thinner. */
  tall: number;
  /** His face, turned to a side and up or down. */
  turn: number;
  nod: number;
  /** Where his eyes look, from -1 to 1. */
  gazeX: number;
  gazeY: number;
  /** How far his eyes are open: 1 as in the icon, 0 shut. */
  open: number;
  /** How his shut eyes curve: 1 for ^ ^, -1 asleep. */
  smiling: number;
  /** How much of each eye its upper lid covers, and the lids' slope: over 0 sad, under 0 firm. */
  lid: number;
  slope: number;
  /** His brows: how much of them there is, how high and how sloped, as his lids. */
  brow: number;
  browUp: number;
  browSlope: number;
  /** His mouth: half its width, how far it is open, its corners up (1) or down (-1), and how round it is. */
  wide: number;
  mouth: number;
  smile: number;
  round: number;
  blush: number;
  /** Each hand, on the body as it stands in the icon, and where its fingers point: 0 up, 90 right. */
  leftX: number;
  leftY: number;
  leftTurn: number;
  rightX: number;
  rightY: number;
  rightTurn: number;
  /** The sweatband he wears while Persistent is on. */
  band: number;
  /** The short lines at the finger that taps. */
  spark: number;
}

export type Glove = "fist" | "point" | "open" | "thumb";
export interface Hands {
  left: Glove;
  right: Glove;
  /** The hand that taps. */
  taps: "left" | "right";
}

const INK = "#10131C";
const BLUE = "#2F7BFF";
const LINE = 27;
const RIM = 9;
/** His hands beside the rest of him. */
const HAND = 0.9;
/** The tip he stands on, in the icon, and where that is in the picture. */
export const TIP = { x: 367, y: 741 };
export const FOOT = { x: 500, y: 793 };
/** The picture: as tall as his area, and he stands on its lower edge. */
export const VIEW = { w: 1000, h: 800 };
/** The room he takes at rest, arms and rim included, in the picture. */
export const BOX = { x: 128, y: 100, w: 800, h: 700 };
/** Where each arm begins, on his outline, and which way it leaves. */
export const SHOULDER = { left: { x: 202, y: 350, out: -1 }, right: { x: 646, y: 408, out: 1 } } as const;
/** An arm at its ease. */
const ARM = 335;

// The gloves, fingers up and the wrist at 0, 0, of a right hand seen from its palm: thick white
// lines, drawn over the same lines in black. `folds` are thin black lines between fingers.
type Stroke = [width: number, d: string];
const PALM: Stroke = [84, "M -10 -50 H 14"];
const CUFF: Stroke = [30, "M -42 -4 H 42"];
const GLOVES: Record<Glove, { strokes: Stroke[]; folds?: string }> = {
  fist: {
    strokes: [PALM, [40, "M -34 -62 V -86"], [40, "M 2 -62 V -96"], [38, "M 37 -58 V -84"], [36, "M -36 -40 L -62 -70"]],
    folds: "M -16 -98 V -74 M 20 -98 V -74",
  },
  point: {
    strokes: [PALM, [44, "M -26 -60 V -178"], [40, "M 14 -60 V -98"], [36, "M 46 -56 V -84"], [36, "M -30 -40 L -72 -80"]],
    folds: "M -4 -100 V -72 M 32 -92 V -68",
  },
  open: {
    strokes: [PALM, [40, "M -30 -66 L -50 -148"], [42, "M 4 -66 V -168"], [38, "M 36 -62 L 60 -140"], [38, "M -30 -38 L -88 -72"]],
  },
  thumb: {
    strokes: [PALM, [40, "M -30 -62 V -88"], [40, "M 4 -62 V -96"], [38, "M 38 -58 V -84"], [44, "M -30 -44 L -118 -44"]],
    folds: "M -14 -98 V -74 M 22 -98 V -74",
  },
};

const lines = (glove: Glove, more: number, colour: string) =>
  `<g stroke="${colour}">${GLOVES[glove].strokes.map(([w, d]) => `<path stroke-width="${w + more}" d="${d}"/>`).join("")}</g>`;
const cuff = (more: number, colour: string) => `<path stroke="${colour}" stroke-width="${CUFF[0] + more}" d="${CUFF[1]}"/>`;
const gloves = (part: (glove: Glove) => string) => (Object.keys(GLOVES) as Glove[]).map((name) => `<g data-glove="${name}">${part(name)}</g>`).join("");

const inked = (glove: Glove) =>
  lines(glove, 2 * LINE - 4, INK) + lines(glove, 0, "#fff") + `<path stroke="${INK}" stroke-width="11" d="${GLOVES[glove].folds ?? "M 0 0"}"/>` + cuff(2 * LINE - 4, INK) + cuff(0, "#fff");
const rimmed = (glove: Glove) => lines(glove, 2 * LINE - 4 + 2 * RIM, "#fff") + cuff(2 * LINE - 4 + 2 * RIM, "#fff");

/** The ends of his sweatband. */
const TAILS = ["M 594 164 C 646 144 678 164 722 150 L 706 194 C 666 204 636 190 596 188 Z", "M 592 172 C 632 182 646 218 686 230 L 652 256 C 616 238 610 204 588 190 Z"];
const Z = "M -20 -22 H 20 L -20 22 H 20";
const BODY = / d="([^"]+)"/.exec(icon)![1];

/** Each picture's clip has a name of its own: a page can show him more than once. */
let pictures = 0;
const picture = (clip: string) => `
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${VIEW.w} ${VIEW.h}" preserveAspectRatio="xMidYMax meet" aria-hidden="true">
  <defs><clipPath id="${clip}"><path data-part="mouth"/></clipPath></defs>
  <ellipse data-part="shadow" fill="#0a1230" cx="${FOOT.x}" cy="${FOOT.y - 2}" rx="92" ry="9"/>
  <g fill="none" stroke-linecap="round" stroke-linejoin="round">
    <g stroke="#fff">
      <path data-part="body" stroke-width="${LINE + 2 * RIM}" d="${BODY}"/>
      <path data-part="leftArm" stroke-width="${LINE + 2 * RIM}"/>
      <path data-part="rightArm" stroke-width="${LINE + 2 * RIM}"/>
      <path data-part="tails" stroke-width="${16 + 2 * RIM}" d="${TAILS.join(" ")}"/>
      <g data-part="leftHand">${gloves(rimmed)}</g>
      <g data-part="rightHand">${gloves(rimmed)}</g>
    </g>
    <g data-part="tails" fill="${BLUE}" stroke="${INK}" stroke-width="16">
      ${TAILS.map((d) => `<path d="${d}"/>`).join("")}
    </g>
    <g data-part="body">
      <path fill="#fff" stroke="${INK}" stroke-width="${LINE}" d="${BODY}"/>
      <g data-part="band" stroke="${INK}" stroke-width="15">
        <path fill="${BLUE}" d="M 279 142 C 380 164 500 164 596 146 L 583 194 C 490 212 370 212 260 192 Z"/>
      </g>
      <g data-part="cheeks" fill="#FFB3C1"><ellipse data-part="leftCheek" cx="-136" cy="74"/><ellipse data-part="rightCheek" cx="136" cy="74"/></g>
      <g data-part="face">
        <g data-part="leftEye"><path fill="${INK}" stroke="${INK}"/><ellipse fill="#fff"/></g>
        <g data-part="rightEye"><path fill="${INK}" stroke="${INK}"/><ellipse fill="#fff"/></g>
        <path data-part="leftBrow" stroke="${INK}"/><path data-part="rightBrow" stroke="${INK}"/>
        <path data-part="mouth" fill="${INK}" stroke="${INK}" stroke-width="24"/>
        <g clip-path="url(#${clip})"><ellipse data-part="tongue" fill="#FF7C93"/></g>
      </g>
    </g>
    <g stroke="${INK}" stroke-width="${LINE}"><path data-part="leftArm"/><path data-part="rightArm"/></g>
    <g data-part="leftHand">${gloves(inked)}</g>
    <g data-part="rightHand">${gloves(inked)}</g>
    <g data-part="spark"><path stroke="#fff" stroke-width="30"/><path stroke="${BLUE}" stroke-width="16"/></g>
    ${`<g data-part="z" opacity="0"><path stroke="#fff" stroke-width="32" d="${Z}"/><path stroke="${INK}" stroke-width="15" d="${Z}"/></g>`.repeat(2)}
  </g>
</svg>`;

const turned = (degrees: number) => ({ sin: Math.sin((degrees * Math.PI) / 180), cos: Math.cos((degrees * Math.PI) / 180) });
const n = (value: number) => Math.round(value * 10) / 10;

/** How his body stands with `look`: as a transform, and where a point of the icon is then. */
export const placed = (look: Look) => {
  const { sin, cos } = turned(look.lean);
  const wide = 1 / Math.sqrt(look.tall);
  const shear = Math.tan((-look.bend * Math.PI) / 180);
  // The tip to 0, taller, bent, turned, and to its place.
  const a = cos * wide;
  const b = sin * wide;
  const c = (cos * shear - sin) * look.tall;
  const d = (sin * shear + cos) * look.tall;
  const e = FOOT.x + look.x;
  const f = FOOT.y + look.y;
  return {
    matrix: `matrix(${a.toFixed(4)} ${b.toFixed(4)} ${c.toFixed(4)} ${d.toFixed(4)} ${n(e - a * TIP.x - c * TIP.y)} ${n(f - b * TIP.x - d * TIP.y)})`,
    at: (x: number, y: number) => ({ x: e + a * (x - TIP.x) + c * (y - TIP.y), y: f + b * (x - TIP.x) + d * (y - TIP.y) }),
  };
};
type Placed = ReturnType<typeof placed>;

/** An arm from its shoulder to the wrist, as a hose of one length: the nearer the hand, the wider it bows. */
const hose = (body: Placed, side: "left" | "right", hand: { x: number; y: number }, pointing: number) => {
  const { x, y, out } = SHOULDER[side];
  const from = body.at(x, y);
  const far = Math.hypot(hand.x - from.x, hand.y - from.y);
  const { sin, cos } = turned(pointing);
  // A hand that points away from him has the arm stretched behind it.
  const along = Math.max(0, ((hand.x - from.x) * sin - (hand.y - from.y) * cos) / (far + 1));
  // One that comes back over him goes round him.
  const round = 1 + 0.012 * Math.min(100, Math.max(0, -out * (hand.x - from.x)));
  const loose = (0.36 * far + 0.5 * Math.max(0, ARM - far) * (1 - 0.75 * along * along)) * round;
  // It leaves him outward; to a hand that is held up beside the shoulder downward, or its elbow
  // would be a corner.
  const beside = Math.max(0, cos) * Math.max(0, 1 - Math.abs(from.y - hand.y) / 110);
  const beyond = body.at(x + out * (104 - 74 * beside), y + 34 + 90 * beside);
  const p = [
    from.x + ((beyond.x - from.x) / 100) * loose,
    from.y + ((beyond.y - from.y) / 100) * loose,
    hand.x - sin * loose,
    hand.y + cos * loose,
    hand.x,
    hand.y,
  ].map(n);
  return `M ${n(from.x)} ${n(from.y)} C ${p.join(" ")}`;
};

/** An eye: the ellipse under its lid's edge, or a line once it is as good as shut. */
const eye = (look: Look, side: -1 | 1) => {
  const { open, smiling } = look;
  if (open < 0.16) return { d: `M -34 ${n(16 * smiling)} Q 0 ${n(-44 * smiling)} 34 ${n(16 * smiling)}`, width: 21, filled: false };
  const [rx, ry] = [33, 52 * open];
  // The lid's edge as a chord of the eye taken as a circle: `h` over its middle, sloped.
  const h = 1 - 2 * Math.min(0.9, Math.max(0, look.lid));
  const tilt = ((side * look.slope * Math.PI) / 180) * Math.min(1, look.lid * 4);
  const half = Math.acos(Math.min(1, Math.max(-1, h)));
  if (half < 0.02) return { d: `M ${-rx} 0 A ${rx} ${n(ry)} 0 1 0 ${rx} 0 A ${rx} ${n(ry)} 0 1 0 ${-rx} 0 Z`, width: 6, filled: true };
  const up = -Math.PI / 2 + tilt;
  const at = (angle: number) => `${n(rx * Math.cos(angle))} ${n(ry * Math.sin(angle))}`;
  return { d: `M ${at(up + half)} A ${rx} ${n(ry)} 0 ${half < Math.PI / 2 ? 1 : 0} 1 ${at(up - half)} Z`, width: 6, filled: true };
};

/** The mouth: its upper lip and its lower one between its corners. */
const mouthOf = ({ wide, mouth, smile, round }: Look) => {
  const shut = 1 - Math.min(1, mouth * 2.4);
  const corner = 92 - 9 * smile * shut;
  const upper = 24 * smile * shut - 26 * round;
  const lower = Math.max(upper, 24 * smile * shut + 74 * mouth + 6 * round);
  const w = n(wide);
  const reach = n(wide * (0.86 + 0.14 * round));
  const c = (depth: number) => n(corner + (depth * 4) / 3);
  return {
    d: `M ${-w} ${n(corner)} C ${-reach} ${c(upper)} ${reach} ${c(upper)} ${w} ${n(corner)} C ${reach} ${c(lower)} ${-reach} ${c(lower)} ${-w} ${n(corner)} Z`,
    bottom: corner + lower,
    deep: lower - upper,
  };
};

/** Puts his picture into `box` and gives the function that draws a look of his. */
export const drawing = (box: HTMLElement) => {
  box.insertAdjacentHTML("beforeend", picture(`bolt-mouth-${++pictures}`));
  const svg = box.lastElementChild as SVGSVGElement;
  const parts = new Map<string, SVGElement[]>();
  for (const part of svg.querySelectorAll<SVGElement>("[data-part]")) parts.set(part.dataset.part!, [...(parts.get(part.dataset.part!) ?? []), part]);
  // What an attribute was last: one that stays is not written, and the page does not draw for it.
  const last = new Map<Element, Record<string, string>>();
  const set = (element: Element, name: string, value: string | number) => {
    const was = last.get(element) ?? {};
    if (was[name] === String(value)) return;
    was[name] = String(value);
    last.set(element, was);
    element.setAttribute(name, was[name]);
  };
  const each = (part: string, name: string, value: string | number) => parts.get(part)!.forEach((element) => set(element, name, value));

  const draw = (look: Look, hands: Hands, at: { left: { x: number; y: number }; right: { x: number; y: number } }) => {
    const body = placed(look);
    each("body", "transform", body.matrix);
    // Smaller and fainter, the higher he is.
    const high = Math.min(1, Math.max(0, -look.y / 260));
    each("shadow", "opacity", n(0.22 - 0.14 * high + 0.001));
    each("shadow", "transform", `translate(${n((FOOT.x + look.x) * high)} 0) scale(${(1 - high).toFixed(3)} 1)`);

    // The face slides over him as he turns his head, his eyes a little further, his cheeks less.
    const faceX = 410 + look.turn;
    const faceY = 348 + look.nod;
    each("face", "transform", `translate(${n(faceX)} ${n(faceY)})`);
    each("cheeks", "transform", `translate(${n(410 + look.turn * 0.6)} ${n(348 + look.nod * 0.8)})`);
    for (const part of ["leftCheek", "rightCheek"]) {
      each(part, "rx", n(30 + 7 * look.blush));
      each(part, "ry", n(20 + 6 * look.blush));
    }
    each("cheeks", "fill", look.blush > 0.5 ? "#FF9DB1" : "#FFB3C1");
    for (const side of [-1, 1] as const) {
      const name = side < 0 ? "left" : "right";
      const [ball, glint] = parts.get(`${name}Eye`)![0].children;
      const { d, width, filled } = eye(look, side);
      each(`${name}Eye`, "transform", `translate(${n(side * 76 + look.gazeX * 13)} ${n(look.gazeY * 12)})`);
      set(ball, "d", d);
      set(ball, "stroke-width", width);
      set(ball, "fill-opacity", filled ? 1 : 0);
      const glinting = filled ? Math.min(1, look.open) * (1 - Math.min(1, Math.max(0, look.lid - 0.12) * 2.6)) : 0;
      set(glint, "rx", n(13 * glinting));
      set(glint, "ry", n(18 * glinting));
      set(glint, "cx", n(8 + look.gazeX * 11));
      set(glint, "cy", n((-18 + look.gazeY * 14) * Math.min(1, look.open)));
      const long = 34 * look.brow;
      const y = -84 - 34 * look.browUp;
      const drop = side * look.browSlope * 0.6;
      each(`${name}Brow`, "stroke-width", n(20 * Math.min(1, look.brow)));
      each(`${name}Brow`, "d", `M ${n(side * 76 - long)} ${n(y - drop)} Q ${n(side * 76)} ${n(y - 14 * look.brow)} ${n(side * 76 + long)} ${n(y + drop)}`);
    }
    const { d, bottom, deep } = mouthOf(look);
    each("mouth", "d", d);
    const tongue = Math.max(0, Math.min(1, (deep - 26) / 40));
    each("tongue", "cy", n(bottom + 6));
    each("tongue", "rx", n(look.wide * 0.74 * tongue));
    each("tongue", "ry", n(deep * 0.44 * tongue));

    for (const side of ["left", "right"] as const) {
      const hand = at[side];
      const pointing = side === "left" ? look.leftTurn : look.rightTurn;
      each(`${side}Arm`, "d", hose(body, side, hand, pointing));
      each(`${side}Hand`, "transform", `translate(${n(hand.x)} ${n(hand.y)}) rotate(${n(pointing)}) scale(${side === "left" ? -HAND : HAND} ${HAND})`);
      for (const layer of parts.get(`${side}Hand`)!)
        for (const glove of layer.children) set(glove, "display", (glove as SVGElement).dataset.glove === hands[side] ? "inline" : "none");
    }
    each("band", "opacity", n(look.band));
    each("tails", "opacity", n(look.band));
    each("tails", "transform", body.matrix);
    // Three short lines around the finger that taps.
    const { x, y } = at[hands.taps];
    const pointing = hands.taps === "left" ? look.leftTurn : look.rightTurn;
    const from = 46 + 14 * look.spark;
    const to = from + 40 * look.spark;
    const rays = look.spark < 0.05 ? "M 0 0" : [-46, 0, 46]
      .map(turned)
      .map(({ sin, cos }) => `M ${n(from * sin)} ${n(-150 - from * cos)} L ${n(to * sin)} ${n(-150 - to * cos)}`)
      .join(" ");
    each("spark", "transform", `translate(${n(x)} ${n(y)}) rotate(${n(pointing)}) translate(${hands.taps === "left" ? 24 : -24} 0)`);
    each("spark", "opacity", look.spark < 0.05 ? 0 : 1);
    for (const line of parts.get("spark")![0].children) set(line, "d", rays);
  };

  /** The two Zs that go up from him in one breath, `phase` from 0 to 1; none with null. */
  const doze = (phase: number | null) =>
    parts.get("z")!.forEach((z, i) => {
      const up = phase === null ? 1 : Math.min(1, Math.max(0, phase * 1.5 - i / 2));
      set(z, "opacity", n(Math.min(1, up * 6, (1 - up) * 3)));
      if (phase !== null) set(z, "transform", `translate(${n(796 + 60 * up + 12 * Math.sin(up * 9))} ${n(196 - 170 * up)}) scale(${(0.55 + 0.75 * up).toFixed(2)})`);
    });
  return { svg, draw, doze };
};
