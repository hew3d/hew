// @vitest-environment jsdom
/**
 * Turning the Plugins switch on or off reaches what is already drawn:
 * the Settings tabs and section, the Preview pane's note and the Shop host.
 */
import { act, cleanup, fireEvent, render, renderHook, screen, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { requiresPreview } from '../test/requiresPreview'

const { startHost, stopHost } = vi.hoisted(() => {
  localStorage.removeItem('hew.settings.preview')
  const stopHost = vi.fn()
  return { stopHost, startHost: vi.fn(() => stopHost) }
})

vi.mock('./loaderRoots', async (importOriginal) => ({
  ...(await importOriginal<typeof import('./loaderRoots')>()),
  loadPluginHost: async () => startHost,
  PluginsSettings: () => <div data-testid="plugins-settings" />,
}))
vi.mock('../api/eventPump', () => ({ pumpEvents: vi.fn() }))

import { behaviorEnabled, enabledFeatureIds, featureEnabled, paneAllowed } from '.'
import { previewSwitches } from './switches'
import { PreviewPane } from './PreviewPane'
import { SettingsWindow } from '../settings/SettingsWindow'
import { FluentSettingsPage } from '../settings/FluentSettingsPage'
import { CommandPalette } from '../palette/CommandPalette'
import { useShopPluginHost } from '../shop/usePluginHost'

const setPlugins = (on: boolean): void => act(() => void previewSwitches?.set({ off: [], on: on ? ['plugins'] : [] }))

describe('the Plugins switch changed while Hew runs', () => {
  beforeEach((ctx) => {
    requiresPreview(ctx, 'plugins')
    previewSwitches?.set({ off: [], on: [] })
  })
  afterEach(() => {
    cleanup()
    previewSwitches?.set({ off: [], on: [] })
    vi.clearAllMocks()
  })

  it('answers for the feature as stored now', () => {
    for (const on of [true, false, true]) {
      setPlugins(on)
      expect(featureEnabled('plugins')).toBe(on)
      expect(paneAllowed('plugins')).toBe(on)
      expect(behaviorEnabled('plugin-contributions')).toBe(on)
      expect(enabledFeatureIds().includes('plugins')).toBe(on)
    }
  })

  it('leaves every other feature as the window loaded', () => {
    act(() => void previewSwitches?.set({ off: ['smooth'], on: [] }))
    expect(featureEnabled('smooth')).toBe(true)
  })

  it('adds and removes the Settings tab', () => {
    render(<SettingsWindow />)
    const tab = () => screen.queryByRole('tab', { name: 'Plugins' })
    expect(tab()).toBeNull()
    setPlugins(true)
    fireEvent.click(tab()!)
    expect(screen.getByTestId('plugins-settings')).toBeTruthy()
    // Turned off from another window while its pane shows: Preview instead.
    setPlugins(false)
    expect(tab()).toBeNull()
    expect(screen.queryByTestId('plugins-settings')).toBeNull()
    expect(screen.getByRole('tab', { selected: true }).textContent).toBe('Preview')
    setPlugins(true)
    expect(tab()).not.toBeNull()
  })

  it('adds and removes the section on the in-page Settings', () => {
    render(<FluentSettingsPage onBack={() => {}} />)
    for (const on of [true, false, true]) {
      setPlugins(on)
      expect(screen.queryByTestId('plugins-settings') !== null).toBe(on)
    }
  })

  it('does not say the Plugins switch waits for a restart', () => {
    render(<PreviewPane />)
    for (const on of [true, false, true]) {
      setPlugins(on)
      expect(screen.queryByText(/next time Hew starts/)).toBeNull()
    }
  })

  it('lists the palette command from the next open', () => {
    const palette = (open: boolean) => <CommandPalette open={open} onClose={() => {}} onRun={() => {}} />
    const view = render(palette(false))
    for (const on of [true, false, true]) {
      view.rerender(palette(false))
      setPlugins(on)
      view.rerender(palette(true))
      expect(screen.queryByText('Manage installed plugins and get new ones') !== null).toBe(on)
    }
  })

  it('stops and starts the Shop host', async () => {
    const scene = { note_document_event: vi.fn() } as never
    renderHook(() =>
      useShopPluginHost({ scene, bridge: {} as never, toast: () => undefined, title: () => 'T', harness: () => null }),
    )
    expect(startHost).not.toHaveBeenCalled()
    setPlugins(true)
    await waitFor(() => expect(startHost).toHaveBeenCalledTimes(1))
    setPlugins(false)
    expect(stopHost).toHaveBeenCalledTimes(1)
    setPlugins(true)
    await waitFor(() => expect(startHost).toHaveBeenCalledTimes(2))
  })
})
