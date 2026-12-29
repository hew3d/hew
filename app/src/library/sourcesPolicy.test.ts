/**
 * Package S7 oracle, part A: the web content security policy tiers and the
 * production-artifact check (docs/design/shared-library-sources.md 2 decisions
 * 22-24, 4 B5, 7.1).
 *
 * Covered rules: web.production and web.preview allow `https:` in connect-src;
 * every shipped policy, strict included, lets a plugin window's package
 * scripts and boot script run (GRADUATION-PLAN D44, D45); the probe policies
 * are a probe build's alone; HEW_WEB_SOURCES=off selects strict and is a build error beside
 * HEW_PREVIEW=1; check-production-artifacts accepts a built web page that
 * equals production OR strict, each against its own baseline file, and still
 * rejects any other page; tauri.conf.json's csp is the unchanged desktop one.
 */
import { spawnSync } from 'node:child_process'
import { cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, symlinkSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath, pathToFileURL } from 'node:url'
import { afterAll, describe, expect, it } from 'vitest'

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), '../../..')
const POLICY_MJS = pathToFileURL(join(ROOT, 'shells/csp/policy.mjs')).href

interface PolicyModule {
  policy(shell: string, name: string): string
  policyForBuild(shell: string, env?: Record<string, string | undefined>): string
  withCspMeta(html: string, csp: string): string
}
const load = async (): Promise<PolicyModule> => (await import(/* @vite-ignore */ POLICY_MJS)) as PolicyModule

const POLICIES = JSON.parse(readFileSync(join(ROOT, 'shells/csp/policies.json'), 'utf8')) as Record<string, Record<string, string>>
const connectSrc = (csp: string): string => (csp.split('; ').find((d) => d.startsWith('connect-src ')) ?? '')

// The pre-S7 values, written out so "unchanged" is a fixed fact, not a copy of the file under test.
const DESKTOP_CONNECT = "connect-src 'self' ipc: http://ipc.localhost blob:"
const OLD_WEB_PRODUCTION =
  "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; font-src 'self' data:; connect-src 'self' blob:; worker-src 'self' blob:; manifest-src 'self'; media-src 'self' blob:; object-src 'none'; base-uri 'self'"
// The plugin realm's boot script changes with the SDK; its hash is the
// committed one (bootArtifacts.test.ts holds the policies to it).
const SCRIPT_HASH = `'sha256-${readFileSync(join(ROOT, 'app/src/plugins/boot/boot-1.hash'), 'utf8').trim()}'`
// `blob:` runs a plugin window's package scripts, the hash its boot script.
const withPlugins = (csp: string): string => csp.replace("'wasm-unsafe-eval';", `'wasm-unsafe-eval' blob: ${SCRIPT_HASH};`)
const STRICT = withPlugins(OLD_WEB_PRODUCTION)
const PRODUCTION = STRICT.replace("connect-src 'self' blob:;", "connect-src 'self' blob: https:;")

