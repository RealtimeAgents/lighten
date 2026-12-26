// The fields of a server whose address the user gives (server.ts): all of them from the beginning, so that
// it is seen what is wanted; the setup and Settings each set them in their own way (`field`, `control`).
import React, { useEffect, useRef, useState } from "react";
import { dotted, sentences, t } from "./i18n";
import { isOpen } from "./serverKey";
import type { Offered, Server } from "./server";
import { TroubleNote } from "./TroubleNote";
import { chip, DoneMark, Spinner } from "./ui";

export interface FieldProps {
  label: string;
  /** Beside the label or under the field, one line in any case: what is below it must not move while a button
   * there is pressed. */
  note?: React.ReactNode;
  /** Under it. */
  help?: React.ReactNode;
  children: React.ReactNode;
}

interface Look {
  field: React.FC<FieldProps>;
  /** The classes of a field to type in, and of one to pick from. */
  input: string;
  select: string;
}

const ANOTHER = "\n";
/** From here on the user wonders whether it still goes on. */
const LONG_MS = 6000;

/** The names of those that are offered, with a sentence on the one that is picked. */
export const PickServer: React.FC<{ offered: Offered[]; picked: Offered; onPick: (one: Offered) => void }> = ({ offered, picked, onPick }) => {
  const [here, elsewhere] = [offered.filter((one) => one.address), offered.filter((one) => !one.address)];
  const choice = (one: Offered) => (
    <button
      key={one.id}
      type="button"
      role="radio"
      aria-checked={one.id === picked.id}
      onClick={() => onPick(one)}
      className={chip(one.id === picked.id)}
    >
      {one.title}
    </button>
  );
  return (
    <div className="flex flex-col gap-[6px] text-start">
      <div role="radiogroup" aria-label={t("server.which")} className="flex flex-wrap items-center gap-[8px]">
        {elsewhere.map(choice)}
        <span className="ms-[6px] text-small text-ink-2">{t("server.here")}</span>
        {here.map(choice)}
      </div>
      <p className="m-0 text-small leading-[1.45] text-ink-2">{picked.info}</p>
    </div>
  );
};

/** Address, way to speak with it, key and model, and what came of it. */
export const ServerFields: React.FC<{ server: Server; of?: Offered; keyNote?: string; kept?: boolean; look: Look; onKeep?: () => void; children?: React.ReactNode }> = ({ server, of, keyNote, kept, look, onKeep, children }) => {
  const { draft, ways, own, models, connected, suggests, busy, trouble, change, choose, way } = server;
  const { field: Field, input, select } = look;
  const name = useRef<HTMLInputElement>(null);
  const [types, setTypes] = useState(false);
  // Typed and tried, it is one of the list, or the list is what helps.
  useEffect(() => {
    if (busy) setTypes(false);
  }, [busy]);
  // One that loads its model first says nothing until then.
  const [waits, setWaits] = useState(false);
  useEffect(() => {
    setWaits(false);
    const long = busy && setTimeout(() => setWaits(true), LONG_MS);
    return () => clearTimeout(long || undefined);
  }, [busy]);
  // What came of it stands under the fields, which fill a small window.
  const came = useRef<HTMLDivElement>(null);
  useEffect(() => {
    // Newer browsers answer with a promise, which is nothing for React to call.
    came.current?.scrollIntoView({ block: "nearest" });
  }, [trouble, connected, busy]);
  const picks = !!models?.length && !types;
  const label = of?.own_names?.title ?? t("own.model");
  const state = () => {
    if (trouble)
      return <TroubleNote trouble={trouble} button={trouble.way === "type" ? t("trouble.type") : way.button} onWay={() => (trouble.way === "type" ? name.current?.focus() : way.act())} onKeep={draft.model.trim() ? onKeep : undefined} />;
    const has = models && t("server.models", { count: models.length });
    if (busy)
      return (
        <p role="status" className="m-0 flex items-center gap-[8px] text-small text-ink-2">
          <Spinner /> {has ? sentences(dotted(has, t("server.trying", { name: draft.model })), waits && t("server.loads")) : t("server.connecting")}
        </p>
      );
    if (connected)
      return (
        <div role="status" className="flex items-start gap-[8px] text-small">
          <span className="mt-[2px]">
            <DoneMark />
          </span>
          <span>
            <b className="block font-semibold text-moss">{dotted(t("server.connected"), has, connected.pictures !== undefined && t(connected.pictures ? "server.sees" : "server.blind"))}</b>
            {connected.thinks && sentences(t("server.thinks"), suggests && t("server.at_once", { name: suggests }))}
          </span>
        </div>
      );
    return has && <p role="status" className="m-0 text-small font-semibold">{dotted(t("server.connected"), has, t("server.pick"))}</p>;
  };
  return (
    <>
      <Field label={t("own.address")}>
        <input
          value={draft.address}
          autoFocus={!draft.address}
          onChange={(e) => change({ address: e.target.value })}
          onBlur={own.leaveAddress}
          aria-label={t("own.address")}
          placeholder={of?.example ?? of?.address ?? "https://"}
          spellCheck={false}
          autoCapitalize="off"
          autoCorrect="off"
          className={`${input} font-mono`}
        />
      </Field>
      {ways.length > 1 && (
        <Field label={t("server.format")}>
          <select value={draft.provider} aria-label={t("server.format")} onChange={(e) => change({ provider: e.target.value })} className={select}>
            {ways.map((one) => (
              <option key={one.provider} value={one.provider}>
                {one.title}
              </option>
            ))}
          </select>
        </Field>
      )}
      <Field
        label={t("own.key")}
        note={own.gone ? <span role="note" className="text-warning">{t("own.key_gone", { name: own.gone })}</span> : (keyNote ?? (!of?.wants_key && t("own.key_empty")))}
        help={!own.gone && (own.key || kept) && isOpen(draft.address) && <p role="note" className="m-0 text-small text-warning">{t("own.unprotected")}</p>}
      >
        <input {...own.input} aria-label={t("own.key")} className={input} />
      </Field>
      <Field label={label}>
        {picks ? (
          <select value={draft.model} aria-label={label} onChange={(e) => (e.target.value === ANOTHER ? (setTypes(true), change({ model: "" })) : choose(e.target.value))} className={select}>
            {!models.includes(draft.model) && <option value={draft.model}>{draft.model ? t("own.not_there", { name: draft.model }) : t("own.choose")}</option>}
            {models.map((one) => (
              <option key={one}>{one}</option>
            ))}
            <option value={ANOTHER}>{t("own.type_another")}</option>
          </select>
        ) : (
          <input ref={name} value={draft.model} autoFocus={types} onChange={(e) => change({ model: e.target.value })} aria-label={label} placeholder={of?.own_names?.example ?? t(models?.length ? "own.model_name" : "server.model_empty")} spellCheck={false} autoCapitalize="off" autoCorrect="off" className={input} />
        )}
      </Field>
      {children}
      <div ref={came}>{state()}</div>
    </>
  );
};
