// One field for a key of anybody. The app says whose it is by its form (`key_kinds` of `config.get`),
// and asks where several could be meant; one button checks it with the smallest request there is and
// keeps it only then; when it is refused, it says who refused, why, and what to do now. For the
// setup, whose own button saves (`useKey`, `KeyForm`), and for a row of Settings (`KeyField`, with
// `only` for the provider of the row).
import React, { useEffect, useRef, useState } from "react";
import { BridgeError } from "./bridge";
import { bridge } from "./host";
import { sentences, t } from "./i18n";
import type { KeyOf } from "./KeyPage";
import { TroubleNote } from "./TroubleNote";
import { back, troubleOf, type Tried, type Trouble } from "./trouble";
import { Button, chip, DoneMark, Spinner, TextLink } from "./ui";
import { WebAddress } from "./WebAddress";

/** How the keys of one provider begin: `starts`, as nobody else's do; `may`, as others' do too. */
export interface KeyKind {
  title: string;
  starts: string[];
  may?: string[];
  /** Live can talk with one of its models. */
  live: boolean;
  /** Where it is: a server of the user's there is asked with its key. */
  host: string;
}

/** What is typed or pasted, as the key was made: a line end or a blank that came along is none of its. */
export const typedKey = (text: string): string => text.replace(/[\s\u200b-\u200f\ufeff]/g, "");

export interface Keys {
  key_kinds: Record<KeyOf, KeyKind>;
  /** The providers, in the order they are shown. */
  key_order: KeyOf[];
  /** The page of each provider where a key is made. */
  key_pages: Record<KeyOf, string>;
  keys_place: string;
}

/** Whose `key` is by its form: one; `ask` when others have such keys too; `unknown`. */
export const whose = (key: string, { key_kinds, key_order }: Pick<Keys, "key_kinds" | "key_order">): { is: KeyOf } | { ask: KeyOf[] } | "unknown" => {
  const all = key_order.map((of) => [of, key_kinds[of]] as const);
  const is = all.find(([, { starts }]) => starts.some((start) => key.startsWith(start)));
  if (is) return { is: is[0] };
  const ask = all.filter(([, { may = [] }]) => may.some((start) => key.startsWith(start))).map(([of]) => of);
  return ask.length ? { ask } : "unknown";
};

export interface KeyState {
  keys: Keys;
  only?: KeyOf;
  key: string;
  type: (key: string) => void;
  /** Whose it is: by its form, or as the user said. */
  of: KeyOf | null;
  say: (of: KeyOf) => void;
  /** In the field of one provider: whose it plainly is instead. It is sent to nobody. */
  others: KeyOf | null;
  /** Whose it could be, where that has to be asked; null while there is nothing to ask. */
  could: { of: KeyOf[]; known: boolean } | null;
  /** `unchecked`: kept on the user's word, though nobody could say whether it works. */
  state: "typing" | "checking" | "kept" | "unchecked";
  trouble: Trouble | null;
  /** What the last check came to. */
  tried: Tried | null;
  /** Checks it, and keeps it when it is good; `anyway`, without checking. */
  save: (anyway?: boolean) => Promise<void>;
  /** Another one, after one was kept. */
  again: () => void;
}

/** The provider took the key, and has only no time for it now: to ask once more would tell nothing new. */
const isGood = ({ ok, free, kind }: Tried): boolean => ok || (!!free && (kind === "busy" || kind === "quota"));

/** What a key without billing got, why, and what else there is to know of it now; nothing for any other. */
export const freeWords = ({ free, kind, wait_s }: Tried): string =>
  free
    ? sentences(
        t("key.free", { name: free.title, first: free.first }),
        kind === "busy" && t("key.free_busy", { name: free.title }),
        kind === "quota" && t("key.free_used", { name: free.title, when: back(wait_s ?? 0) }),
        free.terms,
      )
    : "";

