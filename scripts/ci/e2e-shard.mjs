#!/usr/bin/env node
// Which chromium E2E spec files a shard runs, balanced by recorded duration.
// scripts/ci/e2e-run-shard.sh passes it the files Playwright itself lists, so
// this file holds no glob of its own and a stale durations file can only
// unbalance the shards, never drop a spec.
//
//   e2e-shard.mjs --build preview|production --count N --shard K
//                 [--durations FILE] -- spec...
//     Prints the specs of shard K (1-based), one per line. Longest first,
//     ties by path, each to the shard with the least total so far, ties to
//     the lowest shard. A spec with no value gets the build's median.
//
//   e2e-shard.mjs --update --build B REPORT.json... [--durations FILE]
//     Rewrites column B of FILE from Playwright JSON reports, leaving the
//     other column and the files no report names as they are.
//
//   e2e-shard.mjs --files REPORT.json
//     Prints the spec files a report (of a run or of --list) names.
//
// Spec paths are relative to app/e2e, as in Playwright's JSON `file` fields.

import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const DEFAULT_DURATIONS = join(dirname(fileURLToPath(import.meta.url)), "e2e-durations.tsv");
const HEADER = "spec\tpreview\tproduction";
const BUILDS = ["preview", "production"];
// Runs in e2e-wall, whole, and in no chromium shard.
const WALL_SPEC = "preview-wall.spec.ts";

function usage(message) {
  console.error(`e2e-shard: ${message}`);
  process.exit(2);
}

const byPath = (a, b) => (a < b ? -1 : a > b ? 1 : 0);

// spec -> [preview, production], each the cell's text.
function readDurations(path) {
  const [header, ...lines] = readFileSync(path, "utf8").split("\n");
  if (header !== HEADER) usage(`${path}: header must be ${JSON.stringify(HEADER)}`);
  const rows = new Map();
  for (const line of lines) {
    if (!line.trim()) continue;
    const [spec, ...cells] = line.split("\t");
    // A cell is "-" (no value) or a finite, non-negative number. A blank
    // cell is not a number: Number("") is 0, so it must be caught here.
    const valid = (c) => c === "-" || (c.trim() !== "" && Number.isFinite(Number(c)) && Number(c) >= 0);
    if (cells.length !== 2 || !cells.every(valid)) {
      usage(`${path}: bad line ${JSON.stringify(line)}`);
    }
    rows.set(spec, cells);
  }
  return rows;
}

function median(values) {
  const sorted = [...values].sort((a, b) => a - b);
  const mid = sorted.length >> 1;
  return sorted.length % 2 ? sorted[mid] : (sorted[mid - 1] + sorted[mid]) / 2;
}

function assign(specs, column, rows, count) {
  const known = new Map();
  for (const spec of specs) {
    const cell = rows.get(spec)?.[column];
    if (cell !== undefined && cell !== "-") known.set(spec, Number(cell));
  }
  // With no value at all, equal weights still spread the files.
  const fallback = known.size ? median(known.values()) : 1;
  const weight = (spec) => known.get(spec) ?? fallback;
  const shards = Array.from({ length: count }, () => ({ total: 0, specs: [] }));
  for (const spec of [...specs].sort((a, b) => weight(b) - weight(a) || byPath(a, b))) {
    const least = shards.reduce((best, s) => (s.total < best.total ? s : best));
    least.specs.push(spec);
    least.total += weight(spec);
  }
  return shards.map((s) => s.specs);
}

// Every test of a JSON report, with the spec file it is in.
function reportTests(path) {
  const report = JSON.parse(readFileSync(path, "utf8"));
  const tests = [];
  const walk = (suite, file) => {
    const here = suite.file ?? file;
    for (const spec of suite.specs ?? []) {
      for (const test of spec.tests ?? []) tests.push({ file: spec.file ?? here, test });
    }
    for (const child of suite.suites ?? []) walk(child, here);
  };
  for (const suite of report.suites ?? []) walk(suite, suite.file);
  return tests;
}

// Milliseconds: the passing attempt, so a stalled or failed first attempt does
// not weigh. With no passing attempt, the last one.
function duration(test) {
  const results = test.results ?? [];
  const result = results.findLast((r) => r.status === "passed") ?? results.at(-1);
  return result?.duration ?? 0;
}

function update(column, reports, path) {
  const rows = existsSync(path) ? readDurations(path) : new Map();
  const totals = new Map();
  for (const report of reports) {
    for (const { file, test } of reportTests(report)) {
      if (file !== WALL_SPEC) totals.set(file, (totals.get(file) ?? 0) + duration(test));
    }
  }
  for (const [spec, ms] of totals) {
    const cells = rows.get(spec) ?? ["-", "-"];
    cells[column] = String(Math.round(ms) / 1000);
    rows.set(spec, cells);
  }
  const lines = [...rows.keys()].sort(byPath).map((spec) => [spec, ...rows.get(spec)].join("\t"));
  writeFileSync(path, [HEADER, ...lines].join("\n") + "\n");
}

function main(argv) {
  const options = { durations: DEFAULT_DURATIONS };
  const positional = [];
  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i];
    if (arg === "--") {
      positional.push(...argv.slice(i + 1));
      break;
    } else if (arg === "--update" || arg === "--files") {
      options[arg.slice(2)] = true;
    } else if (["--build", "--count", "--shard", "--durations"].includes(arg)) {
      if (i + 1 >= argv.length) usage(`${arg} takes a value`);
      options[arg.slice(2)] = argv[++i];
    } else if (arg.startsWith("-")) {
      usage(`unknown option ${arg}`);
    } else {
      positional.push(arg);
    }
  }

  if (options.files) {
    if (positional.length !== 1) usage("--files takes one report");
    for (const file of [...new Set(reportTests(positional[0]).map((t) => t.file))].sort(byPath)) {
      console.log(file);
    }
    return;
  }
  const column = BUILDS.indexOf(options.build);
  if (column < 0) usage("--build takes preview or production");
  if (options.update) {
    if (positional.length === 0) usage("--update takes at least one report");
    update(column, positional, options.durations);
    return;
  }
  const count = Number(options.count);
  const shard = Number(options.shard);
  if (!Number.isInteger(count) || count < 1) usage("--count takes a positive integer");
  if (!Number.isInteger(shard) || shard < 1 || shard > count) usage(`--shard takes 1 to ${count}`);
  const shards = assign([...new Set(positional)], column, readDurations(options.durations), count);
  for (const spec of shards[shard - 1]) console.log(spec);
}

main(process.argv.slice(2));
