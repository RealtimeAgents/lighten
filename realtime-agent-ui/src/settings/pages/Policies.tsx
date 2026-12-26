// Policies: the small programs that models wrote and the app keeps, whichever team they were written
// in (`kept.*`): each with a switch that keeps it from being offered to a model, its file, and in its
// menu its versions with the way back to one, another name, a copy for somebody else and a way out;
// those that wait for the user's word first; the tools the policies are made of, in rows of the same kind; and what is asked about
// writing and keeping one. Whether a team writes policies, and who writes them, is the team's: the
// switch of the team in use stands on top here too.
import React, { useCallback, useEffect, useRef, useState } from "react";
import { bridge } from "../../host";
import { dotted, language, sentences, t } from "../../i18n";
import { called, didWell, keepWords, plain, usedWords, type Told } from "../../policy";
import { Button, copy, Switch } from "../../ui";
import { visible } from "../../visible";
import { useSettingsApp, useSwitch } from "../app";
import { goTo } from "../Search";
import { titlesOf } from "../state";
import type { Team, Teams } from "../team";
import { AddRow, fieldClass, Link, PageHead, saySaved, SettingRow, SettingsGroup, words } from "../ui";
import { useEscape } from "../escape";
import { Menu } from "../Menu";

/** A version by its number, which it keeps, and what it changed, as the model that wrote it says; null where it said nothing. */
type Changed = { number: number; changed?: string | null };
type Policy = Told & Changed & { name: string; on: boolean; older: (Told & Changed)[] };
interface Tool {
  name: string;
  on: boolean;
  /** What it does. */
  does: string;
  by: string;
}
/** One that waits for the user, beside the one whose place it would take. */
type Waiting = Told & { name: string; before: Told | null; days_left: number };

interface Shelf {
  waiting: Waiting[];
  policies: Policy[];
  tools: Tool[];
}

/** So many are shown at first. */
const FIRST = 5;

/** Who wrote it: a policy names its model and the day, "sol, 2026-12-23". */
const useWriter = () => {
  const titles = titlesOf(useSettingsApp().settings.models);
  return (by: string) => {
    const [model] = by.split(", ");
    // Where from is no matter here: "GPT-6.1 Terra · ChatGPT".
    return t("kept.by", { model: titles[model]?.split(" · ")[0] ?? model });
  };
};

/** What fails is said where it was tried. */
const useWork = (after: () => Promise<void>) => {
  const [problem, setProblem] = useState<string | null>(null);
  const run = async (work: () => Promise<unknown>) => {
    try {
      await work();
      setProblem(null);
    } catch (e) {
      setProblem(words(e));
    }
  };
  const change = (method: string, params: object) =>
    run(async () => {
      await bridge.call(method, params);
      await after();
    });
  return { problem, run, change };
};

/** One policy or tool, as the methods name it. */
type It = { kind: "policy" | "tool"; name: string };

/** Shows its file, or that of an older version, in the system's own file browser. */
const ShowFile: React.FC<{ it: It; number?: number; run: (work: () => Promise<unknown>) => Promise<void> }> = ({ it, number, run }) => (
  <Button variant="outline" className="shrink-0 whitespace-nowrap" onClick={() => void run(() => bridge.call("files.reveal", { name: it.kind, file: it.name, number }))}>
    {t("system.show")}
  </Button>
);

/** Something in the menu of a row: a click does it, opens something under the row, or both. */
interface More {
  title: string;
  onClick?: () => void;
  opens?: (close: () => void) => React.ReactNode;
}

/** A policy or a tool: its name, what it is for in one line, which is whole under the pointer, its file, its menu, which ends
 * with Delete, and its switch. Only a policy has `facts` and `more`. */
