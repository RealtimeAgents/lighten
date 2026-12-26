// The settings of a team, drawn as the app lays them out (`page` of `team.get`, docs/code/bridge.md):
// a row is a name and a control. What most people choose stands open, a card for each section, and the
// rest of each is behind a fold at its end, Advanced, in which nothing is folded once more. What is a model or
// nobody is a switch, with the model under it while it is on. How a model is used goes the same way: of one
// that a team cannot do without, what the app has open stands under its row, and all else is in that card's Advanced.
// Nothing here knows a team or a setting by its name, and of the app's parts only the two that have
// switches of their own: Live and the coding agents.
import React, { useEffect, useRef, useState } from "react";
import { t, wordFor } from "../i18n";
import { Switch } from "../ui";
import { describe } from "./Catalogue";
import { Coders } from "./Coders";
import { Picker, type Choosable } from "./Picker";
import { isDefault } from "./state";
import { useEscape } from "./escape";
import {
  cardsOf, divided, holds, inShort, multiplied, optionsOf, partWith, picked, pickedPart, sectionsOf, stopsOf, withOption,
  type Card, type Member, type ModelValue, type Parameter, type Params, type ParamValue, type Part, type Row, type Rows, type Section, type TeamModel,
} from "./team";
import { Arrow, Choice, fieldClass, Link, ResetButton, Said, selectClass, SettingRow, SettingsGroup, takesAll } from "./ui";

/** Why a model cannot answer yet, where something is missing that it is reached with, and the way to it. */
export interface Lack {
  text: string;
  act: string;
  go: () => void;
}

/** What the rows of a page have in common: whose values they are, and where a change goes. */
interface Page {
  /** Sets the rows' ids apart from another page's: `<id>-<parameter>`. */
  id: string;
  values: Params;
  /** What is wrong with a value, by its parameter, and by `parameter.option` for what is under it. */
  problems: Record<string, string>;
  models: TeamModel[];
  set: (name: string, value: ParamValue | undefined) => void;
  /** Puts a parameter back as it is without a word of the user's; undefined where it is so already. */
  back: (name: string) => (() => void) | undefined;
  /** The parameter that names the main model, on the page of the team itself. */
  main?: string | null;
  /** These rows are in a fold that is open: what belongs to one stands under it. */
  flat?: boolean;
  lacks: (model: string) => Lack | null;
  /** The model that a switch turns on with. */
  first: (param: Parameter) => string | undefined;
  /** To the page where more models are switched on. */
  toModels: () => void;
}

interface ControlProps {
  id: string;
  row: Row;
  value: ParamValue | undefined;
  problem?: string;
  /** Undefined leaves an optional one out. */
  set: (value: ParamValue | undefined) => void;
  page: Page;
}

/** What a screen reader says after the control's name: the hint, what is wrong. */
const described = ({ id, row, problem }: ControlProps) => ({
  "aria-label": row.unit ? `${row.title} (${unitWords(row.unit)})` : row.title,
  "aria-invalid": !!problem,
  "aria-describedby": [row.info && `${id}-line`, problem && `${id}-problem`].filter(Boolean).join(" ") || undefined,
});

/** A unit as the page has it: the app names it by a code. */
const unitWords = (unit: string) => wordFor("units", unit) ?? unit;

const inputClass = `${fieldClass} min-w-0 aria-[invalid=true]:border-warning`;

/** A number or a line of text. Empty, an optional one is left out, and any other has its value again. */
const Field: React.FC<ControlProps> = (props) => {
  const { row, value, set } = props;
  const number = row.control === "number";
  const there = value == null ? "" : String(value);
  const [text, setText] = useState(there);
  useEffect(() => setText(there), [there]);
  const done = () => {
    if (text === there) return;
    if (!text.trim()) return row.param.none != null ? set(null) : setText(there);
    // What is no number goes to the app as it is, which says what is wrong with it.
    const n = Number(text);
    set(number && Number.isFinite(n) ? n : text);
  };
  return (
    <span className={number ? "inline-flex items-center gap-[6px] text-small text-ink-2" : "flex min-w-0"}>
      <input
        type="text"
        inputMode={number ? "decimal" : undefined}
        {...(number && takesAll)}
        value={text}
        placeholder={row.param.none ?? undefined}
        onChange={(e) => setText(e.target.value)}
        onKeyDown={(e) => e.key === "Enter" && done()}
        onBlur={done}
        className={`${inputClass} ${number ? "w-[80px] text-end tabular-nums" : "w-[240px]"}`}
        {...described(props)}
      />
      {row.unit && unitWords(row.unit)}
    </span>
  );
};

