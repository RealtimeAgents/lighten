import React, { useEffect, useState } from "react";
import { t } from "./i18n";

/** One of a few choices in a row: the one that is picked is light blue. */
export const chip = (picked: boolean) =>
  `cursor-pointer whitespace-nowrap rounded-full border px-[14px] py-[4px] text-small outline-none focus-visible:ring-2 focus-visible:ring-logo-primary ${picked ? "border-background-ui bg-pick font-semibold" : "border-line-strong hover:bg-wash"}`;

interface ButtonProps extends React.ButtonHTMLAttributes<HTMLButtonElement> {
  variant?: "primary" | "outline" | "white";
  size?: "md" | "lg";
}

export const Button = React.forwardRef<HTMLButtonElement, ButtonProps>(({
  children,
  className = "",
  variant = "primary",
  size = "md",
  ...props
}, ref) => {
  const base =
    "font-medium rounded-lg border focus:outline-none transition-colors disabled:cursor-not-allowed disabled:opacity-50 cursor-pointer";
  const variants = {
    primary:
      "text-white bg-background-ui border-background-ui hover:bg-background-ui-over hover:border-background-ui-over focus-visible:ring-1 focus-visible:ring-background-ui",
    // For screens where a grey fill would read as disabled.
    outline:
      "text-text [&.text-error]:text-error bg-background border-line-strong hover:border-plum focus-visible:ring-1 focus-visible:ring-logo-primary",
    // On the setup's blue card, which is blue in the dark too.
    white: "text-[#1f5be0] bg-white border-white hover:bg-white/90 focus-visible:ring-1 focus-visible:ring-white",
  };
  const sizes = { md: "px-4 py-[5px] text-sm", lg: "px-4 py-2 text-base" };
  return (
    <button ref={ref} className={`${base} ${variants[variant]} ${sizes[size]} ${className}`} {...props}>
      {children}
    </button>
  );
});

/** Decorative radio mark; the surrounding row owns the role and click. */
export const Radio: React.FC<{ checked: boolean; className?: string }> = ({ checked, className = "" }) => (
  <span
    aria-hidden="true"
    className={`grid place-items-center shrink-0 size-[18px] rounded-full border-[1.5px] text-white ${
      checked ? "border-background-ui bg-background-ui" : "border-line-strong"
    } ${className}`}
  >
    {checked && (
      <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.5" strokeLinecap="round" strokeLinejoin="round">
        <path d="M5 12.5l4.5 4.5L19 7.5" />
      </svg>
    )}
  </span>
);

/** Small spinner for waiting on the system. */
export const Spinner: React.FC<{ className?: string }> = ({ className = "" }) => (
  <span
    aria-hidden="true"
    className={`inline-block size-[14px] rounded-full border-2 border-line-strong border-t-background-ui animate-spin motion-reduce:animate-none ${className}`}
  />
);

/** Check mark for done, granted or ready. */
export const DoneMark: React.FC = () => (
  <span aria-hidden="true" className="inline-grid place-items-center shrink-0 size-[16px] rounded-full bg-moss text-background">
    <svg width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="3" strokeLinecap="round" strokeLinejoin="round">
      <path d="M5 12.5l4.5 4.5L19 7.5" />
    </svg>
  </span>
);

/** A warning mark for a stopped download or a failed check; red where something went wrong for good. */
export const WarnMark: React.FC<{ failed?: boolean }> = ({ failed }) => (
  <span
    aria-hidden="true"
    className={`grid size-[16px] shrink-0 place-items-center rounded-full ${failed ? "bg-error" : "bg-warning"} text-[11px] font-bold leading-none text-background`}
  >
    !
  </span>
);

/** A decorative progress line (0–1); put the accessible text beside it. */
export const ProgressLine: React.FC<{ value: number; busy?: boolean; className?: string }> = ({
  value,
  busy = false,
  className = "h-[6px]",
}) => (
  <span aria-hidden="true" className={`block overflow-hidden rounded-full bg-line ${className}`}>
    <i
      className={`block h-full rounded-[inherit] bg-background-ui transition-[width] duration-[120ms] ease-linear ${
        busy ? "animate-pulse motion-reduce:animate-none" : ""
      }`}
      style={{ width: `${(Math.min(1, Math.max(0, value)) * 100).toFixed(1)}%` }}
    />
  </span>
);

/** The on/off switch. */
/** The arrow keys in a group of which one is chosen (a radiogroup, a tablist): they go on to the next, and with
 * `choose` take it at once, as the system's own do; without, where taking one does something costly, Return does. */
export const arrows = (choose: boolean) => (e: React.KeyboardEvent<HTMLElement>) => {
  const step = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[e.key];
  const all = [...e.currentTarget.querySelectorAll<HTMLElement>('[role="radio"]:not(:disabled), [role="tab"]')];
  const at = all.indexOf(document.activeElement as HTMLElement);
  if (!step || at < 0) return;
  e.preventDefault();
  const next = all[(at + step + all.length) % all.length];
  next.focus();
  if (choose) next.click();
};

