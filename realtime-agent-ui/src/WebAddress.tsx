// A page of the web that the user has to get to. The app opens it in the browser; where nothing opened,
// there is its address, to click once more or to copy into a browser by hand.
import React from "react";
import { t } from "./i18n";
import { CopyButton } from "./ui";

/** "https://platform.openai.com/api-keys" as one reads it out. */
const bare = (page: string) => page.replace(/^https?:\/\//, "").replace(/\/$/, "");

export const WebAddress: React.FC<{ page: string; onOpen: () => void; /** On the blue card. */ onBlue?: boolean }> = ({ page, onOpen, onBlue }) => {
  const tone = onBlue ? "text-white decoration-white/60 hover:decoration-white" : "text-link decoration-link/40 hover:decoration-link";
  const link = `cursor-pointer rounded-[4px] text-start underline underline-offset-[3px] outline-none focus-visible:ring-2 focus-visible:ring-logo-primary ${tone}`;
  return (
    <span className="inline-flex min-w-0 flex-wrap items-baseline gap-x-[14px]">
      <button type="button" data-testid="web-address" onClick={onOpen} className={`${link} wrap-anywhere select-text`}>
        {bare(page)}
      </button>
      <CopyButton text={page} label={t("common.copy_link")} className={`${link} shrink-0 whitespace-nowrap`} />
    </span>
  );
};