const Slider: React.FC<ControlProps> = (props) => {
  const { row, value, set } = props;
  const stops = stopsOf(row.param);
  const [at, setAt] = useState(value);
  useEffect(() => setAt(value), [value]);
  // One set by hand between two stops shows as it is, at the nearest.
  const near = (n: number) => stops.reduce((best, stop, k) => (Math.abs(stop - n) < Math.abs(stops[best] - n) ? k : best), 0);
  const words = [at, row.unit && unitWords(row.unit)].filter((w) => w != null).join(" ");
  const done = () => at !== value && set(at);
  return (
    <span className="inline-flex items-center gap-[10px]">
      <input
        type="range"
        min={0}
        max={stops.length - 1}
        value={near(Number(at))}
        onChange={(e) => setAt(stops[Number(e.target.value)])}
        onPointerUp={done}
        onKeyUp={done}
        onBlur={done}
        className="w-[160px] cursor-pointer accent-background-ui"
        {...described(props)}
        aria-valuetext={words}
      />
      <output className="min-w-[64px] text-end text-small tabular-nums text-ink-2">{words}</output>
    </span>
  );
};

/** So many values with so few letters stand side by side; more are a list. A Chinese, Japanese or
 * Korean one is as wide as two. */
const SIDE_BY_SIDE = 4;
const LETTERS = 26;
const widthOf = (text: string) => [...text].reduce((sum, one) => sum + (/[\p{scx=Han}\p{scx=Hira}\p{scx=Kana}\p{scx=Hang}]/u.test(one) ? 2 : 1), 0);

const Enum: React.FC<ControlProps> = (props) => {
  const { id, row, value, set } = props;
  const { param, labels } = row;
  const choices = [...(param.none != null ? [{ value: "", label: param.none }] : []), ...((param.choices as string[] | undefined) ?? []).map((one) => ({ value: one, label: labels[one] ?? one }))];
  const pick = (one: string) => set(one || null);
  if (choices.length <= SIDE_BY_SIDE && widthOf(choices.map((one) => one.label).join("")) <= LETTERS)
    return <Choice id={id} choices={choices} value={String(value ?? "")} onChoose={pick} />;
  return (
    <select className={selectClass} value={String(value ?? "")} onChange={(e) => pick(e.target.value)} {...described(props)}>
      {choices.map((one) => (
        <option key={one.value} value={one.value}>
          {one.label}
        </option>
      ))}
    </select>
  );
};

/** Who can stand somewhere: none where that is a choice, the models by where they are from, and the
 * teams that may take a model's place. */
const ModelPicker: React.FC<{ id: string; label: string; param: Parameter; value: string; onPick: (name: string | null) => void; page: Page; problem?: string }> = ({ id, label, param, value, onPick, page, problem }) => {
  const named = (name: string) => page.models.find((m) => m.name === name);
  const items: Choosable[] = [
    ...(param.none != null ? [{ value: "", title: param.none }] : []),
    ...(param.models ?? []).flatMap((name) => {
      const model = named(name);
      return model ? [{ value: name, title: model.title, line: model.can && describe({ can: model.can, speed: model.speed ?? null, cost: model.cost ?? null }), warning: page.lacks(name)?.text, group: model.from }] : [];
    }),
    ...(param.teams ?? []).map((team) => ({ value: team.name, title: team.title, line: team.info, group: t("team.teams") })),
  ];
  const shown = (value ? (named(value)?.title ?? param.teams?.find((team) => team.name === value)?.title ?? value) : param.none) ?? t("team.choose_model");
  return (
    <Picker
      id={`${id}-pick`}
      label={label}
      shown={shown}
      value={value || (param.none != null ? "" : null)}
      items={items}
      onPick={(name) => onPick(name || null)}
      links={[{ title: t("team.more_models"), onClick: page.toModels }]}
      wrong={!!problem}
      describedBy={value && problem ? `${id}-problem` : undefined}
    />
  );
};

