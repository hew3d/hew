#!/usr/bin/env node
// Whether a built desktop binary carries the content security policy its
// flavor needs, checked on the file the bundle ships.
//
//   node scripts/check-desktop-binary.mjs --want <preview|production> [--target <dir>]
//
// The policy is configuration the Tauri build compiles into the binary. A
// build whose policy was dropped or mangled on its way to the Tauri CLI would
// otherwise leave the plugin realm blocked with every other check green, and
// one given the probe's overlay would ship the wider policy. So the release
// binaries under --target (default shells/tauri/src-tauri/target) must hold
// the whole desktop policy of the wanted flavor, and none of the hashes only
// desktop.probe allows.
//
// Fails when no binary is found: a scan of nothing proves nothing.

import { existsSync, lstatSync, readFileSync, readdirSync } from 'node:fs'
import { dirname, join, relative, resolve, sep } from 'node:path'
import { fileURLToPath } from 'node:url'
import { policy } from '../shells/csp/policy.mjs'

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), '..')
const args = process.argv.slice(2)
const value = (name) => {
  const i = args.indexOf(name)
  return i === -1 ? undefined : args[i + 1]
}
const want = value('--want')
const target = resolve(value('--target') ?? join(ROOT, 'shells/tauri/src-tauri/target'))
if (want !== 'preview' && want !== 'production') {
  console.error('usage: node scripts/check-desktop-binary.mjs --want <preview|production> [--target <dir>]')
  process.exit(2)
}
if (!existsSync(target)) {
  console.error(`check-desktop-binary: ${target} does not exist`)
  process.exit(2)
}

const wanted = policy('desktop', want)
const probeOnly = (policy('desktop', 'probe').match(/sha256-[A-Za-z0-9+/=]+/g) ?? []).filter((h) => !wanted.includes(h))
if (probeOnly.length === 0) {
  console.error('check-desktop-binary: desktop.probe holds no script hash of its own; nothing would tell it apart')
  process.exit(1)
}

// The shell's own executable: `hew` (`hew.exe`) in a `release` folder, at
// any depth (a --target subfolder, or the macOS universal output).
const binaries = []
const walk = (dir) => {
  for (const name of readdirSync(dir)) {
    const path = join(dir, name)
    // Not followed: a link (dangling ones included) is not the build's own
    // output, and following one could loop.
    const info = lstatSync(path)
    if (info.isSymbolicLink()) continue
    if (info.isDirectory()) walk(path)
    else if ((name === 'hew' || name === 'hew.exe') && info.size > 1_000_000 && path.split(sep).includes('release')) binaries.push(path)
  }
}
walk(target)

if (binaries.length === 0) {
  console.error(`check-desktop-binary: no hew binary under ${relative(ROOT, target)}; nothing was checked`)
  process.exit(1)
}
let bad = 0
for (const file of binaries) {
  const content = readFileSync(file)
  const wrong = []
  if (!content.includes(Buffer.from(wanted, 'utf8'))) wrong.push(`does not hold the desktop.${want} policy`)
  if (probeOnly.some((h) => content.includes(Buffer.from(h, 'utf8')))) wrong.push('holds the probe policy\'s script hash')
  console.log(`check-desktop-binary: ${relative(ROOT, file)}: ${wrong.length === 0 ? 'ok' : `WRONG: ${wrong.join('; ')}`} (${want} build)`)
  if (wrong.length > 0) bad++
}
process.exit(bad === 0 ? 0 : 1)
