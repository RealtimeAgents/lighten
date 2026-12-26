// The last step: how he is called from now on, and one thing to try at once, for real: said with the talk
// key, or with a press of the button. It is the app's first task, on the user's own desktop, once the
// setup is closed. Whoever stands on the user's screen from then on comes in here, beside the window, and says so
// (`setup.greet`, docs/code/bridge.md).
import React, { useEffect, useRef, useState } from "react";
import { bridge } from "../../host";
import { Button, Switch, TextLink, WarnMark } from "../../ui";
import { keyLabels, Keycaps } from "../../keys";
import { spaced, t, wordFor } from "../../i18n";
import { system } from "../../system";
import { OnboardingShell, ScreenHeader, ScreenMain } from "../OnboardingShell";
import { useApp, useOnboarding } from "../app";
import type { Permissions } from "../usePermissions";
import { Bolt } from "../../Mark";
import { startDownload, useDownload, type SpeechModel } from "../speech";
import { downloadWords, wayOn } from "../../voice/VoiceChoices";
import { TryVoice } from "../../voice/TryVoice";
import { useWorking, words } from "./Model";

/** How to call him: a picture or keys, what for, and a line. */
const Row: React.FC<{ title: string; line: React.ReactNode; children: React.ReactNode }> = ({ title, line, children }) => (
  <div className="col-span-2 grid min-h-[40px] grid-cols-subgrid items-center border-t border-line py-[5px] text-small leading-[1.4] first:border-t-0 [@media(max-height:600px)]:min-h-[34px] [@media(max-height:600px)]:py-[3px]">
    <span className="flex justify-start">{children}</span>
    <span className="min-w-0">
      <b className="font-[650]">{title}</b>
      <span className="ms-[10px] text-ink-2">{line}</span>
    </span>
  </div>
);

interface DoneProps {
  progress: { index: number; count: number };
  permissions: Permissions;
  /** The speech model that is set, while it downloads and after. */
  model: SpeechModel | undefined;
  onBack: () => void;
  /** Closes the setup; `task` is the first thing to do then. */
  onDone: (task?: string) => Promise<void>;
}

