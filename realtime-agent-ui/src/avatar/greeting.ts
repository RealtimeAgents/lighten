// How the figure comes in once the setup is done (`avatar.hello`, docs/code/bridge.md): it leaps up beside the
// setup's window in a burst of water bubbles, is glad, blows the bubbles of its menu, each with its name
// beside it this once, and says where it is to be found from now on. What moves is avatar.css's
// (`body[data-greets]`); here is when.

/** When each part begins, in milliseconds from the leap on. Named after what main.ts does then. */
export const PARTS = { menu: 1100, glad: 1150, words: 2350 } as const;
/** The room over the figure that the bubbles rise in: as much as the page has there. */
export const RISE = 320;

/** The bubbles that rise around a figure `height` tall and are gone: how large, how far and when differs. */
export const rising = (height: number, n = 26): HTMLElement[] =>
  Array.from({ length: n }, () => {
    const one = document.createElement("i");
    const between = (from: number, to: number) => from + Math.random() * (to - from);
    const size = between(7, 24);
    one.style.width = one.style.height = `${size}px`;
    one.style.setProperty("--to-x", `${between(-140, 160)}px`);
    one.style.setProperty("--to-y", `${-between(0.4 * height, height / 2 + RISE - 30)}px`);
    one.style.animationDelay = `${between(350, 1350)}ms`;
    one.style.animationDuration = `${between(1500, 2400)}ms`;
    return one;
  });