export const Switch: React.FC<{
  checked: boolean;
  onChange: (checked: boolean) => void;
  ariaLabelledBy?: string;
  disabled?: boolean;
}> = ({ checked, onChange, ariaLabelledBy, disabled }) => (
  // The input is out of sight inside it, and not somewhere below the window.
  <label className={`relative flex items-center ${disabled ? "cursor-not-allowed opacity-50" : "cursor-pointer"}`}>
    <input
      type="checkbox"
      aria-labelledby={ariaLabelledBy}
      className="sr-only peer"
      checked={checked}
      disabled={disabled}
      onChange={(e) => onChange(e.target.checked)}
    />
    <div className="relative w-11 h-6 bg-line peer-focus-visible:ring-4 peer-focus-visible:ring-logo-primary rounded-full peer peer-checked:after:translate-x-full peer-checked:after:border-white after:content-[''] after:absolute after:top-[2px] after:start-[2px] after:bg-white after:border-line-strong after:border after:rounded-full after:h-5 after:w-5 after:transition-all peer-checked:bg-background-ui peer-disabled:peer-checked:bg-line-strong"></div>
  </label>
);

/** A small rounded word beside a name ("Recommended"). */
export const Tag: React.FC<React.HTMLAttributes<HTMLSpanElement>> = ({ className = "", ...props }) => (
  <span
    className={`shrink-0 whitespace-nowrap rounded-full border px-[7px] text-tag leading-[17px] font-semibold border-line-strong text-ink-2 ${className}`}
    {...props}
  />
);

/** An inline, low-emphasis action within a sentence. */
export const TextLink: React.FC<React.ButtonHTMLAttributes<HTMLButtonElement>> = ({
  className = "",
  type = "button",
  ...props
}) => (
  <button
    type={type}
    className={`py-[2px] text-small text-ink-2 underline decoration-line underline-offset-[3px] cursor-pointer hover:text-text hover:decoration-current ${className}`}
    {...props}
  />
);

/** Puts `text` on the clipboard. The web views' pages are not always given the clipboard itself;
 *  copying a selection they all do. */
export const copy = (text: string) => {
  const field = document.createElement("textarea");
  field.value = text;
  field.style.position = "fixed";
  field.style.opacity = "0";
  document.body.append(field);
  field.select();
  const copied = document.execCommand("copy");
  field.remove();
  return copied;
};

/** A button that copies `text`, and says for a moment that it did. */
export const CopyButton: React.FC<{ text: string; label: string; /** What it is drawn as. */ as?: React.ElementType } & Omit<ButtonProps, "onClick">> = ({ text, label, as: Shown = "button", ...props }) => {
  const [copied, setCopied] = useState(false);
  useEffect(() => {
    if (!copied) return;
    const timer = setTimeout(() => setCopied(false), 2500);
    return () => clearTimeout(timer);
  }, [copied]);
  return (
    <Shown type="button" onClick={() => setCopied(copy(text))} {...props}>
      {copied ? `✓ ${t("common.copied")}` : label}
    </Shown>
  );
};

/** The wait cutoffs, in seconds: four bars under 2 s, three under 3.5 s, ... */
const SPEED_CUTOFFS = [2, 3.5, 7.5, 20];

/** How many bars a wait earns (0–4); none for an unmeasured model. */
export const speedLevel = (waitSeconds: number | undefined): number =>
  waitSeconds == null ? 0 : SPEED_CUTOFFS.filter((cutoff) => waitSeconds < cutoff).length;

const HEIGHTS = ["h-[5px]", "h-[8px]", "h-[11px]", "h-[14px]"];

/** Four bars filled up to the model's speed level. */
export const SpeedBars: React.FC<{ level: number }> = ({ level }) => (
  <span className="inline-flex items-end gap-[2px] h-[14px]" aria-hidden="true">
    {HEIGHTS.map((height, i) => (
      <i key={i} className={`w-[4px] rounded-[1px] ${height} ${i < level ? "bg-ink-2" : "bg-line"}`} />
    ))}
  </span>
);

/** A letter for an error rate in percent: A under 5, B under 10, C under 20, D from there. */
export const grade = (errorPercent: number | undefined): string =>
  errorPercent == null ? "–" : errorPercent < 5 ? "A" : errorPercent < 10 ? "B" : errorPercent < 20 ? "C" : "D";

const CHIP = { A: "bg-moss-wash text-moss", B: "bg-moss-wash text-moss", C: "bg-warning-wash text-warning", D: "bg-error-wash text-error" } as Record<
  string,
  string
>;

/** A grade as a small chip. */
export const GradeChip: React.FC<{ letter: string; label: string }> = ({ letter, label }) => (
  <span
    title={label}
    className={`inline-grid size-[20px] place-items-center rounded-chip text-tag font-bold leading-none ${CHIP[letter] ?? "bg-wash text-ink-3"}`}
  >
    {letter}
  </span>
);
