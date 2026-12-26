// The tasks of History as a table for a spreadsheet: a line a task, with a comma between the fields (RFC
// 4180), as numbers and times a program reads.
import { t } from "../i18n";
import type { HistoryTask } from "./state";

/** One field. A text that a spreadsheet would take for a formula is a text: a task may be any words. */
const field = (value: string | number | undefined | null): string => {
  if (typeof value !== "string") return value == null ? "" : String(value);
  const text = /^[=+\-@\t\r]/.test(value) ? `'${value}` : value;
  return /[",\r\n]/.test(text) ? `"${text.replace(/"/g, '""')}"` : text;
};

const two = (n: number) => String(n).padStart(2, "0");
/** "2026-12-24 18:49:05", where the user is. */
const when = (started: number): string => {
  const at = new Date(started * 1000);
  return `${at.getFullYear()}-${two(at.getMonth() + 1)}-${two(at.getDate())} ${two(at.getHours())}:${two(at.getMinutes())}:${two(at.getSeconds())}`;
};
const seconds = (s: number | undefined) => (s === undefined ? undefined : Number(s.toFixed(1)));

/** `team` gives a task's team its title, `model` a model of the configuration its provider's name for it. */
export const tableOf = (tasks: HistoryTask[], team: (task: HistoryTask) => string | undefined, model: (name: string) => string): string => {
  const head = [t("table.started"), t("table.task"), t("table.outcome"), t("table.team"), t("table.rounds"), t("table.seconds"), t("table.waited"), t("table.tokens_in"), t("table.tokens_out"), t("table.cost"), t("table.models")];
  const lines = tasks.map((task) => [
    when(task.started), task.text, t(`outcomes.${task.outcome}`), team(task), task.rounds, seconds(task.seconds), seconds(task.waited_s ?? 0),
    task.input_tokens, task.output_tokens, task.cost_usd, task.models?.map(model).join("; "),
  ]);
  // With its mark, by which a spreadsheet knows that the letters are UTF-8.
  return `\uFEFF${[head, ...lines].map((line) => line.map(field).join(",")).join("\r\n")}\r\n`;
};
