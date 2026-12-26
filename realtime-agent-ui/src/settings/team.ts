// The teams as the app describes them (`team.get`, docs/code/bridge.md): what each takes, in the
// sections it is shown in, what counts now, and the models that can stand where one is picked. What
// a value does and whether it is right is the app's to say; nothing here knows a team, a block, a
// setting or a model by its name.
import { dotted } from "../i18n";
import type { Described } from "./Catalogue";

export type Member = { name: string; model: string; instruction?: string; [option: string]: ParamValue | undefined };
/** A part of a team with the values that differ from its own defaults; with none it is its name alone. */
export interface PartValue {
  part: string;
  [value: string]: ParamValue | undefined;
}
/** A model with the ways it is used that differ from its own; with none it is its name alone. */
export interface ModelValue {
  model: string;
  [option: string]: ParamValue | undefined;
}
export type ParamValue = string | number | boolean | (string | ModelValue)[] | Member[] | PartValue | ModelValue | null;
/** What a parameter of the kind `part` may be: a ready one or one of the user's own, with the values it takes itself. */
export type Part = { name: string; title: string; info: string; params: Parameter[]; page: Section[] };
/** Another team, where one may stand in place of a model. */
export type OtherTeam = { name: string; title: string; info: string };
export type Parameter = {
  name: string;
  title: string;
  info?: string;
  kind:
    | "member" | "model" | "live_model" | "any_model" | "picture_model" | "judge_model" | "models" | "ordered_models" | "members"
    | "number" | "count" | "seconds" | "fraction" | "enum" | "flag" | "text" | "part";
  default?: ParamValue;
  /** The word for leaving it out: with it the parameter is optional. */
  none?: string | null;
  /** Left out it is another's model, which `none` names; without this, one left out is nobody. */
  same_as?: string | null;
  min?: number | null;
  max?: number | null;
  choices?: (string | Part)[];
  /** For one that takes a member: the teams that may be it. Its value is then the name of a model or
   * of one of them. */
  teams?: OtherTeam[];
  /** Of the kind `part`: what it does when none is picked. */
  usual?: { title: string; info: string } | null;
  /** For one that names a model: who can stand here, in this order. */
  models?: string[];
  /** Which of a model's own `params` mean something here. */
  options?: string[];
};
export type When = { param: string; is?: ParamValue };
export type Control = "model" | "optional_model" | "list" | "switch" | "slider" | "number" | "text" | "choice" | "part";
export type Item = {
  param: string;
  title?: string;
  info?: string;
  control?: Control;
  unit?: string;
  labels?: Record<string, string>;
  /** Of a model's options: the words for the line under it, by the value as text. */
  short?: Record<string, string>;
  when?: When;
};
export type Section = {
  title: string;
  info?: string;
  /** Under Advanced, in the card of the section that stands open under the same title. */
  folded?: boolean;
  /** It is about a part of the app that has a switch of its own: Live, whose values stand under that one, or the
   * coding agents, of which there are more than are set up. Without `items`, `info` says why there are none. */
  block?: "live" | "cli_agents";
  /** What heads the columns of a table, whose rows the items fill one after the other. */
  columns?: string[];
  items?: Item[];
};
/** Parameters by name; undefined is one left out, as it is in the JSON. */
export type Params = Record<string, ParamValue | undefined>;

/** A model that can stand somewhere in a team, and how it can be used. */
export interface TeamModel extends Partial<Described> {
  name: string;
  /** What the user reads, always. */
  title: string;
  /** Where it is reached, and the account that is, null for a server of the user's own. */
  from: string;
  source?: string | null;
  /** Of one that talks with the user: what that costs, in its maker's prices. */
  talk_costs?: string | null;
  params: Parameter[];
  page: Section[];
}

/** One team: the app's own, or a file of the user's. */
export interface Team {
  name: string;
  title: string;
  info: string;
  own: boolean;
  /** Its file can be deleted. */
  removable?: boolean;
  /** The one of the examples in which what it remembers of a task is a choice, by its file, and its class there. */
  open?: { example: string; class: string } | null;
  /** The parameter that names its main model; null for a team that has none. */
  main: string | null;
  /** Its file; null while it is as the app brings it. */
  file: string | null;
  /** Which of the switches it can work with, and whether with both at once. */
  takes: { live: boolean; persistent: boolean; both: boolean };
  params: Parameter[];
  page: Section[];
  /** What counts, wherever it comes from. */
  values: Params;
  /** What counts when its file does not say. */
  usual: Params;
  /** What its file says itself, by name. */
  said: string[];
  /** What is wrong with a value, by its parameter. */
  problems: Record<string, string>;
}

