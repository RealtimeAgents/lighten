// The words of the pages. Each language is one file in locales/, by its tag (docs/code/bridge.md, "The
// words"): a language is there once its file is. i18next picks the plural form and puts the values in. Which
// language is spoken the app says (language.ts); until then it is English.
import { createInstance, type FormatterModule } from "i18next";
import type en from "./locales/en.json";
import { system } from "./system";

const files = import.meta.glob<typeof en>(["./locales/*.json", "!./locales/notes.json"], { eager: true, import: "default" });
const words = Object.entries(files).map(([path, translation]) => ({ code: path.slice("./locales/".length, -".json".length), translation }));

/** The languages there are words for, each by its tag and its own name for itself. */
export const LANGUAGES = words.map(({ code, translation }) => ({ code, name: translation.meta.name }));

/** A number as the page's language writes it: 1.5 is "1,5" in German. `digits`: always so many after
 * the point; else as many as it has, three at most. */
export const numeral = (value: number, digits?: number): string =>
  written(value, digits === undefined ? {} : { minimumFractionDigits: digits, maximumFractionDigits: digits });

const written = (value: number, how: Intl.NumberFormatOptions): string =>
  // A thousand stands as it is ("1000 rounds"), ten thousand is set apart.
  new Intl.NumberFormat(language(), { useGrouping: "min2" as unknown as boolean, ...how }).format(value);

/** An amount in US dollars: "$0.13", in German "0,13 $". `most`: so many digits when it has them. */
export const dollars = (usd: number, digits = 2, most = digits): string =>
  written(usd, { style: "currency", currency: "USD", currencyDisplay: t("meta.dollar") as "symbol" | "narrowSymbol", minimumFractionDigits: digits, maximumFractionDigits: most });

/** So many megabytes or gigabytes: "530 MB", "2.4 GB", in French "2,4 Go". */
export const bytes = (value: number, unit: "megabyte" | "gigabyte", digits = 0, most = digits): string =>
  written(value, { style: "unit", unit, minimumFractionDigits: digits, maximumFractionDigits: most });

/** The size of what is downloaded: "2.3 GB", "530 MB". */
export const size = (mb: number): string => (mb >= 1000 ? bytes(mb / 1000, "gigabyte", 1) : bytes(mb, "megabyte"));

export const i18n = createInstance();
// A number that is put into a text goes the same way.
const format = (value: unknown) => (typeof value === "number" ? numeral(value) : value);
i18n.use({ type: "formatter", init: () => {}, add: () => {}, addCached: () => {}, format } as FormatterModule);
void i18n.init({
  resources: Object.fromEntries(words.map(({ code, translation }) => [code, { translation }])),
  lng: "en",
  fallbackLng: "en",
  load: "currentOnly",
  // Between two sentences some languages have nothing.
  returnEmptyString: true,
  // What is put in goes to the page as text, never as HTML.
  interpolation: { escapeValue: false, alwaysFormat: true },
});

/** The language the page speaks now, one there are words for. */
export const language = (): string => i18n.resolvedLanguage!;

/** What the models are told, they are told in this language, whatever the pages speak. */
export const MODELS_LANGUAGE = "en";

type Leaves<T> = { [K in keyof T & string]: T[K] extends string ? K : `${K}.${Leaves<T[K]>}` }[keyof T & string];
/** A key as the code writes it: without what i18next adds for a plural or for a system. */
type Bare<K extends string> = K extends `${infer B}_one` | `${infer B}_other` | `${infer B}_windows` | `${infer B}_linux` ? Bare<B> : K;
export type Key = Bare<Leaves<typeof en>>;
export type Values = Record<string, string | number>;

/** Where another system has another word than the Mac, the files have one of its own, `<key>_windows` and
 * `<key>_linux`. */
export const here = system.words;

/** The words of `key`, with `values` put in; `count` also picks the plural form. */
export const t = (key: Key, values?: Values): string => i18n.t(key, { context: here, ...values });

/** The word for a code the app sends, when `group` has one. */
export const wordFor = (group: keyof typeof en, code: string): string | undefined => {
  const key = `${group}.${code}`;
  return i18n.exists(key) ? t(key as Key) : undefined;
};

/** Sentences one after the other, as this language sets them. */
export const sentences = (...all: (string | false | null | undefined)[]): string => all.filter(Boolean).join(t("meta.gap"));

/** Short facts in one line, "Pro plan · 6 models"; a sentence among them loses its full stop. */
export const dotted = (...all: (string | false | null | undefined)[]): string => {
  const said = all.filter((one): one is string => !!one);
  return said.length > 1 ? said.map((one) => one.replace(/(?<!\.)[.。]$/, "")).join(" · ") : (said[0] ?? "");
};

/** Between Chinese and Latin letters or signs stands a space. */
export const spaced = (text: string): string =>
  text.replace(/(?<=\p{Script=Han})(?=[\p{Script=Latin}\d⌃⌥⇧⌘])|(?<=[\p{Script=Latin}\d⌃⌥⇧⌘])(?=\p{Script=Han})/gu, " ");

/** "A, B and C", or with "or". */
export const listed = (items: string[], type: "conjunction" | "disjunction" = "conjunction"): string =>
  spaced(new Intl.ListFormat(t("meta.lists"), { type }).format(items));
