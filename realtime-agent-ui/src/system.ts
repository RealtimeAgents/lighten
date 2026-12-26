// What this computer and its parts are called: the pages are the same on every system. The system is
// known from the way the page talks to the app (host.ts), before the first word is on the screen.
// Where one has other words than the other, the word files have both (`t`, i18n.ts).

const mac = {
  /** Which of the word files' second words are its own. */
  words: undefined as "windows" | "linux" | undefined,
  modifiers: { control: "⌃", option: "⌥", shift: "⇧", command: "⌘" } as Record<string, string>,
  /** As it is printed on the key: not everybody knows the signs. */
  printed: { control: "Control", option: "Option", shift: "Shift", command: "Command" } as Record<string, string>,
  /** Between the keys of a hot key in a line of text. */
  joint: "",
  /** The ways to be heard beside a model of the list (`ENGINES`) that the app has here. */
  engines: ["apple", "whisper", "openai", "off"] as readonly string[],
  /** The permissions that this system has its user give (`permissions.*`), in the setup's order. What
   * is not among them an app has here without asking, and no page speaks of it. */
  asks: ["accessibility", "screen_recording", "microphone"] as readonly ("accessibility" | "screen_recording" | "microphone")[],
  /** The parts of the app that are here: Settings offers none that is not. `figures`: the avatar may be
   * another than Bolt, one of a folder of the user's too. */
  has: { live: true, avatar: true, figures: true, mcp: true },
};

const windows: typeof mac = {
  words: "windows",
  modifiers: { control: "Ctrl", option: "Alt", shift: "Shift", command: "Win" },
  printed: { control: "Ctrl", option: "Alt", shift: "Shift", command: "Win" },
  joint: "+",
  engines: ["off"],
  asks: ["microphone"],
  has: { live: true, avatar: true, figures: false, mcp: true },
};

const linux: typeof mac = {
  ...windows,
  words: "linux",
  modifiers: { ...windows.modifiers, command: "Super" },
  printed: { ...windows.printed, command: "Super" },
  asks: [],
  has: { live: false, avatar: false, figures: false, mcp: false },
};

const host = globalThis as {
  chrome?: { webview?: unknown };
  webkit?: { messageHandlers?: { ipc?: unknown } };
};
export const system = host.chrome?.webview ? windows : host.webkit?.messageHandlers?.ipc ? linux : mac;
