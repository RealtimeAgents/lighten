// All that the system wants the user's own yes to, in one place: a row each, by the name the system has
// for it, with a button of its own; and, once that was pressed, what to click next, until it is there.
import React, { useEffect, useRef, useState } from "react";
import { Button, DoneMark, Spinner, TextLink, WarnMark } from "../../ui";
import { CameBack, OnboardingShell, ScreenHeader, ScreenMain } from "../OnboardingShell";
import { useOnboarding } from "../app";
import { ASKED, REQUIRED, type PermissionName, type Permissions as PermissionsState } from "../usePermissions";
import { stepsFor, systemName, takesReopening } from "../access";
import { bridge } from "../../host";
import { t, type Key } from "../../i18n";

type Row = PermissionsState["rows"][PermissionName];

/** What the user is to do now, step by step; null while there is nothing. */
export const steps = (name: PermissionName, row: Row): string[] | null => {
  if (row.status === "granted") return null;
  if (row.status === "reopening") return [t("permissions.reopening")];
  if (row.some) return [t("access.some_apps"), ...stepsFor(name, false)];
  // Once asked, what to click stays until it is there, however long that takes.
  return row.status === "waiting" || row.asked ? stepsFor(name, row.asking) : null;
};

/** Those steps, numbered. `some`: the first says what went wrong before. */
export const Steps: React.FC<{ of: string[]; some?: boolean }> = ({ of, some }) => (
  <ol className="m-0 mt-[4px] flex list-none flex-col gap-[3px] p-0 text-small leading-[1.45]" data-testid="steps">
    {of.map((step, i) => (
      <li key={step} className="flex gap-[8px]">
        {some && i === 0 ? (
          <span className="mt-[2px]">
            <WarnMark />
          </span>
        ) : (
          <span aria-hidden="true" className="mt-[1px] grid size-[17px] shrink-0 place-items-center rounded-full bg-background-ui text-small font-semibold leading-none text-white">
            {some ? i : i + 1}
          </span>
        )}
        <span className="text-pretty wrap-anywhere">{step}</span>
      </li>
    ))}
  </ol>
);

interface PermissionRowProps {
  name: PermissionName;
  icon: React.ReactNode;
  why: string;
  row: Row;
  /** It is the next to be done, with the page's blue button. */
  next?: boolean;
  /** Another one's steps are said now: the user does one after the other. */
  silent?: boolean;
  /** Steps are said that take much room: they have the whole width of their row, and in a small window the
   * other rows are no more than a name and a button. */
  long?: boolean;
  onRequest: () => void;
}

const reopen = () => void bridge.call("app.relaunch");

/** One permission row; the status column's min width stops text re-wrapping. */
export const PermissionRow: React.FC<PermissionRowProps> = ({ name, icon, why, row, next, silent, long, onRequest }) => {
  const now = row.status === "reopen" || (silent && row.status !== "reopening") ? null : steps(name, row);
  const line = row.status === "reopen" ? t("permissions.reopen_here") : row.status === "reopening" ? now![0] : now ? null : why;
  return (
    <div data-permission={name} className={`grid grid-cols-[42px_1fr_auto] items-center gap-x-[16px] py-[11px] ${long ? "[@media(max-height:600px)]:py-[4px]" : "[@media(max-height:600px)]:py-[8px]"} [&+&]:border-t [&+&]:border-line`}>
      <span className={`grid size-[42px] place-items-center self-start rounded-[11px] ${long ? "[@media(max-height:600px)]:size-[30px]" : ""} ${row.status === "granted" ? "bg-moss-wash text-moss" : "bg-wash text-ink-2"}`}>{icon}</span>
      <div className="min-w-0">
        <b className="block font-display text-row font-[650] leading-[1.3]">{systemName(name)}</b>
        {line !== null && <p className={`mt-[2px] mb-0 text-small leading-[1.45] text-pretty ${line !== why ? "text-text" : long ? "text-ink-2 [@media(max-height:600px)]:hidden" : "text-ink-2"}`}>{line}</p>}
        {line === null && !long && <Steps of={now!} some={row.some} />}
      </div>
      {row.status === "granted" ? (
        <span className="inline-flex items-center justify-self-end gap-[6px] text-small font-semibold text-moss">
          <DoneMark />
          {t("common.allowed")}
        </span>
      ) : row.status === "reopen" ? (
        <Button size="md" onClick={reopen} data-next={next || undefined} className="justify-self-end">
          {t("permissions.reopen")}
        </Button>
      ) : row.status === "waiting" || row.status === "reopening" ? (
        <span className="inline-flex items-center justify-self-end gap-[6px] text-small text-ink-2">
          <Spinner className="shrink-0" />
          {t("permissions.waiting")}
        </span>
      ) : (
        <span className="flex flex-col items-end gap-[4px] justify-self-end">
          <Button variant={next ? "primary" : "outline"} size="md" onClick={onRequest} data-next={next || undefined}>
            {t(row.asked ? "system.settings" : "common.allow")}
          </Button>
          {/* That it is on is known by itself; should it not be, there is a way on. */}
          {row.asked && takesReopening(name, false) && <TextLink onClick={reopen}>{t("permissions.reopen_app")}</TextLink>}
        </span>
      )}
      {line === null && long && (
        <div className="col-span-2 col-start-2">
          <Steps of={now!} some={row.some} />
        </div>
      )}
    </div>
  );
};

