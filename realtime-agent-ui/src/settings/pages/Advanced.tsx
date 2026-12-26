// Advanced: other programs that use the app (through MCP, by its command in the terminal), the
// configuration, also as a file for another computer, and where the keys are.
import React, { useState } from "react";
import { bridge } from "../../host";
import { t } from "../../i18n";
import { system } from "../../system";
import { Button, copy, Switch } from "../../ui";
import { useSettingsApp, useSwitch } from "../app";
import { Carry } from "../Carry";
import CLIENTS from "../mcp-clients.json";
import { PageHead, SettingRow, SettingsGroup, words } from "../ui";

/** What each client is given once, to know of the app (docs/use/mcp.md): a command for a
 * terminal, or lines for its file. */
const Client: React.FC<{ client: { id: string; name: string; file?: string; text: string }; program: string }> = ({ client: { id, name, file, text }, program }) => {
  const [copied, setCopied] = useState(false);
  const own = text.replace("{{program}}", () => program);
  return (
    <div data-client={id} className="flex flex-col gap-[4px]">
      <div className="flex items-end justify-between gap-3">
        <span className="text-small text-ink-2">{file ? t("mcp.into_file", { name, file }) : t("mcp.in_terminal", { name })}</span>
        <Button type="button" variant="outline" aria-label={t("mcp.copy_for", { name })} onClick={() => setCopied(copy(own))}>
          {t(copied ? "common.copied" : "common.copy")}
        </Button>
      </div>
      <pre className="m-0 select-text overflow-x-auto rounded-control border border-line bg-wash px-3 py-2 font-mono text-label leading-[17px]">{own}</pre>
    </div>
  );
};

const Others: React.FC = () => {
  const { settings } = useSettingsApp();
  const { program } = settings.files;
  const mcp = useSwitch("mcp");
  const answers = useSwitch("terminal_answers");
  const [said, setSaid] = useState<{ text: string; failed: boolean } | null>(null);
  // The command is of no use without the switch above it, and adding it is asking for it.
  const add = async () => {
    try {
      const { text } = await bridge.call<{ text: string }>("command.link");
      if (!mcp.on) await mcp.toggle.onChange(true);
      setSaid({ text, failed: false });
    } catch (e) {
      setSaid({ text: words(e), failed: true });
    }
  };
  return (
    <SettingsGroup title={t("advanced.others")}>
      <SettingRow
        {...mcp.row}
        title={t("advanced.mcp")}
        line={t("advanced.mcp_line")}
        below={
          mcp.on &&
          program && (
            <div className="flex flex-col gap-3 pt-[2px]">
              {(system.words === "windows" ? CLIENTS.windows : CLIENTS.mac).map((client) => (
                <Client key={client.id} client={client} program={program} />
              ))}
            </div>
          )
        }
      >
        <Switch {...mcp.toggle} />
      </SettingRow>
      <SettingRow
        id="command"
        title={t("advanced.command")}
        below={said && <p className={`m-0 select-text whitespace-pre-line text-small ${said.failed ? "text-warning" : "text-ink-2"}`}>{said.text}</p>}
      >
        <Button type="button" variant="outline" onClick={() => void add()}>
          {t("common.add")}
        </Button>
      </SettingRow>
      <SettingRow {...answers.row} title={t("advanced.answers")} line={t("advanced.answers_line")}>
        <Switch {...answers.toggle} />
      </SettingRow>
    </SettingsGroup>
  );
};

const Files: React.FC = () => {
  const { files } = useSettingsApp().settings;
  const [problem, setProblem] = useState<string | null>(null);
  const show = (name: "config" | "keys", path: string) => (
    <Button variant="outline" title={path} onClick={() => bridge.call("files.reveal", { name }).then(() => setProblem(null), (e) => setProblem(words(e)))}>
      {t("system.show")}
    </Button>
  );
  return (
    <SettingsGroup title={t("advanced.files")}>
      <SettingRow id="config" title={t("advanced.config")} problem={problem}>
        {show("config", files.config)}
      </SettingRow>
      <Carry />
      <SettingRow id="keys" title={t("advanced.keys")} line={files.keys === "file" ? t("advanced.keys_line") : undefined}>
        {files.keys === "file" ? show("keys", files.keys_place) : <span className="text-body text-ink-2">{files.keys_place.charAt(0).toUpperCase() + files.keys_place.slice(1)}</span>}
      </SettingRow>
    </SettingsGroup>
  );
};

export const Advanced: React.FC = () => (
  <>
    <PageHead title={t("pages.advanced")} />
    {system.has.mcp && <Others />}
    <Files />
  </>
);
