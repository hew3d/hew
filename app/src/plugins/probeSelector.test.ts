/**
 * The probe build selector (GRADUATION-PLAN D47): `HEW_PROBE=1` turns the
 * literal `__HEW_PROBE__` on, and only the probe build scripts set it.
 */
import { readFileSync, readdirSync } from 'node:fs'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { afterEach, describe, expect, it } from 'vitest'

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), '../../..')

async function define(env: Record<string, string | undefined>): Promise<Record<string, unknown>> {
  const { loadConfigFromFile } = await import('vite')
  const before = { ...process.env }
  delete process.env.HEW_PROBE
  delete process.env.HEW_PREVIEW
  Object.assign(process.env, env)
  try {
    const loaded = await loadConfigFromFile({ command: 'build', mode: 'production' }, join(ROOT, 'app/vite.config.ts'), join(ROOT, 'app'))
    return loaded!.config.define as Record<string, unknown>
  } finally {
    process.env = before
  }
}

describe('the probe build flag', { timeout: 60_000 }, () => {
  const saved = process.env
  afterEach(() => {
    process.env = saved
  })

  it.each([
    ['a production build', {}, 'false'],
    ['a preview build', { HEW_PREVIEW: '1' }, 'false'],
    ['a production probe build', { HEW_PROBE: '1' }, 'true'],
    ['a preview probe build', { HEW_PREVIEW: '1', HEW_PROBE: '1' }, 'true'],
  ])('%s defines __HEW_PROBE__ accordingly', async (_name, env, want) => {
    expect((await define(env)).__HEW_PROBE__).toBe(want)
  })

  it.each([
    ['HEW_RELEASE_VERSION', '1.6.0'],
    ['HEW_BETA_SHA', 'abc1234'],
  ])('a probe build with %s is refused', async (name, value) => {
    await expect(define({ HEW_PROBE: '1', [name]: value })).rejects.toThrow(/never holds the realm probe/)
  })

  const scriptsOf = (pkg: string): [string, string][] =>
    Object.entries((JSON.parse(readFileSync(join(ROOT, pkg, 'package.json'), 'utf8')) as { scripts?: Record<string, string> }).scripts ?? {})

  it('is set by the desktop probe build scripts and by no other package script', () => {
    const setting = ['app', 'shells/web', 'shells/tauri', 'sdk/plugin'].flatMap((pkg) =>
      scriptsOf(pkg)
        .filter(([, line]) => /HEW_PROBE=1\b/.test(line))
        .map(([name]) => `${pkg}:${name}`),
    )
    for (const name of ['shells/tauri:e2e:build:probe', 'shells/tauri:e2e:build:probe-unguarded']) {
      expect(setting).toContain(name)
    }
    expect(setting.filter((s) => !/probe/.test(s))).toEqual([])
  })

  it('is set by no script, and by the E2E server configuration alone', () => {
    const files = (dir: string): string[] =>
      readdirSync(join(ROOT, dir), { withFileTypes: true }).flatMap((e) =>
        e.isDirectory() ? (e.name === 'tests' || e.name === '__pycache__' ? [] : files(`${dir}/${e.name}`)) : [`${dir}/${e.name}`],
      )
    // An assignment, not a mention: `HEW_PROBE=1` in a comment is prose.
    const sets = (file: string) =>
      readFileSync(join(ROOT, file), 'utf8')
        .split('\n')
        .filter((line) => !/^\s*(#|\/\/|\*)/.test(line))
        .some((line) => /\bHEW_PROBE\s*[=:]\s*['"]?1/.test(line))
    expect([...files('scripts'), 'app/playwright.config.ts'].filter(sets)).toEqual(['app/playwright.config.ts'])
  })

  it('is set by no workflow job but the probe one', () => {
    const dir = join(ROOT, '.github/workflows')
    const setting = readdirSync(dir).filter((f) => /HEW_PROBE/.test(readFileSync(join(dir, f), 'utf8')))
    expect(setting.filter((f) => f !== 'desktop-e2e.yml' && f !== 'ci.yml')).toEqual([])
    expect(readFileSync(join(ROOT, '.github/workflows/release.yml'), 'utf8')).not.toContain('HEW_PROBE')
  })
})
