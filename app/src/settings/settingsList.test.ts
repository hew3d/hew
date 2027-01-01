// @vitest-environment jsdom
// The one list of settings (settingsList.ts): its rows, the defaults it
// declares against what the stores answer, and availability (D5).

import { act, renderHook, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'

const env = vi.hoisted(() => ({ desktop: false, updater: false, supported: false, autoFails: false }))

vi.mock('../io/fileHost', async (original) => ({
  ...(await original<typeof import('../io/fileHost')>()),
  get isTauri() {
    return env.desktop
  },
}))

vi.mock('../updater/updateIpc', async (original) => ({
  ...(await original<typeof import('../updater/updateIpc')>()),
  updaterAvailable: () => Promise.resolve(env.updater),
  updateAutoGet: () =>
    env.autoFails
      ? Promise.reject(new Error('refused'))
      : Promise.resolve({ supported: env.supported, enabled: true }),
}))

import { previewBuild } from '../preview'
import {
  PAGES,
  SETTINGS_ITEMS,
  isSettingEntry,
  pagesWithItems,
  resolveAvailableItems,
  resolveText,
  sectionsOfPage,
  settingDomId,
  useAvailableItems,
  type SettingsItem,
} from './settingsList'

beforeEach(() => {
  localStorage.clear()
  Object.assign(env, { desktop: false, updater: false, supported: false, autoFails: false })
})

/** id, page, section, kind or control, and whether the new layout alone shows it. */
const TABLE: [string, string, string | undefined, string, 'both' | 'new'][] = [
  ['language', 'general', undefined, 'dropdown', 'both'],
  ['show-welcome', 'general', undefined, 'switch', 'both'],
  ['auto-update', 'general', 'updates', 'switch', 'both'],
  ['update-check', 'general', 'updates', 'block', 'new'],
  ['units-preview', 'units', undefined, 'block', 'both'],
  ['units-system', 'units', undefined, 'dropdown', 'both'],
  ['units-format', 'units', undefined, 'dropdown', 'both'],
  ['units-decimal-mark', 'units', undefined, 'dropdown', 'both'],
  ['units-precision', 'units', undefined, 'dropdown', 'both'],
  ['view-zoom-speed', 'view', undefined, 'slider', 'both'],
  ['view-smooth-camera', 'view', undefined, 'switch', 'both'],
  ['view-animate-views', 'view', undefined, 'switch', 'both'],
  ['view-right-button-pan', 'view', undefined, 'switch', 'both'],
  ['view-trackpad-navigation', 'view', undefined, 'switch', 'both'],
  ['view-tool-hints', 'view', undefined, 'switch', 'both'],
  ['view-tool-pointer', 'view', undefined, 'switch', 'both'],
  ['view-measurements-position', 'view', undefined, 'radio', 'both'],
  ['editing-copies-linked', 'editing', undefined, 'switch', 'both'],
  ['editing-linked-notices', 'editing', undefined, 'switch', 'both'],
  ['shortcuts', 'shortcuts', undefined, 'block', 'both'],
  ['spacemouse-missing', 'spacemouse', undefined, 'block', 'both'],
  ['spacemouse-lock-horizon', 'spacemouse', undefined, 'switch', 'both'],
  ['spacemouse-show-pivot', 'spacemouse', undefined, 'switch', 'both'],
  ['spacemouse-show-crosshair', 'spacemouse', undefined, 'switch', 'both'],
  ['spacemouse-axes', 'spacemouse', undefined, 'block', 'both'],
  ['spacemouse-buttons', 'spacemouse', undefined, 'block', 'both'],
  ['theme', 'appearance', undefined, 'dropdown', 'both'],
  ['library-folder', 'library', undefined, 'block', 'both'],
  ['library-check-updates', 'library', undefined, 'switch', 'both'],
  ['library-check-sources', 'library', undefined, 'switch', 'both'],
  ['library-sources', 'library', undefined, 'block', 'both'],
  ['plugins', 'plugins', undefined, 'block', 'both'],
  ['server', 'server', undefined, 'block', 'both'],
  ['debug-mode', 'advanced', undefined, 'switch', 'both'],
  ['diagnostic-log', 'advanced', undefined, 'block', 'both'],
  ['preview-features', 'advanced', 'preview-features', 'block', 'both'],
  ['about', 'about', undefined, 'block', 'new'],
]

/** The entries with a fixed default, so with a reset button (D24). */
const WITH_DEFAULT = [
  'language',
  'show-welcome',
  'units-decimal-mark',
  'units-precision',
  'view-zoom-speed',
  'view-smooth-camera',
  'view-animate-views',
  'view-right-button-pan',
  'view-trackpad-navigation',
  'view-tool-hints',
  'view-tool-pointer',
  'view-measurements-position',
  'editing-copies-linked',
  'editing-linked-notices',
  'spacemouse-lock-horizon',
  'spacemouse-show-pivot',
  'spacemouse-show-crosshair',
  'theme',
  'library-check-updates',
  'library-check-sources',
  'debug-mode',
]

describe('the settings list', () => {
  it('has the pages in order', () => {
    expect(PAGES.map((p) => p.id)).toEqual([
      'general', 'units', 'view', 'editing', 'shortcuts', 'spacemouse', 'appearance',
      'library', 'plugins', 'server', 'advanced', 'about',
    ])
    expect(PAGES.filter((p) => !p.layouts.includes('mac')).map((p) => p.id)).toEqual(['about'])
  })

  it('has every row of the design table, in page order', () => {
    const rows = SETTINGS_ITEMS.map((i) => [
      i.id,
      i.page,
      i.section,
      isSettingEntry(i) ? i.control : 'block',
      i.layouts.includes('mac') ? 'both' : 'new',
    ])
    expect(rows).toEqual(TABLE)
    for (const item of SETTINGS_ITEMS) expect(item.layouts).toContain('new')
  })

  it('has unique ids, and a page and a label on every entry', () => {
    const ids = SETTINGS_ITEMS.map((i) => i.id)
    expect(new Set(ids).size).toBe(ids.length)
    const pages = new Set(PAGES.map((p) => p.id))
    for (const item of SETTINGS_ITEMS) {
      expect(pages.has(item.page), item.id).toBe(true)
      expect(resolveText(item.label), item.id).not.toBe('')
    }
  })

  it('orders items on a page by their order, sections together', () => {
    for (const page of PAGES) {
      const orders = SETTINGS_ITEMS.filter((i) => i.page === page.id).map((i) => i.order)
      expect(orders, page.id).toEqual([...orders].sort((a, b) => a - b))
      expect(new Set(orders).size, page.id).toBe(orders.length)
    }
    const general = sectionsOfPage(SETTINGS_ITEMS, 'general')
    expect(general.map((g) => [g.section?.id, g.items.map((i) => i.id)])).toEqual([
      [undefined, ['language', 'show-welcome']],
      ['updates', ['auto-update', 'update-check']],
    ])
  })

  it('names the DOM id of a control after its entry', () => {
    expect(settingDomId('view-zoom-speed')).toBe('settings-view-zoom-speed')
    expect(settingDomId('units-precision')).toBe('settings-units-precision')
    expect(settingDomId('language')).toBe('settings-language')
  })

  it('gives rich descriptions to search without their markup', () => {
    const debug = SETTINGS_ITEMS.find((i) => i.id === 'debug-mode')!
    const text = resolveText(debug.description!)
    expect(text).toContain('torture mode')
    expect(text).not.toMatch(/<\/?\d+>/)
  })
})

describe('defaults', () => {
  it('declares a default on exactly the settings that have a fixed one', () => {
    const declared = SETTINGS_ITEMS.filter(isSettingEntry).filter((e) => e.defaultValue !== undefined)
    expect(declared.map((e) => e.id)).toEqual(SETTINGS_ITEMS.map((i) => i.id).filter((id) => WITH_DEFAULT.includes(id)))
  })

  it('declares what each store answers when nothing is stored', () => {
    for (const entry of SETTINGS_ITEMS.filter(isSettingEntry)) {
      if (entry.defaultValue === undefined) continue
      const binding = entry.binding
      if (binding.read === undefined) throw new Error(`${entry.id}: no plain read`)
      expect(binding.read(), entry.id).toEqual(entry.defaultValue())
    }
  })

  it('writes a value the binding reads back, and tells subscribers', () => {
    for (const entry of SETTINGS_ITEMS.filter(isSettingEntry)) {
      const { read, write, subscribe } = entry.binding
      if (entry.defaultValue === undefined || read === undefined) continue
      const initial = entry.defaultValue()
      const offered = entry.options().map((o) => o.value)
      const other = typeof initial === 'boolean' ? !initial : offered.find((v) => v !== initial)!
      let heard = 0
      const stop = subscribe!(() => heard++)
      write!(other)
      expect(read(), entry.id).toEqual(other)
      expect(heard, entry.id).toBeGreaterThan(0)
      write!(initial)
      expect(read(), entry.id).toEqual(initial)
      stop()
    }
  })

  it('resets precision for the current format only', () => {
    const entry = (id: string) => SETTINGS_ITEMS.filter(isSettingEntry).find((e) => e.id === id)!
    const format = entry('units-format').binding
    const precision = entry('units-precision')
    format.write!('mm')
    precision.binding.write!('exact')
    format.write!('arch')
    expect(precision.binding.read!()).toBe(precision.defaultValue!())
    format.write!('mm')
    expect(precision.binding.read!()).toBe('exact')
    precision.binding.write!(precision.defaultValue!())
    format.write!('m')
  })

  it('offers the formats of the current system, and switching system takes its first choice', () => {
    const entry = (id: string) => SETTINGS_ITEMS.filter(isSettingEntry).find((e) => e.id === id)!
    entry('units-system').binding.write!('imperial')
    expect(entry('units-format').binding.read!()).toBe('arch')
    expect(entry('units-format').options().map((o) => o.value)).toEqual(['arch', 'frac_in', 'dec_in'])
    entry('units-system').binding.write!('metric')
    expect(entry('units-format').options().map((o) => o.value)).toEqual(['m', 'cm', 'mm'])
  })
})

describe('availability', () => {
  const ids = (items: readonly SettingsItem[]) => items.map((i) => i.id)

  it('hides both update rows on the web', async () => {
    env.updater = false
    const items = ids(await resolveAvailableItems('new'))
    expect(items).not.toContain('auto-update')
    expect(items).not.toContain('update-check')
  })

  it.each([
    ['no updater', { updater: false, supported: true }, false, false],
    ['a copy that cannot install itself', { updater: true, supported: false }, false, true],
    ['a copy that can', { updater: true, supported: true }, true, true],
    ['a refused auto-update command', { updater: true, supported: true, autoFails: true }, false, true],
  ])('desktop with %s', async (_name, state, auto, check) => {
    Object.assign(env, { desktop: true }, state)
    const items = ids(await resolveAvailableItems('new'))
    expect(items.includes('auto-update')).toBe(auto)
    expect(items.includes('update-check')).toBe(check)
  })

  it('leaves new-only items out of the Mac layout', async () => {
    Object.assign(env, { desktop: true, updater: true, supported: true })
    const items = ids(await resolveAvailableItems('mac'))
    expect(items).toContain('auto-update')
    for (const id of ['update-check', 'about']) expect(items).not.toContain(id)
    for (const id of ['units-preview', 'library-sources']) expect(items).toContain(id)
  })

  it('shows preview features in preview builds only, and Plugins in every build', async () => {
    const items = await resolveAvailableItems('new')
    expect(ids(items).includes('preview-features')).toBe(previewBuild)
    expect(ids(items)).toContain('plugins')
    // The 3D Mouse page is the desktop shell's alone.
    expect(pagesWithItems(items, 'new').map((p) => p.id)).toEqual(PAGES.map((p) => p.id).filter((id) => id !== 'spacemouse'))
  })

  it('shows the 3D Mouse page only where the desktop shell reads the device', async () => {
    const shown = async () => pagesWithItems(await resolveAvailableItems('new'), 'new').some((p) => p.id === 'spacemouse')
    expect(await shown()).toBe(false)
    env.desktop = true
    expect(await shown()).toBe(true)
  })

  it('finds the server parts a person can see: the note only on the web', () => {
    const server = SETTINGS_ITEMS.find((i) => i.id === 'server')!
    if (isSettingEntry(server)) throw new Error('server is a block')
    expect(server.parts().map((p) => p.id)).toEqual(['server'])
    env.desktop = true
    expect(server.parts().map((p) => p.id)).toEqual(['server', 'address', 'upload-key', 'test-connection'])
  })
})

describe('the hooks a layout draws with', () => {
  it('lists what is known at once, and adds an asynchronous answer when it arrives', async () => {
    Object.assign(env, { desktop: true, updater: true, supported: true })
    const { result, unmount } = renderHook(() => useAvailableItems('new'))
    expect(result.current.map((i) => i.id)).toContain('language')
    await waitFor(() => expect(result.current.map((i) => i.id)).toContain('auto-update'))
    // In list order, wherever the late answer lands.
    const ids = result.current.map((i) => i.id)
    expect(ids.slice(0, 4)).toEqual(['language', 'show-welcome', 'auto-update', 'update-check'])
    unmount()
  })

  it('redraws a row on a change made elsewhere', () => {
    const entry = SETTINGS_ITEMS.filter(isSettingEntry).find((e) => e.id === 'view-smooth-camera')!
    const { result, unmount } = renderHook(() => entry.binding.useValue())
    expect(result.current.value).toBe(false)
    act(() => entry.binding.write!(true))
    expect(result.current.value).toBe(true)
    act(() => result.current.write(false))
    expect(result.current.value).toBe(false)
    unmount()
  })
})
