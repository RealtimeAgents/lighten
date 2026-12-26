// Step 3: whose model does the work. "Use ChatGPT" is first and large, with its sign-in inside: most people
// have an account already, and a key is a word they never met. The two other ways, a key and a custom
// server, are small beside it and have a page of their own each, as has the way for whoever has none of
// the three. What is there has a tick, and with one of them that works the setup goes on. The first that works
// does the work; one that is added after it is only kept, with "Use this one" beside it: whose account pays
// is nothing that changes by itself.
import React, { useEffect, useRef, useState } from "react";
import { Button, DoneMark, Spinner, TextLink } from "../../ui";
import { system } from "../../system";
import { CameBack, OnboardingShell, ScreenHeader, ScreenMain } from "../OnboardingShell";
import { useApp, useOnboarding } from "../app";
import type { ModelWay, Provider } from "../store";
import { bridge } from "../../host";
import { sentences, t } from "../../i18n";
import { freeWords, KeyForm, useKey } from "../../KeyField";
import { onSignedIn, signInTrouble, startSignIn, useSignIn } from "../../signIn";
import { SignInSteps } from "../../SignInSteps";
import { BridgeError } from "../../bridge";
import { TroubleNote } from "../../TroubleNote";
import { troubleOf, type Tried, type Trouble } from "../../trouble";
import { WebAddress } from "../../WebAddress";
import { systemName } from "../access";
import costs from "../costs.json";
import { OwnServer } from "../OwnServer";
import { ASKED, type PermissionName } from "../usePermissions";

/** What failed, in the app's words. */
export const words = (error: unknown) => (error instanceof BridgeError ? error.message : String(error));

export interface ModelProps {
  progress: { index: number; count: number };
  onBack: () => void;
  onContinue: () => void;
}

export const Model: React.FC<ModelProps> = (props) => {
  const way = useOnboarding((s) => s.model);
  const set = useOnboarding((s) => s.set);
  // From a page of its own one comes back to all of them, and sees what is there now.
  const back = () => set({ model: null });
  if (way === "key") return <WithKey {...props} onBack={back} onContinue={back} />;
  if (way === "server") return <OwnServer {...props} onBack={back} onContinue={back} />;
  if (way === "none") return <WithNone {...props} onBack={back} onContinue={() => (back(), props.onContinue())} />;
  return <Ways {...props} />;
};

/** What does the work now and can: a model by its title, with whose account it goes; null where there is none yet. */
export const useWorking = (): string | null => {
  const { provider, model, signed_in, key_kinds } = useApp().config;
  // One on a server of the user's own.
  if (!provider || !model) return model;
  if (!signed_in[provider]) return null;
  const account = provider === "chatgpt" ? t("sources.plan", { title: "ChatGPT" }) : t("keys.of", { name: key_kinds[provider].title });
  return t("setup.with_account", { name: model, account });
};

/** What was added before, each with a way to have it do the work; the one that does says so. */
export const Added: React.FC<{ all: { title: string; working: boolean; use: () => void }[] }> = ({ all }) =>
  all.length > 0 && (
    <ul data-testid="added" className="m-0 flex w-full list-none flex-wrap gap-x-[22px] gap-y-[4px] p-0 text-start text-small">
      {all.map(({ title, working, use }) => (
        <li key={title} className="flex items-center gap-[7px]">
          <DoneMark />
          <b className="font-semibold wrap-anywhere">{title}</b>
          {working ? <span className="text-ink-2">{t("storage.used")}</span> : <TextLink onClick={use}>{t("setup.use_it")}</TextLink>}
        </li>
      ))}
    </ul>
  );

/** A way that has a page of its own: what it is in a few words, and a tick once it is there. */
const Small: React.FC<{ way: ModelWay; title: string; line: string; there: boolean; onChoose: () => void }> = ({ way, title, line, there, onChoose }) => (
  <button
    type="button"
    data-card={way}
    onClick={onChoose}
    className="flex w-full min-w-0 flex-1 cursor-pointer items-center gap-[12px] rounded-card border-[1.5px] border-line-strong bg-background px-[16px] py-[10px] text-start outline-none hover:border-ink-2 hover:bg-wash focus-visible:ring-2 focus-visible:ring-logo-primary"
  >
    <span className="min-w-0 flex-1">
      <b className="block text-body font-[650] leading-[1.35]">{title}</b>
      <span className="block text-small leading-[1.4] text-pretty text-ink-2">{line}</span>
    </span>
    {there ? (
      <span role="img" aria-label={t("setup.there")} className="grid shrink-0">
        <DoneMark />
      </span>
    ) : (
      <span aria-hidden="true" className="size-[8px] shrink-0 -rotate-45 border-e-2 border-b-2 border-ink-2" />
    )}
  </button>
);

