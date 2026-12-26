// The field for OpenAI's key, which the setup's Speech step
// and Settings' Voice page both show.
import React, { useState } from "react";
import { BridgeError } from "./bridge";
import { bridge } from "./host";
import { t } from "./i18n";
import { Button, DoneMark } from "./ui";
import { WebAddress } from "./WebAddress";

/** Whom a key is for, as `keys.save` names them: an account of `crates/model/accounts.json`. */
export type KeyOf = string;

/** The key of the server that writes down what is said, OpenAI's or another that the file names;
 * `kept`: there is one already. */
export const OpenAIKey: React.FC<{ page: string; kept?: boolean }> = ({ page, kept = false }) => {
  const [key, setKey] = useState("");
  const [saved, setSaved] = useState(kept);
  const [problem, setProblem] = useState<string | null>(null);
  const save = async () => {
    try {
      await bridge.call("keys.save", { provider: "speech", key: key.trim() });
      setKey("");
      setSaved(true);
      setProblem(null);
    } catch (e) {
      setProblem(e instanceof BridgeError ? e.message : String(e));
    }
  };
  return (
    <div className="mt-[8px] flex w-full flex-col items-start gap-[4px]">
      <div className="flex w-full items-center gap-[10px]">
        <input
          type="password"
          value={key}
          onChange={(e) => setKey(e.target.value)}
          onKeyDown={(e) => {
            if (e.key !== "Enter" || !key.trim()) return;
            // It saves the key, and does not go on with the setup's step around it.
            e.preventDefault();
            void save();
          }}
          placeholder={saved ? t("keys.replace") : t("keys.paste_yours", { name: "OpenAI" })}
          aria-label={t("keys.of", { name: "OpenAI" })}
          autoComplete="off"
          spellCheck={false}
          className="h-[34px] min-w-0 flex-1 rounded-control border border-line-strong bg-background px-[12px] text-small outline-none focus:border-background-ui"
        />
        <Button variant="primary" disabled={!key.trim()} onClick={save} className="shrink-0 whitespace-nowrap disabled:opacity-50">
          {t("common.save_key")}
        </Button>
        {saved && (
          <span role="status" className="inline-flex items-center gap-[6px] text-small font-semibold text-moss">
            <DoneMark />
            {t("common.saved")}
          </span>
        )}
      </div>
      {!saved && (
        <span className="flex flex-wrap items-baseline gap-x-[8px] text-small text-ink-2">
          {t("keys.get_at")}
          <WebAddress page={page} onOpen={() => void bridge.call("keys.openPage", { provider: "openai" })} />
        </span>
      )}
      {problem && <p role="alert" className="m-0 text-small text-warning">{problem}</p>}
    </div>
  );
};
