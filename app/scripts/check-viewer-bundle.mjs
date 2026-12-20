#!/usr/bin/env node
// What the model viewer's bundle (`pnpm build:viewer`, app/dist-viewer) must
// be (docs/design/model-viewer.md D40, D41; skpwright-site-support.md D9,
// D12): exactly its nine files, two ES modules that open with their license
// notice and carry no wasm, hew-viewer.js asking for hew-viewer.wasm beside
// itself and hew-viewer-skp.js importing nothing, and each file within its
// size budget (the notice counts toward a script's). hew-viewer.js may hold
// one dynamic import, of hew-viewer-skp.js, and no other. A budget is raised
// only by the maintainer.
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
  "hew-viewer-skp.js",
  "hew-viewer-skp.wasm",
];

// The one file hew-viewer.js may load by a dynamic import (D12). It is built
// by a separate Vite config, so it is no module of hew-viewer.js's.
const SIBLING = "hew-viewer-skp.js";
// Whether hew-viewer.js must hold that import. It does: the embed's loader of
// the sibling is part of the viewer, so a script with no such import fails.
const REQUIRE_SIBLING_IMPORT = true;

// Gzipped, in kilobytes of 1000 bytes.
const SKP_WASM_BUDGET = 1700;
const BUDGETS_KB = { "hew-viewer.wasm": 900, "hew-viewer.js": 450, "hew-viewer-skp.js": 60, "hew-viewer-skp.wasm": SKP_WASM_BUDGET };

const escapeRegExp = (text) => text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");

// Checks the TARGET of the one dynamic import: its argument must be `U.href`
// (or `U`) where `U = new URL(C, import.meta.url)` and `C` is a constant
// holding exactly the sibling's file name (or that name as a literal). A
// remote or computed address, or the name only in a comment, fails. Returns
// null when it holds, else what is wrong.
function siblingImportProblem(text) {
  const start = text.search(/\bimport\(/);
  const after = text.slice(start + "import(".length).replace(/\/\*[\s\S]*?\*\//g, "");
  const close = after.indexOf(")");
  const argument = close === -1 ? "" : after.slice(0, close).trim();
  const match = /^([\w$]+)(?:\.href)?$/.exec(argument);
  if (match === null) return `its argument "${argument.slice(0, 60)}" is not a URL variable`;
  const url = escapeRegExp(match[1]);
  const built = new RegExp(`(?:^|[\\s,;({])${url}\\s*=\\s*new URL\\(\\s*([^,)]+?)\\s*,\\s*import\\.meta\\.url\\s*\\)`).exec(text);
  if (built === null) return `"${match[1]}" is not a new URL(<constant>, import.meta.url)`;
  const name = escapeRegExp(SIBLING);
  const literal = new RegExp(`^(["'\`])${name}\\1$`);
  if (literal.test(built[1])) return null;
  if (!/^[\w$]+$/.test(built[1])) return `the file name "${built[1].slice(0, 60)}" is not a constant`;
  const constant = new RegExp(`(?:^|[\\s,;({])${escapeRegExp(built[1])}\\s*=\\s*(["'\`])${name}\\1`);
  return constant.test(text) ? null : `"${built[1]}" is not the constant ${SIBLING}`;
}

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

const bannerNeedles = (own, wasmName) => {
  // A release names its tag, any other build its commit.
  const tagged = process.env.GITHUB_REF_TYPE === "tag" && /^v\d/.test(process.env.GITHUB_REF_NAME ?? "");
  const source = tagged
    ? `https://github.com/hew3d/hew/tree/${process.env.GITHUB_REF_NAME}\n`
    : "https://github.com/hew3d/hew/tree/";
  return [
    "Hew viewer ",
    "Copyright (C) ",
    `License: ${LICENSE_NAME}`,
    own,
    wasmName,
    "hew-viewer.wasm",
    "hew-viewer-skp.js",
    "hew-viewer-skp.wasm",
    "Skpwright",
    "GPL-3.0-only",
    source,
    NOTICES_FILE,
  ];
};

// What both scripts must be: one ES module that opens with the notice.
function checkScript(name, wasmName) {
  const script = read(name)?.toString("utf8");
  if (script === undefined) return undefined;
  const banner = script.startsWith("/*!") ? script.slice(0, script.indexOf("*/")) : "";
  if (banner === "") failures.push(`${name} does not open with its license notice`);
  else {
    for (const needle of bannerNeedles(name, wasmName)) {
      if (!banner.includes(needle)) failures.push(`the notice at the top of ${name} lacks "${needle.trim()}"`);
    }
  }
  if (script.includes("data:application/wasm")) failures.push(`${name} carries a wasm module inline`);
  // The wasm's own import namespace ("./wasm_viewer_bg.js") is expected.
  if (script.includes("wasm_viewer_bg.wasm")) failures.push(`${name} still names wasm_viewer_bg.wasm`);
  if (/(^|[;}\n])\s*import\s*(["'{*]|[\w$]+\s*(,|from))|\bimport\(\s*["'`]/.test(script)) {
    failures.push(`${name} imports another module`);
  }
  // What follows the notice, which names every file of the bundle.
  return banner === "" ? script : script.slice(banner.length);
}

const script = checkScript("hew-viewer.js", "hew-viewer.wasm");
if (script !== undefined) {
  if (!script.includes("hew-viewer.wasm")) failures.push("hew-viewer.js does not name hew-viewer.wasm beyond its notice");
  // One computed dynamic import is allowed: the sibling script's. Its address
  // is a constant resolved against the script's own, so its name is in the
  // text.
  const dynamicImports = script.match(/\bimport\(/g)?.length ?? 0;
  if (dynamicImports > 1) failures.push(`hew-viewer.js has ${dynamicImports} dynamic imports; ${SIBLING} is the only one allowed`);
  if (dynamicImports === 1 && !script.includes(SIBLING)) failures.push(`the dynamic import of hew-viewer.js is not of ${SIBLING}`);
  if (dynamicImports === 1) {
    const problem = siblingImportProblem(script);
    if (problem !== null) failures.push(`the dynamic import of hew-viewer.js is not built from ${SIBLING} beside the script: ${problem}`);
  }
  if (REQUIRE_SIBLING_IMPORT && (dynamicImports !== 1 || !script.includes(SIBLING))) {
    failures.push(`hew-viewer.js does not load ${SIBLING} by a dynamic import`);
  }
}

// The second script: the skp glue and its entry. It imports nothing, not
// even dynamically, and asks for no file by name that is not its own.
const skpScript = checkScript("hew-viewer-skp.js", "hew-viewer-skp.wasm");
if (skpScript !== undefined) {
  if (/\bimport\(/.test(skpScript)) failures.push("hew-viewer-skp.js has a dynamic import");
  if (!/\bexport\s*\{/.test(skpScript)) failures.push("hew-viewer-skp.js exports nothing");
}

// One of each kind of component, so an empty or half-made list cannot pass.
const notices = read(NOTICES_FILE)?.toString("utf8");
if (notices !== undefined) {
  for (const needle of [" (npm package): ", " (crate): ", "three ", "slotmap ", "skpwright ", "miniz_oxide "]) {
    if (!notices.includes(needle)) failures.push(`${NOTICES_FILE} lacks "${needle.trim()}"`);
  }
}

for (const name of ["hew-viewer.wasm", "hew-viewer-skp.wasm"]) {
  const wasm = read(name);
  if (wasm !== null && wasm.subarray(0, 4).toString("latin1") !== "\0asm") failures.push(`${name} is not a wasm module`);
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
