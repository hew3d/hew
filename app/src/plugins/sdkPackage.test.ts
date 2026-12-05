/**
 * What a plugin author may copy from `sdk/plugin` under its MIT license:
 * the files the package names. The runtime Hew injects into a realm is
 * Hew's own code and none of those files reach into the app.
 */

import { readFileSync } from 'node:fs'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { beforeEach, describe, expect, it } from 'vitest'
import { requiresPreview } from '../test/requiresPreview'

const SDK = join(resolve(dirname(fileURLToPath(import.meta.url)), '../../..'), 'sdk/plugin')

describe("the plugin SDK's package files", () => {
  beforeEach((ctx) => requiresPreview(ctx, 'plugins'))

  const files = (JSON.parse(readFileSync(join(SDK, 'package.json'), 'utf8')) as { files: string[] }).files

  it('import nothing of the app', () => {
    expect(files.length).toBeGreaterThan(0)
    for (const file of files) {
      expect(readFileSync(join(SDK, file), 'utf8'), file).not.toMatch(/(from|import|require)\s*\(?\s*['"][^'"]*app\/src/)
    }
  })

  it('have an index.js that stays a shim over the globals Hew defines', () => {
    const code = readFileSync(join(SDK, 'index.js'), 'utf8')
      .split('\n')
      .filter((line) => line.trim() !== '' && !line.startsWith('//'))
    expect(code).toEqual(['export const hew = globalThis.hew', 'export const HewRefusal = globalThis.HewRefusal'])
  })
})
