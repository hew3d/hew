/**
 * The welcome screen while a plugin command holds the document
 * (docs/design/lost-actions.md D22): everything on it that would open a
 * document is disabled with the reason; the rest works.
 */
import { act, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { setBusy } from '../api/busyState'
import { BUNDLED_SAMPLES, WelcomeScreen } from './WelcomeScreen'

const REASON = 'Waiting for Cut List to finish'
const hold = () => act(() => setBusy({ plugin: 'com.example.parts', pluginName: 'Parts', label: 'Cut List', startedAt: 0, cancel: () => {} }))
const release = () => act(() => setBusy(null))

afterEach(() => release())

const props = () => ({
  recentFiles: ['/models/shed.hew'],
  onClose: vi.fn(),
  onOpen: vi.fn(),
  onOpenRecent: vi.fn(),
  onOpenSample: vi.fn(),
  webRecents: [{ id: 'r1', name: 'bench.hew', timestamp: 0 }] as never,
  onOpenWebRecent: vi.fn(),
  showOnStartup: true,
  onShowOnStartupChange: vi.fn(),
  unit: 'm' as const,
  onUnitChange: vi.fn(),
})

/** The buttons that open a document. */
const openers = () =>
  [/shed\.hew/, /bench\.hew/, /Open a file/, ...BUNDLED_SAMPLES.map((s) => new RegExp(s.title))].map(
    (name) => screen.getByRole('button', { name }) as HTMLButtonElement,
  )

describe('WelcomeScreen while the document is held (D22)', () => {
  it('disables each way of opening a document, with the reason', () => {
    const p = props()
    render(<WelcomeScreen {...p} />)
    hold()
    for (const button of openers()) {
      expect(button, button.textContent ?? '').toBeDisabled()
      expect(button.title, button.textContent ?? '').toBe(REASON)
      fireEvent.click(button)
    }
    expect([p.onOpen, p.onOpenRecent, p.onOpenWebRecent, p.onOpenSample].flatMap((f) => f.mock.calls)).toEqual([])
  })

  it('leaves Start modeling, units and the startup switch working', () => {
    const p = props()
    render(<WelcomeScreen {...p} />)
    hold()
    expect(screen.getByRole('combobox', { name: 'Units' })).toBeEnabled()
    expect(screen.getByRole('checkbox')).toBeEnabled()
    fireEvent.click(screen.getByRole('button', { name: 'Start modeling' }))
    expect(p.onClose).toHaveBeenCalled()
  })

  it('updates in place and comes back as it was', () => {
    render(<WelcomeScreen {...props()} />)
    const state = () => openers().map((b) => ({ disabled: b.disabled, title: b.getAttribute('title') }))
    const free = state()
    hold()
    expect(state()).not.toEqual(free)
    release()
    expect(state()).toEqual(free)
  })
})
