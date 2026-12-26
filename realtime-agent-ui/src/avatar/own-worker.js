// What stands behind the code of a user's own figure in its worker (own.ts puts the two together, as
// one module): it calls the figure's `load` and hands on what the page tells it. The figure could
// change all of this: what it may do is decided by where it runs, and by what own.ts takes from it.
(() => {
  let figure;
  self.onmessage = async ({ data: [what, ...given] }) => {
    if (what !== "load") return figure?.[what]?.(...given);
    try {
      figure = await load({ ...given[0], tell: (names) => self.postMessage({ tell: names }) });
      self.postMessage({ bounds: figure.bounds() });
    } catch (e) {
      self.postMessage({ problem: String(e?.message ?? e) });
    }
  };
})();
