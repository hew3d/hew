/**
 * The realm boot script is committed as built (`boot-1.js`) with its hash
 * (`boot-1.hash`), and that hash is pasted into every policy Hew ships and
 * the probe's, and into the files that copy a policy (baselines,
 * tauri.conf.json). This pins all of them to each
 * other and to a fresh build of `sdk/plugin`.
 *
 * On drift, regenerate with:
 *
 *   pnpm --dir sdk/plugin build
 *
 * then paste the printed hash into shells/csp/policies.json (as
 * 'sha256-<hash>' in script-src), the baselines and tauri.conf.json,
 * replacing the old one.
 */

import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { readFileSync } from 'node:fs'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { beforeEach, describe, expect, it } from 'vitest'

const HERE = dirname(fileURLToPath(import.meta.url))
const ROOT = resolve(HERE, '../../../..')
const REGEN = 'pnpm --dir sdk/plugin build'

const boot = readFileSync(join(HERE, 'boot-1.js'))
const hashFile = readFileSync(join(HERE, 'boot-1.hash'), 'utf8')
const hash = hashFile.trim()
const policies = JSON.parse(readFileSync(join(ROOT, 'shells/csp/policies.json'), 'utf8')) as Record<
  'web' | 'desktop',
  Record<string, string>
>
const scriptSrc = (policy: string): string[] =>
  (policy.split('; ').find((d) => d.startsWith('script-src ')) ?? '').split(' ').slice(1)

describe('the realm boot script artifacts', () => {

  it('boot-1.hash is the SHA-256 of boot-1.js', () => {
    expect(hashFile, `boot-1.hash is one base64 line; run ${REGEN}`).toMatch(/^[A-Za-z0-9+/]{43}=\n$/)
    expect(createHash('sha256').update(boot).digest('base64'), `stale hash; run ${REGEN}`).toBe(hash)
  })

  it('a fresh build of sdk/plugin gives the committed bytes, the shell\'s frame guard and the fixture\'s boot copy', () => {
    const out = execFileSync(process.execPath, [join(ROOT, 'sdk/plugin/build.mjs'), '--print'], { encoding: 'utf8' })
    const fresh = JSON.parse(out.trim()) as { hash: string; bytes: number; guard: string }
    expect({ hash: fresh.hash, bytes: fresh.bytes }, `the committed boot script is stale; run ${REGEN}`).toEqual({ hash, bytes: boot.byteLength })
    const guard = readFileSync(join(ROOT, 'shells/tauri/src-tauri/src/plugins/frame_guard.js'))
    expect(createHash('sha256').update(guard).digest('base64'), `the shell's frame guard is stale; run ${REGEN}`).toBe(fresh.guard)
    const copy = readFileSync(join(ROOT, 'plugins/examples/hostile/surface-bridge/ui/boot-copy.js'), 'utf8')
    expect(copy, `the surface-bridge fixture's boot copy is stale; run ${REGEN}`).toContain(`window.R33_BOOT_HASH = ${JSON.stringify(hash)};`)
    expect(copy).toContain(`window.R33_BOOT = ${JSON.stringify(boot.toString('utf8'))};`)
  })

  it('locks the shell bridge first: step 0 runs before the boot script reads its frame', () => {
    const text = boot.toString('utf8')
    const lock = text.indexOf('lockFrame(window)')
    expect(lock, 'the boot script calls lockFrame').toBeGreaterThan(0)
    expect(lock).toBeLessThan(text.indexOf('meta("hew-nonce")'))
  })

  /** Every policy Hew ships, strict included. */
  const SHIPPED = [
    ['web', 'production'],
    ['web', 'preview'],
    ['web', 'strict'],
    ['desktop', 'production'],
    ['desktop', 'preview'],
  ] as const

  it('every shipped policy adds blob: and the boot hash to script-src, and nothing else', () => {
    for (const [shell, name] of SHIPPED) {
      expect([...scriptSrc(policies[shell][name])].sort(), `${shell}.${name}; run ${REGEN} and paste the hash`).toEqual(
        ["'self'", "'wasm-unsafe-eval'", 'blob:', `'sha256-${hash}'`].sort(),
      )
    }
  })

  it('the files that copy a policy hold the same hash', () => {
    for (const [file, name] of [
      ['shells/csp/baseline/web.production.csp', 'web.production'],
      ['shells/csp/baseline/web.strict.csp', 'web.strict'],
      ['shells/csp/baseline/desktop.production.csp', 'desktop.production'],
      ['shells/tauri/src-tauri/tauri.conf.json', 'tauri.conf.json'],
    ]) {
      expect(readFileSync(join(ROOT, file), 'utf8'), name).toContain(`'sha256-${hash}'`)
    }
  })

  it('a rebuild pins the hash in the shipped policies, and --check passes', () => {
    const build = readFileSync(join(ROOT, 'sdk/plugin/build.mjs'), 'utf8')
    const pinned = build.slice(build.indexOf('const PINNED'), build.indexOf('/** Where the policies do not pin'))
    for (const [shell, name] of [...SHIPPED, ['web', 'probe'], ['desktop', 'probe']]) {
      expect(pinned, `${shell}.${name}`).toContain(`['${shell}', '${name}']`)
    }
    expect(build).not.toContain('preview-features.json')
    execFileSync(process.execPath, [join(ROOT, 'sdk/plugin/build.mjs'), '--check'], { stdio: 'pipe' })
  })

  it('has no way of turning text into code: a window runs package scripts as blob: scripts only', () => {
    // The bytes are the same in every preview build, so an eval path for
    // tests alone would ship.
    const text = boot.toString('utf8')
    expect(text).not.toMatch(/\beval\s*\(|\bnew\s+Function\b|\bsrcdoc\b|\bdocument\.write\b/)
  })

  it('is safe inside a srcdoc: printable ASCII, LF line ends, nothing that ends or comments a script', () => {
    const text = boot.toString('utf8')
    expect(/[^\x09\x0a\x20-\x7e]/.test(text)).toBe(false)
    expect(text).not.toMatch(/<\/script|<!--/i)
  })
})
