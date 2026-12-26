// The blue cursor (cursor.html), in a clear panel over the whole display the agent works on. The
// app says where the panel and the avatar are with `cursor.place`, where the real pointer is with
// `cursor.pointer` and what it looks like with `cursor.shape` while the panel is up, and sends the steps
// of tasks and of what Live or a client does as `cursor.progress` events and Live's being on as
// `cursor.live`, from its answer to `cursor.ready` on (docs/code/bridge.md, "The blue cursor"). While an agent has the mouse the real pointer is blue: its
// own shape is drawn under it, a little wider, or a ring where the shape is not known. Where it is drawn is
// also in its data attributes `x` and `y`, in global points, for the app's self-test.
import "./cursor.css";
import type { Step } from "../card/model";
import { bridge } from "../host";
import { lookAt, marksAt, movesAt, noCursor, setLive, take, type Pt, type Where } from "./path";

const cursor = document.getElementById("cursor") as HTMLElement;
const marks = document.getElementById("marks") as unknown as SVGSVGElement;
const tail = document.getElementById("tail") as unknown as SVGPathElement;
const halo = document.getElementById("halo") as HTMLElement;
const blue = document.getElementById("blue") as HTMLElement;
const shape = document.getElementById("shape") as HTMLElement;
let state = noCursor;
const where: Where = { pointer: { x: 0, y: 0 }, home: { x: 0, y: 0 } };
/** The panel's top-left corner, in global points. */
let origin: Pt = { x: 0, y: 0 };
let frame = 0;

const local = (p: Pt) => ({ x: p.x - origin.x, y: p.y - origin.y });

/** How wide the tail is where it begins. */
const WIDE = 12;

/** The outline of a tail that is wide at the light and ends in a point; empty when it hardly moved. */
const tapered = (points: Pt[]) => {
  const long = points.slice(1).reduce((sum, p, i) => sum + Math.hypot(p.x - points[i].x, p.y - points[i].y), 0);
  if (long < 8) return "";
  const sides = points.map((p, i) => {
    const [a, b] = [points[Math.max(0, i - 1)], points[Math.min(points.length - 1, i + 1)]];
    const length = Math.hypot(b.x - a.x, b.y - a.y) || 1;
    const half = ((WIDE / 2) * (1 - i / (points.length - 1))) / length;
    return [
      { x: p.x - (b.y - a.y) * half, y: p.y + (b.x - a.x) * half },
      { x: p.x + (b.y - a.y) * half, y: p.y - (b.x - a.x) * half },
    ];
  });
  const outline = [...sides.map((s) => s[0]), ...sides.map((s) => s[1]).reverse()];
  return `M${outline.map((p) => `${p.x.toFixed(1)} ${p.y.toFixed(1)}`).join("L")}Z`;
};

const render = (t: number) => {
  const look = lookAt(state, t, where);
  cursor.hidden = !look;
  cursor.classList.toggle("busy", state.runs.length > 0);
  tail.setAttribute("d", look && look.blue < 1 ? tapered([look, ...look.tail].map(local)) : "");
  if (look) {
    const p = local(look);
    cursor.style.transform = `translate(${p.x}px, ${p.y}px) scale(${look.scale})`;
    cursor.style.opacity = String(look.opacity);
    halo.style.opacity = String(1 - look.blue);
    blue.style.opacity = String(look.blue);
    cursor.dataset.x = String(look.x);
    cursor.dataset.y = String(look.y);
  }
  const alive = marksAt(state, t);
  marks.innerHTML = alive
    .map((m) => {
      const points = m.points.map(local);
      const [{ x, y }] = points;
      const fades = `style="opacity:${(1 - m.age) ** 1.5}"`;
      // Quick at first, then slower, as a wave.
      const wide = 1 - (1 - m.age) ** 3;
      if (m.kind === "puff") return `<circle cx="${x}" cy="${y}" r="${4 + 22 * wide}" class="puff" ${fades}/>`;
      if (m.kind === "ripple") return `<g class="ripple" ${fades}><circle cx="${x}" cy="${y}" r="${5 + 20 * wide}" class="flash"/><circle cx="${x}" cy="${y}" r="${7 + 30 * wide}"/></g>`;
      return `<polyline points="${points.map((p) => `${p.x},${p.y}`).join(" ")}" class="trail" ${fades}/>`;
    })
    .join("");
  cursor.dataset.marks = String(alive.length);
  return movesAt(state, t);
};

/** Draws on the next frame, and on each after it while something moves. */
const draw = () => {
  if (frame) return;
  frame = requestAnimationFrame(() => {
    frame = 0;
    if (render(performance.now())) draw();
  });
};

bridge.on<{ origin: [number, number]; home: [number, number] }>("cursor.place", (place) => {
  origin = { x: place.origin[0], y: place.origin[1] };
  where.home = { x: place.home[0], y: place.home[1] };
  draw();
});
bridge.on<{ x: number; y: number }>("cursor.pointer", (pointer) => {
  where.pointer = pointer;
  draw();
});
/** What the pointer looks like now: a picture, how large it is on the screen, and where in it its point is. */
bridge.on<{ image: string; size: [number, number]; hot: [number, number] } | null>("cursor.shape", (now) => {
  document.body.classList.toggle("ring", !now);
  shape.style.maskImage = now ? `url("${now.image}")` : "";
  const [[width, height], [x, y]] = now ? [now.size, now.hot] : [[0, 0], [0, 0]];
  Object.assign(shape.style, now ? { width: `${width}px`, height: `${height}px`, left: `${-x}px`, top: `${-y}px` } : { width: "", height: "", left: "", top: "" });
});
bridge.on<Step>("cursor.progress", (step) => {
  state = take(state, step, performance.now(), where);
  draw();
});

bridge.on<{ on: boolean }>("cursor.live", ({ on }) => {
  state = setLive(state, on, performance.now(), where);
  draw();
});

void bridge.call("cursor.ready");
