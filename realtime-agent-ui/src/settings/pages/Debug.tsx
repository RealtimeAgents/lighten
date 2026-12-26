// Debug: what one who looks into how the app works may want to see, and nobody else needs.
import React from "react";
import { t } from "../../i18n";
import { Switch } from "../../ui";
import { useSwitch } from "../app";
import { PageHead, SettingRow, SettingsGroup } from "../ui";

export const Debug: React.FC = () => {
  const time = useSwitch("card_time");
  return (
    <>
      <PageHead title={t("pages.debug")} />
      <SettingsGroup>
        <SettingRow {...time.row} title={t("debug.time")} line={t("debug.time_line")}>
          <Switch {...time.toggle} />
        </SettingRow>
      </SettingsGroup>
    </>
  );
};
