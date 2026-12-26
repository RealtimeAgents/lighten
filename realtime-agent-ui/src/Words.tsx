// The words in React: a sentence with a link, a code or a sign inside, and drawing a page again
// when its language changes.
import React from "react";
import { Trans, useTranslation } from "react-i18next";
import { here, i18n, language, type Key, type Values } from "./i18n";

/** The words of a key whose tags are parts of the page: `<code>…</code>` is `parts.code` around what is in it. */
export const Words: React.FC<{ of: Key; values?: Values; parts: Record<string, React.ReactElement> }> = ({ of, values, parts }) => (
  <Trans i18n={i18n} i18nKey={of as string} context={here} values={values} components={parts} />
);

/** The language now. A component that calls this, and all that is drawn in it, is drawn again when it changes. */
export const useLanguage = (): string => {
  useTranslation(undefined, { i18n });
  return language();
};