/** The permissions there are, by the names the page of them has. */
const useGiven = (wanted: boolean): string[] => {
  const [given, setGiven] = useState<string[]>([]);
  useEffect(() => {
    if (!wanted) return;
    void bridge
      .call<Record<PermissionName, string>>("permissions.get")
      .then((now) => setGiven(ASKED.filter((name) => now[name] === "granted").map(systemName)))
      // Without it the page says no more than that one is back.
      .catch(() => {});
  }, [wanted]);
  return given;
};

/** The three ways, ChatGPT's in full with its sign-in. */
const Ways: React.FC<ModelProps> = ({ progress, onBack, onContinue }) => {
  const { config, refresh } = useApp();
  const set = useOnboarding((s) => s.set);
  const cameBack = useOnboarding((s) => s.cameBack);
  const given = useGiven(cameBack);
  const working = useWorking();
  const signIn = useSignIn();
  const signedIn = config.signed_in.chatgpt;
  const [checking, setChecking] = useState(false);
  const [trouble, setTrouble] = useState<Trouble | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const picks = (way: ModelWay) => () => set({ model: way });

  /** Another account does the work: the plan is tried and kept, and takes nothing over unless the user says so. */
  const others = useRef(false);
  others.current = working !== null && config.provider !== "chatgpt";
  const wanted = useRef(false);
  /** Makes the plan's model the one that does the work, unless the plan cannot be used at all. */
  const usePlan = async () => {
    const takes = wanted.current || !others.current;
    setChecking(true);
    setTrouble(null);
    setProblem(null);
    try {
      const tried = await bridge.call<Tried>("model.test", { account: "chatgpt" });
      const wrong = tried.ok ? null : troubleOf(tried, { name: "ChatGPT", by: "plan" });
      setTrouble(wrong);
      if (takes && (!wrong || wrong.mayBeRight)) await bridge.call("config.useProvider", { provider: "chatgpt" });
      await refresh();
    } catch (e) {
      setProblem(words(e));
    }
    setChecking(false);
  };
  // Signed in, in the browser: the user is brought back here, and the plan is tried once.
  useEffect(
    () =>
      onSignedIn(() => {
        void bridge.call("app.front");
        void usePlan();
      }),
    [],
  );
  const begin = () => {
    setTrouble(null);
    void startSignIn();
  };

  const wrong = trouble ?? (signIn.state === "failed" ? signInTrouble(signIn) : null);
  const ways: Record<string, { button: string; act: () => void }> = {
    use_key: { button: t("setup.with_key"), act: picks("key") },
    sign_in: { button: t(signIn.state === "failed" ? "trouble.new_code" : "setup.chatgpt"), act: begin },
    page: { button: t("trouble.open"), act: () => void bridge.call("keys.openPage", { provider: "chatgpt" }) },
    again: { button: t("common.try_again"), act: () => void usePlan() },
  };

  /** What stands at the foot of the large card, by how far the sign-in is. */
  const inside = () => {
    const quiet = "inline-flex items-center gap-[8px] text-body font-semibold";
    if (signIn.state === "code") return <SignInSteps at={signIn} onBlue />;
    if (signIn.state === "starting")
      return (
        <span className={quiet}>
          <Spinner /> {t("setup.preparing")}
        </span>
      );
    if (signedIn && checking)
      return (
        <span role="status" className={quiet}>
          <Spinner /> {t("key.checking")}
        </span>
      );
    if (!signedIn || trouble?.way === "sign_in")
      return (
        <Button variant="white" size="lg" onClick={begin} className="self-start">
          {t("setup.chatgpt")}
        </Button>
      );
    return (
      <span className="flex flex-wrap items-center gap-x-[16px] gap-y-[8px]">
        <span role="status" className={quiet}>
          <DoneMark />
          {t("sign_in.signed_in")}
        </span>
        {trouble?.way === "page" ? (
          <Button variant="white" onClick={begin} className="self-start">
            {t("setup.other_account")}
          </Button>
        ) : (
          config.provider !== "chatgpt" && (
            <Button variant="white" onClick={() => ((wanted.current = true), void usePlan())} className="self-start">
              {t("setup.use_it")}
            </Button>
          )
        )}
      </span>
    );
  };

  return (
    <OnboardingShell
      progress={progress}
      onBack={onBack}
      hint={problem ? <span className="text-warning">{problem}</span> : working === null ? t("setup.choose_first") : t("setup.uses", { name: working })}
      primary={
        <Button variant="primary" size="lg" disabled={working === null || checking} onClick={onContinue}>
          {t("common.continue")}
        </Button>
      }
    >
      <ScreenMain layout="top" align="stretch" header={<ScreenHeader title={t("setup.model")} sub={t("setup.model_sub")} />} className="overflow-y-auto">
        {cameBack && !signedIn && signIn.state !== "code" && <CameBack given={given} />}
        <div className="grid w-full flex-none grid-cols-[1.25fr_1fr] gap-[12px] text-start">
          <section data-card="chatgpt" className="flex min-h-[230px] flex-col rounded-panel bg-background-ui p-[20px] text-white">
            {/* With the steps under it there is no room for more than its name. */}
            {signIn.state !== "code" && <span className="mb-[12px] self-start rounded-full border border-white/70 px-[10px] text-small leading-[22px] font-semibold">{t("setup.for_most")}</span>}
            <b className="font-display text-[22px] font-[650] leading-[1.2]">{t("setup.use_chatgpt")}</b>
            {signIn.state !== "code" && (
              <>
                <span className="mt-[6px] block text-small leading-[1.5] text-pretty">{t("setup.use_chatgpt_line")}</span>
                <span className="mt-[2px] block text-small leading-[1.5] text-pretty">{t("setup.first_model", { name: config.first_models.chatgpt.title })}</span>
              </>
            )}
            <span className="mt-auto flex flex-col pt-[14px]">{inside()}</span>
          </section>
          <div className="flex flex-col gap-[12px]">
            <Small way="key" title={t("setup.with_key")} line={t("setup.with_key_line")} there={config.key_order.some((of) => config.signed_in[of])} onChoose={picks("key")} />
            <Small way="server" title={t("server.title")} line={t("setup.own_server_line")} there={config.own_models.length > 0} onChoose={picks("server")} />
          </div>
        </div>
        {wrong && (
          <div className="mt-[12px]">
            <TroubleNote trouble={wrong} button={ways[wrong.way].button} onWay={ways[wrong.way].act} page={wrong.way === "page" ? config.key_pages.chatgpt : undefined} />
          </div>
        )}
        <TextLink onClick={picks("none")} className="mt-[10px] self-center">
          {t("setup.none")}
        </TextLink>
      </ScreenMain>
    </OnboardingShell>
  );
};