/** What is missing for a model to answer, and the way there. */
export const Lacks: React.FC<{ lack: Lack }> = ({ lack }) => (
  <>
    {lack.text}{" "}
    <Link onClick={lack.go} className="underline underline-offset-2">
      {lack.act}
    </Link>
  </>
);
const lacksOf = (page: Page, model: string) => {
  const lack = page.lacks(model);
  return lack && <Lacks lack={lack} />;
};

/** Rows, and whose they are. */
interface RowsIn {
  rows: Row[];
  page: Page;
}

/** How the model of `value` is used here: its own values, in their sections; none for one that has none. */
const optionsIn = (id: string, name: string, param: Parameter, value: ParamValue | undefined, set: (value: ParamValue) => void, page: Page): { said: string; sections: Rows[]; page: Page } | undefined => {
  const { model: who, options } = picked(value);
  const model = page.models.find((m) => m.name === who);
  const own = optionsOf(model, param);
  if (!model || !own.page.length) return undefined;
  const usual = Object.fromEntries(own.params.map((p) => [p.name, p.default ?? undefined]));
  const inside: Page = {
    ...page,
    id,
    main: undefined,
    values: { ...usual, ...options },
    problems: under(name, page.problems),
    set: (its, v) => set(withOption(value, model, its, v ?? undefined)),
    back: (its) => (options[its] === undefined ? undefined : () => set(withOption(value, model, its, undefined))),
  };
  return { said: inShort(options, own), sections: sectionsOf(own), page: inside };
};
const optionsOfRow = (row: Row, page: Page) =>
  row.control === "model" || row.control === "optional_model" ? optionsIn(`${page.id}-${row.param.name}`, row.param.name, row.param, page.values[row.param.name], (value) => page.set(row.param.name, value), page) : undefined;

/** The problems of what is under `name`, by their own names. */
const under = (name: string, problems: Record<string, string>) => Object.fromEntries(Object.entries(problems).flatMap(([at, why]) => (at.startsWith(`${name}.`) ? [[at.slice(name.length + 1), why]] : [])));

const small = "cursor-pointer rounded-md px-[6px] text-ink-3 hover:bg-wash hover:text-text disabled:cursor-not-allowed disabled:opacity-40";

