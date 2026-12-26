// The search over all settings, above the names of the pages: what a row is called, its heading and
// page, and the other words people have for it (`search_words`) are looked through, in the language the
// page speaks, and a click goes to the row, which lights up for a moment. The rows are listed here by the names they have on their
// pages (`data-setting`); those of the team in use, and the accounts and keys there can be, come from
// the app, as those pages have them.
import React, { useEffect, useState } from "react";
import { bridge } from "../host";
import { dotted, t, wordFor, type Key } from "../i18n";
import { system } from "../system";
import { useSettingsApp } from "./app";
import type { Source } from "./Sources";
import type { Page, SettingsStore } from "./state";
import { holds, optionsOf, picked, sectionsOf, type ParamValue, type Teams } from "./team";

/** A row: its name on the page, what it is called, and the heading it stands under. */
type Row = [id: string, title: Key, group?: Key];

const ROWS: Record<Page, Row[]> = {
  general: [
    ["language", "general.language"],
    ["login", "general.login"],
    ["hotkey-start", "hotkeys.start", "general.hotkeys"],
    ["hotkey-talk", "hotkeys.talk", "general.hotkeys"],
    ["talk_mode", "talk_mode.title", "general.hotkeys"],
    ["hotkey-stop", "hotkeys.stop", "general.hotkeys"],
    ["hotkey-card", "hotkeys.card", "general.hotkeys"],
    ["display", "general.screen", "general.working"],
    ["max_image", "picture.size", "general.working"],
    ["act_in_background", "general.background", "general.working"],
    ["borrow_pointer", "general.mouse", "general.working"],
    ["browser", "browser.does", "general.working"],
    ["phone", "phones.app"],
    ...system.asks.map((name): Row => [name, `permissions.${name}`, "general.permissions"]),
    ["setup", "general.setup"],
    ["version", "general.version", "general.about"],
    ["look_for_updates", "update.by_itself", "general.about"],
  ],
  team: [
    ["team-pick", "team.which"],
  ],
  models: [
    ["sources", "sources.title"],
    ["catalogue", "catalogue.title"],
    ["add-model", "server.title", "sources.title"],
    ["cli-assistants", "cli_agents.title"],
  ],
  policies: [
    ["policy-on", "policies.may_write"],
    ["kept-policies", "policies.kept"],
    ["kept-tools", "policies.tools"],
    ["policies_ask_to_write", "policies.ask_to_write"],
    ["policies_ask_to_keep", "policies.ask_to_keep"],
  ],
  memory: [
    ["memory", "memory.use", "memory.how"],
    ["memory_ask", "memory.ask", "memory.how"],
    ["memories", "memory.kept"],
    ["memory-file", "memory.where", "memory.how"],
  ],
  voice: [
    ["languages", "voice.languages"],
    ["recogniser", "voice.recogniser"],
    ["microphone", "permissions.microphone"],
  ],
  safety: [
    ["stop", "safety.stop"],
    ["risky", "safety.risky", "safety.ask"],
    ["ask_quit_close", "safety.ask_quit_close", "safety.ask"],
    ["ask_terminal", "safety.ask_terminal", "safety.ask"],
    ["ask_finder_delete", "safety.ask_finder_delete", "safety.ask"],
    ["ask_change_words", "safety.ask_change_words", "safety.ask"],
    ["cli_agents_ask", "safety.cli_agents_ask", "safety.ask"],
    ["confirm_timeout_s", "safety.time", "safety.wait"],
    ["excluded_apps", "safety.apps"],
    ["leaves", "leaves.title"],
    ["budget_usd", "safety.budget", "safety.money"],
    ["persistent_pause_s", "safety.pause", "safety.wait"],
  ],
  appearance: [
    ["text_size", "appearance.text"],
    ["avatar_shown", "appearance.shown", "appearance.avatar"],
    ["avatar_size", "appearance.size", "appearance.avatar"],
    ["avatar_model", "appearance.model", "appearance.avatar"],
    ["bubbles", "appearance.bubbles", "appearance.avatar"],
    ["card_idle", "appearance.idle", "appearance.panel"],
    ["card_expanded", "appearance.steps", "appearance.panel"],
    ["cursor", "appearance.cursor"],
  ],
  history: [],
  storage: [
    ["speech-models", "storage.models"],
    ["records_keep_days", "storage.days", "storage.records"],
    ["records_max_mb", "storage.most", "storage.records"],
    ["save_frames", "storage.frames", "storage.records"],
    ["records", "storage.folder", "storage.records"],
    ["records_clear", "storage.clear", "storage.records"],
  ],
  advanced: [
    ["mcp", "advanced.mcp", "advanced.others"],
    ["command", "advanced.command", "advanced.others"],
    ["terminal_answers", "advanced.answers", "advanced.others"],
    ["config", "advanced.config", "advanced.files"],
    ["carry", "carry.title", "advanced.files"],
    ["keys", "advanced.keys", "advanced.files"],
  ],
  debug: [["card_time", "debug.time"]],
};
/** The rows that need what is not on every system. */
const NEEDS = { avatar: ["avatar_shown", "avatar_size", "bubbles"], figures: ["avatar_model"], mcp: ["mcp", "command", "terminal_answers"], mac: ["phone"] };

