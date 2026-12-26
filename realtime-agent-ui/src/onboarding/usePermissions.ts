// Check, ask, then poll until granted; the app answers for the system (`permissions.*`). Some take the
// app to open again (reopening.ts).
import { useCallback, useEffect, useRef, useState } from "react";
import { bridge } from "../host";
import { system } from "../system";
import { readAccess } from "./access";
import { reopening, type IsOn } from "./reopening";

export type PermissionName = "screen_recording" | "accessibility" | "microphone" | "speech_recognition";
type SystemState = "granted" | "not_granted" | "some_apps" | "after_reopening" | "denied";
/** `reopening`: it is on, and the app opens again to see it. `reopen`: it cannot do so by itself now, and the
 *  user has the button for it. */
export type PermissionStatus = "checking" | "needed" | "waiting" | "reopening" | "reopen" | "granted";

/** No answer seen this long after asking: offer the button again. */
const WAITING_TIMEOUT_MS = 15_000;

export interface PermissionRow {
  status: PermissionStatus;
  /** Asked once already, or refused before: asking again opens System Settings instead. */
  asked: boolean;
  /** The system's own question is up: it was asked for the first time. */
  asking: boolean;
  /** It was given for some apps alone, with which the app can click nowhere else. */
  some: boolean;
}

export interface Permissions {
  rows: Record<PermissionName, PermissionRow>;
  /** The first check is done. */
  checked: boolean;
  /** Something the app cannot work without was missing at the first check. */
  needed: boolean;
  /** Something the setup asks for was: that, or the microphone. */
  asks: boolean;
  request: (name: PermissionName) => Promise<void>;
}

/** What the app cannot work without. */
export const REQUIRED: PermissionName[] = ["accessibility", "screen_recording"];
/** What the setup asks for, in its order. */
export const ASKED: readonly PermissionName[] = system.asks;
const NAMES: PermissionName[] = [...REQUIRED, "microphone", "speech_recognition"];

const start = (): Record<PermissionName, PermissionRow> =>
  Object.fromEntries(NAMES.map((n) => [n, { status: "checking", asked: false, asking: false, some: false }])) as Record<PermissionName, PermissionRow>;

/** Whether the system tells that its question was answered with no: of these it does. */
const TOLD: PermissionName[] = ["microphone", "speech_recognition"];

/** `inSetup`: nothing is at work yet that would go with the app when it opens again. */
export const usePermissions = (inSetup = false): Permissions => {
  const [rows, setRows] = useState(start);
  const [missing, setMissing] = useState<PermissionName[]>([]);
  const [checked, setChecked] = useState(false);
  /** Since these were seen to be on for an app that has to open again to see it. */
  const isOn = useRef<(IsOn & { names: string }) | null>(null);
  const latest = useRef(rows);
  latest.current = rows;

  const read = useCallback(async () => {
    const now = await bridge.call<Record<PermissionName, SystemState>>("permissions.get");
    let turnedOn: PermissionStatus = "reopening";
    const on = NAMES.filter((n) => now[n] === "after_reopening");
    if (on.length) {
      const at = Date.now();
      // One more: macOS asks anew.
      if (isOn.current?.names !== on.join()) isOn.current = { names: on.join(), since: at, back: null, told: null };
      const asks = TOLD.some((n) => latest.current[n].asking && now[n] === "not_granted");
      // Without those it cannot work without, there is no task either.
      const works = !inSetup && !on.some((n) => REQUIRED.includes(n));
      const what = reopening(isOn.current, at, asks || works);
      if (what === "button") turnedOn = "reopen";
      if (what === "reopen") {
        isOn.current.told = at;
        // Why it did not is the system's: what helps is to try again.
        bridge.call("app.relaunch").catch(() => {});
      }
    } else isOn.current = null;
    setRows((was) => {
      const next = { ...was };
      for (const n of NAMES) {
        const s = now[n];
        const row = was[n];
        const asked = row.asked || s === "denied";
        const still = row.status === "waiting";
        const some = s === "some_apps";
        next[n] =
          s === "granted"
            ? { status: "granted", asked, asking: false, some }
            : s === "after_reopening"
              ? { status: turnedOn, asked: true, asking: false, some }
              : // The answer to the system's question was no: what is to be done now is another thing.
                row.asking && s === "denied"
                ? { status: "needed", asked, asking: false, some }
                : // So it is when it was given for some apps while it was waited for.
                  still && (row.some || !some)
                  ? { ...row, asked, some }
                  : { status: "needed", asked: asked && !some, asking: false, some };
      }
      return next;
    });
    return now;
  }, [inSetup]);

  // The first check: decides whether the Permissions step is part of the flow.
  useEffect(() => {
    void Promise.all([read(), readAccess()]).then(([now]) => {
      setMissing(ASKED.filter((n) => now[n] !== "granted"));
      setChecked(true);
    });
  }, [read]);

  /** Nothing came of what was asked for (away in System Settings, or the question was dismissed): ask again.
   * A question of which the system tells the answer is up until it has. */
  const askAgain = useCallback(
    () =>
      setRows((was) => {
        const late = ({ status, asking }: PermissionRow, n: PermissionName) => status === "waiting" && !(asking && TOLD.includes(n));
        return Object.fromEntries(NAMES.map((n) => [n, late(was[n], n) ? { ...was[n], status: "needed", asking: false } : was[n]])) as typeof was;
      }),
    [],
  );

  // Until it is there, however long the user takes to find the switch.
  const watched = NAMES.some((n) => (rows[n].asked || rows[n].some) && rows[n].status !== "granted");
  useEffect(() => {
    if (!watched) return;
    const polling = setInterval(read, 1000);
    return () => clearInterval(polling);
  }, [watched, read]);
  // Back at the page: one turned on or off without it is seen, and what was asked for in vain can be asked
  // for again at once.
  useEffect(() => {
    const back = async () => {
      if (isOn.current) isOn.current.back ??= Date.now();
      await read();
      askAgain();
    };
    window.addEventListener("focus", back);
    return () => window.removeEventListener("focus", back);
  }, [read, askAgain]);

  const waiting = NAMES.filter((n) => rows[n].status === "waiting").join();
  useEffect(() => {
    if (!waiting) return;
    const timer = setTimeout(askAgain, WAITING_TIMEOUT_MS);
    return () => clearTimeout(timer);
  }, [waiting, askAgain]);

  const request = async (name: PermissionName) => {
    const { asked } = rows[name];
    await bridge.call(asked ? "permissions.openSettings" : "permissions.request", { name });
    setRows((was) => ({ ...was, [name]: { status: "waiting", asked: true, asking: !asked, some: was[name].some } }));
  };

  return { rows, checked, needed: REQUIRED.some((n) => missing.includes(n)), asks: missing.length > 0, request };
};
