// Escape goes one step back in Settings: it closes what was opened last of what is open on the page,
// a form, a row or a page's list, one with each press.
import { useEffect, useRef } from "react";

const closers: (() => void)[] = [];

window.addEventListener("keydown", (e) => {
  // An input method's own Escape ends what it composes; a menu and a tooltip take theirs themselves.
  if (e.key !== "Escape" || e.isComposing || e.defaultPrevented || !closers.length) return;
  e.preventDefault();
  closers[closers.length - 1]();
});

/** While `open`, Escape calls `close`, unless something was opened after it. */
export const useEscape = (open: boolean, close: () => void) => {
  const latest = useRef(close);
  useEffect(() => void (latest.current = close));
  useEffect(() => {
    if (!open) return;
    const own = () => latest.current();
    closers.push(own);
    return () => void closers.splice(closers.indexOf(own), 1);
  }, [open]);
};
