// Which models can be used (`models.catalogue`): those the sources there are give, by source, each
// with what it can do here, how quick and how dear it is in words, and a switch: only those that
// are on stand in the menus of the Team page.
import React, { useState } from "react";
import { bridge } from "../host";
import { dollars, dotted, t } from "../i18n";
import { Switch, Tag } from "../ui";
import type { Source } from "./Sources";
import { fieldClass, Link, SettingRow, SettingsGroup, words } from "./ui";

/** What a model does here: works on the screen, writes programs, talks with the user. */
export type Can = "screen" | "code" | "live";
/** How it is described wherever it can be picked. */
export interface Described {
  can: Can[];
  speed: "fast" | "medium" | "slow" | null;
  /** `running`: it costs for as long as it is open; null for a plan, or for nothing. */
  cost: "low" | "medium" | "high" | "running" | null;
}
export interface Offer extends Described {
  source: string;
  /** The source's name for it. */
  model: string;
  title: string;
  company: string | null;
  /** Dollars for a million tokens. */
  prices: { input: number; output: number } | null;
  note: string | null;
  /** What it is recommended for, in a few words, where that is said. */
  best_for: string | null;
  recommended: boolean;
  on: boolean;
}

/** "computer use · code · fast · low cost". */
export const describe = ({ can, speed, cost }: Described): string =>
  dotted(...can.map((one) => t(`catalogue.${one}`)), speed && t(`catalogue.${speed}`), cost && t(`catalogue.cost_${cost}`));

const priceWords = (price: number) => dollars(price, 0, price < 1 ? 3 : 2);

const OfferRow: React.FC<{ offer: Offer; /** The one of its source to begin with. */ first: boolean; reload: () => Promise<void> }> = ({ offer, first, reload }) => {
  const [problem, setProblem] = useState<string | null>(null);
  const id = `offer-${offer.source}-${offer.model}`;
  const { prices, note } = offer;
  const show = (on: boolean) =>
    bridge
      .call("models.show", { source: offer.source, model: offer.model, on })
      .then(reload)
      .then(() => setProblem(null), (e) => setProblem(words(e)));
  return (
    <SettingRow
      id={id}
      title={
        <span title={prices ? t("catalogue.prices", { input: priceWords(prices.input), output: priceWords(prices.output) }) : undefined} className={offer.on ? "" : "text-ink-2"}>
          {offer.title}
          {(offer.best_for || first) && <Tag className="ms-2">{offer.best_for ?? t("common.recommended")}</Tag>}
        </span>
      }
      line={note ?? describe(offer)}
      problem={problem}
    >
      <Switch checked={offer.on} onChange={show} ariaLabelledBy={`${id}-title`} />
    </SettingRow>
  );
};

/** So many of a source are shown at first, beside those that are on. */
const FIRST = 3;

export const Catalogue: React.FC<{ sources: Source[]; offers: Offer[]; reload: () => Promise<void> }> = ({ sources, offers, reload }) => {
  const [query, setQuery] = useState("");
  const [open, setOpen] = useState<string[]>([]);
  // What was on as the page opened stays in sight when it is switched off.
  const [first] = useState(() => new Set(offers.filter((one) => one.on).map((one) => `${one.source} ${one.model}`)));
  const wanted = query.trim().toLowerCase().split(/\s+/).filter(Boolean);
  const found = offers.filter((one) => {
    const said = `${one.title} ${one.company ?? ""} ${one.model}`.toLowerCase();
    return wanted.every((word) => said.includes(word));
  });
  return (
    <SettingsGroup id="catalogue" title={t("catalogue.title")} line={t("catalogue.line")}>
      {offers.length > 0 && (
        <div className="px-4 py-[10px]">
          <input type="search" value={query} onChange={(e) => setQuery(e.target.value)} placeholder={t("catalogue.search")} aria-label={t("catalogue.search")} spellCheck={false} className={`${fieldClass} w-full font-normal`} />
        </div>
      )}
      {!offers.length && <SettingRow id="catalogue-none" title={t("catalogue.none")} />}
      {offers.length > 0 && !found.length && <SettingRow id="catalogue-none" title={t("catalogue.not_found", { query })} />}
      {sources.map((source) => {
        const its = found.filter((one) => one.source === source.id);
        if (!its.length) return null;
        const begin = offers.find((one) => one.source === source.id && one.recommended);
        const all = wanted.length > 0 || open.includes(source.id);
        const shown = all ? its : its.filter((one, at) => at < FIRST || one.on || first.has(`${one.source} ${one.model}`));
        return (
          <div key={source.id} role="group" aria-label={source.title} data-source={source.id}>
            <h3 className="m-0 bg-wash px-4 py-[5px] text-small font-semibold text-ink-2">{source.title}</h3>
            <div className="divide-y divide-line border-t border-line">
              {shown.map((offer) => (
                <OfferRow key={offer.model} offer={offer} first={offer === begin} reload={reload} />
              ))}
              {shown.length < its.length && (
                <div className="px-4 py-[9px]">
                  <Link onClick={() => setOpen([...open, source.id])} className="text-small">
                    {t("catalogue.more", { count: its.length - shown.length })}
                  </Link>
                </div>
              )}
            </div>
          </div>
        );
      })}
    </SettingsGroup>
  );
};
