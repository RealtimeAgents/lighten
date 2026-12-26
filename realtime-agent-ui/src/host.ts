import { Bridge } from "./bridge";

interface Host {
  webkit?: { messageHandlers?: Record<"ra" | "ipc", { postMessage: (text: string) => void } | undefined> };
  chrome?: { webview?: { postMessage: (text: string) => void } };
  raBridge?: Bridge;
}

/**
 * The bridge to the app this page runs in: WebKit's message handler `ra` (macOS) or `ipc` (Linux), or
 * WebView2's channel (Windows). It is also `window.raBridge`, where the app delivers.
 */
export const bridge: Bridge = (() => {
  const host = window as unknown as Host;
  const send = (text: string) => {
    const handlers = host.webkit?.messageHandlers;
    const webkit = handlers?.ra ?? handlers?.ipc;
    if (webkit) webkit.postMessage(text);
    else if (host.chrome?.webview) host.chrome.webview.postMessage(text);
    else throw new Error("This page runs only inside Lighten.");
  };
  const made = new Bridge(send);
  host.raBridge = made;
  return made;
})();
