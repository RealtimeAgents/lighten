// Say a few words, and see that it hears: bars that move with the voice at once, and the words
// themselves where a recogniser is there to write them (`voice.try`, docs/code/bridge.md). Which of three
// things went wrong is told apart: no sound came, sound came but no words, or it could not listen at
// all. Where the microphone is at fault the others are there to choose from; where the words took long,
// the faster model is.
import React, { useEffect, useRef, useState } from "react";
import { BridgeError } from "../bridge";
import { bridge } from "../host";
import { t } from "../i18n";
import { bindingOf } from "../keys";
import type { Permissions } from "../onboarding/usePermissions";
import { DoneMark, Spinner, WarnMark } from "../ui";
import { FasterModel } from "./FasterModel";
import { OtherMicrophones, useMicrophones } from "./Microphones";

/** What `voice.heard` says. */
type Heard = { state: "level"; level: number } | { state: "words"; text: string } | { state: "text"; text: string } | { state: "nothing" } | { state: "failed"; detail: string };

type Now =
  | { state: "rest" }
  /** The system asks whether the app may hear. */
  | { state: "asking" }
  /** What it is heard with is being got ready: the microphone is still shut. */
  | { state: "opening" }
  | { state: "listening"; words: string }
  | { state: "writing" }
  | { state: "heard"; text: string; waited: number }
  /** It hears, and nothing can write yet what it hears. */
  | { state: "hears" }
  | { state: "silent" }
  | { state: "no_words" }
  | { state: "failed"; detail: string };

/** So long the words stand there before they are done. */
const READ_MS = 1000;
const BARS = 22;
/** From here on it is a voice and not the room. */
const VOICE = 0.06;
/** So long it listens by itself. */
const MOST_MS = 8000;

const Mic = () => (
  <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" aria-hidden="true">
    <rect x="9" y="3" width="6" height="11" rx="3" />
    <path d="M5 11a7 7 0 0 0 14 0M12 18v3" />
  </svg>
);

interface TryVoiceProps {
  permissions: Permissions;
  /** A recogniser is there to write the words down. */
  writes: boolean;
  /** Before it listens: what it is to be heard with is set. */
  before?: () => Promise<void>;
  /** Held with the talk key in place of a button, as it is from then on: until it is pressed `rest` stands
   * there, and `heard` gets what was said. */
  held?: { keys: string; rest: React.ReactNode; heard: (text: string) => void };
}

