// Progress is kept by the app (`progress.set`), not in localStorage, so every platform's web view
// keeps it the same way.
import { createStore } from "zustand/vanilla";
import type { KeyOf } from "../KeyPage";
import { listedAs, spokenBy } from "./languages";

export type Step = "welcome" | "permissions" | "model" | "languages" | "speech" | "live" | "done";

export const STEP_ORDER: Step[] = ["welcome", "permissions", "model", "languages", "speech", "live", "done"];
/** Steps of an earlier version, each with the one that has its things now. */
const OLD_STEPS: Record<string, Step> = { voice: "languages", demo: "done", try: "done" };

/** Whose model does the work: the ChatGPT plan's, or that of a provider whose key is kept. */
export type Provider = "chatgpt" | KeyOf;

/** The ways to a model on the Model step that have a page of their own there, `none` for whoever has
 * nothing yet; the ChatGPT plan is on the step itself. */
export type ModelWay = "key" | "server" | "none";

/** What the flow remembers between steps, and across a relaunch. */
export interface Progress {
  step: Step;
  /** Spoken languages (base codes), in the order they were picked. */
  languages: string[];
  /** Screen Recording was asked for, for which the app may have to open again, by our button, by
   * macOS's own or by the user's: it then opens on Permissions, which says so. */
  welcomeBack: boolean;
  /** Start the app at login, as the user chose on Done, saved when they finish; null leaves it as it is. */
  atLogin: boolean | null;
  /** The Permissions step was part of this flow: it stays, so the count of steps never changes. */
  permissionsShown: boolean;
}

interface State extends Progress {
  /** The app opened again with `welcomeBack` kept. Not kept itself. */
  cameBack: boolean;
  /** The page of the Model step that is open, and the card picked on the Speech step; null shows what is set
   * now. Not kept: a setup that is opened again begins with what is set by then. */
  model: ModelWay | null;
  voice: string | null;
  /** The languages are others than the speech model that is set was chosen for. Not kept either. */
  otherLanguages: boolean;
  /** The mascot has come in beside the last page. Not kept. */
  greeted: boolean;
  set: (patch: Partial<Progress & Pick<State, "cameBack" | "model" | "voice" | "otherLanguages" | "greeted">>) => void;
  next: (steps: Step[]) => void;
  back: (steps: Step[]) => void;
}

export const freshProgress = (languages: string[]): Progress => ({
  step: "welcome",
  languages,
  welcomeBack: false,
  atLogin: null,
  permissionsShown: false,
});

/** The system's preferred languages ("zh-Hans-CN"), each once, with English. */
export const suggestedLanguages = (preferred: string[]): string[] =>
  [...preferred, "en"].map(spokenBy).filter((code, i, all) => all.findIndex((one) => listedAs(one) === listedAs(code)) === i);

/** The steps as this run shows them: Permissions only while needed, after its relaunch, or once shown;
 * Live where the app has it (`live`). */
export const flowSteps = (at: { permissionsNeeded: boolean; welcomeBack: boolean; permissionsShown: boolean; live: boolean }): Step[] =>
  STEP_ORDER.filter((s) => (s === "permissions" ? at.permissionsNeeded || at.welcomeBack || at.permissionsShown : s !== "live" || at.live));

/** The step kept, by its name now. */
const stepOf = (v: unknown, fresh: Step): Step =>
  STEP_ORDER.includes(v as Step) ? (v as Step) : (OLD_STEPS[v as string] ?? fresh);
const isBool = (v: unknown) => typeof v === "boolean";

/** Saved progress, field by field: anything malformed is the fresh value. */
export const readProgress = (saved: unknown, fresh: Progress): Progress => {
  if (!saved || typeof saved !== "object") return fresh;
  const fields = saved as Record<string, unknown>;
  const pick = <K extends keyof Progress>(key: K, ok: (v: unknown) => boolean): Progress[K] =>
    ok(fields[key]) ? (fields[key] as Progress[K]) : fresh[key];
  return {
    step: fields.welcomeBack === true ? "permissions" : stepOf(fields.step, fresh.step),
    languages: pick(
      "languages",
      (v) => Array.isArray(v) && v.length > 0 && v.every((x) => typeof x === "string"),
    ),
    welcomeBack: pick("welcomeBack", isBool),
    atLogin: pick("atLogin", (v) => v === null || isBool(v)),
    permissionsShown: pick("permissionsShown", isBool),
  };
};

const progressOf = (s: State): Progress => ({
  step: s.step,
  languages: s.languages,
  welcomeBack: s.welcomeBack,
  atLogin: s.atLogin,
  permissionsShown: s.permissionsShown,
});

/** The flow's store, starting at `initial`; `save` gets the whole progress after each change. */
export const createOnboardingStore = (initial: Progress, save: (progress: Progress) => void) =>
  createStore<State>()((set, get) => {
    const change = (patch: Partial<State>) => {
      set(patch);
      save(progressOf(get()));
    };
    return {
      ...initial,
      cameBack: initial.welcomeBack,
      model: null,
      voice: null,
      otherLanguages: false,
      greeted: false,
      set: change,
      next: (steps) => {
        const i = steps.indexOf(get().step);
        if (i < steps.length - 1) change({ step: steps[i + 1], cameBack: false });
      },
      back: (steps) => {
        const i = steps.indexOf(get().step);
        if (i > 0) change({ step: steps[i - 1], cameBack: false });
      },
    };
  });

export type OnboardingStore = ReturnType<typeof createOnboardingStore>;
