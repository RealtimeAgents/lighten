// Team: who does the work, and how (`team.*`, docs/code/bridge.md). One list says which team, with a menu
// of what there is to do with it as a whole; under it, in one frame with it, is nothing but that team's own
// settings, as the app describes them (../TeamRows.tsx): what does not change with the team is on another page. A change is
// saved at once, to that team's file; one that is not right yet is kept here, with what is wrong
// beside it, until it is, and until then the team before stays in use.
import React, { useCallback, useEffect, useRef, useState } from "react";
import { bridge } from "../../host";
import { language, t } from "../../i18n";
import type { Standing } from "../../standing";
import { system } from "../../system";
import { Button } from "../../ui";
import { useSettingsApp } from "../app";
import { Menu } from "../Menu";
import { Picker } from "../Picker";
import { goTo, show } from "../Search";
import type { Source } from "../Sources";
import { Lacks, TeamRows, type Lack, type LiveSwitch } from "../TeamRows";
import { firstFor, picked, startOf, type Parameter, type Params, type ParamValue, type PythonFile, type Team as Entry, type Teams } from "../team";
import { fieldClass, Link, PageHead, saySaved, selectClass, SettingRow, SettingsGroup, words } from "../ui";
import { useEscape } from "../escape";

/** What the user changed of a team, and what was found when the app was asked about it. */
interface Draft {
  name: string;
  change: Params;
  reset: string[];
  /** The team as it would be; null until the app has said. */
  entry: Entry | null;
  problems: Record<string, string>;
  problem: string | null;
}

/** What the user is doing with a team as a whole, from its menu, or what came of it. */
type Doing = { team: string } & ({ what: "copy" | "rename" | "remove" | "given" } | { what: "restored"; before: Params } | { what: "failed"; said: string });

/** One that waits for something is still there when the user comes back from another page, where they
 * went for a model, say. */
let waiting: Draft | null = null;

/** What the user loses by choosing a team, of the switches that are on. */
const losing = ({ takes }: Entry, standing: Standing | null): string | null => {
  if (!standing) return null;
  const { live, persistent } = standing;
  if (live.on && persistent.on && !takes.live && !takes.persistent) return t("team.lose_both");
  if (live.on && !takes.live) return t("team.lose_live");
  if (persistent.on && !takes.persistent) return t("team.lose_persistent");
  return live.on && persistent.on && !takes.both ? t("team.not_at_once") : null;
};

