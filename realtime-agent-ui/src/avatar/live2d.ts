// The Live2D model on the page's canvas: PixiJS 6 and pixi-live2d-display's Cubism 4 runtime over
// Live2D's Cubism Core, which the app serves beside the page, at live2d/, and the model's folder at
// model/ (docs/code/bridge.md, "The avatar"). The shared ticker is stepped by hand at a set frame rate,
// the idle group is found whatever its case, and the model is fitted by its drawn parts rather than by
// its canvas, whose margins are wide.
import type { Cubism4InternalModel, Live2DModel as Model } from "pixi-live2d-display/cubism4";
import type { Load, Now } from "./figure";
import { isOn } from "./live";
import { FACES, HOVER_EXPRESSION, LASTS, START_MOTION, isEnd, type Mood } from "./mood";

const FPS = 30;
/** Over her area the canvas goes on by this share of its height: a sign over her head and the hammer
 * that bonks her stand out of the area, which her head fills. */
const OVER = 0.25;
/** What a motion moved and left goes back to rest in this long. */
const REST_MS = 300;

/** `CubismMotionCurveTarget_Parameter`, whose enumeration the runtime's types keep to themselves. */
const PARAMETER = 1;

/** Runs a script of the app's, and waits for it. */
const script = (src: string) =>
  new Promise<void>((resolve, reject) => {
    const tag = document.createElement("script");
    tag.src = src;
    tag.onload = () => resolve();
    tag.onerror = () => reject(new Error(`${src} did not load: this build of the app has no Live2D runtime.`));
    document.head.append(tag);
  });

/** Loads the model whose settings file is at `url` onto a canvas that fills `box`, standing on its
 * bottom edge. */
