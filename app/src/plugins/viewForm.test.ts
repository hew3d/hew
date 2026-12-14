// Grid or list, remembered per view (LIBRARY-PLUGINS-SIDE.md D22).

import { readFileSync } from 'node:fs'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { requiresPreview } from '../test/requiresPreview'
import { readViewForm, writeViewForm } from './viewForm'

const INSTALLED = 'hew.plugins.view.installed'
const LIST = 'hew.plugins.view.list'

beforeEach((ctx) => requiresPreview(ctx, 'plugins'))
beforeEach(() => localStorage.clear())
afterEach(() => {
  vi.restoreAllMocks()
  localStorage.clear()
})

describe('the per-view form', () => {
  it('starts as a list on Installed and a grid on the plugin list', () => {
    expect(readViewForm('installed')).toBe('list')
    expect(readViewForm('list')).toBe('grid')
  })

  it('keeps each view\'s choice under its own key', () => {
    writeViewForm('installed', 'grid')
    expect(localStorage.getItem(INSTALLED)).toBe('grid')
    expect(localStorage.getItem(LIST)).toBeNull()
    expect(readViewForm('installed')).toBe('grid')
    expect(readViewForm('list')).toBe('grid')
    writeViewForm('list', 'list')
    expect(localStorage.getItem(LIST)).toBe('list')
    expect(readViewForm('list')).toBe('list')
    expect(readViewForm('installed')).toBe('grid')
  })

  it('never reads or writes the Library\'s own choice', () => {
    localStorage.setItem('hew.library.view', 'grid')
    const get = vi.spyOn(Storage.prototype, 'getItem')
    const set = vi.spyOn(Storage.prototype, 'setItem')
    expect(readViewForm('installed')).toBe('list')
    writeViewForm('installed', 'list')
    writeViewForm('list', 'list')
    expect([...get.mock.calls, ...set.mock.calls].map((c) => c[0])).not.toContain('hew.library.view')
    expect(localStorage.getItem('hew.library.view')).toBe('grid')
  })

  it('falls back to the default for a stored value it does not know, and when storage throws', () => {
    localStorage.setItem(INSTALLED, 'carousel')
    expect(readViewForm('installed')).toBe('list')
    vi.spyOn(Storage.prototype, 'getItem').mockImplementation(() => {
      throw new Error('blocked')
    })
    vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => {
      throw new Error('blocked')
    })
    expect(readViewForm('list')).toBe('grid')
    expect(() => writeViewForm('list', 'list')).not.toThrow()
  })

  it('both keys are listed in the plugins feature\'s storage', () => {
    const root = resolve(dirname(fileURLToPath(import.meta.url)), '../../..')
    const all = JSON.parse(readFileSync(join(root, 'preview-features.json'), 'utf8')) as { features: { id: string; loader?: { storage?: string[] } }[] }
    const storage = all.features.find((f) => f.id === 'plugins')?.loader?.storage ?? []
    expect(storage).toContain(`localStorage keys: ${INSTALLED}`)
    expect(storage).toContain(`localStorage keys: ${LIST}`)
  })
})
