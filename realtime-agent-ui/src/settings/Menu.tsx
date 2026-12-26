// A button with a menu of what can be done, each done by a click. With the keyboard as the system's own
// menus: the arrows, Home and End move, Return does it, Escape closes.
import React, { useEffect, useState } from "react";
import { createPortal } from "react-dom";
import { Button } from "../ui";
import { besideClass, useBeside } from "./beside";
import { Arrow } from "./ui";

export interface Doing {
  title: string;
  onClick: () => void;
  /** It takes something away. */
  removes?: boolean;
}

/** `label`: what the menu is about, for whoever does not see the row; `shown`: what stands on the button, left out for the
 * three dots alone. */
export const Menu: React.FC<{ label: string; shown?: string; items: Doing[] }> = ({ label, shown, items }) => {
  const [open, setOpen] = useState(false);
  const { button, list, placed, style } = useBeside<HTMLDivElement>(open, () => setOpen(false), 180);
  const all = () => [...list.current!.querySelectorAll<HTMLElement>("[role=menuitem]")];
  useEffect(() => {
    if (placed) all()[0]?.focus({ preventScroll: true });
  }, [placed]);
  const close = () => {
    setOpen(false);
    button.current?.focus();
  };
  const keys = (e: React.KeyboardEvent) => {
    const at = all().indexOf(document.activeElement as HTMLElement);
    const to = { ArrowDown: at + 1, ArrowUp: at - 1 + items.length, Home: 0, End: items.length - 1 }[e.key];
    if (to !== undefined) all()[to % items.length].focus();
    else if (e.key === "Escape") close();
    else if (e.key === "Tab") return close();
    else return;
    e.preventDefault();
    e.stopPropagation();
  };
  return (
    <>
      <Button ref={button} type="button" variant="outline" aria-haspopup="menu" aria-expanded={open} aria-label={label} onClick={() => (open ? close() : setOpen(true))} className="inline-flex shrink-0 items-center gap-[6px] whitespace-nowrap">
        {shown ? (
          <>
            {shown} <Arrow open={open} />
          </>
        ) : (
          "⋯"
        )}
      </Button>
      {open &&
        createPortal(
          <div ref={list} role="menu" aria-label={label} onKeyDown={keys} style={style} className={besideClass}>
            {items.map((item) => (
              <button
                key={item.title}
                type="button"
                role="menuitem"
                tabIndex={-1}
                onPointerMove={(e) => e.currentTarget.focus({ preventScroll: true })}
                onClick={() => (close(), item.onClick())}
                className={`block w-full cursor-pointer rounded-[8px] px-[10px] py-[6px] text-start text-body leading-[21px] outline-none focus:bg-wash ${item.removes ? "text-error" : ""}`}
              >
                {item.title}
              </button>
            ))}
          </div>,
          document.body,
        )}
    </>
  );
};
