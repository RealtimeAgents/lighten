// Keycaps and capturing a new hot key. A binding is written as docs/code/bridge.md says:
// "control+shift+space".
import React, { useEffect, useState } from "react";
import { listed, spaced, t, wordFor } from "./i18n";
import { system } from "./system";

const MODIFIERS = ["control", "option", "shift", "command"] as const;

/** `KeyboardEvent.code` to the binding's key name, for the keys docs/code/bridge.md lists. */
const KEY_NAMES: Record<string, string> = {
  Space: "space",
  Enter: "return",
  Tab: "tab",
  Period: "period",
  Comma: "comma",
  Slash: "slash",
  Backslash: "backslash",
  Semicolon: "semicolon",
  Quote: "quote",
  Minus: "minus",
  Equal: "equal",
  BracketLeft: "bracketleft",
  BracketRight: "bracketright",
  Backquote: "backquote",
  ArrowUp: "up",
  ArrowDown: "down",
  ArrowLeft: "left",
  ArrowRight: "right",
};
for (let c = 65; c <= 90; c++) KEY_NAMES[`Key${String.fromCharCode(c)}`] = String.fromCharCode(c + 32);
for (let d = 0; d <= 9; d++) KEY_NAMES[`Digit${d}`] = `${d}`;
for (let f = 1; f <= 20; f++) KEY_NAMES[`F${f}`] = `f${f}`;

const LABELS: Record<string, string> = {
  escape: "Esc",
  return: "↩",
  enter: "↩",
  tab: "⇥",
  period: ".",
  comma: ",",
  slash: "/",
  backslash: "\\",
  semicolon: ";",
  quote: "'",
  minus: "-",
  equal: "=",
  bracketleft: "[",
  bracketright: "]",
  backquote: "`",
  up: "↑",
  down: "↓",
  left: "←",
  right: "→",
};

/** One label per key of a binding, as the system's menus draw them: ⌃ ⌥ Space. */
export const keyLabels = (binding: string): string[] =>
  binding
    .split("+")
    .filter(Boolean)
    .map((k) => system.modifiers[k] ?? LABELS[k] ?? wordFor("key_names", k) ?? k.toUpperCase());

/** The same in words, for whoever does not know the signs: "Hold Control and Shift, and press Space". */
export const inWords = (binding: string): string => {
  const names = binding.split("+");
  const [key] = keyLabels(names.pop()!);
  return spaced(t("keys.in_words", { held: listed(names.map((k) => system.printed[k] ?? k)), key }));
};

/** The keys held now: the modifiers, then the key when one that can be bound is down. */
export const bindingOf = (e: KeyboardEvent): { binding: string; complete: boolean } => {
  const held = MODIFIERS.filter(
    (m) => ({ control: e.ctrlKey, option: e.altKey, shift: e.shiftKey, command: e.metaKey })[m],
  );
  const key = KEY_NAMES[e.code];
  return { binding: [...held, ...(key ? [key] : [])].join("+"), complete: !!key && held.length > 0 };
};

interface KeycapsProps {
  binding: string;
  /** A combination still being captured: dashed, no drop. */
  partial?: boolean;
}

/** A binding drawn as physical keycaps. */
export const Keycaps: React.FC<KeycapsProps> = ({ binding, partial = false }) => {
  const state = partial ? "translate-y-[3px] shadow-none border-dashed" : "shadow-[0_3px_0_0_var(--color-plum)]";
  return (
    <span className="inline-flex items-center gap-[4px] align-middle" role="img" aria-label={keyLabels(binding).join(" ")}>
      {keyLabels(binding).map((label, i) => (
        <span
          key={i}
          aria-hidden="true"
          className={`relative inline-flex h-[25px] min-w-[25px] items-center justify-center rounded-[6px] border border-plum bg-background px-[7px] font-display text-[13px] font-semibold leading-none text-plum select-none transition-[transform,box-shadow] duration-[70ms] ease-out ${state}`}
        >
          {label}
        </span>
      ))}
    </span>
  );
};

/** A binding in a field of a row: "⇧ ⌘ Space", "Ctrl + Alt + Space". */
export const Keys: React.FC<{ binding: string }> = ({ binding }) => {
  const labels = keyLabels(binding);
  const shown = system.joint ? labels.flatMap((label, i) => (i > 0 ? [system.joint, label] : [label])) : labels;
  return (
    <span role="img" aria-label={labels.join(" ")} className="inline-flex items-center gap-[5px]">
      {shown.map((one, i) => (
        <span key={i} aria-hidden="true">
          {one}
        </span>
      ))}
    </span>
  );
};

/** Said while new keys are waited for. */
/** Said while a key is held that nothing goes with: alone it would be typed. */
export const needsMore = () => t("keys.needs", { keys: listed(MODIFIERS.map((m) => system.modifiers[m]), "disjunction") });
export const howToPress = () => t("keys.how", { keys: listed(MODIFIERS.map((m) => system.modifiers[m]), "disjunction") });

/** Placeholder key shown while a shortcut is being captured. */
export const KeySlot: React.FC<{ children?: React.ReactNode }> = ({ children }) => (
  <span className="inline-flex h-[30px] min-w-[88px] translate-y-[3px] items-center justify-center whitespace-nowrap rounded-[7px] border border-dashed border-plum-pick px-[9px] font-display text-small font-semibold leading-none text-ink-2 animate-key-slot motion-reduce:animate-none">
    {children}
  </span>
);

/** Ends the capture under way: what is pressed next is for one hot key alone. */
let endOther = () => {};

/**
 * Capturing new keys: from `start` on, the keys held are `partial`; the first complete combination
 * (a modifier and a key) goes to `onKeys`; Escape cancels, and `onCancel` hears of it.
 */
export const useKeyCapture = (onKeys: (binding: string) => void, onCancel: () => void) => {
  const [capturing, setCapturing] = useState(false);
  const [partial, setPartial] = useState("");
  const [alone, setAlone] = useState(false);
  useEffect(() => {
    if (!capturing) return;
    const down = (e: KeyboardEvent) => {
      e.preventDefault();
      e.stopPropagation();
      if (e.code === "Escape") {
        setCapturing(false);
        onCancel();
        return;
      }
      const { binding, complete } = bindingOf(e);
      setAlone(!!binding && !complete && !(e.ctrlKey || e.altKey || e.shiftKey || e.metaKey));
      setPartial(binding);
      if (complete) {
        setCapturing(false);
        onKeys(binding);
      }
    };
    const up = (e: KeyboardEvent) => setPartial(bindingOf(e).binding);
    window.addEventListener("keydown", down, true);
    window.addEventListener("keyup", up, true);
    return () => {
      window.removeEventListener("keydown", down, true);
      window.removeEventListener("keyup", up, true);
    };
  }, [capturing, onKeys, onCancel]);
  return {
    capturing,
    partial,
    /** The last key pressed was one alone, which cannot be a hot key. */
    alone,
    start: () => {
      endOther();
      endOther = () => setCapturing(false);
      setPartial("");
      setAlone(false);
      setCapturing(true);
    },
    cancel: () => setCapturing(false),
  };
};
