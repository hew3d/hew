#!/usr/bin/env node
// What the model viewer's bundle (`pnpm build:viewer`, app/dist-viewer) must
// be (docs/design/model-viewer.md D40, D41): exactly its files, one ES module
// that opens with its license notice, carries no wasm and asks for
// hew-viewer.wasm beside itself, and both within their size budgets (the
// notice counts toward the script's). A budget is raised only by the
// maintainer.
// usage: node scripts/check-viewer-bundle.mjs [--no-budgets] [bundle-dir]
//
// --no-budgets is for a bundle built on the unoptimized viewer kernel (the
// gate's, scripts/verify.sh), whose size says nothing about what ships. It
// prints the sizes and judges everything else. `pnpm build:viewer`, which CI
// and the release run, never passes it.

import { readFileSync, readdirSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { gzipSync } from "node:zlib";
import { LICENSE_NAME, NOTICES_FILE } from "./viewer-licensing.mjs";

const appDir = dirname(dirname(fileURLToPath(import.meta.url)));
const args = process.argv.slice(2);
const judgeBudgets = !args.includes("--no-budgets");
const rest = args.filter((arg) => arg !== "--no-budgets");
if (rest.length > 1 || rest[0]?.startsWith("-")) {
  console.error("usage: node scripts/check-viewer-bundle.mjs [--no-budgets] [bundle-dir]");
  process.exit(2);
}
const dir = resolve(rest[0] ?? join(appDir, "dist-viewer"));

const FILES = [
  "LICENSE",
  "LICENSE-EXCEPTION",
  "README.txt",
  NOTICES_FILE,
  "example.html",
  "hew-viewer.js",
  "hew-viewer.wasm",
];

// Gzipped, in kilobytes of 1000 bytes.
const BUDGETS_KB = { "hew-viewer.wasm": 650, "hew-viewer.js": 450 };

const failures = [];

let present;
try {
  present = readdirSync(dir).sort();
} catch {
  console.error(`check-viewer-bundle: no bundle at ${dir}; run: pnpm --dir app build:viewer`);
  process.exit(1);
}
const expected = [...FILES].sort();
if (present.join() !== expected.join()) {
  failures.push(`the files are ${present.join(", ")}; expected ${expected.join(", ")}`);
}

const read = (name) => (present.includes(name) ? readFileSync(join(dir, name)) : null);

const script = read("hew-viewer.js")?.toString("utf8");
if (script !== undefined) {
  const banner = script.startsWith("/*!") ? script.slice(0, script.indexOf("*/")) : "";
  if (banner === "") failures.push("hew-viewer.js does not open with its license notice");
  else {
    // A release names its tag, any other build its commit.
    const tagged = process.env.GITHUB_REF_TYPE === "tag" && /^v\d/.test(process.env.GITHUB_REF_NAME ?? "");
    const source = tagged
      ? `https://github.com/hew3d/hew/tree/${process.env.GITHUB_REF_NAME}\n`
      : "https://github.com/hew3d/hew/tree/";
    for (const needle of [
      "Hew viewer ",
      "Copyright (C) ",
      `License: ${LICENSE_NAME}`,
      "hew-viewer.wasm",
      source,
      NOTICES_FILE,
    ]) {
      if (!banner.includes(needle)) failures.push(`the notice at the top of hew-viewer.js lacks "${needle.trim()}"`);
    }
  }
  if (script.includes("data:application/wasm")) failures.push("hew-viewer.js carries a wasm module inline");
  // The wasm's own import namespace ("./wasm_viewer_bg.js") is expected.
  if (script.includes("wasm_viewer_bg.wasm")) failures.push("hew-viewer.js still names wasm_viewer_bg.wasm");
  if (!script.includes("hew-viewer.wasm")) failures.push("hew-viewer.js does not name hew-viewer.wasm");
  if (/(^|[;}\n])\s*import\s*(["'{*]|[\w$]+\s*(,|from))|\bimport\(\s*["'`]/.test(script)) {
    failures.push("hew-viewer.js imports another module");
  }
}

// One of each kind of component, so an empty or half-made list cannot pass.
const notices = read(NOTICES_FILE)?.toString("utf8");
if (notices !== undefined) {
  for (const needle of [" (npm package): ", " (crate): ", "three ", "slotmap "]) {
    if (!notices.includes(needle)) failures.push(`${NOTICES_FILE} lacks "${needle.trim()}"`);
  }
}

const wasm = read("hew-viewer.wasm");
if (wasm !== null && wasm.subarray(0, 4).toString("latin1") !== "\0asm") {
  failures.push("hew-viewer.wasm is not a wasm module");
}

for (const [name, budget] of Object.entries(BUDGETS_KB)) {
  const bytes = read(name);
  if (bytes === null) continue;
  const gzipped = gzipSync(bytes).length;
  const against = judgeBudgets ? `budget ${budget} KB` : "budget not judged";
  const line = `${name}: ${bytes.length} bytes, ${(gzipped / 1000).toFixed(1)} KB gzipped (${against})`;
  console.log(`check-viewer-bundle: ${line}`);
  if (judgeBudgets && gzipped > budget * 1000) failures.push(`over budget: ${line}`);
}

if (failures.length > 0) {
  for (const failure of failures) console.error(`check-viewer-bundle: FAILED: ${failure}`);
  process.exit(1);
}
console.log(`check-viewer-bundle: ${dir} is complete${judgeBudgets ? " and within budget" : "; sizes not judged"}`);