/** `team.get`. */
export interface Teams {
  /** The name of the team in use; null for none. */
  team: string | null;
  entries: Team[];
  models: TeamModel[];
  /** Why a session cannot start with it. */
  problem: string | null;
  /** The user's Python files that may not run before they say yes, and so are no team yet. */
  asks: PythonFile[];
  /** Those they said yes to. */
  allowed: string[];
  /** The user's files that are no team, and why. */
  wrong: string[];
}

export interface PythonFile {
  file: string;
  /** Which text of it the yes is to. */
  hash: string;
  /** They said yes to an earlier one. */
  changed: boolean;
}

/** The model a value names, and how it is used where that is not the model's own way. */
export const picked = (value: ParamValue | undefined): { model: string; options: Params } => {
  if (value == null || typeof value !== "object" || Array.isArray(value)) return { model: typeof value === "string" ? value : "", options: {} };
  const { model, ...options } = value as ModelValue;
  return { model, options };
};

/** Who is sent something while a team works: where the models that its settings name are reached, each
 * once; `live`, those of Live alone. A team in a model's place brings its own. */
export const reached = (team: Team, { entries, models }: Pick<Teams, "entries" | "models">, live = false, seen: string[] = []): TeamModel[] => {
  const named = sectionsOf(team)
    .filter((section) => (section.block === "live") === live)
    .flatMap((section) => section.rows)
    .filter(({ param, when }) => holds(when, team.values) && (param.models || param.teams))
    .flatMap(({ param }) => [team.values[param.name]].flat())
    .map((value) => picked(value as ParamValue).model);
  const all = named.flatMap((name) => {
    const model = models.find((one) => one.name === name);
    const other = entries.find((one) => one.name === name);
    return model ? [model] : other && !seen.includes(name) ? reached(other, { entries, models }, live, [...seen, team.name, name]) : [];
  });
  return all.filter((one, k) => all.findIndex((other) => other.from === one.from) === k);
};

/** What a team begins with when it is chosen: without a main model of its own, with that of the team
 * in use, where that one can stand there; and so with the one that talks with the user, or else with the first there
 * is that `can` answer. */
export const startOf = (team: Team, used: Team | undefined, can: (model: string) => boolean = () => false): Params => {
  const start: Params = {};
  const lacks = (place: Parameter | undefined): place is Parameter => !!place && team.values[place.name] == null;
  const mine = used?.main && used.values[used.main];
  const place = team.params.find((p) => p.name === team.main);
  if (mine && lacks(place) && place.models?.includes(picked(mine).model)) start[place.name] = mine;
  const talks = team.params.find((p) => p.kind === "live_model");
  if (lacks(talks)) {
    const had = used?.values[talks.name];
    const voice = had && talks.models?.includes(picked(had).model) ? had : talks.models?.find(can);
    if (voice) start[talks.name] = voice;
  }
  return start;
};

/** The model that a switch turns on with: the first that can answer and is not the main one, for a second look is
 * another's; else the first there is. */
export const firstFor = ({ models = [] }: Parameter, main: string, can: (model: string) => boolean): string | undefined => {
  const ready = models.filter(can);
  return ready.find((name) => name !== main) ?? ready[0] ?? models[0];
};

/** A model as its parameter's value, with `value` for its option `name`; what is as the model has it is left out. */
export const withOption = (value: ParamValue | undefined, model: TeamModel, name: string, option: ParamValue | undefined): ParamValue => {
  const { options } = picked(value);
  const usual = model.params.find((p) => p.name === name)?.default;
  const next = Object.entries({ ...options, [name]: option }).filter(([its, v]) => v !== undefined && !(its === name && v === usual));
  return next.length ? { model: model.name, ...Object.fromEntries(next) } : model.name;
};

/** The options of a model that mean something at a parameter, as a page draws them. */
export const optionsOf = (model: TeamModel | undefined, param: Parameter): { params: Parameter[]; page: Section[] } => {
  const has = (name: string) => !!param.options?.includes(name) && !!model?.params.some((p) => p.name === name);
  return {
    params: model?.params ?? [],
    page: (model?.page ?? []).map((section) => ({ ...section, items: section.items?.filter((item) => has(item.param)) })).filter((section) => section.items?.length),
  };
};

/** How a model is used, in a few words: "sees the picture · low effort". */
export const inShort = (options: Params, own: { params: Parameter[]; page: Section[] }): string => {
  const items = own.page.flatMap((section) => section.items ?? []);
  return dotted(...own.params.map((param) => items.find((item) => item.param === param.name)?.short?.[String(options[param.name] ?? param.default)]));
};

/** Whether an item is shown, as the core tells whether a part of a team is in the session: its
 * parameter is set, which for a switch is on, or has the value asked for. */
export const holds = (when: When | undefined, params: Params): boolean => {
  if (!when) return true;
  const value = params[when.param];
  return when.is === undefined ? value != null && value !== false : value === when.is;
};

