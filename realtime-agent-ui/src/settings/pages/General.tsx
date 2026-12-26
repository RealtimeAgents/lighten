// General: how the app is opened and called (the language, opening it at login, the hot keys and how
// the talk key works), how it uses the screen, the mouse and a browser of its own while it works, the
// iPhone app, the system's permissions, and the first setup again.
import React, { useEffect, useState } from "react";
import { bridge } from "../../host";
import { t } from "../../i18n";
import { LanguageSelect } from "../../LanguageSelect";
import { Button, Spinner, Switch } from "../../ui";
import { ASKED, usePermissions, type Permissions } from "../../onboarding/usePermissions";
import { systemName } from "../../onboarding/access";
import { Steps, steps } from "../../onboarding/screens/Permissions";
import { About } from "../About";
import { Browser } from "../Browser";
import { hotkeysOf, useSettingsApp, useSetting, useSwitch } from "../app";
import { HOTKEYS, HotkeyRow } from "../HotkeyRow";
import { Phones } from "../Phones";
import { isDefault, PICTURE_SIZES, pictureChoice, type TalkMode } from "../state";
import { Choice, Good, NumberField, PageHead, selectClass, SettingRow, SettingsGroup, words } from "../ui";

/** The language of the pages, the menus and her words: the system's, or one of those there are words for. */
const Language: React.FC = () => {
  const chosen = useSetting("language");
  return (
    <SettingRow id="language" title={t("general.language")} problem={chosen.problem}>
      <LanguageSelect value={chosen.value} onChange={chosen.set} className={selectClass} />
    </SettingRow>
  );
};

const Login: React.FC = () => {
  const [login, setLogin] = useState<{ on: boolean; needs_approval: boolean } | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  useEffect(() => {
    bridge.call<{ on: boolean; needs_approval: boolean }>("login.get").then(setLogin, (e) => setProblem(words(e)));
  }, []);
  const set = async (on: boolean) => {
    try {
      setLogin(await bridge.call("login.set", { on }));
      setProblem(null);
    } catch (e) {
      setProblem(words(e));
    }
  };
  return (
    <SettingRow id="login" title={t("general.login")} problem={problem ?? (login?.needs_approval ? t("general.login_approve") : null)}>
      {login && <Switch checked={login.on} onChange={set} ariaLabelledBy="login-title" />}
    </SettingRow>
  );
};

const TALK: TalkMode[] = ["hold_or_tap", "hold", "tap"];

/** What a press of Talk does, of her Talk bubble and of the talk key alike. */
const TalkKey: React.FC = () => {
  const mode = useSetting("talk_mode");
  return (
    <SettingRow id="talk_mode" title={t("talk_mode.title")} onReset={mode.reset} isDefault={isDefault(mode.value, mode.fallback)} problem={mode.problem}>
      <Choice id="talk_mode" choices={TALK.map((value) => ({ value, label: t(`talk_mode.${value}`) }))} value={mode.value} onChoose={mode.set} />
    </SettingRow>
  );
};

const Hotkeys: React.FC = () => {
  const keys = Object.keys(hotkeysOf(useSettingsApp().config));
  return (
    <SettingsGroup title={t("general.hotkeys")}>
      {[...HOTKEYS.filter((name) => keys.includes(name)), ...keys.filter((name) => !HOTKEYS.includes(name))].map((name) => (
        <React.Fragment key={name}>
          <HotkeyRow name={name} />
          {name === "talk" && <TalkKey />}
        </React.Fragment>
      ))}
    </SettingsGroup>
  );
};

/** The display a task is done on, of those there are. With one there is nothing to choose, and no row. */
const Screen: React.FC = () => {
  const { displays, captures_by_hand: byHand } = useSettingsApp().settings;
  const s = useSetting("display");
  const chosen = byHand ? null : s.value;
  const gone = chosen !== null && !displays.includes(chosen);
  if (displays.length < 2) return null;
  return (
    <SettingRow
      id="display"
      title={t("general.screen")}
      onReset={s.reset}
      isDefault={!byHand && isDefault(s.value, s.fallback)}
      problem={s.problem ?? (byHand ? t("general.screen_by_hand") : gone ? t("general.screen_gone", { name: chosen }) : null)}
    >
      {/* A display may have any name: each has "=" before it, and the two others are no names. */}
      <select
        value={byHand ? "file" : chosen === null ? "" : `=${chosen}`}
        onChange={(e) => s.set(e.target.value ? e.target.value.slice(1) : null)}
        aria-label={t("general.screen")}
        className={selectClass}
      >
        {byHand && (
          <option value="file" disabled>
            {t("general.screen_by_file")}
          </option>
        )}
        <option value="">{t("general.screen_mine")}</option>
        {displays.map((name) => (
          <option key={name} value={`=${name}`}>
            {name}
          </option>
        ))}
        {gone && <option value={`=${chosen}`}>{t("general.screen_off", { name: chosen })}</option>}
      </select>
    </SettingRow>
  );
};