/** Several models, or members with a name and an instruction each; where the order counts, with buttons that move one. */
const List: React.FC<ControlProps> = ({ id, row, value, set, page }) => {
  const { param, title } = row;
  const members = param.kind === "members";
  const ordered = param.kind === "ordered_models";
  // A model of a list is its name, or has beside it how it is used.
  const entries: Member[] = members ? ((value ?? []) as Member[]) : ((value ?? []) as (string | ModelValue)[]).map((one) => ({ name: "", ...(typeof one === "string" ? { model: one } : one) }));
  const [said, setSaid] = useState("");
  const list = useRef<HTMLOListElement>(null);
  const least = param.none != null ? 0 : Math.max(1, param.min ?? 1);
  const alone = ({ name: _, ...one }: Member): string | ModelValue => (Object.keys(one).length > 1 ? one : one.model);
  const save = (next: Member[]) => set(next.length ? (members ? next : next.map(alone)) : null);
  const titleOf = (name: string) => page.models.find((m) => m.name === name)?.title ?? name;
  const add = () => {
    let n = entries.length + 1;
    while (entries.some((v) => v.name === t("lists.new_name", { n }))) n++;
    const names = param.models ?? [];
    const model = names.find((one) => !entries.some((m) => m.model === one)) ?? (members ? names[0] : undefined) ?? "";
    save([...entries, { name: t("lists.new_name", { n }), model }]);
  };
  const move = (from: number, to: number) => {
    const next = [...entries];
    next.splice(to, 0, ...next.splice(from, 1));
    save(next);
    setSaid(t("lists.moved", { name: titleOf(next[to].model), place: to + 1, all: next.length }));
    // The keyboard stays with the one moved.
    const buttons = list.current!.children[to].querySelectorAll<HTMLButtonElement>("[data-move]");
    const same = buttons[to < from ? 0 : 1];
    requestAnimationFrame(() => (same.disabled ? buttons[to < from ? 1 : 0] : same).focus());
  };
  return (
    <>
      <ol ref={list} aria-labelledby={`${id}-title`} className="m-0 flex list-none flex-col divide-y divide-line p-0 empty:hidden">
        {entries.map((m, i) => {
          const label = `${title} ${i + 1}`;
          const its = `${id}-${i}`;
          const edit = (one: Member) => save(entries.map((v, n) => (n === i ? one : v)));
          // The value of the model alone, without what belongs to the member.
          const { name, instruction, ...used } = m;
          const buttons = (
            <>
              {ordered && (
                <>
                  <button type="button" data-move className={small} aria-label={t("lists.move_up", { name: label })} disabled={i === 0} onClick={() => move(i, i - 1)}>↑</button>
                  <button type="button" data-move className={small} aria-label={t("lists.move_down", { name: label })} disabled={i === entries.length - 1} onClick={() => move(i, i + 1)}>↓</button>
                </>
              )}
              <button type="button" className={small} aria-label={t("common.remove_it", { name: label })} disabled={entries.length <= least} onClick={() => save(entries.filter((_, n) => n !== i))}>×</button>
            </>
          );
          const how = optionsIn(its, `${param.name}.${i}`, param, used, (next) => edit({ name, ...(instruction !== undefined && { instruction }), ...(typeof next === "string" ? { model: next } : (next as object as { model: string })) }), page);
          return (
            <li key={i}>
              <SettingRow
                id={its}
                title={members ? <Words label={t("lists.its_name", { name: label })} value={name} onSave={(next) => edit({ ...m, name: next })} className="w-[150px]" /> : `${i + 1}.`}
                problem={page.problems[`${param.name}.${i}`] ?? lacksOf(page, m.model)}
                more={
                  how && (members || typeof ((value ?? []) as unknown[])[i] === "object")
                    ? { label: how.said || t("team.how_used"), wrong: Object.keys(how.page.problems).length > 0, children: <Sections sections={how.sections} page={{ ...how.page, flat: true }} /> }
                    : undefined
                }
                below={members && <Words label={t("lists.its_instruction", { name: label })} value={instruction ?? ""} placeholder={t("lists.instruction")} onSave={(next) => edit({ ...m, instruction: next || undefined })} className="w-full" />}
              >
                <ModelPicker id={its} label={t("lists.its_model", { name: label })} param={{ ...param, none: undefined }} value={m.model} onPick={(model) => edit({ name, model: model ?? "", ...(instruction !== undefined && { instruction }) })} page={page} />
                {buttons}
              </SettingRow>
            </li>
          );
        })}
      </ol>
      {entries.length < Math.min(32, param.max ?? 32) && (
        <div className="px-4 py-[9px]">
          <Link aria-label={t("lists.add_to", { title })} onClick={add} className="text-small">
            {t("common.add_more")}
          </Link>
        </div>
      )}
      {ordered && <span role="status" className="sr-only">{said}</span>}
    </>
  );
};

/** A line of text, saved on Return or on leaving the field. */
const Words: React.FC<{ label: string; value: string; placeholder?: string; onSave: (text: string) => void; className: string }> = ({ label, value, placeholder, onSave, className }) => {
  const [text, setText] = useState(value);
  useEffect(() => setText(value), [value]);
  const done = () => text !== value && onSave(text);
  return <input value={text} aria-label={label} placeholder={placeholder} onChange={(e) => setText(e.target.value)} onKeyDown={(e) => e.key === "Enter" && done()} onBlur={done} className={`${inputClass} ${className}`} />;
};

/** The values that the part picked for a parameter takes itself. */
const partIn = (id: string, param: Parameter, value: ParamValue | undefined, set: (value: ParamValue) => void, page: Page): { sections: Rows[]; page: Page } | undefined => {
  const it = pickedPart(param, value);
  if (!it?.part?.page.length) return undefined;
  const { name, part, values } = it;
  // Only what differs is in the value: the rest is as the part has it.
  const usual = Object.fromEntries(part!.params.flatMap((p) => (p.default == null ? [] : [[p.name, p.default]])));
  const inside: Page = {
    ...page,
    id,
    main: undefined,
    values: { ...usual, ...values },
    problems: under(param.name, page.problems),
    set: (its, v) => set(partWith(name, values, its, isDefault(v, usual[its]) ? undefined : v)),
    back: (its) => (values[its] === undefined ? undefined : () => set(partWith(name, values, its, undefined))),
  };
  return { sections: sectionsOf(part!), page: inside };
};

