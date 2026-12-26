// The other microphones there are, for whoever was not heard with the one in use: a press on one makes it the
// system's (`voice.useMicrophone`, docs/code/bridge.md), for the app always opens that one.
import React, { useEffect, useState } from "react";
import { bridge } from "../host";
import { t } from "../i18n";
import { Button, TextLink } from "../ui";

export interface Microphone {
  id: string;
  name: string;
  in_use: boolean;
}

/** Those there are now, read as soon as `wanted` and again when the user comes back from elsewhere; null before
 * they are known. */
export const useMicrophones = (wanted: boolean): Microphone[] | null => {
  const [all, setAll] = useState<Microphone[] | null>(null);
  useEffect(() => {
    if (!wanted) return;
    const read = () =>
      void bridge.call<{ microphones: Microphone[] }>("voice.microphones").then(
        ({ microphones }) => setAll(microphones),
        () => setAll([]),
      );
    read();
    window.addEventListener("focus", read);
    return () => window.removeEventListener("focus", read);
  }, [wanted]);
  return wanted ? all : null;
};

/** `onChosen`: another one is in use now. */
export const OtherMicrophones: React.FC<{ all: Microphone[]; onChosen: () => void }> = ({ all, onChosen }) => {
  const [problem, setProblem] = useState<string | null>(null);
  const others = all.filter((one) => !one.in_use);
  const choose = (id: string) =>
    void bridge.call("voice.useMicrophone", { id }).then(onChosen, (e: Error) => setProblem(e.message));
  return (
    <div data-testid="microphones" className="flex flex-col gap-[6px] text-small">
      <span>{t(others.length ? "try_voice.others" : "try_voice.no_others")}</span>
      <span className="flex flex-wrap items-center gap-[8px]">
        {others.map(({ id, name }) => (
          <Button key={id} variant="outline" onClick={() => choose(id)} className="max-w-full truncate">
            {name}
          </Button>
        ))}
        <TextLink onClick={() => void bridge.call("voice.soundSettings").catch((e: Error) => setProblem(e.message))}>{t("try_voice.sound_settings")}</TextLink>
      </span>
      {problem && (
        <span role="alert" className="text-warning">
          {problem}
        </span>
      )}
    </div>
  );
};
