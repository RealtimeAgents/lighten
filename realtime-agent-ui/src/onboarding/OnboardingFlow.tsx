// Which steps this run shows, moving between them, finishing.
import React, { useEffect, useState } from "react";
import { useStore } from "zustand";
import { bridge } from "../host";
import { t } from "../i18n";
import { useApp, useOnboarding } from "./app";
import { flowSteps, STEP_ORDER } from "./store";
import { usePermissions } from "./usePermissions";
import { speechList, type SpeechList } from "./speech";
import { system } from "../system";
import { Welcome } from "./screens/Welcome";
import { Permissions } from "./screens/Permissions";
import { Model } from "./screens/Model";
import { Languages } from "./screens/Languages";
import { Speech } from "./screens/Speech";
import { Live } from "./screens/Live";
import { Done } from "./screens/Done";

/** The first-run setup. Progress is kept by the app, so a relaunch or quit resumes it. */
export const OnboardingFlow: React.FC = () => {
  const { store, config } = useApp();
  const state = useOnboarding((s) => s);
  const permissions = usePermissions(true);
  const list = useStore(speechList, (s) => s.list);
  /** The system would not start the app at login: the setup ends without that. */
  const [loginRefused, setLoginRefused] = useState(false);

  // The models' names for the last step, and how far a download is.
  useEffect(() => {
    bridge
      .call<SpeechList>("speech.models", { languages: store.getState().languages })
      .then((list) => speechList.setState({ list }))
      // A build without speech models: there is no download to show.
      .catch(() => {});
  }, []);

  // Once in the flow, the Permissions step stays in it.
  useEffect(() => {
    if (permissions.asks && !store.getState().permissionsShown) store.getState().set({ permissionsShown: true });
  }, [permissions.asks]);

  // The app opened again for what was given, and all of it is there: the setup goes on behind it.
  const goesOn = permissions.checked && !permissions.asks && state.welcomeBack;
  useEffect(() => {
    if (goesOn) store.getState().set({ step: STEP_ORDER[STEP_ORDER.indexOf("permissions") + 1], welcomeBack: false, permissionsShown: true });
  }, [goesOn]);

  if (!permissions.checked || goesOn) return null;

  const steps = flowSteps({
    permissionsNeeded: permissions.asks,
    welcomeBack: state.welcomeBack,
    permissionsShown: state.permissionsShown,
    live: system.has.live,
  });
  const step = steps.includes(state.step) ? state.step : steps[0];
  const progress = { index: steps.indexOf(step), count: steps.length };
  const onward = () => state.next(steps);
  const back = () => state.back(steps);
  const recogniser = list?.models.find((m) => m.id === config.voice.model);

  const finish = async (task?: string) => {
    if (state.atLogin !== null && !loginRefused)
      await bridge.call("login.set", { on: state.atLogin }).catch((e: Error) => {
        setLoginRefused(true);
        throw new Error(t("setup.login_refused", { why: e.message.replace(/[.。]$/, "") }));
      });
    await bridge.call("setup.finish", task ? { task } : {});
  };

  switch (step) {
    case "welcome":
      return <Welcome progress={progress} onContinue={onward} />;
    case "permissions":
      return <Permissions permissions={permissions} progress={progress} onBack={back} onContinue={onward} />;
    case "model":
      return <Model progress={progress} onBack={back} onContinue={onward} />;
    case "languages":
      return <Languages progress={progress} onBack={back} onContinue={onward} />;
    case "speech":
      return <Speech progress={progress} permissions={permissions} onBack={back} onContinue={onward} />;
    case "live":
      return <Live progress={progress} onBack={back} onContinue={onward} />;
    case "done":
      return <Done progress={progress} permissions={permissions} model={recogniser} onBack={back} onDone={finish} />;
  }
};
