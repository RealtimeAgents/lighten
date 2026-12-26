// What leaves this computer, and to whom it goes: the companies whose models the team in use has, the one
// that hears the user when it is not this computer, and Live's; what stays here; and the look for a newer
// version. One row of the Safety page: a sentence that holds whatever models there are, and folded under it who
// they are now.
import React, { useEffect, useState } from "react";
import { bridge } from "../host";
import { language, listed, t } from "../i18n";
import { system } from "../system";
import { voiceIdOf } from "../onboarding/speech";
import { useSettingsApp } from "./app";
import type { Source } from "./Sources";
import { reached, type TeamModel, type Teams } from "./team";
import { SettingRow, SettingsGroup } from "./ui";

export const Leaves: React.FC = () => {
  const { config, settings } = useSettingsApp();
  const [teams, setTeams] = useState<Teams | null>(null);
  const [sources, setSources] = useState<Source[] | null>(null);
  useEffect(() => {
    void bridge.call<Teams>("team.get").then(setTeams);
    void bridge.call<{ sources: Source[] }>("models.sources").then((all) => setSources(all.sources));
  }, [language()]);
  const team = teams?.entries.find((one) => one.name === teams.team);
  if (!teams || !team || !sources) return null;
  const { values } = settings;
  /** Whose an account is: the company, or itself where it has the models of many. */
  const company = (id: string | null | undefined) => {
    const account = sources.find((one) => one.id === id);
    return account && (account.company ?? account.title);
  };
  const names = (models: TeamModel[]) => [...new Set(models.map(({ from, source }) => (source === null ? t("leaves.own_server", { address: from }) : (company(source) ?? from))))];
  const [work, live] = [reached(team, teams), system.has.live && team.takes.live ? reached(team, teams, true) : []];
  const to = listed(names(work));
  const voice = voiceIdOf(config.voice);
  const hears = company(voice);
  const agents = listed(values.cli_agents.map((one) => one.name));
  return (
    <SettingsGroup>
      <SettingRow
        id="leaves"
        title={t("leaves.title")}
        line={t("leaves.short")}
        more={{
          label: t("leaves.line", { team: team.title }),
          children: (
            <>
              <SettingRow id="leaves-screen" title={t("leaves.screen")} line={work.length ? t("leaves.screen_line", { to }) : t("leaves.nobody")} />
              <SettingRow id="leaves-tasks" title={t(values.memory ? "leaves.tasks_and_memory" : "leaves.tasks")} line={work.length ? t("leaves.to", { to }) : t("leaves.nobody")} />
              <SettingRow id="leaves-voice" title={t("leaves.voice")} line={hears ? t("leaves.voice_uploaded", { to: hears }) : !voice || voice === "off" ? t("leaves.voice_off") : t("leaves.voice_here")} />
              {live.length > 0 && <SettingRow id="leaves-live" title={t("leaves.live")} line={t("leaves.live_line", { to: listed(names(live)) })} />}
              {agents && <SettingRow id="leaves-agents" title={t("leaves.agents")} line={t("leaves.agents_line", { names: agents })} />}
              <SettingRow id="leaves-not" title={t("leaves.stays")} line={values.records_keep_days ? t("leaves.records", { count: values.records_keep_days }) : t("leaves.records_always")} />
              <SettingRow id="leaves-us" title={t("leaves.us")} line={values.look_for_updates ? t("leaves.us_line") : undefined} />
            </>
          ),
        }}
      />
    </SettingsGroup>
  );
};
