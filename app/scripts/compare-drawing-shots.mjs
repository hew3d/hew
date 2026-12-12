#!/usr/bin/env node
// Compares two folders of pictures taken by e2e/drawing-shots/.
//
//   node app/scripts/compare-drawing-shots.mjs <baseline-dir> <candidate-dir>
//
// A shot passes when at most 0.1% of its pixels differ (any channel at all)
// and the count of line-colored pixels is within 2% of the baseline's. Line
// colors are the sketch ink (blue, light theme) and the near-black ink of
// edges and imported linework. Exits 1 if any shot fails or is missing.
//
// SHOT_LIMITS holds the named exceptions to those defaults. Each entry is
// ruled in reports/fable-2.md (section 7) of the open-hangs effort, and the
// baseline images are not recaptured for them.

import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { inflateSync } from "node:zlib";

const MAX_DIFFERING = 0.001;
const MAX_LINE_COUNT_CHANGE = 0.02;
const SHOTS = 9;

// Per-shot limits that replace the defaults above. Shots not listed keep the
// 0.1% pixel rule and the 2% line-pixel rule, with no cap on strong pixels.
const SHOT_LIMITS = {
  // Translucent draws no longer sort per placement, so outlines of dimmed
  // filled drawings are uniformly under the fill tint.
  "S3-component-open.png": { maxDiffering: 0.007, maxStrong: 200, lineRule: false },
  // Fills inside the section rectangle differ by about two levels.
  "S4-section-cut.png": { maxDiffering: 0.002, maxStrong: 4, lineRule: true },
};
const BLUE = [0x22, 0x66, 0xcc]; // --draw-free, light theme
const BLUE_DISTANCE = 60;
const DARK_CHANNEL_MAX = 90;

/** Decodes an 8-bit, non-interlaced RGB or RGBA PNG (what Chromium writes). */
function decodePng(path) {
  const data = readFileSync(path);
  let width = 0;
  let height = 0;
  let channels = 0;
  const chunks = [];
  for (let at = 8; at < data.length; ) {
    const length = data.readUInt32BE(at);
    const type = data.toString("ascii", at + 4, at + 8);
    const body = data.subarray(at + 8, at + 8 + length);
    if (type === "IHDR") {
      width = body.readUInt32BE(0);
      height = body.readUInt32BE(4);
      channels = { 2: 3, 6: 4 }[body[9]] ?? 0;
      if (body[8] !== 8 || channels === 0 || body[12] !== 0) {
        throw new Error(`${path}: only 8-bit RGB or RGBA, not interlaced`);
      }
    } else if (type === "IDAT") {
      chunks.push(body);
    }
    at += 12 + length;
  }
  const raw = inflateSync(Buffer.concat(chunks));
  const stride = width * channels;
  const pixels = Buffer.alloc(stride * height);
  for (let y = 0; y < height; y++) {
    const filter = raw[y * (stride + 1)];
    for (let x = 0; x < stride; x++) {
      const value = raw[y * (stride + 1) + 1 + x];
      const left = x >= channels ? pixels[y * stride + x - channels] : 0;
      const up = y > 0 ? pixels[(y - 1) * stride + x] : 0;
      const upLeft = y > 0 && x >= channels ? pixels[(y - 1) * stride + x - channels] : 0;
      let predicted = 0;
      if (filter === 1) predicted = left;
      else if (filter === 2) predicted = up;
      else if (filter === 3) predicted = (left + up) >> 1;
      else if (filter === 4) {
        const p = left + up - upLeft;
        const pa = Math.abs(p - left);
        const pb = Math.abs(p - up);
        const pc = Math.abs(p - upLeft);
        predicted = pa <= pb && pa <= pc ? left : pb <= pc ? up : upLeft;
      }
      pixels[y * stride + x] = (value + predicted) & 0xff;
    }
  }
  return { width, height, channels, pixels };
}

function lineCounts({ width, height, channels, pixels }) {
  let blue = 0;
  let dark = 0;
  for (let i = 0; i < width * height; i++) {
    const r = pixels[i * channels];
    const g = pixels[i * channels + 1];
    const b = pixels[i * channels + 2];
    if (Math.hypot(r - BLUE[0], g - BLUE[1], b - BLUE[2]) <= BLUE_DISTANCE) blue++;
    else if (r <= DARK_CHANNEL_MAX && g <= DARK_CHANNEL_MAX && b <= DARK_CHANNEL_MAX) dark++;
  }
  return { blue, dark, total: blue + dark };
}

/** Pixels where any channel differs, and those where one differs by more than 32. */
function differing(a, b) {
  let any = 0;
  let strong = 0;
  for (let i = 0; i < a.width * a.height; i++) {
    let worst = 0;
    for (let c = 0; c < 3; c++) {
      worst = Math.max(worst, Math.abs(a.pixels[i * a.channels + c] - b.pixels[i * b.channels + c]));
    }
    if (worst > 0) any++;
    if (worst > 32) strong++;
  }
  return { any, strong };
}

const [baseDir, candidateDir] = process.argv.slice(2);
if (baseDir === undefined || candidateDir === undefined) {
  console.error("usage: compare-drawing-shots.mjs <baseline-dir> <candidate-dir>");
  process.exit(2);
}

const names = readdirSync(baseDir).filter((n) => n.endsWith(".png")).sort();
let failed = names.length === SHOTS ? 0 : 1;
if (failed) console.log(`FAIL: the baseline holds ${names.length} pictures, expected ${SHOTS}`);
const candidates = new Set(readdirSync(candidateDir));
for (const name of names) {
  if (!candidates.has(name)) {
    console.log(`FAIL ${name}: missing from ${candidateDir}`);
    failed++;
    continue;
  }
  const a = decodePng(join(baseDir, name));
  const b = decodePng(join(candidateDir, name));
  if (a.width !== b.width || a.height !== b.height) {
    console.log(`FAIL ${name}: size ${a.width}x${a.height} became ${b.width}x${b.height}`);
    failed++;
    continue;
  }
  const { any, strong } = differing(a, b);
  const limits = SHOT_LIMITS[name] ?? {
    maxDiffering: MAX_DIFFERING,
    maxStrong: Infinity,
    lineRule: true,
  };
  const share = any / (a.width * a.height);
  const before = lineCounts(a);
  const after = lineCounts(b);
  const change = before.total === 0 ? 1 : Math.abs(after.total - before.total) / before.total;
  const ok =
    share <= limits.maxDiffering &&
    strong <= limits.maxStrong &&
    (!limits.lineRule || change <= MAX_LINE_COUNT_CHANGE);
  if (!ok) failed++;
  console.log(
    `${ok ? "ok  " : "FAIL"} ${name}: ${any} px differ (${(share * 100).toFixed(3)}%, ${strong} by more than 32); ` +
      `line px ${before.total} -> ${after.total} (${(change * 100).toFixed(2)}%; blue ${before.blue} -> ${after.blue}, ` +
      `dark ${before.dark} -> ${after.dark})`,
  );
}
process.exit(failed === 0 ? 0 : 1);