/** What belongs to the row above. */
const Under: React.FC<{ children: React.ReactNode }> = ({ children }) => <div className="divide-y divide-line bg-wash/50 ps-[18px]">{children}</div>;

const Sections: React.FC<{ sections: Rows[]; page: Page }> = ({ sections, page }) => sections.map((section, k) => <RowsOf key={k} rows={section.rows} page={page} />);

/** Somebody who may be nobody: a switch, and under it which model it is. Off and on again it is the same one. */
const Optional: React.FC<ControlProps & { below?: React.ReactNode }> = ({ id, row, value, problem, set, page, below }) => {
  const { param, title, info } = row;
  const { model } = picked(value);
  const last = useRef(value);
  if (model) last.current = value;
  const first = page.first(param);
  const back = page.back(param.name);
  const none = !model && !first && (
    <>
      {t("team.no_fit")} <Link onClick={page.toModels}>{t("team.more_models")}</Link>
    </>
  );
  return (
    <>
      <SettingRow id={id} title={title} line={none || info}>
        <Switch checked={!!model} disabled={!!none} onChange={(on) => set(on ? (picked(last.current).model ? last.current : first) : null)} ariaLabelledBy={`${id}-title`} />
      </SettingRow>
      {model && (
        <Under>
          <SettingRow id={`${id}-model`} title={t("team.model")} onReset={back} isDefault={!back} problem={problem ?? lacksOf(page, model)}>
            <ModelPicker id={id} label={title} param={{ ...param, none: undefined }} value={model} onPick={set} page={page} problem={problem} />
          </SettingRow>
          {below}
        </Under>
      )}
    </>
  );
};

const Setting: React.FC<ControlProps> = (props) => {
  const { id, row, value, problem, set, page } = props;
  const { param, control, title } = row;
  const part = control === "part" ? pickedPart(param, value) : null;
  const input = () => {
    switch (control) {
      case "switch":
        return <Switch checked={value === true} onChange={set} ariaLabelledBy={`${id}-title`} />;
      case "model":
        return <ModelPicker id={id} label={title} param={param} value={picked(value).model} onPick={set} page={page} problem={problem} />;
      case "choice":
        return <Enum {...props} />;
      case "part":
        return (
          <select className={selectClass} value={part?.name ?? ""} onChange={(e) => set(e.target.value || null)} {...described(props)}>
            <option value="">{param.none ?? t("lists.usual")}</option>
            {part && !part.part && <option value={part.name}>{part.name}</option>}
            {(param.choices as Part[] | undefined)?.map((one) => <option key={one.name} value={one.name}>{one.title}</option>)}
          </select>
        );
      case "slider":
        return <Slider {...props} />;
      default:
        return <Field {...props} />;
    }
  };
  const list = control === "list";
  // A switch is put back by itself.
  const back = control === "switch" ? undefined : page.back(param.name);
  const its = control === "part" ? partIn(id, param, value, set, page) : undefined;
  const how = optionsOfRow(row, page);
  if (control === "optional_model") return <Optional {...props} below={page.flat && how && <Sections {...how} />} />;
  // One that a team cannot do without has how it is used beside it.
  const beside = !page.flat && !row.when && how?.sections.filter((section) => !section.folded);
  return (
    <>
      <SettingRow
        id={id}
        title={title}
        line={part?.part?.info ?? (control === "part" && !part ? param.usual?.info : undefined) ?? row.info}
        onReset={back}
        isDefault={control === "switch" ? undefined : !back}
        // Without a model the menu itself says that one is to be chosen.
        problem={control !== "model" ? problem : picked(value).model ? (problem ?? lacksOf(page, picked(value).model)) : undefined}
        more={its && !page.flat ? { label: t("team.its_settings"), wrong: Object.keys(its.page.problems).length > 0, children: <Sections sections={its.sections} page={{ ...its.page, flat: true }} /> } : undefined}
      >
        {!list && input()}
      </SettingRow>
      {page.flat && (its ?? how) && (
        <Under>
          <Sections {...(its ?? how)!} />
        </Under>
      )}
      {beside && <Sections sections={beside} page={how!.page} />}
      {list && <List {...props} />}
    </>
  );
};

