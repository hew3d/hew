// @vitest-environment jsdom
/**
 * The boot script's focus gate in a plugin window's frame (CB-RULINGS R50,
 * item 1): while the host says the window is not open to input, the page's
 * own focus, select and dialog calls do nothing; the wrappers are locked in
 * place before any page code runs. It locks this file's DOM prototypes, so
 * it runs alone in its own environment.
 */

import { describe, expect, it } from 'vitest'
import { gateFocus, GATED } from '../../../sdk/plugin/src/focusGate'

// jsdom has no `show` or `showModal` on a dialog: stand-ins, which the gate
// then wraps like the engine's own.
for (const [name, modal] of [['show', false], ['showModal', true]] as const) {
  Object.defineProperty(HTMLDialogElement.prototype, name, {
    configurable: true,
    writable: true,
    value: function (this: HTMLDialogElement) {
      this.setAttribute('open', '')
      if (modal) this.dataset.modal = '1'
    },
  })
}

/** The frame's window, as far as the gate reads it: jsdom's own global
 *  neither takes a lock on `focus` nor names itself as an event's target. */
let windowFocused = 0
const frameWindow = Object.assign(new EventTarget(), {
  Object,
  Reflect,
  Event,
  EventTarget,
  HTMLElement,
  SVGElement,
  HTMLInputElement,
  HTMLTextAreaElement,
  HTMLDialogElement,
  focus(): void {
    windowFocused++
  },
})
const gate = gateFocus(frameWindow as unknown as Window & typeof globalThis)

const field = document.createElement('input')
const area = document.createElement('textarea')
const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg')
svg.setAttribute('tabindex', '0')
const dialog = document.createElement('dialog')
document.body.append(field, area, svg, dialog)
field.value = 'abcdef'
area.value = 'abcdef'

