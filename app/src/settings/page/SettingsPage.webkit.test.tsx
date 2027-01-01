// @vitest-environment jsdom
/**
 * The page under WebKitGTK's behavior, as measured in WebKitGTK 2.52.6 with
 * XTEST input:
 *
 * - Shift+Tab arrives as `key: 'Unidentified'` (`code: 'Tab'`, keyCode 9):
 *   X sends ISO_Left_Tab for it.
 * - `element.focus()` keeps the ring state of the focus before it, whatever
 *   key is being handled. After a mouse click there is no ring until
 *   `focus({ focusVisible: true })`.
 * - Removing the focused element leaves the focus on the body, with no
 *   focusout event.
 */
import { act, fireEvent, render, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { UnsavedChangesDialog } from '../../panels/UnsavedChangesDialog'
import { resetAllChords } from '../../keymap/keymap'
import { all, control, goTo, must, navButton, pageDialog, press, renderPage } from './pageKit'

const active = () => document.activeElement as HTMLElement
const focus = (el: HTMLElement): void => act(() => el.focus())
const shiftTab = () => press('Unidentified', { code: 'Tab', keyCode: 9, shiftKey: true })
const box = () => must<HTMLInputElement>('#settings-search')
const back = () => must('[data-settings-back]')
const firstResult = () => must('[data-settings-result], [data-settings-result-command]')

beforeEach(() => {
  localStorage.clear()
  resetAllChords()
  Object.defineProperty(window, 'innerWidth', { configurable: true, writable: true, value: 1280 })
})

describe('WebKitGTK: Shift+Tab, which arrives with no key name', () => {
  it('goes back from a control of the content to the navigation, then the search box', () => {
    renderPage()
    focus(control('language'))
    expect(shiftTab().defaultPrevented).toBe(true)
    expect(active()).toBe(navButton('general'))
    shiftTab()
    expect(active()).toBe(box())
  })

  it('wraps from the back button and stays in the page', () => {
    renderPage()
    focus(back())
    expect(shiftTab().defaultPrevented).toBe(true)
    expect(active()).not.toBe(back())
    expect(pageDialog().contains(active())).toBe(true)
  })

  it('goes from the first search result to the box', () => {
    renderPage()
    focus(box())
    fireEvent.change(box(), { target: { value: 'precision' } })
    focus(firstResult())
    shiftTab()
    expect(active()).toBe(box())
  })

  it('stays inside the navigation overlay', () => {
    Object.defineProperty(window, 'innerWidth', { configurable: true, writable: true, value: 600 })
    renderPage()
    fireEvent.click(must('[data-settings-menu]'))
    const nav = must('.hws-nav')
    for (let i = 0; i < 16; i++) {
      expect(shiftTab().defaultPrevented).toBe(true)
      expect(nav.contains(active())).toBe(true)
    }
  })

  it('closes an open dropdown and moves back, as with a named Tab', () => {
    renderPage()
    focus(control('language'))
    press('ArrowDown')
    expect(all('[role="listbox"]')).toHaveLength(1)
    shiftTab()
    expect(all('[role="listbox"]')).toHaveLength(0)
    expect(active()).toBe(navButton('general'))
  })
})

describe('WebKitGTK: the ring on a focus moved by key after a mouse click', () => {
  const original = HTMLElement.prototype.focus
  /** WebKit's state: whether the focus in place shows its ring. */
  let showing = true
  const ringed = new WeakMap<Element, boolean>()

  beforeEach(() => {
    showing = true // Settings opened with Ctrl+,
    vi.spyOn(HTMLElement.prototype, 'focus').mockImplementation(function (
      this: HTMLElement,
      options?: FocusOptions & { focusVisible?: boolean },
    ) {
      showing = options?.focusVisible ?? showing
      ringed.set(this, showing)
      original.call(this, options)
    })
  })
  afterEach(() => vi.restoreAllMocks())

  /** A mouse click: WebKitGTK focuses the button, without a ring. */
  function click(el: HTMLElement): void {
    showing = false
    fireEvent.mouseDown(el)
    act(() => {
      ringed.set(el, false)
      original.call(el)
    })
    fireEvent.mouseUp(el)
    fireEvent.click(el)
  }

  it.each(['Tab', 'F6', 'ArrowDown'])('%s shows the ring', (key) => {
    renderPage()
    click(navButton('general')!)
    const before = active()
    press(key)
    expect(active()).not.toBe(before)
    expect(ringed.get(active())).toBe(true)
  })

  it('Esc back to a category card shows the ring', () => {
    renderPage()
    click(navButton('shortcuts')!)
    click(must('[data-settings-category="draw"]'))
    press('Escape')
    expect(active()).toBe(must('[data-settings-category="draw"]'))
    expect(ringed.get(active())).toBe(true)
  })

  // Holds today; it keeps a fix from ringing what a click focuses.
  it('a click that moves the focus on shows none', () => {
    renderPage()
    goTo('shortcuts')
    click(must('[data-settings-category="draw"]'))
    expect(active()).toBe(must('.hws-cmdhead'))
    expect(ringed.get(active())).toBe(false)
  })
})

describe('the focus after a dialog over the page closes', () => {
  /** The window's Save prompt, as App mounts it beside the page. */
  function openPrompt(): void {
    const noop = () => {}
    const view = render(
      <UnsavedChangesDialog
        scene={null}
        reasons={new Set(['Scenes changed'])}
        onSave={async () => false}
        onDontSave={noop}
        onCancel={() => view.unmount()}
      />,
    )
  }

  const inPage = () => {
    expect(pageDialog().contains(active())).toBe(true)
    expect(active()).not.toBe(pageDialog())
  }

  it('Esc on the prompt puts the focus back in the page', async () => {
    renderPage()
    focus(navButton('shortcuts')!)
    openPrompt()
    expect(pageDialog().contains(active())).toBe(false)
    press('Escape')
    await waitFor(inPage)
  })

  it('Cancel on the prompt, after the title bar’s Close took the focus, does too', async () => {
    renderPage()
    focus(navButton('general')!)
    const close = document.body.appendChild(document.createElement('button'))
    focus(close)
    openPrompt()
    const cancel = all('[role="dialog"] button').find((el) => el.textContent === 'Cancel')!
    focus(cancel)
    fireEvent.click(cancel)
    try {
      await waitFor(inPage)
    } finally {
      close.remove()
    }
  })

  // The scroller counts as "in the page", but it draws no ring, General has
  // nothing to scroll, and Tab from it starts the content over: to a person
  // the focus is lost. It goes back to where it was in the page.
  it.each([
    ['the title bar’s Close', true],
    ['the keyboard', false],
  ])('a window close by %s, then Cancel, returns to the control that had the focus', async (_, byButton) => {
    renderPage()
    focus(navButton('general')!)
    const close = document.body.appendChild(document.createElement('button'))
    if (byButton) focus(close)
    openPrompt()
    const cancel = all('[role="dialog"] button').find((el) => el.textContent === 'Cancel')!
    focus(cancel)
    fireEvent.click(cancel)
    try {
      await waitFor(() => expect(active()).toBe(navButton('general')))
      press('ArrowDown')
      expect(active()).toBe(navButton('units'))
    } finally {
      close.remove()
    }
  })
})

describe('the ring after a dialog over the page closes', () => {
  const original = HTMLElement.prototype.focus
  /** WebKit's state: whether the focus in place shows its ring. */
  let showing = true
  const ringed = new WeakMap<Element, boolean>()

  beforeEach(() => {
    showing = true
    vi.spyOn(HTMLElement.prototype, 'focus').mockImplementation(function (
      this: HTMLElement,
      options?: FocusOptions & { focusVisible?: boolean },
    ) {
      showing = options?.focusVisible ?? showing
      ringed.set(this, showing)
      original.call(this, options)
    })
  })
  afterEach(() => vi.restoreAllMocks())

  /** A mouse click: WebKitGTK focuses the button, without a ring. */
  function click(el: HTMLElement): void {
    showing = false
    fireEvent.mouseDown(el)
    act(() => {
      ringed.set(el, false)
      original.call(el)
    })
    fireEvent.mouseUp(el)
    fireEvent.click(el)
  }

  function openPrompt(): void {
    const noop = () => {}
    const view = render(
      <UnsavedChangesDialog
        scene={null}
        reasons={new Set(['Scenes changed'])}
        onSave={async () => false}
        onDontSave={noop}
        onCancel={() => view.unmount()}
      />,
    )
  }

  it('Cancel by a mouse click returns the focus to the page with no ring', async () => {
    renderPage()
    click(navButton('shortcuts')!)
    openPrompt()
    const cancel = all('[role="dialog"] button').find((el) => el.textContent === 'Cancel')!
    click(cancel)
    await waitFor(() => expect(active()).toBe(navButton('shortcuts')))
    expect(ringed.get(active())).toBe(false)
  })

  it('Esc on the prompt returns the focus to the page with a ring', async () => {
    renderPage()
    click(navButton('shortcuts')!)
    openPrompt()
    press('Escape')
    await waitFor(() => expect(active()).toBe(navButton('shortcuts')))
    expect(ringed.get(active())).toBe(true)
  })
})
