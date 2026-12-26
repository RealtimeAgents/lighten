// What the records have of one task, for somebody who is to find out what went wrong: the user reads all of
// it first, in words (records.ts) or as the file has it, names what is to be blacked out, and then has it as
// a file beside the records, shown in the Finder or the Explorer. It goes to nobody from here. On a task's
// page in History.
import React, { useEffect, useMemo, useRef, useState } from "react";
import { bridge } from "../host";
import { numeral, t } from "../i18n";
import { Button } from "../ui";
import { visible } from "../visible";
import { useEscape } from "./escape";
import { readRecords } from "./records";
import { fieldClass, Link, SettingRow, words } from "./ui";

const Part: React.FC<{ title: string; children: React.ReactNode }> = ({ title, children }) => (
  <section className="flex flex-col gap-1">
    <h4 className="m-0 text-small font-semibold">{title}</h4>
    {children}
  </section>
);

/** The records in words. */
const InWords: React.FC<{ text: string }> = ({ text }) => {
  const { did, windows, screen, rest } = useMemo(() => readRecords(text), [text]);
  return (
    <>
      <Part title={t("give.did")}>
        <ol className="m-0 flex list-none flex-col gap-1 p-0">
          {did.map(({ at_s, text, came }, i) => (
            <li key={i} className="grid grid-cols-[1fr_auto] items-baseline gap-x-3">
              <span className="min-w-0 whitespace-pre-line wrap-anywhere">
                {visible(text)}
                {came && <span className="text-ink-2"> · {visible(came)}</span>}
              </span>
              <span className="text-label text-ink-3 tabular-nums">+{t("time.seconds", { s: numeral(at_s, 1) })}</span>
            </li>
          ))}
        </ol>
      </Part>
      {windows.length + screen.length > 0 && (
        <Part title={t("give.screen")}>
          {windows.map((one) => (
            <p key={one} className="m-0 text-ink-2 wrap-anywhere">
              {visible(one)}
            </p>
          ))}
          <p className="m-0 whitespace-pre-line wrap-anywhere">{screen.map(visible).join(" · ")}</p>
        </Part>
      )}
      {rest.length > 0 && (
        <Part title={t("give.rest")}>
          {rest.map((one) => (
            <p key={one} className="m-0 whitespace-pre-line text-ink-2 wrap-anywhere">
              {visible(one)}
            </p>
          ))}
        </Part>
      )}
    </>
  );
};

/** For so long nothing more is typed before what is shown follows. */
const TYPED_MS = 300;

/** `id` is the task's in `history.list`. */
export const GiveRecords: React.FC<{ id: string }> = ({ id }) => {
  /** What the file will have, while it is looked at. */
  const [shown, setShown] = useState<string | null>(null);
  // Words and names, with commas between; `hidden` are those that what is shown has blacked out.
  const [hide, setHide] = useState("");
  const [hidden, setHidden] = useState("");
  const [given, setGiven] = useState(false);
  const [asFile, setAsFile] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  useEscape(shown !== null, () => setShown(null));
  const run = async (what: () => Promise<void>) => {
    try {
      await what();
      setProblem(null);
    } catch (e) {
      setProblem(words(e));
    }
  };
  const read = async (hide: string) => (await bridge.call<{ text: string }>("history.text", { id, hide })).text;
  const look = () =>
    run(async () => {
      setShown(await read(""));
      setHide("");
      setHidden("");
      setGiven(false);
      setAsFile(false);
    });
  // What is shown is what the file will have. An answer that comes after a later word was typed is none.
  const newest = useRef("");
  newest.current = hide;
  const looking = shown !== null;
  useEffect(() => {
    if (!looking || hide === hidden) return;
    const typed = setTimeout(
      () =>
        void run(async () => {
          const text = await read(hide);
          if (newest.current !== hide) return;
          setShown((shown) => shown && text);
          setHidden(hide);
          setGiven(false);
        }),
      TYPED_MS,
    );
    return () => clearTimeout(typed);
  }, [looking, hide, hidden]);
  const give = () =>
    run(async () => {
      await bridge.call("history.give", { id, hide });
      setGiven(true);
    });
  return (
    <SettingRow
      id="give"
      title={t("give.title")}
      line={t("give.line")}
      problem={problem}
      below={
        shown !== null && (
          <div className="flex flex-col gap-3">
            <p className="m-0 text-small leading-[19px] text-ink-2">{t("give.holds")}</p>
            <div
              data-testid="records"
              role="region"
              tabIndex={0}
              aria-label={t("give.records")}
              className="flex max-h-[320px] flex-col gap-4 overflow-auto rounded-md border border-line-strong bg-wash p-3 text-small leading-[19px] select-text"
            >
              {asFile ? <pre className="m-0 font-mono text-label leading-[18px] whitespace-pre-wrap wrap-anywhere">{shown}</pre> : <InWords text={shown} />}
            </div>
            <Link onClick={() => setAsFile(!asFile)} className="self-start text-small">
              {t(asFile ? "give.in_words" : "give.as_file")}
            </Link>
            <label className="flex flex-col gap-1 text-small">
              {t("give.hide")}
              <input value={hide} onChange={(e) => setHide(e.target.value)} placeholder={t("give.hide_example")} spellCheck={false} className={`${fieldClass} w-full`} />
              <span className="leading-[19px] text-ink-2">{t("give.hide_line")}</span>
            </label>
            <div className="flex flex-wrap items-center justify-end gap-2">
              {given && (
                <span role="status" className="me-auto text-small text-ink-2">
                  {t("give.given")}
                </span>
              )}
              <Button variant="outline" onClick={() => setShown(null)}>
                {t(given ? "common.close" : "common.cancel")}
              </Button>
              {/* Not before what it will have was shown. */}
              <Button disabled={hide !== hidden} onClick={() => void give()}>
                {t("give.file")}
              </Button>
            </div>
          </div>
        )
      }
    >
      {shown === null && (
        <Button variant="outline" onClick={() => void look()}>
          {t("give.look")}
        </Button>
      )}
    </SettingRow>
  );
};
