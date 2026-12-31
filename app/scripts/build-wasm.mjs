#!/usr/bin/env node
// Build the Rust kernel to WASM for the app, but only when it is missing or
// stale. The compiled package (app/src/wasm/pkg) is a generated wasm-pack
// artifact and is gitignored, so a fresh checkout has none — running `vite`
// there fails with "Failed to resolve import ./pkg/wasm_api.js". This script
// runs automatically before `pnpm dev` / `pnpm build` so the kernel is always
// built, while skipping the rebuild when nothing in the kernel changed.
//
// The kernel has two flavors (docs/dev/DEVELOPMENT.md "Preview features"):
// a preview module and a production one, fixed at compile time by
// HEW_PREVIEW. The app refuses to start on a module of the other flavor, so
// this script builds the flavor the command that follows it will want, by
// the same rule Vite uses (app/src/preview/parseFlag.ts): `1` preview, `0`
// production, unset or empty the command's default. `--dev` (the dev
// server) defaults to preview; anything else (`vite build`) to production.
//
// Rebuild rule: rebuild if the output is absent, or if any build input
// (*.rs, Cargo.toml/lock, rust-toolchain.toml, preview-features.json, which
// crates/api compiles in, or this script) is newer than the built
// wasm_api.js, or any other generated file is missing from the package
// directory, or the module in place is the other flavor. The flavor is asked
// of the compiled module itself (scripts/wasm-flavor-of.mjs), so a package
// put there by any route is read correctly. Pure-UI edits leave the WASM
// untouched and start instantly.
//
// `HEW_FORMAT_PROBE=1` builds the main kernel with the kernel's `format-probe`
// cargo feature (docs/design/future-proof-files.md D28), for the acceptance
// playtest only: it adds test features to the file reader that no real file
// uses. It is read with `--dev` alone (a production build, `vite build`, is
// refused with it set), builds in its own cargo target directory, and leaves
// a `format-probe-build` stamp ("1") beside the module, so a module of the
// other kind in place is rebuilt either way. `0`, unset or empty is off.
// scripts/check-format-probe.mjs fails a release module that holds a probe.
//
// `--dev` builds skip wasm-opt (`--no-opt`), as the gate's preview builds do:
// it is the slowest step and only a shipped module needs it. They also use
// the workspace's `dev-app` profile, which leaves out link-time optimization,
// so an edit rebuilds in seconds. Such a build
// leaves a `dev-build` mark beside the module, and a later `build` rebuilds
// over a marked module rather than bundle an unoptimized kernel. The gate's
// unoptimized modules carry the same mark (scripts/wasm-flavors.sh use); its
// own app build, which ships nothing, sets HEW_UNOPTIMIZED_WASM=1 to build
// on one as it is.
//
// The model viewer's read-only kernel (crates/wasm-viewer, into
// app/src/wasm/pkg-viewer) is built after it, by the same rules with one
// difference: it has no preview flavor. It is always built with HEW_PREVIEW
// removed from the environment, whatever the command wants of the main
// kernel. Its build inputs are taken to be the same set as the main
// kernel's, a superset of the crates it depends on, so a change to any of
// those can never leave it stale.
//
// The viewer's kernel is built twice: plain (into pkg-viewer) and with the
// crate's `skp` feature (into pkg-viewer-skp), the two modules the second
// Vite config and the first read.
//
// `--viewer-only` builds the viewer's two kernels and leaves the main one
// alone: `pnpm build:viewer` needs nothing else.

