// Live, where one just talks: what that is, by a few lines of a talk, and whose model it is to be with. It is
// only made ready here; it is turned on beside the figure, and costs nothing before that.
import React, { useState } from "react";
import { bridge } from "../../host";
import { sentences, t } from "../../i18n";
import { KeyForm, useKey } from "../../KeyField";
import type { KeyOf } from "../../KeyPage";
import { arrows, Button, DoneMark } from "../../ui";
import { useApp } from "../app";
import { OnboardingShell, ScreenHeader, ScreenMain } from "../OnboardingShell";

interface LiveProps {
  progress: { index: number; count: number };
  onBack: () => void;
  onContinue: () => void;
}

/** What the user says and what it says back, one after the other. */
const TALK = ["asks", "answers", "changes"] as const;

export const Live: React.FC<LiveProps> = ({ progress, onBack, onContinue }) => {
  const { config, refresh } = useApp();
  const { account, offers } = config.live;
  const has = (of: KeyOf) => config.signed_in[of];
  const [picked, setPicked] = useState(() => {
    // The one it talks with now, before another whose key is there; that one before one without a key.
    const inOrder = [...offers].sort((a, b) => Number(b.account === account) - Number(a.account === account));
    return (inOrder.find((one) => has(one.account)) ?? inOrder[0]).account;
  });
  const [problem, setProblem] = useState<string | null>(null);
  const field = useKey(config, refresh, picked);
  const kept = has(picked);
  /** What is to be known of a free key takes two lines more: the page keeps its height for them. */
  const terms = field.tried?.free?.terms;
  const pick = (of: KeyOf) => {
    if (of === picked) return;
    field.type("");
    setPicked(of);
  };
  const onward = async () => {
    try {
      if (picked !== account) {
        await bridge.call("config.setLive", { account: picked });
        await refresh();
      }
      onContinue();
    } catch (e) {
      setProblem(e instanceof Error ? e.message : String(e));
    }
  };
  return (
    <OnboardingShell
      progress={progress}
      onBack={onBack}
      hint={problem && <span className="text-warning">{problem}</span>}
      skip={kept ? undefined : { label: t("setup.skip"), act: onContinue }}
      primary={
        <Button variant="primary" size="lg" disabled={!kept && (!field.of || !field.key.trim() || field.state === "checking")} onClick={() => void (kept ? onward() : field.save())}>
          {t(kept ? "common.continue" : field.state === "checking" ? "key.checking" : "setup.check_and_save")}
        </Button>
      }
    >
      <ScreenMain
        layout="top"
        align="stretch"
        header={
          <ScreenHeader
            title={
              <span className="inline-flex items-center gap-[10px]">
                {t("setup.live")} <span className="rounded-[6px] bg-wash px-[9px] font-ui text-small font-semibold leading-[23px] tracking-normal text-ink-2">{t("setup.optional")}</span>
              </span>
            }
            sub={t("setup.live_sub")}
          />
        }
      >
        <div className={`flex min-h-0 w-full flex-col ${terms ? "gap-[7px]" : "gap-[10px]"} overflow-y-auto text-start [@media(max-height:600px)]:gap-[7px]`}>
          <div className={`flex flex-none flex-col ${terms ? "gap-[3px] py-[7px]" : "gap-[6px] py-[12px]"} rounded-panel bg-wash px-[16px] text-small [@media(max-height:600px)]:gap-[3px] [@media(max-height:600px)]:py-[7px]`}>
            {TALK.map((line) => (
              <p key={line} className={`m-0 max-w-[75%] rounded-[13px] px-[13px] py-[5px] [@media(max-height:600px)]:py-[2px] ${line === "answers" ? "self-start bg-background" : "self-end bg-background-ui text-white"}`}>
                {t(`live_talk.${line}`)}
              </p>
            ))}
          </div>
          <div role="radiogroup" aria-label={t("setup.live")} onKeyDown={arrows(true)} className="grid flex-none auto-cols-fr grid-flow-col gap-[10px]">
            {offers.map((one) => (
              <button
                key={one.account}
                type="button"
                role="radio"
                aria-checked={one.account === picked}
                data-live={one.account}
                onClick={() => pick(one.account)}
                className={`flex min-w-0 cursor-pointer flex-col rounded-card border-[1.5px] bg-background px-[14px] py-[11px] text-start text-small leading-[1.45] hover:bg-wash ${one.account === picked ? "border-plum-pick" : "border-line-strong hover:border-ink-2"}`}
              >
                <span className="flex w-full flex-wrap items-center justify-between gap-x-[8px]">
                  <b className="text-body font-[650]">{one.title}</b>
                  {has(one.account) && (
                    <span className="inline-flex items-center gap-[6px] font-semibold text-moss">
                      <DoneMark /> {t("setup.key_there")}
                    </span>
                  )}
                </span>
                <span className="text-ink-2">{sentences(t("setup.needs_key", { name: config.key_kinds[one.account].title }), t("setup.costs", { costs: one.costs }))}</span>
              </button>
            ))}
          </div>
          {(!kept || field.state === "kept" || field.state === "unchecked") && <KeyForm field={field} kept={terms} />}
          <p className="m-0 flex-none text-small leading-[1.5] text-ink-2">{t("setup.live_only_set_up")}</p>
        </div>
      </ScreenMain>
    </OnboardingShell>
  );
};