export const Team: React.FC = () => {
  const { session, settings, refresh, store } = useSettingsApp();
  const [view, setView] = useState<Teams | null>(null);
  const [sources, setSources] = useState<Source[]>([]);
  const [draft, setDraft] = useState<Draft | null>(waiting);
  const [problem, setProblem] = useState<string | null>(null);
  const [liveProblem, setLiveProblem] = useState<string | null>(null);
  const [adding, setAdding] = useState(false);
  useEscape(adding, () => setAdding(false));
  const [doing, setDoing] = useState<Doing | null>(null);
  useEscape(doing !== null, () => setDoing(null));
  // An answer about an earlier draft says nothing about this one, which has its changes too.
  const latest = useRef<Draft | null>(waiting);
  const holds = (next: Draft | null) => (latest.current = waiting = next);

  const load = useCallback(async () => {
    try {
      const [teams, from] = await Promise.all([bridge.call<Teams>("team.get"), bridge.call<{ sources: Source[] }>("models.sources")]);
      setView(teams);
      setSources(from.sources);
      setProblem(null);
    } catch (e) {
      setProblem(words(e));
    }
  }, []);
  // Again when the user comes back to the window: a file may have been changed by hand.
  useEffect(() => {
    void load();
    const read = () => void load();
    window.addEventListener("focus", read);
    return () => window.removeEventListener("focus", read);
  }, [load, language()]);

  const attempt = async (name: string, change: Params, reset: string[]) => {
    const next: Draft = { name, change, reset, entry: null, problems: {}, problem: null };
    holds(next);
    setDraft((was) => ({ ...next, entry: was?.name === name ? was.entry : null, problems: was?.name === name ? was.problems : {} }));
    const now = () => latest.current === next;
    try {
      const asked = { name, change, reset };
      const found = await bridge.call<{ problems: Record<string, string>; problem?: string | null; entry: Entry }>("team.preview", asked);
      if (!now()) return;
      if (found.problem || Object.keys(found.problems).length) {
        setDraft({ ...next, entry: found.entry, problems: found.problems, problem: found.problem ?? null });
        return;
      }
      await bridge.call("team.set", asked);
      await Promise.all([load(), refresh()]);
      if (!now()) return;
      holds(null);
      setDraft(null);
      const last = [...Object.keys(change), ...reset].pop();
      if (last) saySaved(`team-${last}`);
    } catch (e) {
      if (now()) setDraft((was) => was && { ...was, problem: words(e) });
    }
  };
  // What it waited for may be there by now.
  useEffect(() => {
    if (waiting) void attempt(waiting.name, waiting.change, waiting.reset);
  }, []);
  /** Another team is in use, or there is one more. */
  const reload = async () => {
    holds(null);
    setDraft(null);
    await Promise.all([load(), refresh()]);
  };

  const used = view?.entries.find((one) => one.name === view.team);
  const team = draft ? (draft.entry ?? view?.entries.find((one) => one.name === draft.name)) : used;
  // What was changed shows at once, before the app has answered.
  const values = team && { ...team.values, ...draft?.change };
  const talks = team?.params.find((p) => p.kind === "live_model");
  const voice = talks && picked(values![talks.name]).model;
  /** What a model cannot answer without yet, and the way to it. */
  const lacks = (name: string): Lack | null => {
    const model = view?.models.find((one) => one.name === name);
    const source = sources.find((one) => one.id === model?.source);
    const without = source ? !source.there : settings.added.find((one) => one.name === name)?.key === false;
    if (!without) return null;
    const signs = source?.how === "sign_in";
    return {
      text: t(signs ? "team.not_signed_in" : "team.no_key", { source: model?.from ?? name }),
      act: t(signs ? "sign_in.sign_in" : "sources.enter_key"),
      go: () => goTo(store, "models", source ? `source-${source.id}` : `added-${name}`),
    };
  };
  if (!view) return <PageHead title={t("pages.team")} lead={problem ?? undefined} />;

  const problems = { ...team?.problems, ...draft?.problems };
  /** The changes that wait, of the team that is shown. */
  const pending = latest.current?.name === team?.name ? latest.current : null;
  const set = (name: string, value: ParamValue | undefined) =>
    void attempt(team!.name, { ...pending?.change, [name]: value ?? null }, (pending?.reset ?? []).filter((one) => one !== name));
  const back = (name: string) => {
    const changed = (team!.said.includes(name) || name in (pending?.change ?? {})) && name in team!.usual && JSON.stringify(values![name]) !== JSON.stringify(team!.usual[name]);
    if (!changed) return undefined;
    return () => {
      const { [name]: _, ...change } = pending?.change ?? {};
      void attempt(team!.name, change, [...(pending?.reset ?? []).filter((one) => one !== name), name]);
    };
  };
  const main = team?.main ? picked(values![team.main]).model : "";
  const first = (param: Parameter) => firstFor(param, main, (model) => !lacks(model));
  /** Its switch shows what is so: it turns on once the user has said yes to what Live hears and costs. */
  const live = (): LiveSwitch | undefined => {
    if (!system.has.live) return undefined;
    const now = session.standing?.live;
    const on = !!now?.on;
    // Without a model to talk with it is turned on with the first there is.
    const name = voice || (talks && first(talks));
    // Of the one that is chosen its own row says it.
    const lack = name ? lacks(name) : null;
    const none = !name && (
      <>
        {t("live.no_model")} <Link onClick={() => store.getState().go("models")}>{t("team.more_models")}</Link>
      </>
    );
    const why = !session.running ? t("live.no_session") : on ? null : none || (lack ? !voice && <Lacks lack={lack} /> : now?.why_not);
    const costs = view.models.find((one) => one.name === voice)?.talk_costs;
    const turn = async (to: boolean) => {
      if (to && !voice) await attempt(team!.name, { ...pending?.change, [talks!.name]: name }, pending?.reset ?? []);
      await bridge.call("live.turn", { on: to }).then(() => setLiveProblem(null), (e) => setLiveProblem(words(e)));
    };
    return { on, line: liveProblem ?? (why || t("live.does")), costs: costs ? t("live.costs", { costs }) : undefined, disabled: !!why || (!on && !!lack), turn: (to) => void turn(to) };
  };
  const take = (name: string) => void attempt(name, startOf(view.entries.find((one) => one.name === name)!, used, (model) => !lacks(model)), []);
  // Said at the top of the page where no row says it.
  const rows = new Set(team?.params.map((p) => p.name));
  const unsaid = Object.entries(problems).flatMap(([at, why]) => (rows.has(at) || [...rows].some((name) => at.startsWith(`${name}.`)) ? [] : [why]));
  const said = [problem, draft ? draft.problem : view.problem, ...unsaid].filter((one): one is string => !!one);
  const waits = !!draft && Object.keys(draft.problems).length > 0;

  const reveal = (file?: string) => bridge.call("files.reveal", { name: "team", ...(file && { file }) });
  /** Does something with the team as a whole; what cannot be done is said under its name. */
  const act = (work: () => Promise<Doing | null>) => void work().then(setDoing, (e) => setDoing({ team: team!.name, what: "failed", said: words(e) }));
  const changed = team ? team.params.map((p) => p.name).filter((name) => back(name)) : [];
  const menu = team && [
    { title: t("team.save_as"), onClick: () => setDoing({ team: team.name, what: "copy" }) },
    { title: t("team.import"), onClick: () => setAdding(true) },
    {
      title: t("team.give"),
      onClick: () =>
        act(async () => {
          const { file } = await bridge.call<{ file: string }>("team.give", { name: team.name });
          await reveal(file);
          return { team: team.name, what: "given" };
        }),
    },
    { title: t("team.open_file"), onClick: () => act(async () => (await reveal(), null)) },
    ...(team.removable ? [{ title: t("team.rename"), onClick: () => setDoing({ team: team.name, what: "rename" }) }] : []),
    ...(changed.length
      ? [
          {
            title: t("team.reset"),
            onClick: () =>
              act(async () => {
                const before = Object.fromEntries(changed.map((name) => [name, team.values[name] ?? null]));
                await attempt(team.name, {}, changed);
                return { team: team.name, what: "restored", before };
              }),
          },
        ]
      : []),
    ...(team.removable ? [{ title: t("team.remove"), removes: true, onClick: () => setDoing({ team: team.name, what: "remove" }) }] : []),
  ];

  return (
    <>
      <PageHead title={t("pages.team")} />
      {adding && <Adding allowed={view.allowed} asks={view.asks} reload={reload} onDone={() => setAdding(false)} />}
      {view.asks.length > 0 && (
        <SettingsGroup title={t("python.title")} line={t("python.about")}>
          {view.asks.map((asked) => (
            <Allow key={asked.hash} asked={asked} reload={reload} />
          ))}
        </SettingsGroup>
      )}
      {view.wrong.map((one) => (
        <p key={one} role="alert" className="m-0 text-small text-warning wrap-anywhere">
          {one}
        </p>
      ))}
      {/* One frame, so that it is seen that all of this is the team's. */}
      <section aria-label={t("team.which")} className="rounded-panel border-[1.5px] border-logo-primary/75">
        <div className={`rounded-t-[14px] bg-logo-primary/20 ${team ? "border-b-[1.5px] border-logo-primary/75" : "rounded-b-[14px]"}`}>
          <SettingRow
            id="team-which"
            title={<b className="font-semibold">{t("team.which")}</b>}
            below={
              <>
                {waits && (
                  <p role="status" className="m-0 text-small leading-[19px] text-warning">
                    {used && used.name !== team?.name ? t("team.not_yet", { title: used.title }) : t("team.not_saved")}
                  </p>
                )}
                {said.map((one) => (
                  <p key={one} role="alert" className="m-0 text-small leading-[19px] text-warning wrap-anywhere">
                    {one}
                  </p>
                ))}
                {/* What was restored can be undone as long as nothing else was changed. */}
                {team && doing?.team === team.name && !(doing.what === "restored" && changed.length > 0) && (
                  <Whole team={team} doing={doing} change={draft?.change ?? {}} act={act} reload={reload} undo={async (before) => (await attempt(team.name, before, []), null)} onDone={() => setDoing(null)} />
                )}
              </>
            }
          >
            <Picker
              id="team-pick"
              label={t("team.which")}
              shown={team?.title ?? t("team.none")}
              value={team?.name ?? null}
              items={view.entries.map((one) => ({ value: one.name, title: one.title, line: one.info, warning: losing(one, session.standing) }))}
              onPick={take}
              links={[{ title: t("team.add"), onClick: () => setAdding(true) }]}
            />
            {menu && <Menu label={t("team.whole")} items={menu} />}
          </SettingRow>
        </div>
        {team && (
          // Another team's settings light up as they come.
          <div key={team.name} className="flex animate-rise flex-col gap-[20px] px-4 pt-[16px] pb-[18px] motion-reduce:animate-none">
            <TeamRows
              team={team}
              id="team"
              main={team.main}
              values={values!}
              problems={problems}
              models={view.models}
              set={set}
              back={back}
              live={live()}
              lacks={lacks}
              first={first}
              memory={team.open && <Memory team={team} change={draft?.change ?? {}} titles={view.entries.map((one) => one.title)} reload={reload} />}
              toModels={() => store.getState().go("models")}
            />
          </div>
        )}
      </section>
    </>
  );
};