/** An item as it is drawn, with its parameter and what it leaves out filled in from it. `per` is
 * how much of the parameter's own unit one of the page's is: a time in minutes is kept in seconds. */
export type Row = Pick<Item, "unit" | "when"> & { param: Parameter; title: string; info?: string; control: Control; labels: Record<string, string>; per: number };
export type Rows = Pick<Section, "title" | "info" | "block" | "columns"> & { folded: boolean; rows: Row[] };
/** A section as a card: what stands open, and what of it is under Advanced, with the words that has for itself. */
export type Card = Omit<Rows, "folded"> & { more: Row[]; about?: string };

/** `value` in units of `per`, and back; anything but a number as it is. */
export const divided = <T,>(value: T, per: number): T => (typeof value === "number" && per !== 1 ? ((value / per) as T) : value);
export const multiplied = <T,>(value: T, per: number): T =>
  typeof value === "number" && per !== 1 ? (Number((value * per).toPrecision(12)) as T) : value;

const CONTROLS: Record<Parameter["kind"], Control> = {
  member: "model", model: "model", live_model: "model", any_model: "model", picture_model: "model", judge_model: "model",
  models: "list", ordered_models: "list", members: "list",
  number: "number", count: "number", seconds: "number", fraction: "number",
  enum: "choice", flag: "switch", text: "text", part: "part",
};

/** What a team's page shows: its sections, each with its rows. */
export const sectionsOf = ({ params, page }: { params: Parameter[]; page: Section[] }): Rows[] => {
  const row = (item: Item): Row => {
    const own = params.find((p) => p.name === item.param)!;
    const per = own.kind === "seconds" && item.unit === "minutes" ? 60 : 1;
    const control = item.control ?? CONTROLS[own.kind];
    const param = { ...own, default: divided(own.default, per), min: divided(own.min, per), max: divided(own.max, per) };
    return {
      param,
      per,
      title: item.title ?? param.title,
      info: item.info ?? param.info,
      // A model or nobody: a switch, and the model under it.
      control: control === "model" && own.none != null && !own.same_as ? "optional_model" : control,
      unit: item.unit ?? (param.kind === "seconds" ? "s" : undefined),
      labels: item.labels ?? {},
      when: item.when,
    };
  };
  return page.map(({ items = [], folded, ...section }) => ({ ...section, folded: !!folded, rows: items.map(row) }));
};

/** A team's page as cards: those that stand open, each with what is folded under its title. What is folded under a
 * title that nothing open has is a card of its own. */
export const cardsOf = (team: { params: Parameter[]; page: Section[] }): Card[] => {
  const sections = sectionsOf(team);
  const [open, folded] = [sections.filter((one) => !one.folded), sections.filter((one) => one.folded)];
  const card = ({ folded: _, ...section }: Rows): Card => {
    const its = folded.find((one) => one.title === section.title);
    return { ...section, more: its?.rows ?? [], about: its?.info };
  };
  const alone = folded.filter(({ title }) => !open.some((one) => one.title === title));
  return [...open.map(card), ...alone.map((one) => ({ ...card(one), info: undefined, rows: [] }))];
};

/** The part that `value` picks among what `param` may be, and the values it was given; null for the
 * usual one, the parameter's default, which is not among them. */
export const pickedPart = (param: Parameter, value: ParamValue | undefined): { name: string; part?: Part; values: Params } | null => {
  const read = (v: ParamValue | undefined) => (typeof v === "string" ? { part: v } : (v as PartValue | null | undefined));
  const { part: name, ...values } = read(value) ?? { part: undefined };
  if (name === undefined || name === read(param.default)?.part) return null;
  return { name, part: (param.choices as Part[] | undefined)?.find((one) => one.name === name), values };
};

/** A part as its parameter's value, with `value` for its own `name`; left out, that one is as the part has it. */
export const partWith = (part: string, values: Params, name: string, value: ParamValue | undefined): ParamValue => {
  const given = Object.entries({ ...values, [name]: value }).filter(([, v]) => v !== undefined);
  return given.length ? { part, ...Object.fromEntries(given) } : part;
};

/** The values a slider stops at: its ends, and round steps between them, a hundred or so; whole ones for a count. */
export const stopsOf = ({ kind, min, max }: Parameter): number[] => {
  const [from, to] = [min!, max!];
  const rough = (to - from) / 100;
  const ten = 10 ** Math.floor(Math.log10(rough));
  const round = [1, 2, 5, 10].map((n) => n * ten).find((n) => n >= rough * 0.999)!;
  const step = kind === "count" ? Math.max(1, Math.round(round)) : round;
  // Without the last digits that come from counting in fractions.
  const first = Math.floor(from / step);
  const steps = Array.from({ length: Math.floor((to - from) / step) + 2 }, (_, n) => Number(((first + n) * step).toPrecision(10)));
  return [from, ...steps.filter((n) => n > from && n < to), to];
};
