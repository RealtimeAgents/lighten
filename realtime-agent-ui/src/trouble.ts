// Why a model could not be asked, in the user's words: who refused, why, and the one thing to do now.
// The app tells the kinds apart (`kind` of `model.test` and `keys.check`, docs/code/bridge.md); a status code
// is never shown.
import { language, t } from "./i18n";

export type TroubleKind =
  | "key"
  | "signed_out"
  | "quota"
  | "no_plan"
  | "expired"
  | "unreachable"
  | "blocked"
  | "busy"
  | "no_list"
  | "no_model"
  | "format"
  | "no_pictures"
  | "context"
  | "memory"
  | "thinks"
  | "other";

/** What one tiny request to a model came to. */
export interface Tried {
  ok: boolean;
  ms: number;
  /** What the provider said, and the kind of it; absent when all went well. */
  reason?: string;
  kind?: TroubleKind;
  /** In how many seconds a limit is over, where the provider says. */
  wait_s?: number;
  /** Of `models.check`, once the model answered: whether it takes pictures. */
  pictures?: boolean;
  /** Of `models.check`: the model thinks before it writes and cannot leave it. */
  thinks?: boolean;
  /** Of `keys.check`, for a key without billing: the first model wants money, and the one that does not
   * was asked in its place. What the two are called, and what the user should know of such a key by the
   * provider's terms. */
  free?: { title: string; first: string; terms: string | null };
}

/** Whom was asked: by a key, by the ChatGPT plan, or a server of the user's own. */
export type Asked = {
  name: string;
  /** It is known that no key went along. */
  keyless?: boolean;
} & (
  | { by: "key" | "plan" }
  /** `context`: how many tokens a model is to have room for (`servers` of `config.get`). */
  | { by: "server"; context: number }
);

/** The way out: the provider's page, once more, a new sign-in, a key in the plan's place, the name of a
 * model typed, or another way to speak with the server. */
export type Way = "page" | "again" | "sign_in" | "use_key" | "type" | "format";

export interface Trouble {
  title: string;
  line: string;
  way: Way;
  /** The key may be right all the same: it can be kept. */
  mayBeRight: boolean;
}

/** "Thu 9:00 AM", "周四 09:00"; without the day when it is within the next hours. */
export const back = (seconds: number): string => {
  const then = Date.now() + seconds * 1000;
  const say = (options: Intl.DateTimeFormatOptions) => new Intl.DateTimeFormat(language(), options).format(then);
  return [seconds > 20 * 3600 && say({ weekday: "short" }), say({ hour: "numeric", minute: "2-digit" })].filter(Boolean).join(" ");
};

export const troubleOf = ({ kind = "other", reason, wait_s }: Tried, asked: Asked): Trouble => {
  const { name, by, keyless } = asked;
  switch (kind) {
    case "key":
      if (keyless) return { title: t("trouble.wants_key", { name }), line: t("trouble.wants_key_line"), way: "again", mayBeRight: false };
      return { title: t("trouble.key", { name }), line: t("trouble.key_line"), way: "page", mayBeRight: false };
    case "signed_out":
      return { title: t("trouble.signed_out"), line: t("trouble.signed_out_line"), way: "sign_in", mayBeRight: false };
    case "quota":
      if (by === "plan") return { title: t("trouble.plan_used"), line: wait_s ? t("trouble.plan_back", { when: back(wait_s) }) : t("trouble.plan_later"), way: "use_key", mayBeRight: true };
      // A limit that is over by itself is no want of money.
      return wait_s
        ? { title: t("trouble.limit", { name }), line: t("trouble.limit_back", { when: back(wait_s) }), way: "again", mayBeRight: true }
        : { title: t("trouble.no_credit", { name }), line: t("trouble.no_credit_line"), way: "page", mayBeRight: true };
    case "no_plan":
      return { title: t("trouble.no_plan"), line: t("trouble.no_plan_line"), way: "page", mayBeRight: false };
    case "expired":
      return { title: t("trouble.expired"), line: t("trouble.expired_line"), way: "sign_in", mayBeRight: false };
    case "blocked":
      return { title: t("trouble.blocked", { name }), line: t("trouble.blocked_line"), way: "again", mayBeRight: true };
    case "unreachable":
      return by === "server"
        ? { title: t("trouble.silent"), line: t("trouble.silent_line"), way: "again", mayBeRight: true }
        : { title: t("trouble.unreachable", { name }), line: t("trouble.unreachable_line"), way: "again", mayBeRight: true };
    case "busy":
      return { title: t("trouble.busy", { name }), line: t("trouble.busy_line"), way: "again", mayBeRight: true };
    case "no_list":
      return { title: t("trouble.no_list"), line: t("trouble.no_list_line"), way: "type", mayBeRight: true };
    case "format":
      return { title: t("trouble.format", { name }), line: t("trouble.format_line"), way: "format", mayBeRight: true };
    case "no_model":
      return { title: t("trouble.no_model", { name }), line: t("trouble.no_model_line"), way: "again", mayBeRight: true };
    case "no_pictures":
      return { title: t("trouble.no_pictures"), line: t("trouble.no_pictures_line"), way: "again", mayBeRight: true };
    case "memory":
      return { title: t("trouble.memory"), line: t("trouble.memory_line"), way: "again", mayBeRight: true };
    case "thinks":
      return { title: t("trouble.thinks"), line: t("trouble.thinks_line"), way: "again", mayBeRight: true };
    case "context":
    case "other":
      // An account's model is asked next to nothing: there it is something else.
      if (kind === "context" && asked.by === "server") return { title: t("trouble.context"), line: t("trouble.context_line", { tokens: asked.context }), way: "again", mayBeRight: true };
      return { title: t("trouble.other", { name }), line: reason ?? t("test.no_reason"), way: "again", mayBeRight: true };
  }
};
