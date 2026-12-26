// The browser nobody sees: jobs on web pages are done there while the user goes on at the desktop.
// It is off until it is turned on; then there is a way to open it once with its window
// (`browser.open`), where the user signs in for the jobs that come. Rows of General's card "While it
// works".
import React, { useState } from "react";
import { bridge } from "../host";
import { t } from "../i18n";
import { Button, Switch } from "../ui";
import { useSwitch } from "./app";
import { fieldClass, SettingRow, words } from "./ui";

const SignIn: React.FC = () => {
  const [address, setAddress] = useState("");
  const [opening, setOpening] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const open = async () => {
    setOpening(true);
    try {
      // "example.com", as it is typed in a browser's own field.
      await bridge.call("browser.open", { address: address.includes("://") ? address.trim() : `https://${address.trim()}` });
      setProblem(null);
    } catch (e) {
      setProblem(words(e));
    } finally {
      setOpening(false);
    }
  };
  return (
    <SettingRow id="browser-sign-in" title={t("browser.sign_in")} line={t("browser.sign_in_line")} problem={problem}>
      <form
        className="flex min-w-0 items-center gap-2"
        onSubmit={(e) => {
          e.preventDefault();
          void open();
        }}
      >
        <input value={address} onChange={(e) => setAddress(e.target.value)} inputMode="url" aria-label={t("browser.address")} placeholder="https://" spellCheck={false} autoCapitalize="off" autoCorrect="off" className={`${fieldClass} w-[190px] min-w-0`} />
        <Button type="submit" variant="outline" disabled={!address.trim() || opening}>
          {t("browser.open")}
        </Button>
      </form>
    </SettingRow>
  );
};

export const Browser: React.FC = () => {
  const does = useSwitch("browser");
  return (
    <>
      <SettingRow {...does.row} title={t("browser.does")} line={t("browser.does_line")}>
        <Switch {...does.toggle} />
      </SettingRow>
      {does.on && <SignIn />}
    </>
  );
};
