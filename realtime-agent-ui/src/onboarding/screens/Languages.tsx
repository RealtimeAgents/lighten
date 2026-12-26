// The languages the user speaks: what the speech models are recommended for on the next page, and in which
// characters Chinese is written down.
import React, { useState } from "react";
import { bridge } from "../../host";
import { t } from "../../i18n";
import { Button } from "../../ui";
import { useApp, useOnboarding } from "../app";
import { ChineseCharacters, Languages as Table } from "../LanguageList";
import { OnboardingShell, ScreenHeader, ScreenMain } from "../OnboardingShell";

interface LanguagesProps {
  progress: { index: number; count: number };
  onBack: () => void;
  onContinue: () => void;
}

export const Languages: React.FC<LanguagesProps> = ({ progress, onBack, onContinue }) => {
  const { config, refresh } = useApp();
  const { languages, set } = useOnboarding((s) => s);
  const [problem, setProblem] = useState<string | null>(null);
  const onward = async () => {
    try {
      if (config.languages?.join() !== languages.join()) {
        await bridge.call("config.setLanguages", { languages });
        if (config.languages) set({ otherLanguages: true, voice: null });
        await refresh();
      }
      onContinue();
    } catch (e) {
      setProblem(e instanceof Error ? e.message : String(e));
    }
  };
  const picking = { picked: languages, onPick: (picked: string[]) => set({ languages: picked }) };
  return (
    <OnboardingShell
      progress={progress}
      onBack={onBack}
      hint={problem ? <span className="text-warning">{problem}</span> : !languages.length && t("setup.pick_language")}
      primary={
        <Button variant="primary" size="lg" disabled={!languages.length} onClick={() => void onward()}>
          {t("common.continue")}
        </Button>
      }
    >
      <ScreenMain layout="top" align="stretch" header={<ScreenHeader title={t("setup.speak")} sub={t("setup.speak_sub")} />}>
        <div className="flex min-h-0 w-full flex-1 flex-col gap-[12px] text-start">
          <Table {...picking} />
          <ChineseCharacters {...picking} />
        </div>
      </ScreenMain>
    </OnboardingShell>
  );
};
