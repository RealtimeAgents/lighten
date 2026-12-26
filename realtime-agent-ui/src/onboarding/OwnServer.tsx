// A model on a server of the user's own, or of a company's that has no row of its own, for the Model step:
// which it is, where, how it is spoken with, its key and the model. "Connect" tries it (server.ts); then it is
// added to the file and its key kept, and it does the work where nothing else does, or where the user says so.
import React, { useState } from "react";
import { bridge } from "../host";
import { t } from "../i18n";
import { ServerFields, PickServer, type FieldProps } from "../ServerFields";
import { useServer, type Offered } from "../server";
import { Button } from "../ui";
import { OnboardingShell, ScreenHeader, ScreenMain } from "./OnboardingShell";
import { useApp } from "./app";
import { Added, useWorking, words, type ModelProps } from "./screens/Model";

const CONTROL = "h-[34px] w-full min-w-0 rounded-control border border-line-strong bg-background px-[12px] text-small font-normal outline-none focus:border-background-ui";

const Field: React.FC<FieldProps> = ({ label, note, help, children }) => (
  <div className="flex flex-col gap-[2px]">
    <span className="text-small font-semibold">
      {label} {note && <span className="ms-[4px] font-normal text-ink-2">{note}</span>}
    </span>
    {children}
    {help}
  </div>
);

const LOOK = { field: Field, input: CONTROL, select: `pick ${CONTROL} cursor-pointer` };

export const OwnServer: React.FC<ModelProps> = (props) => {
  const { servers } = useApp().config;
  const offered = servers.servers.filter((one) => !one.own_row);
  const [of, setOf] = useState(offered[0]);
  // What was typed for one is not for another.
  return <Form key={of.id} of={of} pick={<PickServer offered={offered} picked={of} onPick={setOf} />} {...props} />;
};

const Form: React.FC<ModelProps & { of: Offered; pick: React.ReactNode }> = ({ of, pick, progress, onBack, onContinue }) => {
  const { config, refresh } = useApp();
  const [saving, setSaving] = useState(false);
  const server = useServer({ servers: config.servers, of, draft: { provider: of.providers[0], address: of.address ?? "", model: "" } });
  const { draft, connected, busy } = server;
  const working = useWorking();
  const change = async (name: string) => {
    await bridge.call("config.useProvider", { model: name });
    await refresh();
  };
  /** What is saved does the work from now on where `takes`. */
  const save = async (takes = working === null) => {
    setSaving(true);
    try {
      const name = await server.save();
      if (name === null) return setSaving(false);
      await (takes ? change(name) : refresh());
      onContinue();
    } catch (e) {
      server.fail(words(e));
      setSaving(false);
    }
  };
  return (
    <OnboardingShell
      progress={progress}
      onBack={onBack}
      hint={working !== null && t(connected ? "key.still" : "setup.uses", { name: working })}
      skip={connected && !saving && working !== null ? { label: t("setup.use_it"), act: () => void save(true) } : undefined}
      primary={
        <Button variant="primary" size="lg" disabled={busy || saving || !draft.address.trim()} onClick={() => void (connected ? save() : server.connect())}>
          {t(busy ? "key.checking" : connected ? "common.continue" : "server.connect")}
        </Button>
      }
    >
      <ScreenMain layout="top" align="stretch" header={<ScreenHeader title={t("server.title")} sub={t("server.sub")} />} className="overflow-y-auto">
        <div className="flex w-full flex-col gap-[8px] pb-[6px] text-start">
          <Added all={config.own_models.map(({ name, model }) => ({ title: model, working: !config.provider && config.model === model, use: () => void change(name).catch((e) => server.fail(words(e))) }))} />
          {pick}
          <ServerFields server={server} of={of} look={LOOK} onKeep={() => void save()} />
        </div>
      </ScreenMain>
    </OnboardingShell>
  );
};
