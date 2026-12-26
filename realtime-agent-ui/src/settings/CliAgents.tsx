// The coding agents a team may hand work to (`session.cli_agents`, the command-line agents of the
// code): those that are set up, those the app knows (`cli_agents.known`), and any other that speaks the
// Agent Client Protocol, which is typed. Here they have a name and a command and no more: in which
// folder one works is said with each job. Before one is kept it is started once (`cli_agents.check`).
// How one logs in to a known one is in the word files, by its `id`. Whether one may be used is the
// team's, and whether it is asked about before each job is under Safety.
import React, { useEffect, useState } from "react";
import { useStore } from "zustand";
import { createStore } from "zustand/vanilla";
import { bridge } from "../host";
import { t, wordFor } from "../i18n";
import { Button, Spinner } from "../ui";
import { Words } from "../Words";
import { useSetting } from "./app";
import type { CliAgent } from "./state";
import { AddRow, fieldClass, Good, Link, SettingRow, SettingsGroup, words } from "./ui";
import { useEscape } from "./escape";

/** What the app knows of one, and how it stands on this computer. */
interface Known {
  id: string;
  name: string;
  command: string;
  /** What installs it, to be typed in a terminal, while it is not there. */
  install: string | null;
  /** What it lacks to be given work, in words. */
  lacks: string | null;
}

/** Kept while the user looks at another page. `known` is null until the app has looked, and `added` has
 * what each lacks that is set up, by its name; `tries` has, by the row, that one is being started, or
 * why it was not kept. */
const here = createStore<{ known: Known[] | null; added: Record<string, string | null>; tries: Record<string, "going" | { problem: string }> }>()(() => ({ known: null, added: {}, tries: {} }));
const look = async () => {
  const { agents, added } = await bridge.call<{ agents: Known[]; added: { name: string; lacks: string | null }[] }>("cli_agents.known");
  here.setState({ known: agents, added: Object.fromEntries(added.map(({ name, lacks }) => [name, lacks])) });
};
const forget = (row: string) => here.setState(({ tries: { [row]: _, ...tries } }) => ({ tries }));
/** Whether it answers when it is started; why not is said in its row. */
const answers = async (row: string, agent: CliAgent): Promise<boolean> => {
  const say = (now: "going" | { problem: string }) => here.setState(({ tries }) => ({ tries: { ...tries, [row]: now } }));
  say("going");
  try {
    await bridge.call("cli_agents.check", { agent });
    forget(row);
    return true;
  } catch (e) {
    say({ problem: t("cli_agents.refused", { why: words(e) }) });
    return false;
  }
};

/** Those the app knows, null until it has looked, and what each lacks that is set up. Whoever installs
 * or takes away one in a terminal comes back to this window. */
export const useKnown = (): { known: Known[] | null; added: Record<string, string | null> } => {
  useEffect(() => {
    void look();
    window.addEventListener("focus", look);
    return () => window.removeEventListener("focus", look);
  }, []);
  const known = useStore(here, ({ known }) => known);
  const added = useStore(here, ({ added }) => added);
  return { known, added };
};

const FIELDS = ["name", "command"] as const;

/** The form of one; for a known one with how to install it and log in. */
const Form: React.FC<{ from: CliAgent; hint?: Known; isNew: boolean; going: boolean; onSave: (agent: CliAgent) => void; onCancel: () => void; onRemove?: () => void }> = ({ from, hint, isNew, going, onSave, onCancel, onRemove }) => {
  const [agent, setAgent] = useState(from);
  return (
    <form
      className="flex flex-col gap-[6px] rounded-lg border border-line bg-background p-3"
      onSubmit={(e) => {
        e.preventDefault();
        onSave(agent);
      }}
    >
      {hint?.install && (
        <p className="m-0 text-small leading-[19px] text-ink-2">
          <Words of="cli_agents.install" values={{ command: hint.install }} parts={{ code: <code className="select-text" /> }} />
        </p>
      )}
      {hint && <p className="m-0 select-text text-small leading-[19px] text-ink-2">{wordFor("cli_known", hint.id)}</p>}
      {FIELDS.map((name) => (
        <label key={name} className="flex items-center gap-2 text-small text-ink-2">
          <span className="w-[96px] shrink-0">{t(`cli_agents.${name}`)}</span>
          <input
            value={agent[name]}
            placeholder={t(`cli_agents.${name}_hint`)}
            disabled={going}
            spellCheck={false}
            autoCapitalize="off"
            autoCorrect="off"
            onChange={(e) => setAgent({ ...agent, [name]: e.target.value })}
            className={`${fieldClass} min-w-0 flex-1 ${name === "command" ? "font-mono" : ""}`}
          />
        </label>
      ))}
      <div className="flex justify-end gap-2">
        {onRemove && (
          <Button type="button" variant="outline" disabled={going} className="me-auto text-error" onClick={onRemove}>
            {t("common.remove")}
          </Button>
        )}
        <Button type="button" variant="outline" onClick={onCancel}>
          {t("common.cancel")}
        </Button>
        <Button type="submit" disabled={going || !agent.name.trim() || !agent.command.trim()} className="disabled:opacity-50">
          {t(isNew ? "common.add" : "common.save")}
        </Button>
      </div>
    </form>
  );
};

