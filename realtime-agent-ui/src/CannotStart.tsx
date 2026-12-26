// What a page shows when the app cannot tell it what it needs to begin, as when the configuration
// file does not read: a window with nothing in it would leave the user without a word.
import React from "react";
import { t } from "./i18n";
import { Button } from "./ui";

export const CannotStart: React.FC<{ error: unknown; /** Shows the file in the system's file browser, where the page can ask for it. */ onShowFile?: () => void }> = ({ error, onShowFile }) => (
  <div className="flex h-screen select-none flex-col items-center justify-center gap-[14px] bg-background px-gutter text-center font-ui text-text">
    <h1 className="m-0 font-display text-title font-[650] leading-[1.15]">{t("cannot_start.title")}</h1>
    <p role="alert" className="m-0 max-w-[560px] text-small text-warning wrap-anywhere">
      {error instanceof Error ? error.message : String(error)}
    </p>
    <div className="flex gap-[10px]">
      {onShowFile && (
        <Button variant="outline" onClick={onShowFile}>
          {t("cannot_start.show")}
        </Button>
      )}
      <Button onClick={() => location.reload()}>{t("common.try_again")}</Button>
    </div>
  </div>
);
