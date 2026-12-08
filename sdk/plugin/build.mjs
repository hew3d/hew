#!/usr/bin/env node
// Builds the plugin realm's boot script: the SDK runtime (src/runtime.ts) as
// text, embedded in the frame's boot script (src/boot.ts), written to
//
//   app/src/plugins/boot/boot-1.js     the exact text between the frame's
//                                       <script> tags
//   app/src/plugins/boot/boot-1.hash   base64 SHA-256 of those bytes, the
//                                       value the content security policies pin
//
// and two files that follow from the same sources:
//
//   shells/tauri/src-tauri/src/preview_only/frame_guard.js
//                                       the desktop shell's init script for
//                                       every frame (src/frameGuard.ts): the
//                                       boot script's step 0, for frames a
//                                       plugin makes itself
//   plugins/examples/hostile/surface-bridge/ui/boot-copy.js
//                                       a copy of the boot script for the
//                                       surface-bridge fixture's row F5
//
// All are committed. The build is deterministic (one esbuild version from
// the lockfile, fixed options, no timestamps), so a rebuild of an unchanged
// tree gives the same bytes.
//
//   pnpm --dir sdk/plugin build           rewrite both files, and the hash
//                                         where it is pinned
//   pnpm --dir sdk/plugin build --check   exit 1 if any would change, or
//                                         a pin is missing
//   pnpm --dir sdk/plugin build --print   print {"hash","bytes"} of a fresh build
//
// The hash is pinned in shells/csp/policies.json (web.preview,
// desktop.preview, and the two probe policies, so a probe build's shell
// allows plugins too) and in preview-features.json (the plugins entry's
// markers). A rebuild replaces the old hash with the new one in both files;
// app/src/plugins/boot/bootArtifacts.test.ts holds all of them to each
// other.

import { createHash } from 'node:crypto'
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { build } from 'esbuild'

const HERE = dirname(fileURLToPath(import.meta.url))
const OUT_DIR = resolve(HERE, '../../app/src/plugins/boot')
const OUT_JS = join(OUT_DIR, 'boot-1.js')
const OUT_HASH = join(OUT_DIR, 'boot-1.hash')
const ROOT = resolve(HERE, '../..')
const OUT_GUARD = join(ROOT, 'shells/tauri/src-tauri/src/preview_only/frame_guard.js')
const OUT_BOOT_COPY = join(ROOT, 'plugins/examples/hostile/surface-bridge/ui/boot-copy.js')
const POLICIES = join(ROOT, 'shells/csp/policies.json')
const REGISTRY = join(ROOT, 'preview-features.json')
/** The policies that must allow the boot script. */
const PINNED = [
  ['web', 'preview'],
  ['web', 'probe'],
  ['desktop', 'preview'],
  ['desktop', 'probe'],
]

/** Where the policies do not pin `hash`, by name. */
function unpinned(hash) {
  const policies = JSON.parse(readFileSync(POLICIES, 'utf8'))
  const missing = PINNED.filter(([shell, name]) => !String(policies[shell]?.[name] ?? '').includes(`'sha256-${hash}'`)).map((p) => p.join('.'))
  if (!readFileSync(REGISTRY, 'utf8').includes(hash)) missing.push('preview-features.json')
  return missing
}

/** Replaces `old` with `hash` in the files that pin it. */
function repin(old, hash) {
  for (const file of [POLICIES, REGISTRY]) {
    const text = readFileSync(file, 'utf8')
    if (text.includes(old)) writeFileSync(file, text.split(old).join(hash))
  }
}

const common = {
  absWorkingDir: HERE,
  bundle: true,
  write: false,
  format: 'iife',
  target: 'es2022',
  platform: 'browser',
  minify: false,
  charset: 'ascii',
  legalComments: 'none',
  sourcemap: false,
  logLevel: 'silent',
}

// `@lingui/core` branches on this and reads `process`, which a Worker does
// not have; fixed here, the development-only branches are dropped.
const DEFINES = { 'process.env.NODE_ENV': JSON.stringify('production') }

async function text(options) {
  const result = await build({ ...common, ...options, define: { ...DEFINES, ...options.define } })
  if (result.errors.length > 0) throw new Error(result.errors.map((e) => e.text).join('\n'))
  return result.outputFiles[0].text
}

