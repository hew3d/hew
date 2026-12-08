/**
 * The registry, ledger and bundle rows the language work adds or removes
 * (M5 D35, D38, D53, D54): the host command `hew.i18n.set_locale` is in
 * the Plugins feature's `apiCommands` and in the generated API
 * artifacts, the boot script carries `hew.i18n` and no code generation,
 * and the refusal ledger no longer lists a `$t` key as refused. The
 * kernel's own rows are in `crates/api/tests/commands_i18n.rs`; the boot
 * script's pinned hash is `boot/bootArtifacts.test.ts`.
 */

import { readFileSync } from 'node:fs'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { beforeEach, describe, expect, it } from 'vitest'
import { requiresPreview } from '../test/requiresPreview'

const HERE = dirname(fileURLToPath(import.meta.url))
const ROOT = resolve(HERE, '../../..')
const read = (path: string): string => readFileSync(join(ROOT, path), 'utf8')

describe('the language rows', () => {
  beforeEach((ctx) => requiresPreview(ctx, 'plugins'))

  it('lists hew.i18n.set_locale among the plugins feature apiCommands', () => {
    const features = (JSON.parse(read('preview-features.json')) as { features: { id: string; apiCommands: string[] }[] }).features
    const plugins = features.find((f) => f.id === 'plugins')
    expect(plugins?.apiCommands).toContain('hew.i18n.set_locale')
  })

  it('has the command in the generated client and in the registry source', () => {
    expect(read('app/src/api/hewApi.gen.ts').includes("'hew.i18n.set_locale'")).toBe(true)
    expect(read('crates/api/src/registry.rs').includes('"hew.i18n.set_locale"')).toBe(true)
  })

  it('no longer has a ledger row for a refused $t key', () => {
    const ledger = read('corpus/refusals/LEDGER.tsv')
    expect(ledger.includes('manifest_localization_key_unsupported')).toBe(false)
    expect(ledger.includes('localization_key_unsupported')).toBe(false)
  })

  it('no longer documents the refusal in the plugin guide', () => {
    expect(read('docs/agents/PLUGINS.md').includes('localization_key_unsupported')).toBe(false)
  })

  it('adds no refusal name of its own: the command is answered with the existing invalid_params', () => {
    const ledger = read('corpus/refusals/LEDGER.tsv')
    expect(/^(locale_invalid|invalid_locale|unknown_locale|locale_unknown)\t/m.test(ledger)).toBe(false)
  })

  it('has hew.i18n in the boot script, which generates no code', () => {
    const boot = read('app/src/plugins/boot/boot-1.js')
    expect(boot.includes('hew.i18n.set_locale')).toBe(true)
    expect(/\bnew Function\s*\(/.test(boot)).toBe(false)
    // The boot script is about 272 KB with @lingui/core and the compiler;
    // only a lower bound is asserted.
    expect(boot.length).toBeGreaterThan(160_000)
  })

  it('is built with NODE_ENV defined as production', () => {
    expect(/NODE_ENV/.test(read('sdk/plugin/build.mjs'))).toBe(true)
    expect(/production/.test(read('sdk/plugin/build.mjs'))).toBe(true)
    const pkg = JSON.parse(read('sdk/plugin/package.json')) as { devDependencies: Record<string, string> }
    expect(Object.keys(pkg.devDependencies)).toEqual(expect.arrayContaining(['@lingui/core', '@lingui/message-utils']))
  })
})