/** Whether something is wrong with a value, or with what is under it. */
const isWrong = (name: string, { problems }: Page) => Object.keys(problems).some((at) => at === name || at.startsWith(`${name}.`));

/** The rows that are shown now: whose condition holds, or that have something wrong, for nothing is saved until it is right. */
const shownOf = ({ rows, page }: RowsIn) => rows.filter(({ when, param }) => holds(when, page.values) || isWrong(param.name, page));

const RowsOf: React.FC<RowsIn> = ({ rows, page }) =>
  shownOf({ rows, page }).map((row) => {
    const { name } = row.param;
    const setting = (
      <Setting
        key={name}
        id={`${page.id}-${name}`}
        row={row}
        value={divided(page.values[name], row.per)}
        problem={page.problems[name]}
        set={(value) => page.set(name, multiplied(value, row.per))}
        page={page}
      />
    );
    // What goes with a row of the same card stands under it.
    return rows.some(({ param }) => param.name === row.when?.param) ? <Under key={name}>{setting}</Under> : setting;
  });

/** What of a card is under Advanced: how the models that stand open there are used, by the model's name where there are
 * several; `then`, the app's own; and what the team has there. */
const advancedOf = ({ rows, more, block }: Card, page: Page, then?: React.ReactNode): (RowsIn & { then?: React.ReactNode })[] => {
  const flat = { ...page, flat: true };
  const several = rows.filter(({ control }) => control === "model" || control === "optional_model").length > 1;
  const used = shownOf({ rows, page }).flatMap((row) => {
    const beside = row.control === "model" && !row.when && !block;
    const how = optionsOfRow(row, flat);
    const sections = how?.sections.filter(({ folded }) => folded || !beside) ?? [];
    return sections.map((one) => ({ page: how!.page, rows: several ? one.rows.map((its) => ({ ...its, title: t("meta.named", { name: row.param.title, value: its.title }) })) : one.rows }));
  });
  return [...used, ...(then ? [{ rows: [], page, then }] : []), { rows: more, page: flat }];
};

/** The fold at the end of a card, open from the start when something in it is wrong. */
const Advanced: React.FC<{ id: string; card: Card; page: Page; then?: React.ReactNode }> = ({ id, card, page, then }) => {
  const [open, setOpen] = useState(false);
  useEscape(open, () => setOpen(false));
  const inside = advancedOf(card, page, then);
  const there = inside.flatMap((its) => shownOf(its).map((row) => ({ id: `${its.page.id}-${row.param.name}`, wrong: isWrong(row.param.name, its.page) })));
  if (!there.length && !then) return null;
  const shown = open || there.some(({ wrong }) => wrong);
  return (
    <div data-setting={id}>
      <button
        type="button"
        aria-expanded={shown}
        aria-controls={`${id}-more`}
        aria-label={t("meta.named", { name: card.title, value: t("common.advanced") })}
        data-holds={there.map((one) => one.id).join("\n")}
        onClick={() => setOpen(!shown)}
        className="flex w-full cursor-pointer items-center gap-[6px] px-4 py-[9px] text-start text-small leading-[19px] text-link hover:underline"
      >
        {t("common.advanced")} <Arrow open={shown} />
      </button>
      {shown && (
        <div id={`${id}-more`} role="group" aria-label={t("meta.named", { name: card.title, value: t("common.advanced") })} className="divide-y divide-line border-t border-line bg-wash/50">
          {card.about && <p className="m-0 px-4 py-[8px] text-small leading-[19px] text-ink-2">{card.about}</p>}
          {inside.map(({ then: its, ...one }, k) => (
            <React.Fragment key={k}>
              <RowsOf {...one} />
              {its}
            </React.Fragment>
          ))}
        </div>
      )}
    </div>
  );
};

