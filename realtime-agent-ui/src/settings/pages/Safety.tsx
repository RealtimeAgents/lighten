// Safety: what stops it at once, what is asked about before it is done, how long it waits for the
// user, the apps the models never see, what is sent to whom, and when it stops spending.
import React, { useEffect, useState } from "react";
import { bridge } from "../../host";
import { dollars, sentences, t } from "../../i18n";
import { Button, Switch } from "../../ui";
import { Words } from "../../Words";
import { Keys } from "../../keys";
import { hotkeysOf, useSettingsApp, useSetting, useSwitch } from "../app";
import { Leaves } from "../Leaves";
import { isDefault } from "../state";
import { Chip, NumberField, PageHead, SettingRow, SettingsGroup, words } from "../ui";

/** The questions before an action that the user can switch off, by the words for what each asks about. */
const ASKS = ["ask_quit_close", "ask_terminal", "ask_finder_delete", "ask_change_words", "cli_agents_ask"] as const;

const Ask: React.FC<{ about: (typeof ASKS)[number] }> = ({ about }) => {
  const s = useSwitch(about);
  return (
    <SettingRow {...s.row} title={t(`safety.${about}`)}>
      <Switch {...s.toggle} />
    </SettingRow>
  );
};

/** What stops it at once, where somebody who worries looks for it; the keys are changed on General. */
const Stop: React.FC = () => {
  const keys = hotkeysOf(useSettingsApp().config).stop;
  return (
    <SettingsGroup>
      <SettingRow id="stop" title={t("safety.stop")} line={keys && <Words of="safety.stop_line" parts={{ keys: <Keys binding={keys} /> }} />} />
    </SettingsGroup>
  );
};

/** How long it waits for the user: for an answer before an action, and once it has stopped. */
const Waiting: React.FC = () => {
  const answer = useSetting("confirm_timeout_s");
  const pause = useSetting("persistent_pause_s");
  return (
    <SettingsGroup title={t("safety.wait")}>
      <SettingRow id="confirm_timeout_s" title={t("safety.time")} line={t("safety.time_line")} onReset={answer.reset} isDefault={isDefault(answer.value, answer.fallback)} problem={answer.problem}>
        <NumberField value={answer.value} label={t("safety.time")} unit={t("units.seconds")} onSave={answer.set} onSame={answer.clear} />
      </SettingRow>
      <SettingRow id="persistent_pause_s" title={t("safety.pause")} line={t("safety.pause_line")} onReset={pause.reset} isDefault={isDefault(pause.value, pause.fallback)} problem={pause.problem}>
        <NumberField value={pause.value / 60} label={t("safety.pause")} unit={t("units.minutes")} onSave={(minutes) => pause.set(minutes * 60)} onSame={pause.clear} />
      </SettingRow>
    </SettingsGroup>
  );
};

const Asking: React.FC = () => {
  const { settings } = useSettingsApp();
  return (
    <SettingsGroup title={t("safety.ask")} line={t("safety.ask_line")}>
      {settings.pre_authorized && (
        <p role="alert" data-setting="pre_authorized" className="m-0 rounded-t-card bg-warning-wash px-4 py-[10px] text-small">
          <Words of="safety.always_yes" parts={{ code: <code /> }} />
        </p>
      )}
      <SettingRow id="risky" title={t("safety.risky")}>
        <span className="text-body font-semibold">{t("safety.always")}</span>
      </SettingRow>
      {ASKS.map((about) => (
        <Ask key={about} about={about} />
      ))}
    </SettingsGroup>
  );
};

const HiddenApps: React.FC = () => {
  const { settings } = useSettingsApp();
  const s = useSetting("excluded_apps");
  const [problem, setProblem] = useState<string | null>(null);
  const add = async () => {
    try {
      const { app } = await bridge.call<{ app: { id: string; name: string } | null }>("apps.choose");
      setProblem(null);
      if (app) await s.edit((now) => (now.includes(app.id) ? now : [...now, app.id]));
    } catch (e) {
      setProblem(words(e));
    }
  };
  const name = (id: string) => settings.app_names[id] ?? id;
  return (
    <SettingsGroup title={t("safety.apps")}>
      <SettingRow
        id="excluded_apps"
        title={
          s.value.length ? (
            <span className="flex flex-wrap gap-[6px]">
              {s.value.map((id) => (
                <Chip key={id} title={id} name={name(id)} onRemove={() => s.edit((now) => now.filter((one) => one !== id))} />
              ))}
            </span>
          ) : (
            t("safety.apps_none")
          )
        }
        line={t("safety.apps_line")}
        problem={problem ?? s.problem}
      >
        <Button variant="outline" onClick={add}>
          {t("common.add_more")}
        </Button>
      </SettingRow>
    </SettingsGroup>
  );
};

/** What was spent today, of the day's limit, and this month; null until the app has said. */
const useSpent = () => {
  const [spent, setSpent] = useState<{ today_usd: number; month_usd: number } | null>(null);
  useEffect(() => {
    const read = () => void bridge.call<{ today_usd: number; month_usd: number }>("budget.spent").then(setSpent, () => setSpent(null));
    read();
    window.addEventListener("focus", read);
    return () => window.removeEventListener("focus", read);
  }, []);
  return spent && t("safety.spent", { today: dollars(spent.today_usd), month: dollars(spent.month_usd) });
};

export const Safety: React.FC = () => {
  const budget = useSetting("budget_usd");
  const spent = useSpent();
  return (
    <>
      <PageHead title={t("pages.safety")} />
      <Stop />
      <Asking />
      <Waiting />
      <HiddenApps />
      <Leaves />
      <SettingsGroup title={t("safety.money")}>
        <SettingRow id="budget_usd" title={t("safety.budget")} line={sentences(spent, t("safety.budget_line"))} onReset={budget.reset} isDefault={isDefault(budget.value, budget.fallback)} problem={budget.problem}>
          <NumberField value={budget.value} label={t("safety.budget")} unit="$" before onSave={budget.set} onSame={budget.clear} />
        </SettingRow>
      </SettingsGroup>
    </>
  );
};