const KeptRow: React.FC<{
  it: It;
  on: boolean;
  title: React.ReactNode;
  /** What a question about it calls it. */
  name: string;
  does: string;
  facts?: string;
  more?: More[];
  /** What is asked before it is deleted. */
  sure: string;
  work: ReturnType<typeof useWork>;
}> = ({ it, on, title, name, does, facts, more = [], sure, work: { problem, run, change } }) => {
  const id = `kept-${it.kind}-${it.name}`;
  const [open, setOpen] = useState<string | null>(null);
  const close = () => setOpen(null);
  useEscape(open !== null, close);
  const remove: More = {
    title: t("kept.delete_more"),
    opens: () => (
      <div role="group" aria-label={t("kept.delete_it", { name })} className="flex flex-wrap items-center justify-end gap-2 px-4 py-[10px]">
        <span className="me-auto text-small text-ink-2">{sure}</span>
        <Button variant="outline" className="text-error" onClick={() => void change("kept.remove", it)}>
          {t("kept.delete")}
        </Button>
        <Button variant="outline" onClick={close}>
          {t("kept.keep_it")}
        </Button>
      </div>
    ),
  };
  const all = [...more, remove];
  const under = all.find((one) => one.title === open)?.opens?.(close);
  return (
    <SettingRow
      id={id}
      title={title}
      line={
        <>
          <span className="block truncate" title={does}>
            {does}
          </span>
          {facts && <span className="block text-pretty">{facts}</span>}
        </>
      }
      problem={problem}
      more={{ open: !!under, children: under }}
    >
      <ShowFile it={it} run={run} />
      <Menu
        label={t("meta.named", { name: t("kept.more"), value: name })}
        shown={t("kept.more")}
        items={all.map((one) => ({
          title: one.title,
          removes: one === remove,
          onClick: () => {
            setOpen(one.opens ? one.title : null);
            one.onClick?.();
          },
        }))}
      />
      <Switch checked={on} onChange={(on) => void change("kept.set", { ...it, on })} ariaLabelledBy={`${id}-title`} />
    </SettingRow>
  );
};

const VersionRow: React.FC<{ policy: Policy; one: Told & Changed; onBack?: () => void }> = ({ policy, one, onBack }) => {
  const { problem, run } = useWork(async () => {});
  return (
    <SettingRow
      id={`version-${policy.name}-${one.number}`}
      title={t(onBack ? "kept.version" : policy.on ? "kept.now" : "kept.now_off", { number: one.number })}
      line={dotted(one.changed && visible(one.changed), didWell(one))}
      problem={problem}
    >
      <ShowFile it={{ kind: "policy", name: policy.name }} number={onBack && one.number} run={run} />
      {onBack && (
        <Button variant="outline" className="shrink-0 whitespace-nowrap" onClick={onBack}>
          {t("kept.back")}
        </Button>
      )}
    </SettingRow>
  );
};

const Rename: React.FC<{ title: string; onSave: (title: string) => void; onCancel: () => void }> = ({ title, onSave, onCancel }) => {
  const [name, setName] = useState(title);
  return (
    <form
      className="flex flex-wrap items-center gap-2 px-4 py-[10px]"
      onSubmit={(e) => {
        e.preventDefault();
        onSave(name);
      }}
    >
      <input value={name} autoFocus maxLength={40} onChange={(e) => setName(e.target.value)} aria-label={t("kept.new_name", { name: title })} className={`${fieldClass} min-w-0 flex-[1_1_240px]`} />
      <span className="ms-auto flex gap-2">
        <Button variant="outline" type="button" onClick={onCancel}>
          {t("common.cancel")}
        </Button>
        <Button type="submit" disabled={!name.trim()}>
          {t("common.save")}
        </Button>
      </span>
    </form>
  );
};