/** `onKept` is told what the check came to, which is null for a key that was not checked. */
export const useKey = (keys: Keys, onKept: (of: KeyOf, tried: Tried | null) => void | Promise<void>, only?: KeyOf): KeyState => {
  const [key, setKey] = useState("");
  const [said, setSaid] = useState<KeyOf | null>(null);
  const [state, setState] = useState<KeyState["state"]>("typing");
  const [keptOf, setKeptOf] = useState<KeyOf | null>(null);
  const [trouble, setTrouble] = useState<Trouble | null>(null);
  const [tried, setTried] = useState<Tried | null>(null);
  /** Counts what the user did last: a check that ends after they typed on, or left, keeps nothing. */
  const turn = useRef(0);
  useEffect(() => () => void turn.current++, []);
  const typed = typedKey(key);
  const form = typed ? whose(typed, keys) : null;
  const is = form && form !== "unknown" && "is" in form ? form.is : null;
  const others = only && is !== only ? is : null;
  const of = others ? null : (only ?? is ?? said);
  const could = only || !form || said ? null : form === "unknown" ? { of: keys.key_order, known: false } : "ask" in form ? { of: form.ask, known: true } : null;
  const save = async (anyway = false) => {
    if (!of || !typed) return;
    const mine = ++turn.current;
    setState("checking");
    setTrouble(null);
    const failed = (wrong: Trouble) => {
      if (mine !== turn.current) return;
      setTrouble(wrong);
      setState("typing");
    };
    const said = (e: unknown) => (e instanceof BridgeError ? e.message : String(e));
    let came = tried;
    try {
      if (!anyway) {
        came = await bridge.call<Tried>("keys.check", { provider: of, key: typed });
        if (mine !== turn.current) return;
        setTried(came);
        if (!isGood(came)) return failed(troubleOf(came, { name: keys.key_kinds[of].title, by: "key" }));
      }
    } catch (e) {
      return failed(troubleOf({ ok: false, ms: 0, reason: said(e) }, { name: keys.key_kinds[of].title, by: "key" }));
    }
    try {
      await bridge.call("keys.save", { provider: of, key: typed });
    } catch (e) {
      // The key is right; the system would not keep it, as when the user said no to its keychain.
      return failed({ title: t("trouble.not_kept"), line: said(e), way: "again", mayBeRight: false });
    }
    try {
      await onKept(of, came);
    } catch (e) {
      return failed({ title: said(e), line: "", way: "again", mayBeRight: false });
    }
    setKey("");
    setKeptOf(of);
    setState(anyway ? "unchecked" : "kept");
  };
  const type = (next: string) => {
    turn.current++;
    setKey(next);
    setKeptOf(null);
    setSaid(null);
    setTrouble(null);
    setTried(null);
    setState("typing");
  };
  return { keys, only, key, type, of: others ? null : (of ?? keptOf), others, say: setSaid, could, state, trouble, tried, save, again: () => type("") };
};

/** How to get a key of one's own: what to do there, and the page. */
const HowToGet: React.FC<{ of: KeyOf; page: string }> = ({ of, page }) => (
  <p className="m-0 flex flex-col items-start gap-[2px] text-small leading-[1.5] text-ink-2">
    {t("key.how")}
    <WebAddress page={page} onOpen={() => void bridge.call("keys.openPage", { provider: of })} />
  </p>
);