/** What the main model remembers of a task: as the app has it, or in a copy of the team where that, what it sees and
 * who finds and judges can be chosen: with the app's own example for that, a Python file, which this choice allows. */
const Memory: React.FC<{ team: Entry; change: Params; titles: string[]; reload: () => Promise<void> }> = ({ team, change, titles, reload }) => {
  const [said, setSaid] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const make = async () => {
    const { example, class: id } = team.open!;
    const { name: file } = await bridge.call<{ name: string }>("team.addExample", { file: example });
    const asked = (await bridge.call<Teams>("team.get")).asks.find((one) => one.file === file);
    if (asked) await bridge.call("team.allow", { file, hash: asked.hash });
    let n = 2;
    while (titles.includes(`${team.title} ${n}`)) n++;
    await bridge.call("team.save_as", { name: team.name, change, as: `${team.title} ${n}`, class: `${id}@${file}` });
    await reload();
    show("team-memory");
  };
  const press = () => {
    setBusy(true);
    make().then(() => setSaid(null), (e) => setSaid(words(e))).finally(() => setBusy(false));
  };
  return (
    <SettingRow id="whole-memory" title={t("team.memory")} line={t("team.memory_line")} problem={said}>
      <select value="" disabled={busy} onChange={press} aria-labelledby="whole-memory-title" className={selectClass}>
        <option value="">{t("team.default")}</option>
        <option value="own">{t("team.memory_own")}</option>
      </select>
    </SettingRow>
  );
};