/** The row of any other, which has no name yet. */
const OTHER = "";

export const CliAgents: React.FC = () => {
  const s = useSetting("cli_agents");
  const { known, added } = useKnown();
  const tries = useStore(here, (s) => s.tries);
  /** Whose form is open, by the name it has now. */
  const [open, setOpen] = useState<string | null>(null);
  const close = () => {
    s.clear();
    if (open !== null) forget(open);
    setOpen(null);
  };
  useEscape(open !== null, close);
  const edit = async (change: (now: CliAgent[]) => CliAgent[]) => {
    if (!(await s.edit(change))) return;
    setOpen(null);
    void look();
  };
  /** Keeps it in place of `was`. What is refused stays in the form, to be put right. */
  const save = (row: string, was?: CliAgent) => async (agent: CliAgent) => {
    s.clear();
    if (agent.command.trim() !== was?.command && !(await answers(row, agent))) return;
    await edit((now) => (was ? now.map((one) => (one.name === was.name ? agent : one)) : [...now, agent]));
  };
  const going = (row: string) => tries[row] === "going";
  const row = (name: string, says: React.ReactNode) => {
    const tried = tries[name];
    return {
      id: `cli-${name || "other"}`,
      line: going(name) ? <span role="status">{t("cli_agents.trying")}</span> : says,
      problem: (tried && tried !== "going" ? tried.problem : null) ?? (open === name ? s.problem : null),
    };
  };
  const change = (name: string) =>
    open !== name && (
      <Button variant="outline" aria-label={t("common.change_it", { name })} onClick={() => setOpen(name)}>
        {t("common.change_more")}
      </Button>
    );
  const kindOf = ({ kind }: CliAgent) => known?.find((one) => one.id === kind);
  return (
    <SettingsGroup id="cli-assistants" title={t("cli_agents.title")} line={t("cli_agents.line")}>
      {s.value.map((agent) => {
        const { name, command } = agent;
        const lacks = added[name];
        const remove = () => void edit((now) => now.filter((one) => one.name !== name));
        return (
          <SettingRow
            key={name}
            {...row(name, lacks ?? <span className="font-mono">{command}</span>)}
            title={name}
            below={open === name && <Form from={agent} hint={kindOf(agent)} isNew={false} going={going(name)} onSave={save(name, agent)} onCancel={close} onRemove={remove} />}
          >
            {going(name) ? <Spinner /> : !lacks && <Good>{t("cli_agents.there")}</Good>}
            {change(name)}
          </SettingRow>
        );
      })}
      {known
        ?.filter((one) => !s.value.some((agent) => agent.name === one.name || agent.kind === one.id))
        .map((one) => {
          const { id, name, command, lacks } = one;
          const from = { name, command, kind: id };
          // Its command can be put right, as where it is in a folder of its own.
          const changes = lacks !== null || typeof tries[name] === "object";
          return (
            <SettingRow key={id} {...row(name, lacks ?? t("cli_agents.on_computer"))} title={name} below={open === name && <Form from={from} hint={one} isNew going={going(name)} onSave={save(name)} onCancel={close} />}>
              {going(name) && <Spinner />}
              {changes && change(name)}
              {lacks === null && !going(name) && open !== name && (
                <Button variant="outline" aria-label={t("cli_agents.add_it", { name })} onClick={() => void save(name)(from)}>
                  {t("common.add")}
                </Button>
              )}
            </SettingRow>
          );
        })}
      {open === OTHER ? (
        <SettingRow {...row(OTHER, null)} title={t("cli_agents.another")} below={<Form from={{ name: "", command: "" }} isNew going={going(OTHER)} onSave={save(OTHER)} onCancel={close} />}>
          {going(OTHER) && <Spinner />}
        </SettingRow>
      ) : (
        <AddRow>
          <Link onClick={() => setOpen(OTHER)} className="text-small">
            {t("cli_agents.another_more")}
          </Link>
          {known === null && <span className="text-small text-ink-2">{t("cli_agents.looking")}</span>}
        </AddRow>
      )}
    </SettingsGroup>
  );
};
