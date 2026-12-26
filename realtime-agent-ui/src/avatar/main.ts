// The avatar (avatar.html): the user's way in. A figure, the one in the folder the app serves (a
// Live2D model, or one of the user's own) or Bolt, sits in a corner of the screen, or on the
// progress card while it is there (figure.ts). "She" below is whoever stands there. Her face says
// what the task is doing; with the pointer on her, she blows the bubbles the user chose out at her
// side, a column of them, as her menu. Her eyes follow the pointer. The balloon over her head is
// Live's alone: what a task says, asks and ends with, the question before an action and the app's
// own words are on the panel under her (card.html).
//
// The app sends the latest task's steps as `avatar.progress`, the talk key as `avatar.listening`
// (and how loud it is as `avatar.level`) and the pointer as `avatar.pointer`, from its answer to
// `avatar.ready` on; what the user does on her goes back as
// requests (docs/code/bridge.md, "The avatar"). While the talk key listens her Talk bubble is its sign:
// red, with bars that move with the sound and a line beside it that says how to send and how to
// cancel, and her bubbles stay out wherever the pointer is.
// While Live mode is on (`avatar.live`) she wears its mark with its state, and her balloon shows the
// model's words as they come and, smaller, what it heard the user say (`avatar.live.words`).
// What it shows is also in the body's data attributes, for the app's self-test: `figure` (bolt,
// model or own), `model` (the folder's figure: loading, loaded, failed, none), `mood`, `expression`,
// `motion`, `looking` and `side` (where her bubbles stand), `live` (Live's state) and `persistent`
// (on or not).
import "../styles/fonts.css";
import "./avatar.css";
import type { Step } from "../card/model";
import { load as loadBolt } from "./bolt";
import type { Figure, Load, Moment } from "./figure";
import { own } from "./own";
import { PARTS, RISE, rising } from "./greeting";
import { bridge } from "../host";
import { i18n, t } from "../i18n";
import { speak } from "../language";
import type { Standing } from "../standing";
import { BUBBLE, CAPTION, RIM, SIGN, column, itemsShown, mouthOf, roomOf, spotOf, type Box, type Item, type Point, type Side } from "./bubbles";
import { HOLD_MS, idle, press, type Gesture, type PointerEvent as Pointing } from "./gesture";
import { LIVE_CHARS, OFF, costWords, isOn, markWords, tailOf, talkFace, withPiece, type LiveAction, type LiveMark, type Utterance } from "./live";
import { moodOf } from "./mood";
import { SLOW_MS, bobOf, ringOf } from "./slow";
import { speechMs } from "./speech";
import { BARS, SILENT, barOf, signOf, type Talk } from "./talk";

interface Ready {
  /** The settings file of a Live2D model in the figure's folder; null for another figure. */
  model: string | null;
  /** The text of a `figure.js` the user said yes to. Nothing else of a folder is ever run. */
  code?: string | null;
  expressions: { name: string; file: string }[];
  /** Her own area in the page, in points, and how much room the page has at each side of it. */
  width: number;
  height: number;
  margin: number;
  keys: { start: string | null; talk: string | null; stop: string | null };
  items: Item[];
}

const element = (id: string) => document.getElementById(id)!;
const balloon = element("balloon");
const speech = element("speech");
const heard = element("heard");
const bubbles = element("bubbles");
const stage = element("stage-box");
const shown = document.body.dataset;

let steps: Step[] = [];
/** The talk key, as the app says. */
let talk: Talk = SILENT;
let live: LiveMark = OFF;
/** The two switches, as the core says; null until it has. */
let standing: Standing | null = null;
let hovered = false;
/** She comes in after the setup (greeting.ts): as far as she is with it, null at every other time. */
let greets: { menu: boolean; glad: boolean } | null = null;
let avatar: Figure | null = null;
let ready: Ready | null = null;
/** The box of the figure drawn, in her area. */
let figure: Box | null = null;
/** The side of her the bubbles stand at: the left, or the right when the app has no room there. */
let side: Side = "left";
shown.side = side;
/** Where the bubbles made last stand, in her area. */
let places: Point[] = [];
/** She is being dragged. */
let dragged = false;
/** The pointer the app reported last, in her area. */
let pointer: Point | null = null;
const tell = (moment: Moment) => avatar?.moment?.(moment);