/** Rows with several fields each, a column for each kind: the unit stands with the row's name. */
const Table: React.FC<RowsIn & { title: string; columns: string[] }> = ({ title, columns, rows, page }) => {
  const lines = Array.from({ length: Math.ceil(rows.length / columns.length) }, (_, n) => rows.slice(n * columns.length, (n + 1) * columns.length));
  const named = (name: string, { unit }: Row) => (unit ? t("meta.in_unit", { name, unit: unitWords(unit) }) : name);
  const idOf = (row: Row) => `${page.id}-${row.param.name}`;
  return (
    <table aria-label={title} className="w-full border-collapse text-start">
      <thead>
        <tr className="border-b border-line text-small leading-[18px] text-ink-2">
          <td />
          {columns.map((column) => (
            <th key={column} scope="col" className="w-[136px] py-[8px] pe-4 text-end font-semibold">
              {column}
            </th>
          ))}
        </tr>
      </thead>
      <tbody className="divide-y divide-line">
        {lines.map((line) => {
          const wrong = line.filter((row) => page.problems[row.param.name]);
          return (
            <tr key={line[0].param.name}>
              <th scope="row" className="min-w-0 px-4 py-[9px] text-start text-body font-normal leading-[22px]">
                <span data-text-of={idOf(line[0])} className="block">
                  <span className="relative">
                    {named(line[0].title, line[0])}
                    {line.map((row) => (
                      <Said key={row.param.name} id={idOf(row)} reset={false} />
                    ))}
                  </span>
                </span>
                {wrong.map((row) => (
                  <span key={row.param.name} id={`${idOf(row)}-problem`} role="alert" className="block select-text text-small leading-[19px] text-warning">
                    {page.problems[row.param.name]}
                  </span>
                ))}
              </th>
              {line.map((row) => {
                const [{ name }, title] = [row.param, named(row.param.title, row)];
                const back = page.back(name);
                return (
                  <td key={name} data-setting={idOf(row)} className="py-[9px] pe-4 align-top">
                    <span className="flex items-center justify-end gap-2">
                      {back && <ResetButton of={title} onClick={back} />}
                      <Field id={idOf(row)} row={{ ...row, title, info: undefined, unit: undefined }} value={divided(page.values[name], row.per)} problem={page.problems[name]} set={(value) => page.set(name, multiplied(value, row.per))} page={page} />
                    </span>
                  </td>
                );
              })}
            </tr>
          );
        })}
      </tbody>
    </table>
  );
};

/** Live's switch: whether it is on now, and what it does, or why it cannot be turned on; and what the model it talks with
 * costs. */
export interface LiveSwitch {
  on: boolean;
  line: React.ReactNode;
  costs?: string;
  disabled: boolean;
  turn: (on: boolean) => void;
}

/** `memory`: the choice of what the main model remembers, where a team has it. */
export const TeamRows: React.FC<{ team: { params: Parameter[]; page: Section[] }; live?: LiveSwitch; memory?: React.ReactNode } & Page> = ({ team, live, memory, ...page }) => {
  const draw = (card: Card, k: number) => {
    const { title, info, rows, block, columns } = card;
    if (block === "cli_agents") return <Coders key={title} id={page.id} title={title} rows={rows} values={page.values} set={page.set} />;
    if (block === "live" && !live) return null;
    const folded = <Advanced id={`${page.id}-more-${k}`} card={card} page={page} then={rows.some(({ param }) => param.name === page.main) && memory} />;
    if (block === "live")
      return (
        // What other pages link to.
        <SettingsGroup key={title} id={`${page.id}-live`} title={title}>
          <SettingRow id={`${page.id}-live-on`} title={title} line={rows.length ? live!.line : info}>
            <Switch checked={live!.on} disabled={live!.disabled || !rows.length} onChange={live!.turn} ariaLabelledBy={`${page.id}-live-on-title`} />
          </SettingRow>
          {rows.length > 0 && (
            <Under>
              <RowsOf rows={rows.map((row) => (row.param.kind === "live_model" ? { ...row, info: live!.costs } : row))} page={page} />
            </Under>
          )}
          {folded}
        </SettingsGroup>
      );
    // One whose rows all wait for another value is not there.
    if (!shownOf({ rows, page }).length && !shownOf({ rows: card.more, page }).length) return null;
    return (
      <SettingsGroup key={title} title={title} line={info}>
        {columns ? <Table title={title} columns={columns} rows={rows} page={page} /> : <RowsOf rows={rows} page={page} />}
        {folded}
      </SettingsGroup>
    );
  };
  return cardsOf(team).map(draw);
};
