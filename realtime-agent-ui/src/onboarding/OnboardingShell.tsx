// What is around every step. The footer says "Step N of M" in words. Every step has a blue button at the
// bottom right that goes on; Return presses it, or, where something on the page comes first, the button
// for that (`data-next`), and Escape goes back.
import React, { useEffect, useRef } from "react";
import { t } from "../i18n";
import { DoneMark, TextLink } from "../ui";

interface OnboardingShellProps {
  /** Where this screen is in the flow. */
  progress: { index: number; count: number };
  children: React.ReactNode;
  onBack?: () => void;
  /** What is good to know beside the button; what went wrong. */
  hint?: React.ReactNode;
  /** Another way on than the blue button, quieter: to do without. */
  skip?: { label: string; act: () => void };
  primary?: React.ReactNode;
  /** At the top right, beside the dashes. */
  corner?: React.ReactNode;
}

/** What takes Return itself: a button does what it says, and a list of choices chooses. */
const TAKES_RETURN = "button, a, select, textarea";

/** Frame for every screen: progress dashes, screen, footer. */
export const OnboardingShell: React.FC<OnboardingShellProps> = ({ progress, children, onBack, hint, skip, primary, corner }) => {
  const next = useRef<HTMLDivElement>(null);
  const back = useRef(onBack);
  back.current = onBack;
  useEffect(() => {
    const pressed = (e: KeyboardEvent) => {
      if (e.defaultPrevented || e.isComposing) return;
      if (e.key === "Escape") back.current?.();
      if (e.key === "Enter" && !(e.target as Element).closest(TAKES_RETURN)) (next.current?.querySelector<HTMLElement>("button:enabled") ?? document.querySelector<HTMLElement>("[data-next]"))?.click();
    };
    window.addEventListener("keydown", pressed);
    return () => window.removeEventListener("keydown", pressed);
  }, []);
  return (
    <div data-onboarding="" className="flex h-screen w-full cursor-default select-none overflow-hidden bg-background">
      {/* Disabled buttons go neutral so the only blue one is the next step. The column is capped
          so a long row truncates instead of widening. */}
      <div className="relative m-auto grid h-full max-h-[600px] w-full max-w-[720px] grid-cols-[minmax(0,1fr)] grid-rows-[60px_minmax(0,1fr)_72px] [@media(max-height:600px)]:grid-rows-[44px_minmax(0,1fr)_64px] font-ui text-body leading-[1.6] text-text antialiased [&_button:disabled]:border-line [&_button:disabled]:bg-wash [&_button:disabled]:text-ink-2 [&_button:disabled]:opacity-100">
        <div className="relative flex items-center justify-between ps-[28px] pe-[20px]">
          <div className="flex gap-[6px]" aria-hidden="true">
            {Array.from({ length: progress.count }, (_, i) => (
              <i
                key={i}
                className={`h-[4px] rounded-[2px] transition-[width,background-color] duration-300 ease-glide ${
                  i === progress.index ? "w-[28px] bg-background-ui" : i < progress.index ? "w-[14px] bg-ink-3" : "w-[14px] bg-line"
                }`}
              />
            ))}
          </div>
          {corner}
        </div>
        <div className="min-h-0">{children}</div>
        <div className="flex items-center gap-[16px] px-[28px] pb-[4px]">
          {onBack && (
            <button
              type="button"
              onClick={onBack}
              className="-ms-[12px] cursor-pointer whitespace-nowrap rounded-lg border border-transparent px-[12px] py-[7.5px] text-body font-medium text-ink-2 transition-colors hover:bg-wash hover:text-text focus:outline-none focus-visible:ring-1 focus-visible:ring-logo-primary"
            >
              {t("common.back")}
            </button>
          )}
          <span className="shrink-0 text-small text-ink-2 tabular-nums" data-testid="step-count">
            {t("setup.step", { number: progress.index + 1, all: progress.count })}
          </span>
          <div className="ms-auto min-w-0 text-end text-small leading-[1.4] text-ink-2">{hint}</div>
          {skip && (
            <TextLink onClick={skip.act} className="shrink-0 whitespace-nowrap">
              {skip.label}
            </TextLink>
          )}
          <div ref={next} className="shrink-0 whitespace-nowrap">
            {primary}
          </div>
        </div>
      </div>
    </div>
  );
};

const ALIGN = { center: "items-center", stretch: "items-stretch" } as const;
const GAP = { center: "min-h-lead max-h-lead-max flex-[1_1_0]", top: "h-lead flex-none" } as const;

/** A screen's main block: header, gap, content. */
export const ScreenMain: React.FC<
  React.HTMLAttributes<HTMLDivElement> & {
    align?: keyof typeof ALIGN;
    header?: React.ReactNode;
    /** "center" centres everything; "top" pins the header and content fills. */
    layout?: keyof typeof GAP;
  }
> = ({ children, align = "center", header, layout = "center", className = "", ...rest }) => (
  <div
    {...rest}
    className={`flex h-full min-h-0 min-w-0 flex-col ${layout === "center" ? "justify-center-safe" : ""} text-center px-[clamp(20px,8vw,64px)] ${className}`}
  >
    {header}
    {header && <div aria-hidden="true" className={GAP[layout]} />}
    <div className={`flex min-h-0 w-full flex-col ${layout === "top" ? "flex-1" : ""} ${ALIGN[align]}`}>{children}</div>
  </div>
);

/** A screen's title and subtitle; pass as ScreenMain's header. */
export const ScreenHeader: React.FC<{
  title: React.ReactNode;
  sub?: React.ReactNode;
}> = ({ title, sub }) => (
  <div className="w-full flex-none">
    <ScreenTitle>{title}</ScreenTitle>
    {sub && <ScreenSub>{sub}</ScreenSub>}
  </div>
);

export const ScreenTitle: React.FC<{ children: React.ReactNode; className?: string }> = ({ children, className = "" }) => (
  <h1 className={`m-0 font-display leading-[1.15] tracking-[-0.015em] text-balance text-title font-[650] ${className}`}>{children}</h1>
);

export const ScreenSub: React.FC<{ children: React.ReactNode; className?: string }> = ({ children, className = "" }) => (
  <p className={`mt-[4px] mb-0 text-ink-2 text-balance ${className}`}>{children}</p>
);

/** The first thing on the page the setup goes on with once the app has opened again; `given` names
 * what is allowed now, where the page itself does not show it. */
export const CameBack: React.FC<{ given?: string[] }> = ({ given = [] }) => (
  <div role="status" className="mb-[12px] flex w-full flex-none animate-rise flex-wrap items-center justify-center gap-x-[18px] rounded-card bg-moss-wash px-[16px] py-[7px] text-body">
    <b className="font-[650]">{t("permissions.welcome_back")}</b>
    {given.map((what) => (
      <span key={what} className="inline-flex items-center gap-[7px]">
        <DoneMark />
        {what}
      </span>
    ))}
  </div>
);
