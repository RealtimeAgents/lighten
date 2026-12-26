// Settings' state: which page is open and the last connection tests; and what the pages show of the
// app's answers (docs/code/bridge.md, "Settings").
import { createStore } from "zustand/vanilla";
import { dollars, language, MODELS_LANGUAGE, numeral, t, wordFor } from "../i18n";
import type { KeyOf } from "../KeyPage";
import { troubleOf, type Asked, type Tried } from "../trouble";
import type { Standing } from "../standing";

export const PAGES = ["general", "team", "models", "policies", "memory", "voice", "safety", "appearance", "history", "storage", "advanced", "debug"] as const;
export type Page = (typeof PAGES)[number];

/** The pages of earlier builds that are gone, and where what they had is now: whoever opens one by name still gets there. */
const MOVED: Record<string, Page> = { control: "general", privacy: "safety", about: "general" };

/** The page an address's fragment names ("#history", or "#general/update" at one of its rows); General for any other. */
export const pageOf = (hash: string): Page => {
  const [name] = hash.replace(/^#/, "").split("/");
  return (PAGES as readonly string[]).includes(name) ? (name as Page) : (MOVED[name] ?? "general");
};

/** The row it names behind the page. */
export const rowOf = (hash: string): string | undefined => hash.split("/")[1];

/** `settings.get`. */
export interface SettingsView {
  values: SettingValues;
  defaults: SettingValues;
  pre_authorized: boolean;
  /** The displays there are now, by the names the system has for them, the main one first. */
  displays: string[];
  /** The file says itself what is captured, by a number or a window; it goes before `values.display`. */
  captures_by_hand: boolean;
  app_names: Record<string, string>;
  models: ConfiguredModel[];
  /** Those of `models` the user added: a server's of their own, and decision models. */
  added: AddedModel[];
  /** Null for one that has no keys until the user gives it some. */
  hotkey_defaults: Record<string, string | null>;
  files: { config: string; records: string | null; keys: "keychain" | "file"; keys_place: string; tools: string; /** The app's own program, where other programs can use it through MCP. */ program?: string | null };
}

/** An agent with its model. A team that says the next step itself has none, but its title. */
export interface AgentOf {
  name: string;
  model: string | null;
  title?: string | null;
}

export interface ConfiguredModel {
  /** What the configuration calls it, which no page shows. */
  name: string;
  /** Its real name. */
  title: string;
  provider: string;
  model: string;
}

/** The models' real names by the configuration's. */
export const titlesOf = (models: ConfiguredModel[]): Record<string, string> => Object.fromEntries(models.map((m) => [m.name, m.title]));

/** A model the user added in Settings. */
export interface AddedModel {
  name: string;
  /** How its server is spoken with: one of `formats` or `checks` of `Servers`. */
  provider: string;
  address: string;
  /** Its server's name for it. */
  model: string;
  pictures: boolean;
  /** Where a decision model's yes and no begin, from 0 to 1; null for one that writes. */
  thresholds: { yes: number; no: number } | null;
  /** What it does now, by the names of the choices it is picked in. */
  uses: string[];
  /** Dollars for a million tokens, when the user gave them. */
  prices: { input: number; output: number } | null;
  /** Whether its key is kept; null for one that is asked without. */
  key: boolean | null;
}

/** Whether a model of this provider only decides: it can answer yes/no checks and do nothing else. */
export const decides = (provider: string): boolean => ["openai_decisions", "openrouter_decisions", "systemone"].includes(provider);

export interface SettingValues {
  /** The most pixels, width and height, of the picture of the screen the models get. */
  max_image: [number, number];
  /** The language the app speaks, by its tag; null for the system's. */
  language: string | null;
  /** What all tasks together may cost in a day; null when the file sets none. */
  budget_usd: number | null;
  confirm_timeout_s: number;
  excluded_apps: string[];
  /** The display it works on, by its name; null for the one the user's window is on. */
  display: string | null;
  mcp: boolean;
  /** What is typed into a terminal counts as the user's own word: a yes before an action, and after Stop. */
  terminal_answers: boolean;
  /** The app asks once a day whether there is a newer version of it. */
  look_for_updates: boolean;
  /** iPhones that were paired may watch this Mac and give tasks. */
  phone: boolean;
  /** The display does not sleep while a phone shows it. */
  phone_keep_awake: boolean;
  /** When the avatar is on the screen: always, as the user's way in; only with the progress card; or never. */
  avatar_shown: AvatarShown;
  /** The blue cursor. */
  cursor: boolean;
  /** How large the letters are, here and on the card. */
  text_size: TextSize;
  avatar_size: AvatarSize;
  /** The folder of the avatar's Live2D model; null for the one the app comes with. */
  avatar_model: string | null;
  /** The progress card shows its steps under its head; folded, its head and the answer. */
  card_expanded: boolean;
  card_time: boolean;
  /** The panel under her stays on the screen when no task runs, and holds the task input, the app's words and its questions. Off, the card is there only with a task, and those show under the menu bar. */
  card_idle: boolean;
  /** The bubbles of her menu, in order: items by name, and tasks of the user's. */
  bubbles: Bubble[];
  /** What a press of Talk does, of her bubble or of the hot key: held it listens while held and tapped until the next press; or only the one, or only the other. */
  talk_mode: TalkMode;
  /** The questions before an action that can be switched off: quitting an app, or closing a window that would lose something. */
  ask_quit_close: boolean;
  /** Return or a paste in a terminal. */
  ask_terminal: boolean;
  /** Command-Delete in Finder. */
  ask_finder_delete: boolean;
  /** A control whose name says remove, install, move and the like. */
  ask_change_words: boolean;
  /** It presses buttons without the real pointer when it can; off, it always uses the pointer. */
  act_in_background: boolean;
  /** A click that needs the real pointer takes it for a moment and puts it back. */
  borrow_pointer: boolean;
  /** The most seconds a task that goes on by itself waits for the user, after a pause or a question. */
  persistent_pause_s: number;
  /** The user is asked before a policy is written, and before one that is over is kept. */
  policies_ask_to_write: boolean;
  policies_ask_to_keep: boolean;
  /** Whoever writes one is told of those that are kept. */
  /** Tasks are told of what is remembered of the user, and may add to it. */
  memory: boolean;
  /** A model may propose something to remember at the end of a task, and the user is asked. */
  memory_ask: boolean;
  /** Records are deleted after this many days, or once they are larger than this together; 0 keeps them. */
  records_keep_days: number;
  records_max_mb: number;
  /** The screenshots each action was decided and judged on are kept with the records. */
  save_frames: boolean;
  /** The command-line agents a task may hand work to. */
  cli_agents: CliAgent[];
  /** The user is asked before each job of one. */
  cli_agents_ask: boolean;
  /** Jobs on web pages in a browser nobody sees. */
  browser: boolean;
}

/** A command-line agent: how it is called and started, and which of those the app knows it is, by its
 * `id`. What else the file says of one, by hand, is kept as it is. */
export interface CliAgent {
  name: string;
  command: string;
  kind?: string;
}

/** One of the bubbles around her: an item of the app's, or a task of the user's, run as typed. */
export type Bubble = "type" | "talk" | "menu" | "stop" | "settings" | "history" | "card" | "live" | "persistent" | { label: string; task: string };

export type TalkMode = "hold_or_tap" | "hold" | "tap";
export type TextSize = "small" | "medium" | "large" | "largest";
export type AvatarSize = "small" | "medium" | "large";
export type AvatarShown = "always" | "while_running" | "never";

/** `appearance.get`: whether this build can show a Live2D avatar, and the name of the one it comes with,
 * in one language or by the tags of several. */
export interface AppearanceView {
  live2d: boolean;
  bundled: string | Record<string, string> | null;
  /** The program of the figure that is chosen, when somebody wrote one: what it says now, by its hash,
   * whether the user said yes to that, and whether they had said yes to another. */
  figure?: { hash: string; allowed: boolean; changed: boolean } | null;
}

/** `session.get`, and the `session.changed` event. */
export interface SessionView {
  running: boolean;
  problem: string | null;
  unregistered: string[];
  /** Changes wait for this to end: a task that runs, or Live, which is on. Null when none waits:
   * the app starts the session again by itself after a change. */
  waiting: "task" | "live" | null;
  /** The task under way and the two switches, as the core says; null while no session runs. */
  standing: Standing | null;
}

/** `model.test`. */
export interface TestResult extends Tried {
  /** The configured model that was asked. */
  model: string;
}

/** A provider whose key or sign-in is kept. */
export type Account = KeyOf | "chatgpt";
/** What a connection is tested for: an account, or one of the models the user added. */
export type Tested = Account | `model ${string}`;
export type Tests = Partial<Record<Tested, TestResult | null>>;

interface State {
  page: Page;
  /** The last connection tests in this window; null once the key or the model was changed. */
  tests: Tests;
  go: (page: Page) => void;
  tested: (tested: Tested, result: TestResult | null) => void;
}

export const createSettingsStore = (page: Page) =>
  createStore<State>()((set) => ({
    page,
    tests: {},
    go: (to) => set({ page: to }),
    tested: (tested, result) => set((s) => ({ tests: { ...s.tests, [tested]: result } })),
  }));

export type SettingsStore = ReturnType<typeof createSettingsStore>;

/** The picture sizes Settings offers, the default first; any other is the user's own. Smaller pictures cost fewer
 * tokens and reach the model's first word sooner; small text is read on a close-up. */
export const PICTURE_SIZES: { size: [number, number]; note: "common.recommended" | "picture.sharper" | "picture.faster" }[] = [
  { size: [1024, 768], note: "common.recommended" },
  { size: [1366, 768], note: "picture.sharper" },
  { size: [960, 600], note: "picture.faster" },
];

/** The offered size a picture size is, by its place in PICTURE_SIZES; "custom" for any other. */
export const pictureChoice = (size: [number, number]): number | "custom" => {
  const at = PICTURE_SIZES.findIndex((p) => p.size[0] === size[0] && p.size[1] === size[1]);
  return at < 0 ? "custom" : at;
};

/** Whether a value is its default, as JSON: the reset has nothing to do then. */
export const isDefault = (value: unknown, fallback: unknown): boolean => JSON.stringify(value) === JSON.stringify(fallback);

/** What a limit's field holds: none when it is empty or 0, else the number typed. What is no number
 * goes to the app as it is, which refuses it and says why. */
export const typedLimit = (text: string): number | string | null => {
  const typed = Number(text);
  return Number.isNaN(typed) ? text : typed || null;
};

/** `phone.get`: the phones that are paired, and the code that pairs one more, while it is shown. */
export interface PhonesView {
  /** Why no phone can connect though the switch is on. */
  problem: string | null;
  /** `paired` is in seconds since 1970. */
  phones: { id: string; name: string; paired: number; connected: boolean }[];
  /** `picture` is a QR code with the same, one pixel to a module; `ends` is in seconds since 1970. */
  code: { text: string; picture: string; ends: number } | null;
  /** This Mac's own, on the networks it is in. */
  addresses: string[];
  port: number;
}

/** How long is left, as "4:07". */
export const leftWords = (seconds: number): string => {
  const whole = Math.max(0, Math.ceil(seconds));
  return `${Math.floor(whole / 60)}:${String(whole % 60).padStart(2, "0")}`;
};

/** What a connection test said. */
export const testWords = (test: TestResult, asked: Asked): string => {
  if (test.ok) return t("test.connected", { seconds: numeral(test.ms / 1000, 1) });
  const { title, line } = troubleOf(test, asked);
  return t("meta.named", { name: title, value: line });
};

/** A task of `history.list`. */
export interface HistoryTask {
  id: string;
  text: string;
  outcome: "done" | "denied" | "unanswered" | "failed" | "running" | "stopped";
  /** Seconds since 1970. */
  started: number;
  seconds: number;
  cost_usd: number | null;
  /** What its models read and wrote, where their providers said. */
  input_tokens?: number;
  output_tokens?: number;
  /** The team that did it, and how many times its models were asked. */
  team?: { name: string; title?: string };
  rounds?: number;
  /** How long it waited for the user's answers, and the models that worked on it, as the configuration calls them. */
  waited_s?: number;
  models?: string[];
}

/** The tasks by the day they began on, the newest first. `day` is that day's first moment. */
export const groupByDay = (tasks: HistoryTask[]): { day: Date; tasks: HistoryTask[] }[] => {
  const groups: { day: Date; tasks: HistoryTask[] }[] = [];
  for (const task of [...tasks].sort((a, b) => b.started - a.started)) {
    const day = new Date(task.started * 1000);
    day.setHours(0, 0, 0, 0);
    if (groups[groups.length - 1]?.day.getTime() !== day.getTime()) groups.push({ day, tasks: [] });
    groups[groups.length - 1].tasks.push(task);
  }
  return groups;
};

/** What a day is called: today, yesterday, or its date, with the year where that is another. */
export const dayWords = (day: Date, now: Date): string => {
  const ago = (days: number) => new Date(now.getFullYear(), now.getMonth(), now.getDate() - days).getTime();
  if (day.getTime() === ago(0)) return t("history.today");
  if (day.getTime() === ago(1)) return t("history.yesterday");
  return day.toLocaleDateString(language(), { month: "long", day: "numeric", ...(day.getFullYear() !== now.getFullYear() && { year: "numeric" }) });
};

/** "0.8 s", "12 s", "2 min 5 s", "1 h 3 min". */
export const duration = (seconds: number): string => {
  if (seconds < 10) return t("time.seconds", { s: numeral(seconds, 1) });
  const s = Math.round(seconds);
  if (s < 60) return t("time.seconds", { s });
  if (s < 3600) return s % 60 ? t("time.minutes_seconds", { m: Math.floor(s / 60), s: s % 60 }) : t("time.minutes", { m: s / 60 });
  const m = Math.round(s / 60);
  return m % 60 ? t("time.hours_minutes", { h: Math.floor(m / 60), m: m % 60 }) : t("time.hours", { h: m / 60 });
};

/** "$0.13"; "under 1 cent" below that; nothing when it cost nothing, or nobody said. */
export const cost = (usd: number | null): string => (!usd ? "" : usd < 0.01 ? t("history.under_a_cent") : dollars(usd));

/** The same as exactly as it is known: "$0.0042". */
export const exactCost = (usd: number | null): string => (!usd ? "" : usd < 0.000001 ? cost(usd) : dollars(usd, 0, 6));

/** What became of an action, in words. What was different after it is told as the model was told,
 * which is in English: a page in another language only says whether something was. `by_end`: the task's
 * end took it back, whatever reason the gate gives. */
export const actionResult = (step: { status: string | null; reason: string | null; changed: boolean | null; effect?: string | null; by_end?: boolean }): string => {
  if (step.effect && language() === MODELS_LANGUAGE) return step.effect.charAt(0).toUpperCase() + step.effect.slice(1);
  if (step.status === "applied") return t(step.changed === true ? "history.changed" : step.changed === false ? "history.same" : "history.done");
  const what = step.status ? wordFor("statuses", step.status) ?? step.status : t("history.no_result");
  const why = step.by_end ? t("cuts.ended") : step.reason && reasonWords(step.reason);
  return why ? t("meta.named", { name: what, value: why }) : what;
};

/** Why the gate did not run an action, by the reason's name, in words for the user. */
export const reasonWords = (reason: string): string => wordFor("reasons", reason) ?? reason.replace(/_/g, " ");
