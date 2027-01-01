// @vitest-environment jsdom
/**
 * Keyboard navigation of the page: where the focus starts and goes, the lists
 * the arrow keys move in, the regions, and the keys of dropdowns, radio groups
 * and shortcut rows. Every key is a real keydown on the focused element.
 */
import { act, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { activateLocale } from '../../i18n/activate'
import { isRecordingChord, resetAllChords } from '../../keymap/keymap'
import { SHORTCUT_CATEGORIES } from '../shortcutCategories'
import type { PageId } from '../settingsList'
import { SettingsPage } from './SettingsPage'
import { all, card, control, goTo, must, navButton, pageDialog, press, renderPage } from './pageKit'

const env = vi.hoisted(() => ({ desktop: false, mac: false }))
vi.mock('../../platform', async (original) => ({
  ...(await original<typeof import('../../platform')>()),
  get isMac() {
    return env.mac
  },
}))
vi.mock('../../io/fileHost', async (original) => ({
  ...(await original<typeof import('../../io/fileHost')>()),
  get isTauri() {
    return env.desktop
  },
}))
vi.mock('@tauri-apps/api/core', async (original) => ({
  ...(await original<typeof import('@tauri-apps/api/core')>()),
  invoke: async (cmd: string) =>
    cmd === 'get_server_setting' ? { mode: 'cloud', origin: '', uploadKey: '' } : undefined,
}))

const PAGES: PageId[] = ['general', 'units', 'view', 'editing', 'shortcuts', 'appearance', 'library', 'plugins', 'server', 'advanced', 'about']

const width = (px: number): void => {
  act(() => {
    Object.defineProperty(window, 'innerWidth', { configurable: true, writable: true, value: px })
    window.dispatchEvent(new Event('resize'))
  })
}

beforeEach(() => {
  localStorage.clear()
  resetAllChords()
  env.desktop = false
  env.mac = false
  width(1280)
})
afterEach(async () => {
  await act(async () => {
    await activateLocale('en')
  })
})

const active = () => document.activeElement as HTMLElement
const focus = (el: HTMLElement | null): void => {
  if (el === null) throw new Error('nothing to focus')
  act(() => el.focus())
}
/** Enter or Space on a button, as a browser does it: jsdom does not turn the
 *  key into a click, so the click follows unless the key was taken. */
function activate(key = 'Enter'): void {
  const el = active()
  const event = press(key)
  if (!event.defaultPrevented) fireEvent.click(el)
}

const box = () => must<HTMLInputElement>('#settings-search')
const type = (text: string) => fireEvent.change(box(), { target: { value: text } })
const scroller = () => must('.hws-scroll')
const back = () => must('[data-settings-back]')
const results = () => all('[data-settings-result], [data-settings-result-command]')
const head = (command: string) => must('button[aria-expanded]', must(`[data-settings-command="${command}"]`))
const firstHead = () => must('[data-settings-command] button[aria-expanded]')
const categoryCard = (id: string) => must(`[data-settings-category="${id}"]`)
const currentNav = () => must('[id^="settings-nav-"][aria-current="page"]')
const navItems = () => PAGES.map((id) => navButton(id)!)

function openCategory(id: string): void {
  goTo('shortcuts')
  focus(categoryCard(id))
  activate()
}

describe('focus on the navigation', () => {
  it('14: on open, focus is on the current page’s navigation item', () => {
    renderPage()
    expect(active()).toBe(navButton('general'))
  })

  it.each([1280, 800])('14: and on the page it opens at, at %i px', (px) => {
    width(px)
    const noop = () => {}
    render(
      <SettingsPage
        onClose={noop}
        initialPage="view"
        actions={{ openLibrary: noop, managePlugins: noop, reportBug: noop, sentReports: noop, openHelp: noop }}
      />,
    )
    expect(active()).toBe(navButton('view'))
  })

  it('15: the navigation is one Tab stop: Tab from it reaches the first control of the content', () => {
    renderPage()
    focus(navButton('general'))
    expect(navItems().filter((el) => el.tabIndex === 0)).toEqual([navButton('general')])
    expect(navItems().filter((el) => el.tabIndex === -1)).toHaveLength(PAGES.length - 1)
    press('Tab')
    expect(active()).toBe(control('language'))
    press('Tab', { shiftKey: true })
    expect(active()).toBe(navButton('general'))
    press('Tab', { shiftKey: true })
    expect(active()).toBe(box())
  })

  it('16: Down, Up, Home and End move in the navigation without opening a page and without wrapping', () => {
    renderPage()
    focus(navButton('general'))
    press('ArrowUp')
    expect(active()).toBe(navButton('general'))
    press('ArrowDown')
    expect(active()).toBe(navButton('units'))
    press('ArrowDown')
    expect(active()).toBe(navButton('view'))
    press('ArrowUp')
    expect(active()).toBe(navButton('units'))
    press('End')
    expect(active()).toBe(navButton('about'))
    press('ArrowDown')
    expect(active()).toBe(navButton('about'))
    press('ArrowUp')
    expect(active()).toBe(navButton('advanced'))
    press('ArrowDown')
    expect(active()).toBe(navButton('about'))
    press('Home')
    expect(active()).toBe(navButton('general'))
    expect(currentNav()).toBe(navButton('general'))
  })

  it('17: Enter on a navigation item opens the page and keeps focus on the item', () => {
    renderPage()
    focus(navButton('general'))
    press('ArrowDown')
    activate()
    expect(currentNav()).toBe(navButton('units'))
    expect(active()).toBe(navButton('units'))
  })

  it('18: Right from a navigation item focuses the first control of the content', () => {
    renderPage()
    focus(navButton('general'))
    press('ArrowRight')
    expect(active()).toBe(control('language'))
  })

  it('18: in a right-to-left language it is Left', async () => {
    await act(async () => {
      await activateLocale('ar')
    })
    renderPage()
    focus(navButton('general'))
    press('ArrowRight')
    expect(active()).toBe(navButton('general'))
    press('ArrowLeft')
    expect(active()).toBe(control('language'))
  })
})

describe('Tab and the regions', () => {
  it('19: Tab from the last control wraps to the back button; focus is never on BODY', () => {
    renderPage()
    focus(control('show-welcome'))
    press('Tab')
    expect(active()).toBe(back())
    press('Tab', { shiftKey: true })
    expect(active()).toBe(control('show-welcome'))
    const stops = [back(), box(), navButton('general'), control('language'), control('show-welcome')]
    for (let i = 0; i < stops.length * 2; i++) {
      press('Tab')
      expect(active()).toBe(stops[i % stops.length])
    }
  })

  it('19: Alt+Tab, which WebKit uses, moves the same way', () => {
    renderPage()
    focus(control('show-welcome'))
    press('Tab', { altKey: true })
    expect(active()).toBe(back())
  })

  it('20: F6 and Shift+F6 cycle search, navigation and content', () => {
    renderPage()
    focus(box())
    press('F6')
    expect(active()).toBe(navButton('general'))
    press('F6')
    expect(active()).toBe(control('language'))
    press('F6')
    expect(active()).toBe(box())
    press('F6', { shiftKey: true })
    expect(active()).toBe(control('language'))
    press('F6', { shiftKey: true })
    expect(active()).toBe(navButton('general'))
    press('F6', { shiftKey: true })
    expect(active()).toBe(box())
  })
})

describe('search', () => {
  it('21: Down from the box focuses the first result, and Up from it returns to the box', () => {
    renderPage()
    focus(box())
    type('theme')
    press('ArrowDown')
    expect(active()).toBe(results()[0])
    press('ArrowUp')
    expect(active()).toBe(box())
  })

  it('21: Tab does the same, and Shift+Tab returns', () => {
    renderPage()
    focus(box())
    type('theme')
    press('Tab')
    expect(active()).toBe(results()[0])
    press('Tab', { shiftKey: true })
    expect(active()).toBe(box())
  })

  it('22: Enter in the box opens the first result', () => {
    renderPage()
    focus(box())
    type('precision')
    expect(results()[0]).toHaveAttribute('data-settings-result', 'units-precision')
    press('Enter')
    expect(currentNav()).toBe(navButton('units'))
    expect(active()).toBe(control('units-precision'))
  })

  it('23: choosing "Upload key" while the server is Hew cloud focuses the Server dropdown', async () => {
    env.desktop = true
    renderPage()
    type('upload key')
    await act(async () => {
      fireEvent.click(must('[data-settings-result="server"][data-settings-result-part="upload-key"]'))
    })
    expect(document.getElementById('settings-server-upload-key')).toBeNull()
    expect(active()).toBe(must('#settings-server-mode'))
    expect(card('server')).toHaveAttribute('data-settings-flash')
  })

  it.each([
    ['server', 'server'],
    ['how lengths read', 'units-preview'],
  ])('24: choosing "%s", whose block has no control, focuses its card', (query, id) => {
    renderPage()
    type(query)
    const result = must(`[data-settings-result="${id}"]`)
    focus(result)
    activate()
    expect(document.querySelector('[data-settings-results]')).toBeNull()
    expect(card(id as 'server').contains(active())).toBe(true)
    expect(active()).toHaveAttribute('tabindex', '-1')
  })
})

describe('dropdowns and radio groups', () => {
  const theme = () => control('theme')
  const option = (value: string) => must(`[role="option"][data-value="${value}"]`)

  it.each(['ArrowDown', 'ArrowUp'])('25: %s on a closed dropdown opens it and does not change the value', (key) => {
    renderPage()
    goTo('appearance')
    const before = theme().getAttribute('data-value')!
    focus(theme())
    press(key)
    expect(theme()).toHaveAttribute('aria-expanded', 'true')
    expect(active()).toBe(option(before))
    expect(theme()).toHaveAttribute('data-value', before)
  })

  it('26: a typed letter in an open dropdown moves to the option that starts with it', () => {
    renderPage()
    goTo('appearance')
    const before = theme().getAttribute('data-value')!
    focus(theme())
    fireEvent.click(theme())
    expect(active()).toBe(option('auto'))
    press('d')
    expect(active()).toBe(option('dark'))
    press('l')
    expect(active()).toBe(option('light'))
    press('u')
    expect(active()).toBe(option('auto'))
    expect(theme()).toHaveAttribute('data-value', before)
  })

  it('27: Home and End select the first and last radio choice', () => {
    renderPage()
    goTo('view')
    const radios = () => all('[role="radio"]', control('view-measurements-position'))
    focus(radios().find((r) => r.getAttribute('aria-checked') === 'true')!)
    press('Home')
    expect(active()).toBe(radios()[0])
    expect(radios()[0]).toHaveAttribute('aria-checked', 'true')
    press('End')
    expect(active()).toBe(radios().at(-1))
    expect(radios().at(-1)).toHaveAttribute('aria-checked', 'true')
  })
})

describe('keyboard shortcuts pages', () => {
  it('28: Enter on a category focuses its first command row', () => {
    renderPage()
    openCategory('modify')
    expect(document.querySelector('[data-settings-category]')).toBeNull()
    expect(active()).toBe(firstHead())
  })

  it.each([
    ['Esc', () => press('Escape')],
    ['Alt+Left', () => press('ArrowLeft', { altKey: true })],
    ['the breadcrumb', () => fireEvent.click(must('[data-settings-breadcrumb] button'))],
  ])('29: %s from a category returns focus to that category’s card', (_how, leave) => {
    const { onClose } = renderPage()
    openCategory('modify')
    leave()
    expect(active()).toBe(categoryCard('modify'))
    expect(onClose).not.toHaveBeenCalled()
  })

  it('30: Alt+Left on a top-level page closes Settings', () => {
    const { onClose } = renderPage()
    focus(navButton('general'))
    const event = press('ArrowLeft', { altKey: true })
    expect(onClose).toHaveBeenCalledTimes(1)
    expect(event.defaultPrevented).toBe(true)
  })

  it('30a: on a Mac, Option+Left in the search box is left to the field: Settings stays open and the key is not prevented', () => {
    env.mac = true
    const { onClose } = renderPage()
    focus(box())
    const event = press('ArrowLeft', { altKey: true })
    expect(event.defaultPrevented).toBe(false)
    expect(onClose).not.toHaveBeenCalled()
    expect(active()).toBe(box())
  })

  it('30b: on a Mac, Option+Left in the shortcuts filter is left to the field: Settings does not close', () => {
    env.mac = true
    const { onClose } = renderPage()
    goTo('shortcuts')
    const filter = must<HTMLInputElement>('#settings-shortcut-filter')
    focus(filter)
    const event = press('ArrowLeft', { altKey: true })
    expect(event.defaultPrevented).toBe(false)
    expect(onClose).not.toHaveBeenCalled()
    expect(active()).toBe(filter)
  })

  it('31: Right expands a command row and Left collapses it', () => {
    renderPage()
    openCategory('draw')
    focus(head('tool-line'))
    press('ArrowRight')
    expect(head('tool-line')).toHaveAttribute('aria-expanded', 'true')
    press('ArrowRight')
    expect(head('tool-line')).toHaveAttribute('aria-expanded', 'true')
    press('ArrowLeft')
    expect(head('tool-line')).toHaveAttribute('aria-expanded', 'false')
    press('ArrowLeft')
    expect(head('tool-line')).toHaveAttribute('aria-expanded', 'false')
    expect(active()).toBe(head('tool-line'))
  })

  it('31: in a right-to-left language the two are swapped', async () => {
    await act(async () => {
      await activateLocale('ar')
    })
    renderPage()
    openCategory('draw')
    focus(head('tool-line'))
    press('ArrowLeft')
    expect(head('tool-line')).toHaveAttribute('aria-expanded', 'true')
    press('ArrowRight')
    expect(head('tool-line')).toHaveAttribute('aria-expanded', 'false')
  })

  it('32: Down from the filter focuses the first matching row, and Up from it returns', () => {
    renderPage()
    goTo('shortcuts')
    const filter = must<HTMLInputElement>('#settings-shortcut-filter')
    focus(filter)
    fireEvent.change(filter, { target: { value: 'line' } })
    press('ArrowDown')
    expect(active()).toBe(firstHead())
    press('ArrowUp')
    expect(active()).toBe(filter)
  })

  it.each([
    ['Down', 'ArrowDown', {}],
    ['Tab', 'Tab', {}],
    ['F6', 'F6', { code: 'F6' }],
    ['Alt+Left', 'ArrowLeft', { altKey: true, code: 'ArrowLeft' }],
  ])('33: while a shortcut is being recorded, %s is recorded or ignored and moves nothing', (_name, key, init) => {
    const { onClose } = renderPage()
    openCategory('draw')
    fireEvent.click(head('tool-line'))
    const row = must('[data-settings-command="tool-line"]')
    fireEvent.click(must('[data-settings-add]', row))
    expect(isRecordingChord()).toBe(true)
    expect(row.contains(active())).toBe(true)
    press(key, init)
    expect(onClose).not.toHaveBeenCalled()
    expect(row.isConnected).toBe(true)
    expect(row.contains(active())).toBe(true)
  })
})

describe('the content scroller', () => {
  /** jsdom has no layout: a scroller of 500 px over 2000 px of content. */
  function sized(el: HTMLElement): () => number {
    let top = 0
    const set = (next: number) => {
      top = Math.max(0, Math.min(1500, next))
    }
    const by = (a?: ScrollToOptions | number, b?: number) => set(top + (typeof a === 'object' ? (a.top ?? 0) : (b ?? 0)))
    const to = (a?: ScrollToOptions | number, b?: number) => set(typeof a === 'object' ? (a.top ?? top) : (b ?? top))
    Object.defineProperties(el, {
      clientHeight: { configurable: true, get: () => 500 },
      offsetHeight: { configurable: true, get: () => 500 },
      scrollHeight: { configurable: true, get: () => 2000 },
      scrollTop: { configurable: true, get: () => top, set },
      scrollBy: { configurable: true, value: by },
      scrollTo: { configurable: true, value: to },
    })
    el.getBoundingClientRect = () => new DOMRect(0, 0, 800, 500)
    return () => top
  }

  it('34: PageDown from a navigation item scrolls the content scroller', () => {
    renderPage()
    goTo('view')
    focus(navButton('view'))
    const top = sized(scroller())
    press('PageDown')
    expect(top()).toBe(450)
    press('PageUp')
    expect(top()).toBe(0)
    // A text field uses the key itself.
    focus(box())
    expect(press('PageDown').defaultPrevented).toBe(false)
    expect(top()).toBe(0)
  })

  it('35: the content scroller is focusable and named by the page title', () => {
    renderPage()
    goTo('units')
    const region = screen.getByRole('region', { name: 'Units' })
    expect(region).toBe(scroller())
    expect(region).toHaveAttribute('tabindex', '-1')
    focus(region)
    expect(active()).toBe(region)
  })
})

describe('at hamburger width', () => {
  const openOverlay = () => fireEvent.click(must('[data-settings-menu]'))

  it('36: focus starts on the scroller; choosing a page from the overlay closes it and focuses the scroller', () => {
    width(600)
    renderPage()
    expect(active()).toBe(scroller())
    openOverlay()
    expect(active()).toBe(navButton('general'))
    focus(navButton('units'))
    activate()
    expect(pageDialog()).not.toHaveAttribute('data-settings-nav-open')
    expect(currentNav()).toBe(navButton('units'))
    expect(active()).toBe(scroller())
  })

  it('37: with the overlay open, Tab from its last item wraps to its first', () => {
    width(600)
    renderPage()
    openOverlay()
    focus(navButton('general'))
    press('End')
    expect(active()).toBe(navButton('about'))
    press('Tab')
    expect(active()).toBe(back())
    press('Tab', { shiftKey: true })
    expect(active()).toBe(navButton('about'))
    for (let i = 0; i < 8; i++) {
      press('Tab')
      expect(must('.hws-nav').contains(active())).toBe(true)
    }
  })
})

describe('38: after a page or sub-page change by key, focus is on something inside the page', () => {
  const inside = () => {
    expect(active()).not.toBe(document.body)
    expect(active()).not.toBe(pageDialog())
    expect(pageDialog().contains(active())).toBe(true)
  }

  it.each(PAGES.map((id, at) => [id, at] as const))('the %s page', (id, at) => {
    renderPage()
    // From wherever the focus starts, by the keys alone.
    press('Home')
    for (let i = 0; i < at; i++) press('ArrowDown')
    activate()
    expect(currentNav()).toBe(navButton(id))
    inside()
  })

  it.each(SHORTCUT_CATEGORIES.map((c) => c.id))('the %s category, and back', (id) => {
    renderPage()
    openCategory(id)
    expect(document.querySelector('[data-settings-category]')).toBeNull()
    inside()
    press('Escape')
    expect(categoryCard(id)).toBeInTheDocument()
    inside()
  })
})
