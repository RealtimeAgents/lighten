// The list of languages the app can speak, each by its own name for itself, for General: the system's first,
// which is null.
import React from "react";
import { LANGUAGES, t } from "./i18n";

export const LanguageSelect: React.FC<{ value: string | null; onChange: (language: string | null) => void; className: string }> = ({ value, onChange, className }) => (
  <select value={value ?? ""} onChange={(e) => onChange(e.target.value || null)} aria-label={t("general.language")} data-testid="language" className={className}>
    <option value="">{t("general.language_system")}</option>
    {LANGUAGES.map(({ code, name }) => (
      <option key={code} value={code} lang={code}>
        {name}
      </option>
    ))}
  </select>
);
