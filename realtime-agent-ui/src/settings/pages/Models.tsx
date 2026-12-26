// Models, in two layers: where they come from (../Sources.tsx) and which can be used
// (../Catalogue.tsx); and who else can be given a job: the coding agents. Nothing here says who uses
// what: that is the Team page's.
import React, { useCallback, useEffect, useRef, useState } from "react";
import { bridge } from "../../host";
import { system } from "../../system";
import { language, t } from "../../i18n";
import { Catalogue, type Offer } from "../Catalogue";
import { CliAgents } from "../CliAgents";
import { Sources, type Source } from "../Sources";
import { useSettingsApp } from "../app";
import { PageHead, words } from "../ui";

export const Models: React.FC = () => {
  const { config } = useSettingsApp();
  const [there, setThere] = useState<{ sources: Source[]; offers: Offer[] } | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  // It is read again before the first answer is there: an earlier one that comes later is old.
  const asked = useRef(0);
  const load = useCallback(async () => {
    const nth = ++asked.current;
    try {
      const [{ sources }, { models }] = await Promise.all([bridge.call<{ sources: Source[] }>("models.sources"), bridge.call<{ models: Offer[] }>("models.catalogue")]);
      if (nth !== asked.current) return;
      // Where there is no Live, there is nothing to do with who only talks.
      setThere({ sources, offers: models.filter((one) => system.has.live || !one.can.includes("live")) });
      setProblem(null);
    } catch (e) {
      setProblem(words(e));
    }
  }, []);
  const accounts = JSON.stringify(config.signed_in);
  useEffect(() => void load(), [load, accounts, language()]);
  // What is known stands there at once; whoever was not asked for a day, or never, is asked meanwhile.
  useEffect(() => {
    void bridge.call<{ changed: boolean }>("models.ask").then(({ changed }) => (changed ? load() : undefined));
  }, [load, accounts]);
  return (
    <>
      <PageHead title={t("pages.models")} />
      {problem && <p role="alert" className="m-0 text-small text-warning">{problem}</p>}
      {there && (
        <>
          <Sources sources={there.sources} reload={load} />
          <Catalogue sources={there.sources} offers={there.offers} reload={load} />
        </>
      )}
      <CliAgents />
    </>
  );
};
