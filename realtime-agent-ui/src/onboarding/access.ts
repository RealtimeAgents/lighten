// What this Mac calls the permissions, and how one is given on it (`app.info`, docs/code/bridge.md). Apple has
// renamed the one that lets an app click and type twice (access.json, by the version it came with),
// and since macOS 27.3 an app has no switch in its list any more: the user adds it with +, and says
// whether it may control everything or only some apps. The words of System Settings come from the
// system itself, in the language System Settings speaks, which need not be this page's; where it
// gives none, they are the page's own.
import { createStore } from "zustand/vanilla";
import { bridge } from "../host";
import { t, type Key } from "../i18n";
import { system } from "../system";
import type { PermissionName } from "./usePermissions";
import VERSIONS from "./access.json";

/** The names and buttons of System Settings that the steps speak of (`settings_words` of `app.info`). */
type Word = "accessibility" | "screen_recording" | "recent" | "choose_app" | "whole" | "some" | "ok" | "allow";

interface Mac {
  version: string;
  words: Partial<Record<Word, string>>;
}

const mac = createStore<Mac>()(() => ({ version: "0", words: {} }));

/** Asks the app once what the system says of itself. */
export const readAccess = async (): Promise<void> => {
  const { system_version, settings_words } = await bridge.call<{ system_version?: string; settings_words?: Mac["words"] }>("app.info");
  mac.setState({ version: system_version ?? "0", words: settings_words ?? {} });
};

/** Whether `version` ("27.3.1") is `from` ("27.3") or a later one. */
export const since = (version: string, from: string): boolean => {
  const [have, need] = [version, from].map((v) => v.split(".").map(Number));
  const at = need.findIndex((n, i) => n !== (have[i] ?? 0));
  return at < 0 || (have[at] ?? 0) > need[at];
};

const row = () => VERSIONS.find(({ from }) => since(mac.getState().version, from))!;

/** An app is added to the list with +, and has no switch in it. */
export const isAdded = (): boolean => row().added === true;

const word = (name: Word): string => mac.getState().words[name] ?? t(`access.${name}` as Key);

/** The permission as System Settings names it on this Mac. */
export const systemName = (name: PermissionName): string => {
  if (name !== "accessibility" && name !== "screen_recording") return t(`permissions.${name}`);
  return mac.getState().words[name] ?? t(`access.name_${row()[name]}` as Key);
};

/** Turned on in System Settings, the app may have to open again to see it: macOS says so of Screen Recording,
 * and of what was refused before (reopening.ts). No other system does. */
export const takesReopening = (name: PermissionName, asking: boolean): boolean =>
  !system.words && (name === "screen_recording" || ((name === "microphone" || name === "speech_recognition") && !asking));

/** What there is to do for `name` in System Settings, step by step. `asking`: macOS's own question is up. */
export const stepsFor = (name: PermissionName, asking: boolean): string[] => {
  const hears = name === "microphone" || name === "speech_recognition";
  if (hears && asking) return [t("system.asks_to_hear")];
  if (hears && !takesReopening(name, asking)) return [t("system.turn_on")];
  if (name === "accessibility" && isAdded())
    return [
      t("access.add", { recent: word("recent"), choose_app: word("choose_app") }),
      t("access.take_whole", { whole: word("whole"), some: word("some") }),
      t("access.confirm", { ok: word("ok"), allow: word("allow") }),
    ];
  return [asking && t("access.asks"), t("access.switch_on"), takesReopening(name, asking) && t("access.quit_and_reopen")].filter((step) => step !== false);
};
