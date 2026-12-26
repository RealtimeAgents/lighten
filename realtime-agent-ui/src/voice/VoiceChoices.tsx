// Three picks for the chosen languages (Recommended, Faster, More accurate). They say in words what
// speaks for each, without grades and bars. The setup shows them as cards beside each other, Settings
// as rows of its own.
import React from "react";
import { dotted, size, t } from "../i18n";
import costs from "../onboarding/costs.json";
import { languageName, listedAs } from "../onboarding/languages";
import { startDownload, stopDownload, useDownload, type Download, type PickRole, type SpeechList, type SpeechModel } from "../onboarding/speech";
import { arrows, DoneMark, ProgressLine, Radio } from "../ui";

const ROLES: PickRole[] = ["recommended", "faster", "accurate"];

/** What a download has done, in words: "Downloading 41%, 960 MB of 2.3 GB". */
export const downloadWords = (d: Download, sizeMb: number): string | null => {
  switch (d.state) {
    case "downloading":
    case "stopped": {
      const total = d.total > 0 ? d.total / 1e6 : sizeMb;
      const percent = total ? Math.min(99, Math.floor((d.done / 1e6 / total) * 100)) : 0;
      return t(d.state === "stopped" ? "download.stopped_at" : "download.progress", { percent, done: size(d.done / 1e6), all: size(total) });
    }
    case "checking":
      return t("download.checking");
    case "failed":
      return d.detail || t("download.stopped");
    default:
      return null;
  }
};

/** What the user can do about a download as it stands: stop it, go on with it, or try it again. */
export const wayOn = (d: Download, id: string): { label: string; act: () => void } | null => {
  switch (d.state) {
    case "downloading":
      return { label: t("download.stop"), act: () => void stopDownload(id, d) };
    case "stopped":
      return { label: t("download.resume"), act: () => void startDownload(id, d) };
    case "failed":
      return { label: t("common.try_again"), act: () => void startDownload(id, d) };
    default:
      return null;
  }
};

/** How far a model's download is, with `button` for what can be done about it; nothing for one that is
 * here, or was never begun. */
export const DownloadLine: React.FC<{ model: SpeechModel; button: React.FC<React.ButtonHTMLAttributes<HTMLButtonElement>> }> = ({ model, button: Act }) => {
  const d = useDownload(model);
  const line = downloadWords(d, model.size_mb);
  if (!line) return null;
  const way = wayOn(d, model.id);
  const far = d.state === "downloading" || d.state === "stopped" ? d.done / (d.total || model.size_mb * 1e6) : 1;
  return (
    <div data-testid="download-line" className="flex flex-col gap-[6px] text-small">
      {d.state !== "failed" && <ProgressLine value={far} busy={d.state === "checking"} />}
      <div className="flex items-center justify-between gap-x-[16px]">
        <span className={`tabular-nums ${d.state === "failed" ? "text-warning" : "text-ink-2"}`}>{line}</span>
        {way && (
          <Act onClick={way.act} className="shrink-0">
            {way.label}
          </Act>
        )}
      </div>
    </div>
  );
};

/** About so many minutes a download takes on a usual line at home: how long is the first thing one asks. */
export const minutesFor = (sizeMb: number) => Math.max(1, Math.round((sizeMb * 8) / costs.usual_mbit / 60));

/** The picks that the list has, by role. */
export const picksOf = (list: SpeechList | null): { role: PickRole; model: SpeechModel }[] => {
  if (!list) return [];
  const byId = new Map(list.models.map((m) => [m.id, m]));
  return ROLES.flatMap((role) => {
    const model = byId.get(list.picks[role] ?? "");
    return model ? [{ role, model }] : [];
  });
};

/** What speaks against a model for whoever speaks these languages; null when nothing does. */
export const against = ({ missing, weak }: SpeechModel): string | null => {
  const names = (codes: string[]) => ({ languages: codes.map((code) => languageName(listedAs(code))).join(t("meta.comma")) });
  return missing.length ? t("voice.lacks", names(missing)) : weak.length ? t("voice.weak", names(weak)) : null;
};

/** One pick as a card: its part, which model it is, what speaks for it or against it, and its size, or that
 * it is here. */
const Card: React.FC<{ role: PickRole; model: SpeechModel; checked: boolean; onChoose: () => void }> = ({ role, model, checked, onChoose }) => {
  const d = useDownload(model);
  return (
    <button
      type="button"
      role="radio"
      aria-checked={checked}
      data-voice={model.id}
      onClick={onChoose}
      className={`flex min-w-0 cursor-pointer flex-col rounded-card border-[1.5px] bg-background px-[14px] py-[11px] text-start text-small leading-[1.45] hover:bg-wash ${checked ? "border-plum-pick" : "border-line-strong hover:border-ink-2"}`}
    >
      <span className="flex items-center justify-between gap-[8px]">
        <b className="text-body font-[650]">{t(`voice.${role}`)}</b>
        <Radio checked={checked} />
      </span>
      <span className="mt-[2px]">{model.name}</span>
      <span className="text-ink-2">{dotted(against(model) ?? t(`voice.${role}_line`), d.state !== "ready" && size(model.size_mb))}</span>
      {d.state === "ready" && (
        <span className="mt-auto inline-flex items-center gap-[6px] pt-[4px] text-ink-2">
          <DoneMark /> {t("voice.on_this")}
        </span>
      )}
    </button>
  );
};

export const VoiceCards: React.FC<{ list: SpeechList; selected: string | null; onChoose: (id: string) => void }> = ({ list, selected, onChoose }) => (
  // Choosing one downloads it: the arrows only go there.
  <div role="radiogroup" aria-label={t("voice.recogniser")} onKeyDown={arrows(false)} className="grid w-full flex-none auto-cols-fr grid-flow-col gap-[10px]">
    {picksOf(list).map(({ role, model }) => (
      <Card key={model.id} role={role} model={model} checked={model.id === selected} onChoose={() => onChoose(model.id)} />
    ))}
  </div>
);
