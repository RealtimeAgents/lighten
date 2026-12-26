// What became of a policy that acts for the task (ra_core::PolicyEvent), how it stands, and what the
// user is asked about one, in words: on the card, and in Settings.
import { dotted, numeral, t } from "./i18n";
import { visible } from "./visible";

export interface PolicyStep {
  event: string;
  /** Its number: each policy and each change of it has the next one, those that did not go in too. */
  revision: number;
  /** Which of its versions that is, one gone back to not counted again. Older records have none. */
  version?: number | null;
  /** With `back` and `better`: the version it is compared with, and what that one and this one did on
   * average, when both have played. */
  was?: number | null;
  means?: [number, number] | null;
  /** What it said, or why it waits or is over. */
  detail: string;
  /** How well it does by its own measure, when it says. */
  score?: number | null;
}

/** A policy as the shelf tells it (ra_policy::shelf::Told). */
export interface Told {
  id: string;
  title: string;
  /** What it was asked for. */
  wanted: string;
  /** How it stood at last, in its own words. */
  did: string | null;
  score: number | null;
  rounds: number;
  /** Over two rounds or more. */
  mean: number | null;
  ran_s: number;
  /** The model that wrote it, and the day. */
  by: string;
  /** The day it was last begun from, or else kept: "2026-12-24". */
  used: string | null;
}

/** How one stands (ra_policy::Shows): in its own words, or without them what is counted of it. */
export interface Shows {
  show?: string;
  version: number;
  round?: number;
  last?: number;
  mean?: number;
  best?: number;
  score?: number;
}

/** A number as short as it can be told. */
export const plain = (value: number): string => numeral(Number(value.toFixed(2)));

const TITLES: Record<string, (step: PolicyStep, version: number) => string> = {
  asked: () => t("policy.asked"),
  began: () => t("policy.acts"),
  changed: (_, version) => t("policy.changed", { version }),
  better: ({ means }, version) => (means ? t("policy.better_by", { version, was: plain(means[0]), now: plain(means[1]) }) : t("policy.better", { version })),
  back: ({ was, means }, version) => (was != null && means && means[0] < means[1] ? t("policy.worse", { was, version }) : t("policy.back", { version })),
  said: () => t("policy.said"),
  held: () => t("policy.held"),
  resumed: () => t("policy.resumed"),
  ended: () => t("policy.ended"),
};

export const policyWords = (step: PolicyStep): { title: string; detail: string } => {
  const { event, revision, version, detail, score } = step;
  const parts = [event === "began" && t("policy.looks_on"), visible(detail), score != null && t("policy.score", { score: plain(score) })];
  return { title: TITLES[event]?.(step, version ?? revision) ?? t("policy.any"), detail: dotted(...parts) };
};

/** The one line of how a policy stands. Its own words are all of it but for the version; without them
 * what is known is said, and nothing of what is not. */
export const standsLine = ({ show, version, round, last, mean, best, score }: Shows): string => {
  const counted = [
    round !== undefined && t("policy.round", { number: round }),
    last !== undefined && t("policy.last", { score: plain(last) }),
    mean !== undefined && t("policy.average", { score: plain(mean) }),
    round === undefined && score !== undefined && t("policy.score", { score: plain(score) }),
    best !== undefined && best !== score && t("policy.best", { score: plain(best) }),
  ].filter(Boolean);
  return dotted(...(show ? [visible(show)] : counted.length ? counted : [t("policy.acts")]), t("policy.version", { version }));
};

/** How well a kept one does, in a few words: on average, or the best it did; nothing without either. */
export const didWell = ({ mean, score }: Told): string | null => (mean !== null ? t("policy.on_average", { score: plain(mean) }) : score !== null ? t("policy.best", { score: plain(score) }) : null);

/** A policy by its name and the id it keeps, "Snake #a3f2": two may have one name. */
export const called = ({ title, id }: Told): string => `${visible(title)} #${id}`;

/** What the user is asked about one that is over: how it stood in its own words, and how well it did
 * where that is known, beside the one it would replace. */
export const keepWords = (policy: Told, before?: Told | null): { how: string; asks: string } => {
  const title = called(policy);
  const how = policy.did ? t("meta.named", { name: title, value: visible(policy.did) }) : title;
  if (before) {
    if (before.mean !== null && policy.mean !== null) return { how, asks: t("policy.replace_average", { was: plain(before.mean), now: plain(policy.mean) }) };
    if (before.score !== null && policy.score !== null) return { how, asks: t("policy.replace_best", { was: plain(before.score), now: plain(policy.score) }) };
    return { how, asks: t(policy.score !== null ? "policy.replace_better" : "policy.replace_changed") };
  }
  if (policy.mean !== null) return { how, asks: t("policy.keep_average", { score: plain(policy.mean) }) };
  return { how, asks: policy.did || policy.score === null ? t("policy.keep") : t("policy.keep_best", { score: plain(policy.score) }) };
};

const DAY_MS = 24 * 60 * 60 * 1000;

/** "used yesterday", from the day the file says; the day itself when that is long ago. */
export const usedWords = (day: string, now: Date): string => {
  const [year, month, date] = day.split("-").map(Number);
  const ago = Math.round((new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime() - new Date(year, month - 1, date).getTime()) / DAY_MS);
  return ago <= 0 ? t("policy.used_today") : ago === 1 ? t("policy.used_yesterday") : ago < 31 ? t("policy.used_ago", { count: ago }) : t("policy.used_on", { day });
};
