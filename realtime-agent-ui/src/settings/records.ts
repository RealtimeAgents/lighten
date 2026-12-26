// The records of one task (`history.text`, a JSON object a line) as a person reads them: what was said and
// done, what was read on the screen, and every other text in them. Whoever gives the file away is to find in
// it what they would rather keep, so a text no rule here knows is among the others and never left out; only
// numbers and the program's own marks are.
import { commandWords } from "../card/command";
import { t, wordFor } from "../i18n";
import { actionResult } from "./state";

export interface Records {
  /** In the order it was. `at_s` counts from the task's start; `came` is what became of it. */
  did: { at_s: number; text: string; came?: string }[];
  /** The windows that were in front, and the texts read in them, each once. */
  windows: string[];
  screen: string[];
  rest: string[];
}

type Json = Record<string, any>;

/** The fields that hold a word of the program's own, by which nobody learns anything. */
const MARKS = new Set(
  "kind event type state status reason reply_id action_id last_action submission_id request_id hedge_of race id encoding protocol shell platform permissions capabilities mode role button how confidence check surface stop stopped by".split(" "),
);

/** Every text in `value` but the marks. */
const textsIn = (value: unknown, key = ""): string[] => {
  if (MARKS.has(key)) return [];
  if (typeof value === "string") return [value];
  if (Array.isArray(value)) return value.flatMap((one) => textsIn(one, key));
  return value && typeof value === "object" ? Object.entries(value).flatMap(([name, one]) => textsIn(one, name)) : [];
};

const parsed = (line: string): Json | string => {
  try {
    const record = JSON.parse(line);
    return record && typeof record === "object" ? record : line;
  } catch {
    return line;
  }
};

/** Each once, the empty ones left out. */
const each = (texts: string[]): string[] => [...new Set(texts.map((text) => text.trim()).filter(Boolean))];

/** What an action did, by the line that the model wrote for it: its verb, and what the model or the window
 * calls the control, or what was typed, pressed or opened; `typed` is the whole of a text that came in pieces.
 * No longer than `most` characters of these. */
export const doneWords = ({ line = "", description }: { line?: string; description?: string }, typed?: string, most = Infinity): string => {
  const [, named, rest] = /^(?:\((.+?)\)\s+)?([^]*)$/.exec(line.trim())!;
  const [, verb = "", control, told = ""] = /^(\w+)(?: #\d+ "([^"]*)")?\s*([^]*)$/.exec(rest) ?? [];
  const name = description || named || control;
  if (typed !== undefined || ["type", "press", "open"].includes(verb)) {
    const what = commandWords(`${verb || "type"} ${typed ?? told}`, most);
    return name && verb !== "open" ? `${what} · ${name}` : what;
  }
  return commandWords(name && verb ? `(${name}) ${verb}` : rest, most);
};

export const readRecords = (text: string): Records => {
  const all = text.split("\n").filter((line) => line.trim()).map(parsed);
  const records = all.filter((one): one is Json => typeof one === "object");
  const did: Records["did"] = [];
  const windows: string[] = [];
  const screen: string[] = [];
  // What an action types comes in pieces while the model still writes it.
  const typed = new Map<string, string>();
  const asked = new Map<string, Records["did"][number]>();
  const said = new Map<string, Records["did"][number]>();
  const start = records.find((record) => record.kind === "task" && record.event === "start")?.core_ms ?? 0;
  for (const record of records) {
    const { kind, event, core_ms = start } = record;
    const m: Json = record.message ?? {};
    const add = (text: string, came?: string, ms: number = core_ms) => {
      const row = { at_s: Math.max(0, ms - start) / 1000, text, came };
      did.push(row);
      return row;
    };
    const what = `${kind}.${event ?? m.type ?? ""}`;
    if (what === "task.start" || what === "task.user") add(t("history.you", { text: record.text ?? "" }));
    else if (what === "task.end" && record.text) add(t("meta.named", { name: t("history.answer"), value: record.text }));
    else if (what === "core.show" && m.text?.text && !String(m.text.id).startsWith("core-")) {
      const before = m.text.append && said.get(m.text.id);
      if (before) before.text += m.text.text;
      else said.set(m.text.id, add(m.text.text));
    } else if (what === "shell.confirmation") {
      const row = asked.get(m.action_id) ?? add(t("history.asked", { text: m.text ?? "" }));
      asked.set(m.action_id, row);
      if (m.state !== "shown") row.came = wordFor("answers", m.state) ?? m.state;
    } else if (what === "core.act" && m.action?.kind === "type") typed.set(m.action_id, m.action.text ?? "");
    else if (what === "core.type.more") typed.set(m.action_id, (typed.get(m.action_id) ?? "") + (m.text ?? ""));
    else if (kind === "action") {
      const changed = typeof record.first_change_shell_us === "number" ? true : typeof record.settled_shell_us === "number" ? false : null;
      const came = actionResult({ status: record.status ?? null, reason: record.reason ?? null, changed, effect: record.effect?.text, by_end: record.by_end });
      add(doneWords(record, typed.get(record.action_id)), came, record.act_sent_core_ms ?? core_ms);
    } else if (kind === "read_page") screen.push(...textsIn(record.result));
    // The controls as Live was told them, a line each: most are the same from one list to the next.
    else if (what === "live.list") screen.push(...String(record.text ?? "").split("\n"));
    const front = m.frontmost ?? m.beside;
    if (front) windows.push([front.app, front.window?.title].filter(Boolean).join(" · "));
    const read = [record.elements?.items, m.elements?.items ?? m.elements, m.regions].flat(2).filter(Boolean);
    screen.push(...read.flatMap((one) => textsIn(one)));
  }
  did.sort((a, b) => a.at_s - b.at_s);
  const shown = { windows: each(windows), screen: each(screen) };
  // The model's replies whole, before the lines of them that other records repeat. The pieces of a text that
  // stands above whole are none of the others. What Live is told at its start is the app's own, and long: last.
  const is = (kind: string, event: string) => (one: Json) => one.kind === kind && one.event === event;
  const [lists, opens] = [is("live", "list"), is("live", "opens")];
  const others = [...all.filter((one) => typeof one === "string"), ...records.filter((one) => one.kind === "model"), ...records.filter((one) => !opens(one)), ...records.filter(opens)]
    .filter((one) => typeof one === "string" || (one.message?.type !== "type.more" && !lists(one)))
    .flatMap((one) => textsIn(one));
  const above = new Set(shown.screen);
  let told = [...did.flatMap(({ text, came }) => [text, came ?? ""]), ...shown.windows].join("\n");
  const rest = each(others).filter((one) => {
    if (above.has(one) || told.includes(one)) return false;
    told += `\n${one}`;
    return true;
  });
  return { did, ...shown, rest };
};
