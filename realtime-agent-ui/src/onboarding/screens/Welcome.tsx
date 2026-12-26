// Asks nothing: it says what the app is, in examples and in its four parts by their names.
import React, { useEffect, useState } from "react";
import { useStore } from "zustand";
import { Button } from "../../ui";
import { bridge } from "../../host";
import { LANGUAGES, language, t } from "../../i18n";
import { chosen } from "../../language";
import { system } from "../../system";
import { Greeter } from "../Greeter";
import { OnboardingShell, ScreenHeader, ScreenMain } from "../OnboardingShell";

/** What it can do that others cannot, by its name in the app. */
const CARDS = {
  persistent: "M17 3l4 4-4 4M21 7H8a5 5 0 0 0-5 5M7 21l-4-4 4-4M3 17h13a5 5 0 0 0 5-5",
  live: "M4 10v4M8 6v12M12 3v18M16 7v10M20 10v4",
  team: "M11.2 8a3.2 3.2 0 1 1-6.4 0a3.2 3.2 0 1 1 6.4 0M19.6 9.5a2.6 2.6 0 1 1-5.2 0a2.6 2.6 0 1 1 5.2 0M2 20c0-4 2.6-6 6-6s6 2 6 6M15.5 15.2c3.6-.6 6.5 1.2 6.5 4.8",
  policies: "M8 6l-6 6 6 6M16 6l6 6-6 6",
} as const;
type Card = keyof typeof CARDS;

/** What one could say to it, each a thing it has done. */
const EXAMPLES = ["first_tasks.prices", "first_tasks.notes", "first_tasks.game"] as const;
const EACH_MS = 3500;

/** One after the other: which of them stands there now. */
const useTurn = (n: number): number => {
  const [turn, setTurn] = useState(0);
  useEffect(() => {
    const timer = setInterval(() => setTurn((was) => (was + 1) % n), EACH_MS);
    return () => clearInterval(timer);
  }, [n]);
  return turn;
};

/** Step 1: who he is, what one can say to him, and what there is in the app. */
export const Welcome: React.FC<{ progress: { index: number; count: number }; onContinue: () => void }> = ({ progress, onContinue }) => {
  const [problem, setProblem] = useState<string | null>(null);
  const setting = useStore(chosen, (s) => s.setting);
  const turn = useTurn(EXAMPLES.length);
  const choose = (code: string) => void bridge.call("config.setLanguage", { language: code }).catch((e: Error) => setProblem(e.message));
  return (
    <OnboardingShell
      progress={progress}
      corner={
        <label className="flex items-center text-ink-2 hover:text-text">
          <svg aria-hidden="true" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8">
            <circle cx="12" cy="12" r="9" />
            <path d="M3 12h18M12 3c5 5 5 13 0 18c-5-5-5-13 0-18z" />
          </svg>
          {/* The language itself: that it follows the system says nothing to anybody here. */}
          {/* As wide as the language that is picked: a list is as wide as its longest one by itself. */}
          <span className="relative grid h-[28px]">
            <span aria-hidden="true" className="invisible whitespace-nowrap ps-[8px] pe-[29px] text-small">
              {LANGUAGES.find(({ code }) => code === (setting ?? language()))?.name}
            </span>
            <select
              value={setting ?? language()}
              onChange={(e) => choose(e.target.value)}
              aria-label={t("general.language")}
              data-testid="language"
              className="pick absolute inset-0 w-full cursor-pointer rounded-control border border-transparent bg-transparent ps-[7px] text-small outline-none hover:bg-wash focus-visible:border-background-ui"
            >
              {LANGUAGES.map(({ code, name }) => (
                <option key={code} value={code} lang={code}>
                  {name}
                </option>
              ))}
            </select>
          </span>
        </label>
      }
      hint={problem ? <span className="text-warning">{problem}</span> : t("setup.how_long")}
      primary={
        <Button variant="primary" size="lg" onClick={onContinue}>
          {t("setup.begin")}
        </Button>
      }
    >
      <ScreenMain layout="top" header={<ScreenHeader title={t("setup.welcome")} sub={t("setup.welcome_sub")} />}>
        <div className="flex w-full items-center justify-center gap-[6px]">
          <Greeter />
          {/* What one could say to him. No border and no caret: it is nothing to fill in, and nothing to press. As
              large as the longest of them: nothing moves as they change. */}
          <p className="m-0 mb-[34px] w-[330px] rounded-[18px] rounded-bl-[4px] bg-wash px-[18px] py-[11px] text-start">
            <span className="block text-small leading-[1.4] text-ink-2">{t("setup.for_example")}</span>
            <span className="grid">
              {EXAMPLES.map((example, i) => (
                <b key={example} aria-hidden={i !== turn} className={`col-start-1 row-start-1 text-body font-[650] leading-[1.4] text-pretty transition-opacity duration-300 ${i === turn ? "" : "opacity-0"}`}>
                  {t(example)}
                </b>
              ))}
            </span>
          </p>
        </div>
        <ul className="m-0 mt-[6px] grid w-full list-none grid-cols-2 gap-[12px] p-0 text-start [@media(max-height:600px)]:gap-[8px]">
          {(Object.keys(CARDS) as Card[])
            .filter((card) => card !== "live" || system.has.live)
            .map((card) => (
              // Where one of the four is missing, as Live on Linux, the last takes its row alone: no hole beside it.
              <li key={card} className="flex gap-[12px] rounded-card bg-wash px-[16px] py-[12px] last:odd:col-span-2 [@media(max-height:600px)]:py-[8px]">
                <svg aria-hidden="true" width="19" height="19" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinejoin="round" strokeLinecap="round" className="mt-[2px] shrink-0 text-background-ui">
                  <path d={CARDS[card]} />
                </svg>
                <span className="min-w-0">
                  <b className="block font-display text-body font-[650] leading-[1.35] text-pretty">{t(`setup.has_${card}`)}</b>
                  <span className="mt-[2px] block text-small leading-[1.4] text-pretty text-ink-2">{t(`setup.has_${card}_line`)}</span>
                </span>
              </li>
            ))}
        </ul>
      </ScreenMain>
    </OnboardingShell>
  );
};
