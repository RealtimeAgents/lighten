// Voice: how what the user says with the talk key becomes text: their languages, and which characters
// Chinese is written in, which recogniser
// writes it down (three models picked for these languages, each with what speaks for it in words;
// the other ways and the other models behind a link), and the microphone. A choice is saved at once,
// and a model downloads in the background. Live has nothing to do with it.
import React, { useEffect, useState } from "react";
import { bridge } from "../../host";
import { dotted, language, size, t } from "../../i18n";
import { OpenAIKey } from "../../KeyPage";
import { ChineseCharacters } from "../../onboarding/LanguageList";
import { isChinese, LANGUAGES, languageName, listedAs } from "../../onboarding/languages";
import { MicIcon, PermissionRow } from "../../onboarding/screens/Permissions";
import { ENGINES, hasRoom, isEngine, startDownload, useDownload, voiceIdOf, downloads, type EngineId, type PickRole, type SpeechList, type SpeechModel } from "../../onboarding/speech";
import { suggestedLanguages } from "../../onboarding/store";
import { usePermissions } from "../../onboarding/usePermissions";
import { system } from "../../system";
import { arrows, Button, Radio } from "../../ui";
import { against, DownloadLine, picksOf } from "../../voice/VoiceChoices";
import { HotkeyRow } from "../HotkeyRow";
import { goTo } from "../Search";
import { useSettingsApp } from "../app";
import { isDefault } from "../state";
import { Arrow, Chip, Good, Link, PageHead, selectClass, SettingRow, SettingsGroup, words } from "../ui";

const Languages: React.FC<{ languages: string[] }> = ({ languages }) => {
  const { info, refresh } = useSettingsApp();
  const [problem, setProblem] = useState<string | null>(null);
  const usual = suggestedLanguages(info.preferred_languages);
  const set = async (next: string[]) => {
    try {
      await bridge.call("config.setLanguages", { languages: next });
      setProblem(null);
      await refresh();
    } catch (e) {
      setProblem(words(e));
    }
  };
  return (
    <SettingRow
      id="languages"
      title={
        <span className="flex flex-wrap gap-[6px]">
          {languages.map((code) => (
            <Chip key={code} name={languageName(listedAs(code))} disabled={languages.length === 1} onRemove={() => set(languages.filter((l) => l !== code))} />
          ))}
        </span>
      }
      onReset={() => set(usual)}
      isDefault={isDefault(languages, usual)}
      problem={problem}
      below={languages.some(isChinese) && <ChineseCharacters picked={languages} onPick={(next) => void set(next)} />}
    >
      <select value="" aria-label={t("voice.add_language")} onChange={(e) => e.target.value && set([...languages, e.target.value])} className={selectClass}>
        <option value="">{t("common.add_more")}</option>
        {LANGUAGES.filter((l) => !languages.some((one) => listedAs(one) === l)).map((l) => (
          <option key={l} value={l}>
            {languageName(l)}
          </option>
        ))}
      </select>
    </SettingRow>
  );
};

/** One way to be heard: its name and what speaks for it; picked, what it still needs under it. */
const Way: React.FC<{ id: string; name: string; line: string; picked: boolean; onPick: () => void; children?: React.ReactNode }> = ({ id, name, line, picked, onPick, children }) => (
  <div data-voice={id} className={picked ? "bg-wash" : ""}>
    <button type="button" role="radio" aria-checked={picked} onClick={onPick} className="flex w-full cursor-pointer items-start gap-3 px-4 py-[10px] text-start hover:bg-wash">
      <Radio checked={picked} className="mt-[2px]" />
      <span className="min-w-0 wrap-anywhere">
        <span className={`block text-body leading-[22px] ${picked ? "font-semibold" : ""}`}>{name}</span>
        <span className="block text-small leading-[19px] text-ink-2">{line}</span>
      </span>
    </button>
    {picked && children && <div className="px-4 pb-[12px] ps-[46px] empty:hidden">{children}</div>}
  </div>
);

const Outline: React.FC<React.ButtonHTMLAttributes<HTMLButtonElement>> = (props) => <Button variant="outline" {...props} />;

/** How far the download of the model in use is; one that is not here and not on its way can be fetched. */
const Progress: React.FC<{ model: SpeechModel }> = ({ model }) => {
  if (useDownload(model).state !== "none") return <DownloadLine model={model} button={Outline} />;
  return (
    <div className="flex items-center justify-between gap-x-[16px] text-small text-ink-2">
      {t("setup.talk_not_here")}
      <Outline onClick={() => void startDownload(model.id)} className="shrink-0">
        {t("setup.download")}
      </Outline>
    </div>
  );
};

/** The ways besides the models of the list that hear on this computer alone. */
const LOCAL: EngineId[] = ["apple", "whisper"];

