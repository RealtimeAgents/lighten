// The models the user adds: those a server has whose address they give, their own or a company's, as many
// as they like, and decision models, which only answer yes/no checks (`models.*`, docs/code/bridge.md).
// Each is tried once before it is saved, and offered from then on wherever a model of its kind is picked.
import React, { useState } from "react";
import { bridge } from "../host";
import { dotted, t } from "../i18n";
import { PickServer, ServerFields, type FieldProps } from "../ServerFields";
import { useServer, type Offered } from "../server";
import { serverOf, urlOf } from "../serverKey";
import { Button } from "../ui";
import { useSettingsApp } from "./app";
import { decides, titlesOf, type AddedModel } from "./state";
import { fieldClass, SettingRow, selectClass, takesAll, words } from "./ui";
import { useTest } from "./useTest";
import { useEscape } from "./escape";

/** The name and the password that can stand in an address, which a line never shows. */
const SIGN_IN = /\/\/[^/]*@/;

type Kind = "local" | "decisions";

/** What a model that is added is for, which its form asks first. */
const KINDS = [
  { kind: "local", label: "own.for_work" },
  { kind: "decisions", label: "own.for_checks" },
] as const;

/** What of a model its server has no say in, as typed. */
interface Beside {
  /** In percent. */
  yes: string;
  no: string;
  /** In dollars; both empty when the user gave none. */
  input: string;
  output: string;
}

const percent = (share: number) => String(Math.round(share * 1000) / 10);
/** 0.7 and 0.3 are the app's own (`ra_model::Thresholds`). */
const besideOf = (model?: AddedModel): Beside => ({
  yes: percent(model?.thresholds?.yes ?? 0.7),
  no: percent(model?.thresholds?.no ?? 0.3),
  input: String(model?.prices?.input ?? ""),
  output: String(model?.prices?.output ?? ""),
});

const Field: React.FC<FieldProps> = ({ label, note, help, children }) => (
  <div className="flex items-start gap-2 text-small text-ink-2">
    <span className="w-[96px] shrink-0 pt-[5px] leading-[20px]">{label}</span>
    <div className="flex min-w-0 flex-1 flex-col gap-[2px]">
      <div className="flex min-h-[30px] items-center gap-2">{children}</div>
      {note && <span>{note}</span>}
      {help}
    </div>
  </div>
);

const LOOK = { field: Field, input: `${fieldClass} min-w-0 flex-1`, select: `${selectClass} min-w-0 flex-1 text-text` };

interface FormProps {
  /** The one that is changed; without it another is added. */
  model?: AddedModel;
  /** The server it is on, where the form is for that one alone. */
  only?: Offered;
  onDone: () => void;
  /** The button that takes the model out. */
  remove?: React.ReactNode;
}

/** What the form asks before the fields: what the model is for, and which server it is on. What was typed for
 * one is not for another: each has a form of its own. */
const Form: React.FC<FormProps> = ({ model, only, onDone, remove }) => {
  const { servers } = useSettingsApp().config;
  const offered = servers.servers.filter((one) => !one.own_row);
  const [kind, setKind] = useState<Kind>(model && decides(model.provider) ? "decisions" : "local");
  const [of, setOf] = useState(only ?? offered[0]);
  const [checks, setChecks] = useState(servers.checks.find((one) => one.provider === model?.provider) ?? servers.checks[0]);
  const local = kind === "local";
  const usual = local ? { provider: of.providers[0], address: of.address ?? "" } : { provider: checks.provider, address: checks.address ?? "" };
  return (
    <div className="flex flex-col gap-[6px] rounded-lg border border-line bg-background p-3">
      {!model && !only && (
        <Field label={t("own.for")}>
          <select value={kind} aria-label={t("own.for")} onChange={(e) => setKind(e.target.value as Kind)} className={`${selectClass} text-text`}>
            {KINDS.map((k) => (
              <option key={k.kind} value={k.kind}>
                {t(k.label)}
              </option>
            ))}
          </select>
        </Field>
      )}
      {local && !model && !only && <PickServer offered={offered} picked={of} onPick={setOf} />}
      {!local && !model && (
        <Field label={t("own.interface")}>
          <select value={checks.provider} aria-label={t("own.interface")} onChange={(e) => setChecks(servers.checks.find((one) => one.provider === e.target.value)!)} className={`${selectClass} text-text`}>
            {servers.checks.map((one) => (
              <option key={one.provider} value={one.provider}>
                {one.title}
              </option>
            ))}
          </select>
        </Field>
      )}
      <Fields key={local ? of.id : checks.provider} model={model} of={local && !model ? of : undefined} usual={model ? { provider: model.provider, address: model.address } : usual} onDone={onDone} remove={remove} />
    </div>
  );
};