describe('policies.json', () => {
  it('web.production allows any https host and the plugin scripts, and nothing else', () => {
    expect(POLICIES.web.production).toBe(PRODUCTION)
  })

  it('web.preview equals web.production: no other Preview feature widens the policy', () => {
    expect(POLICIES.web.preview).toBe(PRODUCTION)
  })

  it("web.strict allows the plugin scripts and no https: host (a strict build installs from a file)", () => {
    expect(POLICIES.web.strict).toBe(STRICT)
    expect(connectSrc(POLICIES.web.strict)).not.toContain('https:')
  })

  it('desktop.production adds the plugin scripts, and desktop.preview equals it', () => {
    expect(POLICIES.desktop.production).toContain(`script-src 'self' 'wasm-unsafe-eval' blob: ${SCRIPT_HASH};`)
    expect(POLICIES.desktop.preview).toBe(POLICIES.desktop.production)
  })

  it('desktop policies and web.probe keep their connect-src (decision 24: the desktop CSP does not change)', () => {
    expect(connectSrc(POLICIES.desktop.production)).toBe(DESKTOP_CONNECT)
    expect(connectSrc(POLICIES.desktop.preview)).toBe(DESKTOP_CONNECT)
    expect(connectSrc(POLICIES.desktop.probe)).toBe(`${DESKTOP_CONNECT} https://plugins.hew3d.org`)
    expect(connectSrc(POLICIES.web.probe)).toBe("connect-src 'self' blob: https://plugins.hew3d.org")
    for (const name of ['production', 'preview', 'probe']) {
      expect(POLICIES.desktop[name], name).not.toMatch(/connect-src[^;]*\bhttps:(?![/])/)
    }
  })

  it('tauri.conf.json and its baseline carry desktop.production', () => {
    const conf = JSON.parse(readFileSync(join(ROOT, 'shells/tauri/src-tauri/tauri.conf.json'), 'utf8')) as { app: { security: { csp: string } } }
    expect(conf.app.security.csp).toBe(POLICIES.desktop.production)
    expect(connectSrc(conf.app.security.csp)).toBe(DESKTOP_CONNECT)
    expect(readFileSync(join(ROOT, 'shells/csp/baseline/desktop.production.csp'), 'utf8').replace(/\n$/, '')).toBe(POLICIES.desktop.production)
  })

  it('each web baseline file equals its policy (written by hand in two places, on purpose)', () => {
    const base = (n: string) => readFileSync(join(ROOT, `shells/csp/baseline/${n}.csp`), 'utf8').replace(/\n$/, '')
    expect(base('web.production')).toBe(POLICIES.web.production)
    expect(existsSync(join(ROOT, 'shells/csp/baseline/web.strict.csp'))).toBe(true)
    expect(base('web.strict')).toBe(POLICIES.web.strict)
  })
})

describe('shells/csp/policy.mjs', () => {
  it('policy("web","strict") reads the strict tier', async () => {
    const m = await load()
    expect(m.policy('web', 'strict')).toBe(STRICT)
  })

  it('policyForBuild picks production, preview and strict from the environment', async () => {
    const m = await load()
    expect(m.policyForBuild('web', {})).toBe(POLICIES.web.production)
    expect(m.policyForBuild('web', { HEW_PREVIEW: '0' })).toBe(POLICIES.web.production)
    expect(m.policyForBuild('web', { HEW_PREVIEW: '1' })).toBe(POLICIES.web.preview)
    expect(m.policyForBuild('web', { HEW_WEB_SOURCES: 'off' })).toBe(POLICIES.web.strict)
    expect(m.policyForBuild('web', { HEW_WEB_SOURCES: 'off', HEW_PREVIEW: '0' })).toBe(POLICIES.web.strict)
    expect(m.policyForBuild('web', { HEW_WEB_SOURCES: 'off', HEW_PREVIEW: '' })).toBe(POLICIES.web.strict)
  })

  it('an unset or empty HEW_WEB_SOURCES is the default policy', async () => {
    const m = await load()
    expect(m.policyForBuild('web', { HEW_WEB_SOURCES: '' })).toBe(POLICIES.web.production)
    expect(m.policyForBuild('web', { HEW_WEB_SOURCES: undefined, HEW_PREVIEW: '1' })).toBe(POLICIES.web.preview)
  })

  it('HEW_WEB_SOURCES=off together with HEW_PREVIEW=1 is a build error', async () => {
    const m = await load()
    expect(() => m.policyForBuild('web', { HEW_WEB_SOURCES: 'off', HEW_PREVIEW: '1' })).toThrow(/HEW_WEB_SOURCES/)
  })

  it('a strict build serves a policy that runs the plugin scripts and reaches no https: host', async () => {
    const m = await load()
    const page = '<!doctype html><html><head>\n    <meta charset="UTF-8" />\n  </head><body></body></html>'
    const served = m.withCspMeta(page, m.policyForBuild('web', { HEW_WEB_SOURCES: 'off' }))
    expect(served).toContain(`blob: ${SCRIPT_HASH};`)
    expect(served).not.toContain('https:')
  })

  it('the desktop shell is untouched by HEW_WEB_SOURCES', async () => {
    const m = await load()
    expect(m.policyForBuild('desktop', { HEW_WEB_SOURCES: 'off' })).toBe(POLICIES.desktop.production)
    expect(m.policyForBuild('desktop', { HEW_PREVIEW: '1' })).toBe(POLICIES.desktop.preview)
  })
})

// ------------------------------------------------ check-production-artifacts