/** For whoever has none of the three: the easiest to get, what each costs, and a way on without any. */
const WithNone: React.FC<ModelProps> = ({ progress, onBack, onContinue }) => {
  const { config, refresh } = useApp();
  const set = useOnboarding((s) => s.set);
  const [problem, setProblem] = useState<string | null>(null);
  const working = useWorking();
  const skip = async () => {
    // So that what the app then says it lacks is the sign-in, the easiest of them.
    if (working === null) await bridge.call("config.useProvider", { provider: "chatgpt" });
    await refresh();
    onContinue();
  };
  const signIn = () => {
    set({ model: null });
    void startSignIn();
  };
  return (
    <OnboardingShell
      progress={progress}
      onBack={onBack}
      hint={problem && <span className="text-warning">{problem}</span>}
      skip={{ label: t("setup.skip_account"), act: () => void skip().catch((e) => setProblem(words(e))) }}
      primary={
        <Button variant="primary" size="lg" onClick={signIn}>
          {t("setup.got_plan")}
        </Button>
      }
    >
      <ScreenMain layout="top" align="stretch" header={<ScreenHeader title={t("setup.none_title")} sub={t("setup.none_sub")} />}>
        <div className="flex w-full flex-col gap-[12px] text-start">
          <section className="rounded-panel border-[1.5px] border-plum-pick px-[20px] py-[16px]">
            <span className="flex items-center gap-[12px]">
              <b className="font-display text-[19px] font-[650] leading-[1.3]">{t("setup.plan")}</b>
              <span className="shrink-0 rounded-full border border-line-strong px-[10px] text-small leading-[22px] font-semibold text-ink-2">{t("setup.easiest")}</span>
            </span>
            <p className="m-0 mt-[6px] mb-[6px] text-small leading-[1.55] text-pretty">{t("setup.plan_line", { usd: costs.plan_usd_month })}</p>
            <span className="text-small">
              <WebAddress page={config.key_pages.chatgpt} onOpen={() => void bridge.call("keys.openPage", { provider: "chatgpt" })} />
            </span>
          </section>
          <section className="rounded-panel border-[1.5px] border-line-strong px-[20px] py-[16px]">
            <b className="block font-display text-[19px] font-[650] leading-[1.3]">{t("setup.key_costs")}</b>
            <p className="m-0 mt-[6px] mb-[4px] text-small leading-[1.55] text-pretty">{t("setup.key_costs_line", { usd: costs.key_usd_least })}</p>
            <TextLink onClick={() => set({ model: "key" })}>{t("setup.see_keys")} ›</TextLink>
          </section>
        </div>
      </ScreenMain>
    </OnboardingShell>
  );
};