const Recogniser: React.FC<{ languages: string[] }> = ({ languages }) => {
  const { config, refresh } = useSettingsApp();
  const permissions = usePermissions();
  const [list, setList] = useState<SpeechList | null>(null);
  const [unavailable, setUnavailable] = useState<string | null>(null);
  const [all, setAll] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  useEffect(() => {
    bridge.call<SpeechList>("speech.models", { languages }).then(
      (l) => {
        setList(l);
        setUnavailable(null);
      },
      (e) => setUnavailable(words(e)),
    );
  }, [languages.join(","), language()]);

  // Without a model nothing is heard yet: that is what is so now, and marked.
  const chosen = voiceIdOf(config.voice) ?? "off";
  const pick = async (id: string) => {
    if (id === chosen) return;
    setProblem(null);
    const model = list?.models.find((m) => m.id === id);
    if (list && model && !hasRoom(model, list)) return setProblem(t("voice.no_room", { name: model.name, size: size(model.size_mb), free: size(list.free_bytes! / 1e6) }));
    try {
      await bridge.call("config.setVoice", isEngine(id) ? { engine: id } : { engine: "local", model: id });
      const state = downloads.getState()[id]?.state;
      if (model && !model.downloaded && (!state || state === "failed" || state === "stopped")) startDownload(id);
      await refresh();
    } catch (e) {
      setProblem(words(e));
    }
  };

  const picks = picksOf(list);
  const model = (m: SpeechModel, role?: PickRole) => {
    // Of the languages the user speaks, the first it does not know speaks against it the most.
    const line = dotted(against(m) ?? (role ? t(`voice.${role}_line`) : m.description), size(m.size_mb), t("voice.stays_here"));
    return (
      <Way key={m.id} id={m.id} name={role ? t("meta.named", { name: t(`voice.${role}`), value: m.name }) : m.name} line={line} picked={m.id === chosen} onPick={() => pick(m.id)}>
        <Progress model={m} />
      </Way>
    );
  };
  const engine = (id: EngineId) => (
    <Way key={id} id={id} name={t(`engines.${id}`)} line={dotted(t(`engines.${id}_line`), LOCAL.includes(id) && t("voice.stays_here"))} picked={id === chosen} onPick={() => pick(id)}>
      {id === "openai" ? (
        <OpenAIKey page={config.key_pages.openai} kept={config.signed_in.speech} />
      ) : id === "apple" && permissions.rows.speech_recognition.status !== "granted" ? (
        <PermissionRow
          name="speech_recognition"
          icon={<MicIcon />}
          why={t("permissions.why_speech_recognition")}
          row={permissions.rows.speech_recognition}
          onRequest={() => permissions.request("speech_recognition")}
        />
      ) : null}
    </Way>
  );
  const engines = ENGINES.filter((id) => system.engines.includes(id));
  const others = (list?.models ?? []).filter((m) => !picks.some((p) => p.model.id === m.id));
  /** The chosen one is always in sight, wherever it belongs. */
  const shown = all || !!unavailable;
  const apart = !shown && chosen ? { model: others.find((m) => m.id === chosen), engine: engines.find((id) => id === chosen) } : {};
  // One that the file names and this list does not have.
  const strange = chosen && !isEngine(chosen) && (list || unavailable) && !list?.models.some((m) => m.id === chosen) ? chosen : null;
  return (
    <SettingsGroup id="recogniser" title={t("voice.recogniser")}>
      {unavailable && (
        <p role="status" className="m-0 rounded-t-card bg-warning-wash px-4 py-[10px] text-small">
          {t("voice.unavailable", { why: unavailable })}
        </p>
      )}
      {/* Choosing one may download it: the arrows only go there. */}
      <div role="radiogroup" aria-label={t("voice.recogniser")} onKeyDown={arrows(false)} className="divide-y divide-line">
        {strange && <Way id={strange} name={strange} line={t("voice.in_use")} picked onPick={() => {}} />}
        {picks.map(({ role, model: m }) => model(m, role))}
        {apart.model && model(apart.model)}
        {apart.engine && engine(apart.engine)}
        {shown && others.map((m) => model(m))}
        {shown && engines.map(engine)}
      </div>
      {!unavailable && list && (
        <div className="px-4 py-[10px]">
          <Link onClick={() => setAll(!all)} aria-expanded={all} className="text-small">
            {t(all ? "voice.fewer" : "voice.others")} <Arrow open={all} />
          </Link>
        </div>
      )}
      {problem && <p role="alert" className="m-0 px-4 py-[10px] text-small text-warning">{problem}</p>}
    </SettingsGroup>
  );
};

const Microphone: React.FC = () => {
  const permissions = usePermissions();
  const { status, asked } = permissions.rows.microphone;
  return (
    <SettingsGroup title={t("permissions.microphone")}>
      <SettingRow id="microphone" title={t("voice.microphone")}>
        {status === "granted" ? (
          <Good>{t("permissions.given")}</Good>
        ) : status === "checking" ? null : (
          <Button variant="outline" disabled={status === "waiting"} onClick={() => permissions.request("microphone")}>
            {t(asked ? "system.settings" : "common.allow")}
          </Button>
        )}
      </SettingRow>
    </SettingsGroup>
  );
};

export const Voice: React.FC = () => {
  const { info, config, store } = useSettingsApp();
  const languages = config.languages ?? suggestedLanguages(info.preferred_languages);
  return (
    <>
      <PageHead title={t("pages.voice")} lead={system.has.live ? undefined : t("voice.no_live")} />
      {system.has.live && (
        <Link onClick={() => goTo(store, "team", "team-live")} className="-mt-[12px] self-start text-small">
          {t("voice.live_there")}
        </Link>
      )}
      {/* How one talks at all, which General has among the keys. */}
      <SettingsGroup title={t("voice.key")}>
        <HotkeyRow name="talk" />
      </SettingsGroup>
      <SettingsGroup title={t("voice.languages")}>
        <Languages languages={languages} />
      </SettingsGroup>
      <Recogniser languages={languages} />
      <Microphone />
    </>
  );
};