export const TryVoice: React.FC<TryVoiceProps> = ({ permissions, writes, before, held }) => {
  const [now, setNow] = useState<Now>({ state: "rest" });
  const [levels, setLevels] = useState<number[]>([]);
  const loudest = useRef(0);
  /** When they were done speaking. */
  const doneAt = useRef(0);
  /** Counts what the user did last: a microphone that they stopped, or left, before it was open stays shut. */
  const turn = useRef(0);
  const microphone = permissions.rows.microphone.status;

  useEffect(
    () =>
      bridge.on<Heard>("voice.heard", (heard) => {
        if (heard.state === "level") {
          loudest.current = Math.max(loudest.current, heard.level);
          return setLevels((was) => [...was, heard.level].slice(-BARS));
        }
        setNow((was) => {
          if (was.state !== "listening" && was.state !== "writing") return was;
          if (heard.state === "words") return was.state === "listening" ? { state: "listening", words: heard.text } : was;
          if (heard.state === "text") return { state: "heard", text: heard.text, waited: performance.now() - doneAt.current };
          if (heard.state === "failed") return { state: "failed", detail: heard.detail };
          return loudest.current < VOICE ? { state: "silent" } : { state: writes ? "no_words" : "hears" };
        });
      }),
    [writes],
  );
  // Nobody listens on when the user has gone on.
  useEffect(
    () => () => {
      turn.current++;
      void bridge.call("voice.try", { on: false }).catch(() => {});
    },
    [],
  );

  const listen = async () => {
    const mine = ++turn.current;
    setLevels([]);
    loudest.current = 0;
    setNow({ state: "opening" });
    try {
      await before?.();
      if (mine !== turn.current) return;
      const { stopped } = await bridge.call<{ stopped?: boolean }>("voice.try", { on: true, words: writes });
      if (mine === turn.current && !stopped) setNow({ state: "listening", words: "" });
    } catch (e) {
      if (mine === turn.current) setNow({ state: "failed", detail: e instanceof BridgeError ? e.message : String(e) });
    }
  };
  const stop = () => {
    turn.current++;
    doneAt.current = performance.now();
    setNow({ state: now.state === "opening" ? "rest" : "writing" });
    void bridge.call("voice.try", { on: false });
  };
  useEffect(() => {
    if (now.state !== "listening") return;
    const timer = setTimeout(stop, MOST_MS);
    return () => clearTimeout(timer);
  }, [now.state]);
  // Allowed: it listens, without a second press.
  useEffect(() => {
    if (now.state === "asking" && microphone === "granted") void listen();
  }, [now.state, microphone]);

  const on = now.state === "opening" || now.state === "listening";
  const microphones = useMicrophones(now.state === "silent" || now.state === "failed");
  const inUse = microphones?.find((one) => one.in_use);
  const press = () => {
    if (on) return stop();
    if (microphone === "granted") return void listen();
    setNow({ state: "asking" });
    void permissions.request("microphone");
  };

  useEffect(() => {
    if (!held) return;
    const down = (e: KeyboardEvent) => {
      if (bindingOf(e).binding !== held.keys) return;
      // The key is not for what has the focus.
      e.preventDefault();
      if (!e.repeat && !on && now.state !== "writing") void listen();
    };
    const up = () => on && stop();
    window.addEventListener("keydown", down);
    window.addEventListener("keyup", up);
    return () => {
      window.removeEventListener("keydown", down);
      window.removeEventListener("keyup", up);
    };
  });
  const words = held && now.state === "heard" ? now.text : null;
  useEffect(() => {
    if (words === null) return;
    const timer = setTimeout(() => held!.heard(words), READ_MS);
    return () => clearTimeout(timer);
  }, [words]);

  const says = (): React.ReactNode => {
    switch (now.state) {
      case "rest":
        return held?.rest ?? t("try_voice.say");
      case "asking":
        return t(permissions.rows.microphone.asking ? "system.asks_to_hear" : "system.turn_on");
      case "opening":
        return t("try_voice.opening");
      case "listening":
        return now.words || t("try_voice.listening");
      case "writing":
        return t("try_voice.writing");
      case "heard":
        return (
          <span className="inline-flex min-w-0 items-start gap-[8px]">
            <span className="mt-[2px]">
              <DoneMark />
            </span>
            {t("try_voice.heard", { text: now.text })}
          </span>
        );
      case "hears":
        return (
          <span className="inline-flex items-start gap-[8px]">
            <span className="mt-[2px]">
              <DoneMark />
            </span>
            {t("try_voice.hears")}
          </span>
        );
      default:
        return (
          <span className="inline-flex items-start gap-[8px]">
            <span className="mt-[2px]">
              <WarnMark />
            </span>
            {now.state === "failed" ? now.detail : now.state === "no_words" ? t("try_voice.no_words") : inUse ? t("try_voice.no_sound_from", { name: inUse.name }) : t("try_voice.no_sound")}
          </span>
        );
    }
  };
  const bars = (
    <span aria-hidden="true" data-testid="bars" className={`flex h-[30px] ${held ? "w-[90px]" : "w-[130px]"} shrink-0 items-center justify-end gap-[3px] overflow-hidden`}>
      {Array.from({ length: BARS }, (_, i) => {
        const level = levels[levels.length - BARS + i] ?? 0;
        return <i key={i} className={`w-[3px] rounded-full transition-[height] duration-100 ${on && level >= VOICE ? "bg-background-ui" : "bg-line-strong"}`} style={{ height: `${Math.max(3, Math.min(30, level * 60))}px` }} />;
      })}
    </span>
  );
  /** Where the microphone is at fault. With a key that is held, the next press of it tries the other one. */
  const others = microphones && (now.state === "silent" || !inUse) && <OtherMicrophones all={microphones} onChosen={() => (held ? setNow({ state: "rest" }) : void listen())} />;
  if (held)
    return (
      <div data-testid="try-voice" className="flex flex-col items-center gap-[6px]">
        <div role="status" className="flex min-h-[30px] items-center justify-center gap-[12px] text-small leading-[1.45] text-pretty wrap-anywhere">
          {says()}
          {on && bars}
        </div>
        {others}
      </div>
    );
  return (
    <div data-testid="try-voice" className="flex w-full flex-col gap-[8px] rounded-card bg-wash px-[16px] py-[12px] text-start [@media(max-height:600px)]:py-[6px]">
      <div className="flex w-full items-center gap-[14px]">
        <button
          type="button"
          onClick={press}
          disabled={now.state === "writing"}
          aria-label={t(on ? "try_voice.stop" : "try_voice.start")}
          className={`grid size-[44px] shrink-0 cursor-pointer place-items-center rounded-full border focus:outline-none focus-visible:ring-2 focus-visible:ring-logo-primary ${on ? "border-background-ui bg-background text-background-ui" : "border-background-ui bg-background text-background-ui hover:bg-wash"}`}
        >
          {["opening", "writing", "asking"].includes(now.state) ? <Spinner /> : on ? <span aria-hidden="true" className="size-[14px] rounded-[3px] bg-current" /> : <Mic />}
        </button>
        <span role="status" className="min-w-0 flex-1 text-small leading-[1.45] text-pretty wrap-anywhere">
          {says()}
        </span>
        {bars}
      </div>
      {others}
      {now.state === "heard" && <FasterModel waited={now.waited} />}
    </div>
  );
};
