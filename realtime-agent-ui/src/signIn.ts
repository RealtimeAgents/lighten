// The sign-in with a ChatGPT plan, as `chatgpt.step` events report it (docs/code/bridge.md). It goes on while
// the user looks at another step of the setup or another page of Settings, so its state lives here,
// outside any one of them.
import { createStore } from "zustand/vanilla";
import { useStore } from "zustand";
import { bridge } from "./host";
import { BridgeError } from "./bridge";
import { t } from "./i18n";
import { troubleOf, type Trouble, type TroubleKind } from "./trouble";

export type SignIn =
  | { state: "idle" }
  | { state: "starting" }
  /** The user is to enter it on `page`. */
  | { state: "code"; code: string; page: string }
  | { state: "signing_out" }
  | { state: "failed"; detail: string; kind?: TroubleKind };

type Step = { step: string; code?: string; page?: string; detail?: string; kind?: TroubleKind };

const store = createStore<{ now: SignIn }>()(() => ({ now: { state: "idle" } }));
export const setSignIn = (now: SignIn) => store.setState({ now });
export const useSignIn = (): SignIn => useStore(store, (s) => s.now);

bridge.on<Step>("chatgpt.step", (step) =>
  setSignIn(
    step.step === "code"
      ? { state: "code", code: step.code ?? "", page: step.page ?? "" }
      : step.step === "signed_in"
        ? { state: "idle" }
        : { state: "failed", detail: step.detail ?? "", kind: step.kind },
  ),
);

/** `then` runs each time somebody has signed in; the function returned stops that. */
export const onSignedIn = (then: () => void) => bridge.on<Step>("chatgpt.step", (step) => step.step === "signed_in" && then());

export const startSignIn = async () => {
  setSignIn({ state: "starting" });
  await bridge.call("chatgpt.signIn").catch((e) => setSignIn({ state: "failed", detail: e instanceof BridgeError ? e.message : String(e) }));
};

export const cancelSignIn = async () => {
  await bridge.call("chatgpt.cancel");
  setSignIn({ state: "idle" });
};

/** Why a sign-in did not come to its end, and the way out: once more, with another code. */
export const signInTrouble = ({ kind = "other", detail }: Extract<SignIn, { state: "failed" }>): Trouble =>
  kind === "other"
    ? { title: t("trouble.sign_in"), line: detail, way: "sign_in", mayBeRight: false }
    : { ...troubleOf({ ok: false, ms: 0, kind, reason: detail }, { name: "ChatGPT", by: "plan" }), way: "sign_in", mayBeRight: false };
