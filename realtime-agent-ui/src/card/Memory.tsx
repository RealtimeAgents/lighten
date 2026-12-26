// What the card says of the user's memory: a quiet line under the result for what was remembered or
// forgotten as they asked, with the way back, and, one at a time, what they are asked about.
import React from "react";
import { t } from "../i18n";
import { visible } from "../visible";
import type { MemoryStep } from "./model";

type Answer = (question: number, answer: "keep" | "drop" | "never") => void;

/** Whether something is to be remembered: with no answer it is not. */
export const MemoryAsk: React.FC<{ ask: MemoryStep; onAnswer: Answer }> = ({ ask, onAnswer }) => (
  <div className="question policy" data-testid="card-memory-ask" role="group" aria-label={t("memory.asks")}>
    <p>{visible(ask.text)}</p>
    <p className="asks-it">{t("memory.asks")}</p>
    <div className="answers">
      <button type="button" className="quiet" onClick={() => onAnswer(ask.question, "never")}>
        {t("memory.never")}
      </button>
      <button type="button" onClick={() => onAnswer(ask.question, "drop")}>
        {t("memory.no")}
      </button>
      <button type="button" className="yes" onClick={() => onAnswer(ask.question, "keep")}>
        {t("memory.yes")}
      </button>
    </div>
  </div>
);

export const MemoryLines: React.FC<{ lines: MemoryStep[]; onAnswer: Answer }> = ({ lines, onAnswer }) => (
  <>
    {lines.map((one) => (
      <p key={one.question} className="remembers" data-testid="card-memory" role="status">
        <span>{t(one.event === "forgot" ? "memory.gone_now" : "memory.kept_now", { text: visible(one.text) })}</span>
        <button type="button" onClick={() => onAnswer(one.question, "drop")}>
          {t("memory.undo")}
        </button>
      </p>
    ))}
  </>
);