interface Found {
  page: Page;
  id: string;
  title: string;
  group?: string;
  /** Looked through and not shown. */
  more?: string;
}

/** The rows of the team in use that are there now, those that are folded away too. */
const teamRows = ({ team: name, entries, models }: Teams): Found[] => {
  const team = entries.find((one) => one.name === name);
  if (!team) return [];
  return sectionsOf(team).flatMap((section) => {
    if (section.block === "live" && !system.has.live) return [];
    const at = (id: string, title: string, more: string) => ({ page: "team" as const, id: `team-${id}`, title, group: section.title, more });
    const rows = section.rows.filter((row) => holds(row.when, team.values)).flatMap((row) => {
      // How the model that is chosen there is used has rows of its own; those of a list are under each.
      const chosen = [team.values[row.param.name]].flat().map((value) => models.find((one) => one.name === picked(value as ParamValue).model));
      const options = [...new Map(chosen.flatMap((one) => sectionsOf(optionsOf(one, row.param)).flatMap(({ rows }) => rows)).map((one) => [one.param.name, one])).values()];
      const its = (option: string) => (row.control === "list" ? row.param.name : `${row.param.name}-${option}`);
      return [at(row.param.name, row.param.title, [row.info, row.unit].join(" ")), ...options.map((one) => at(its(one.param.name), one.title, `${row.title} ${one.info ?? ""}`))];
    });
    return section.block === "live" ? [at("live", section.title, t("search_words.team-live")), ...rows] : rows;
  });
};

/** Brings a row into sight, lights it up and opens what is folded under it; a page that was just opened has it a
 * moment later, and what is folded away once its fold is open. */
export const show = (id: string, tries = 40) => {
  const row = document.querySelector<HTMLElement>(`[data-setting="${CSS.escape(id)}"], [id="${CSS.escape(id)}"]`);
  if (!row) {
    const shut = [...document.querySelectorAll<HTMLElement>("[data-holds][aria-expanded=false]")];
    shut.find((fold) => fold.dataset.holds!.split("\n").some((its) => id === its || id.startsWith(`${its}-`)))?.click();
    return void (tries > 0 && setTimeout(() => show(id, tries - 1), 50));
  }
  row.scrollIntoView({ block: "center" });
  row.querySelector<HTMLElement>(`[aria-controls="${CSS.escape(id)}-more"][aria-expanded="false"]`)?.click();
  row.animate([{ backgroundColor: "var(--color-pick)" }, { backgroundColor: "transparent" }], { duration: 1600, easing: "ease-out" });
};

/** Opens a page at one of its rows. */
export const goTo = (store: SettingsStore, page: Page, id: string) => {
  store.getState().go(page);
  show(id);
};

