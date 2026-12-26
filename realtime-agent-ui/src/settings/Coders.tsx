// The coding agents a team may hand work to, a switch each: those the app knows (`cli_agents.known`,
// docs/code/bridge.md) and any other that the user set up. What cannot be used yet is grey and says what it
// lacks; it is set up on the Models page.
import React from "react";
import { t } from "../i18n";
import { Switch } from "../ui";
import { useSettingsApp } from "./app";
import { useKnown } from "./CliAgents";
import { goTo } from "./Search";
import type { Params, Row } from "./team";
import { Link, SettingRow, SettingsGroup } from "./ui";

export const Coders: React.FC<{ id: string; title: string; /** A switch for each that is set up. */ rows: Row[]; values: Params; set: (name: string, on: boolean) => void }> = ({ id, title, rows, values, set }) => {
  const { settings, store } = useSettingsApp();
  const { known, added } = useKnown();
  const mine = settings.values.cli_agents;
  // One that is set up may have been given another name. It keeps its place.
  const named = (known ?? []).map(({ id, name, lacks }) => {
    const row = rows.find(({ title }) => title === (mine.find((agent) => agent.kind === id)?.name ?? name));
    return row ? { name: row.title, row, lacks: added[row.title] } : { name, row, lacks };
  });
  const all = [...named, ...rows.filter((row) => !named.some((one) => one.row === row)).map((row) => ({ name: row.title, row, lacks: added[row.title] }))];
  return (
    <SettingsGroup title={title}>
      {all.map(({ name, row, lacks }) => {
        const why = (lacks || !row) && (
          <>
            {lacks} <Link onClick={() => goTo(store, "models", `cli-${name}`)}>{t("team.set_up")}</Link>
          </>
        );
        const its = `${id}-${row?.param.name ?? `coder.${name}`}`;
        return (
          <SettingRow key={name} id={its} title={name} line={why || undefined}>
            <Switch checked={!!row && values[row.param.name] === true} disabled={!!why} onChange={(on) => set(row!.param.name, on)} ariaLabelledBy={`${its}-title`} />
          </SettingRow>
        );
      })}
    </SettingsGroup>
  );
};
