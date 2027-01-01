import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import { fireEvent, render, screen, within } from '@testing-library/react'
import { readFileSync } from 'node:fs'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { SettingsWindow } from '../settings/SettingsWindow'
import { previewSwitches } from './switches'
import { PREVIEW_SETTINGS } from './copy'
import { loftUseUpSetting, loftUsesUpOutlines } from './loftOutlines'
import type { PreviewFeature } from './registry'
import { requiresPreview } from '../test/requiresPreview'

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), '../../..')
const FEATURES = (JSON.parse(readFileSync(join(ROOT, 'preview-features.json'), 'utf8')) as { features: PreviewFeature[] }).features

describe('Settings > Advanced, Preview features (preview builds)', () => {
  beforeEach((ctx) => { requiresPreview(ctx) })
  beforeEach(() => previewSwitches?.set({ off: [], on: [] }))
  afterEach(() => previewSwitches?.set({ off: [], on: [] }))

  it('lists one row per registry feature: name, state line, switch', () => {
    render(<SettingsWindow />)
    fireEvent.click(screen.getByRole('tab', { name: 'Advanced' }))
    const pane = document.getElementById('settings-preview-features')!
    for (const f of FEATURES) {
      expect(within(pane).getByText(f.name)).toBeInTheDocument()
      expect(within(pane).getByText(f.state, { exact: false })).toBeInTheDocument()
      expect(pane.querySelector(`[data-preview-switch="${f.id}"]`)).not.toBeNull()
    }
    // One per feature, and the Loft tool's own.
    expect(within(pane).getAllByRole('switch')).toHaveLength(FEATURES.length + 1)
    // Every feature starts on, except one the registry marks off until asked for.
    for (const f of FEATURES) {
      expect(pane.querySelector(`[data-preview-switch="${f.id}"]`)!.getAttribute('aria-checked'), f.id).toBe(String(f.defaultOn !== false))
      expect(pane.querySelector(`[data-preview-switch="${f.id}"]`)!.closest('.hws-card'), f.id).not.toBeNull()
    }
  })

  it('stores a switch under the preview setting and says it applies at the next start', () => {
    render(<SettingsWindow />)
    fireEvent.click(screen.getByRole('tab', { name: 'Advanced' }))
    const first = FEATURES[0]
    const sw = document.querySelector(`[data-preview-switch="${first.id}"]`) as HTMLElement
    expect(sw).toHaveAttribute('role', 'switch')
    fireEvent.click(sw)
    expect(previewSwitches?.get()).toEqual({ off: [first.id], on: [] })
    expect(localStorage.getItem('hew.settings.preview')).toBe(JSON.stringify({ off: [first.id] }))
    expect(screen.getByText(PREVIEW_SETTINGS.pending(false), { exact: false })).toBeInTheDocument()
    fireEvent.click(sw)
    expect(previewSwitches?.get()).toEqual({ off: [], on: [] })
  })

  it('has no switch for Plugins, and a value stored for it does nothing', () => {
    localStorage.setItem('hew.settings.preview', JSON.stringify({ off: ['plugins'] }))
    window.dispatchEvent(new StorageEvent('storage', { key: 'hew.settings.preview', newValue: JSON.stringify({ off: ['plugins'] }) }))
    render(<SettingsWindow />)
    fireEvent.click(screen.getByRole('tab', { name: 'Advanced' }))
    expect(document.querySelector('[data-preview-switch="plugins"]')).toBeNull()
    expect(screen.getByRole('tab', { name: 'Plugins' })).toBeInTheDocument()
  })

  it("has the Loft tool's outline switch, on until switched off, under its own key", () => {
    localStorage.removeItem('hew.settings.loft-use-up-outlines')
    render(<SettingsWindow />)
    fireEvent.click(screen.getByRole('tab', { name: 'Advanced' }))
    const sw = screen.getByRole('switch', { name: new RegExp(PREVIEW_SETTINGS.loftUseUp.label) })
    expect(sw).toBeChecked()
    expect(sw.closest('.hws-card')).not.toBeNull()
    fireEvent.click(sw)
    expect(sw).not.toBeChecked()
    expect(loftUsesUpOutlines()).toBe(false)
    expect(localStorage.getItem('hew.settings.loft-use-up-outlines')).toBe('false')
    // Not a feature switch: the feature list is untouched.
    expect(previewSwitches?.get()).toEqual({ off: [], on: [] })
    fireEvent.click(sw)
    expect(loftUseUpSetting?.get()).toBe(true)
  })

  it('reads a value stored before default-off features existed', () => {
    const first = FEATURES.find((f) => f.defaultOn !== false)!
    localStorage.setItem('hew.settings.preview', JSON.stringify({ off: [first.id] }))
    window.dispatchEvent(new StorageEvent('storage', { key: 'hew.settings.preview', newValue: JSON.stringify({ off: [first.id] }) }))
    expect(previewSwitches?.get()).toEqual({ off: [first.id], on: [] })
  })
})
