// Memory: what is remembered of the user (`memory.*`), a line each: to read, find, change, switch
// off and delete, one or all; one added by hand; whether it is used at all, and whether a model may
// propose something for it; and where it is.
import React, { useCallback, useEffect, useState } from "react";
import { bridge } from "../../host";
import { t } from "../../i18n";
import { usedWords } from "../../policy";
import { Button, Switch } from "../../ui";
import { visible } from "../../visible";
import { useSwitch } from "../app";
import { AddRow, fieldClass, Link, PageHead, SettingRow, SettingsGroup, words } from "../ui";

interface One {
  id: number;
  text: string;
  /** It goes with every task. */
  always: boolean;
  on: boolean;
  /** The day it was kept, "2026-12-24". */
  made: string;
  /** What the user had asked for then; null for one they wrote here. */
  task: string | null;
  used: number;
  last: string | null;
}

interface List {
  problem: string | null;
  memories: One[];
}

/** From so many on there is a field to find one, and only the newest are shown at first. */
const MANY = 8;

/** The text of one, and whether it goes with every task: for one that is there, or a new one. */
const Form: React.FC<{ label: string; text: string; always: boolean; onSave: (text: string, always: boolean) => Promise<boolean>; onCancel?: () => void }> = ({ label, text, always, onSave, onCancel }) => {
  const [draft, setDraft] = useState(text);
  const [every, setEvery] = useState(always);
  const same = draft.trim() === text && every === always;
  return (
    <form
      className="flex flex-col gap-2"
      onSubmit={(e) => {
        e.preventDefault();
        void onSave(draft.trim(), every);
      }}
    >
      <input value={draft} autoFocus maxLength={300} onChange={(e) => setDraft(e.target.value)} aria-label={label} placeholder={t("memory.example")} className={`${fieldClass} w-full`} />
      <div className="flex flex-wrap items-center justify-between gap-2">
        <label className="flex cursor-pointer items-center gap-2 text-small">
          <input type="checkbox" checked={every} onChange={(e) => setEvery(e.target.checked)} />
          {t("memory.every")}
        </label>
        <span className="ms-auto flex gap-2">
          {onCancel && (
            <Button variant="outline" type="button" onClick={onCancel}>
              {t("common.cancel")}
            </Button>
          )}
          <Button type="submit" disabled={!draft.trim() || same}>
            {t("common.save")}
          </Button>
        </span>
      </div>
    </form>
  );
};

const MemoryRow: React.FC<{ one: One; off: boolean; change: (method: string, params: object) => Promise<string | null> }> = ({ one, off, change }) => {
  const [problem, setProblem] = useState<string | null>(null);
  const [sure, setSure] = useState(false);
  const run = async (method: string, params: object) => {
    const wrong = await change(method, params);
    setProblem(wrong);
    return wrong === null;
  };
  const text = visible(one.text);
  const from = one.task === null ? t("memory.by_hand", { day: one.made }) : t("memory.from", { day: one.made, task: visible(one.task) });
  const line = [
    !one.on && t("memory.off"),
    one.always && t("memory.every"),
    from,
    one.used > 0 && one.last && !one.always && `${t("memory.used", { count: one.used })}${t("meta.comma")}${usedWords(one.last, new Date())}`,
  ]
    .filter(Boolean)
    .join(" · ");
  return (
    <SettingRow
      id={`memory-${one.id}`}
      title={text}
      line={line}
      off={off || !one.on}
      problem={problem}
      more={{
        label: t("memory.change"),
        children: (
          <div className="flex flex-col gap-3 px-4 py-[10px]">
            <Form key={`${one.text}-${one.always}`} label={t("memory.its_text")} text={one.text} always={one.always} onSave={(text, always) => run("memory.set", { id: one.id, text, always })} />
            <div className="flex flex-wrap items-center justify-end gap-2">
              {sure && <span className="text-small text-ink-2">{t("memory.sure")}</span>}
              <Button variant="outline" className="text-error" onClick={() => (sure ? void run("memory.remove", { ids: [one.id] }) : setSure(true))}>
                {t(sure ? "memory.delete" : "memory.delete_more")}
              </Button>
              {sure && (
                <Button variant="outline" onClick={() => setSure(false)}>
                  {t("common.cancel")}
                </Button>
              )}
            </div>
          </div>
        ),
      }}
    >
      <Switch checked={one.on} onChange={(on) => void run("memory.set", { id: one.id, on })} ariaLabelledBy={`memory-${one.id}-title`} disabled={off} />
    </SettingRow>
  );
};

