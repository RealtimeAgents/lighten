// The iPhone app: whether paired phones may watch this Mac and give tasks, the code that pairs one,
// the phones there are, and whether the display is kept awake for them.
import React, { useCallback, useEffect, useState } from "react";
import { bridge } from "../host";
import { language, listed, t } from "../i18n";
import { Button, Switch } from "../ui";
import { useSwitch } from "./app";
import { leftWords, type PhonesView } from "./state";
import { SettingRow, SettingsGroup, words } from "./ui";

/** The code as a picture to scan and as text to type, for as long as it is good. */
const Code: React.FC<{ code: NonNullable<PhonesView["code"]>; addresses: string[]; onOver: () => void }> = ({ code, addresses, onOver }) => {
  const [now, setNow] = useState(() => Date.now() / 1000);
  useEffect(() => {
    const timer = window.setInterval(() => setNow(Date.now() / 1000), 1000);
    return () => window.clearInterval(timer);
  }, []);
  const left = code.ends - now;
  const isOver = left <= 0;
  useEffect(() => {
    if (isOver) onOver();
  }, [isOver]);
  return (
    <div data-testid="phone-code" className="flex items-center gap-5">
      <img src={code.picture} alt={t("phones.picture")} className="size-[168px] shrink-0 rounded-md bg-white p-2 [image-rendering:pixelated]" />
      <div className="min-w-0 text-small leading-[19px] text-ink-2">
        <p className="m-0">{t("phones.scan")}</p>
        <p className="m-0 my-2 select-text font-mono text-sm text-text">{code.text}</p>
        <p className="m-0">{t("phones.left", { time: leftWords(left) })}</p>
        {addresses.length > 0 && <p className="m-0">{t("phones.address", { addresses: listed(addresses, "disjunction") })}</p>}
      </div>
    </div>
  );
};

export const Phones: React.FC = () => {
  const phone = useSwitch("phone");
  const awake = useSwitch("phone_keep_awake");
  const [view, setView] = useState<PhonesView | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const ask = useCallback(
    (method: string, params: object = {}) =>
      bridge.call<PhonesView>(method, params).then(
        (answer) => {
          setView(answer);
          setProblem(null);
        },
        (e) => setProblem(words(e)),
      ),
    [],
  );
  useEffect(() => {
    void ask("phone.get");
    return bridge.on("phone.changed", () => void ask("phone.get"));
  }, [ask]);

  return (
    <SettingsGroup title="iPhone">
      <SettingRow
        {...phone.row}
        title={t("phones.app")}
        // What it changes about this Mac is said as it is switched on.
        line={t(phone.on && awake.on ? "phones.app_awake" : "phones.app_line")}
        problem={phone.row.problem ?? view?.problem}
      >
        <Switch {...phone.toggle} />
      </SettingRow>
      {phone.on && (
        <>
          {view?.phones.map((p) => (
            <SettingRow
              key={p.id}
              id={`phone-${p.id}`}
              title={p.name}
              line={p.connected ? t("phones.connected") : t("phones.paired", { day: new Date(p.paired * 1000).toLocaleDateString(language(), { month: "long", day: "numeric", year: "numeric" }) })}
            >
              <Button variant="outline" aria-label={t("common.remove_it", { name: p.name })} onClick={() => ask("phone.remove", { id: p.id })}>
                {t("common.remove")}
              </Button>
            </SettingRow>
          ))}
          <SettingRow
            id="phone_pair"
            title={t("phones.pair")}
            line={t("phones.pair_line")}
            problem={problem}
            below={view?.code && <Code code={view.code} addresses={view.addresses} onOver={() => ask("phone.hideCode")} />}
          >
            <Button variant="outline" onClick={() => ask(view?.code ? "phone.hideCode" : "phone.showCode")}>
              {t(view?.code ? "phones.hide_code" : "phones.show_code")}
            </Button>
          </SettingRow>
          <SettingRow {...awake.row} title={t("phones.awake")} line={t("phones.awake_line")}>
            <Switch {...awake.toggle} />
          </SettingRow>
        </>
      )}
    </SettingsGroup>
  );
};