/** What the menu's choice asks for, or what came of it, under the team's name. */
const Whole: React.FC<{ team: Entry; doing: Doing; change: Params; act: (work: () => Promise<Doing | null>) => void; reload: () => Promise<void>; undo: (before: Params) => Promise<null>; onDone: () => void }> = ({ team, doing, change, act, reload, undo, onDone }) => {
  switch (doing.what) {
    case "copy":
      return <Copy team={team} change={change} onDone={() => (onDone(), reload())} onCancel={onDone} />;
    case "rename":
      return <Rename team={team} onDone={() => (onDone(), reload())} onCancel={onDone} />;
    case "remove":
      return (
        <p className="m-0 flex flex-wrap items-center gap-2 text-small">
          {t("team.remove_sure", { title: team.title })}
          <Button onClick={() => act(async () => (await bridge.call("team.remove", { name: team.name }), await reload(), null))}>{t("team.remove_yes")}</Button>
          <Button variant="outline" onClick={onDone}>
            {t("common.cancel")}
          </Button>
        </p>
      );
    case "given":
      return (
        <p role="status" className="m-0 text-small text-ink-2">
          {t("team.given")}
        </p>
      );
    case "restored":
      return (
        <p role="status" className="m-0 flex items-center gap-3 text-small text-ink-2">
          {t("team.restored")} <Link onClick={() => act(() => undo(doing.before))}>{t("team.undo")}</Link>
        </p>
      );
    case "failed":
      return (
        <p role="alert" className="m-0 text-small text-warning wrap-anywhere">
          {doing.said}
        </p>
      );
  }
};