/** Tells the figure how things are now. */
const showFace = () => {
  // Her listening face too while Live hears the user.
  const mood = greets?.glad ? "done" : moodOf(steps, talk.state === "listening" || (isOn(live) && live.hearing));
  shown.mood = mood ?? "";
  const paused = steps[steps.length - 1]?.phase === "paused";
  avatar?.show({ mood, paused, talk: talk.state, live, persistent: standing?.persistent.on ?? false, noticed: hovered && !greets, held: dragged });
};

const underWay = () => {
  const phase = steps[steps.length - 1]?.phase;
  return phase === "running" || phase === "asking" || phase === "paused";
};

// MARK: Around her: the balloon and the bubbles

let reported = "";
/** Tells the app what stands outside her own area, when that changes: the room it takes over her
 * head, the room her bubbles need beside her at the left and, were they there, at the right, the
 * side they stand at, and where the balloon and each bubble is, for the clicks on them. The app
 * answers with the side it has room at; told the other one, she moves her bubbles there and asks
 * again, and only then does the app make her panel wider. */
const reportRoom = async () => {
  const origin = stage.getBoundingClientRect();
  // What her balloon holds now: what Live heard the user say, and its words.
  const said = balloon.hidden ? [] : [heard, speech].filter((part) => !part.hidden);
  const boxes = said.map((part) => part.getBoundingClientRect());
  const n = bubbles.hidden ? 0 : places.length;
  // The talk key's sign is a longer line than a caption, and so is why a switch cannot be used.
  const beside = talk.state === "off" && !bubbles.querySelector("[aria-disabled=true]") ? CAPTION : SIGN;
  const need = (at: Side) => (n > 0 ? roomOf(column(n, figure!, at), ready!.width, at, beside) : { over: 0, beside: 0 });
  const asks = {
    height: Math.max(greets ? RISE : 0, avatar?.over?.() ?? 0, need(side).over, ...boxes.map((box) => Math.ceil(origin.top - box.top + 10))),
    left: need("left").beside,
    right: need("right").beside,
    side,
    // Each a box with round corners: x, y, width, height and the corners' radius.
    spots: [
      ...boxes.map((box, i) => [box.left - origin.left, box.top - origin.top, box.width, box.height, parseFloat(getComputedStyle(said[i]).borderTopLeftRadius)]),
      ...places.slice(0, n).map(spotOf),
    ],
  };
  const key = JSON.stringify(asks);
  if (key === reported) return;
  reported = key;
  const given = await bridge.call<{ side: Side }>("avatar.balloon", asks);
  if (given.side === side) return;
  side = given.side;
  shown.side = side;
  fillBalloon();
};

/** Where Live's words stand (`#balloon`, avatar.css): over this height of her area, and so far in from its sides. */
const WORDS_OVER = -6;
const WORDS_IN = 10;

const lessMotion = matchMedia("(prefers-reduced-motion: reduce)");
/** When her bubbles came. */
let bubblesAt = 0;
let slow = 0;
/** Moves what moves for as long as it is there (slow.ts), and goes on while there is any. */
const stir = () => {
  const bobs = !bubbles.hidden;
  const rings = talk.state === "listening" || (isOn(live) && !liveMark.hidden);
  const now = performance.now();
  const still = lessMotion.matches || !(bobs || rings);
  bubbles.style.translate = bobs && !still ? `0 ${bobOf(now - bubblesAt).toFixed(1)}px` : "";
  stage.style.setProperty("--ring", rings && !still ? ringOf(now).toFixed(2) : "0");
  if (still) {
    clearInterval(slow);
    slow = 0;
  } else slow ||= window.setInterval(stir, SLOW_MS);
};

