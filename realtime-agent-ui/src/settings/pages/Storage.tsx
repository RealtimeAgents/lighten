// Storage: how much the app takes on this computer; the speech models among it, which can be deleted here
// but for the one in use; and how long and how much is kept of the tasks' records, whether with screenshots,
// the folder, and a way to delete them all. The sizes come a moment after the page.
import React, { useCallback, useEffect, useState } from "react";
import { bridge } from "../../host";
import { bytes, dotted, size as sized, t } from "../../i18n";
import { downloads } from "../../onboarding/speech";
import { Button, Switch } from "../../ui";
import { useSetting, useSettingsApp, useSwitch } from "../app";
import { useEscape } from "../escape";
import { isDefault, type HistoryTask } from "../state";
import { Good, PageHead, selectClass, SettingRow, SettingsGroup, words } from "../ui";

/** `storage.get`, in bytes. */
interface Taken {
  /** All that is in the app's folder. */
  bytes: number;
  models: { id: string; name: string; bytes: number; half: boolean; in_use: boolean }[];
  records: number;
}

const inWords = (all: number) => sized(all / 1e6);

/** The speech models there are, each with a way to delete it but for the one that is in use. */
const Models: React.FC<{ models: Taken["models"]; onGone: () => Promise<void> }> = ({ models, onGone }) => {
  const [problem, setProblem] = useState<{ id: string; words: string } | null>(null);
  const remove = async (id: string) => {
    try {
      await bridge.call("speech.delete", { id });
      setProblem(null);
      // What the page knows of an earlier download of it holds no longer.
      downloads.setState({ [id]: { state: "none" } });
      await onGone();
    } catch (e) {
      setProblem({ id, words: words(e) });
    }
  };
  return (
    <SettingsGroup id="speech-models" title={dotted(t("storage.models"), inWords(models.reduce((sum, one) => sum + one.bytes, 0)))} line={models.some((one) => !one.in_use) && t("storage.again")}>
      {models.map((one) => (
        <SettingRow key={one.id} id={`speech-${one.id}`} title={one.name} line={dotted(inWords(one.bytes), one.half && t("storage.half"))} problem={problem?.id === one.id ? problem.words : null}>
          {one.in_use ? (
            <Good>{t("storage.used")}</Good>
          ) : (
            <Button variant="outline" aria-label={t("kept.delete_it", { name: one.name })} onClick={() => void remove(one.id)}>
              {t("history.delete")}
            </Button>
          )}
        </SettingRow>
      ))}
      {!models.length && <p className="m-0 px-4 py-3 text-small text-ink-2">{t("storage.none")}</p>}
    </SettingsGroup>
  );
};

/** A few values to choose from: `own` is the file's, when it is none of them. */
const Pick: React.FC<{ value: number; among: number[]; label: string; say: (value: number) => string; onPick: (value: number) => void }> = ({ value, among, label, say, onPick }) => (
  <select className={selectClass} aria-label={label} value={value} onChange={(e) => onPick(Number(e.target.value))}>
    {(among.includes(value) ? among : [value, ...among]).map((one) => (
      <option key={one} value={one}>
        {say(one)}
      </option>
    ))}
  </select>
);

/** In the file 0 is without an end, which nobody means who types it: both are chosen by their words. */
const DAYS = [7, 30, 365, 0];
const lasting = (n: number) => (n === 0 ? t("storage.for_ever") : n === 365 ? t("storage.a_year") : t("storage.for", { count: n }));
const MB = [512, 1024, 5 * 1024, 10 * 1024, 20 * 1024, 0];
const size = (mb: number) => (mb === 0 ? t("common.no_limit") : mb < 1024 ? bytes(mb, "megabyte") : bytes(mb / 1024, "gigabyte", 0, 2));

/** How long and how much is kept of the tasks' records, and where; and all of them deleted, after a question.
 * `tasks` is how many are over. */
