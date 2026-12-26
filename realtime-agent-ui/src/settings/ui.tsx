// The rows of the settings. A row's name says what it does, with one short line under it where that is
// not enough: nothing is behind an (i). The arrow back is there only where something was changed, and
// what few people need is folded under its row.
import React, { useEffect, useId, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { useStore } from "zustand";
import { createStore } from "zustand/vanilla";
import { t } from "../i18n";
import { arrows, DoneMark } from "../ui";
import { typedLimit } from "./state";
import { useEscape } from "./escape";

const DELAY = 380;
const EDGE = 8;
const GAP = 8;

// Once a tooltip has shown, the next one under the pointer shows at once, so running along a row
// of icons reads each without waiting again.
let lastHidden = 0;

const reducedMotion = () => window.matchMedia("(prefers-reduced-motion: reduce)").matches;

/** Shows after a delay on hover, at once on keyboard focus or a press; flips sides when there's no room. */
export const Tooltip: React.FC<{ text: React.ReactNode; children: React.ReactElement<{ "aria-describedby"?: string }> }> = ({ text, children }) => {
  const id = useId();
  const anchorRef = useRef<HTMLSpanElement>(null);
  const tipRef = useRef<HTMLDivElement>(null);
  const timer = useRef<number>(0);
  const [open, setOpen] = useState(false);
  const [place, setPlace] = useState<{ top: number; left: number; arrow: number; below: boolean } | null>(null);

  const show = (now = false) => {
    window.clearTimeout(timer.current);
    if (now || Date.now() - lastHidden < 600) setOpen(true);
    else timer.current = window.setTimeout(() => setOpen(true), DELAY);
  };
  const hide = () => {
    window.clearTimeout(timer.current);
    setOpen((was) => {
      if (was) lastHidden = Date.now();
      return false;
    });
    setPlace(null);
  };

  useEffect(() => () => window.clearTimeout(timer.current), []);

  // Anything scrolling moves the element out from under its tooltip.
  useEffect(() => {
    if (!open) return;
    window.addEventListener("scroll", hide, true);
    return () => window.removeEventListener("scroll", hide, true);
  }, [open]);

  useLayoutEffect(() => {
    const anchor = anchorRef.current;
    const tip = tipRef.current;
    if (!open || !anchor || !tip) return;
    const a = anchor.getBoundingClientRect();
    const w = tip.offsetWidth;
    const h = tip.offsetHeight;
    const below = a.top - GAP - h < EDGE;
    const center = a.left + a.width / 2;
    const left = Math.min(Math.max(center - w / 2, EDGE), window.innerWidth - w - EDGE);
    setPlace({ top: below ? a.bottom + GAP : a.top - GAP - h, left, arrow: Math.min(Math.max(center - left, 12), w - 12), below });
    if (!reducedMotion())
      tip.animate([{ opacity: 0, translate: `0 ${below ? -3 : 3}px` }, { opacity: 1, translate: "0 0" }], {
        duration: 160,
        easing: "cubic-bezier(0.22, 1, 0.36, 1)",
      });
  }, [open]);

  return (
    <span
      ref={anchorRef}
      className="inline-grid"
      onPointerEnter={(e) => e.pointerType === "mouse" && show()}
      onPointerLeave={hide}
      onPointerDown={() => show(true)}
      onFocus={(e) => e.target.matches(":focus-visible") && show(true)}
      onBlur={hide}
      onKeyDown={(e) => {
        if (e.key === "Escape" && open) {
          e.preventDefault();
          hide();
        }
      }}
    >
      {React.cloneElement(children, { "aria-describedby": open ? id : undefined })}
      {open &&
        createPortal(
          <div
            ref={tipRef}
            id={id}
            role="tooltip"
            style={{ top: place?.top ?? -9999, left: place?.left ?? -9999, visibility: place ? "visible" : "hidden" }}
            className="pointer-events-none fixed z-[9999] w-max max-w-[280px] rounded-[9px] bg-plum px-[11px] py-[7px] text-start font-ui text-label leading-[17px] text-background shadow-[0_8px_24px_-10px_rgba(0,0,0,0.45)]"
          >
            <span className="block">{text}</span>
            <span
              aria-hidden="true"
              style={{ left: place?.arrow ?? 0 }}
              className={`absolute size-[8px] -translate-x-1/2 rotate-45 rounded-[1.5px] bg-plum ${place?.below ? "-top-[3.5px]" : "-bottom-[3.5px]"}`}
            />
          </div>,
          document.body,
        )}
    </span>
  );
};

/** Puts the default back: there only while something else is set. */
const saved = createStore<{ id: string; n: number }>()(() => ({ id: "", n: 0 }));
/** The row `id` says for a moment that its change is kept. */
export const saySaved = (id: string) => saved.setState(({ n }) => ({ id, n: n + 1 }));

/** For so long a row says that it is saved, and an arrow that has just come says what it is for. */
const SAID_MS = 2500;
/** True at first where `on`, and for a moment after `again` has changed. */
const useMoment = (on: boolean, again?: unknown, ms = SAID_MS) => {
  const [is, setIs] = useState(on);
  useEffect(() => {
    setIs(on);
    if (!on) return;
    const timer = window.setTimeout(() => setIs(false), ms);
    return () => window.clearTimeout(timer);
  }, [on, again]);
  return is;
};

/** What a row says for a moment after a change, at the end of its name, where nothing stands: that it
 * is kept, and what the arrow that has just come is for. So much of it as there is room for: the arrow
 * says it for itself too. */
export const Said: React.FC<{ id: string; reset: string | false; onReset?: () => void }> = ({ id, reset, onReset }) => {
  const [first] = useState(() => saved.getState().n);
  const n = useStore(saved, (s) => (s.id === id && s.n > first ? s.n : 0));
  const isSaved = useMoment(n > 0, n);
  // Longer, so that it is read after "Saved" where there is room for one of them only.
  const named = useMoment(!!reset, undefined, 2 * SAID_MS) && reset;
  const said = useRef<HTMLSpanElement>(null);
  const [fits, setFits] = useState(true);
  useLayoutEffect(() => {
    if (!said.current) return setFits(true);
    const row = said.current.closest("[data-text-of]")!.getBoundingClientRect();
    if (said.current.getBoundingClientRect().right > row.right) setFits(false);
  }, [isSaved, named]);
  if (!isSaved && !named) return null;
  return (
    <span ref={said} className="absolute start-full top-1/2 ms-[10px] inline-flex -translate-y-1/2 animate-rise items-center gap-[10px] whitespace-nowrap text-small leading-[19px]">
      {isSaved && (
        <span role="status" className="inline-flex items-center gap-[4px] text-moss">
          <DoneMark />
          {t("common.saved")}
        </span>
      )}
      {named && (fits || !isSaved) && (
        <button type="button" tabIndex={-1} aria-hidden="true" onClick={onReset} className="cursor-pointer text-link hover:underline">
          {named}
        </button>
      )}
    </span>
  );
};

export const ResetButton: React.FC<{ of: string; onClick: () => void }> = ({ of, onClick }) => (
  <Tooltip text={t("common.reset")}>
    <button
      type="button"
      aria-label={t("common.reset_it", { name: of })}
      onClick={onClick}
      className="cursor-pointer rounded-md p-[3px] text-ink-3 transition-colors hover:bg-wash hover:text-text"
    >
      <svg width={18} height={18} viewBox="0 0 20 20" fill="none" aria-hidden="true">
        <g stroke="currentColor" strokeLinecap="round" strokeLinejoin="round" strokeWidth="1.5">
          <path d="m13.5 8.5h3v-3" />
          <path d="m13.775 14c-.7863.7419-1.7737 1.2356-2.8389 1.4196-1.06527.1839-2.16109.0498-3.15057-.3855s-1.82875-1.1525-2.41293-2.0621c-.58419-.9095-.88739-1.9711-.87172-3.05197.01567-1.08089.34952-2.13319.95982-3.02543.61031-.89224 1.47001-1.58485 2.4717-1.99129s2.1009-.50868 3.1604-.29396c1.0595.21473 2.0322.7369 2.7965 1.50127l2.6107 2.38938" />
        </g>
      </svg>
    </button>
  </Tooltip>
);

export const headClass = "m-0 font-display text-[calc(21px*var(--letters,1))] font-[650] leading-[1.3]";

/** A page's name; and a sentence under it only where the name does not say all. */
export const PageHead: React.FC<{ title: string; lead?: React.ReactNode }> = ({ title, lead }) => (
  <header>
    <h1 className={headClass}>{title}</h1>
    {lead && <p className="m-0 mt-[2px] text-body leading-[1.45] text-ink-2">{lead}</p>}
  </header>
);

/** A card of rows, with a small heading where the rows do not say all. */
export const SettingsGroup: React.FC<{ /** For the search, which leads here. */ id?: string; title?: string; /** One line under the heading. */ line?: React.ReactNode; children: React.ReactNode }> = ({ id, title, line, children }) => (
  <section id={id} className="flex flex-col gap-[6px] rounded-card">
    {title && <h2 className="m-0 text-small font-semibold leading-[18px] text-ink-2">{title}</h2>}
    {line && <p className="m-0 -mt-[4px] text-small leading-[18px] text-ink-2">{line}</p>}
    <div className="divide-y divide-line overflow-hidden rounded-card border border-line bg-box">{children}</div>
  </section>
);

interface SettingRowProps {
  /** For the tests and the app's checks: `data-setting`. */
  id: string;
  /** What the row does, by itself. */
  title: React.ReactNode;
  /** One short line under it, where the name is not enough. */
  line?: React.ReactNode;
  children?: React.ReactNode;
  /** Puts the default back; left out for a row with no default. */
  onReset?: () => void;
  /** The value is the default already. */
  isDefault?: boolean;
  /** What the app refused, or what the user should know, under the row. */
  problem?: React.ReactNode;
  /** Under the name and the control: a list, a sign-in code. */
  below?: React.ReactNode;
  /** The setting does nothing now, because of another one. */
  off?: boolean;
  /** Rows folded under this one, behind these words, or behind its name alone; open from the start when something in them
   * is wrong. `holds`: their ids, for whoever is sent to one of them. `open`: whether they show, where something in the
   * row says so itself. */
  more?: { label?: React.ReactNode; wrong?: boolean; holds?: string[]; open?: boolean; children: React.ReactNode };
}

/** The mark of what opens, turned over while it is open. */
export const Arrow: React.FC<{ open: boolean }> = ({ open }) => (
  <svg width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="3" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true" className={`inline-block shrink-0 align-[-1px] ${open ? "rotate-180" : ""}`}>
    <path d="M6 9l6 6 6-6" />
  </svg>
);

/** One setting: its name with a line under it, and the control on the right. */
export const SettingRow: React.FC<SettingRowProps> = ({ id, title, line, children, onReset, isDefault, problem, below, off, more }) => {
  const [open, setOpen] = useState(false);
  const shown = more?.open ?? (open || !!more?.wrong);
  useEscape(open && !!more, () => setOpen(false));
  const row = useRef<HTMLDivElement>(null);
  // An arrow that was there as the row came needs no word.
  const changed = !!onReset && !isDefault;
  const [old] = useState(changed);
  /** A click anywhere beside the controls does what the row is there for: it opens what is folded
   * under it, or turns its switch. */
  const press = (e: React.MouseEvent) => {
    // React also brings here the clicks in a menu of this row, which is drawn elsewhere on the page.
    const on = e.target as Element;
    if (!row.current!.contains(on) || on.closest("button, input, select, label, a, code") || getSelection()?.toString()) return;
    if (more?.open !== undefined) return;
    if (more) setOpen(!shown);
    else row.current!.querySelector<HTMLInputElement>("input[type=checkbox]:not(:disabled)")?.click();
  };
  const opens = (className: string) => (
    <button type="button" aria-expanded={shown} aria-controls={`${id}-more`} aria-labelledby={more!.label ? undefined : `${id}-title`} data-holds={more!.holds?.join("\n")} onClick={() => setOpen(!shown)} className={`cursor-pointer ${className}`}>
      {more!.label} <Arrow open={shown} />
    </button>
  );
  return (
    <div data-setting={id}>
      <div className="flex min-h-[48px] flex-col justify-center gap-[8px] px-4 py-[10px]">
        {/* A control that does not fit beside the name goes under it. */}
        <div ref={row} onClick={press} className="flex flex-wrap items-center justify-between gap-x-5 gap-y-[6px]">
          {/* An address or a name without a space breaks anywhere, and does not run under the buttons. */}
          <div data-text-of={id} className={`min-w-0 flex-[1_1_200px] wrap-anywhere ${off ? "opacity-50" : ""}`}>
            <div className="flex">
              <div className="relative min-w-0">
                <h3 id={`${id}-title`} className="m-0 text-body font-normal leading-[22px]">
                  {title}
                </h3>
                <Said id={id} reset={changed && !old && t("common.reset")} onReset={onReset} />
              </div>
            </div>
            {line && (
              <p id={`${id}-line`} className="m-0 text-small leading-[19px] text-ink-2">
                {line}
              </p>
            )}
            {more?.label && opens("text-start text-small leading-[19px] text-ink-2 hover:text-text")}
          </div>
          <div className="ms-auto flex min-w-0 max-w-full items-center justify-end gap-2">
            {/* The arrow has its place before it comes, so that the words beside it stay as they are. */}
            {(onReset || isDefault !== undefined) && <span className="flex w-[24px] shrink-0 justify-end">{changed && <ResetButton of={typeof title === "string" ? title : id} onClick={onReset!} />}</span>}
            {children}
            {more && !more.label && more.open === undefined && opens("p-1")}
          </div>
        </div>
        {below}
        {problem && (
          <p id={`${id}-problem`} role="alert" className="m-0 select-text whitespace-pre-line text-small leading-[19px] text-warning wrap-anywhere">
            {problem}
          </p>
        )}
      </div>
      {more && shown && (
        <div id={`${id}-more`} role="group" aria-labelledby={`${id}-title`} className={`divide-y divide-line border-t ${more.label || more.open ? "border-dashed border-line-strong bg-wash ps-4" : "border-line"}`}>
          {more.children}
        </div>
      )}
    </div>
  );
};

/** The last row of a card, which adds something: a plus and words, a link each. */
export const AddRow: React.FC<{ children: React.ReactNode }> = ({ children }) => <div className="flex flex-wrap items-center gap-x-5 gap-y-1 px-4 py-[11px] text-body">{children}</div>;

/** An action in words, in a row or under a page. */
export const Link: React.FC<React.ButtonHTMLAttributes<HTMLButtonElement>> = ({ className = "", ...props }) => (
  <button type="button" {...props} className={`cursor-pointer text-start text-link hover:underline disabled:cursor-not-allowed disabled:opacity-50 ${className}`} />
);

/** That something is there or allowed, with a check mark. */
export const Good: React.FC<{ children: React.ReactNode }> = ({ children }) => (
  <span className="inline-flex items-center gap-[6px] whitespace-nowrap text-body font-semibold text-moss">
    <DoneMark />
    {children}
  </span>
);

/** One of several things that are set, with a × that takes it out. */
export const Chip: React.FC<{ name: string; title?: string; disabled?: boolean; onRemove: () => void }> = ({ name, title, disabled, onRemove }) => (
  <span title={title} className="inline-flex max-w-full items-center gap-[4px] rounded-full border border-line-strong py-[1px] ps-[10px] pe-[4px] text-small leading-[20px]">
    <span className="min-w-0 wrap-anywhere">{name}</span>
    <button
      type="button"
      aria-label={t("common.remove_it", { name })}
      disabled={disabled}
      onClick={onRemove}
      className="grid size-[18px] cursor-pointer place-items-center rounded-full leading-none text-ink-3 hover:bg-wash hover:text-text disabled:cursor-not-allowed disabled:opacity-40"
    >
      ×
    </button>
  </span>
);

/** A text field of a row or of a form. */
export const fieldClass =
  "h-[30px] rounded-md border border-line-strong bg-wash px-2 text-small font-semibold text-text outline-none transition-colors placeholder:font-normal placeholder:text-ink-3 hover:border-background-ui focus:border-background-ui focus:bg-background";

/** `pick` (App.css) draws the arrow. */
export const selectClass =
  "pick h-[30px] max-w-[300px] min-w-[120px] cursor-pointer text-ellipsis rounded-md border border-line-strong bg-wash ps-2 text-small font-semibold text-text outline-none transition-colors hover:border-background-ui focus-visible:border-background-ui disabled:cursor-not-allowed disabled:opacity-50";

/** For a field with a number: a click into it takes all of it, so that what is typed next stands in its place. */
export const takesAll = {
  onPointerDown: (e: React.PointerEvent<HTMLInputElement>) => {
    if (document.activeElement !== e.currentTarget) e.currentTarget.dataset.entered = "";
  },
  onClick: (e: React.MouseEvent<HTMLInputElement>) => {
    if (e.currentTarget.dataset.entered === undefined) return;
    delete e.currentTarget.dataset.entered;
    e.currentTarget.select();
  },
};

/** A number typed in and saved on Return or on leaving the field. With `empty`, the field may be
 * left empty, or 0, which saves null: `empty` says what that means ("No limit"). Without it, one left
 * empty has its value again. `onSame` hears that the value there is was typed back. */
export const NumberField: React.FC<
  { value: number | null; label: string; unit?: string; before?: boolean; onSame: () => void } & (
    | { empty?: undefined; onSave: (value: number) => void }
    | { empty: string; onSave: (value: number | string | null) => void }
  )
> = (props) => {
  const { value, label, unit, before, empty, onSame } = props;
  const there = value == null ? "" : String(value);
  const [draft, setDraft] = useState(there);
  // Another value was given last, and is not the one there: it was refused.
  const gave = useRef(false);
  useEffect(() => {
    setDraft(there);
    gave.current = false;
  }, [value]);
  const save = () => {
    if (draft === there || (empty === undefined && !draft.trim())) {
      setDraft(there);
      if (gave.current) onSame();
      gave.current = false;
      return;
    }
    gave.current = true;
    if (props.empty === undefined) return props.onSave(Number(draft));
    const typed = typedLimit(draft);
    if (typed === null) setDraft("");
    props.onSave(typed);
  };
  return (
    <span className="inline-flex items-center gap-[6px] text-small text-ink-2">
      {before && unit}
      <input
        type="text"
        inputMode="decimal"
        {...takesAll}
        value={draft}
        aria-label={unit ? `${label} (${unit})` : label}
        placeholder={empty}
        onChange={(e) => setDraft(e.target.value)}
        onKeyDown={(e) => e.key === "Enter" && save()}
        onBlur={save}
        className={`${fieldClass} w-[80px] text-end tabular-nums`}
      />
      {!before && unit}
    </span>
  );
};

/** One of a few values, side by side. */
export const Choice = <T extends string>({
  id,
  choices,
  value,
  disabled,
  onChoose,
}: {
  id: string;
  choices: { value: T; label: string }[];
  value: T;
  disabled?: boolean;
  onChoose: (value: T) => void;
}) => (
  <div role="radiogroup" aria-labelledby={`${id}-title`} onKeyDown={arrows(true)} className="flex rounded-md border border-line-strong bg-wash p-[2px]">
    {choices.map((choice) => (
      <button
        key={choice.value}
        type="button"
        role="radio"
        aria-checked={value === choice.value}
        disabled={disabled}
        onClick={() => onChoose(choice.value)}
        className={`h-[24px] whitespace-nowrap rounded-[5px] px-[10px] text-small font-semibold transition-colors disabled:cursor-not-allowed disabled:opacity-50 ${
          value === choice.value ? "bg-pick text-text" : "cursor-pointer text-ink-2 hover:text-text"
        }`}
      >
        {choice.label}
      </button>
    ))}
  </div>
);

/** What failed, in the app's words. */
export const words = (error: unknown): string => (error instanceof Error ? error.message : String(error));
