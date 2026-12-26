// After a wait for the words that one feels: the faster model of the picks, to change to at once.
import React from "react";
import { useStore } from "zustand";
import { bridge } from "../host";
import { t } from "../i18n";
import { useApp } from "../onboarding/app";
import { hasRoom, speechList, startDownload } from "../onboarding/speech";
import { TextLink } from "../ui";

/** So long after the user is done a few words are there, or it was slow. */
const SLOW_MS = 4000;

/** `waited` ms for the words of the model that is set; nothing when that was quick, or none is faster. */
export const FasterModel: React.FC<{ waited: number }> = ({ waited }) => {
  const { config, refresh, store } = useApp();
  const list = useStore(speechList, (s) => s.list);
  const byId = (id?: string | null) => list?.models.find((model) => model.id === id);
  const [now, faster] = [byId(config.voice.engine === "local" ? config.voice.model : null), byId(list?.picks.faster)];
  if (waited < SLOW_MS || !list || !now || !faster || (faster.wait_s ?? Infinity) >= (now.wait_s ?? 0) || !hasRoom(faster, list)) return null;
  const change = async () => {
    await bridge.call("config.setVoice", { engine: "local", model: faster.id });
    store.getState().set({ voice: null });
    if (!faster.downloaded) void startDownload(faster.id);
    await refresh();
  };
  return (
    <span data-testid="faster" className="text-small">
      {t("try_voice.slow", { seconds: Math.round(waited / 1000), name: faster.name })} <TextLink onClick={() => void change()}>{t("try_voice.take_faster")}</TextLink>
    </span>
  );
};