let fading = 0;
const hideBubbles = () => {
  clearTimeout(fading);
  bubbles.hidden = true;
  bubbles.classList.remove("fading");
};
/** Shows the bubbles while the pointer is on her or the talk key is on, else Live's words. */
const fillBalloon = () => {
  const menu = (hovered || talk.state !== "off" || !!greets?.menu) && !dragged && figure !== null && placeBubbles() > 0;
  if (menu) {
    // Back before they were gone: they stay.
    clearTimeout(fading);
    if (bubbles.hidden) bubblesAt = performance.now();
    bubbles.hidden = false;
    bubbles.classList.remove("fading");
  } else if (dragged) {
    // At once: where she is let go, the app says anew which side they stand at.
    hideBubbles();
  } else if (!bubbles.hidden && !bubbles.classList.contains("fading")) {
    // A moment after the pointer leaves, so that it can go from her to a bubble.
    bubbles.classList.add("fading");
    fading = window.setTimeout(() => {
      hideBubbles();
      requestAnimationFrame(reportRoom);
    }, 700);
  }
  // Live's words stay over her head, unless her bubbles stand there too: then they wait for these to go.
  const taken = menu && places.some((p) => p.y - BUBBLE / 2 < WORDS_OVER && p.x + BUBBLE / 2 > WORDS_IN && p.x - BUBBLE / 2 < ready!.width - WORDS_IN);
  speech.hidden = speech.textContent === "" || taken;
  heard.hidden = heard.textContent === "" || taken;
  balloon.hidden = speech.hidden && heard.hidden;
  showFace();
  stir();
  requestAnimationFrame(reportRoom);
};

// 24-unit icons, drawn with lines.
const ICONS: Record<Item["name"], string> = {
  live: "M4 10v4M8 7v10M12 4v16M16 7v10M20 10v4",
  // Without end: it goes on by itself until the goal is reached. Not a clock or a turning arrow,
  // which say History and reload.
  persistent: "M12 12c-2-2.7-4-4-6-4a4 4 0 1 0 0 8c2 0 4-1.3 6-4zM12 12c2 2.7 4 4 6 4a4 4 0 0 0 0-8c-2 0-4 1.3-6 4z",
  type: "M3 7h18v10H3zM6 10h1M9 10h1M12 10h1M15 10h1M18 10h0M7 14h10",
  talk: "M12 3a3 3 0 0 1 3 3v5a3 3 0 0 1-6 0V6a3 3 0 0 1 3-3zM6 11a6 6 0 0 0 12 0M12 17v4",
  menu: "M5 12h.01M12 12h.01M19 12h.01",
  stop: "M7 7h10v10H7z",
  settings: "M12 8a4 4 0 1 0 0 8 4 4 0 0 0 0-8zM12 2v3M12 19v3M2 12h3M19 12h3M5 5l2 2M17 17l2 2M5 19l2-2M17 7l2-2",
  history: "M3 12a9 9 0 1 0 3-6.7M3 4v4h4M12 7v5l3 2",
  card: "M4 6h16v12H4zM4 10h16",
  task: "M8 5l11 7-11 7z",
};

/** The microphone of Talk, crossed out: Live's is muted. */
const MUTED = `${ICONS.talk}M4 3l16 18`;

const nameOf = (label: string, hotKey: string | null): string => (hotKey ? `${label} ${hotKey}` : label);

const keyOf = (item: Item): string | null =>
  item.name === "type" ? ready!.keys.start : item.name === "talk" ? ready!.keys.talk : item.name === "stop" ? ready!.keys.stop : null;

/** Marks the bubble under the pointer the app reports. Her panel takes the pointer on a bubble
 * only once the app has seen it there, so the page's own hover would come late, or not at all
 * for a pointer at rest: the app's pointer is the one that counts. */
const markHot = () =>
  [...bubbles.querySelectorAll(".bubble")].forEach((bubble, i) =>
    bubble.classList.toggle("hot", hovered && pointer !== null && Math.hypot(pointer.x - places[i].x, pointer.y - places[i].y) <= BUBBLE / 2),
  );

bubbles.style.setProperty("--size", `${BUBBLE}px`);
bubbles.style.setProperty("--caption", `${CAPTION}px`);
bubbles.style.setProperty("--sign", `${SIGN}px`);

/** How loud the microphone is, as the app said last. */
let level = 0;
/** Puts on her Talk bubble what a press of it does now, and the talk key's sign: its colour and what shows in it by the state, the
 * line beside it, and its bars as tall as the sound is loud. */
