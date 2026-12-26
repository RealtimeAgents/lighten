import React, { useCallback, useEffect, useState } from "react";
import ReactDOM from "react-dom/client";
import "./App.css";
import { CannotStart } from "./CannotStart";
import { bridge } from "./host";
import { speak } from "./language";
import { AppProvider, type AppInfo, type ConfigView } from "./onboarding/app";
import { OnboardingFlow } from "./onboarding/OnboardingFlow";
import { onSignedIn } from "./signIn";
import { useLanguage } from "./Words";
import { createOnboardingStore, freshProgress, readProgress, suggestedLanguages, type OnboardingStore } from "./onboarding/store";

const Root: React.FC<{ info: AppInfo; first: ConfigView; store: OnboardingStore }> = ({ info, first, store }) => {
  const [config, setConfig] = useState(first);
  const refresh = useCallback(async () => setConfig(await bridge.call<ConfigView>("config.get")), []);
  useEffect(() => onSignedIn(() => void refresh()), [refresh]);
  useLanguage();
  // What the app says itself is in the new language too.
  useEffect(() => bridge.on("language.changed", () => void refresh()), [refresh]);
  return (
    <AppProvider value={{ info, config, refresh, store }}>
      <OnboardingFlow />
    </AppProvider>
  );
};

const start = async () => {
  const [, info, config, saved] = await Promise.all([
    speak("titles.setup"),
    bridge.call<AppInfo>("app.info"),
    bridge.call<ConfigView>("config.get"),
    bridge.call<{ progress: unknown }>("progress.get"),
  ]);
  const fresh = freshProgress(config.languages ?? suggestedLanguages(info.preferred_languages));
  const store = createOnboardingStore(readProgress(saved.progress, fresh), (progress) => {
    void bridge.call("progress.set", { progress });
  });
  ReactDOM.createRoot(document.getElementById("root")!).render(
    <React.StrictMode>
      <Root info={info} first={config} store={store} />
    </React.StrictMode>,
  );
};

start().catch((error) => ReactDOM.createRoot(document.getElementById("root")!).render(<CannotStart error={error} />));