const PolicyRow: React.FC<{ one: Policy; changed: () => Promise<void> }> = ({ one, changed }) => {
  const title = visible(one.title);
  const work = useWork(changed);
  const { run, change } = work;
  const [copied, setCopied] = useState(false);
  const writer = useWriter();
  const it: It = { kind: "policy", name: one.name };
  const done = [one.score !== null && t("kept.best", { score: plain(one.score) }), one.mean !== null && t("policy.on_average", { score: plain(one.mean) })].filter(Boolean).join(t("meta.comma"));
  const versions: More = {
    title: t("kept.versions"),
    // By their numbers, which they keep: their places change with every save and every step back.
    opens: () => [one, ...one.older].map((version, k) => <VersionRow key={version.number} policy={one} one={version} onBack={k ? () => void change("kept.back", { ...it, number: version.number }) : undefined} />),
  };
  const more: More[] = [
    ...(one.older.length ? [versions] : []),
    {
      title: t("kept.rename_more"),
      opens: (close) => <Rename title={title} onSave={(title) => void change("kept.rename", { ...it, title }).then(close)} onCancel={close} />,
    },
    {
      title: t("kept.give"),
      onClick: () => {
        setCopied(false);
        void run(async () => setCopied(copy((await bridge.call<{ text: string }>("kept.export", it)).text)));
      },
      opens: () => copied && <p role="status" className="m-0 px-4 py-[10px] text-small text-ink-2">{t("kept.given")}</p>,
    },
  ];
  return (
    <KeptRow
      it={it}
      on={one.on}
      title={called(one)}
      name={title}
      does={visible(one.wanted)}
      facts={dotted(done || (one.did && visible(one.did)), writer(one.by), one.used && usedWords(one.used, new Date()))}
      more={more}
      sure={t(one.older.length ? "kept.delete_all" : "kept.delete_sure")}
      work={work}
    />
  );
};

const ToolRow: React.FC<{ one: Tool; changed: () => Promise<void> }> = ({ one, changed }) => (
  <KeptRow it={{ kind: "tool", name: one.name }} on={one.on} title={<code>{one.name}</code>} name={one.name} does={visible(one.does)} sure={t("kept.delete_sure")} work={useWork(changed)} />
);

/** One that is over and that the user has not decided about. */
const WaitingRow: React.FC<{ one: Waiting; changed: () => Promise<void> }> = ({ one, changed }) => {
  const { problem, change } = useWork(changed);
  const { how, asks } = keepWords(one, one.before);
  const decide = (keep: boolean) => void change("kept.decide", { kind: "policy", name: one.name, keep });
  return (
    <SettingRow id={`waiting-${one.name}`} title={how} line={sentences(asks, t("kept.left", { count: one.days_left }))} problem={problem}>
      <Button variant="outline" onClick={() => decide(false)}>
        {t(one.before ? "policy.no_replace" : "policy.no_keep")}
      </Button>
      <Button onClick={() => decide(true)}>{t(one.before ? "policy.yes_replace" : "policy.yes_keep")}</Button>
    </SettingRow>
  );
};

/** The first of them, and the others once they are asked for; what can be added stands at the end. */
const Few: React.FC<{ rows: React.ReactNode[]; children?: React.ReactNode }> = ({ rows, children }) => {
  const [all, setAll] = useState(false);
  const left = all ? 0 : rows.length - FIRST;
  return (
    <>
      {left > 0 ? rows.slice(0, FIRST) : rows}
      {(left > 0 || children) && (
        <AddRow>
          {left > 0 && <Link onClick={() => setAll(true)}>{t("lists.show_more", { count: left })}</Link>}
          {children}
        </AddRow>
      )}
    </>
  );
};

/** The parameter of a team that lets a model write policies (docs/use/teams.md); a team without them has none. */
const WRITES = "policy.on";

