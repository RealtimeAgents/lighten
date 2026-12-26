// What went wrong with a model or a key, with the button that is the way out of it (trouble.ts).
import React from "react";
import { t } from "./i18n";
import type { Trouble } from "./trouble";
import { Button, TextLink, WarnMark } from "./ui";
import { WebAddress } from "./WebAddress";

interface Note {
  trouble: Trouble;
  /** The button's words, and what it does. */
  button: string;
  onWay: () => void;
  /** The page the button opens. */
  page?: string;
  onKeep?: () => void;
}

export const TroubleNote: React.FC<Note> = ({ trouble, button, onWay, page, onKeep }) => (
  <div role="alert" data-testid="trouble" className="flex w-full animate-rise items-start gap-[10px] rounded-card bg-warning-wash px-[16px] py-[12px] text-start text-small leading-[1.45]">
    <span className="mt-[2px]">
      <WarnMark />
    </span>
    <span className="min-w-0 flex-1 wrap-anywhere">
      <b className="block font-[650]">{trouble.title}</b>
      {trouble.line}
      {page && (
        <span className="block">
          <WebAddress page={page} onOpen={onWay} />
        </span>
      )}
    </span>
    <span className="flex shrink-0 flex-row-reverse items-center gap-[14px]">
      <Button type="button" variant="outline" onClick={onWay}>
        {button}
      </Button>
      {onKeep && trouble.mayBeRight && <TextLink onClick={onKeep}>{t("trouble.keep")}</TextLink>}
    </span>
  </div>
);