/** The field, whose key it is, and what became of it. */
export const KeyForm: React.FC<{ field: KeyState; /** Beside the field, in Settings. */ buttons?: React.ReactNode; /** What is said beside that it was kept. */ kept?: React.ReactNode }> = ({ field, buttons, kept }) => {
  const { keys, only, key, type, of, others, say, could, state, trouble, save } = field;
  const input = useRef<HTMLInputElement>(null);
  const typing = state === "typing" || state === "checking";
  useEffect(() => input.current?.focus({ preventScroll: true }), [typing]);
  const ways = keys.key_order;
  /** The provider whose way to a key is shown. */
  const [getting, setGetting] = useState<KeyOf>(ways[0]);
  // No empty field that would ask for a key once more.
  if (of && (state === "kept" || state === "unchecked"))
    return (
      <div role="status" className="flex w-full items-start gap-[10px] rounded-card bg-moss-wash px-[16px] py-[14px] text-start text-small leading-[1.5] [@media(max-height:600px)]:py-[7px]">
        <span className="mt-[4px]">
          <DoneMark />
        </span>
        <span className="min-w-0 flex-1">
          <b className="block text-body font-semibold">{t(state === "kept" ? "key.works" : "key.unchecked", { name: keys.key_kinds[of].title })}</b>
          {kept}
        </span>
      </div>
    );
  return (
    <div className="flex w-full flex-col gap-[10px] text-start">
      <div className="flex w-full items-center gap-[10px]">
        <span className="relative min-w-0 flex-1">
          <input
            ref={input}
            type="password"
            value={key}
            onChange={(e) => type(e.target.value)}
            onKeyDown={(e) => {
              if (e.key !== "Enter" || !typedKey(key)) return;
              e.preventDefault();
              if (of && state !== "checking") void save();
            }}
            placeholder={only ? t("keys.paste_yours", { name: keys.key_kinds[only].title }) : t("key.paste")}
            aria-label={only ? t("keys.of", { name: keys.key_kinds[only].title }) : t("key.label")}
            autoComplete="off"
            spellCheck={false}
            className="h-[40px] w-full rounded-control border border-line-strong bg-background ps-[14px] pe-[130px] text-body outline-none focus:border-background-ui"
          />
          <span role="status" data-testid="whose" className="absolute inset-y-0 end-[14px] flex items-center gap-[6px] text-small font-semibold">
            {state === "checking" ? (
              <>
                <Spinner /> <span className="font-normal text-ink-2">{t("key.checking")}</span>
              </>
            ) : (
              typedKey(key) && of && !only && <span className="text-moss">{keys.key_kinds[of].title}</span>
            )}
          </span>
        </span>
        {buttons}
      </div>
      {only && others && (
        <p role="alert" className="m-0 text-small text-warning">
          {t("key.others", { whose: keys.key_kinds[others].title, name: keys.key_kinds[only].title })}
        </p>
      )}
      {could && (
        <div data-testid="could-be" className="flex flex-wrap items-center gap-[8px] text-small">
          <span>{t(could.known ? "key.several" : "key.unknown")}</span>
          {could.of.map((one) => (
            <Button key={one} variant="outline" onClick={() => say(one)}>
              {keys.key_kinds[one].title}
            </Button>
          ))}
          {could.known && <span className="basis-full text-ink-2">{t("key.these_only", { names: ways.map((one) => keys.key_kinds[one].title).join(t("meta.comma")) })}</span>}
        </div>
      )}
      {trouble && of && (
        <TroubleNote
          trouble={trouble}
          page={trouble.way === "page" ? keys.key_pages[of] : undefined}
          button={t(trouble.way === "page" ? "trouble.open" : "common.try_again")}
          onWay={() => void (trouble.way === "page" ? bridge.call("keys.openPage", { provider: of }) : save())}
          onKeep={() => void save(true)}
        />
      )}
      {!key && state === "typing" && (only ? (
        <HowToGet of={only} page={keys.key_pages[only]} />
      ) : (
        <>
          <p className="m-0 text-small leading-[1.5] text-ink-2">{t("key.kept_in", { place: keys.keys_place })}</p>
          <div className="mt-[8px] flex flex-col gap-[8px]">
            <b className="text-small font-semibold">{t("key.none_yet")}</b>
            <div className="flex flex-wrap gap-[8px]">
              {ways.map((one) => (
                <button
                  key={one}
                  type="button"
                  aria-pressed={getting === one}
                  onClick={() => setGetting(one)}
                  className={chip(getting === one)}
                >
                  {keys.key_kinds[one].title}
                </button>
              ))}
            </div>
            <HowToGet of={getting} page={keys.key_pages[getting]} />
          </div>
        </>
      ))}
    </div>
  );
};

/** For a row of Settings: the field with its own buttons. */
export const KeyField: React.FC<{ keys: Keys; only?: KeyOf; onKept: (of: KeyOf, tried: Tried | null) => void | Promise<void>; onCancel: () => void }> = ({ keys, only, onKept, onCancel }) => {
  const field = useKey(keys, onKept, only);
  return (
    <KeyForm
      field={field}
      buttons={
        <>
          <Button variant="outline" onClick={onCancel}>
            {t("common.cancel")}
          </Button>
          <Button disabled={!field.of || !typedKey(field.key) || field.state === "checking"} onClick={() => void field.save()} className="disabled:opacity-50">
            {t("common.save")}
          </Button>
        </>
      }
    />
  );
};