const Fields: React.FC<{ model?: AddedModel; of?: Offered; usual: { provider: string; address: string }; onDone: () => void; remove?: React.ReactNode }> = ({ model, of, usual, onDone, remove }) => {
  const { config, refresh, store } = useSettingsApp();
  const judges = decides(usual.provider);
  const [first] = useState(() => besideOf(model));
  const [beside, setBeside] = useState(first);
  const { yes, no, input, output } = beside;
  const typed = [input, output].map((price) => price.trim());
  /** Neither price: nobody said one. A field left empty beside the other is no number, and said so. */
  const prices = typed.some(Boolean) ? { input: Number(typed[0] || NaN), output: Number(typed[1] || NaN) } : null;
  const [saving, setSaving] = useState(false);
  const isKept = (address: string) => !!model?.key && urlOf(address)?.origin === urlOf(model.address)?.origin;
  /** The account whose key is asked with there. */
  const accountAt = (address: string) => config.key_order.find((id) => config.signed_in[id] && config.key_kinds[id].host === urlOf(address)?.host);
  const server = useServer({
    servers: judges ? { ...config.servers, formats: [] } : config.servers,
    of,
    draft: { ...usual, model: model?.model ?? "" },
    name: model?.name,
    hasKey: (address) => isKept(address) || !!accountAt(address),
    more: () => ({
      ...(judges && !(yes === first.yes && no === first.no) && { thresholds: { yes: Number(yes) / 100, no: Number(no) / 100 } }),
      ...(!(input === first.input && output === first.output) && { prices }),
    }),
  });
  const { draft, own, connected, busy, trouble } = server;
  const account = accountAt(draft.address);
  const kept = isKept(draft.address);
  // A price or a threshold is nothing that its server could refuse.
  const same = !!model && !own.key && !trouble && draft.provider === model.provider && draft.address === model.address && draft.model === model.model;
  const save = async () => {
    if (prices && !(prices.input >= 0 && prices.output >= 0)) return server.fail(t("own.prices_wrong"));
    if (!own.isReady()) return;
    setSaving(true);
    const name = await server.save();
    setSaving(false);
    if (name === null) return;
    if (model) store.getState().tested(`model ${model.name}`, null);
    await refresh();
    onDone();
  };
  const goesOn = !!connected || same;

  const share = (label: string, field: "yes" | "no") => (
    <Field label={label}>
      <input value={beside[field]} inputMode="decimal" {...takesAll} onChange={(e) => setBeside({ ...beside, [field]: e.target.value })} aria-label={t("own.percent", { label })} className={`${fieldClass} w-[70px] text-end tabular-nums`} />%
    </Field>
  );
  const price = (label: string, field: "input" | "output") => (
    <Field label={label}>
      $<input value={beside[field]} inputMode="decimal" {...takesAll} onChange={(e) => setBeside({ ...beside, [field]: e.target.value })} aria-label={t("own.price_label", { label })} className={`${fieldClass} w-[70px] text-end tabular-nums`} />
    </Field>
  );
  return (
    <form
      aria-label={model ? t("common.change_it", { name: model.name }) : t("own.add")}
      className="flex flex-col gap-[6px]"
      onSubmit={(e) => {
        e.preventDefault();
        void (goesOn ? save() : server.connect());
      }}
    >
      <ServerFields
        server={server}
        of={of}
        kept={kept || !!account}
        keyNote={kept ? t("own.key_kept") : account ? t("own.key_of", { name: config.key_kinds[account].title }) : undefined}
        look={LOOK}
        onKeep={() => void save()}
      >
        <details>
          <summary className="cursor-pointer py-[4px] text-small text-ink-2 hover:text-text">{t("common.advanced")}</summary>
          <div className="flex flex-col gap-[6px] pt-[4px]">
            {judges && (
              <>
                {share(t("own.yes_from"), "yes")}
                {share(t("own.no_up_to"), "no")}
                <p className="m-0 text-small text-ink-2">{t("own.sure")}</p>
              </>
            )}
            {price(t("own.price_in"), "input")}
            {price(t("own.price_out"), "output")}
            <p className="m-0 text-small text-ink-2">{t("own.price_line")}</p>
          </div>
        </details>
      </ServerFields>
      <div className="flex items-center justify-end gap-2">
        {remove}
        <Button type="button" variant="outline" onClick={onDone}>
          {t("common.cancel")}
        </Button>
        <Button type="submit" disabled={busy || saving || !draft.address.trim() || (!!of?.own_names && !draft.model.trim())} className="disabled:opacity-50">
          {t(busy ? "key.checking" : !goesOn ? "server.connect" : model ? "common.save" : "common.add")}
        </Button>
      </div>
    </form>
  );
};