export const load: Load = async ({ box, url, expressions, tell }) => {
  // The runtime checks for the Core as it loads, so the Core comes first.
  await script("./live2d/live2dcubismcore.min.js");
  const PIXI = await import("pixi.js");
  // The page's rules allow no code made from text: PixiJS's shaders then need this.
  (await import("@pixi/unsafe-eval")).install(PIXI);
  const { Live2DModel, MotionPriority } = await import("pixi-live2d-display/cubism4");

  const ticker = PIXI.Ticker.shared;
  ticker.autoStart = false;
  ticker.stop();
  Live2DModel.registerTicker(PIXI.Ticker);
  const canvas = document.createElement("canvas");
  canvas.id = "stage";
  box.append(canvas);
  Object.assign(canvas.style, { position: "absolute", bottom: "0", height: `${100 * (1 + OVER)}%` });
  let [width, height] = [box.clientWidth, box.clientHeight];
  const app = new PIXI.Application({
    view: canvas,
    width,
    height: height * (1 + OVER),
    backgroundAlpha: 0,
    antialias: false,
    autoDensity: true,
    resolution: window.devicePixelRatio,
    sharedTicker: true,
    autoStart: false,
  });

  // Settings that list no expressions (the whale-girl's) take those the app found beside them.
  const settings = await (await fetch(url)).json();
  settings.url = url;
  settings.FileReferences.Expressions ??= expressions.map((e) => ({ Name: e.name, File: e.file }));
  const model: Model = await Live2DModel.from(settings, { autoInteract: false });
  // The runtime plays only an idle group called Idle; the whale-girl's is idle.
  const motions = model.internalModel.motionManager;
  const idle = Object.keys(motions.definitions).find((g) => /^idle$/i.test(g));
  if (idle) motions.groups.idle = idle;
  app.stage.addChild(model);

  const bounds = measure(model);
  const fit = () => {
    const w = bounds.maxX - bounds.minX;
    const h = bounds.maxY - bounds.minY;
    const scale = Math.min((width * 0.96) / w, (height * 0.98) / h);
    model.scale.set(scale);
    model.x = width / 2 - (bounds.minX + w / 2) * scale;
    model.y = height * (1 + OVER) - bounds.maxY * scale;
  };
  fit();
  // Her panel grows and shrinks around her with her balloon and her bubbles, and she keeps her
  // size. To set a canvas's size empties it, also to the size it has: that is done only when her
  // own changed, and she is drawn again at once, not at the next beat below, or she would blink.
  window.addEventListener("resize", () => {
    if (box.clientWidth === width && box.clientHeight === height) return;
    [width, height] = [box.clientWidth, box.clientHeight];
    app.renderer.resize(width, height * (1 + OVER));
    fit();
    app.render();
  });

  let last = 0;
  const loop = (now: number) => {
    requestAnimationFrame(loop);
    const interval = 1000 / FPS;
    // 2 ms of slack for the display's jitter; counted by the beat, so the rate holds on average.
    if (now - last < interval - 2) return;
    last = now - last > interval * 2 ? now : last + interval;
    ticker.update(now);
  };
  requestAnimationFrame(loop);

  const expressionsOf = motions.expressionManager;
  /** Wears this expression, by name, or the plain face with null. False when the model has none by that name. */
  const face = (name: string | null) => {
    if (!expressionsOf) return name === null;
    if (name === null) {
      expressionsOf.resetExpression();
      return true;
    }
    if (expressionsOf.getExpressionIndex(name) < 0) return false;
    void model.expression(name);
    return true;
  };
  /** Plays this motion group once over the idle one, when the model has it. */
  const play = (group: string) => {
    if (!motions.definitions[group]) return;
    void model.motion(group, 0, MotionPriority.FORCE);
    tell({ motion: group });
  };
  // A motion ends with the values of its last frames, which the fade-out keeps from its very last: the
  // hammer stayed over her head and the phone in her hand until she was closed. What one moved and the
  // next does not goes back to where the model has it at rest, whether it ended or was cut short.
  const inside = model.internalModel as Cubism4InternalModel;
  const core = inside.coreModel;
  let moved = new Set<number>();
  let resting = new Map<number, number>();
  let restsSince = 0;
  const begins = (group: string | null) => {
    const curves = group === null ? [] : (inside.motionManager.motionGroups[group]?.[0]?._motionData.curves ?? []);
    const moves = new Set(curves.filter((one) => one.type === PARAMETER).map((one) => core.getParameterIndex(one.id)));
    for (const i of moves) resting.delete(i);
    for (const i of moved) if (!moves.has(i)) resting.set(i, core.getParameterValueByIndex(i));
    [moved, restsSince] = [moves, performance.now()];
  };
  motions.on("motionStart", begins);
  // After it the idle motion begins, where there is one.
  if (!idle) motions.on("motionFinish", () => begins(null));
  inside.on("afterMotionUpdate", () => {
    if (!resting.size) return;
    const part = Math.min(1, (performance.now() - restsSince) / REST_MS);
    for (const [i, from] of resting) core.setParameterValueByIndex(i, from + (core.getParameterDefaultValue(i) - from) * part);
    if (part === 1) resting = new Map();
  });

  /** The face she wears now, so that it is set only when it changes. */
  let worn: string | null | undefined;
  let wornMood: Mood | null = null;
  /** The task's mood, which goes on behind her listening face, when it began, and whether its face was put away since. */
  let task: Mood | null = null;
  let began = 0;
  let past = false;
  let again = 0;
  /** Wears the face of the mood now (or the blush under the pointer), and plays the mood's move as it begins. */
  const show = (now: Now) => {
    const { mood, talk, noticed, live } = now;
    const begins = mood !== "listening" && mood !== task;
    if (begins) [task, began, past] = [mood, performance.now(), false];
    // To the user, whom she talks with while Live is on, she does not go on making the face of a task that is over.
    clearTimeout(again);
    if (isEnd(mood) && isOn(live) && !past) {
      const left = began + LASTS[mood] - performance.now();
      if (left > 0) again = window.setTimeout(() => show(now), left);
      else past = true;
    }
    wornMood = isEnd(mood) && past ? null : mood;
    const of = wornMood && FACES[wornMood];
    // The talk key keeps her listening face under the pointer.
    const expression = noticed && talk !== "listening" ? HOVER_EXPRESSION : (of?.expression ?? null);
    if (expression !== worn) {
      worn = expression;
      tell({ expression: face(expression) && expression ? expression : "" });
    }
    if (begins && of?.motion) play(of.motion);
  };
  return {
    show,
    moment: ({ kind }) => {
      if (kind === "begin") play(START_MOTION);
    },
    // The runtime turns the direction into ParamEyeBallX/Y, ParamAngleX/Y/Z and ParamBodyAngleX.
    look: (x, y) => model.focus(x, y + height * OVER),
    over: () => (wornMood && FACES[wornMood].over ? Math.ceil(height * OVER) : 0),
    bounds: () => ({
      x: model.x + bounds.minX * model.scale.x,
      y: model.y + bounds.minY * model.scale.y - height * OVER,
      w: (bounds.maxX - bounds.minX) * model.scale.x,
      h: (bounds.maxY - bounds.minY) * model.scale.y,
    }),
  };
};

/** The box of the parts drawn now, in the model's canvas pixels: hidden props and outfits left out. */
const measure = (model: Model) => {
  const internal = model.internalModel;
  const core = internal.coreModel as unknown as {
    getDrawableCount(): number;
    getDrawableOpacity(i: number): number;
    getDrawableDynamicFlagIsVisible(i: number): boolean;
  };
  const box = { minX: Infinity, minY: Infinity, maxX: -Infinity, maxY: -Infinity };
  for (let i = 0; i < core.getDrawableCount(); i++) {
    if (core.getDrawableOpacity(i) < 0.01 || !core.getDrawableDynamicFlagIsVisible(i)) continue;
    const v = internal.getDrawableVertices(i);
    for (let j = 0; j < v.length; j += 2) {
      box.minX = Math.min(box.minX, v[j]);
      box.maxX = Math.max(box.maxX, v[j]);
      box.minY = Math.min(box.minY, v[j + 1]);
      box.maxY = Math.max(box.maxY, v[j + 1]);
    }
  }
  return box;
};