/** The team that is shown once more, under a name of the user's. */
const Copy: React.FC<{ team: Entry; change: Params; onDone: () => void; onCancel: () => void }> = ({ team, change, onDone, onCancel }) => {
  const [name, setName] = useState("");
  const [said, setSaid] = useState<string | null>(null);
  const save = () => void bridge.call("team.save_as", { name: team.name, change, as: name.trim() }).then(onDone, (e) => setSaid(words(e)));
  return (
    <form
      className="flex flex-wrap items-center gap-2"
      onSubmit={(e) => {
        e.preventDefault();
        if (name.trim()) save();
      }}
    >
      <input autoFocus value={name} aria-label={t("team.new_name")} placeholder={t("team.new_name")} onChange={(e) => setName(e.target.value)} className={`${fieldClass} w-[200px]`} />
      <Button type="submit" disabled={!name.trim()} className="disabled:opacity-50">
        {t("common.save")}
      </Button>
      <Button variant="outline" onClick={onCancel}>
        {t("common.cancel")}
      </Button>
      {said && <p role="alert" className="m-0 w-full text-warning">{said}</p>}
    </form>
  );
};

/** What a team of the user's own is called, and what it does, in their words. */
const Rename: React.FC<{ team: Entry; onDone: () => void; onCancel: () => void }> = ({ team, onDone, onCancel }) => {
  const [title, setTitle] = useState(team.title);
  const [info, setInfo] = useState(team.info);
  const [said, setSaid] = useState<string | null>(null);
  const save = () => void bridge.call("team.rename", { name: team.name, title: title.trim(), info: info.trim() }).then(onDone, (e) => setSaid(words(e)));
  return (
    <form
      className="flex flex-wrap items-center gap-2"
      onSubmit={(e) => {
        e.preventDefault();
        if (title.trim()) save();
      }}
    >
      <input autoFocus value={title} aria-label={t("team.its_name")} onChange={(e) => setTitle(e.target.value)} className={`${fieldClass} w-[180px]`} />
      <input value={info} aria-label={t("team.its_info")} placeholder={t("team.its_info")} onChange={(e) => setInfo(e.target.value)} className={`${fieldClass} min-w-[200px] flex-1`} />
      <Button type="submit" disabled={!title.trim()} className="disabled:opacity-50">
        {t("common.save")}
      </Button>
      <Button variant="outline" onClick={onCancel}>
        {t("common.cancel")}
      </Button>
      {said && <p role="alert" className="m-0 w-full text-warning">{said}</p>}
    </form>
  );
};

/** What a team that was pasted is called: as it says itself. One that is no JSON is Python. */
const nameIn = (text: string): string => {
  if (!text.trimStart().startsWith("{")) return "pasted.py";
  try {
    const { title } = JSON.parse(text) as { title?: unknown };
    if (typeof title === "string" && title) return title;
  } catch {
    // What is wrong with it is the app's to say.
  }
  return t("team.pasted");
};

