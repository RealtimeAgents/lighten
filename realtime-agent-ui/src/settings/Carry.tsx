// The user's configuration as one file, for another computer of theirs. A file that is picked is looked at first:
// the row says what is in it, and nothing changes before the user's yes.
import React, { useEffect, useRef, useState } from "react";
import { bridge } from "../host";
import { listed, t } from "../i18n";
import { Button } from "../ui";
import { useSettingsApp } from "./app";
import { useEscape } from "./escape";
import { Link, SettingRow, words } from "./ui";

/** `configuration.look`: how many of each are in the file, its teams in Python by their files, and the servers
 *  its models are at that this computer does not know. */
interface Holds {
  teams: number;
  python: string[];
  policies: number;
  tools: number;
  memories: number;
  servers: string[];
}

/** The file as text, for the bridge. */
const inBase64 = (file: File) =>
  new Promise<string>((done, failed) => {
    const reader = new FileReader();
    reader.onload = () => done((reader.result as string).split(",")[1] ?? "");
    reader.onerror = () => failed(reader.error);
    reader.readAsDataURL(file);
  });

export const Carry: React.FC = () => {
  const { refresh } = useSettingsApp();
  const file = useRef<HTMLInputElement>(null);
  const [picked, setPicked] = useState<{ name: string; holds: Holds } | null>(null);
  const [said, setSaid] = useState<"exported" | "imported" | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  useEscape(picked !== null, () => setPicked(null));
  // What is to be answered may come under the window's edge.
  const asks = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (picked) asks.current!.scrollIntoView({ block: "nearest" });
  }, [picked]);
  const run = async (what: () => Promise<void>) => {
    setBusy(true);
    setProblem(null);
    setSaid(null);
    try {
      await what();
    } catch (e) {
      setProblem(words(e));
    }
    setBusy(false);
  };
  const look = (one: File) =>
    run(async () => {
      setPicked(null);
      const holds = await bridge.call<Holds>("configuration.look", { file: await inBase64(one) });
      setPicked({ name: one.name, holds });
    });
  const take = () =>
    run(async () => {
      await bridge.call("configuration.import");
      setPicked(null);
      await refresh();
      setSaid("imported");
    });
  const all = ({ teams, policies, tools, memories }: Holds) => [
    t("carry.settings"),
    ...(teams ? [t("carry.teams", { count: teams })] : []),
    ...(policies ? [t("carry.policies", { count: policies })] : []),
    ...(tools ? [t("carry.tools", { count: tools })] : []),
    ...(memories ? [t("carry.memories", { count: memories })] : []),
  ];
  return (
    <SettingRow
      id="carry"
      title={t("carry.title")}
      line={t("carry.line")}
      problem={problem}
      below={
        picked ? (
          <div ref={asks} className="flex scroll-mb-4 flex-col gap-3 pt-[2px]">
            <div className="flex flex-col gap-1 text-small leading-[19px]">
              <p className="m-0 wrap-anywhere">{t("carry.holds", { file: picked.name, what: listed(all(picked.holds)) })}</p>
              {picked.holds.python.length > 0 && <p className="m-0 wrap-anywhere">{t("carry.python", { files: listed(picked.holds.python) })}</p>}
              {picked.holds.servers.length > 0 && <p className="m-0 wrap-anywhere">{t("carry.servers", { servers: listed(picked.holds.servers) })}</p>}
              <p className="m-0 text-ink-2">{t("carry.replaces")}</p>
            </div>
            <div className="flex justify-end gap-2">
              <Button variant="outline" onClick={() => setPicked(null)}>
                {t("common.cancel")}
              </Button>
              <Button disabled={busy} onClick={() => void take()}>
                {t("carry.import_now")}
              </Button>
            </div>
          </div>
        ) : (
          said && (
            <p role="status" className="m-0 flex flex-wrap gap-x-2 text-small text-ink-2">
              {t(said === "exported" ? "carry.exported" : "carry.imported")}
              {said === "imported" && <Link onClick={() => bridge.call("files.reveal", { name: "before_import" }).catch((e) => setProblem(words(e)))}>{t("system.show")}</Link>}
            </p>
          )
        )
      }
    >
      <Button
        variant="outline"
        disabled={busy}
        onClick={() =>
          void run(async () => {
            await bridge.call("configuration.export");
            setSaid("exported");
          })
        }
      >
        {t("carry.export")}
      </Button>
      <Button variant="outline" disabled={busy} onClick={() => file.current!.click()}>
        {t("carry.import")}
      </Button>
      <input
        ref={file}
        type="file"
        accept=".zip,application/zip"
        hidden
        aria-label={t("carry.import")}
        onChange={(e) => {
          const one = e.target.files?.[0];
          // The same file can be picked again.
          e.target.value = "";
          if (one) void look(one);
        }}
      />
    </SettingRow>
  );
};