/** One field for a key of anybody, and another after it. */
const WithKey: React.FC<ModelProps> = ({ progress, onBack, onContinue }) => {
  const { config, refresh } = useApp();
  const working = useWorking();
  const [problem, setProblem] = useState<string | null>(null);
  /** Whose key was put to work here. */
  const [first, setFirst] = useState<Provider | null>(null);
  const use = async (of: Provider, free?: boolean) => {
    await bridge.call("config.useProvider", { provider: of, ...(free && { free }) });
    setFirst(of);
    await refresh();
  };
  const change = (of: Provider, free?: boolean) => void use(of, free).catch((e) => setProblem(words(e)));
  const field = useKey(config, async (of, tried) => {
    const free = !!tried?.free;
    // Another key of the same provider may be good for another model of it.
    if (working === null || first === of) return use(of, free);
    if (free) await bridge.call("config.addModel", { provider: of, free });
    await refresh();
  });
  const kept = field.state === "kept" || field.state === "unchecked";
  const free = field.tried && freeWords(field.tried);
  const works = config.provider === field.of;
  const live = system.has.live && field.of && config.key_kinds[field.of].live && t("key.live_too");
  return (
    <OnboardingShell
      progress={progress}
      onBack={onBack}
      hint={problem ? <span className="text-warning">{problem}</span> : !kept && working !== null && t("setup.uses", { name: working })}
      primary={
        <Button variant="primary" size="lg" disabled={!kept && (!field.of || field.state === "checking")} onClick={() => (kept ? onContinue() : void field.save())}>
          {t(kept ? "common.continue" : field.state === "checking" ? "key.checking" : "key.save")}
        </Button>
      }
    >
      <ScreenMain layout="top" align="stretch" header={<ScreenHeader title={t("setup.with_key")} sub={t("key.sub")} />}>
        <div className="flex w-full flex-col gap-[12px]">
          {!kept && <Added all={config.key_order.filter((of) => config.signed_in[of]).map((of) => ({ title: config.key_kinds[of].title, working: config.provider === of, use: () => change(of) }))} />}
          <KeyForm
            field={field}
            kept={
              <>
                {/* A free key at work says itself which model that is. */}
                {sentences(!(free && works) && working && t(works ? "key.uses" : "key.still", { name: working }), free, live)}{" "}
                <span className="inline-flex gap-[16px]">
                  {!works && field.of && <TextLink onClick={() => change(field.of as Provider, !!field.tried?.free)}>{t("setup.use_it")}</TextLink>}
                  <TextLink onClick={field.again}>{t("key.another")}</TextLink>
                </span>
              </>
            }
          />
        </div>
      </ScreenMain>
    </OnboardingShell>
  );
};