/** One more team, from a file or out of the examples. */
const Adding: React.FC<{ allowed: string[]; asks: PythonFile[]; reload: () => Promise<void>; onDone: () => void }> = ({ allowed, asks, reload, onDone }) => {
  const [examples, setExamples] = useState<{ file: string; title: string; info: string }[]>([]);
  const [said, setSaid] = useState<{ text: string; wrong?: boolean } | null>(null);
  const file = useRef<HTMLInputElement>(null);
  const run = async (work: () => Promise<string | null>) => {
    try {
      const text = await work();
      await reload();
      setSaid(text === null ? null : { text });
    } catch (e) {
      setSaid({ text: words(e), wrong: true });
    }
  };
  useEffect(() => {
    bridge.call<{ examples: typeof examples }>("team.examples").then((got) => setExamples(got.examples), (e) => setSaid({ text: words(e), wrong: true }));
  }, []);
  const read = (named: string, text: string) =>
    run(async () => {
      const added = await bridge.call<{ name: string; missing?: { title: string }[] }>("team.import", { name: named, text });
      if (added.name.endsWith(".py")) return t("team.added_python", { name: added.name });
      if (added.missing?.length) return t("team.added_lacks", { name: added.name, models: added.missing.map((one) => one.title).join(t("meta.comma")) });
      return t("team.added", { name: added.name });
    });
  const there = [...asks.map((one) => one.file), ...allowed];
  return (
    <SettingsGroup title={t("team.add_title")}>
      <SettingRow id="team-import" title={t("team.from_file")} line={t("team.import_line")}>
        <Button variant="outline" onClick={() => file.current!.click()}>
          {t("team.choose_file")}
        </Button>
        <input
          ref={file}
          type="file"
          accept=".json,.py,application/json,text/x-python"
          hidden
          aria-label={t("team.from_file")}
          onChange={(e) => {
            const picked = e.target.files?.[0];
            // The same file can be picked again, once it was corrected.
            e.target.value = "";
            if (picked) void picked.text().then((text) => read(picked.name.replace(/\.json$/i, ""), text));
          }}
        />
        <input
          value=""
          readOnly
          aria-label={t("team.paste")}
          placeholder={t("team.paste")}
          onPaste={(e) => {
            e.preventDefault();
            const text = e.clipboardData.getData("text");
            if (text.trim()) void read(nameIn(text), text);
          }}
          className={`${fieldClass} w-[130px]`}
        />
      </SettingRow>
      {examples.map((one) => (
        <SettingRow key={one.file} id={`example-${one.file}`} title={one.title} line={one.info}>
          {there.includes(one.file) ? (
            <>
              <span className="text-small text-ink-2">{t("team.example_there")}</span>
              <Button variant="outline" aria-label={t("team.open_example", { title: one.title })} onClick={() => void run(async () => (await bridge.call("files.reveal", { name: "team", file: one.file }), null))}>
                {t("team.open")}
              </Button>
            </>
          ) : (
            <Button variant="outline" aria-label={t("team.add_example", { title: one.title })} onClick={() => void run(async () => (await bridge.call("team.addExample", { file: one.file }), null))}>
              {t("common.add")}
            </Button>
          )}
        </SettingRow>
      ))}
      {allowed.map((one) => (
        <SettingRow key={one} id={`allowed-${one}`} title={one}>
          <Button variant="outline" aria-label={t("python.take_back_from", { file: one })} onClick={() => void run(async () => (await bridge.call("team.disallow", { file: one }), null))}>
            {t("python.take_back")}
          </Button>
        </SettingRow>
      ))}
      <div className="flex items-center justify-between gap-4 px-4 py-[9px]">
        <p role={said?.wrong ? "alert" : "status"} className={`m-0 text-small wrap-anywhere ${said?.wrong ? "text-warning" : "text-ink-2"}`}>
          {said?.text}
        </p>
        <Button variant="outline" onClick={onDone}>
          {t("common.done")}
        </Button>
      </div>
    </SettingsGroup>
  );
};

/** A Python file beside the configuration, of which nothing runs before the user says yes. */
const Allow: React.FC<{ asked: PythonFile; reload: () => Promise<void> }> = ({ asked: { file, hash, changed }, reload }) => {
  const [problem, setProblem] = useState<string | null>(null);
  const allow = async () => {
    try {
      await bridge.call("team.allow", { file, hash });
    } catch (e) {
      setProblem(words(e));
    }
    await reload();
  };
  return (
    <SettingRow id={`python-${file}`} title={changed ? t("python.changed", { file }) : file} problem={problem}>
      <Button variant="outline" onClick={allow}>
        {t("python.allow")}
      </Button>
    </SettingRow>
  );
};
