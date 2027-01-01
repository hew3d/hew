// @vitest-environment jsdom
/**
 * Where the focus goes around the page: an Esc that dismisses the search box
 * above the content (800 and 600 px), a flyout's Esc with a dialog open above
 * the page, and the page's own focus when it mounts over an open dialog.
 */
import { act, fireEvent, render } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { useRef, useState } from 'react'
import { Flyout } from './primitives'
import { must, navButton, pageDialog, press, renderPage } from './pageKit'

const width = (px: number): void => {
  act(() => {
    Object.defineProperty(window, 'innerWidth', { configurable: true, writable: true, value: px })
    window.dispatchEvent(new Event('resize'))
  })
}

const box = () => must<HTMLInputElement>('#settings-search')

beforeEach(() => {
  localStorage.clear()
  width(1280)
})

afterEach(() => {
  document.querySelectorAll('[data-test-app-dialog]').forEach((el) => el.remove())
})

/** An application dialog, as an app window puts one above the page. */
function appDialog(): HTMLButtonElement {
  const dialog = document.createElement('div')
  dialog.setAttribute('role', 'dialog')
  dialog.setAttribute('aria-modal', 'true')
  dialog.setAttribute('aria-label', 'App dialog')
  dialog.setAttribute('data-test-app-dialog', '')
  const button = document.createElement('button')
  button.textContent = 'Inside the app dialog'
  dialog.append(button)
  document.body.append(dialog)
  return button
}

describe('Esc that dismisses the search box above the content', () => {
  it('lands the focus on the icon-strip search button at 800 px', () => {
    renderPage()
    width(800)
    fireEvent.click(must('[data-settings-search-start]'))
    fireEvent.change(box(), { target: { value: 'theme' } })
    expect(document.activeElement).toBe(box())
    press('Escape', {}, box())
    expect(must('[data-settings-search-start]')).toBe(document.activeElement)
  })

  it('lands the focus on the page root at 600 px, where there is no search button', () => {
    renderPage()
    width(600)
    fireEvent.change(box(), { target: { value: 'theme' } })
    box().focus()
    expect(document.activeElement).toBe(box())
    press('Escape', {}, box())
    expect(box().value).toBe('')
    expect(pageDialog()).toBe(document.activeElement)
  })
})

describe('a width step with the focus on something the new width hides', () => {
  it('moves a navigation item’s focus to the content at 500 px', () => {
    renderPage()
    act(() => navButton('general')!.focus())
    width(500)
    expect(document.activeElement).toBe(must('.hws-scroll'))
  })

  it.each([800, 500])('keeps the focus in the empty search box at %i px', (px) => {
    renderPage()
    act(() => box().focus())
    width(px)
    expect(box().closest('.hws-searchtop')).not.toBeNull()
    expect(box()).toBe(document.activeElement)
  })

  it.each([
    [1280, 800],
    [1280, 500],
    [800, 1280],
    [500, 1280],
  ])('keeps the focus in the search box while typing, from %i to %i px', (from, to) => {
    width(from)
    renderPage()
    if (from === 800) fireEvent.click(must('[data-settings-search-start]'))
    act(() => box().focus())
    fireEvent.change(box(), { target: { value: 'the' } })
    width(to)
    expect(box().value).toBe('the')
    expect(box()).toBe(document.activeElement)
  })

  it('does not bring the box above the content when the focus was elsewhere', () => {
    renderPage()
    width(800)
    expect(document.querySelector('.hws-searchtop')).toBeNull()
  })
})

describe('a flyout beside a dialog above the page', () => {
  function Host({ onClose }: { onClose: () => void }) {
    const anchor = useRef<HTMLButtonElement>(null)
    const [open, setOpen] = useState(true)
    return (
      <>
        <button ref={anchor} type="button">
          Anchor
        </button>
        <Flyout
          anchor={anchor}
          open={open}
          label="Flyout"
          onClose={() => {
            onClose()
            setOpen(false)
          }}
        >
          <button type="button">In the flyout</button>
        </Flyout>
      </>
    )
  }

  it('stands down for Esc in a dialog above the page, which gets the key', () => {
    const onClose = vi.fn()
    render(<Host onClose={onClose} />)
    const button = appDialog()
    const heard = vi.fn()
    button.parentElement!.addEventListener('keydown', heard)
    button.focus()
    press('Escape', {}, button)
    expect(onClose).not.toHaveBeenCalled()
    expect(heard).toHaveBeenCalledTimes(1)
    expect(document.activeElement).toBe(button)
  })

  it('still closes after the focus is tabbed out to the body', () => {
    const onClose = vi.fn()
    render(<Host onClose={onClose} />)
    appDialog()
    ;(document.activeElement as HTMLElement | null)?.blur()
    press('Escape', {}, document.body)
    expect(onClose).toHaveBeenCalledTimes(1)
  })
})

describe('mounting Settings over an open dialog', () => {
  it('keeps the focus an app dialog already has', () => {
    const button = appDialog()
    button.focus()
    renderPage()
    expect(document.activeElement).toBe(button)
  })
})