/** Whether the team in use may write them: the same switch as on the Team page. */
const Writes: React.FC = () => {
  const { store, refresh } = useSettingsApp();
  const [team, setTeam] = useState<Team | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const load = useCallback(async () => {
    const { entries, team: name } = await bridge.call<Teams>("team.get");
    setTeam(entries.find((one) => one.name === name) ?? null);
  }, []);
  useEffect(() => void load(), [load, language()]);
  if (!team) return null;
  const may = team.params.some((one) => one.name === WRITES);
  const set = async (on: boolean) => {
    try {
      await bridge.call("team.set", { name: team.name, change: { [WRITES]: on }, reset: [] });
      setProblem(null);
      await Promise.all([load(), refresh()]);
      saySaved("policy-on");
    } catch (e) {
      setProblem(words(e));
    }
  };
  return (
    <SettingsGroup>
      <SettingRow id="policy-on" title={t("policies.may_write")} line={t(may ? "policies.may_write_line" : "policies.may_not", { team: team.title })} problem={problem}>
        {may ? (
          <Switch checked={team.values[WRITES] === true} onChange={set} ariaLabelledBy="policy-on-title" />
        ) : (
          <Link onClick={() => goTo(store, "team", "team-pick")} className="text-small">
            {t("policies.other_team")}
          </Link>
        )}
      </SettingRow>
    </SettingsGroup>
  );
};

const Asking: React.FC = () => {
  const write = useSwitch("policies_ask_to_write");
  const keep = useSwitch("policies_ask_to_keep");
  return (
    <SettingsGroup title={t("policies.how")}>
      <SettingRow {...write.row} title={t("policies.ask_to_write")} line={t("policies.ask_to_write_line")}>
        <Switch {...write.toggle} />
      </SettingRow>
      <SettingRow {...keep.row} title={t("policies.ask_to_keep")} line={t("policies.ask_to_keep_line")}>
        <Switch {...keep.toggle} />
      </SettingRow>
    </SettingsGroup>
  );
};

export const Policies: React.FC = () => {
  const [shelf, setShelf] = useState<Shelf | null>(null);
  const file = useRef<HTMLInputElement>(null);
  const load = useCallback(async () => setShelf(await bridge.call<Shelf>("kept.list")), []);
  const { problem, run } = useWork(load);
  // Again when the user comes back to the window: a task may have ended meanwhile.
  useEffect(() => {
    const read = () => void run(load);
    read();
    window.addEventListener("focus", read);
    return () => window.removeEventListener("focus", read);
  }, [load]);
  const { waiting = [], policies = [], tools = [] } = shelf ?? {};
  const take = (picked: File) =>
    run(async () => {
      await bridge.call("kept.import", { name: picked.name, text: await picked.text() });
      await load();
    });
  return (
    <>
      <PageHead title={t("pages.policies")} />
      <Writes />
      {waiting.length > 0 && (
        <SettingsGroup title={t("policies.waiting")}>
          {waiting.map((one) => (
            <WaitingRow key={one.name} one={one} changed={load} />
          ))}
        </SettingsGroup>
      )}
      <SettingsGroup id="kept-policies" title={t("policies.kept")}>
        {shelf && !policies.length && <SettingRow id="kept-none" title={t("policies.none")} line={t("policies.none_line")} />}
        <Few rows={policies.map((one) => <PolicyRow key={one.name} one={one} changed={load} />)}>
          <Link onClick={() => file.current!.click()}>{t("policies.import")}</Link>
          <input
            ref={file}
            type="file"
            accept=".js,text/javascript"
            hidden
            aria-label={t("policies.import")}
            onChange={(e) => {
              const picked = e.target.files?.[0];
              // The same file can be picked again, once it was corrected.
              e.target.value = "";
              if (picked) void take(picked);
            }}
          />
        </Few>
        {problem && <p role="alert" className="m-0 px-4 py-[10px] text-small text-warning wrap-anywhere">{problem}</p>}
      </SettingsGroup>
      <SettingsGroup id="kept-tools" title={t("policies.tools")}>
        {shelf && !tools.length && <SettingRow id="tools-none" title={t("policies.none")} line={t("policies.tools_line")} />}
        <Few rows={tools.map((one) => <ToolRow key={one.name} one={one} changed={load} />)} />
      </SettingsGroup>
      <Asking />
    </>
  );
};
