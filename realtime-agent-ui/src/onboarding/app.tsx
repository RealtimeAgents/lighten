// What every step reads from the app: its info, the configuration as `config.get` gives it, and
// the flow's store.
import React, { createContext, useContext } from "react";
import { useStore } from "zustand";
import type { Keys } from "../KeyField";
import type { Servers } from "../server";
import type { KeyOf } from "../KeyPage";
import type { OnboardingStore, Provider } from "./store";

export interface AppInfo {
  platform: string;
  version: string;
  preferred_languages: string[];
}

/** `config.get` (docs/code/bridge.md). */
export interface ConfigView extends Keys {
  languages: string[] | null;
  provider: Provider | null;
  model: string | null;
  /** The model each account starts with. */
  first_models: Record<Provider, { title: string }>;
  /** Whether somebody is signed in to ChatGPT, and whether the key of each provider is kept. */
  signed_in: Record<Provider | "speech", boolean>;
  /** The servers whose address the user gives, and the models there are on such: the file's name, and the server's. */
  servers: Servers;
  own_models: { name: string; model: string }[];
  voice: { engine: string; model: string | null };
  /** Null for one without keys. */
  hotkeys: { start: string; talk: string; stop: string | null; card: string | null };
  /** The models the setup offers Live with, each with whose it is and what talking with it costs, and
   * whose the one is that it talks with now. */
  live: { account: KeyOf; offers: { account: KeyOf; title: string; costs: string }[] };
}

interface App {
  info: AppInfo;
  config: ConfigView;
  /** Reads the configuration again, after a change. */
  refresh: () => Promise<void>;
  store: OnboardingStore;
}

export const AppContext = createContext<App | null>(null);

export const useApp = (): App => {
  const app = useContext(AppContext);
  if (!app) throw new Error("useApp outside the app");
  return app;
};

type State = ReturnType<OnboardingStore["getState"]>;

/** The flow's store, as React state. */
export const useOnboarding = <T,>(selector: (s: State) => T): T => useStore(useApp().store, selector);

export const AppProvider: React.FC<{ value: App; children: React.ReactNode }> = ({ value, children }) => (
  <AppContext.Provider value={value}>{children}</AppContext.Provider>
);
