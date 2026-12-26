// A command as the model wrote it, in a few words for the user: "Click Send", with no numbers of a place.
import { t } from "../i18n";

/** The most characters of a command without a name that a line shows. */
const COMMAND_CHARS = 56;
const shortened = (text: string, most: number) => (text.length > most ? `${text.slice(0, most - 1).trimEnd()}…` : text);

/** The commands whose first word has words of its own (`live_did`) when they name what they act on. */
const VERBS = ["click", "double", "triple", "right", "middle", "move", "drag", "scroll", "mousedown", "mouseup"] as const;

/** The commands that say themselves what they act on: an app, the text, the keys. */
const TOLD = ["open", "type", "press"] as const;
/** The words of the others without a name, whose numbers say nothing to a user (`live_did.…_plain`). */
const PLAIN = {
  click: "click", double: "click", triple: "click", right: "click", middle: "click",
  move: "move", hover: "move", drag: "drag", scroll: "scroll", wait: "wait",
  mousedown: "hold", keydown: "hold", hold: "hold", mouseup: "release", keyup: "release", release: "release",
} as const;

/** The command in a few words: its verb and the name it gave what it acts on, or what it says
 * itself; the command as it is, when it is none of these. */
export const commandWords = (line: string, most = COMMAND_CHARS): string => {
  const named = /^\((.+?)\)\s+(\S+)/.exec(line.trim());
  if (named) {
    const [, what, first] = named;
    const verb = VERBS.find((one) => one === first);
    return verb ? t(`live_did.${verb}`, { what }) : `${first[0].toUpperCase() + first.slice(1)} ${what}`;
  }
  const own = line.trim();
  // The model can call with a line of nothing; the core refuses it and tells it like any other.
  if (!own) return t("live_did.nothing");
  const [first, ...rest] = own.split(/\s+/);
  const told = TOLD.find((one) => one === first);
  if (told && rest.length) return t(`live_did.${told}`, { what: shortened(own.slice(first.length).trim(), most) });
  if (first in PLAIN) return t(`live_did.${PLAIN[first as keyof typeof PLAIN]}_plain`);
  const cut = shortened(own, most);
  return cut[0].toUpperCase() + cut.slice(1);
};