export const Memory: React.FC = () => {
  const [list, setList] = useState<List | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [find, setFind] = useState("");
  const [all, setAll] = useState(false);
  const [doing, setDoing] = useState<"add" | "clear" | null>(null);
  const uses = useSwitch("memory");
  const asks = useSwitch("memory_ask");
  const load = useCallback(async () => setList(await bridge.call<List>("memory.list")), []);
  // Again when the user comes back to the window: something may have been remembered meanwhile.
  useEffect(() => {
    const read = () => void load().catch((e) => setProblem(words(e)));
    read();
    window.addEventListener("focus", read);
    return () => window.removeEventListener("focus", read);
  }, [load]);
  /** What the app refuses, in words; null when it is done. */
  const change = async (method: string, params: object) => {
    try {
      await bridge.call(method, params);
      await load();
      return null;
    } catch (e) {
      return words(e);
    }
  };
  const under = async (method: string, params: object) => {
    const wrong = await change(method, params);
    setProblem(wrong);
    if (wrong === null) setDoing(null);
    return wrong === null;
  };
  const memories = list?.memories ?? [];
  const wanted = find.trim().toLowerCase();
  const found = memories.filter((one) => `${one.text}\n${one.task ?? ""}`.toLowerCase().includes(wanted));
  const shown = all || wanted ? found : found.slice(0, MANY);
  const reveal = () => void bridge.call("files.reveal", { name: "memory" }).then(() => setProblem(null), (e) => setProblem(words(e)));
  return (
    <>
      <PageHead title={t("pages.memory")} lead={t("memory.lead")} />
      <SettingsGroup id="memories" title={t("memory.kept")}>
        {memories.length > MANY && (
          <div className="px-4 py-[10px]">
            <input type="search" value={find} onChange={(e) => setFind(e.target.value)} aria-label={t("memory.find")} placeholder={t("memory.find")} className={`${fieldClass} w-full`} />
          </div>
        )}
        {list && !list.problem && !memories.length && <SettingRow id="memory-none" title={t("memory.none")} line={t("memory.none_line")} />}
        {list?.problem && <SettingRow id="memory-unread" title={t("memory.unread")} problem={list.problem} />}
        {wanted && !found.length && <SettingRow id="memory-not-found" title={t("memory.not_found")} />}
        {shown.map((one) => (
          <MemoryRow key={one.id} one={one} off={!uses.on} change={change} />
        ))}
        {doing === "add" && (
          <div className="px-4 py-[10px]">
            <Form label={t("memory.new")} text="" always={false} onSave={(text, always) => under("memory.add", { text, always })} onCancel={() => setDoing(null)} />
          </div>
        )}
        {doing === "clear" && (
          <div role="group" aria-label={t("memory.clear")} className="flex flex-wrap items-center justify-end gap-2 px-4 py-[10px]">
            <span className="text-small text-ink-2">{t("memory.clear_sure", { count: memories.length })}</span>
            <Button variant="outline" className="text-error" onClick={() => void under("memory.remove", { ids: memories.map((one) => one.id) })}>
              {t("memory.clear_yes")}
            </Button>
            <Button variant="outline" onClick={() => setDoing(null)}>
              {t("common.cancel")}
            </Button>
          </div>
        )}
        {doing === null && !list?.problem && (
          <AddRow>
            {shown.length < found.length && <Link onClick={() => setAll(true)}>{t("lists.show_more", { count: found.length - shown.length })}</Link>}
            <Link onClick={() => setDoing("add")}>{t("memory.add")}</Link>
            {memories.length > 1 && <Link onClick={() => setDoing("clear")}>{t("memory.clear")}</Link>}
          </AddRow>
        )}
        {problem && (
          <p role="alert" className="m-0 px-4 py-[10px] text-small text-warning wrap-anywhere">
            {problem}
          </p>
        )}
      </SettingsGroup>
      <SettingsGroup title={t("memory.how")}>
        <SettingRow {...uses.row} title={t("memory.use")} line={t("memory.use_line")}>
          <Switch {...uses.toggle} />
        </SettingRow>
        <SettingRow {...asks.row} title={t("memory.ask")} line={t("memory.ask_line")} off={!uses.on}>
          <Switch {...asks.toggle} disabled={!uses.on} />
        </SettingRow>
        <SettingRow id="memory-file" title={t("memory.where")} line={t("memory.where_line")}>
          <Button variant="outline" disabled={!memories.length} onClick={reveal}>
            {t("system.show")}
          </Button>
        </SettingRow>
      </SettingsGroup>
    </>
  );
};