const Records: React.FC<{ title: string; tasks: number; onClear: () => Promise<void> }> = ({ title, tasks, onClear }) => {
  const { records } = useSettingsApp().settings.files;
  const days = useSetting("records_keep_days");
  const most = useSetting("records_max_mb");
  const frames = useSwitch("save_frames");
  const [problem, setProblem] = useState<string | null>(null);
  const [sure, setSure] = useState(false);
  useEscape(sure, () => setSure(false));
  const reveal = () => bridge.call("files.reveal", { name: "records" }).then(() => setProblem(null), (e) => setProblem(words(e)));
  return (
    <SettingsGroup title={title}>
      <SettingRow id="records_keep_days" title={t("storage.days")} onReset={days.reset} isDefault={isDefault(days.value, days.fallback)} problem={days.problem}>
        <Pick value={days.value ?? 0} among={DAYS} label={t("storage.days")} say={lasting} onPick={days.set} />
      </SettingRow>
      <SettingRow id="records_max_mb" title={t("storage.most")} onReset={most.reset} isDefault={isDefault(most.value, most.fallback)} problem={most.problem}>
        <Pick value={most.value ?? 0} among={MB} label={t("storage.most")} say={size} onPick={most.set} />
      </SettingRow>
      <SettingRow {...frames.row} title={t("storage.frames")} line={t("storage.frames_line")}>
        <Switch {...frames.toggle} />
      </SettingRow>
      <SettingRow id="records" title={t("storage.folder")} problem={problem}>
        {records ? (
          <Button variant="outline" title={records} onClick={reveal}>
            {t("system.show")}
          </Button>
        ) : (
          <span className="text-body text-ink-2">{t("storage.no_folder")}</span>
        )}
      </SettingRow>
      {tasks > 0 && (
        <SettingRow
          id="records_clear"
          title={t("storage.clear")}
          below={
            // Not where the first click was: a double one deletes nothing.
            sure && (
              <div className="flex flex-wrap items-center justify-end gap-2">
                <span className="me-auto text-small text-ink-2">{t("storage.clear_sure", { count: tasks })}</span>
                <Button variant="outline" onClick={() => setSure(false)}>
                  {t("common.cancel")}
                </Button>
                <Button variant="outline" className="text-error" onClick={() => void onClear().then(() => setSure(false))}>
                  {t("storage.clear_yes")}
                </Button>
              </div>
            )
          }
        >
          <Button variant="outline" disabled={sure} onClick={() => setSure(true)}>
            {t("storage.clear_more")}
          </Button>
        </SettingRow>
      )}
    </SettingsGroup>
  );
};

export const Storage: React.FC = () => {
  const [taken, setTaken] = useState<Taken | null>(null);
  const [over, setOver] = useState(0);
  const [problem, setProblem] = useState<string | null>(null);
  // Neither waits for the other: the records of long ago may be read for the first time.
  const load = useCallback(async () => {
    const count = bridge.call<{ tasks: HistoryTask[] }>("history.list").then(({ tasks }) => setOver(tasks.filter((task) => task.outcome !== "running").length));
    const sizes = bridge.call<Taken>("storage.get").then(setTaken);
    await Promise.all([count, sizes]).then(() => setProblem(null), (e) => setProblem(words(e)));
  }, []);
  useEffect(() => void load(), [load]);
  const clear = () => bridge.call("history.clear").then(load, (e) => setProblem(words(e)));
  return (
    <>
      <PageHead title={t("pages.storage")} />
      {problem && <p role="alert" className="m-0 text-small text-warning">{problem}</p>}
      {(taken || !problem) && (
        <p role="status" data-testid="taken" className="m-0 text-body text-ink-2">
          {taken ? t("storage.all", { size: inWords(taken.bytes) }) : t("storage.counting")}
        </p>
      )}
      {taken && <Models models={taken.models} onGone={load} />}
      <Records title={dotted(t("storage.records"), taken && inWords(taken.records))} tasks={over} onClear={clear} />
    </>
  );
};
