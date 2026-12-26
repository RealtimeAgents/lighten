// The speech model: the picks for the languages of the page before, in words that tell the three apart,
// the picked one downloading while the setup goes on. Whether the disk has room for it is looked at first.
// Under them the microphone is tried. Another way of being heard, or none, is one of the other options.
import React, { useEffect, useState } from "react";
import { Button, Radio, TextLink } from "../../ui";
import { OnboardingShell, ScreenHeader, ScreenMain } from "../OnboardingShell";
import { useApp, useOnboarding } from "../app";
import { listedAs, nativeName } from "../languages";
import { bridge } from "../../host";
import { dotted, language, sentences, size, t } from "../../i18n";
import { system } from "../../system";
import { BridgeError } from "../../bridge";
import { ENGINES, hasRoom, isEngine, smallerOne, speechList, startDownload, useDownload, voiceIdOf, type EngineId, type SpeechList } from "../speech";
import { OpenAIKey } from "../../KeyPage";
import { MicIcon, PermissionRow } from "./Permissions";
import type { Permissions } from "../usePermissions";
import { against, DownloadLine, minutesFor, picksOf, VoiceCards } from "../../voice/VoiceChoices";
import { TryVoice } from "../../voice/TryVoice";

interface SpeechProps {
  progress: { index: number; count: number };
  permissions: Permissions;
  onBack: () => void;
  onContinue: () => void;
}

const said = (e: unknown) => (e instanceof BridgeError ? e.message : String(e));

