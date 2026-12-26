// The two bars of Settings, each there only while it has something to say: over the page, why
// nothing runs, with the button that starts it; under it, that a change waits for a task to end or
// for a pause in Live, with the button that applies it now.
import React, { useState } from "react";
import { bridge } from "../host";
import { t } from "../i18n";
import { Button } from "../ui";
import { useSettingsApp } from "./app";
import { words } from "./ui";

const useStart = () => {
  const [problem, setProblem] = useState<string | null>(null);
  return { problem, start: () => bridge.call("session.restart").then(() => setProblem(null), (e) => setProblem(words(e))) };
};

const barClass = "flex items-center justify-between gap-4 bg-warning-wash px-5 py-[9px] text-small leading-[19px]";

export const NotRunning: React.FC = () => {
  const { session } = useSettingsApp();
  const { problem, start } = useStart();
  if (session.running) return null;
  return (
    <div role="alert" data-testid="not-running" className={`${barClass} border-b border-line`}>
      <span className="min-w-0 select-text wrap-anywhere">
        <b className="font-semibold">{t("bars.not_running")}</b> {problem ?? session.problem}
      </span>
      <Button onClick={start} className="shrink-0">
        {t("bars.start")}
      </Button>
    </div>
  );
};

export const Waiting: React.FC = () => {
  const { waiting } = useSettingsApp().session;
  const { problem, start } = useStart();
  if (!waiting) return null;
  return (
    <div role="status" data-testid="waiting" className={`${barClass} border-t border-line`}>
      <span className="min-w-0">
        <b className="font-semibold">{t(`bars.${waiting}_until`)}</b> <span className="text-ink-2">{problem ?? t(`bars.${waiting}_now`)}</span>
      </span>
      <Button variant="outline" onClick={start} className="shrink-0">
        {t("bars.apply")}
      </Button>
    </div>
  );
};
