// Live mode's first-time sheet (live.html): what is sent and to whom, what it may cost and how it
// ends, with Not now and Turn on Live. The app shows it in a panel of its own before Live is turned
// on for the first time, and starts Live only on a yes (docs/code/bridge.md, "The Live sheet"); it tells the
// app its height, which follows its text.
import "../styles/fonts.css";
import "./live.css";
import { bridge } from "../host";
import { i18n, t, type Key, type Values } from "../i18n";
import { speak } from "../language";

const sheet = document.getElementById("sheet")!;

for (const [id, yes] of [["yes", true], ["no", false]] as const)
  document.getElementById(id)!.addEventListener("click", () => void bridge.call("live.answer", { yes }));

/** How long Live stays on by itself; whose model it talks with, whose key pays, and about what it costs. */
type Ready = { idle_minutes: number; to: string; key: string; costs: string | null };

const start = async () => {
  const [, { idle_minutes, to, key, costs }] = await Promise.all([speak("live_sheet.title"), bridge.call<Ready>("live.ready")]);
  /** Puts in every element its words, by its id. */
  const say = () => {
    const put = (id: string, words: Key, values?: Values) => (document.getElementById(id)!.textContent = t(words, values));
    for (const id of ["title", "is", "no", "yes"] as const) put(id, `live_sheet.${id}`);
    put("sent", "live_sheet.sent", { to });
    if (costs === null) put("costs", "live_sheet.costs_unsaid", { key });
    else put("costs", "live_sheet.costs", { costs, key });
    put("ends", "live_sheet.ends", { count: idle_minutes });
  };
  say();
  i18n.on("languageChanged", say);

  let told = -1;
  new ResizeObserver(() => {
    const height = Math.ceil(sheet.getBoundingClientRect().height);
    if (height === told) return;
    told = height;
    void bridge.call("live.size", { height });
  }).observe(sheet);
};

void start();
