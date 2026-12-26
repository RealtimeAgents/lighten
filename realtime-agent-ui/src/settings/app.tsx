// What every page of Settings reads from the app: its info, the configuration (`config.get`), the
// settings (`settings.get`) and the session (`session.get`), and the window's store; and how a
// page changes one of the settings.
import React, { createContext, useContext, useState } from "react";
import { useStore } from "zustand";
import { bridge } from "../host";
import type { AppInfo, ConfigView } from "../onboarding/app";
import type { SessionView, SettingValues, SettingsStore, SettingsView } from "./state";
import { saySaved, words } from "./ui";

interface SettingsApp {
  info: AppInfo;
  config: ConfigView;
  settings: SettingsView;
  session: SessionView;
  /** Reads the configuration and the settings again, after a change. */
  refresh: () => Promise<void>;
  store: SettingsStore;
}

const Context = createContext<SettingsApp | null>(null);

export const SettingsAppProvider: React.FC<{ value: SettingsApp; children: React.ReactNode }> = ({ value, children }) => (
  <Context.Provider value={value}>{children}</Context.Provider>
);

export const useSettingsApp = (): SettingsApp => {
  const app = useContext(Context);
  if (!app) throw new Error("useSettingsApp outside Settings");
  return app;
};

type State = ReturnType<SettingsStore["getState"]>;

/** The window's store, as React state. */
export const useSettingsState = <T,>(selector: (s: State) => T): T => useStore(useSettingsApp().store, selector);

/** The configuration's hot keys, by name: those of docs/code/bridge.md and any a later build adds, each with its
 * keys, or null where it has none. */
export const hotkeysOf = (config: ConfigView): Record<string, string | null> => config.hotkeys as unknown as Record<string, string | null>;

/** Saves one setting, or puts its default back, and says whether the app took it; what it refused
 * is kept for the setting's row. */
export const useSetting = <Name extends keyof SettingValues>(name: Name) => {
  const { settings, refresh } = useSettingsApp();
  const [problem, setProblem] = useState<string | null>(null);
  const run = async (method: string, params: () => object | Promise<object>) => {
    try {
      await bridge.call(method, { name, ...(await params()) });
      setProblem(null);
      await refresh();
      saySaved(name);
      return true;
    } catch (e) {
      setProblem(words(e));
      return false;
    }
  };
  return {
    value: settings.values[name],
    fallback: settings.defaults[name],
    problem,
    set: (value: SettingValues[Name]) => run("settings.set", () => ({ value })),
    /** Saves a change to one part of it, made to what the app has now: the file may have changed
     * since the page read it. */
    edit: (part: (now: SettingValues[Name]) => SettingValues[Name]) =>
      run("settings.set", async () => ({ value: part((await bridge.call<SettingsView>("settings.get")).values[name]) })),
    /** The user typed the value back that is there: what was refused before is over. */
    clear: () => setProblem(null),
    reset: () => run("settings.reset", () => ({})),
  };
};

/** A setting that is on or off: the switch and the reset of its row. */
export const useSwitch = (name: { [K in keyof SettingValues]: SettingValues[K] extends boolean ? K : never }[keyof SettingValues]) => {
  const s = useSetting(name);
  return {
    on: s.value,
    // A switch is put back by itself.
    row: { id: name, problem: s.problem, ...(typeof s.fallback !== "boolean" && { onReset: s.reset, isDefault: false }) },
    toggle: { checked: s.value, onChange: s.set, ariaLabelledBy: `${name}-title` },
  };
};
