/**
 * The plugin exports of the REAL compiled kernel throw
 * `{name, args, detail}` (GRADUATION-PLAN D37): the name the page sees, the
 * values its message needs, and today's English.
 */

import { readFileSync } from 'node:fs'
import { join } from 'node:path'
import { beforeAll, beforeEach, describe, expect, it } from 'vitest'
import { previewBuild } from '../preview/build'
import { requiresPreview } from '../test/requiresPreview'
import { manifestJson } from './testKit'

type Exports = {
  plugin_manifest_parse(t: string): string
  plugin_install_check(manifest: string, source: string, running: string, installed: string): void
  plugin_consent(manifest: string, source: string): string
  plugin_package_from_zip(bytes: Uint8Array): string
}
let kernel: Exports

beforeAll(async () => {
  if (!previewBuild) return
  const module = await import('../wasm/pkg/wasm_api.js')
  await module.default({ module_or_path: readFileSync(join(process.cwd(), 'src/wasm/pkg/wasm_api_bg.wasm')) })
  kernel = module as unknown as Exports
})

beforeEach((ctx) => requiresPreview(ctx, 'plugins'))

const thrown = (run: () => unknown): unknown => {
  try {
    run()
  } catch (e) {
    return e
  }
  throw new Error('nothing was thrown')
}

const FILE = JSON.stringify({ kind: 'file', name: 'one.hewplugin' })
const manifest = (over: Record<string, unknown> = {}): string => manifestJson(over)
const refused = (name: string, args: Record<string, unknown>) => ({ name, args: expect.objectContaining(args), detail: expect.any(String) })

describe('plugin export errors', () => {
  it('names a manifest that does not parse', () => {
    expect(thrown(() => kernel.plugin_manifest_parse('{'))).toEqual(refused('manifest_malformed', {}))
  })

  it('carries both versions of a plugin that needs a newer Hew', () => {
    const e = thrown(() => kernel.plugin_install_check(manifest({ hew: '>=99' }), FILE, '1.5.0', '[]'))
    expect(e).toEqual(refused('hew_version_unsupported', { required: '>=99', running: '1.5.0' }))
    expect((e as { detail: string }).detail).toBe('This plugin needs Hew >=99, and this is Hew 1.5.0.')
  })

  it('carries the API a manifest asks for', () => {
    expect(thrown(() => kernel.plugin_manifest_parse(manifest({ api: 99 })))).toEqual(refused('api_unsupported', { api: 99 }))
  })

  it('names the plugins that are missing', () => {
    const e = thrown(() => kernel.plugin_install_check(manifest({ requires: [{ id: 'com.example.base', range: '^1' }] }), FILE, '1.5.0', '[]'))
    expect(e).toEqual(refused('dependency_missing', {}))
    expect((e as { args: { names: string[] } }).args.names.join()).toContain('com.example.base')
  })

  it('carries the reserved id', () => {
    const e = thrown(() => kernel.plugin_consent(manifest({ id: 'org.hew3d.x' }), FILE))
    expect(e).toEqual(refused('reserved_id', { id: 'org.hew3d.x' }))
  })

  it('says a file that is no zip is unreadable', () => {
    expect(thrown(() => kernel.plugin_package_from_zip(new Uint8Array([1, 2, 3])))).toEqual(refused('package_unreadable', { why: 'unreadable' }))
  })

  it('names a bad argument too', () => {
    expect(thrown(() => kernel.plugin_install_check(manifest(), FILE, 'not a version', '[]'))).toEqual(refused('plugin_bad_input', {}))
  })
})
