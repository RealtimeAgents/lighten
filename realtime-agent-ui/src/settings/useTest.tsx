// "Test": one tiny request to a model, and what came of it.
import React, { useState } from "react";
import { bridge } from "../host";
import { t } from "../i18n";
import type { Asked } from "../trouble";
import { Button, DoneMark, Spinner, WarnMark } from "../ui";
import { useSettingsApp, useSettingsState } from "./app";
import { testWords, type Tested, type TestResult } from "./state";
import { words } from "./ui";

/** One tiny request to an account's model or to one the user added, as `params` of `model.test`
 * name it, `asked` for the words: the button, and under the row what came of it. */
export const useTest = (tested: Tested, params: { account: string } | { model: string }, asked: Asked) => {
  const { store } = useSettingsApp();
  const last = useSettingsState((s) => s.tests[tested]);
  const [testing, setTesting] = useState(false);
  const run = async () => {
    setTesting(true);
    const result = await bridge
      .call<TestResult>("model.test", params)
      .catch((e): TestResult => ({ ok: false, ms: 0, reason: words(e), model: "" }));
    store.getState().tested(tested, result);
    setTesting(false);
  };
  return {
    button: (
      <Button variant="outline" disabled={testing} onClick={run} title={t("test.title")}>
        {t("common.test")}
      </Button>
    ),
    said: (testing || last) && (
      <p role="status" className="m-0 flex min-w-0 items-center gap-[6px] text-small">
        {testing ? <Spinner /> : last!.ok ? <DoneMark /> : <WarnMark />}
        <span className={testing ? "text-ink-2" : last!.ok ? "font-medium text-moss" : "break-words text-warning"}>
          {testing ? t("test.sending") : testWords(last!, asked)}
        </span>
      </p>
    ),
  };
};
