// Run before every policy. It makes `env`, which a policy's functions get as their first
// argument, and takes away what would make a call depend on more than its input and the host's
// answers: the clock (no Date is made), randomness, and code made from text.
"use strict";
(function () {
  const host = globalThis.__host;
  delete globalThis.__host;
  const ask = (name, args) => {
    const answer = JSON.parse(host(name, JSON.stringify(args === undefined ? null : args)));
    if (answer !== null && typeof answer === "object" && Object.prototype.hasOwnProperty.call(answer, "__error")) {
      throw new Error(answer.__error);
    }
    return answer;
  };
  const env = Object.freeze({
    now: () => ask("now"),
    frame: () => ask("frame"),
    control: (match) => ask("control", match),
    controls: (match) => ask("controls", match === undefined ? {} : match),
    text: (rect) => ask("text", rect),
    number: (what) => (typeof what === "string" ? ask("number", { text: what }) : ask("number", { rect: what })),
    find: (text, rect) => ask("find", { text, rect }),
    color: (rect, rgb, tolerance) => ask("color", { rect, rgb, tolerance }),
    blobs: (rect, rgb, tolerance, min_area) => ask("blobs", { rect, rgb, tolerance, min_area }),
    template: (name, rect) => ask("template", { name, rect }),
    match: (name, rect, min_score) => ask("match", { name, rect, min_score }),
    track: (name, rect, rgb, tolerance) => ask("track", { name, rect, rgb, tolerance }),
    pixel: (x, y) => ask("pixel", [x, y]),
    pixels: (rect) => ask("pixels", rect),
    cells: (rect, cols, rows, classes, tolerance) => ask("cells", { rect, cols, rows, classes, tolerance }),
    changed: (rect) => ask("changed", rect),
    outcome: (name) => ask("outcome", name),
    fact: (name) => {
      const cached = ask("fact.cached", name);
      if (cached.hit) return cached.value;
      const define = globalThis["fact_" + name];
      if (typeof define !== "function") throw new Error("the policy has no function fact_" + name);
      ask("fact.begin", name);
      let value;
      try {
        value = define(env);
      } catch (error) {
        ask("fact.abort", name);
        throw error;
      }
      ask("fact.end", { name, value: value === undefined ? null : value });
      return value === undefined ? null : value;
    },
  });
  const refuse = (what) => () => {
    throw new Error("a policy has no " + what);
  };
  Object.defineProperty(Math, "random", { value: refuse("randomness"), writable: false, configurable: false });
  delete globalThis.eval;
  const fromText = refuse("code made from text");
  for (const made of [function () {}, function* () {}, async function () {}, async function* () {}]) {
    Object.defineProperty(Object.getPrototypeOf(made), "constructor", { value: fromText, writable: false, configurable: false });
  }
  Object.defineProperty(globalThis, "Function", { value: fromText, writable: false, configurable: false });
  // The host's entry: one function of the policy, with `env` and a JSON argument, to JSON.
  const run = (name, input) => {
    let value;
    if (name === "__facts") {
      value = {};
      for (const fact of JSON.parse(input)) value[fact] = env.fact(fact);
    } else {
      const called = globalThis[name];
      if (typeof called !== "function") throw new Error("the policy has no function " + name);
      value = called(env, JSON.parse(input));
    }
    if (value !== null && typeof value === "object" && typeof value.then === "function") {
      throw new Error(name + " returned a promise: a policy's functions are not async");
    }
    const json = JSON.stringify(value === undefined ? null : value);
    return json === undefined ? "null" : json;
  };
  Object.defineProperty(globalThis, "__run", { value: run, writable: false, configurable: false });
})();