/** The boot script's text and its hash, built in memory. */
export async function buildBoot() {
  const runtime = await text({ entryPoints: ['src/runtime.ts'] })
  const boot = await text({
    entryPoints: ['src/boot.ts'],
    define: { __HEW_RUNTIME__: JSON.stringify(runtime) },
  })
  // The script sits inside a srcdoc: the HTML parser would end it at the
  // first "</script", treat "<!--" specially, and normalize CR, which would
  // change the bytes the hash covers.
  if (/<\/script|<!--/i.test(boot)) throw new Error('the boot script contains "</script" or "<!--"')
  if (boot.includes('\r') || /[^\x09\x0a\x20-\x7e]/.test(boot)) {
    throw new Error('the boot script is not plain printable ASCII with LF line ends')
  }
  const hash = createHash('sha256').update(Buffer.from(boot, 'utf8')).digest('base64')
  return { boot, hash }
}

/** The shell's all-frames guard, as the file the shell embeds. */
export async function buildGuard() {
  const guard = await text({ entryPoints: ['src/frameGuard.ts'] })
  return (
    '// Generated by sdk/plugin/build.mjs from sdk/plugin/src/frameGuard.ts; do not edit.\n' +
    '// The desktop shell runs it in every frame (preview builds): see frame_guard.rs.\n' +
    guard
  )
}

/** The surface-bridge fixture's copy of the boot script (its row F5). */
function bootCopy(boot, hash) {
  return (
    '// Generated by sdk/plugin/build.mjs: the realm boot script, for row F5 of\n' +
    '// this fixture, which hosts a frame of its own with it. Do not edit.\n' +
    `window.R33_BOOT_HASH = ${JSON.stringify(hash)};\n` +
    `window.R33_BOOT = ${JSON.stringify(boot)};\n`
  )
}

const same = (path, content) => existsSync(path) && readFileSync(path, 'utf8') === content

async function main() {
  const args = process.argv.slice(2)
  const { boot, hash } = await buildBoot()
  const guard = await buildGuard()
  const copy = bootCopy(boot, hash)
  if (args.includes('--print')) {
    const guardHash = createHash('sha256').update(Buffer.from(guard, 'utf8')).digest('base64')
    console.log(JSON.stringify({ hash, bytes: Buffer.byteLength(boot), guard: guardHash }))
    return
  }
  if (args.includes('--check')) {
    if (!same(OUT_JS, boot) || !same(OUT_HASH, `${hash}\n`) || !same(OUT_GUARD, guard) || !same(OUT_BOOT_COPY, copy)) {
      console.error('sdk/plugin: the committed boot script, frame guard or fixture boot copy is stale; run `pnpm --dir sdk/plugin build` (see build.mjs)')
      process.exit(1)
    }
    const missing = unpinned(hash)
    if (missing.length > 0) {
      console.error(`sdk/plugin: the boot hash is not pinned in ${missing.join(', ')}; paste sha256-${hash} there (see build.mjs)`)
      process.exit(1)
    }
    console.log(`sdk/plugin: boot-1.js is current (${hash})`)
    return
  }
  const old = existsSync(OUT_HASH) ? readFileSync(OUT_HASH, 'utf8').trim() : ''
  writeFileSync(OUT_JS, boot)
  writeFileSync(OUT_HASH, `${hash}\n`)
  writeFileSync(OUT_GUARD, guard)
  mkdirSync(dirname(OUT_BOOT_COPY), { recursive: true })
  writeFileSync(OUT_BOOT_COPY, copy)
  console.log(`sdk/plugin: wrote boot-1.js (${Buffer.byteLength(boot)} bytes), sha256-${hash}`)
  if (/^[A-Za-z0-9+/]{43}=$/.test(old) && old !== hash) repin(old, hash)
  const missing = unpinned(hash)
  if (missing.length > 0) console.error(`sdk/plugin: paste sha256-${hash} into ${missing.join(', ')}`)
}

if (process.argv[1] !== undefined && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  main().catch((e) => {
    console.error(`sdk/plugin: ${e instanceof Error ? e.message : String(e)}`)
    process.exit(2)
  })
}
