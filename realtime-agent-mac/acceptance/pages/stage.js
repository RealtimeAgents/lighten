// What the pages of the real tasks share: the key in the address, what the kit gave the page,
// what it held before it was loaded again, and telling the kit (stage.py) what it holds now.
// Nothing here or in the pages says which answer is right: that stays with the kit.
const KEY = new URLSearchParams(location.search).get("k") || "plain";
let state = {};
let sending = Promise.resolve();

function tell(what, more = {}) {
  const body = JSON.stringify({ k: KEY, what, page_ms: Date.now(), state, ...more });
  sending = sending.then(() => fetch("/said", { method: "POST", body })).catch(() => {});
}

/** `first(given)` is the state of a page that was not there before; `show()` draws it. */
async function begin(first, show) {
  const { given, last } = await (await fetch("/given?k=" + encodeURIComponent(KEY))).json();
  state = last || first(given || {});
  const looks = () => { state.visible = document.visibilityState === "visible"; state.focused = document.hasFocus(); };
  looks();
  show(given || {});
  tell("ready");
  const looked = () => { looks(); tell("looked"); };
  addEventListener("focus", looked);
  addEventListener("blur", looked);
  document.addEventListener("visibilitychange", looked);
  addEventListener("pagehide", () => navigator.sendBeacon("/said", JSON.stringify({ k: KEY, what: "left", page_ms: Date.now(), state })));
}

const make = (tag, parent, set = {}, text = "") => {
  const it = document.createElement(tag);
  for (const [name, value] of Object.entries(set)) name in it && name !== "role" ? (it[name] = value) : it.setAttribute(name, value);
  if (text) it.textContent = text;
  parent?.append(it);
  return it;
};