const showTalk = () => {
  bubbles.dataset.talk = talk.state;
  const button = bubbles.querySelector<HTMLElement>('.bubble[data-item="talk"]');
  if (!button) return;
  const face = talkFace(live);
  const label = t(`bubbles.${face.label}`);
  button.setAttribute("aria-label", nameOf(label, ready!.keys.talk));
  button.querySelector(".label")!.textContent = label;
  button.querySelector("svg path")!.setAttribute("d", face.icon === "muted" ? MUTED : ICONS.talk);
  button.querySelector(".why")!.textContent = isOn(live) ? "" : t("bubble_does.talk");
  button.querySelector(".sign")!.textContent = signOf(talk) ?? "";
  button.querySelectorAll<HTMLElement>(".bars i").forEach((bar, i) => (bar.style.height = `${barOf(level, i)}px`));
};
/** The bubbles that are switches look on while what they turn on is, and grey while it cannot be
 * turned on, with the reason in their caption instead of what they do. */
const showSwitches = () => {
  for (const [name, on] of [["live", isOn(live)], ["persistent", standing?.persistent.on ?? false]] as const) {
    const button = bubbles.querySelector<HTMLElement>(`.bubble[data-item="${name}"]`);
    if (!button) continue;
    const why = (!on && standing?.[name].why_not) || "";
    button.setAttribute("aria-pressed", String(on));
    button.setAttribute("aria-disabled", String(why !== ""));
    button.setAttribute("aria-description", why);
    button.querySelector(".why")!.textContent = why || t(`bubble_does.${name}`);
  }
};
let drawn = "";
/** Puts the bubbles of the items shown now in their column beside the figure, each to fly there
 * from her mouth; returns how many. */
const placeBubbles = (): number => {
  const items = itemsShown(ready?.items ?? [], underWay(), talk.state !== "off");
  const at = column(items.length, figure!, side);
  const key = JSON.stringify([items, at]);
  if (key === drawn) return items.length;
  drawn = key;
  places = at;
  const mouth = mouthOf(figure!);
  bubbles.replaceChildren(
    ...items.map((item, i) => {
      const label = item.name === "task" ? item.label : t(`bubbles.${item.name}`);
      const hotKey = keyOf(item);
      const button = document.createElement("button");
      button.type = "button";
      button.className = "bubble";
      button.dataset.item = item.name;
      button.setAttribute("aria-label", nameOf(label, hotKey));
      button.style.left = `${at[i].x - BUBBLE / 2}px`;
      button.style.top = `${at[i].y - BUBBLE / 2}px`;
      button.style.setProperty("--nth", `${i}`);
      button.style.setProperty("--from-x", `${mouth.x - at[i].x}px`);
      button.style.setProperty("--from-y", `${mouth.y - at[i].y}px`);
      button.innerHTML =
        `<svg viewBox="0 0 24 24" width="20" height="20" fill="none" stroke="currentColor" ` +
        `stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="${ICONS[item.name]}"/></svg>`;
      // Beside the bubble, under the pointer only: what it is, the key that does the same, and
      // under them what it does, where a name and a picture do not say it (`showTalk`, `showSwitches`).
      const caption = document.createElement("span");
      caption.className = "caption";
      const name = document.createElement("span");
      name.className = "label";
      name.textContent = label;
      caption.append(name);
      if (hotKey) {
        const keys = document.createElement("span");
        keys.className = "key";
        keys.textContent = hotKey;
        caption.append(keys);
      }
      if (item.name === "talk" || item.name === "live" || item.name === "persistent") {
        const why = document.createElement("span");
        why.className = "why";
        caption.append(why);
      }
      button.append(caption);
      if (item.name === "talk") {
        // The talk key's sign: bars in the bubble while it listens, a ring that turns while the
        // words are written down, and the line beside it.
        const bars = document.createElement("span");
        bars.className = "bars";
        bars.setAttribute("aria-hidden", "true");
        bars.append(...BARS.map(() => document.createElement("i")));
        const turning = document.createElement("span");
        turning.className = "turning";
        turning.setAttribute("aria-hidden", "true");
        const sign = document.createElement("span");
        sign.className = "sign";
        sign.setAttribute("role", "status");
        button.append(bars, turning, sign);
      }
      wire(button, item);
      return button;
    }),
  );
  markHot();
  showTalk();
  showSwitches();
  return items.length;
};