export const Speech: React.FC<SpeechProps> = ({ progress, permissions, onBack, onContinue }) => {
  const { config, refresh } = useApp();
  const { languages, otherLanguages, voice, set } = useOnboarding((s) => s);
  const [list, setList] = useState<SpeechList | null>(null);
  const [unavailable, setUnavailable] = useState<string | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  /** Every other way stands in the step's place. */
  const [open, setOpen] = useState(false);

  useEffect(() => {
    const read = () =>
      void bridge
        .call<SpeechList>("speech.models", { languages })
        .then((l) => {
          setList(l);
          setUnavailable(null);
          speechList.setState({ list: l });
        })
        .catch((e: unknown) => setUnavailable(said(e)));
    read();
    // Whoever went to make room comes back to a page that has seen it.
    window.addEventListener("focus", read);
    return () => window.removeEventListener("focus", read);
  }, [languages.join(","), language()]);

  const models = list?.models ?? [];
  const byId = new Map(models.map((m) => [m.id, m]));
  const fromFile = voiceIdOf(config.voice);
  const engines = ENGINES.filter((id) => system.engines.includes(id));
  // What was set for other languages than now does not stay where it does not know them all.
  const stays = fromFile && !(otherLanguages && byId.get(fromFile)?.missing.length) ? fromFile : null;
  const best = byId.get(list?.picks.recommended ?? models[0]?.id ?? "");
  /** In the place of the recommended one, where the disk has no room for that. */
  const smaller = list && best && !hasRoom(best, list) ? smallerOne(list) : undefined;
  // Nothing picked yet: what is set now, or the recommendation, or what knows the most of the languages.
  const selected = voice ?? stays ?? smaller?.id ?? best?.id ?? (unavailable ? engines[0] : null);
  const picked = picksOf(list).some((p) => p.model.id === selected);
  const model = selected ? byId.get(selected) : undefined;
  const download = useDownload(model);
  /** The disk has no room for it. */
  const full = !!list && !!model && download.state !== "ready" && download.state !== "downloading" && !hasRoom(model, list);
  /** Not here, and not on its way. */
  const waits = ["none", "stopped", "failed"].includes(download.state);
  /** Set, and there: what is said can be written down. */
  const writes = !!selected && selected !== "off" && (isEngine(selected) || download.state === "ready");

  const save = async (id: string) => {
    // What is set already is not written anew: a visit to this step changes nothing.
    if (id === fromFile) return;
    await bridge.call("config.setVoice", isEngine(id) ? { engine: id } : { engine: "local", model: id });
    await refresh();
  };
  const commit = async (id: string) => {
    setProblem(null);
    try {
      await save(id);
      if (byId.has(id) && waits) void startDownload(id, download.state === "stopped" || download.state === "failed" ? download : undefined);
      set({ voice: null });
      onContinue();
    } catch (e) {
      setProblem(said(e));
    }
  };
  const choose = (id: string) => {
    set({ voice: id });
    setProblem(null);
  };

  const nameOf = (id: string) => (isEngine(id) ? t(`engines.${id}`) : (byId.get(id)?.name ?? id));
  const lineOf = (id: string) => {
    if (isEngine(id)) return t(`engines.${id}_line`);
    const one = byId.get(id);
    return one ? dotted(against(one) ?? one.description, size(one.size_mb)) : t("voice.in_use");
  };
  /** One way beside the three: its name and what speaks for it. */
  const row = (id: string) => (
    <button key={id} type="button" role="radio" aria-checked={id === selected} data-voice={id} onClick={() => choose(id)} className="flex w-full cursor-pointer items-start gap-[12px] px-[16px] py-[9px] text-start [@media(max-height:600px)]:py-[5px] hover:bg-wash">
      <Radio checked={id === selected} className="mt-[1px]" />
      <span className="min-w-0 text-small leading-[1.45]">
        <b className="block font-[650]">{nameOf(id)}</b>
        <span className="text-ink-2">{lineOf(id)}</span>
      </span>
    </button>
  );
  /** What Apple's recogniser and OpenAI's need besides. */
  const needs = (id: EngineId | string | null) =>
    id === "apple" && permissions.rows.speech_recognition.status !== "granted" ? (
      <div className="rounded-card border border-line-strong px-[16px]">
        <PermissionRow name="speech_recognition" icon={<MicIcon />} why={t("permissions.why_speech_recognition")} row={permissions.rows.speech_recognition} onRequest={() => permissions.request("speech_recognition")} />
      </div>
    ) : id === "openai" ? (
      <OpenAIKey page={config.key_pages.openai} kept={config.signed_in.speech} />
    ) : null;

  /** That there is no room for the one that is picked, or was none for the best, and what to do. */
  const room = (() => {
    if (!list || list.free_bytes === null || !model || !best) return null;
    const free = size(list.free_bytes / 1e6);
    if (full) {
      const other = smallerOne(list);
      return (
        <p role="alert" data-testid="no-room" className="m-0 rounded-card bg-warning-wash px-[16px] py-[10px] text-small">
          {sentences(t("voice.no_room", { name: model.name, size: size(model.size_mb), free }), !other && t("setup.no_room_at_all"))}{" "}
          {other && <TextLink onClick={() => choose(other.id)}>{t("setup.take_smaller", { name: other.name, size: size(other.size_mb) })}</TextLink>}
        </p>
      );
    }
    return smaller && model === smaller && waits ? (
      <p role="status" data-testid="no-room" className="m-0 rounded-card bg-warning-wash px-[16px] py-[10px] text-small">
        {t("setup.picked_smaller", { free, size: size(best.size_mb), name: smaller.name })}
      </p>
    ) : null;
  })();

  const apart = models.filter((m) => !picksOf(list).some((p) => p.model.id === m.id)).map((m) => m.id);
  // Where the best model of the list still often mishears one of their languages, or does not know it, the
  // system's own recogniser, which needs no download, is worth a try, and in sight.
  const beside = [...(selected && !picked ? [selected] : []), ...(best && against(best) && engines.includes("apple") && selected !== "apple" ? ["apple"] : [])];
  const strange = selected && !isEngine(selected) && (list || unavailable) && !model ? [selected] : [];
  // On a disk without room for any model, those that download nothing come first: the page sent them here for one.
  const light: string[] = list && best && !hasRoom(best, list) && !smaller ? engines.filter((id) => id !== "whisper") : [];
  const others = (
    <div role="radiogroup" aria-label={t("voice.others")} className="min-h-0 w-full flex-1 divide-y divide-line overflow-y-auto rounded-panel border border-line-strong text-start">
      {[...strange, ...light, ...apart, ...engines.filter((id) => !light.includes(id))].map(row)}
    </div>
  );

  if (open)
    return (
      <OnboardingShell
        progress={progress}
        onBack={() => setOpen(false)}
        primary={
          <Button variant="primary" size="lg" onClick={() => setOpen(false)}>
            {t("common.done")}
          </Button>
        }
      >
        <ScreenMain layout="top" align="stretch" header={<ScreenHeader title={t("voice.recogniser")} />}>
          {others}
        </ScreenMain>
      </OnboardingShell>
    );

  return (
    <OnboardingShell
      progress={progress}
      onBack={onBack}
      hint={problem && <span className="text-warning">{problem}</span>}
      primary={
        <Button variant="primary" size="lg" disabled={!selected || full} onClick={() => void commit(selected!)}>
          {t(model && waits ? (download.state === "failed" ? "download.retry" : "setup.download_and_go_on") : "common.continue")}
        </Button>
      }
    >
      <ScreenMain layout="top" align="stretch" header={<ScreenHeader title={t("setup.speech")} sub={t(selected === "openai" ? "setup.speech_sub_sent" : "setup.speech_sub")} />}>
        <div className="flex min-h-0 w-full flex-col gap-[14px] overflow-y-auto text-start [@media(max-height:600px)]:gap-[8px]">
          <div className="flex flex-col gap-[8px] [@media(max-height:600px)]:gap-[5px]">
            <span className="flex items-baseline justify-between gap-[12px] text-small">
              <b className="font-semibold">{t("setup.for_languages")}</b>
              <span className="min-w-0 text-end text-ink-2">
                {languages.map((code) => nativeName(listedAs(code))).join(t("meta.comma"))}{" "}
                <TextLink aria-label={t("common.change_it", { name: t("voice.languages") })} onClick={() => set({ step: "languages" })}>
                  {t("common.change")}
                </TextLink>
              </span>
            </span>
            {unavailable && (
              <p role="status" className="m-0 rounded-card bg-warning-wash px-[16px] py-[10px] text-small">
                {t("voice.unavailable", { why: unavailable })}
              </p>
            )}
            {list && <VoiceCards list={list} selected={selected} onChoose={choose} />}
            {(list || unavailable) && (
              <>
                {beside.length > 0 && (
                  <div role="radiogroup" aria-label={t("voice.recogniser")} className={`divide-y divide-line rounded-card border-[1.5px] ${picked ? "border-line-strong" : "border-plum-pick"}`}>
                    {beside.map(row)}
                  </div>
                )}
                <span className="flex flex-wrap items-baseline justify-between gap-x-[16px] text-small">
                  <TextLink onClick={() => setOpen(true)}>{t("setup.other_options")}</TextLink>
                  {model && download.state === "none" && !full && (
                    <span data-testid="download-about" className="text-ink-2">
                      {t("setup.meanwhile", { minutes: minutesFor(model.size_mb) })}
                    </span>
                  )}
                </span>
              </>
            )}
            {room}
            {needs(selected)}
            {model && !full && <DownloadLine model={model} button={TextLink} />}
          </div>
          <TryVoice permissions={permissions} writes={writes} before={() => (writes ? save(selected!) : Promise.resolve())} />
        </div>
      </ScreenMain>
    </OnboardingShell>
  );
};