/** The field, and under it either what was found or the names of the pages (`children`). */
export const Search: React.FC<{ children: React.ReactNode }> = ({ children }) => {
  const { info, settings, store } = useSettingsApp();
  const [query, setQuery] = useState("");
  const [at, setAt] = useState(0);
  const [sent, setSent] = useState<Found[]>([]);
  const wanted = query.trim().toLowerCase().split(/\s+/).filter(Boolean);
  const looking = wanted.length > 0;
  useEffect(() => {
    if (!looking) return;
    Promise.all([bridge.call<Teams>("team.get"), bridge.call<{ sources: Source[] }>("models.sources")]).then(
      ([teams, { sources }]) => setSent([...teamRows(teams), ...sources.map(({ id, title }) => ({ page: "models" as const, id: `source-${id}`, title, group: t("sources.title") }))]),
      () => setSent([]),
    );
  }, [looking]);

  const absent = [...(system.has.avatar ? [] : NEEDS.avatar), ...(system.has.figures ? [] : NEEDS.figures), ...(system.has.mcp ? [] : NEEDS.mcp), ...(info.platform === "macos" ? [] : NEEDS.mac), ...("browser" in settings.values ? [] : ["browser"]), ...(settings.displays.length > 1 ? [] : ["display"])];
  const rows: Found[] = (Object.keys(ROWS) as Page[]).flatMap((page) => [
    ...ROWS[page].filter(([id]) => !absent.includes(id)).map(([id, title, group]) => ({ page, id, title: t(title), group: group && t(group) })),
    ...sent.filter((row) => row.page === page),
  ]);
  const found = looking
    ? rows.filter((row) => {
        const said = [row.title, row.group, t(`pages.${row.page}`), row.more ?? wordFor("search_words", row.id)].join(" ").toLowerCase();
        return wanted.every((word) => said.includes(word));
      })
    : [];
  const open = ({ page, id }: Found) => {
    setQuery("");
    goTo(store, page, id);
  };
  const keys = (e: React.KeyboardEvent) => {
    if (e.key === "ArrowDown") setAt(Math.min(at + 1, found.length - 1));
    else if (e.key === "ArrowUp") setAt(Math.max(at - 1, 0));
    else if (e.key === "Enter" && found[at]) open(found[at]);
    else if (e.key === "Escape" && looking) setQuery("");
    else return;
    e.preventDefault();
    e.stopPropagation();
  };
  return (
    <>
      <input
        type="search"
        value={query}
        onChange={(e) => {
          setQuery(e.target.value);
          setAt(0);
        }}
        onKeyDown={keys}
        placeholder={t("search.field")}
        aria-label={t("search.field")}
        aria-controls="search-found"
        aria-activedescendant={found[at] && `search-found-${at}`}
        spellCheck={false}
        className="mb-1 h-[30px] w-full shrink-0 rounded-md border border-line-strong bg-box px-2 text-small text-text outline-none placeholder:text-ink-3 focus:border-background-ui"
      />
      {!looking ? (
        children
      ) : found.length ? (
        <div id="search-found" role="listbox" aria-label={t("search.found")} className="flex min-h-0 w-full flex-1 flex-col gap-[2px] overflow-y-auto pb-2">
          {found.map((one, i) => (
            <button
              key={`${one.page} ${one.id} ${one.title}`}
              id={`search-found-${i}`}
              type="button"
              role="option"
              aria-selected={i === at}
              onClick={() => open(one)}
              onPointerMove={() => i !== at && setAt(i)}
              className={`w-full shrink-0 cursor-pointer rounded-md px-2 py-[5px] text-start ${i === at ? "bg-pick" : ""}`}
            >
              <span className="block text-small leading-[17px] wrap-anywhere">{one.title}</span>
              <span className="block text-label leading-[16px] text-ink-2">{dotted(t(`pages.${one.page}`), one.group)}</span>
            </button>
          ))}
        </div>
      ) : (
        <p className="m-0 w-full px-2 py-1 text-small text-ink-2">{t("search.none")}</p>
      )}
    </>
  );
};