/** The screenshots the models get: of one of the offered sizes, or of a width and a height of the user's own. */
const PictureSize: React.FC = () => {
  const s = useSetting("max_image");
  const size = s.value;
  const choice = pictureChoice(size);
  // The two fields show at once, before a size of the user's own is saved.
  const [custom, setCustom] = useState(choice === "custom");
  useEffect(() => {
    if (choice === "custom") setCustom(true);
  }, [choice]);
  const choose = (value: string) => {
    if (value === "custom") return setCustom(true);
    setCustom(false);
    void s.set(PICTURE_SIZES[Number(value)].size);
  };
  return (
    <SettingRow
      id="max_image"
      title={t("picture.size")}
      onReset={() => {
        setCustom(false);
        void s.reset();
      }}
      isDefault={isDefault(size, s.fallback)}
      problem={s.problem}
      below={
        custom && (
          <div className="flex justify-end gap-[10px]">
            <NumberField value={size[0]} label={t("picture.width")} unit={t("picture.wide")} onSave={(width) => s.set([width, size[1]])} onSame={s.clear} />
            <NumberField value={size[1]} label={t("picture.height")} unit={t("picture.high")} onSave={(height) => s.set([size[0], height])} onSame={s.clear} />
          </div>
        )
      }
    >
      <select value={custom ? "custom" : String(choice)} onChange={(e) => choose(e.target.value)} aria-label={t("picture.size")} className={selectClass}>
        {PICTURE_SIZES.map((p, k) => (
          <option key={k} value={k}>
            {p.size[0]} × {p.size[1]} · {t(p.note)}
          </option>
        ))}
        <option value="custom">{t("picture.custom")}</option>
      </select>
    </SettingRow>
  );
};

const Working: React.FC = () => {
  const { settings } = useSettingsApp();
  const background = useSwitch("act_in_background");
  const borrow = useSetting("borrow_pointer");
  return (
    <SettingsGroup title={t("general.working")}>
      <Screen />
      <PictureSize />
      <SettingRow {...background.row} title={t("general.background")} line={t("general.background_line")}>
        <Switch {...background.toggle} />
      </SettingRow>
      <SettingRow id="borrow_pointer" title={t("general.mouse")} off={!background.on} onReset={borrow.reset} isDefault={isDefault(borrow.value, borrow.fallback)} problem={borrow.problem}>
        <Choice
          id="borrow_pointer"
          choices={(["waits", "borrows"] as const).map((value) => ({ value, label: t(`general.mouse_${value}`) }))}
          value={borrow.value ? "borrows" : "waits"}
          disabled={!background.on}
          onChoose={(value) => void borrow.set(value === "borrows")}
        />
      </SettingRow>
      {/* A shell that has no such browser says nothing of it. */}
      {"browser" in settings.values && <Browser />}
    </SettingsGroup>
  );
};

/** Those that the system asks for; the last is the one the app may have to open again for. */
const PERMISSIONS = (["accessibility", "microphone", "screen_recording"] as const).filter((name) => ASKED.includes(name));

const PermissionRow: React.FC<{ name: (typeof PERMISSIONS)[number]; permissions: Permissions }> = ({ permissions, name }) => {
  const { status, asked } = permissions.rows[name];
  const title = systemName(name);
  // The name the system has for it, which the user looks for there.
  const named = t(`permissions.for_${name}`);
  if (status === "granted")
    return (
      <SettingRow id={name} title={title} line={named}>
        <Good>{t("permissions.given")}</Good>
      </SettingRow>
    );
  const reopen = status === "reopen";
  const now = reopen ? [t("permissions.reopen_here")] : steps(name, permissions.rows[name]);
  return (
    <SettingRow id={name} title={title} line={now?.length === 1 ? now[0] : named} below={now && now.length > 1 && <Steps of={now} some={permissions.rows[name].some} />}>
      {reopen && <Button onClick={() => bridge.call("app.relaunch")}>{t("permissions.reopen")}</Button>}
      {status === "checking" ? null : status === "waiting" || status === "reopening" ? (
        <span className="inline-flex items-center gap-[6px] text-small text-ink-3">
          <Spinner />
          {t("permissions.waiting")}
        </span>
      ) : (
        <>
          <span className="text-small text-ink-2">{t("permissions.lacks")}</span>
          <Button variant={name === "microphone" || reopen ? "outline" : "primary"} onClick={() => permissions.request(name)}>
            {t(asked ? "system.settings" : "common.allow")}
          </Button>
        </>
      )}
    </SettingRow>
  );
};

export const General: React.FC = () => {
  const { info } = useSettingsApp();
  const permissions = usePermissions();
  const access = (
    <SettingsGroup title={PERMISSIONS.length > 0 ? t("general.permissions") : undefined}>
      {PERMISSIONS.map((name) => (
        <PermissionRow key={name} permissions={permissions} name={name} />
      ))}
      <SettingRow id="setup" title={t("general.setup")}>
        <Button variant="outline" onClick={() => bridge.call("setup.open")}>
          {t("general.setup_open")}
        </Button>
      </SettingRow>
    </SettingsGroup>
  );
  return (
    <>
      <PageHead title={t("pages.general")} />
      <SettingsGroup>
        <Language />
        <Login />
      </SettingsGroup>
      {/* Early when one it cannot work without was missing as the page opened. */}
      {permissions.needed && access}
      <Hotkeys />
      <Working />
      {info.platform === "macos" && <Phones />}
      {!permissions.needed && access}
      <About />
    </>
  );
};
