/**
 *  — component tests for the Mac's SettingsWindow: the tab strip (the pages
 * of the shared list, design D37) and the Units and Advanced tabs.
 *
 * The units / debugMode singletons carry module-level state that is reset between
 * tests via the singleton's own setters (faster than vi.resetModules).
 */

import { act, render, screen, fireEvent, waitFor } from '@testing-library/react'
import { describe, expect, it, beforeEach, afterEach, vi } from 'vitest'
import { activateLocale } from '../i18n/activate'
import { SettingsWindow } from './SettingsWindow'
import { renderTab } from './macKit'
import { setLengthUnit, getLengthUnit, getPrecision, setPrecision } from './units'
import { setDebugMode, getDebugMode } from './debugMode'

// The web build's Advanced tab has a "Download diagnostic log" button;
// downloadDiagnosticLog is a real function that creates an <a> element, mocked
// to avoid DOM side effects.
vi.mock('../log/diagnosticLog', async (importOriginal) => {
  const real = await importOriginal<typeof import('../log/diagnosticLog')>()
  return { ...real, downloadDiagnosticLog: vi.fn() }
})

const tabNames = () => screen.getAllByRole('tab').map((t) => t.textContent)
const TABS = ['General', 'Units', 'View', 'Editing', 'Keyboard shortcuts', 'Appearance', 'Library', 'Plugins', 'Server', 'Advanced']

describe('SettingsWindow', () => {
  it('shows one tab per page of the list, in order', () => {
    render(<SettingsWindow />)
    // About and the other new-layout items are not the Mac's.
    expect(tabNames()).toEqual(TABS)
    expect(screen.getAllByRole('tab').map((t) => t.id)).toEqual(
      ['general', 'units', 'view', 'editing', 'shortcuts', 'appearance', 'library', 'plugins', 'server', 'advanced'].map((i) => `settings-tab-${i}`),
    )
  })

  it('opens on General each time', () => {
    const first = renderTab('Units')
    first.unmount()
    render(<SettingsWindow />)
    expect(screen.getByRole('tab', { name: 'General' })).toHaveAttribute('aria-selected', 'true')
    expect(screen.getByRole('combobox', { name: /Language/ })).toBeInTheDocument()
  })

  // M7: the Mac draws the shared list's cards. Search, the version and update
  // card and About stay the new layout's alone.
  it('has no search, update check or About, on any tab', async () => {
    render(<SettingsWindow />)
    for (const tab of screen.getAllByRole('tab')) {
      fireEvent.click(tab)
      // The Plugins section is loaded on first use.
      await waitFor(() => expect(screen.getByRole('tabpanel').querySelector('.hws-card'), tab.textContent!).not.toBeNull(), { timeout: 15_000 })
      expect(document.getElementById('settings-search')).toBeNull()
      for (const id of ['update-check', 'about']) expect(document.getElementById(`settings-${id}`)).toBeNull()
    }
  })

  it('has the sample lengths on Units, which follow the precision', () => {
    setLengthUnit('m')
    renderTab('Units')
    const samples = () => [...document.querySelectorAll('#settings-units-preview [data-settings-sample]')].map((e) => e.textContent)
    const before = samples()
    expect(before).toHaveLength(3)
    fireEvent.change(screen.getByLabelText('Precision'), { target: { value: '1' } })
    expect(samples()).not.toEqual(before)
    setPrecision(3, 'm')
  })

  it('has a reset button only while a setting with a fixed default differs from it', () => {
    setLengthUnit('m')
    renderTab('Units')
    const reset = () => document.querySelector('[data-settings-reset="units-precision"]')
    expect(reset()).toBeNull()
    fireEvent.change(screen.getByLabelText('Precision'), { target: { value: '1' } })
    expect(reset()).toHaveAccessibleName('Reset Precision to default')
    // No fixed default, so never a reset button (D24).
    fireEvent.change(screen.getByRole('combobox', { name: /Length format/ }), { target: { value: 'mm' } })
    expect(document.querySelector('[data-settings-reset="units-format"]')).toBeNull()
    fireEvent.change(screen.getByRole('combobox', { name: /Length format/ }), { target: { value: 'm' } })
    fireEvent.click(reset()!)
    expect(getPrecision('m')).toBe(3)
    expect(reset()).toBeNull()
    setLengthUnit('m')
  })

  it('has the Sources row on Library', () => {
    renderTab('Library')
    expect(document.getElementById('settings-library-sources')).toHaveTextContent('Sources')
  })

  it('the_editing_tab_has_the_copies_are_linked_switch', () => {
    renderTab('Editing')
    const box = screen.getByRole('switch', { name: 'Copies are linked' })
    expect(box).toBeChecked()
    fireEvent.click(box)
    expect(box).not.toBeChecked()
    expect(screen.getByText(/you can still choose a linked copy each time/)).toBeInTheDocument()
    fireEvent.click(box)
  })

  it('switches panes with the tabs', () => {
    renderTab('Units')
    expect(screen.getByRole('tab', { name: 'Units' })).toHaveAttribute('aria-selected', 'true')
    fireEvent.click(screen.getByRole('tab', { name: 'Advanced' }))
    expect(screen.getByRole('tab', { name: 'Advanced' })).toHaveAttribute('aria-selected', 'true')
    expect(screen.getByRole('tab', { name: 'Units' })).toHaveAttribute('aria-selected', 'false')
    expect(screen.getByRole('switch', { name: 'Debug mode' })).toBeInTheDocument()
    expect(screen.queryByRole('combobox')).not.toBeInTheDocument()
  })

  it('40: in a right-to-left language Left and Right are swapped on the tab strip', async () => {
    await act(async () => activateLocale('ar'))
    try {
      render(<SettingsWindow />)
      const tabs = screen.getAllByRole('tab')
      const press = (key: string) => fireEvent.keyDown(document.activeElement!, { key })
      tabs[0].focus()
      press('ArrowLeft')
      expect(document.activeElement).toBe(tabs[1])
      expect(tabs[1]).toHaveAttribute('aria-selected', 'true')
      press('ArrowRight')
      expect(document.activeElement).toBe(tabs[0])
    } finally {
      await act(async () => activateLocale('en'))
    }
  })

  it('40: Right, Left, Home and End on the tab strip move to and select a tab; the strip is one Tab stop', () => {
    render(<SettingsWindow />)
    const tab = (name: string) => screen.getByRole('tab', { name })
    const on = (name: string) => {
      expect(document.activeElement).toBe(tab(name))
      expect(tab(name)).toHaveAttribute('aria-selected', 'true')
      expect(screen.getAllByRole('tab').filter((t) => t.tabIndex === 0)).toEqual([tab(name)])
      expect(screen.getAllByRole('tab').filter((t) => t.tabIndex === -1)).toHaveLength(TABS.length - 1)
    }
    const press = (key: string) => fireEvent.keyDown(document.activeElement!, { key })
    tab('General').focus()
    on('General')
    press('ArrowRight')
    on('Units')
    press('ArrowRight')
    on('View')
    press('ArrowLeft')
    on('Units')
    press('End')
    on('Advanced')
    press('Home')
    on('General')
  })

  it('has the theme choice on Appearance', () => {
    renderTab('Appearance')
    expect(screen.getByRole('combobox', { name: /App theme/ })).toHaveAttribute('id', 'settings-theme')
  })

  it('has the Library folder on Library', () => {
    renderTab('Library')
    expect(document.getElementById('settings-library-folder')).toHaveTextContent('Library folder')
  })

  it('highlights the active tab with the accent-tint rounded rect (theme tokens, no hardcoded colors)', () => {
    renderTab('Units')
    const units = screen.getByRole('tab', { name: 'Units' })
    const advanced = screen.getByRole('tab', { name: 'Advanced' })
    expect(units.style.background).toContain('--accent-tint-15')
    expect(units.style.color).toContain('--accent-text-on-tint')
    expect(advanced.style.backgroundColor).toBe('transparent')
  })
})

