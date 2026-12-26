// What a button opens beside itself: under it, or over it where there is more room, never outside the
// window. It closes at a press anywhere else and when what it hangs on moves away.
import React, { useEffect, useLayoutEffect, useRef, useState } from "react";

const GAP = 6;
const EDGE = 8;

/** `least`: how wide it is at least. `list` goes on what opens, with `style`; `placed` says that it has its place and can take
 * the keyboard. */
export const useBeside = <T extends HTMLElement>(open: boolean, close: () => void, least: number) => {
  const [place, setPlace] = useState<React.CSSProperties | null>(null);
  const button = useRef<HTMLButtonElement>(null);
  const list = useRef<T>(null);
  /** How high the button stood when the list was put beside it. */
  const stood = useRef(0);
  useLayoutEffect(() => {
    if (!open) return setPlace(null);
    if (!list.current || !button.current) return;
    const b = button.current.getBoundingClientRect();
    stood.current = b.top;
    const width = Math.min(Math.max(b.width, least), window.innerWidth - 2 * EDGE);
    const under = window.innerHeight - b.bottom - GAP - EDGE;
    const over = b.top - GAP - EDGE;
    const up = under < Math.min(list.current.scrollHeight, 320) && over > under;
    const left = Math.min(Math.max(b.right - width, EDGE), window.innerWidth - width - EDGE);
    setPlace({ left, width, maxHeight: Math.min(up ? over : under, 460), ...(up ? { bottom: window.innerHeight - b.top + GAP } : { top: b.bottom + GAP }) });
  }, [open]);
  const placed = open && place !== null;
  useEffect(() => {
    if (!placed) return;
    const away = (e: Event) => {
      // The scrolling that brought the button to its place is told late, when the list is open.
      if (e.type === "scroll" && button.current?.getBoundingClientRect().top === stood.current) return;
      if (!list.current?.contains(e.target as Node) && !button.current?.contains(e.target as Node)) close();
    };
    document.addEventListener("pointerdown", away, true);
    // What it hangs on moves away under it; where the page only made room above, it stands where it was.
    const top = button.current!.getBoundingClientRect().top;
    const moved = (e: Event) => {
      if (Math.abs((button.current?.getBoundingClientRect().top ?? 0) - top) > 1) away(e);
    };
    window.addEventListener("scroll", moved, true);
    window.addEventListener("resize", away);
    return () => {
      document.removeEventListener("pointerdown", away, true);
      window.removeEventListener("scroll", moved, true);
      window.removeEventListener("resize", away);
    };
  }, [placed]);
  return { button, list, placed, style: place ?? ({ visibility: "hidden", left: 0, top: 0 } as const) };
};

export const besideClass = "fixed z-50 overflow-y-auto rounded-card border border-line-strong bg-box p-[5px] font-ui text-text shadow-[0_14px_40px_rgba(0,0,0,0.22)] outline-none";
