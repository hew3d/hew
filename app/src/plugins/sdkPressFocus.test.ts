// @vitest-environment jsdom
/**
 * The boot script's answer to the press Hew took (`press_at`): the text
 * field under it gets the focus, through what was taken before page code.
 * jsdom lays nothing out, so the hit tests are stand-ins that each case
 * points at an element; it has no `isContentEditable` either, so the field
 * definition handed in reads the attribute.
 */

import { readFileSync } from 'node:fs'
import { join } from 'node:path'
import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import { requiresPreview } from '../test/requiresPreview'
import { KEYLESS_INPUTS, pressFocus } from '../../../sdk/plugin/src/pressFocus'

let hit: Element | null = null
let shadowHit: Element | null = null
Object.defineProperty(Document.prototype, 'elementFromPoint', { configurable: true, writable: true, value: () => hit })
Object.defineProperty(ShadowRoot.prototype, 'elementFromPoint', { configurable: true, writable: true, value: () => shadowHit })

// Taken early, as the boot script takes its own.
const nameOf = Object.getOwnPropertyDescriptor(Element.prototype, 'localName')!.get!
const closest = Element.prototype.closest
const editable = (node: unknown): boolean =>
  node instanceof HTMLElement && (/^(input|textarea|select)$/.test(nameOf.call(node) as string) || closest.call(node, '[contenteditable="true"]') !== null)

let open = true
const buttonLike = (node: unknown): boolean => node instanceof Element && node.matches('button, summary, a[href], hew-button, [role="button"]')
const at = pressFocus(window, { open: () => open }, editable, buttonLike)
const press = (on: Element | null): void => {
  hit = on
  at(10, 10)
}
const make = (html: string): HTMLElement => {
  document.body.innerHTML = html
  return document.body.firstElementChild as HTMLElement
}

describe('the press Hew took, in a plugin window’s frame', () => {
  beforeEach((ctx) => {
    requiresPreview(ctx, 'plugins')
    open = true
    shadowHit = null
  })
  afterEach(() => {
    ;(document.activeElement as HTMLElement | null)?.blur()
    document.body.innerHTML = ''
  })

  it('focuses a text field under it, and makes no event for the page', () => {
    const input = make('<input>')
    const heard: string[] = []
    for (const type of ['pointerdown', 'mousedown', 'mouseup', 'click']) window.addEventListener(type, () => heard.push(type), true)
    press(input)
    expect(document.activeElement).toBe(input)
    expect(heard).toEqual([])
  })

  it('is dropped while the window is closed to input, and is not kept for later', () => {
    const input = make('<input>')
    open = false
    press(input)
    open = true
    expect(document.activeElement).toBe(document.body)
  })

  it('leaves the focus alone with nothing that takes text under it', () => {
    make('<div><button>Go</button><input></div>')
    for (const on of [document.querySelector('button'), document.querySelector('div'), null]) {
      press(on)
      expect(document.activeElement).toBe(document.body)
    }
  })

  it('counts a label, and anything inside one, as its field', () => {
    make('<div><label for="a"><span>Name</span></label><input id="a"><label><b>Note</b><textarea></textarea></label></div>')
    press(document.querySelector('span'))
    expect(document.activeElement).toBe(document.querySelector('input'))
    press(document.querySelector('b'))
    expect(document.activeElement).toBe(document.querySelector('textarea'))
  })

  it('leaves a label whose control takes no text alone', () => {
    make('<label><span>Do it</span><button>Go</button></label>')
    press(document.querySelector('span'))
    expect(document.activeElement).toBe(document.body)
  })

  it('focuses the whole editable region, not the word pressed', () => {
    const region = make('<div contenteditable="true" tabindex="0"><p><b>word</b></p></div>')
    press(document.querySelector('b'))
    expect(document.activeElement).toBe(region)
  })

  it('goes into an open shadow root', () => {
    const host = make('<div></div>')
    const root = host.attachShadow({ mode: 'open' })
    root.innerHTML = '<input>'
    shadowHit = root.firstElementChild
    press(host)
    expect(root.activeElement).toBe(shadowHit)
  })

  it('does not go into a closed one', () => {
    const host = make('<div></div>')
    const root = host.attachShadow({ mode: 'closed' })
    root.innerHTML = '<input>'
    shadowHit = root.firstElementChild
    press(host)
    expect(root.activeElement).toBeNull()
  })

  it('calls nothing the page replaced, and throws nothing into it', () => {
    const input = make('<input>')
    const calls: string[] = []
    const trap = (name: string) => () => {
      calls.push(name)
      throw new Error(name)
    }
    const replaced: [object, string, PropertyDescriptor][] = [
      [Document.prototype, 'elementFromPoint', { value: trap('elementFromPoint') }],
      [Element.prototype, 'shadowRoot', { get: trap('shadowRoot') }],
      [Element.prototype, 'localName', { get: trap('localName') }],
      [Node.prototype, 'parentNode', { get: trap('parentNode') }],
      [HTMLElement.prototype, 'focus', { value: trap('focus') }],
    ]
    const before = replaced.map(([proto, name]) => Object.getOwnPropertyDescriptor(proto, name) as PropertyDescriptor)
    try {
      for (const [proto, name, descriptor] of replaced) Object.defineProperty(proto, name, { configurable: true, ...descriptor })
      expect(() => press(input)).not.toThrow()
    } finally {
      replaced.forEach(([proto, name], i) => Object.defineProperty(proto, name, before[i]))
    }
    expect(calls).toEqual([])
    expect(document.activeElement).toBe(input)
  })
  it('focuses every input that takes typing', () => {
    for (const type of ['text', 'search', 'number', 'email', 'password', 'url', 'tel', 'date']) {
      const input = make(`<input type="${type}">`)
      press(input)
      expect(document.activeElement, type).toBe(input)
    }
  })

  it('leaves a control that takes no typing to the second press, through its label too', () => {
    const controls = [...[...KEYLESS_INPUTS].map((type) => `<input type="${type}">`), '<select><option>a</option></select>']
    for (const html of controls) {
      const div = make(`<div>${html}<label><span>Name</span>${html}</label></div>`)
      for (const on of [div.firstElementChild!, div.querySelector('span')!]) {
        press(on)
        expect(document.activeElement, html).toBe(document.body)
      }
    }
  })

  it('leaves a label alone when something that acts lies under the press', () => {
    const label = make('<label><span>Name</span><button><i>?</i></button><a href="#help"><b>help</b></a><input type="checkbox"><input type="text"></label>')
    for (const on of ['button', 'i', 'b', 'input[type=checkbox]']) {
      press(label.querySelector(on))
      expect(document.activeElement, on).toBe(document.body)
    }
    press(label.querySelector('input[type=text]'))
    expect(document.activeElement).toBe(label.querySelector('input[type=text]'))
    ;(document.activeElement as HTMLElement).blur()
    const plain = make('<label><span>Name</span><input></label>')
    press(plain.querySelector('span'))
    expect(document.activeElement).toBe(plain.querySelector('input'))
  })

  it('names the same keyless inputs the host does', () => {
    const host = readFileSync(join(__dirname, 'realm/frame.ts'), 'utf8')
    const list = /const KEYLESS_INPUTS = new Set\(\[([^\]]*)\]\)/.exec(host)![1]
    expect([...list.matchAll(/'([a-z]+)'/g)].map((m) => m[1])).toEqual([...KEYLESS_INPUTS])
  })
})