describe('the Units tab', () => {
  beforeEach(() => {
    // Reset to a known state before each test
    setLengthUnit('m')
  })

  afterEach(() => {
    setLengthUnit('m')
  })

  it('renders the Measurement system, Length format and Precision selectors with their labels', () => {
    renderTab('Units')
    expect(screen.getByRole('combobox', { name: /Measurement system/ })).toBeInTheDocument()
    expect(screen.getByRole('combobox', { name: /Length format/ })).toBeInTheDocument()
    expect(screen.getByLabelText('Precision')).toBeInTheDocument()
    expect(screen.getByLabelText('Decimal mark')).toBeInTheDocument()
    expect(screen.getAllByRole('combobox')).toHaveLength(4)
  })

  it('Precision lists Exact first, with choices that follow the format', () => {
    setLengthUnit('m')
    const { unmount } = renderTab('Units')
    const metric = screen.getByLabelText('Precision') as HTMLSelectElement
    expect(Array.from(metric.options).map((o) => o.value)).toEqual(['exact', '0', '1', '2', '3', '4', '5', '6'])
    expect(metric.options[0].textContent).toBe('Exact')
    expect(metric.value).toBe('3')
    unmount()

    setLengthUnit('arch')
    renderTab('Units')
    const imperial = screen.getByLabelText('Precision') as HTMLSelectElement
    expect(Array.from(imperial.options).map((o) => o.value)).toEqual([
      'exact', 'foot', '1', '2', '4', '8', '16', '32', '64',
    ])
    expect((imperial.options[1] as HTMLOptionElement).textContent).toBe("Nearest 1'")
    expect(imperial.value).toBe('16')
  })

  it('choosing a Precision sets it for the current format only, and switching back restores it', () => {
    setLengthUnit('arch')
    try {
      renderTab('Units')
      fireEvent.change(screen.getByLabelText('Precision'), { target: { value: '32' } })
      expect(getPrecision('arch')).toBe(32)
      expect(getPrecision('frac_in')).toBe(16)
      expect(getPrecision('m')).toBe(3)
      expect((screen.getByLabelText('Precision') as HTMLSelectElement).value).toBe('32')
      fireEvent.change(screen.getByRole('combobox', { name: /Length format/ }), { target: { value: 'frac_in' } })
      expect((screen.getByLabelText('Precision') as HTMLSelectElement).value).toBe('16')
      fireEvent.change(screen.getByLabelText('Precision'), { target: { value: 'foot' } })
      expect(getPrecision('frac_in')).toBe('foot')
      fireEvent.change(screen.getByRole('combobox', { name: /Measurement system/ }), { target: { value: 'metric' } })
      expect((screen.getByLabelText('Precision') as HTMLSelectElement).value).toBe('3')
      fireEvent.change(screen.getByRole('combobox', { name: /Measurement system/ }), { target: { value: 'imperial' } })
      // Switching system lands on Architectural again, which kept its own value.
      expect((screen.getByLabelText('Precision') as HTMLSelectElement).value).toBe('32')
    } finally {
      setPrecision(16, 'arch')
      setPrecision(16, 'frac_in')
    }
  })

  it('defaults to Metric system when the unit is meters', () => {
    setLengthUnit('m')
    renderTab('Units')
    const [systemSelect] = screen.getAllByRole('combobox') as HTMLSelectElement[]
    expect(systemSelect.value).toBe('metric')
  })

  it('defaults to Imperial system when the unit is architectural', () => {
    setLengthUnit('arch')
    renderTab('Units')
    const [systemSelect] = screen.getAllByRole('combobox') as HTMLSelectElement[]
    expect(systemSelect.value).toBe('imperial')
  })

  it('switching system to Imperial selects the default Imperial format', () => {
    setLengthUnit('m')
    renderTab('Units')
    const [systemSelect] = screen.getAllByRole('combobox') as HTMLSelectElement[]
    fireEvent.change(systemSelect, { target: { value: 'imperial' } })
    // DEFAULT_FORMAT_FOR_SYSTEM['imperial'] = 'arch' (Architectural)
    expect(getLengthUnit()).toBe('arch')
  })

  it('switching format within Metric updates the singleton', () => {
    setLengthUnit('m')
    renderTab('Units')
    const [, formatSelect] = screen.getAllByRole('combobox') as HTMLSelectElement[]
    fireEvent.change(formatSelect, { target: { value: 'cm' } })
    expect(getLengthUnit()).toBe('cm')
  })

  it('shows only Metric formats when the system is Metric', () => {
    setLengthUnit('m')
    renderTab('Units')
    const [, formatSelect] = screen.getAllByRole('combobox') as HTMLSelectElement[]
    const options = Array.from(formatSelect.options).map((o) => o.value)
    // Metric formats: m, cm, mm — no imperial formats
    expect(options).toContain('m')
    expect(options).toContain('cm')
    expect(options).toContain('mm')
    expect(options).not.toContain('arch')
    expect(options).not.toContain('frac')
  })

  it('shows only Imperial formats when the system is Imperial', () => {
    setLengthUnit('arch')
    renderTab('Units')
    const [, formatSelect] = screen.getAllByRole('combobox') as HTMLSelectElement[]
    const options = Array.from(formatSelect.options).map((o) => o.value)
    expect(options).toContain('arch')
    expect(options).not.toContain('m')
  })
})

describe('the Advanced tab', () => {
  beforeEach(() => {
    setDebugMode(false)
    vi.clearAllMocks()
  })

  afterEach(() => {
    setDebugMode(false)
  })

  const box = () => screen.getByRole('switch', { name: 'Debug mode' })

  it('has the Debug mode switch with the list’s id and the Debug note', () => {
    renderTab('Advanced')
    expect(box()).toHaveAttribute('id', 'settings-debug-mode')
    expect(screen.getByRole('tabpanel')).toHaveTextContent('torture mode')
  })

  it('shows the stored value', async () => {
    renderTab('Advanced')
    expect(box()).not.toBeChecked()
    setDebugMode(true)
    await waitFor(() => expect(box()).toBeChecked())
  })

  it('turns Debug mode on and off', () => {
    renderTab('Advanced')
    fireEvent.click(box())
    expect(getDebugMode()).toBe(true)
    fireEvent.click(box())
    expect(getDebugMode()).toBe(false)
  })

  it('renders a Download diagnostic log button on web (not Tauri)', () => {
    // isTauri is false in jsdom — the web branch should render a button
    renderTab('Advanced')
    expect(screen.getByRole('button', { name: /download diagnostic log/i })).toBeInTheDocument()
  })
})