const scratch: string[] = []
afterAll(() => {
  for (const d of scratch) rmSync(d, { recursive: true, force: true })
})

/**
 * A copy of the repository's checking surface in a temp directory: the script
 * and shells/csp are real copies (so a test may edit a baseline or the
 * policies), everything else is a link to the real tree.
 */
function tempRoot(): string {
  const root = mkdtempSync(join(tmpdir(), 'hew-cpa-root-'))
  scratch.push(root)
  for (const name of readdirSync(ROOT)) {
    if (name === 'scripts' || name === 'shells' || name === '.git') continue
    symlinkSync(join(ROOT, name), join(root, name))
  }
  mkdirSync(join(root, 'scripts'))
  cpSync(join(ROOT, 'scripts/check-production-artifacts.mjs'), join(root, 'scripts/check-production-artifacts.mjs'))
  cpSync(join(ROOT, 'scripts/check-format-probe.mjs'), join(root, 'scripts/check-format-probe.mjs'))
  // tauri-policy.mjs imports the version derivation from the sibling scripts folder.
  cpSync(join(ROOT, 'scripts/dev-version.mjs'), join(root, 'scripts/dev-version.mjs'))
  mkdirSync(join(root, 'shells'))
  // shells/tauri is a real directory with a copy of the wrapper script: the
  // wrapper only runs as the main module when it is not reached through a link.
  for (const name of readdirSync(join(ROOT, 'shells'))) {
    if (name !== 'csp' && name !== 'tauri') symlinkSync(join(ROOT, 'shells', name), join(root, 'shells', name))
  }
  mkdirSync(join(root, 'shells/tauri'))
  symlinkSync(join(ROOT, 'shells/tauri/src-tauri'), join(root, 'shells/tauri/src-tauri'))
  cpSync(join(ROOT, 'shells/tauri/package.json'), join(root, 'shells/tauri/package.json'))
  cpSync(join(ROOT, 'shells/tauri/scripts'), join(root, 'shells/tauri/scripts'), { recursive: true })
  cpSync(join(ROOT, 'shells/csp'), join(root, 'shells/csp'), { recursive: true })
  return root
}

const PLUGIN_EXPORTS = [
  'plugin_package_from_zip',
  'plugin_consent',
  'plugin_manifest_parse',
  'plugin_hew_version_ok',
  'plugin_install_check',
  'plugin_grant_json',
  'note_plugin_state',
  'api_connection_set_grant',
  'api_connection_begin_read_scope',
  'api_connection_end_read_scope',
  'plugin_grant_lines',
  'note_ui_event',
  'node_for_public_id',
  'plugin_list_view',
  'plugin_list_stage',
]
const DTS = ['preview_build', ...PLUGIN_EXPORTS].map((n) => `export function ${n}(): boolean;\n`).join('')

/** A built app, a kernel `.d.ts` with its module, and a web page with `csp` as its policy meta (or none). */
function fixtures(csp: string | null): { dist: string; dts: string; webDist: string } {
  const dir = mkdtempSync(join(tmpdir(), 'hew-cpa-fix-'))
  scratch.push(dir)
  mkdirSync(join(dir, 'dist'))
  writeFileSync(join(dir, 'dist/index.html'), '<!doctype html><html><head><meta charset="UTF-8" /></head><body></body></html>')
  writeFileSync(join(dir, 'dist/app.js'), 'const k = "hew.settings.x"')
  writeFileSync(join(dir, 'kernel.d.ts'), DTS)
  // The probe scan reads the kernel module beside the .d.ts: a stand-in that holds the loader text the scan wants as its control and no probe name.
  writeFileSync(join(dir, 'wasm_api_bg.wasm'), 'stand-in kernel module: manifest.json\n')
  mkdirSync(join(dir, 'web'))
  const meta = csp === null ? '' : `\n    <meta http-equiv="Content-Security-Policy" content="${csp}" />`
  writeFileSync(join(dir, 'web/index.html'), `<!doctype html><html><head>\n    <meta charset="UTF-8" />${meta}\n  </head><body></body></html>`)
  return { dist: join(dir, 'dist'), dts: join(dir, 'kernel.d.ts'), webDist: join(dir, 'web') }
}

