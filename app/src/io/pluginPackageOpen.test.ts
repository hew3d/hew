// @vitest-environment jsdom
//
// A `.hewplugin` is not a model. Open refuses it as an unsupported kind
// before any importer runs. A drop names it a plugin package, which is never
// a usable file: nothing opens, imports or stages it, and the window only
// says where plugins are installed from (D26; the notice itself is
// App.pluginPackageDrop*.test.tsx and ShopApp.test.tsx).
// Installing a plugin is only ever done from the Library.

import { readFileSync } from 'node:fs'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { describe, expect, it } from 'vitest'
import { UnsupportedFileError } from './fileHost'
import { WebFileHost } from './webFileHost'
import { classifyDroppedFile, firstDroppableIndex, firstDroppablePath } from './dropRouting'

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), '..')

describe('opening a .hewplugin', () => {
  it('File > Open refuses it as an unrecognized kind, never as a model or a plugin', async () => {
    const opened = new WebFileHost().openAny()
    const input = document.querySelector('input[type=file]') as HTMLInputElement
    const bytes = new Uint8Array([0x50, 0x4b, 3, 4])
    Object.defineProperty(input, 'files', {
      value: [{ name: 'tool.hewplugin', arrayBuffer: () => Promise.resolve(bytes.buffer) }],
    })
    input.dispatchEvent(new Event('change'))
    // The same answer any unknown extension gets: an UnsupportedFileError.
    // Not a `hew` pick, not the COLLADA importer, and not a plugin kind.
    await expect(opened).rejects.toBeInstanceOf(UnsupportedFileError)
  })

  it('the picker offers no .hewplugin', () => {
    new WebFileHost().openAny().catch(() => undefined)
    const input = document.querySelector('input[type=file]') as HTMLInputElement
    expect(input.accept).not.toMatch(/hewplugin/)
  })

  it('a drop classifies it as a plugin package, which no drop path opens', () => {
    // Drops are classified by io/dropRouting.ts, which App.tsx calls for
    // every dropped file and every desktop drop path.
    for (const name of ['tool.hewplugin', 'TOOL.HEWPLUGIN', 'Tool.HewPlugin', '/a b/tool.hewplugin', 'C:\\x\\tool.hewplugin']) {
      expect(classifyDroppedFile(name), name).toBe('plugin-package')
    }
    for (const name of ['tool.hewplugin.txt', '.hewplugin', 'tool.hewplugins']) {
      expect(classifyDroppedFile(name), name).toBe('unsupported')
    }
    expect(firstDroppablePath(['/home/k/tool.hewplugin'])).toBeUndefined()
    expect(firstDroppableIndex(['tool.hewplugin'])).toBe(-1)
    expect(firstDroppablePath(['C:\\x\\tool.hewplugin', 'C:\\x\\b.hew'])).toBe('C:\\x\\b.hew')
  })

  it('no file host mentions the package type, so none can read or stage one (traced in source)', () => {
    const app = readFileSync(join(SRC, 'App.tsx'), 'utf8')
    expect(app).toMatch(/classifyDroppedFile\(/)
    expect(app).toMatch(/firstDroppablePath\(/)
    for (const rel of ['App.tsx', 'io/webFileHost.ts', 'io/tauriFileHost.ts', 'io/fileHost.ts']) {
      expect(readFileSync(join(SRC, rel), 'utf8'), rel).not.toMatch(/\.hewplugin['"`]|plugin_stage|stageFile/)
    }
  })
})
