// Which language the page speaks: the app decides it (`appearance.language` in the configuration,
// else the system's) and says so before the page's first word, and again when it changes
// (`system.info` and `language.changed`, docs/code/bridge.md).
import { createStore } from "zustand/vanilla";
import { bridge } from "./host";
import { i18n, language, t, type Key } from "./i18n";
import "./styles/breaks.css";

interface Spoken {
  language: string;
  /** What the user chose; null to follow the system. */
  setting: string | null;
}

/** What the user chose, for the setup's switch. */
export const chosen = createStore<{ setting: string | null }>()(() => ({ setting: null }));

/** Asks the app for the language and follows it from then on; the page's title is `title`. */
export const speak = async (title: Key): Promise<void> => {
  const take = (spoken: Spoken) => {
    chosen.setState({ setting: spoken.setting });
    void i18n.changeLanguage(spoken.language);
    // For the system's fonts and for who reads the page aloud.
    document.documentElement.lang = language();
    document.title = t(title);
  };
  bridge.on<Spoken>("language.changed", take);
  take(await bridge.call<Spoken>("system.info"));
};
