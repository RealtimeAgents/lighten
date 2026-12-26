// A figure of the user's own: a program somebody wrote, `figure.js`, which the user said yes to. It
// draws and does nothing else. So it runs in a worker, where there is no page and no bridge to the
// app, and has a canvas of its own to draw on. The worker is made from the text the app read and the
// user allowed, and not from an address: made so it keeps the page's own rules (avatar.html), which
// give it no network and no other code. What it says is a box, a face and a move, and is looked at
// here; what the user does is the page's, which takes it from the mouse.
import type { Box } from "./bubbles";
import type { Load } from "./figure";
import behind from "./own-worker.js?raw";

/** A figure that has not begun after this long never does. */
const WAIT_MS = 10_000;
/** The longest name of a face or a move. */
const NAME_CHARS = 40;

/** What `figure.js` says. */
type Said = { tell?: Record<string, unknown>; bounds?: Partial<Record<keyof Box, unknown>> | null; problem?: string };

/** The figure whose code is `code`. */
export const own =
  (code: string): Load =>
  ({ box, url, tell }) =>
    new Promise((resolve, reject) => {
      const [width, height, scale] = [box.clientWidth, box.clientHeight, window.devicePixelRatio];
      const canvas = document.createElement("canvas");
      [canvas.width, canvas.height] = [width * scale, height * scale];
      box.append(canvas);
      const address = URL.createObjectURL(new Blob([code, "\n", behind], { type: "text/javascript" }));
      const worker = new Worker(address, { type: "module" });
      const ask = (...what: unknown[]) => worker.postMessage(what);

      const fails = (why: string) => {
        clearTimeout(waiting);
        worker.terminate();
        reject(new Error(why));
      };
      const waiting = window.setTimeout(() => fails("figure.js does not begin."), WAIT_MS);
      worker.onerror = (e) => fails(e.message || "figure.js does not run.");
      /** The box it stands in, no larger than its area. */
      const boxOf = (said: Said["bounds"]): Box | null => {
        const [x, y, w, h] = [said?.x, said?.y, said?.w, said?.h].map(Number);
        const fits = x >= 0 && y >= 0 && w > 0 && h > 0 && x + w <= width && y + h <= height;
        return fits ? { x, y, w, h } : null;
      };
      /** Its face and its move, by names of its own: two texts. */
      const names = (said: Record<string, unknown>) => {
        for (const what of ["expression", "motion"]) if (typeof said[what] === "string") tell({ [what]: said[what].slice(0, NAME_CHARS) });
      };
      worker.onmessage = ({ data }: MessageEvent<Said>) => {
        if (data.tell) return names(data.tell);
        if (data.problem !== undefined) return fails(String(data.problem));
        const bounds = boxOf(data.bounds);
        if (!bounds) return fails("The bounds of figure.js are no box within its area.");
        clearTimeout(waiting);
        // From here on what goes wrong in it is its own: its picture stays as it is.
        worker.onerror = null;
        worker.onmessage = ({ data }: MessageEvent<Said>) => data.tell && names(data.tell);
        resolve({
          bounds: () => bounds,
          show: (now) => ask("show", now),
          look: (x, y) => ask("look", x, y),
          moment: (moment) => ask("moment", moment),
        });
      };
      const its = canvas.transferControlToOffscreen();
      worker.postMessage(["load", { canvas: its, width, height, scale, url }], [its]);
    });