const ModelRow: React.FC<{ model: AddedModel }> = ({ model }) => {
  const { config, refresh, settings } = useSettingsApp();
  const [changing, setChanging] = useState(false);
  useEscape(changing, () => setChanging(false));
  const [problem, setProblem] = useState<string | null>(null);
  const test = useTest(`model ${model.name}`, { model: model.name }, { name: serverOf(model.address), by: "server", keyless: model.key === null, context: config.servers.context });
  const remove = async () => {
    try {
      await bridge.call("models.remove", { name: model.name });
      await refresh();
    } catch (e) {
      setProblem(words(e));
    }
  };
  return (
    <SettingRow
      id={`added-${model.name}`}
      title={titlesOf(settings.models)[model.name] ?? model.model}
      line={dotted(model.address.replace(SIGN_IN, "//"), decides(model.provider) ? t("own.only_checks") : !model.pictures && t("own.no_pictures"))}
      problem={changing ? null : (problem ?? (model.key === false ? t("own.key_missing") : null))}
      below={
        changing ? (
          <Form
            model={model}
            onDone={() => setChanging(false)}
            remove={
              <Button type="button" variant="outline" className="me-auto text-error" onClick={remove}>
                {t("common.remove")}
              </Button>
            }
          />
        ) : (
          test.said
        )
      }
    >
      {!changing && (
        <>
          {test.button}
          <Button
            variant="outline"
            aria-label={t("common.change_it", { name: model.model })}
            onClick={() => {
              setProblem(null);
              setChanging(true);
            }}
          >
            {t("common.change_more")}
          </Button>
        </>
      )}
    </SettingRow>
  );
};

const AddRow: React.FC<{ id: string; title: string; line: string; only?: Offered }> = ({ id, title, line, only }) => {
  const [adding, setAdding] = useState(false);
  useEscape(adding, () => setAdding(false));
  return (
    <SettingRow id={id} title={title} line={line} below={adding && <Form only={only} onDone={() => setAdding(false)} />}>
      {!adding && (
        <Button variant="outline" aria-label={t("own.add_of", { name: title })} onClick={() => setAdding(true)}>
          {t("common.add_more")}
        </Button>
      )}
    </SettingRow>
  );
};

/** Rows for the card of where models come from: a service that is found by its name though each user has
 * their own address there, each of the models that were added, and one that adds another. */
export const OwnModels: React.FC = () => {
  const { settings, config } = useSettingsApp();
  return (
    <>
      {config.servers.servers
        .filter((one) => one.own_row)
        .map((one) => (
          <AddRow key={one.id} id={`add-${one.id}`} title={one.title} line={one.info} only={one} />
        ))}
      {settings.added.map((m) => (
        <ModelRow key={m.name} model={m} />
      ))}
      <AddRow id="add-model" title={t("server.title")} line={t("own.line")} />
    </>
  );
};
