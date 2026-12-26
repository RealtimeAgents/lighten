// One hot key of the configuration: its keys, and a click to press new ones. One that has keys by itself can
// have those back; one that has none can be without again.
import React, { useCallback, useState } from "react";
import { bridge } from "../host";
import { t, wordFor } from "../i18n";
import { howToPress, Keys, needsMore, useKeyCapture } from "../keys";
import { hotkeysOf, useSettingsApp } from "./app";
import { saySaved, SettingRow, Tooltip, words } from "./ui";

/** The names docs/code/bridge.md gives, in the order they are shown; a hot key a later build adds is shown by its own name. */
export const HOTKEYS = ["start", "talk", "stop", "card"];

export const HotkeyRow: React.FC<{ name: string }> = ({ name }) => {
  const { config, settings, session, refresh } = useSettingsApp();
  const keys = hotkeysOf(config)[name];
  /** What it has by itself; null for none. */
  const usual = settings.hotkey_defaults[name] ?? null;
  const [problem, setProblem] = useState<string | null>(null);

  const save = useCallback(
    async (binding: string | null) => {
      try {
        await bridge.call("config.setHotkey", { name, keys: binding });
        setProblem(null);
        await refresh();
        saySaved(`hotkey-${name}`);
      } catch (e) {
        setProblem(words(e));
      }
    },
    [name, refresh],
  );
  const cancel = useCallback(() => setProblem(null), []);
  const capture = useKeyCapture(save, cancel);
  const title = wordFor("hotkeys", name) ?? name.charAt(0).toUpperCase() + name.slice(1);

  return (
    <SettingRow
      id={`hotkey-${name}`}
      title={title}
      line={capture.capturing ? !capture.alone && howToPress() : wordFor("hotkeys", `${name}_line`)}
      onReset={usual ? () => save(null) : undefined}
      isDefault={usual ? keys === usual : undefined}
      problem={capture.capturing && capture.alone ? needsMore() : problem ?? (keys && session.unregistered.includes(keys) ? t("keys.taken") : null)}
    >
      {!usual && keys && !capture.capturing && (
        <Tooltip text={t("keys.clear")}>
          <button type="button" aria-label={t("keys.clear_it", { name: title })} onClick={() => save(null)} className="grid size-[24px] cursor-pointer place-items-center rounded-md text-body leading-none text-ink-3 transition-colors hover:bg-wash hover:text-text">
            ×
          </button>
        </Tooltip>
      )}
      <button
        type="button"
        data-testid="keys"
        aria-label={capture.capturing ? t("common.cancel") : t("common.change_it", { name: title })}
        onClick={capture.capturing ? capture.cancel : capture.start}
        className={`h-[30px] cursor-pointer whitespace-nowrap rounded-md border px-[10px] text-small font-semibold transition-colors ${
          capture.capturing ? "border-background-ui bg-pick" : "border-line-strong bg-wash hover:border-background-ui"
        }`}
      >
        {!capture.capturing ? keys ? <Keys binding={keys} /> : t("keys.set") : capture.partial && !capture.alone ? <Keys binding={capture.partial} /> : t("keys.press")}
      </button>
    </SettingRow>
  );
};