// What the mouse does on her and on her bubbles is read from the mouse's own events, not from
// pointer events. The app's web view (WebKit) makes a pointer event of each mouse event from the
// buttons that are down at the moment it handles it, not from the event itself: a release
// handled while any button is down gives no `pointerup`, and from then on it takes the pointer
// for pressed, so the next press gives no `pointerdown`: clicks on Talk reach the page as
// `mousedown` and `mouseup` alone. The release of a press comes to the window wherever the pointer
// is then: the system gives it to the view the press went to.

/** The press on her Talk bubble that is down. Kept here and not on the button, which a change
 * of her bubbles makes anew: its release is told once, wherever it comes. */
let talkPressed = false;
window.addEventListener(
  "mouseup",
  (e) => {
    if (e.button !== 0 || !talkPressed) return;
    talkPressed = false;
    void bridge.call("avatar.talk", { down: false, on: "bubble" });
  },
  true,
);

/** Talk tells the app its press and its release, which makes a tap or a hold of them, as of the
 * hot key's; the others act on a click. */
const wire = (button: HTMLElement, item: Item) => {
  // A press on a bubble is not a press on her.
  button.addEventListener("mousedown", (e) => e.stopPropagation());
  if (item.name !== "talk") {
    button.addEventListener("click", () => {
      if (button.getAttribute("aria-disabled") === "true") return;
      void bridge.call("avatar.item", item.name === "task" ? { name: "task", task: item.task } : { name: item.name });
    });
    return;
  }
  button.addEventListener("mousedown", (e) => {
    // The left button alone: a right click, or a control-click as on the Mac, is no press of Talk.
    if (e.button !== 0 || e.ctrlKey || talkPressed) return;
    talkPressed = true;
    void bridge.call("avatar.talk", { down: true, on: "bubble" });
  });
};

let speechTimers: number[] = [];
/** Live's words, why it stopped, or that the setup is done, in her balloon: for a while, or to stay. */
const say = (text: string, ms: number | null = speechMs(text)) => {
  speechTimers.forEach(clearTimeout);
  speech.textContent = text;
  // Live's come in pieces, and the newest are read; else it is one sentence, whole.
  speech.classList.toggle("rolls", isOn(live));
  speech.classList.remove("fading");
  speechTimers = ms === null ? [] : [
    window.setTimeout(() => speech.classList.add("fading"), ms),
    window.setTimeout(() => {
      speech.textContent = "";
      speech.classList.remove("fading");
      fillBalloon();
    }, ms + 400),
  ];
  fillBalloon();
};

/** She comes in, as soon as she is there. */
const greet = () => {
  if (!greets || !figure) return;
  document.body.dataset.greets = "true";
  element("rising").replaceChildren(...rising(ready!.height));
  const after = (ms: number, then: () => void) => window.setTimeout(then, lessMotion.matches ? 0 : ms);
  for (const part of ["menu", "glad"] as const)
    after(PARTS[part], () => {
      greets![part] = true;
      fillBalloon();
    });
  after(PARTS.words, () => say(t("hello.words"), null));
  requestAnimationFrame(reportRoom);
};
// She stays so until the app takes this page away with the setup.
bridge.on("avatar.hello", () => {
  greets = { menu: false, glad: false };
  greet();
});

// MARK: Live

const liveMark = element("live");
let said: Utterance | null = null;
let heardSaid: Utterance | null = null;
let heardTimer = 0;
/** What it heard the user say stays this long after its last piece. */
const HEARD_MS = 8000;

const showHeard = (text: string) => {
  clearTimeout(heardTimer);
  heard.textContent = text ? t("history.you", { text: tailOf(text, LIVE_CHARS) }) : "";
  if (text) heardTimer = window.setTimeout(() => showHeard(""), HEARD_MS);
  fillBalloon();
};