function run(root: string, args: string[]) {
  const r = spawnSync(process.execPath, [join(root, 'scripts/check-production-artifacts.mjs'), ...args], {
    encoding: 'utf8',
    timeout: 120_000,
  })
  return { status: r.status, out: `${r.stdout}\n${r.stderr}` }
}

function check(root: string, csp: string | null) {
  const f = fixtures(csp)
  return run(root, ['--dist', f.dist, '--dts', f.dts, '--web-dist', f.webDist])
}

describe('check-production-artifacts on a built web page', { timeout: 90_000 }, () => {
  it('accepts a page that carries web.production', () => {
    const r = check(tempRoot(), PRODUCTION)
    expect(r.out).toContain('all clear')
    expect(r.status).toBe(0)
  })

  it('accepts a page that carries web.strict', () => {
    const r = check(tempRoot(), STRICT)
    expect(r.out).toContain('all clear')
    expect(r.status).toBe(0)
  })

  it('rejects a page with the probe policy, the old policy without plugins, a widened one, and none', () => {
    const root = tempRoot()
    const widened = STRICT.replace("connect-src 'self' blob:", "connect-src 'self' blob: https: http:")
    for (const csp of [POLICIES.web.probe, OLD_WEB_PRODUCTION, widened, 'default-src *', null]) {
      const r = check(root, csp)
      expect(r.status, `${csp}\n${r.out}`).toBe(1)
      expect(r.out).toMatch(/web\.(production|strict)|policy/)
    }
  })

  it.each([
    ["'unsafe-inline'"],
    ["'unsafe-eval'"],
    ['data:'],
    ['https:'],
    ["'sha256-Egx2DNg4hmltoX81gGTsHxrST87w3aygelblMpjL62Q='"],
  ])('rejects %s in a production script-src even when the baseline agrees', (source) => {
    const root = tempRoot()
    const widened = PRODUCTION.replace("'wasm-unsafe-eval'", `'wasm-unsafe-eval' ${source}`)
    const file = join(root, 'shells/csp/policies.json')
    writeFileSync(file, readFileSync(file, 'utf8').split(PRODUCTION).join(widened))
    writeFileSync(join(root, 'shells/csp/baseline/web.production.csp'), `${widened}\n`)
    const r = check(root, widened)
    expect(r.status, r.out).toBe(1)
    expect(r.out).toContain('web.production script-src')
  })

  it('rejects a production kernel that does not export the plugin names', () => {
    const f = fixtures(PRODUCTION)
    writeFileSync(f.dts, 'export function preview_build(): boolean;\n')
    const r = run(tempRoot(), ['--dist', f.dist, '--dts', f.dts, '--web-dist', f.webDist])
    expect(r.status, r.out).toBe(1)
    expect(r.out).toContain('plugin_consent')
  })

  // D47: a probe build is a production or preview build with HEW_PROBE=1.
  describe('the probe', () => {
    const PROBE_TEXT = ['plugin-probe', 'ProbeRoot', 'hewProbeReport', 'sha256-Egx2DNg4hmltoX81gGTsHxrST87w3aygelblMpjL62Q=']

    it.each(PROBE_TEXT)('fails a production build whose bundle holds %s', (needle) => {
      const f = fixtures(PRODUCTION)
      writeFileSync(join(f.dist, 'chunk.js'), `const x = ${JSON.stringify(needle)}`)
      const r = run(tempRoot(), ['--dist', f.dist, '--dts', f.dts, '--web-dist', f.webDist])
      expect(r.status, r.out).toBe(1)
      expect(r.out).toContain('chunk.js')
    })

    it.each(PROBE_TEXT)('fails a plain preview build whose bundle holds %s', (needle) => {
      const f = fixtures(PRODUCTION)
      const preview = fixtures(PRODUCTION).dist
      writeFileSync(join(preview, 'chunk.js'), `const x = ${JSON.stringify(needle)}`)
      const r = run(tempRoot(), ['--dist', f.dist, '--dts', f.dts, '--preview-dist', preview])
      expect(r.status, r.out).toBe(1)
      expect(r.out).toContain('chunk.js')
    })

    it('accepts a plain preview build with none of it, Preview state lines and all', () => {
      const f = fixtures(PRODUCTION)
      const preview = fixtures(PRODUCTION).dist
      const { features } = JSON.parse(readFileSync(join(ROOT, 'preview-features.json'), 'utf8')) as { features: { state: string }[] }
      writeFileSync(join(preview, 'chunk.js'), JSON.stringify(['hew.settings.', ...features.map((x) => x.state)]))
      const r = run(tempRoot(), ['--dist', f.dist, '--dts', f.dts, '--preview-dist', preview])
      expect(r.status, r.out).toBe(0)
    })
  })

  it.each([
    ['a page with no app script', null],
    ['a build that is not a preview one', JSON.stringify(['hew.settings.'])],
  ])('does not accept %s as the preview build', (_name, chunk) => {
    const f = fixtures(PRODUCTION)
    const preview = mkdtempSync(join(tmpdir(), 'hew-cpa-preview-'))
    scratch.push(preview)
    writeFileSync(join(preview, 'index.html'), 'x')
    if (chunk !== null) writeFileSync(join(preview, 'chunk.js'), chunk)
    const r = run(tempRoot(), ['--dist', f.dist, '--dts', f.dts, '--preview-dist', preview])
    expect(r.status, r.out).toBe(1)
    expect(r.out).toContain('probe-build')
  })

  it('checks production against its own baseline: editing web.production.csp fails the run', () => {
    const root = tempRoot()
    const file = join(root, 'shells/csp/baseline/web.production.csp')
    writeFileSync(file, `${readFileSync(file, 'utf8').replace(' https:', '')}`)
    const r = check(root, PRODUCTION)
    expect(r.status, r.out).toBe(1)
    expect(r.out).toContain('web.production.csp')
  })

  it('checks strict against its own baseline: editing web.strict.csp fails the run', () => {
    const root = tempRoot()
    const file = join(root, 'shells/csp/baseline/web.strict.csp')
    writeFileSync(file, readFileSync(file, 'utf8').replace("connect-src 'self' blob:", "connect-src 'self' blob: https:"))
    const r = check(root, STRICT)
    expect(r.status, r.out).toBe(1)
    expect(r.out).toContain('web.strict.csp')
  })

  it('a strict page is not accepted by pointing the production baseline at strict (the two baselines stay distinct)', () => {
    const root = tempRoot()
    const prod = join(root, 'shells/csp/baseline/web.production.csp')
    const strict = join(root, 'shells/csp/baseline/web.strict.csp')
    expect(readFileSync(prod, 'utf8')).not.toBe(readFileSync(strict, 'utf8'))
  })

  it('still fails on a desktop policy that differs from its baseline (guard)', () => {
    const root = tempRoot()
    const file = join(root, 'shells/csp/baseline/desktop.production.csp')
    writeFileSync(file, readFileSync(file, 'utf8').replace("'self' ipc:", "'self' https: ipc:"))
    const r = check(root, PRODUCTION)
    expect(r.status, r.out).toBe(1)
    expect(r.out).toContain('desktop.production')
  })
})

// ------------------------------------------------- check-desktop-binary

describe('check-desktop-binary', () => {
  const binary = (content: string): string => {
    const dir = mkdtempSync(join(tmpdir(), 'hew-cdb-'))
    scratch.push(dir)
    mkdirSync(join(dir, 'release'))
    writeFileSync(join(dir, 'release/hew'), content + ' '.repeat(1_100_000))
    return dir
  }
  const run = (want: string, target: string) =>
    spawnSync(process.execPath, [join(ROOT, 'scripts/check-desktop-binary.mjs'), '--want', want, '--target', target], { encoding: 'utf8' })

  it.each(['production', 'preview'])('a %s build must hold its desktop policy', (want) => {
    expect(run(want, binary(POLICIES.desktop[want])).status).toBe(0)
    expect(run(want, binary("script-src 'self'")).status).toBe(1)
    expect(run(want, binary(`script-src ${SCRIPT_HASH}`)).status).toBe(1)
  })

  it.each(['production', 'preview'])('a %s build may not hold the probe policy', (want) => {
    expect(run(want, binary(POLICIES.desktop.probe)).status).toBe(1)
    expect(run(want, binary(`${POLICIES.desktop[want]} ${POLICIES.desktop.probe}`)).status).toBe(1)
  })
})
