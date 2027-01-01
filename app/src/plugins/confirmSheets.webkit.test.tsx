// @vitest-environment jsdom
/**
 * WebKitGTK's focus ring, as measured in WebKitGTK 2.52.6 (DIAG2 section 3):
 * `element.focus()` keeps the ring state of the focus before it, so after a
 * mouse click a plain focus() shows no ring. A Tab that the page moves itself
 * must ask for the ring with `focusVisible: true`.
 */
import { act, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { TurnOnSheet } from './confirmSheets'

describe('WebKitGTK: the ring on a Tab move inside a confirmation', () => {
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

  it('Tab inside the turn-on sheet shows the ring on the button it moves to', () => {
    render(
      <TurnOnSheet id="com.example.x" name="Example" lines={[]} showsWindows={false} onAccept={() => {}} onCancel={() => {}} />,
    )
    const cancel = screen.getByRole('button', { name: 'Cancel' })
    const turnOn = screen.getByRole('button', { name: 'Turn On' })
    // A mouse click on the sheet's Cancel: focus without a ring.
    showing = false
    act(() => {
      cancel.focus()
    })
    expect(ringed.get(cancel)).toBe(false)
    fireEvent.keyDown(cancel, { key: 'Tab' })
    expect(document.activeElement).toBe(turnOn)
    expect(ringed.get(turnOn)).toBe(true)
  })
})
