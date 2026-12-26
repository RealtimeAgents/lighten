// The speech models as `speech.models` gives them, and their downloads as `speech.download` events
// report them (docs/code/bridge.md). A download goes on while the rest of the setup does, so its state lives
// here, outside any one step.
import { createStore } from "zustand/vanilla";
import { useStore } from "zustand";
import { bridge } from "../host";
import { t } from "../i18n";

export interface SpeechModel {
  id: string;
  name: string;
  description: string;
  size_mb: number;
  /** The same to the byte, and how much of it an earlier download left. */
  bytes: number;
  part_bytes: number;
  downloaded: boolean;
  /** It is being downloaded now. */
  under_way: boolean;
  /** Error rate in percent for each chosen language the model covers. */
  errors: Record<string, number>;
  /** Seconds that 30 s of speech takes to come out as text. */
  wait_s?: number;
  /** Chosen languages it does not cover. */
  missing: string[];
  /** Those it covers and often gets wrong. */
  weak: string[];
}

export type PickRole = "recommended" | "faster" | "accurate";

export interface SpeechList {
  /** How much room the disk has for one; null where the system does not say. */
  free_bytes: number | null;
  models: SpeechModel[];
  /** Each covers every chosen language; none where no model does. */
  picks: Partial<Record<PickRole, string>>;
}

/** What stays free beside a model: the system and the other apps go on needing some. */
const SPARE_BYTES = 500e6;

/** Whether the disk has room for what is still to come of a model. */
export const hasRoom = (model: SpeechModel, { free_bytes }: SpeechList): boolean =>
  model.downloaded || model.under_way || free_bytes === null || model.bytes - model.part_bytes + SPARE_BYTES <= free_bytes;

/** For a disk that has no room for the one that was picked: the small one of the picks, or else the
 * smallest that knows every language and fits. */
export const smallerOne = (list: SpeechList): SpeechModel | undefined => {
  const fit = list.models.filter((m) => !m.missing.length && hasRoom(m, list));
  return fit.find((m) => m.id === list.picks.faster) ?? fit.sort((a, b) => a.bytes - b.bytes)[0];
};

/** How far a download is, in bytes. */
type Far = { done: number; total: number };

export type Download =
  | { state: "none" }
  | ({ state: "downloading" } & Far)
  | { state: "checking" }
  | { state: "ready" }
  /** The user stopped it, or the app quit; what is here stays. */
  | ({ state: "stopped" } & Far)
  /** What had come by then stays too. */
  | ({ state: "failed"; detail: string } & Far);

type Reported = { id: string; state: string; done?: number; total?: number; detail?: string };

/** The list the Speech step read last, for the later steps' names and download status. */
export const speechList = createStore<{ list: SpeechList | null }>()(() => ({ list: null }));

export const downloads = createStore<Record<string, Download>>()(() => ({}));

/** Those the user has just stopped, and how far each was: its last event says that it failed. */
const stopping = new Map<string, Far>();

bridge.on<Reported>("speech.download", ({ id, state, done = 0, total = 0, detail = "" }) => {
  const stopped = stopping.get(id);
  if (state !== "downloading") stopping.delete(id);
  const was = downloads.getState()[id];
  const far = was?.state === "downloading" ? { done: was.done, total: was.total } : { done: 0, total: 0 };
  const d: Download =
    state === "downloading" ? { state, done, total } : state === "checking" || state === "ready" ? { state } : stopped ? { state: "stopped", ...stopped } : { state: "failed", detail, ...far };
  downloads.setState({ [id]: d });
});

/** A model's download as reported, and until something is, as the list has it. */
export const useDownload = (model: SpeechModel | undefined): Download => {
  const reported = useStore(downloads, (s) => (model ? s[model.id] : undefined));
  if (reported) return reported;
  if (!model) return { state: "none" };
  if (model.downloaded) return { state: "ready" };
  const far = { done: model.part_bytes, total: model.bytes };
  return model.under_way ? { state: "downloading", ...far } : model.part_bytes ? { state: "stopped", ...far } : { state: "none" };
};

/** Stops a download that is so far; what is here of it stays. */
export const stopDownload = (id: string, { done, total }: Far) => {
  stopping.set(id, { done, total });
  return bridge.call("speech.cancel", { id });
};

/** Starts a download, or goes on with one that is so `far`; its progress comes as events. */
export const startDownload = (id: string, { done, total }: Far = { done: 0, total: 0 }) => {
  downloads.setState({ [id]: { state: "downloading", done, total } });
  return bridge.call("speech.download", { id }).catch((e: Error) => downloads.setState({ [id]: { state: "failed", detail: e.message, done, total } }));
};

/** The other ways than a model of the list: Apple's recognition, WhisperKit, OpenAI's, none. */
export const ENGINES = ["apple", "whisper", "openai", "off"] as const;
export type EngineId = (typeof ENGINES)[number];
export const isEngine = (id: string | null): id is EngineId => (ENGINES as readonly (string | null)[]).includes(id);

/** An engine's name in a word: whose it is, or that there is none. */
export const shortName = (id: EngineId): string => ({ apple: "Apple", whisper: "WhisperKit", openai: "OpenAI", off: t("engines.off") })[id];

/** The voice a file names: a model from the list for `local`, else the engine. */
export const voiceIdOf = (voice: { engine: string; model: string | null }): string | null =>
  voice.engine === "local" ? voice.model : isEngine(voice.engine) ? voice.engine : null;
