// The version, and a newer one: at the end of the General page.
import React, { useEffect, useState } from "react";
import { bridge } from "../host";
import { t } from "../i18n";
import type { Download } from "../onboarding/speech";
import { Button, ProgressLine, Switch } from "../ui";
import { downloadWords } from "../voice/VoiceChoices";
import { useSettingsApp, useSwitch } from "./app";
import { Link, SettingRow, SettingsGroup, words } from "./ui";

/** `update.get`, and the `update.changed` event. */
interface UpdateView {
  /** The newer version there is; null when none is known. */
  newer: string | null;
  /** The app puts it in place itself; else its page is opened. */
  installs: boolean;
  /** How far it is, as a download says it; `waiting` for the task to be over. */
  step: Extract<Download, { state: "downloading" | "checking" | "failed" }> | { state: "waiting" } | null;
}

export const About: React.FC = () => {
  const { info } = useSettingsApp();
  const byItself = useSwitch("look_for_updates");
  const [update, setUpdate] = useState<UpdateView>({ newer: null, installs: false, step: null });
  const [looks, setLooks] = useState(false);
  /** What came of "Check now". */
  const [said, setSaid] = useState<{ newest: boolean; problem: string | null }>({ newest: false, problem: null });
  /** What went wrong with one of the buttons beside the newer version. */
  const [problem, setProblem] = useState<string | null>(null);
  useEffect(() => {
    void bridge.call<UpdateView>("update.get").then(setUpdate);
    return bridge.on<UpdateView>("update.changed", setUpdate);
  }, []);
  const look = async () => {
    setLooks(true);
    try {
      const now = await bridge.call<UpdateView>("update.look");
      setUpdate(now);
      setSaid({ newest: !now.newer, problem: null });
    } catch (e) {
      setSaid({ newest: false, problem: words(e) });
    }
    setLooks(false);
  };
  const press = (method: "update.start" | "update.notes") => bridge.call(method).then(() => setProblem(null), (e) => setProblem(words(e)));
  const { newer, installs, step } = update;
  const underWay = step && step.state !== "failed" ? step : null;
  return (
    <SettingsGroup title={t("general.about")}>
      <SettingRow id="version" title={t("general.version")} line={said.newest && !newer ? t("update.newest") : undefined} problem={said.problem}>
        <span data-testid="version" className="select-text text-body tabular-nums text-ink-2">
          {info.version}
        </span>
        <Button type="button" variant="outline" disabled={looks} onClick={() => void look()}>
          {t("update.look")}
        </Button>
      </SettingRow>
      {newer && (
        <SettingRow
          id="update"
          title={t("update.there", { version: newer })}
          line={<Link onClick={() => void press("update.notes")}>{t("update.new")}</Link>}
          problem={step?.state === "failed" ? step.detail : problem}
          below={
            underWay ? (
              <div className="flex flex-col gap-[6px]">
                <p role="status" className="m-0 text-small text-ink-2">
                  {underWay.state === "waiting" ? t("update.waiting") : downloadWords(underWay, 0)}
                </p>
                {underWay.state === "downloading" && <ProgressLine value={underWay.done / underWay.total} />}
              </div>
            ) : (
              <p className="m-0 text-small text-ink-2">{t(installs ? "update.install_line" : "update.page_line")}</p>
            )
          }
        >
          <Button type="button" disabled={!!underWay} onClick={() => void press("update.start")}>
            {t(installs ? "update.install" : "update.page")}
          </Button>
        </SettingRow>
      )}
      <SettingRow {...byItself.row} title={t("update.by_itself")} line={t("update.by_itself_line")}>
        <Switch {...byItself.toggle} />
      </SettingRow>
    </SettingsGroup>
  );
};