/** Live that broke off: a click on her mark turns it on again, and after this long the mark is gone. */
const BROKEN_MS = 60_000;
let brokenTimer = 0;
// Not a press on her.
liveMark.addEventListener("mousedown", (e) => live.state === "error" && e.stopPropagation());
liveMark.addEventListener("click", () => live.state === "error" && void bridge.call("avatar.item", { name: "live" }));

/** Her mark's words, as Live stands. */
const showMark = () => {
  liveMark.setAttribute("aria-label", isOn(live) ? t("avatar.live_on", { state: markWords(live) }) : t("avatar.live_stopped"));
  element("live-state").textContent = markWords(live);
  element("live-cost").textContent = costWords(live.cost_usd);
  element("live-again").textContent = live.state === "error" ? t("avatar.live_again") : "";
};

bridge.on<LiveMark>("avatar.live", (mark) => {
  const stoppedNow = mark.state === "error" && live.state !== "error";
  live = mark;
  shown.live = mark.state;
  liveMark.hidden = mark.state === "off";
  liveMark.dataset.state = mark.state === "listening" && mark.muted ? "muted" : mark.state;
  clearTimeout(brokenTimer);
  if (mark.state === "error") brokenTimer = window.setTimeout(() => (liveMark.hidden = true), BROKEN_MS);
  showMark();
  showSwitches();
  showTalk();
  if (!isOn(mark)) {
    said = heardSaid = null;
    showHeard("");
  }
  // Why it stopped by itself, once.
  if (stoppedNow && mark.reason) say(mark.reason);
  else fillBalloon();
});
bridge.on<{ who: "user" | "agent"; id: string; text: string }>("avatar.live.words", ({ who, id, text }) => {
  if (who === "agent") {
    tell({ kind: "words", text });
    said = withPiece(said, { id, text });
    say(tailOf(said.text, LIVE_CHARS));
  } else {
    heardSaid = withPiece(heardSaid, { id, text });
    showHeard(heardSaid.text);
  }
});
bridge.on<LiveAction>("avatar.live.action", (action) => {
  if (action.status === "applied") tell({ kind: "act", at: null });
});
bridge.on<Standing>("avatar.standing", (now) => {
  standing = now;
  shown.persistent = String(now.persistent.on);
  showFace();
  showSwitches();
  requestAnimationFrame(reportRoom);
});

// MARK: The pointer on her

let pressing = idle;
let holdTimer = 0;
const REQUESTS: Record<Gesture, [string, object]> = {
  open: ["avatar.open", {}],
  menu: ["avatar.menu", {}],
  talk: ["avatar.talk", { down: true, on: "her" }],
  talk_end: ["avatar.talk", { down: false, on: "her" }],
  drag: ["avatar.drag", {}],
};
const pointed = (event: Pointing) => {
  const next = press(pressing, event);
  pressing = next.state;
  for (const gesture of next.gestures) {
    if (gesture === "open") tell({ kind: "click" });
    void bridge.call(...REQUESTS[gesture]);
  }
  // While she is dragged her bubbles are away, and back when she is let go.
  if (pressing.dragging !== dragged) {
    dragged = pressing.dragging;
    fillBalloon();
  }
};

document.body.addEventListener("mousedown", (e) => {
  pointed({ kind: "down", button: e.button, ctrl: e.ctrlKey, x: e.screenX, y: e.screenY, at: performance.now() });
  clearTimeout(holdTimer);
  holdTimer = window.setTimeout(() => pointed({ kind: "tick", at: performance.now() }), HOLD_MS + 5);
});
/** Where her area's top-left corner is on the screens, as the mouse on her last said: actions say
 * where they go in points of these, not of hers. */
let corner: Point | null = null;
window.addEventListener("mousemove", (e) => {
  const area = stage.getBoundingClientRect();
  const at = { x: e.screenX - e.clientX + area.left, y: e.screenY - e.clientY + area.top };
  if (dragged && corner) tell({ kind: "moved", x: at.x - corner.x, y: at.y - corner.y });
  corner = at;
  pointed({ kind: "move", x: e.screenX, y: e.screenY });
});
// The release comes here wherever the pointer is then, or a hold would never end.
window.addEventListener("mouseup", (e) => {
  if (e.button !== 0) return;
  clearTimeout(holdTimer);
  pointed({ kind: "up", at: performance.now() });
});
document.body.addEventListener("contextmenu", (e) => e.preventDefault());

