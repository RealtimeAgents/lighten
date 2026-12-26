import React from "react";
import ReactDOM from "react-dom/client";
import "../styles/fonts.css";
import "./card.css";
import { bridge } from "../host";
import { speak } from "../language";
import type { TextSize } from "../settings/state";
import type { Standing } from "../standing";
import { CardView } from "./Card";
import type { Step } from "./model";
import { noticeMs, type Question, type Talk } from "./panel";
import { createCardStore } from "./store";

// The app sends the steps of the latest task as `card.progress` events and the view hot key as
// `card.view`, from its answer to `card.ready` on, and a click on the arrow beside Stop as `card.arrow`; the page tells it its size, which follows what
// it shows, the × on a result, and a click on its idle line, which the app answers by opening its
// task input over the bar (docs/code/bridge.md).
const store = createCardStore(() => performance.now());
bridge.on<Step>("card.progress", (step) => store.add(step));
bridge.on<Standing>("card.standing", (standing) => store.setStanding(standing));
bridge.on("card.view", () => store.switchView());
bridge.on("card.arrow", () => store.toggleExpanded());
bridge.on("card.reopen", () => store.reopen());

// What the app says besides the task, for the one panel (docs/code/bridge.md): each stands on the card
// until the app says otherwise, but a notice, which goes by itself after a while.
let noticeTimer = 0;
bridge.on<{ text: string }>("card.notice", ({ text }) => {
  clearTimeout(noticeTimer);
  store.setNotice(text || null);
  if (text) noticeTimer = window.setTimeout(() => store.setNotice(null), noticeMs(text));
});
bridge.on<Question | null>("card.question", (question) => store.ask(question));
bridge.on<Talk>("card.listening", (talk) => store.setTalk(talk));
bridge.on<{ hidden: boolean; bolt?: boolean }>("card.avatar", ({ hidden, bolt }) => store.setAvatarHidden(hidden, bolt));
bridge.on<{ name: string | null }>("card.driver", ({ name }) => store.setDriver(name));
bridge.on<{ words: string | null }>("card.live", ({ words }) => store.setLive(words));

let told = "";
const tellSize = () => {
  const card = document.querySelector<HTMLElement>("[data-testid=card]");
  const box = card?.getBoundingClientRect();
  const size = { width: Math.ceil(box?.width ?? 0), height: Math.ceil(box?.height ?? 0) };
  if (JSON.stringify(size) === told) return;
  told = JSON.stringify(size);
  void bridge.call("card.size", size);
};
// The root is as wide as the page whatever the card is: what the card shows is watched too.
new ResizeObserver(tellSize).observe(document.getElementById("root")!);
store.subscribe(() => requestAnimationFrame(tellSize));

const start = async () => {
  const [, ready] = await Promise.all([
    speak("titles.card"),
    bridge.call<{ view_key: string | null; expanded: boolean; time: boolean; idle: boolean; start_key: string | null; text: TextSize }>("card.ready"),
  ]);
  document.documentElement.dataset.text = ready.text;
  store.setViewKey(ready.view_key);
  store.setExpanded(ready.expanded);
  store.setTimed(ready.time);
  store.setIdle(ready.idle, ready.start_key);
  ReactDOM.createRoot(document.getElementById("root")!).render(
    <React.StrictMode>
      <CardView
        store={store}
        onClose={() => {
          store.close();
          void bridge.call("card.close");
        }}
        onHistory={() => void bridge.call("card.history")}
        onInput={() => void bridge.call("card.input")}
        onPress={() => void bridge.call("card.press")}
        onAnswer={(answer) => void bridge.call("card.answer", { yes: answer !== "no", ...(answer === "yes_for_task" && { whole_task: true }) })}
        onFolder={() => void bridge.call("card.folder")}
        onModels={() => void bridge.call("card.models")}
        onAgain={(text) => void bridge.call("card.again", { text })}
        onPause={(pause, answer) => void bridge.call("card.pause", { pause, answer })}
        onPolicy={(question, answer, policy) => void bridge.call("card.policy", { question, answer, ...(policy !== undefined && { policy }) })}
        onShowAvatar={() => void bridge.call("card.avatar.show")}
      />
    </React.StrictMode>,
  );
};

void start();
