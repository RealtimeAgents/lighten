// The app's mark on top, then one item a page, the open one filled.
import React from "react";
import { Mark } from "../Mark";
import { t } from "../i18n";
import { Search } from "./Search";
import type { Page } from "./state";

const icon = (d: string, more?: React.ReactNode) => (
  <svg width="19" height="19" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true" className="shrink-0">
    <path d={d} />
    {more}
  </svg>
);
const dots = [
  [13.5, 6.5],
  [17.5, 10.5],
  [8.5, 7.5],
  [6.5, 12.5],
].map(([x, y]) => <circle key={x} cx={x} cy={y} r="0.6" fill="currentColor" />);

const SECTIONS: { page: Page; icon: React.ReactNode }[] = [
  { page: "general", icon: icon("M21 4h-7M10 4H3M21 12h-9M8 12H3M21 20h-5M12 20H3M14 2v4M8 10v4M16 18v4") },
  { page: "team", icon: icon("M16 21v-2a4 4 0 0 0-4-4H6a4 4 0 0 0-4 4v2M9 11a4 4 0 1 0 0-8 4 4 0 0 0 0 8zM22 21v-2a4 4 0 0 0-3-3.87M16 3.13a4 4 0 0 1 0 7.75") },
  { page: "models", icon: icon("M6 4h12a2 2 0 0 1 2 2v12a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2zM9 9h6v6H9zM15 2v2M15 20v2M2 15h2M2 9h2M20 15h2M20 9h2M9 2v2M9 20v2") },
  { page: "policies", icon: icon("M4 14a1 1 0 0 1-.78-1.63l9.9-10.2a.5.5 0 0 1 .86.46l-1.92 6.02A1 1 0 0 0 13 10h7a1 1 0 0 1 .78 1.63l-9.9 10.2a.5.5 0 0 1-.86-.46l1.92-6.02A1 1 0 0 0 11 14z") },
  { page: "memory", icon: icon("M19 21l-7-4-7 4V5a2 2 0 0 1 2-2h10a2 2 0 0 1 2 2z") },
  { page: "voice", icon: icon("M12 2a3 3 0 0 0-3 3v7a3 3 0 0 0 6 0V5a3 3 0 0 0-3-3zM19 10v2a7 7 0 0 1-14 0v-2M12 19v3") },
  { page: "safety", icon: icon("M20 13c0 5-3.5 7.5-7.66 8.95a1 1 0 0 1-.67-.01C7.5 20.5 4 18 4 13V6a1 1 0 0 1 1-1c2 0 4.5-1.2 6.24-2.72a1.17 1.17 0 0 1 1.52 0C14.51 3.81 17 5 19 5a1 1 0 0 1 1 1zM9 12l2 2 4-4") },
  { page: "appearance", icon: icon("M12 2C6.5 2 2 6.5 2 12s4.5 10 10 10c.926 0 1.648-.746 1.648-1.688 0-.437-.18-.835-.437-1.125-.29-.289-.438-.652-.438-1.125a1.64 1.64 0 0 1 1.668-1.668h1.996c3.051 0 5.555-2.503 5.555-5.554C21.965 6.012 17.461 2 12 2z", dots) },
  { page: "history", icon: icon("M3 12a9 9 0 1 0 9-9 9.75 9.75 0 0 0-6.74 2.74L3 8M3 3v5h5M12 7v5l4 2") },
  { page: "storage", icon: icon("M22 12H2M5.45 5.11 2 12v6a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-6l-3.45-6.89A2 2 0 0 0 16.76 4H7.24a2 2 0 0 0-1.79 1.11zM6 16h.01M10 16h.01") },
  { page: "advanced", icon: icon("M14.7 6.3a1 1 0 0 0 0 1.4l1.6 1.6a1 1 0 0 0 1.4 0l3.77-3.77a6 6 0 0 1-7.94 7.94l-6.91 6.91a2.12 2.12 0 0 1-3-3l6.91-6.91a6 6 0 0 1 7.94-7.94l-3.76 3.76z") },
  { page: "debug", icon: icon("M8 2l1.88 1.88M14.12 3.88 16 2M9 7.13v-1a3 3 0 1 1 6 0v1M12 20a6 6 0 0 1-6-6v-3a4 4 0 0 1 4-4h4a4 4 0 0 1 4 4v3a6 6 0 0 1-6 6zM12 20v-9M6.53 9C4.6 8.8 3 7.1 3 5M6 13H2M3 21c0-2.1 1.7-3.9 3.8-4M20.97 5c0 2.1-1.6 3.8-3.5 4M22 13h-4M17.2 17c2.1.1 3.8 1.9 3.8 4") },
];

export const Sidebar: React.FC<{ page: Page; onPage: (page: Page) => void }> = ({ page, onPage }) => (
  <div className="flex h-full w-[calc(192px*var(--letters,1))] shrink-0 flex-col items-center border-e border-line px-2">
    <div className="mx-2 my-3 flex shrink-0 items-center gap-[10px]">
      <Mark size={36} />
      <span className="font-display text-[22px] font-extrabold leading-none tracking-tight">Lighten</span>
    </div>
    <Search>
      <nav aria-label={t("titles.nav")} className="flex min-h-0 w-full flex-col items-center gap-[2px] overflow-y-auto pb-2">
        {SECTIONS.map((section) => {
          const active = section.page === page;
          return (
            <button
              key={section.page}
              type="button"
              data-page={section.page}
              aria-labelledby={`page-${section.page}`}
              aria-describedby={`page-${section.page}-has`}
              aria-current={active ? "page" : undefined}
              onClick={() => onPage(section.page)}
              className={`flex w-full shrink-0 cursor-pointer items-center gap-2 rounded-lg px-[10px] py-[4px] text-start transition-colors ${
                active ? "bg-pick" : "hover:bg-line"
              }`}
            >
              {section.icon}
              <span className="min-w-0 flex-1">
                <span id={`page-${section.page}`} className={`block truncate text-body leading-[1.27] ${active ? "font-semibold" : ""}`}>
                  {t(`pages.${section.page}`)}
                </span>
                <span id={`page-${section.page}-has`} className="block text-label leading-[1.25] text-ink-2">
                  {t(`page_has.${section.page}`)}
                </span>
              </span>
            </button>
          );
        })}
      </nav>
    </Search>
  </div>
);
