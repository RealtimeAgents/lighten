// Where the models come from (`models.sources`): the ChatGPT plan, each provider's key and the
// user's own servers. A row says whether it is there, how many models it gives and how it is paid;
// what is not there says where to get it. A key is never shown again once it is kept.
import React, { useState } from "react";
import { bridge } from "../host";
import { dotted, t } from "../i18n";
import { setSignIn, signInTrouble, startSignIn, useSignIn } from "../signIn";
import { SignInSteps } from "../SignInSteps";
import { TroubleNote } from "../TroubleNote";
import { freeWords, KeyField } from "../KeyField";
import type { Tried } from "../trouble";
import { Button, Spinner } from "../ui";
import { OwnModels } from "./OwnModels";
import { useSettingsApp } from "./app";
import type { Account } from "./state";
import { Good, SettingRow, SettingsGroup, words } from "./ui";
import { useTest } from "./useTest";
import { useEscape } from "./escape";

/** An account, a provider or a server there can be. */
export interface Source {
  id: string;
  title: string;
  /** Whose models it has; null where they are many companies'. */
  company: string | null;
  how: "sign_in" | "key" | "server";
  there: boolean;
  /** Where a key is made; null where none is needed. */
  key_page: string | null;
  info: string | null;
  /** How many of its models can do some work here; null when nobody knows. */
  gives: number | null;
  pays: "plan" | "use" | "free";
  /** For a plan that says how much of it is left, and of what, in words: "week". */
  plan: { title: string; left: number; of: string } | null;
  /** When its own list was read, in seconds since 1970; null when the app only knows some by itself. */
  asked: number | null;
  /** Why its list could not be read. */
  problem: string | null;
}

/** "Pro plan · 6 models · 25 % of the week left". */
const lineOf = ({ gives, pays, plan }: Source) =>
  dotted(
    // The provider writes it small: "pro".
    plan && t("sources.plan", { title: plan.title.charAt(0).toUpperCase() + plan.title.slice(1) }),
    gives !== null && t("sources.gives", { count: gives }),
    plan ? t("sources.left", { percent: Math.round(plan.left * 100), of: plan.of }) : pays !== "plan" && t(`sources.pays_${pays}`),
  );

/** The row of what is there: what it gives; behind "Change…", what can be done with it. */
const There: React.FC<{ source: Source; mark: string; reload: () => Promise<void>; actions: React.ReactNode; below?: React.ReactNode; said?: React.ReactNode; problem?: string | null }> = ({ source, mark, reload, actions, below, said, problem }) => {
  const [open, setOpen] = useState(false);
  useEscape(open, () => setOpen(false));
  const [asking, setAsking] = useState(false);
  // What went wrong is the source's own `problem` then.
  const ask = async () => {
    setAsking(true);
    await bridge.call("models.ask", { source: source.id }).catch(() => {});
    await reload();
    setAsking(false);
  };
  const test = useTest(source.id as Account, { account: source.id }, { name: source.title, by: source.how === "sign_in" ? "plan" : "key" });
  return (
    <SettingRow
      id={`source-${source.id}`}
      title={source.title}
      line={lineOf(source)}
      problem={problem ?? source.problem}
      below={
        <>
          {said}
          {open && (
            <>
              {below ?? (
                <div className="flex flex-wrap gap-2">
                  {test.button}
                  <Button variant="outline" disabled={asking} onClick={ask}>
                    {t("sources.ask")}
                  </Button>
                  {actions}
                </div>
              )}
              {test.said}
            </>
          )}
        </>
      }
    >
      <Good>{mark}</Good>
      <Button variant="outline" aria-expanded={open} aria-label={t("common.change_it", { name: source.title })} onClick={() => setOpen(!open)}>
        {t(open ? "common.done" : "common.change_more")}
      </Button>
    </SettingRow>
  );
};

const KeyRow: React.FC<{ source: Source; reload: () => Promise<void> }> = ({ source, reload }) => {
  const { config, store, refresh } = useSettingsApp();
  const [typing, setTyping] = useState(false);
  /** Of a key without billing that was typed just now: which model it got, and why. */
  const [free, setFree] = useState("");
  useEscape(typing, () => setTyping(false));
  const saved = async (of: string, tried: Tried | null) => {
    if (tried?.free) await bridge.call("config.addModel", { provider: of, free: true });
    setFree(tried ? freeWords(tried) : "");
    setTyping(false);
    store.getState().tested(source.id as Account, null);
    await Promise.all([refresh(), reload()]);
  };
  const field = typing && <KeyField keys={config} only={source.id} onKept={saved} onCancel={() => setTyping(false)} />;
  if (source.there)
    return (
      <There
        source={source}
        mark={t("sources.has_key")}
        reload={reload}
        below={field || undefined}
        said={
          free && (
            <p role="status" className="m-0 text-small leading-[19px]">
              {free}
            </p>
          )
        }
        actions={
          <Button variant="outline" onClick={() => setTyping(true)}>
            {t("sources.other_key")}
          </Button>
        }
      />
    );
  return (
    <SettingRow id={`source-${source.id}`} title={source.title} line={source.info} below={field}>
      {!typing && (
        <Button variant="outline" aria-label={t("sources.enter_key_for", { name: source.title })} onClick={() => setTyping(true)}>
          {t("sources.enter_key")}
        </Button>
      )}
    </SettingRow>
  );
};

const SignInRow: React.FC<{ source: Source; reload: () => Promise<void> }> = ({ source, reload }) => {
  const { store, refresh } = useSettingsApp();
  const signIn = useSignIn();
  const [problem, setProblem] = useState<string | null>(null);
  const signOut = async () => {
    setSignIn({ state: "signing_out" });
    setProblem(null);
    try {
      await bridge.call("chatgpt.signOut");
      setSignIn({ state: "idle" });
      store.getState().tested("chatgpt", null);
      await Promise.all([refresh(), reload()]);
    } catch (e) {
      setSignIn({ state: "idle" });
      setProblem(words(e));
    }
  };
  if (source.there)
    return (
      <There
        source={source}
        mark={t("sign_in.signed_in")}
        reload={reload}
        problem={problem}
        actions={
          <Button variant="outline" disabled={signIn.state === "signing_out"} onClick={signOut}>
            {t("sign_in.sign_out")}
          </Button>
        }
      />
    );
  return (
    <SettingRow
      id={`source-${source.id}`}
      title={source.title}
      line={source.info}
      below={
        signIn.state === "code" ? (
          <SignInSteps at={signIn} />
        ) : (
          signIn.state === "failed" && <TroubleNote trouble={signInTrouble(signIn)} button={t("trouble.new_code")} onWay={() => void startSignIn()} />
        )
      }
    >
      {signIn.state === "starting" && <Spinner />}
      {signIn.state !== "code" && (
        <Button disabled={signIn.state === "starting"} onClick={startSignIn}>
          {t("sign_in.sign_in")}
        </Button>
      )}
    </SettingRow>
  );
};

export const Sources: React.FC<{ sources: Source[]; reload: () => Promise<void> }> = ({ sources, reload }) => (
  <SettingsGroup id="sources" title={t("sources.title")}>
    {sources
      .filter((source) => source.how !== "server")
      .map((source) => (source.how === "sign_in" ? <SignInRow key={source.id} source={source} reload={reload} /> : <KeyRow key={source.id} source={source} reload={reload} />))}
    <OwnModels />
  </SettingsGroup>
);