export const Done: React.FC<DoneProps> = ({ progress, permissions, model, onBack, onDone }) => {
  const { config } = useApp();
  const { atLogin, greeted, set } = useOnboarding((s) => s);
  const [finishing, setFinishing] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const download = useDownload(model);
  /** Whether it opens at login now; it is only changed when the user says so here. */
  const [opensNow, setOpensNow] = useState(false);
  useEffect(() => void bridge.call<{ on: boolean }>("login.get").then((login) => setOpensNow(login.on)), []);
  const opens = atLogin ?? opensNow;
  const voice = config.voice.engine !== "off";
  /** Nothing can do a task yet: the page shows what there would be, and leads to an account. */
  const lacksAccount = useWorking() === null;
  /** One can be heard: the microphone is there, and so is what writes the words down. */
  const hears = voice && permissions.rows.microphone.status === "granted";
  const talks = hears && !lacksAccount && (!model || download.state === "ready");
  /** The browser to try it with: null until it is known, and where there is none known by its name. */
  const [browser, setBrowser] = useState<string | null>(null);
  useEffect(() => void bridge.call<{ name: string | null }>("browser.name").then(({ name }) => setBrowser(name)), []);
  const task = spaced(t("first_tasks.search", { browser: browser === null ? t("browsers.any") : (wordFor("browsers", browser) ?? browser) }));
  const keys = (binding: string) => keyLabels(binding).join(system.joint);

  const finish = async (task?: string) => {
    if (finishing) return;
    setFinishing(true);
    await onDone(task).catch((e) => setProblem(words(e)));
    setFinishing(false);
  };

  // They come in once, when there is something to be glad of.
  const greets = !lacksAccount && !greeted;
  useEffect(() => {
    if (!greets) return;
    set({ greeted: true });
    // A shell that has nobody to show has no answer to it.
    bridge.call("setup.greet").catch(() => {});
  }, [greets]);
  // A press on them there: the user wants to begin.
  const begin = useRef(finish);
  begin.current = finish;
  useEffect(() => bridge.on("setup.begin", () => void begin.current()), []);

  /** What talking to him still waits for, beside the keys for it. */
  const talkLine = () => {
    const way = model && wayOn(download, model.id);
    const link = way && <TextLink onClick={way.act}>{way.label}</TextLink>;
    if ((download.state === "failed" || download.state === "stopped") && model)
      return (
        <span className={download.state === "failed" ? "text-warning" : ""}>
          {downloadWords(download, model.size_mb)} {link}
        </span>
      );
    if (download.state === "none" && model)
      return (
        <>
          {t("setup.talk_not_here")} <TextLink onClick={() => void startDownload(model.id)}>{t("setup.download")}</TextLink>
        </>
      );
    if (model && download.state !== "ready")
      return (
        <>
          <span data-testid="download-status">{t("setup.talk_soon", { progress: downloadWords(download, model.size_mb) ?? "" })}</span> {link}
        </>
      );
    return t("setup.talk_line");
  };

  /** How to try it: said, or typed, or with the button until what writes speech down is here. */
  const sub = () => {
    if (lacksAccount) return t("setup.lacks_account_sub");
    if (!hears) return t("setup.done_type", { keys: keys(config.hotkeys.start) });
    return talks ? t("setup.done_talk", { keys: keys(config.hotkeys.talk) }) : t("setup.done_soon");
  };

  /** What was left out, each with the way to turn it on. */
  const left: { id: string; line: string; act: () => void }[] = [];
  if (!voice) left.push({ id: "voice", line: t("setup.off_voice"), act: () => set({ step: "speech" }) });
  else if (permissions.rows.microphone.status !== "granted") left.push({ id: "microphone", line: t("setup.off_microphone"), act: () => void permissions.request("microphone") });

  return (
    <OnboardingShell
      progress={progress}
      onBack={onBack}
      hint={problem && <span className="text-warning">{problem}</span>}
      skip={{ label: t(lacksAccount ? "setup.later" : "setup.start_without"), act: () => void finish() }}
      primary={
        lacksAccount ? (
          <Button variant="primary" size="lg" disabled={finishing} onClick={() => set({ step: "model" })}>
            {t("setup.pick_account")}
          </Button>
        ) : (
          <Button variant="primary" size="lg" disabled={finishing} onClick={() => void finish(task)}>
            {t("setup.do_it")}
          </Button>
        )
      }
    >
      <ScreenMain align="stretch" layout="top" header={<ScreenHeader title={t(lacksAccount ? "setup.lacks_account" : "setup.done")} sub={sub()} />}>
        <div className="flex w-full flex-none flex-col items-center rounded-panel border-[1.5px] border-plum-pick bg-background-ui/6 px-[20px] py-[15px] text-center [@media(max-height:600px)]:py-[8px]" data-testid="first-task">
          <span className="text-small text-ink-2">{t(lacksAccount ? "setup.for_example" : talks ? "setup.try_saying" : "setup.try_typing")}</span>
          <b className="my-[4px] font-display text-[19px] font-[650] leading-[1.3] text-balance">{t("meta.quoted", { what: task })}</b>
          {talks ? (
            <TryVoice permissions={permissions} writes held={{ keys: config.hotkeys.talk, rest: <span className="text-ink-2">{t("setup.try_line")}</span>, heard: (text) => void finish(text) }} />
          ) : (
            <span className="flex min-h-[30px] items-center text-small text-ink-2">{t("setup.try_line")}</span>
          )}
        </div>
        <div className="mt-[14px] grid w-full flex-none grid-cols-[minmax(130px,max-content)_1fr] gap-x-[14px] rounded-panel border border-line px-[16px] py-[2px] text-start [@media(max-height:600px)]:mt-[8px]">
          {voice && (
            <Row title={t("setup.talk")} line={talkLine()}>
              <Keycaps binding={config.hotkeys.talk} />
            </Row>
          )}
          <Row title={t("setup.type")} line={t("setup.type_line")}>
            <Keycaps binding={config.hotkeys.start} />
          </Row>
          <Row title={t("setup.stop")} line={t("setup.stop_line")}>
            <Keycaps binding="escape+escape" />
          </Row>
          <Row title={t("setup.find")} line={t("setup.find_line")}>
            <span className="text-background-ui">
              <Bolt size={20} />
            </span>
          </Row>
        </div>
        <div className="mt-[8px] flex w-full flex-none items-center gap-[12px] text-start text-small">
          {left.map(({ id, line, act }) => (
            <span key={id} data-left={id} className="inline-flex items-center gap-[8px] rounded-full bg-warning-wash py-[3px] ps-[10px] pe-[12px]">
              <WarnMark />
              {line}
              <TextLink onClick={act}>{t("setup.turn_on")}</TextLink>
            </span>
          ))}
          <span className="ms-auto inline-flex items-center gap-[10px]">
            <span id="done-login" className="cursor-pointer" onClick={() => set({ atLogin: !opens })}>
              {t("setup.login")}
            </span>
            <Switch checked={opens} onChange={(on) => set({ atLogin: on })} ariaLabelledBy="done-login" />
          </span>
        </div>
      </ScreenMain>
    </OnboardingShell>
  );
};