describe('the focus gate of a plugin window’s frame (R50)', () => {
  it('locks every wrapper as a non-configurable accessor that never gives the engine’s own function', () => {
    expect(gate.failed).toEqual([])
    const owners: Record<string, object | undefined> = {
      window: frameWindow,
      'HTMLElement.prototype': HTMLElement.prototype,
      'SVGElement.prototype': SVGElement.prototype,
      'MathMLElement.prototype': (globalThis as { MathMLElement?: { prototype: object } }).MathMLElement?.prototype,
      'HTMLInputElement.prototype': HTMLInputElement.prototype,
      'HTMLTextAreaElement.prototype': HTMLTextAreaElement.prototype,
      'HTMLDialogElement.prototype': HTMLDialogElement.prototype,
    }
    for (const [path, name] of GATED) {
      const owner = owners[path]
      if (owner === undefined) continue
      const d = Object.getOwnPropertyDescriptor(owner, name)
      if (d === undefined) continue
      expect(d.configurable, `${path}.${name}`).toBe(false)
      expect('value' in d, `${path}.${name}`).toBe(false)
      expect(typeof d.get, `${path}.${name}`).toBe('function')
      expect(typeof d.set, `${path}.${name}`).toBe('function')
      expect(() => Object.defineProperty(owner, name, { value: () => {} }), `${path}.${name}`).toThrow(TypeError)
      expect(() => Object.defineProperty(owner, name, { get: () => () => {} }), `${path}.${name}`).toThrow(TypeError)
    }
  })

  it('starts closed: focus, select, setSelectionRange and a dialog’s show and showModal do nothing', () => {
    expect(gate.open()).toBe(false)
    field.focus()
    expect(document.activeElement).not.toBe(field)
    svg.focus()
    expect(document.activeElement).not.toBe(svg)
    field.select()
    expect(field.selectionStart === 0 && field.selectionEnd === 6).toBe(false)
    area.setSelectionRange(1, 3)
    expect([area.selectionStart, area.selectionEnd]).not.toEqual([1, 3])
    dialog.show()
    expect(dialog.open).toBe(false)
    dialog.showModal()
    expect(dialog.open).toBe(false)
    frameWindow.focus()
    expect(windowFocused).toBe(0)
  })

  it('open, every call goes through as the engine’s own', () => {
    gate.set(true)
    expect(gate.open()).toBe(true)
    field.focus()
    expect(document.activeElement).toBe(field)
    field.select()
    expect([field.selectionStart, field.selectionEnd]).toEqual([0, 6])
    area.setSelectionRange(1, 3)
    expect([area.selectionStart, area.selectionEnd]).toEqual([1, 3])
    dialog.show()
    expect(dialog.open).toBe(true)
    dialog.removeAttribute('open')
    frameWindow.focus()
    expect(windowFocused).toBe(1)
    field.blur()
  })

  it('closes at once when the frame’s window loses the focus, until the host or the focus says otherwise', () => {
    gate.set(true)
    frameWindow.dispatchEvent(new FocusEvent('blur'))
    expect(gate.open()).toBe(false)
    field.focus()
    expect(document.activeElement).not.toBe(field)
    frameWindow.dispatchEvent(new FocusEvent('focus'))
    expect(gate.open()).toBe(true)
    frameWindow.dispatchEvent(new FocusEvent('blur'))
    gate.set(true)
    expect(gate.open()).toBe(true)
    gate.set(false)
    frameWindow.dispatchEvent(new FocusEvent('focus'))
    expect(gate.open()).toBe(false)
  })

  it('a press the page makes itself does not open it', () => {
    gate.set(false)
    for (const type of ['pointerdown', 'mousedown']) frameWindow.dispatchEvent(new MouseEvent(type))
    expect(gate.open()).toBe(false)
  })

  it('an element’s blur is not the window’s', () => {
    gate.set(true)
    field.dispatchEvent(new FocusEvent('blur'))
    expect(gate.open()).toBe(true)
    gate.set(false)
  })

  it('a wrapper has the original’s name and is no constructor', () => {
    expect(HTMLElement.prototype.focus.name).toBe('focus')
    expect(() => new (HTMLElement.prototype.focus as unknown as new () => unknown)()).toThrow(TypeError)
  })

  it('an element takes the page’s own focus, select and show in strict mode, and losing it again gives the wrapper (F7)', () => {
    'use strict'
    gate.set(false)
    const wrapper = HTMLElement.prototype.focus
    const div = document.createElement('div')
    div.tabIndex = 0
    document.body.appendChild(div)
    const mine = (): string => 'mine'
    expect(() => {
      ;(div as unknown as { focus: unknown }).focus = mine
    }).not.toThrow()
    expect(div.focus).toBe(mine)
    expect(Object.getOwnPropertyDescriptor(div, 'focus')).toMatchObject({ value: mine, writable: true, configurable: true })
    // Another element keeps the wrapper, still closed.
    expect(field.focus).toBe(wrapper)
    field.focus()
    expect(document.activeElement).not.toBe(field)
    const input = document.createElement('input')
    ;(input as unknown as { select: unknown }).select = mine
    ;(dialog as unknown as { showModal: unknown }).showModal = mine
    expect(input.select).toBe(mine)
    expect(dialog.showModal).toBe(mine)
    delete (div as unknown as { focus?: unknown }).focus
    delete (dialog as unknown as { showModal?: unknown }).showModal
    expect(div.focus).toBe(wrapper)
    expect(dialog.showModal).toBe(HTMLDialogElement.prototype.showModal)
    div.remove()
  })

  it('a page that patches a prototype or the window keeps its own value, and never gets the engine’s function (F7)', () => {
    'use strict'
    gate.set(false)
    const wrapper = HTMLElement.prototype.focus
    const seen: unknown[] = []
    // A focus-visible library's patch: it calls what it read, the wrapper.
    const patched = function (this: HTMLElement, ...args: unknown[]): unknown {
      seen.push(this)
      return wrapper.apply(this, args as [FocusOptions?])
    }
    ;(HTMLElement.prototype as { focus: unknown }).focus = patched
    expect(HTMLElement.prototype.focus).toBe(patched)
    field.focus()
    expect(seen).toEqual([field])
    // Still closed: the patch reaches only the wrapper.
    expect(document.activeElement).not.toBe(field)
    // The lock itself is unchanged.
    const d = Object.getOwnPropertyDescriptor(HTMLElement.prototype, 'focus')!
    expect(d.configurable).toBe(false)
    expect(typeof d.get).toBe('function')
    ;(HTMLElement.prototype as { focus: unknown }).focus = wrapper
    const mine = (): void => {}
    ;(frameWindow as { focus: unknown }).focus = mine
    expect(frameWindow.focus).toBe(mine)
    expect(gate.failed).toEqual([])
  })
})
