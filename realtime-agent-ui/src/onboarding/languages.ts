import { language } from "../i18n";
import codes from "./languages.json";

// The languages one speaks, by code: as the setup and Settings offer them, and as `voice.languages`
// has them. Names come from the system (`Intl.DisplayNames`), in the language the page speaks and in the
// language itself.
export const LANGUAGES: string[] = codes;

/** Chinese that is to be written in traditional characters; "zh" is in simplified ones. */
export const TRADITIONAL = "zh-Hant";
export const isChinese = (code: string): boolean => listedAs(code) === "zh";

/** What the list has for `code`: Chinese is in it once. */
export const listedAs = (code: string): string => (code === TRADITIONAL ? "zh" : code);

/** The language of a system's tag: "zh-Hans-CN" is "zh", "zh-TW" is "zh-Hant", "en-GB" is "en". */
export const spokenBy = (tag: string): string => {
  const { language, script } = new Intl.Locale(tag.replace(/_/g, "-")).maximize();
  return language === "zh" && script === "Hant" ? TRADITIONAL : language;
};

/** "Chinese". */
export const languageName = (code: string): string => new Intl.DisplayNames([language()], { type: "language" }).of(code) ?? code;

/** "中文", capitalized where the script has capitals; its name on the page where the system has none. */
export const nativeName = (code: string): string => {
  if (!Intl.DisplayNames.supportedLocalesOf(code).length) return languageName(code);
  const own = new Intl.DisplayNames([code], { type: "language" }).of(code) ?? code;
  return own.charAt(0).toLocaleUpperCase(code) + own.slice(1);
};
