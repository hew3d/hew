#!/usr/bin/env node
// The wall of the kernel's `format-probe` feature (future-proof-files D28):
// a production build holds no format probe.
//
//   node scripts/check-format-probe.mjs [--wasm <file>] [--cli <file>] [--viewer-wasm <file>]
//
//   --wasm         the production kernel module. Default, when no option is
//                  given, target/wasm-flavors/production/web/wasm_api_bg.wasm.
//   --cli          a built hew-cli binary (a release build, or the debug
//                  one `cargo build -p hew-cli` leaves).
//   --viewer-wasm  the model viewer's module.
//
// `format-probe` is on in every workspace test run (a self dev-dependency)
// and in the playtest's kernel (HEW_FORMAT_PROBE=1, app/scripts/build-wasm.mjs
// and the `*-probe` flavors of scripts/wasm-flavors.sh), and nowhere else. It
// registers features named `format-probe-*` in the kernel's registry, so
// those names are in a binary exactly when the probes are. Each artifact must
// also hold the kernel's own loader text, the positive control that the scan
// read a build and not nothing. Exit 1 when a probe is found, 2 for a
// missing artifact or a bad option.
//
// scripts/check-production-artifacts.mjs runs the same scan on the files a
// release ships.

import { existsSync, readFileSync } from 'node:fs'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath, pathToFileURL } from 'node:url'

const NEEDLES = ['format-probe-']
const CONTROL = 'manifest.json'

/** The problems in `artifacts`, `[label, file]` pairs; empty when all clear. */
export function probeProblems(artifacts) {
  const problems = []
  for (const [label, file] of artifacts) {
    const bytes = readFileSync(file)
    if (!bytes.includes(CONTROL)) {
      problems.push(`${file} does not look like a built ${label} (no "${CONTROL}")`)
    }
    for (const needle of NEEDLES) {
      if (bytes.includes(needle)) {
        problems.push(`the ${label} (${file}) holds a format probe ("${needle}"); a production build must not enable the kernel's format-probe feature`)
      }
    }
  }
  return problems
}

function main() {
  const root = resolve(dirname(fileURLToPath(import.meta.url)), '..')
  const args = process.argv.slice(2)
  const known = ['--wasm', '--cli', '--viewer-wasm']
  const given = {}
  for (let i = 0; i < args.length; i += 2) {
    if (!known.includes(args[i]) || !args[i + 1]) {
      console.error(`check-format-probe: expected one of ${known.join(', ')} with a value, got ${args[i]}`)
      process.exit(2)
    }
    given[args[i]] = resolve(args[i + 1])
  }
  const artifacts = []
  // The production kernel module is the default when nothing else is named.
  if (given['--wasm'] || Object.keys(given).length === 0) {
    artifacts.push(['kernel module', given['--wasm'] ?? join(root, 'target/wasm-flavors/production/web/wasm_api_bg.wasm')])
  }
  if (given['--cli']) artifacts.push(['hew-cli', given['--cli']])
  if (given['--viewer-wasm']) artifacts.push(['viewer module', given['--viewer-wasm']])
  for (const [label, file] of artifacts) {
    if (!existsSync(file)) {
      console.error(`check-format-probe: ${file} (the ${label}) is missing; build it first`)
      process.exit(2)
    }
  }
  const problems = probeProblems(artifacts)
  if (problems.length > 0) {
    console.error('check-format-probe: FAILED')
    for (const p of problems) console.error(`  ${p}`)
    process.exit(1)
  }
  console.log(`check-format-probe: ${artifacts.length} artifacts hold no format probe`)
}

if (import.meta.url === pathToFileURL(process.argv[1]).href) main()
