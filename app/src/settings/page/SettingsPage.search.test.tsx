// @vitest-environment jsdom
/**
 * Search (D25): every entry and block part available here, and every listed
 * shortcut command.
 */
import { fireEvent, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { activateLocale } from '../../i18n/activate'
import { resetAllChords } from '../../keymap/keymap'
import { SETTINGS_ITEMS, isSettingEntry, resolveAvailableItems, resolveText } from '../settingsList'
import { all, card, control, goTo, must, navButton, press, renderPage } from './pageKit'

const env = vi.hoisted(() => ({ desktop: false, updater: false }))
vi.mock('../../io/fileHost', async (original) => ({
  ...(await original<typeof import('../../io/fileHost')>()),
  get isTauri() {
    return env.desktop
  },
}))
vi.mock('../../updater/updateIpc', async (original) => ({
  ...(await original<typeof import('../../updater/updateIpc')>()),
  updaterAvailable: () => Promise.resolve(env.updater),
  updateAutoGet: () => Promise.resolve({ supported: env.updater, enabled: true }),
}))
vi.mock('@tauri-apps/api/core', async (original) => ({
  ...(await original<typeof import('@tauri-apps/api/core')>()),
  invoke: async (cmd: string) =>
    cmd === 'get_server_setting' ? { mode: 'cloud', origin: '', uploadKey: '' } : undefined,
}))

beforeEach(() => {
  localStorage.clear()
  resetAllChords()
  Object.assign(env, { desktop: false, updater: false })
})

const box = () => must<HTMLInputElement>('#settings-search')
const search = (text: string) => fireEvent.change(box(), { target: { value: text } })
const found = () => all('[data-settings-result]').map((e) => e.getAttribute('data-settings-result'))
const commands = () => all('[data-settings-result-command]').map((e) => e.getAttribute('data-settings-result-command'))
const result = (id: string) => must(`[data-settings-result="${id}"]`)

describe('what search matches', () => {
  it.each([
    ['label', 'smooth camera', 'view-smooth-camera'],
    ['description, ignoring case', 'ORBITING COASTS', 'view-smooth-camera'],
    ['page name', 'appearance', 'theme'],
    ['option label offered now', 'use system setting', 'theme'],
    ['option label of the current system', 'millimeters', 'units-format'],
    ['block part', 'website', 'about'],
    ['block part', 'sent reports', 'about'],
  ])('matches the %s', (_how, query, id) => {
    renderPage()
    search(query)
    expect(found()).toContain(id)
  })

  it('matches a section name', async () => {
    Object.assign(env, { desktop: true, updater: true })
    renderPage()
    await waitFor(() => {
      search('updates')
      expect(found()).toEqual(expect.arrayContaining(['auto-update', 'update-check']))
    })
  })

  it('finds only what the platform has: upload key on the desktop, not on the web', () => {
    renderPage()
    search('upload key')
    expect(found()).not.toContain('server')
    env.desktop = true
    search('')
    search('upload key')
    expect(found()).toContain('server')
  })

  it('finds every entry by its own label', async () => {
    renderPage()
    for (const item of await resolveAvailableItems('new')) {
      search(resolveText(item.label))
      expect(found(), item.id).toContain(item.id)
    }
  })

  it('matches commands by name, synonym and current shortcut', () => {
    renderPage()
    search('zoom extents')
    expect(commands()).toContain('zoom-extents')
    search('extrude')
    expect(commands()).toContain('tool-pushpull')
    search('ctrl+s')
    expect(commands()).toContain('save')
  })

  it('uses the current language', async () => {
    await activateLocale('de')
    try {
      const theme = SETTINGS_ITEMS.filter(isSettingEntry).find((e) => e.id === 'theme')!
      renderPage()
      search(resolveText(theme.label))
      expect(found()).toContain('theme')
    } finally {
      await activateLocale('en')
    }
  })

  it('shows each result with its path', () => {
    renderPage()
    search('smooth camera')
    expect(result('view-smooth-camera').textContent).toContain('View')
    search('orbit')
    expect(must('[data-settings-result-command="tool-orbit"]').textContent).toContain('Camera')
  })

  it('says when nothing matches', () => {
    renderPage()
    search('zzzz')
    expect(found()).toEqual([])
    expect(commands()).toEqual([])
    expect(must('[data-settings-results]').textContent).toContain('zzzz')
  })
})

describe('choosing a result', () => {
  it('opens the page, flashes the card and focuses its control', async () => {
    renderPage()
    goTo('general')
    search('precision')
    fireEvent.click(result('units-precision'))
    expect(navButton('units')).toHaveAttribute('aria-current', 'page')
    expect(document.querySelector('[data-settings-results]')).toBeNull()
    expect(card('units-precision')).toHaveAttribute('data-settings-flash')
    await waitFor(() => expect(control('units-precision')).toHaveFocus())
  })

  it('opens the sub-page at the command', async () => {
    renderPage()
    search('orbit')
    fireEvent.click(must('[data-settings-result-command="tool-orbit"]'))
    expect(must('[data-settings-breadcrumb] [aria-current="page"]')).toHaveTextContent('Camera')
    const row = must('[data-settings-command="tool-orbit"]')
    await waitFor(() => expect(row.contains(document.activeElement)).toBe(true))
  })

  it('returns to the page being read when the search is cleared', () => {
    renderPage()
    goTo('view')
    search('theme')
    expect(document.querySelector('[data-settings-results]')).not.toBeNull()
    search('')
    expect(document.querySelector('[data-settings-results]')).toBeNull()
    expect(control('view-smooth-camera')).toBeInTheDocument()
  })

  it('moves the box above the content while a search is active in the narrow widths', () => {
    Object.defineProperty(window, 'innerWidth', { configurable: true, writable: true, value: 800 })
    try {
      renderPage()
      search('theme')
      expect(box().closest('nav')).toBeNull()
      expect(box()).toBeVisible()
    } finally {
      Object.defineProperty(window, 'innerWidth', { configurable: true, writable: true, value: 1280 })
    }
  })
})

const atWidth = (px: number) =>
  Object.defineProperty(window, 'innerWidth', { configurable: true, writable: true, value: px })
const choosePart = (id: string, part: string) =>
  fireEvent.click(must(`[data-settings-result="${id}"][data-settings-result-part="${part}"]`))

describe('leaving a search', () => {
  it.each([1280, 800])('a navigation click clears it (%ipx)', (px) => {
    atWidth(px)
    try {
      renderPage()
      search('zoom')
      fireEvent.click(navButton('units')!)
      expect(document.querySelector('[data-settings-results]')).toBeNull()
      expect(box().value).toBe('')
      expect(control('units-precision')).toBeInTheDocument()
    } finally {
      atWidth(1280)
    }
  })

  it.each([800, 600])('keeps the box, with focus, when emptied mid-edit (%ipx)', (px) => {
    atWidth(px)
    try {
      const { onClose } = renderPage()
      press('f', { ctrlKey: true, code: 'KeyF' })
      search('theme')
      search('')
      expect(box().closest('nav')).toBeNull()
      expect(box()).toHaveFocus()
      press('Escape')
      expect(box().closest('nav')).not.toBeNull()
      expect(onClose).not.toHaveBeenCalled()
    } finally {
      atWidth(1280)
    }
  })

  it.each([800, 600])('Esc dismisses an opened, empty box before it closes (%ipx)', (px) => {
    atWidth(px)
    try {
      const { onClose } = renderPage()
      press('f', { ctrlKey: true, code: 'KeyF' })
      expect(box().closest('nav')).toBeNull()
      press('Escape')
      expect(box().closest('nav')).not.toBeNull()
      expect(onClose).not.toHaveBeenCalled()
      press('Escape')
      expect(onClose).toHaveBeenCalledTimes(1)
    } finally {
      atWidth(1280)
    }
  })
})

describe('landing on what was found', () => {
  it('scrolls to a chosen command', async () => {
    const scrolled: Element[] = []
    Element.prototype.scrollIntoView = function (this: Element) {
      scrolled.push(this)
    }
    try {
      renderPage()
      search('flip')
      fireEvent.click(must('[data-settings-result-command="tool-flip"]'))
      await waitFor(() => expect(scrolled).toContain(must('[data-settings-command="tool-flip"]')))
    } finally {
      delete (Element.prototype as { scrollIntoView?: unknown }).scrollIntoView
    }
  })

  it.each([
    ['release notes', 'about', 'release-notes', 'Release notes'],
    ['website', 'about', 'website', 'Website'],
  ])('names the matched part and focuses it: %s', async (query, id, part, name) => {
    renderPage()
    search(query)
    expect(must(`[data-settings-result-part="${part}"]`).textContent).toContain(name)
    choosePart(id, part)
    await waitFor(() => expect(must(`[data-settings-about="${part}"]`)).toHaveFocus())
  })

  it('focuses the upload key, or the server choice while there is no key box', async () => {
    env.desktop = true
    renderPage()
    search('upload key')
    choosePart('server', 'upload-key')
    await waitFor(() => expect(must('#settings-server-mode')).toHaveFocus())
  })

  it('focuses a part of a block whose code is still loading', async () => {
    env.desktop = true
    renderPage()
    search('manage plugins')
    choosePart('plugins', 'manage')
    await waitFor(() => expect(document.activeElement?.textContent).toBe('Manage plugins…'))
  })
})

describe('the title over the results', () => {
  it.each(['precision', 'zzzz'])('reads Search results while “%s” is searched for, then the page again', (query) => {
    renderPage()
    const title = () => must('[data-settings-breadcrumb]')
    search(query)
    expect(title()).toHaveTextContent(/^Search results$/)
    search('')
    expect(title()).toHaveTextContent(/^General$/)
  })
})