// MARK: The app

/** The number of what Live does while it talks: she wears Live's face then, and each small thing done is no
 * work that is over. */
let talkOf: number | null = null;
bridge.on<Step>("avatar.progress", (step) => {
  if (step.step === "start") talkOf = step.what === "talk" ? step.task : null;
  if (step.task === talkOf) return;
  if (step.step === "start") {
    steps = [step];
    tell({ kind: "begin" });
  } else {
    steps.push(step);
    if (step.step === "action") {
      const to = (step.points as [number, number][] | undefined)?.slice(-1)[0];
      tell({ kind: "act", at: to && corner ? { x: to[0] - corner.x, y: to[1] - corner.y } : null });
    }
  }
  // Her face, and Stop among her bubbles, follow the task; its words are the panel's.
  fillBalloon();
});
bridge.on<Talk>("avatar.listening", (now) => {
  talk = now;
  if (talk.state !== "listening") level = 0;
  showTalk();
  // Her bubbles come for the sign, and go with it when the pointer is away.
  fillBalloon();
});
bridge.on<{ level: number }>("avatar.level", (now) => {
  level = now.level;
  tell({ kind: "loud", level });
  showTalk();
});
// The app says where the pointer is, from her area's top-left corner, and whether it is on her,
// her balloon or a bubble while she takes clicks: the page's own pointer events come too while
// clicks go through her (the web view makes some up when she moves under it).
bridge.on<{ x: number; y: number; over: boolean }>("avatar.pointer", ({ x, y, over }) => {
  shown.looking = `${x},${y}`;
  avatar?.look(x, y);
  pointer = { x, y };
  // On her or on one of her bubbles. Her words, over her head, are only read: were they to make way
  // for the menu there, the pointer would be on nothing, and both would come and go in turn.
  const onHer = over && (y >= 0 || (!bubbles.hidden && places.some((p) => Math.hypot(x - p.x, y - p.y) <= BUBBLE / 2 + RIM)));
  if (onHer !== hovered) {
    hovered = onHer;
    fillBalloon();
  }
  markHot();
});

/** Puts a figure into her area: from now on she is it. `name` is what the page says stands there. */
const stand = async (name: string, load: Load, url = "") => {
  const box = element("figure");
  box.replaceChildren();
  const place = { box, url, expressions: ready!.expressions, tell: (what: { expression?: string; motion?: string }) => void Object.assign(shown, what) };
  avatar = await load(place);
  figure = avatar.bounds();
  shown.figure = name;
  fillBalloon();
  greet();
};

// Her bubbles, their captions and her mark say it anew in another language.
i18n.on("languageChanged", () => {
  bubbles.setAttribute("aria-label", t("avatar.menu"));
  // What a press on her does, for VoiceOver, which finds her so.
  element("figure").setAttribute("aria-label", t("card.idle"));
  showMark();
  drawn = "";
  if (ready) fillBalloon();
});

const start = async () => {
  shown.model = "loading";
  [, ready] = await Promise.all([speak("titles.avatar"), bridge.call<Ready>("avatar.ready")]);
  document.documentElement.style.setProperty("--wide", `${ready.width}px`);
  document.documentElement.style.setProperty("--her", `${ready.height}px`);
  document.documentElement.style.setProperty("--margin", `${ready.margin}px`);
  const { model, code } = ready;
  if (!model && !code) {
    shown.model = "none";
    return stand("bolt", loadBolt);
  }
  try {
    if (code) await stand("own", own(code), new URL("./model/", location.href).href);
    else await stand("model", (await import("./live2d")).load, `./model/${model}`);
    shown.model = "loaded";
  } catch (e) {
    // A folder that does not work: he is always there.
    shown.model = "failed";
    shown.problem = e instanceof Error ? e.message : String(e);
    await stand("bolt", loadBolt);
  }
};

void start();
