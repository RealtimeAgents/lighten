// The languages the user speaks, to pick from: the whole table, with those that are picked on top and a
// search. For Chinese, which characters it is to be written in.
import React, { useEffect, useRef, useState } from "react";
import { t } from "../i18n";
import { arrows, chip } from "../ui";
import { isChinese, LANGUAGES, languageName, listedAs, nativeName, TRADITIONAL } from "./languages";

type Picking = { picked: string[]; onPick: (languages: string[]) => void };

/** Which characters Chinese is written in, for whoever speaks it; nothing for anybody else. */
export const ChineseCharacters: React.FC<Picking> = ({ picked, onPick }) => {
  const chosen = picked.find(isChinese);
  if (!chosen) return null;
  return (
    <div role="radiogroup" aria-label={t("voice.write_chinese")} onKeyDown={arrows(true)} className="flex flex-none items-center gap-[8px] text-small">
      <span className="me-[4px]">{t("voice.write_chinese")}</span>
      {(["zh", TRADITIONAL] as const).map((code) => (
        <button
          key={code}
          type="button"
          role="radio"
          aria-checked={code === chosen}
          onClick={() => onPick(picked.map((one) => (isChinese(one) ? code : one)))}
          className={chip(code === chosen)}
        >
          {t(code === "zh" ? "voice.simplified" : "voice.traditional")}
        </button>
      ))}
    </div>
  );
};

export const Languages: React.FC<Picking> = ({ picked, onPick }) => {
  const [query, setQuery] = useState("");
  const input = useRef<HTMLInputElement>(null);
  useEffect(() => input.current?.focus({ preventScroll: true }), []);
  const q = query.trim().toLowerCase();
  const offered = LANGUAGES.filter((code) => !q || languageName(code).toLowerCase().includes(q) || nativeName(code).toLowerCase().includes(q) || code === q);
  const isPicked = (code: string) => picked.some((one) => listedAs(one) === code);
  const toggle = (code: string) => onPick(isPicked(code) ? picked.filter((one) => listedAs(one) !== code) : [...picked, code]);
  return (
    <div className="flex min-h-0 w-full flex-1 flex-col overflow-hidden rounded-panel border-[1.5px] border-line-strong bg-background">
      <div className="flex flex-none flex-wrap items-center gap-[6px] border-b border-line px-[14px] py-[8px]">
        {picked.map((code) => (
          <button
            key={code}
            type="button"
            aria-label={t("common.remove_it", { name: nativeName(listedAs(code)) })}
            onClick={() => toggle(listedAs(code))}
            className="inline-flex cursor-pointer items-center gap-[7px] rounded-full bg-wash py-[2px] ps-[11px] pe-[9px] text-small font-semibold hover:bg-line"
          >
            {nativeName(listedAs(code))}
            <span aria-hidden="true" className="text-ink-2">
              ×
            </span>
          </button>
        ))}
        <input
          ref={input}
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          placeholder={t("setup.search")}
          aria-label={t("setup.search")}
          className="min-w-[120px] flex-1 bg-transparent py-[2px] ps-[4px] text-body outline-none placeholder:text-ink-2"
        />
      </div>
      <div
        role="group"
        aria-label={t("setup.languages")}
        className="grid min-h-0 flex-1 grid-cols-3 content-start gap-[2px] overflow-y-auto p-[6px] pb-[14px] text-start [mask-image:linear-gradient(to_bottom,black_calc(100%-40px),transparent_calc(100%-6px))]"
      >
        {offered.map((code) => {
          const on = isPicked(code);
          return (
            <button
              key={code}
              type="button"
              role="checkbox"
              aria-checked={on}
              onClick={() => toggle(code)}
              className={`flex min-w-0 cursor-pointer items-center gap-[9px] rounded-control px-[10px] py-[6px] text-small hover:bg-wash ${on ? "font-semibold text-text" : "text-ink-2"}`}
            >
              <span
                aria-hidden="true"
                className={`grid size-[16px] shrink-0 place-items-center rounded-[5px] border-[1.5px] text-white ${on ? "border-background-ui bg-background-ui" : "border-line-strong"}`}
              >
                {on && (
                  <svg width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="3">
                    <path d="M5 12.5l4.5 4.5L19 7.5" />
                  </svg>
                )}
              </span>
              <span className="truncate">{nativeName(code)}</span>
              {nativeName(code) !== languageName(code) && <span className="truncate font-normal text-ink-2">{languageName(code)}</span>}
            </button>
          );
        })}
        {!offered.length && <p className="col-span-3 m-0 p-[24px] text-center text-small text-ink-2">{t("setup.no_match", { query })}</p>}
      </div>
    </div>
  );
};
