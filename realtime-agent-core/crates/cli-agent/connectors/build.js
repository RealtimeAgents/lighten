// Puts each program that `cli-agents.json` names as a `connector` into one file, dist/NAME.mjs, with
// all it needs but Node.js: 7 MB in two files in place of 85 MB in some thousands.
import { readFileSync, rmSync } from "node:fs";
import { build } from "esbuild";

const read = (file) => JSON.parse(readFileSync(file, "utf8"));
const connectors = read("../cli-agents.json").flatMap(({ connector }) => connector ?? []);
const entry = ({ npm }) => {
  const [file] = Object.values(read(`node_modules/${npm}/package.json`).bin);
  return { in: `node_modules/${npm}/${file}`, out: npm.split("/").at(-1) };
};
rmSync("dist", { recursive: true, force: true });
await build({
  entryPoints: connectors.map(entry),
  outdir: "dist",
  outExtension: { ".js": ".mjs" },
  bundle: true,
  platform: "node",
  target: "node22",
  format: "esm",
  // The notices of what is in it.
  legalComments: "eof",
  logLevel: "warning",
  // Some of the packages in it still call `require`.
  banner: { js: 'import { createRequire as requireFor } from "node:module"; const require = requireFor(import.meta.url);' },
});
