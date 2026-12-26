// Settings (settings.html): a sidebar of pages and the open page's groups. Each page answers one
// question, which is its first sentence. The page opened first is the address's fragment; the app opens
// another with the `settings.page` event (docs/code/bridge.md, "Settings").
import React, { useCallback, useEffect, useRef, useState } from "react";
import ReactDOM from "react-dom/client";
import { useStore } from "zustand";
import "./App.css";
import { CannotStart } from "./CannotStart";
import { bridge } from "./host";
import { speak } from "./language";
import type { AppInfo, ConfigView } from "./onboarding/app";
import { useLanguage } from "./Words";
import { SettingsAppProvider } from "./settings/app";
import { NotRunning, Waiting } from "./settings/Bars";
import { show } from "./settings/Search";
import { Sidebar } from "./settings/Sidebar";
import { createSettingsStore, pageOf, rowOf, type Page, type SessionView, type SettingsStore, type SettingsView } from "./settings/state";
import { onSignedIn, setSignIn } from "./signIn";
import { words } from "./settings/ui";
import { General } from "./settings/pages/General";
import { Team } from "./settings/pages/Team";
import { Memory } from "./settings/pages/Memory";
import { Models } from "./settings/pages/Models";
import { Policies } from "./settings/pages/Policies";
import { Voice } from "./settings/pages/Voice";
import { Safety } from "./settings/pages/Safety";
import { Appearance } from "./settings/pages/Appearance";
import { History } from "./settings/pages/History";
import { Storage } from "./settings/pages/Storage";
import { Advanced } from "./settings/pages/Advanced";
import { Debug } from "./settings/pages/Debug";

const PAGES: Record<Page, React.FC> = { general: General, team: Team, models: Models, policies: Policies, memory: Memory, voice: Voice, safety: Safety, appearance: Appearance, history: History, storage: Storage, advanced: Advanced, debug: Debug };

const Root: React.FC<{ info: AppInfo; first: { config: ConfigView; settings: SettingsView; session: SessionView }; store: SettingsStore }> = ({
  info,
  first,
  store,
}) => {
  const [config, setConfig] = useState(first.config);
  const [settings, setSettings] = useState(first.settings);
  const [session, setSession] = useState<SessionView>(first.session);
  const page = useStore(store, (s) => s.page);
  const scroller = useRef<HTMLElement>(null);

  const refresh = useCallback(async () => {
    const [c, s] = await Promise.all([bridge.call<ConfigView>("config.get"), bridge.call<SettingsView>("settings.get")]);
    setConfig(c);
    setSettings(s);
  }, []);
  useEffect(() => bridge.on<SessionView>("session.changed", setSession), []);
  // A setting changed outside the window: in the menu, on her bubbles or on the card.
  useEffect(() => bridge.on("settings.changed", () => void refresh()), [refresh]);
  // Or in the file, by hand: seen when the user comes back to the window.
  useEffect(() => {
    const again = () => void refresh();
    window.addEventListener("focus", again);
    return () => window.removeEventListener("focus", again);
  }, [refresh]);
  useLanguage();
  // What the app says itself is in the new language too.
  useEffect(
    () =>
      bridge.on("language.changed", () => {
        void refresh();
        void bridge.call<SessionView>("session.get").then(setSession);
      }),
    [refresh],
  );
  // The plan's usual model joins the list, as a key's does.
  useEffect(
    () =>
      onSignedIn(() => {
        store.getState().tested("chatgpt", null);
        bridge.call("config.addModel", { provider: "chatgpt" }).then(refresh, (e) => setSignIn({ state: "failed", detail: words(e) }));
      }),
    [refresh, store],
  );
  // A block: newer browsers' scrollTo returns a promise, which an effect must not return.
  useEffect(() => {
    scroller.current?.scrollTo({ top: 0 });
  }, [page]);

  useEffect(() => void (document.documentElement.dataset.text = settings.values.text_size), [settings.values.text_size]);

  const Shown = PAGES[page];
  return (
    <SettingsAppProvider value={{ info, config, settings, session, refresh, store }}>
      <div className="flex h-screen cursor-default select-none flex-col bg-background font-ui text-text">
        <NotRunning />
        <div className="flex flex-1 overflow-hidden">
          <Sidebar page={page} onPage={(p) => store.getState().go(p)} />
          <main ref={scroller} className="relative flex min-w-0 flex-1 flex-col overflow-y-auto">
            {/* Remounted per page: each reads what it shows when it opens. */}
            <div key={page} className="mx-auto flex w-full max-w-[820px] flex-col gap-[20px] px-6 pt-5 pb-10">
              <Shown />
            </div>
          </main>
        </div>
        <Waiting />
      </div>
    </SettingsAppProvider>
  );
};

const start = async () => {
  const store = createSettingsStore(pageOf(location.hash));
  const showRow = (at: string) => {
    const row = rowOf(at);
    if (row) show(row);
  };
  bridge.on<{ page: string }>("settings.page", ({ page }) => {
    store.getState().go(pageOf(page));
    showRow(page);
  });
  const [, info, config, settings, session] = await Promise.all([
    speak("titles.settings"),
    bridge.call<AppInfo>("app.info"),
    bridge.call<ConfigView>("config.get"),
    bridge.call<SettingsView>("settings.get"),
    bridge.call<SessionView>("session.get"),
  ]);
  ReactDOM.createRoot(document.getElementById("root")!).render(
    <React.StrictMode>
      <Root info={info} first={{ config, settings, session }} store={store} />
    </React.StrictMode>,
  );
  showRow(location.hash);
};

start().catch((error) =>
  ReactDOM.createRoot(document.getElementById("root")!).render(
    <CannotStart error={error} onShowFile={() => void bridge.call("files.reveal", { name: "config" })} />,
  ),
);