import { spawnSync } from "node:child_process";
import { readFileSync, readdirSync, rmSync, statSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const appDir = dirname(dirname(fileURLToPath(import.meta.url))); // app/
const repoRoot = dirname(appDir);
const cratesDir = join(repoRoot, "crates");

// The modules the app loads. `stem` names wasm-pack's output files, and
// `flavored` says whether the module has a production and a preview build.
const MODULES = [
  { label: "kernel", crateName: "wasm-api", pkg: "pkg", stem: "wasm_api", flavored: true },
  { label: "viewer kernel", crateName: "wasm-viewer", pkg: "pkg-viewer", stem: "wasm_viewer", flavored: false },
  // The same crate with its `skp` feature (the SketchUp importer): the module
  // of hew-viewer-skp.wasm (docs/design/skpwright-site-support.md D9, D15).
  { label: "viewer kernel with SketchUp import", crateName: "wasm-viewer", pkg: "pkg-viewer-skp", stem: "wasm_viewer", flavored: false, features: ["skp"] },
];

function mtime(path) {
  try {
    return statSync(path).mtimeMs;
  } catch {
    return 0; // missing → treat as "not built yet"
  }
}

// Newest mtime among the kernel's build inputs.
function newestSourceMtime() {
  let newest = Math.max(
    mtime(fileURLToPath(import.meta.url)),
    mtime(join(repoRoot, "Cargo.toml")),
    mtime(join(repoRoot, "Cargo.lock")),
    mtime(join(repoRoot, "rust-toolchain.toml")),
    mtime(join(repoRoot, "preview-features.json")),
  );
  const stack = [cratesDir];
  while (stack.length) {
    const dir = stack.pop();
    let entries;
    try {
      entries = readdirSync(dir, { withFileTypes: true });
    } catch {
      continue;
    }
    for (const entry of entries) {
      if (entry.name === "target" || entry.name === "node_modules") continue;
      const full = join(dir, entry.name);
      if (entry.isDirectory()) {
        stack.push(full);
      } else if (entry.name.endsWith(".rs") || entry.name === "Cargo.toml") {
        const m = mtime(full);
        if (m > newest) newest = m;
      }
    }
  }
  return newest;
}

const dev = process.argv.includes("--dev");

// The flavor the following command wants. Mirrors parsePreviewFlag in
// app/src/preview/parseFlag.ts, which this plain-Node script cannot import.
function wantsPreview() {
  const raw = process.env.HEW_PREVIEW;
  if (raw === undefined || raw === "") return dev;
  if (raw === "1") return true;
  if (raw === "0") return false;
  console.error(
    `[build-wasm] HEW_PREVIEW must be 1 (preview build), 0 (production build), or unset/empty (the command's default); got "${raw}".`,
  );
  process.exit(1);
}

// "preview" or "production" as the module in place reports it, or null when
// it cannot be asked (it predates the Preview wall, or does not load).
function flavorInPlace(packageDir) {
  const probe = spawnSync(
    process.execPath,
    [join(repoRoot, "scripts", "wasm-flavor-of.mjs"), packageDir],
    { encoding: "utf8", stdio: ["ignore", "pipe", "inherit"] },
  );
  if (probe.status !== 0) return null;
  const out = probe.stdout.trim();
  return out === "1" ? "preview" : out === "0" ? "production" : null;
}

// Whether the main kernel is built with the format probes (HEW_FORMAT_PROBE=1).
function wantsProbe() {
  const raw = process.env.HEW_FORMAT_PROBE;
  if (raw === undefined || raw === "" || raw === "0") return false;
  if (raw !== "1") {
    console.error(`[build-wasm] HEW_FORMAT_PROBE must be 1 (probe build), 0, or unset/empty; got "${raw}".`);
    process.exit(1);
  }
  if (!dev) {
    console.error("[build-wasm] HEW_FORMAT_PROBE=1 is for the dev server and the playtest (--dev); a production build never has format probes.");
    process.exit(1);
  }
  return true;
}

const want = wantsPreview() ? "preview" : "production";
const probe = wantsProbe();
const sourcesMtime = newestSourceMtime();
const acceptUnoptimized = process.env.HEW_UNOPTIMIZED_WASM === "1";

// Builds one module unless the one in place will do. Exits on failure.
function ensureBuilt({ label, crateName, pkg, stem, flavored, features = [] }) {
  const packageDir = join(appDir, "src", "wasm", pkg);
  const flavorName = flavored ? ` (${want})` : "";
  const moduleName = flavored ? `${want} module` : "module";
  const built = mtime(join(packageDir, `${stem}.js`));
  const outputsPresent = [`${stem}.js`, `${stem}.d.ts`, `${stem}_bg.wasm`, `${stem}_bg.wasm.d.ts`, "package.json"]
    .every(name => mtime(join(packageDir, name)) !== 0);
  const wasmFile = join(packageDir, `${stem}_bg.wasm`);
  const devMark = join(packageDir, "dev-build");
  const fresh = outputsPresent && built >= sourcesMtime;
  const have = fresh && flavored ? flavorInPlace(packageDir) : null;
  // Whether the module in place was built with the probes, as its stamp says
  // (a module with no stamp was not).
  const probeInPlace = (() => {
    try {
      return readFileSync(join(packageDir, "format-probe-build"), "utf8").trim() === "1";
    } catch {
      return false;
    }
  })();
  const wantProbe = flavored && probe;
  const rightFlavor = !flavored || (have === want && probeInPlace === wantProbe);
  // The mark names the module it was written for by that module's mtime, so a
  // mark left behind by a build that some other route has since replaced does
  // not count.
  const devBuilt = () => {
    try {
      return readFileSync(devMark, "utf8").trim() === String(mtime(wasmFile));
    } catch {
      return false;
    }
  };
  const unoptimized = !dev && !acceptUnoptimized && fresh && rightFlavor && devBuilt();
  if (fresh && rightFlavor && !unoptimized) {
    console.log(`[build-wasm] ${label} WASM is up to date${flavorName} — skipping build`);
    return;
  }

  console.log(
    built === 0
      ? `[build-wasm] ${label} WASM not found — building the ${moduleName} (the first build takes several minutes)…`
      : !outputsPresent
        ? `[build-wasm] the ${label} WASM package is incomplete — rebuilding the ${moduleName}…`
        : !fresh
          ? `[build-wasm] ${label} source changed — rebuilding the ${moduleName}…`
          : unoptimized
            ? `[build-wasm] the ${label} WASM in place was built without optimization (for the dev server or the gate) — rebuilding the ${moduleName}…`
            : have === want && flavored
              ? `[build-wasm] the ${label} WASM in place ${probeInPlace ? "has" : "lacks"} the format probes; this command needs it ${wantProbe ? "with" : "without"} them — rebuilding…`
              : `[build-wasm] the ${label} WASM in place is ${have ?? "not a module this build can read"}; this command needs ${want} — rebuilding…`,
  );

  // The Rust build reads HEW_PREVIEW itself and treats only exactly `1` as on,
  // so the variable is set for a preview module and removed for any other.
  const env = { ...process.env };
  if (flavored && want === "preview") env.HEW_PREVIEW = "1";
  else delete env.HEW_PREVIEW;
  // A probe kernel has a cargo target directory of its own, so it neither
  // overwrites nor is overwritten by the build every other command wants.
  if (wantProbe) env.CARGO_TARGET_DIR = join(process.env.CARGO_TARGET_DIR ? resolve(process.env.CARGO_TARGET_DIR) : join(repoRoot, "target"), "probe");

  // wasm-pack resolves --out-dir relative to the crate manifest dir, not cwd.
  const outDir = join("..", "..", "app", "src", "wasm", pkg);
  const result = spawnSync(
    "wasm-pack",
    [
      "build",
      join(cratesDir, crateName),
      "--target",
      "web",
      ...(dev ? ["--no-opt", "--profile", "dev-app"] : []),
      "--out-dir",
      outDir,
      // wasm-pack passes what follows `--` to cargo.
      ...(wantProbe ? ["--", "--features", "format-probe"] : features.length > 0 ? ["--", "--features", features.join(",")] : []),
    ],
    { stdio: "inherit", cwd: repoRoot, env },
  );

  if (result.error) {
    if (result.error.code === "ENOENT") {
      console.error(
        "\n[build-wasm] `wasm-pack` was not found on PATH.\n" +
          "Install the pinned version with scripts/install-wasm-pack.sh, then run\n" +
          "this command again.\n",
      );
    } else {
      console.error("[build-wasm]", result.error.message);
    }
    process.exit(1);
  }
  if (result.status !== 0) process.exit(result.status ?? 1);
  // The stamp scripts/wasm-flavors.sh leaves beside a package it built.
  if (flavored) writeFileSync(join(packageDir, "preview-build"), want === "preview" ? "1\n" : "0\n");
  if (flavored) writeFileSync(join(packageDir, "format-probe-build"), wantProbe ? "1\n" : "0\n");
  if (dev) writeFileSync(devMark, `${mtime(wasmFile)}\n`);
  else rmSync(devMark, { force: true });
}

const viewerOnly = process.argv.includes("--viewer-only");
for (const module of MODULES) if (!viewerOnly || !module.flavored) ensureBuilt(module);
