// @vitest-environment jsdom
/**
 * The page's shell and its plain entries (design D20 to D24, D27): navigation
 * in its three widths, the breadcrumb, sections, controls and reset buttons.
 */
import { act, fireEvent, screen, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { previewBuild } from '../../preview'
import { previewSwitches } from '../../preview/switches'
import { PREVIEW_TAG } from '../../preview/copy'
import {
  SETTINGS_ITEMS,
  isSettingEntry,
  resolveText,
  type PageId,
  type SettingEntry,
  type SettingId,
  type SettingValue,
} from '../settingsList'
import { setLengthUnit, getLengthUnit, getPrecision, setPrecision } from '../units'
import { setSmoothCamera, getSmoothCamera } from '../view'
import {
  all,
  card,
  choose,
  control,
  goTo,
  must,
  navButton,
  optionsOf,
  pageDialog,
  renderPage,
  resetButton,
  valueOf,
} from './pageKit'

const env = vi.hoisted(() => ({ desktop: false, updater: false, supported: false }))
vi.mock('../../io/fileHost', async (original) => ({
  ...(await original<typeof import('../../io/fileHost')>()),
  get isTauri() {
    return env.desktop
  },
}))
vi.mock('../../updater/updateIpc', async (original) => ({
  ...(await original<typeof import('../../updater/updateIpc')>()),
  updaterAvailable: () => Promise.resolve(env.updater),
  updateAutoGet: () => Promise.resolve({ supported: env.supported, enabled: true }),
  updateAutoSet: (enabled: boolean) => Promise.resolve({ supported: env.supported, enabled }),
}))

const width = (px: number): void => {
  act(() => {
    Object.defineProperty(window, 'innerWidth', { configurable: true, writable: true, value: px })
    window.dispatchEvent(new Event('resize'))
  })
}

const entry = (id: SettingId): SettingEntry => {
  const found = SETTINGS_ITEMS.filter(isSettingEntry).find((e) => e.id === id)
  if (found === undefined) throw new Error(id)
  return found
}

beforeEach(() => {
  localStorage.clear()
  Object.assign(env, { desktop: false, updater: false, supported: false })
  previewSwitches?.set({ off: [], on: [] })
  width(1280)
})
afterEach(() => {
  previewSwitches?.set({ off: [], on: [] })
  setLengthUnit('m')
})

const WEB_PAGES: PageId[] = ['general', 'units', 'view', 'editing', 'shortcuts', 'appearance', 'library', 'plugins', 'server', 'advanced', 'about']

describe('the page', () => {
  it('is a labelled modal dialog, marked in every build', () => {
    renderPage()
    expect(pageDialog()).toHaveAttribute('aria-modal', 'true')
    expect(pageDialog()).toHaveAttribute('data-settings-page')
    // Read by the layering: above the workspace, set on the element itself.
    expect(Number(pageDialog().style.zIndex)).toBeGreaterThan(0)
  })

  it('has a back button that closes Settings, in every width', () => {
    const { onClose } = renderPage()
    for (const [px, i] of [[1280, 1], [800, 2], [600, 3]]) {
      width(px)
      fireEvent.click(must('[data-settings-back]', pageDialog()))
      expect(onClose).toHaveBeenCalledTimes(i)
    }
  })

  it('closes from a sub-page with the back button, not one level up', () => {
    const { onClose } = renderPage()
    goTo('shortcuts')
    fireEvent.click(must('[data-settings-category="draw"]'))
    fireEvent.click(must('[data-settings-back]'))
    expect(onClose).toHaveBeenCalledTimes(1)
  })
})

describe('navigation', () => {
  it('lists the pages that have something, in order, with About last', () => {
    renderPage()
    const ids = all('[id^="settings-nav-"]').map((e) => e.id.replace('settings-nav-', ''))
    expect(ids).toEqual(WEB_PAGES)
  })

  it('marks the current page and shows it', () => {
    renderPage()
    goTo('view')
    expect(navButton('view')).toHaveAttribute('aria-current', 'page')
    expect(navButton('units')).not.toHaveAttribute('aria-current', 'page')
    expect(control('view-smooth-camera')).toBeInTheDocument()
    expect(document.querySelector('[data-settings-item="units-system"]')).toBeNull()
  })

  it('is a full pane from 1008 px, icons down to 641 px, and an overlay below', () => {
    renderPage()
    for (const [px, mode] of [[1008, 'full'], [1007, 'icons'], [641, 'icons'], [640, 'overlay']] as const) {
      width(px)
      expect(pageDialog()).toHaveAttribute('data-settings-nav', mode)
    }
  })

  it('names each icon in the strip', () => {
    renderPage()
    width(800)
    for (const id of WEB_PAGES) expect(navButton(id)).toHaveAccessibleName()
  })

  it('opens the pane from the hamburger at 640 px, and choosing a page closes it', () => {
    renderPage()
    width(600)
    expect(pageDialog()).not.toHaveAttribute('data-settings-nav-open')
    fireEvent.click(must('[data-settings-menu]'))
    expect(pageDialog()).toHaveAttribute('data-settings-nav-open')
    goTo('units')
    expect(pageDialog()).not.toHaveAttribute('data-settings-nav-open')
    expect(control('units-system')).toBeInTheDocument()
  })

  it('shows Plugins in every build, with no Preview badge', () => {
    renderPage()
    expect(navButton('plugins')).not.toBeNull()
    expect(navButton('plugins')).not.toHaveTextContent(PREVIEW_TAG)
    expect(navButton('plugins')!.querySelector('[data-plugins-tab-icon]')).not.toBeNull()
  })

  it('moves to General when the page being shown stops existing', () => {
    // The list allows an item's availability to change while it shows.
    const plugins = SETTINGS_ITEMS.find((i) => i.id === 'plugins')!
    let there = true
    let changed = (): void => {}
    const available = vi.spyOn(plugins, 'available').mockImplementation(() => there)
    plugins.subscribeAvailable = (onChange) => {
      changed = onChange
      return () => {}
    }
    try {
      renderPage()
      goTo('plugins')
      act(() => {
        there = false
        changed()
      })
      expect(navButton('plugins')).toBeNull()
      expect(navButton('general')).toHaveAttribute('aria-current', 'page')
      expect(control('language')).toBeInTheDocument()
    } finally {
      available.mockRestore()
      delete plugins.subscribeAvailable
    }
  })

  it('has a breadcrumb naming the page', () => {
    renderPage()
    goTo('view')
    const crumbs = must('[data-settings-breadcrumb]')
    expect(must('[aria-current="page"]', crumbs)).toHaveTextContent('View')
  })
})

/** Every section heading of the list is drawn over its items. */
describe('sections', () => {
  it('heads the update rows on General', async () => {
    Object.assign(env, { desktop: true, updater: true, supported: true })
    renderPage()
    goTo('general')
    await waitFor(() => expect(control('auto-update')).toBeInTheDocument())
    expect(screen.getByRole('heading', { name: 'Updates' })).toBeInTheDocument()
  })

  it('has no Updates heading where there is nothing under it', () => {
    renderPage()
    goTo('general')
    expect(screen.queryByRole('heading', { name: 'Updates' })).toBeNull()
  })

  it('heads the preview features on Advanced in preview builds only', () => {
    renderPage()
    goTo('advanced')
    expect(screen.queryByRole('heading', { name: 'Preview features' }) !== null).toBe(previewBuild)
  })
})

describe('plain settings', () => {
  const kinds: [SettingId, PageId, string][] = [
    ['language', 'general', 'combobox'],
    ['view-zoom-speed', 'view', 'slider'],
    ['view-smooth-camera', 'view', 'switch'],
    ['view-measurements-position', 'view', 'radiogroup'],
    ['units-format', 'units', 'combobox'],
    ['theme', 'appearance', 'combobox'],
  ]

  it.each(kinds)('%s is drawn as its control, named by its label', (id, page, role) => {
    renderPage()
    goTo(page)
    const el = control(id)
    expect(screen.getAllByRole(role)).toContain(el)
    expect(el).toHaveAccessibleName(new RegExp(resolveText(entry(id).label)))
  })

  it('writes a choice to the store at once, and shows a change made elsewhere', () => {
    renderPage()
    goTo('units')
    choose(control('units-format'), 'cm')
    expect(getLengthUnit()).toBe('cm')
    act(() => setLengthUnit('mm'))
    expect(valueOf(control('units-format'))).toBe('mm')
    goTo('view')
    choose(control('view-smooth-camera'), 'false')
    expect(getSmoothCamera()).toBe(false)
    act(() => setSmoothCamera(true))
    expect(valueOf(control('view-smooth-camera'))).toBe('true')
  })

  it('offers the current system’s formats and the format’s precisions', () => {
    renderPage()
    goTo('units')
    expect(optionsOf(control('units-format'))).toEqual(['m', 'cm', 'mm'])
    choose(control('units-system'), 'imperial')
    expect(optionsOf(control('units-format'))).toEqual(['arch', 'frac_in', 'dec_in'])
    expect(optionsOf(control('units-precision'))).toEqual(['exact', 'foot', '1', '2', '4', '8', '16', '32', '64'])
    choose(control('units-precision'), '32')
    expect(getPrecision('arch')).toBe(32)
    expect(valueOf(control('units-precision'))).toBe('32')
    setPrecision(16, 'arch')
  })

  it('writes the slider stop', () => {
    renderPage()
    goTo('view')
    choose(control('view-zoom-speed'), '4')
    expect(localStorage.getItem('hew.settings.zoomWheelSpeed')).toBe('4')
  })

  it('keeps every control enabled', () => {
    renderPage()
    for (const page of ['general', 'units', 'view', 'editing', 'appearance'] as const) {
      goTo(page)
      for (const e of SETTINGS_ITEMS.filter(isSettingEntry).filter((e) => e.page === page)) {
        const el = document.getElementById(`settings-${e.id}`)
        if (el === null) continue
        expect(el, e.id).not.toBeDisabled()
        expect(el, e.id).not.toHaveAttribute('aria-disabled', 'true')
      }
    }
  })
})

const settings = SETTINGS_ITEMS.filter(isSettingEntry).filter((e) => e.id !== 'auto-update')

/** A value other than the default. */
const otherThan = (e: SettingEntry): SettingValue => {
  const value = e.binding.read!()
  return typeof value === 'boolean' ? !value : e.options().map((o) => o.value).find((v) => v !== value)!
}

describe('reset to default (table 4.1)', () => {
  it.each(settings.filter((e) => e.defaultValue !== undefined).map((e) => [e.id, e] as const))(
    '%s has a reset button only while it differs, and it restores the default',
    (id, e) => {
      // The 3D Mouse page is the desktop shell's alone.
      env.desktop = e.page === 'spacemouse'
      const initial = e.defaultValue!()
      e.binding.write!(initial)
      renderPage()
      goTo(e.page)
      expect(resetButton(id)).toBeNull()
      act(() => e.binding.write!(otherThan(e)))
      expect(resetButton(id)).toHaveAccessibleName()
      fireEvent.click(resetButton(id)!)
      expect(e.binding.read!()).toBe(initial)
      expect(resetButton(id)).toBeNull()
      expect(valueOf(control(id))).toBe(String(initial))
    },
  )

  it.each(settings.filter((e) => e.defaultValue === undefined).map((e) => [e.id, e] as const))(
    '%s never has one',
    (id, e) => {
      renderPage()
      goTo(e.page)
      expect(control(id)).toBeInTheDocument()
      act(() => e.binding.write!(otherThan(e)))
      expect(resetButton(id)).toBeNull()
    },
  )

  it('has none on automatic updates', async () => {
    Object.assign(env, { desktop: true, updater: true, supported: true })
    renderPage()
    goTo('general')
    await waitFor(() => expect(control('auto-update')).toBeInTheDocument())
    choose(control('auto-update'), 'false')
    await waitFor(() => expect(valueOf(control('auto-update'))).toBe('false'))
    expect(resetButton('auto-update' as SettingId)).toBeNull()
  })

  it('resets the precision of the current format only', () => {
    setLengthUnit('mm')
    setPrecision('exact', 'mm')
    setLengthUnit('m')
    setPrecision('exact', 'm')
    renderPage()
    goTo('units')
    fireEvent.click(resetButton('units-precision')!)
    expect(getPrecision('m')).toBe(3)
    expect(getPrecision('mm')).toBe('exact')
  })

  it('has no reset button inside a block, but for the 3D mouse axes', () => {
    env.desktop = true
    renderPage()
    for (const item of SETTINGS_ITEMS.filter((i) => !isSettingEntry(i) && i.page !== 'plugins' && i.id !== 'spacemouse-axes')) {
      goTo(item.page)
      const found = document.querySelector(`[data-settings-item="${item.id}"]`)
      if (found !== null) expect(card(item.id as 'server').querySelector('[data-settings-reset]'), item.id).toBeNull()
    }
  })
})
