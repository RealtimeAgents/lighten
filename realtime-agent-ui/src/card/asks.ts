// A question before an action in the user's words: what would go out, be paid or be lost, and not
// which button is pressed (`about` of `card.question`, docs/code/bridge.md). The app says only what is certain,
// and what is read from the screen stands in quotation marks: it is not the app that says it.
import { listed, t, type Values, wordFor } from "../i18n";
import { visible } from "../visible";
import { seconds } from "./model";

/** The kinds of acts there are words for: `Does` of the protocol. */
export type Does =
  | "send" | "publish" | "submit" | "share" | "pay" | "buy" | "delete" | "trash" | "empty" | "discard" | "grant"
  | "quit" | "close_unsaved" | "close_tabs" | "run" | "paste" | "move" | "rename" | "change" | "password" | "press";

/** The question as facts (`About` of the protocol): each only when it is known. */
export interface About {
  does: Does;
  app: string;
  /** The message that goes out, whole. */
  sends?: string;
  to?: string;
  sent_before_s?: number;
  /** What is pressed, or the field the keys are pressed in. */
  control?: string;
  role?: string;
  keys?: string;
  /** The names of what is deleted, five at most, and how many more there are. */
  what?: string[];
  more?: number;
  tabs?: number;
  /** One yes may do for all of this kind until the task ends. */
  whole_task?: boolean;
}

export interface Words {
  title: string;
  /** The name of the button that pays, when it says how much. */
  amount?: string;
  /** What goes out, as it was typed. */
  sends?: string;
  /** What else is to be known before a yes; `warns` when it is not what one would think. */
  notes: { text: string; warns: boolean }[];
  /** The control or the keys, and where. */
  where: string;
  no: string;
  yes: string;
}

/** What it hands to others, which has to be looked at where it could not be read. */
const HANDS_OVER: readonly Does[] = ["send", "publish", "submit"];
const PAYS: readonly Does[] = ["pay", "buy"];

/** What is deleted: the one thing by its name, of several how many there are. Of a key it is known that
 * nothing brings them back, of a button's name not. */
const deletes = ({ does, keys, what = [], more = 0 }: About): string | undefined => {
  const count = what.length + more;
  if (what.length === 0) return undefined;
  const values: Values = count === 1 ? { name: visible(what[0]) } : { count };
  if (does === "trash") return t(count === 1 ? "asks.trash_named" : "asks.trash_all", values);
  if (keys !== undefined) return t(count === 1 ? "asks.delete_for_good" : "asks.delete_all_for_good", values);
  return t(count === 1 ? "asks.delete_named" : "asks.delete_all", values);
};

/** The names of several, “a.txt”, “b.txt” and 3 more. */
const namesOf = ({ what = [], more = 0 }: About): string | false =>
  what.length + more > 1 && what.length > 0 && listed([...what.map((name) => t("meta.quoted", { what: visible(name) })), ...(more ? [t("asks.more_items", { count: more })] : [])]);

export const wordsOf = (about: About): Words => {
  const { does, keys, tabs, sent_before_s } = about;
  const app = visible(about.app);
  const name = about.control === undefined ? undefined : visible(about.control);
  const amount = PAYS.includes(does) && name !== undefined && /\d/.test(name) ? name : undefined;
  const deleted = deletes(about);
  const warnings = [
    about.sends === undefined && HANDS_OVER.includes(does) && t("asks.unread", { app }),
    PAYS.includes(does) && t(amount ? "asks.payee" : "asks.unread_pay", { app }),
    // The key says that it is for good; a button's name does not. With a name the headline says so.
    does === "delete" && keys !== undefined && deleted === undefined && t("asks.for_good"),
    does === "empty" && t("asks.emptied"),
    does === "close_unsaved" && t("asks.unsaved"),
    does === "paste" && t("asks.pasted", { app }),
    sent_before_s !== undefined && t("asks.sent_before", { time: seconds(sent_before_s * 1000) }),
  ];
  const facts = [
    namesOf(about),
    does === "trash" && keys !== undefined && t("asks.trashed"),
    does === "close_tabs" && tabs !== undefined && t("asks.tabs", { count: tabs }),
    does === "run" && t("asks.typed", { app }),
  ];
  const notes = (texts: (string | false)[], warns: boolean) => texts.filter((text) => text !== false).map((text) => ({ text, warns }));
  const role = (about.role && wordFor("roles", about.role)) ?? "";
  const where = keys
    ? name
      ? t("asks.keys_in", { app, name, keys })
      : t("asks.keys", { app, keys })
    : name
      ? t("asks.where", { app, name, role })
      : t("asks.in_app", { app });
  return {
    title: deleted ?? (does === "send" && about.to ? t("asks.send_to", { to: visible(about.to) }) : t(`asks.${does}`, { app })),
    amount,
    sends: about.sends,
    notes: [...notes(facts, false), ...notes(warnings, true)],
    where,
    no: t(`asks.${does}_no`),
    yes: t(`asks.${does}_yes`),
  };
};

/** What was not done for want of a yes, as short as the headline. */
export const notDone = (about: About | undefined): string => t(about ? `asks.${about.does}_not` : "asks.step_not");

/** The acts that do no harm when they are done once more; of the others one more is another letter,
 * another payment. */
const REPEATABLE: readonly Does[] = ["quit", "close_tabs", "move", "rename"];
/** What became of an action that was not carried out, whatever the user had said to it: nothing was sent or
 * paid by it. One that was cut short may have been. */
const NOT_DONE = ["rejected", "cancelled", "dropped"];
export const wasDone = (status: string | null | undefined): boolean => !NOT_DONE.includes(status ?? "");
export const isRepeatable = (about: About | undefined): boolean => about === undefined || REPEATABLE.includes(about.does);