export const ScreenIcon = () => (
  <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" aria-hidden="true">
    <rect x="3" y="4" width="18" height="12" rx="2" />
    <path d="M8 20h8M12 16v4" />
  </svg>
);
export const PointerIcon = () => (
  <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinejoin="round" aria-hidden="true">
    <path d="M5 3v15l4-4 3 7 3-1.3-3-6.7h6z" />
  </svg>
);
export const MicIcon = () => (
  <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" aria-hidden="true">
    <rect x="9" y="3" width="6" height="11" rx="3" />
    <path d="M5 11a7 7 0 0 0 14 0M12 18v3" />
  </svg>
);

interface PermissionsProps {
  permissions: PermissionsState;
  progress: { index: number; count: number };
  onBack: () => void;
  onContinue: () => void;
}

const ICONS: Partial<Record<PermissionName, React.ReactNode>> = { accessibility: <PointerIcon />, screen_recording: <ScreenIcon />, microphone: <MicIcon /> };

/** Step 2: to click and type, to see the screen, and to hear. */
export const Permissions: React.FC<PermissionsProps> = ({ permissions, progress, onBack, onContinue }) => {
  const cameBack = useOnboarding((s) => s.cameBack);
  const set = useOnboarding((s) => s.set);
  const { rows } = permissions;
  const missing = ASKED.filter((name) => rows[name].status !== "granted");
  const next = missing.find((name) => rows[name].status !== "waiting" && rows[name].status !== "reopening");

  /** The one the user is at: asked for last, else the first there is something to do for. */
  const [last, setLast] = useState<PermissionName | null>(null);
  const at = [last, ...missing].find((name) => name && missing.includes(name) && steps(name, rows[name]));
  const told = at ? steps(at, rows[at])!.length : 0;
  /** Its steps are long: three with macOS's warnings, or what went wrong and those three. */
  const long = told > 3 || (at === "accessibility" && told > 2);

  const ask = (name: PermissionName) => {
    setLast(name);
    // Kept first: macOS offers to quit and open the app again as soon as it is turned on.
    if (takesReopening(name, !rows[name].asked)) set({ welcomeBack: true });
    void permissions.request(name);
  };
  // One given in System Settings: the user is brought back here, where it goes on.
  const given = ASKED.length - missing.length;
  const before = useRef(given);
  useEffect(() => {
    if (given > before.current) void bridge.call("app.front");
    before.current = given;
  }, [given]);

  const onward = () => {
    set({ welcomeBack: false });
    onContinue();
  };
  const lacks = REQUIRED.filter((name) => missing.includes(name));
  /** Given for some apps alone: the user may leave it so. */
  const some = lacks.length > 0 && lacks.every((name) => rows[name].some);

  return (
    <OnboardingShell
      progress={progress}
      onBack={onBack}
      hint={missing.length > 0 && !some && lacks.length > 0 && t("permissions.all")}
      skip={
        some
          ? { label: t("access.go_on_so"), act: onward }
          : missing.length > 0 && !lacks.length
            ? // Somebody without a microphone goes on and types.
              { label: t("permissions.skip"), act: onward }
            : undefined
      }
      primary={
        <Button variant="primary" size="lg" disabled={missing.length > 0} onClick={onward}>
          {t("common.continue")}
        </Button>
      }
    >
      <ScreenMain layout="top" header={<ScreenHeader title={t("permissions.title")} sub={t("permissions.sub")} />}>
        {cameBack && <CameBack />}
        <div className="flex w-full flex-col rounded-panel border border-line-strong px-[18px] py-[2px] text-start">
          {ASKED.map((name) => (
            <PermissionRow key={name} name={name} icon={ICONS[name]} why={t(`permissions.why_${name}` as Key)} next={name === next} silent={!!at && name !== at} long={long} row={rows[name]} onRequest={() => ask(name)} />
          ))}
        </div>
        <ul className={`${long ? "hidden" : told ? "[@media(max-height:600px)]:hidden" : ""} m-0 mt-[16px] flex w-full list-none flex-col gap-[6px] p-0 ps-[20px] text-start text-small text-ink-2 [@media(max-height:600px)]:mt-[8px] [@media(max-height:600px)]:gap-[2px]`}>
          {(["only", "stop", "asks"] as const).map((promise) => (
            <li key={promise} className="flex items-center gap-[9px]">
              <svg aria-hidden="true" width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.6" strokeLinecap="round" strokeLinejoin="round" className="shrink-0 text-moss">
                <path d="M4 12.5l5 5L20 6.5" />
              </svg>
              {t(`setup.promise_${promise}`)}
            </li>
          ))}
        </ul>
      </ScreenMain>
    </OnboardingShell>
  );
};
