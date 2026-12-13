// Where the update mark shows in the editor: INDEX-PLAN I53.

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { act, cleanup, render, screen } from '@testing-library/react'
import { requiresPreview } from '../test/requiresPreview'
import { MenuBar } from '../panels/MenuBar'

const DOT = '[data-plugin-update-dot]'

beforeEach((ctx) => requiresPreview(ctx, 'plugins'))
beforeEach(() => {
  // An empty browser file system: nothing installed.
  const root = {
    getDirectoryHandle: async () => {
      throw new Error('NotFoundError')
    },
  }
  vi.stubGlobal('navigator', { ...navigator, storage: { getDirectory: async () => root } })
})
afterEach(() => {
  cleanup()
  localStorage.clear()
  vi.unstubAllGlobals()
  document.body.innerHTML = ''
})

/** Sets the stored preview switch and count, then loads the module fresh:
 *  the wall reads the switch once, when the app loads. */
function store(on: boolean, count: number) {
  vi.resetModules()
  localStorage.setItem('hew.settings.preview', JSON.stringify({ off: on ? [] : ['plugins'], on: on ? ['plugins'] : [] }))
  localStorage.setItem('hew.plugin.updates', String(count))
}

/** Another window writes the count. */
function writtenElsewhere(count: number) {
  act(() => {
    localStorage.setItem('hew.plugin.updates', String(count))
    window.dispatchEvent(new StorageEvent('storage', { key: 'hew.plugin.updates', newValue: String(count) }))
  })
}

describe('the Plugins tab', () => {
  async function open(on: boolean, count: number) {
    store(on, count)
    const { SettingsWindow } = await import('../settings/SettingsWindow')
    render(<SettingsWindow />)
  }

  it('has a dot while an update waits, and follows other windows', async () => {
    await open(true, 1)
    const tab = screen.getByRole('tab', { name: /^Plugins/ })
    expect(tab.querySelector(DOT)).not.toBeNull()
    expect(document.querySelectorAll(DOT)).toHaveLength(1)
    writtenElsewhere(0)
    expect(document.querySelector(DOT)).toBeNull()
    writtenElsewhere(2)
    expect(tab.querySelector(DOT)).not.toBeNull()
  })

  it('has none with no update', async () => {
    await open(true, 0)
    expect(screen.getByRole('tab', { name: 'Plugins' }).querySelector(DOT)).toBeNull()
  })
})

describe('the Fluent Settings page', () => {
  async function open(on: boolean, count: number) {
    store(on, count)
    const { FluentSettingsPage } = await import('../settings/FluentSettingsPage')
    render(<FluentSettingsPage onBack={() => {}} />)
  }

  it('has a dot on the Plugins section header while an update waits', async () => {
    await open(true, 1)
    expect(document.querySelectorAll(DOT)).toHaveLength(1)
    expect(document.querySelector(DOT)!.parentElement).toHaveTextContent(/^Plugins$/)
    writtenElsewhere(0)
    expect(document.querySelector(DOT)).toBeNull()
  })

  it('has none while the switch is off', async () => {
    await open(false, 1)
    expect(document.querySelector(DOT)).toBeNull()
  })
})

describe('the gear button', () => {
  const noop = () => {}
  const props = {
    name: 'Untitled', saveState: '', nativeMenuBar: false,
    onNew: noop, onOpen: noop, onSave: noop, onSaveAs: noop, onImport: noop, onExport: noop,
    onPrint: noop, onUndo: noop, onRedo: noop, canUndo: false, canRedo: false, onOpenSettings: noop,
  }

  it('has a dot when asked to, and no new words', () => {
    const plain = render(<MenuBar {...props} />)
    const words = plain.container.textContent
    expect(plain.container.querySelector(DOT)).toBeNull()
    plain.unmount()
    const marked = render(<MenuBar {...props} settingsMark />)
    const gear = screen.getByRole('button', { name: 'Settings' })
    expect(gear.querySelector(DOT)).not.toBeNull()
    expect(marked.container.querySelectorAll(DOT)).toHaveLength(1)
    expect(marked.container.textContent).toBe(words)
  })
})
