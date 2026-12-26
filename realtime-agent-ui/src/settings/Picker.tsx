// A list to pick one from where a name alone does not say enough: each with a line under it, under
// headings, and links at the end. The system's own list (`select`) shows names only. With the
// keyboard it does what that does: the arrows, Home and End move, Return picks, Escape closes.
import React, { useEffect, useId, useState } from "react";
import { createPortal } from "react-dom";
import { besideClass, useBeside } from "./beside";
import { Arrow, Link } from "./ui";

export interface Choosable {
  value: string;
  title: string;
  /** What it is, in one line. */
  line?: string;
  /** What choosing it would cost the user now. */
  warning?: string | null;
  /** The heading it stands under. */
  group?: string;
}

export const Picker: React.FC<{
  id: string;
  label: string;
  /** What the button says: the name of what is picked, or what to do. */
  shown: string;
  value: string | null;
  items: Choosable[];
  onPick: (value: string) => void;
  /** At the end of the list. */
  links?: { title: string; onClick: () => void }[];
  wrong?: boolean;
  disabled?: boolean;
  describedBy?: string;
}> = ({ id, label, shown, value, items, onPick, links = [], wrong, disabled, describedBy }) => {
  const [open, setOpen] = useState(false);
  const [at, setAt] = useState(0);
  const { button, list, placed, style } = useBeside<HTMLDivElement>(open, () => close(false), 360);
  const its = useId();

  const show = () => {
    setAt(Math.max(0, items.findIndex((item) => item.value === value)));
    setOpen(true);
  };
  const close = (back = true) => {
    setOpen(false);
    if (back) button.current?.focus();
  };
  const pick = (item: Choosable) => {
    close();
    if (item.value !== value) onPick(item.value);
  };

  useEffect(() => {
    if (placed) list.current?.focus({ preventScroll: true });
  }, [placed]);
  useEffect(() => {
    if (placed) document.getElementById(`${its}-${at}`)?.scrollIntoView({ block: "nearest" });
  }, [placed, at]);

  const keys = (e: React.KeyboardEvent) => {
    const to = { ArrowDown: Math.min(at + 1, items.length - 1), ArrowUp: Math.max(at - 1, 0), Home: 0, End: items.length - 1 }[e.key];
    if (to !== undefined) setAt(to);
    // A link at the end has the keyboard by itself.
    else if ((e.key === "Enter" || e.key === " ") && e.target === e.currentTarget) pick(items[at]);
    else if (e.key === "Escape") close();
    else return;
    e.preventDefault();
    e.stopPropagation();
  };

  return (
    <>
      <button
        ref={button}
        id={id}
        type="button"
        aria-haspopup="listbox"
        aria-expanded={open}
        aria-label={`${label}: ${shown}`}
        aria-invalid={wrong}
        disabled={disabled}
        aria-describedby={describedBy}
        onClick={() => (open ? close() : show())}
        onKeyDown={(e) => (e.key === "ArrowDown" || e.key === "ArrowUp") && (e.preventDefault(), show())}
        className="inline-flex min-w-0 max-w-full cursor-pointer items-center justify-between gap-3 rounded-md border text-start transition-colors h-[30px] min-w-[120px] border-line-strong bg-wash ps-2 pe-[9px] text-small font-semibold hover:border-background-ui disabled:cursor-not-allowed disabled:opacity-50 aria-[invalid=true]:border-warning"
      >
        <span className="truncate">{shown}</span>
        <Arrow open={open} />
      </button>
      {open &&
        createPortal(
          <div
            ref={list}
            role="listbox"
            tabIndex={-1}
            aria-label={label}
            aria-activedescendant={`${its}-${at}`}
            onKeyDown={keys}
            style={style}
            className={besideClass}
          >
            {items.map((item, i) => (
              <React.Fragment key={item.value}>
                {item.group && item.group !== items[i - 1]?.group && (
                  <div role="presentation" className="px-[10px] pt-[8px] pb-[2px] text-small font-semibold text-ink-3">
                    {item.group}
                  </div>
                )}
                <div
                  id={`${its}-${i}`}
                  role="option"
                  aria-selected={item.value === value}
                  data-value={item.value}
                  onClick={() => pick(item)}
                  onPointerMove={() => i !== at && setAt(i)}
                  className={`flex cursor-pointer items-start gap-[9px] rounded-[8px] px-[10px] py-[7px] ${i === at ? "bg-wash" : ""}`}
                >
                  <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="3" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true" className={`mt-[4px] shrink-0 text-link ${item.value === value ? "" : "invisible"}`}>
                    <path d="M5 12.5l4.5 4.5L19 7.5" />
                  </svg>
                  <span className="min-w-0 wrap-anywhere">
                    <span className={`block text-body leading-[21px] ${item.value === value ? "font-semibold" : ""}`}>{item.title}</span>
                    {item.line && <span className="block text-small leading-[18px] text-ink-2">{item.line}</span>}
                    {item.warning && <span className="block text-small leading-[18px] text-warning">{item.warning}</span>}
                  </span>
                </div>
              </React.Fragment>
            ))}
            {links.length > 0 && (
              <div className={`flex flex-col items-start gap-[2px] px-[10px] py-[6px] ${items.length ? "mt-[5px] border-t border-line" : ""}`}>
                {links.map((link) => (
                  <Link key={link.title} onClick={() => (close(false), link.onClick())} className="py-[3px] text-small">
                    {link.title}
                  </Link>
                ))}
              </div>
            )}
          </div>,
          document.body,
        )}
    </>
  );
};
