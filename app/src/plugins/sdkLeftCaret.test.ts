// @vitest-environment jsdom
/**
 * The caret a window's field is left with when Hew takes the keyboard
 * (`leftCaret.ts`). jsdom puts no caret inside a field and reads no shadow
 * tree from the document, so the engine's way of reporting a selection in
 * one (collapsed, yet a range, beside the host) is a stand-in here; it has no
 * `isContentEditable` either, so the field definition handed in reads the
 * attribute.
 */

import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import { requiresPreview } from '../test/requiresPreview'
import { leftCaret } from '../../../sdk/plugin/src/leftCaret'
import { editCommand, forwardedWrites } from '../../../sdk/plugin/src/pageEdits'
import { textTaker } from '../../../sdk/plugin/src/pressFocus'

/** What the document reports of a selection inside a shadow tree. */
let retargeted = false
/** The real start of it, by how many open roots are asked about. */
let inner: ((roots: ShadowRoot[]) => [Node, number]) | null = null

const S = Selection.prototype
const collapsedOf = Object.getOwnPropertyDescriptor(S, 'isCollapsed')!.get!
const typeOf = Object.getOwnPropertyDescriptor(S, 'type')?.get
let caretType: string | null = null
// The stand-in's own reads, which the engine would not make through the page.
const anchorOf = Object.getOwnPropertyDescriptor(S, 'anchorNode')!.get!
const offsetOf = Object.getOwnPropertyDescriptor(S, 'anchorOffset')!.get!
Object.defineProperty(S, 'isCollapsed', { configurable: true, get(this: Selection) { return retargeted || (collapsedOf.call(this) as boolean) } })
Object.defineProperty(S, 'type', {
  configurable: true,
  get(this: Selection) {
    if (caretType !== null) return caretType
    if (typeOf !== undefined) return typeOf.call(this) as string
    return this.rangeCount === 0 ? 'None' : (collapsedOf.call(this) as boolean) ? 'Caret' : 'Range'
  },
})
Object.defineProperty(S, 'getComposedRanges', {
  configurable: true,
  writable: true,
  value(this: Selection, options?: { shadowRoots: Iterable<ShadowRoot> }) {
    // Asked about no root: a selection in a shadow tree spans its host.
    if (options === undefined) {
      const beside = document.createRange()
      const node = anchorOf.call(this) as Node
      const offset = offsetOf.call(this) as number
      beside.setStart(node, offset)
      beside.setEnd(node, offset + (retargeted ? 1 : 0))
      return [beside]
    }
    const [startContainer, startOffset] = inner!([...options.shadowRoots])
    const range = document.createRange()
    range.setStart(startContainer, startOffset)
    return [range]
  },
})

// Taken early, as the boot script takes its own.
const nameOf = Object.getOwnPropertyDescriptor(Element.prototype, 'localName')!.get!
const closest = Element.prototype.closest
const editable = (node: unknown): boolean =>
  node instanceof HTMLElement && (/^(input|textarea|select)$/.test(nameOf.call(node) as string) || closest.call(node, '[contenteditable="true"]') !== null)

let active: Element | null = null
// jsdom makes no trusted event, so the cases say which ones are the person's.
const people = new WeakSet<Event>()
const buttonLike = (node: unknown): boolean => node instanceof HTMLButtonElement
const takesText = textTaker(window, editable)
const left = leftCaret(window, takesText, () => active, buttonLike, (ev) => people.has(ev))
const selection = (): Selection => getSelection()!
const count = (): number => selection().rangeCount
const select = (node: Node, from: number, to = from): void => selection().setBaseAndExtent(node, from, node, to)
/** A selection beside `el`, as the document reports one inside it. */
const inside = (el: Element, type: 'Caret' | 'Range'): void => {
  const parent = el.parentNode!
  const i = [...parent.childNodes].indexOf(el)
  select(parent, i)
  retargeted = true
  caretType = type
}
const make = (html: string): HTMLElement => {
  document.body.innerHTML = html
  return document.body.firstElementChild as HTMLElement
}
/** Hew takes the keyboard with nothing selected, and gives it back: the
 *  backstop is armed. */
const arm = (): void => {
  const kept = selection().rangeCount === 0 ? null : selection().getRangeAt(0)
  selection().removeAllRanges()
  left.atClose()
  if (kept !== null) selection().addRange(kept)
}
const person = (type: string, on: Node, trusted = true): void => {
  const ev = new Event(type, { bubbles: true, composed: true })
  if (trusted) people.add(ev)
  on.dispatchEvent(ev)
}
const key = (name = 'q', held: KeyboardEventInit = {}, command: 'meta' | 'ctrl' = 'ctrl'): boolean => {
  const ev = new KeyboardEvent('keydown', { ...held, key: name, cancelable: true })
  left.atKey(ev, command)
  return ev.defaultPrevented
}

describe('the caret a plugin window’s field is left with', () => {
  beforeEach((ctx) => {
    requiresPreview(ctx, 'plugins')
    retargeted = false
    caretType = null
    inner = null
    active = document.body
  })
  afterEach(() => {
    selection().removeAllRanges()
    document.body.innerHTML = ''
  })

  it('removes a caret in a field that does not have the focus', () => {
    const region = make('<div contenteditable="true">abc</div>')
    select(region.firstChild!, 3)
    left.atClose()
    expect(count()).toBe(0)
  })

  it('keeps a selected range in a rich-text region, which has nothing to restore it from', () => {
    const region = make('<div contenteditable="true"><p><b>abc</b></p></div>')
    select(region.querySelector('b')!.firstChild!, 0, 2)
    left.atClose()
    expect(count()).toBe(1)
  })

  it('removes both as the document reports them for an input', () => {
    for (const type of ['Caret', 'Range'] as const) {
      const input = make('<input>')
      inside(input, type)
      left.atClose()
      expect(count(), type).toBe(0)
      retargeted = false
      caretType = null
    }
  })

  it('keeps a range over ordinary text', () => {
    const p = make('<p>ordinary text</p>')
    select(p.firstChild!, 0, 8)
    left.atClose()
    expect(count()).toBe(1)
  })

  it('keeps everything in the field that has the focus', () => {
    const region = make('<div contenteditable="true"><p>abc</p></div>')
    active = region
    for (const [from, to] of [[1, 1], [0, 2]]) {
      select(region.querySelector('p')!.firstChild!, from, to)
      left.atClose()
      expect(count()).toBe(1)
    }
    const input = make('<input>')
    active = input
    for (const type of ['Caret', 'Range'] as const) {
      inside(input, type)
      left.atClose()
      expect(count(), type).toBe(1)
    }
  })

  it('removes a caret anywhere while no field has the focus', () => {
    const p = make('<p>ordinary text</p>')
    select(p.firstChild!, 4)
    left.atClose()
    expect(count()).toBe(0)
  })

  it('looks into an open shadow root: a field there goes, ordinary text stays', () => {
    const host = make('<div></div>')
    const root = host.attachShadow({ mode: 'open' })
    root.innerHTML = '<p>ordinary</p><input>'
    inside(host, 'Range')
    inner = () => [root.firstChild!.firstChild!, 1]
    left.atClose()
    expect(count()).toBe(1)
    inner = () => [root, 1]
    left.atClose()
    expect(count()).toBe(0)
  })

  it('looks through one open root inside another', () => {
    const host = make('<div></div>')
    const outer = host.attachShadow({ mode: 'open' })
    outer.innerHTML = '<div></div>'
    const root = (outer.firstChild as Element).attachShadow({ mode: 'open' })
    root.innerHTML = '<textarea></textarea>'
    inside(host, 'Range')
    inner = (roots) => (roots.length === 1 ? [outer, 0] : [root, 0])
    left.atClose()
    expect(count()).toBe(0)
  })

  it('does not enter a closed root: a range there stays, a caret goes', () => {
    const host = make('<div></div>')
    host.attachShadow({ mode: 'closed' }).innerHTML = '<input>'
    inner = () => {
      throw new Error('asked about a closed root')
    }
    inside(host, 'Range')
    left.atClose()
    expect(count()).toBe(1)
    caretType = 'Caret'
    left.atClose()
    expect(count()).toBe(0)
  })

  it('leaves a caret on plain text to the key: nothing removed, nothing prevented', () => {
    const div = make('<div><p>ordinary text</p><input></div>')
    select(div.querySelector('p')!.firstChild!, 4)
    arm()
    expect(key()).toBe(false)
    expect(count()).toBe(1)
    // Beside a field is not inside it.
    arm()
    select(div, 1)
    expect(key()).toBe(false)
    expect(count()).toBe(1)
  })

  it('takes an input’s own caret from a key, when the input is not focused', () => {
    const input = make('<input>')
    arm()
    inside(input, 'Caret')
    expect(key()).toBe(true)
    expect(count()).toBe(0)
    retargeted = false
    caretType = null
    arm()
    active = input
    inside(input, 'Caret')
    expect(key()).toBe(false)
    expect(count()).toBe(1)
  })

  it('takes a selected range in an unfocused input or textarea from a key, and prevents it', () => {
    for (const html of ['<input>', '<textarea></textarea>']) {
      const field = make(html)
      retargeted = false
      caretType = null
      arm()
      inside(field, 'Range')
      expect([key(), count()], html).toEqual([true, 0])
    }
  })

  it('prevents a key’s default only where it removed something', () => {
    const p = make('<div><p>ordinary text</p><div contenteditable="true">abc</div></div>')
    const region = p.querySelector('[contenteditable]')!.firstChild!
    arm()
    expect(key(), 'no selection').toBe(false)
    arm()
    select(p.querySelector('p')!.firstChild!, 0, 8)
    expect(key(), 'ordinary range').toBe(false)
    arm()
    select(region, 2)
    expect(key(), 'caret in an unfocused field').toBe(true)
    expect(key(), 'the next key').toBe(false)
  })

  it('does nothing until Hew has taken the keyboard, and then for one key', () => {
    const region = make('<div contenteditable="true">abc</div>')
    const fresh = leftCaret(window, takesText, () => active, buttonLike)
    select(region.firstChild!, 2)
    const ev = new KeyboardEvent('keydown', { key: '5', cancelable: true })
    fresh.atKey(ev, 'ctrl')
    expect([ev.defaultPrevented, count()], 'never closed').toEqual([false, 1])
    arm()
    selection().removeAllRanges()
    expect(key(), 'the first key finds nothing').toBe(false)
    select(region.firstChild!, 2)
    expect([key(), count()], 'and the second is not looked at').toEqual([false, 1])
  })

  it('is disarmed by the person’s press in the page and by a text field taking the focus', () => {
    const div = make('<div><div contenteditable="true">abc</div><input><button>Go</button></div>')
    const region = div.querySelector('[contenteditable]')!.firstChild!
    for (const [type, on] of [['mousedown', div.querySelector('button')!], ['focusin', div.querySelector('input')!]] as const) {
      arm()
      person(type, on)
      select(region, 2)
      expect([key(), count()], type).toEqual([false, 1])
    }
  })

  it('is not disarmed by the page’s own events, nor by the focus of a button', () => {
    const div = make('<div><div contenteditable="true">abc</div><input><button>Go</button></div>')
    const region = div.querySelector('[contenteditable]')!.firstChild!
    arm()
    person('mousedown', div, false)
    person('focusin', div.querySelector('input')!, false)
    person('focusin', div.querySelector('button')!)
    select(region, 2)
    expect(key()).toBe(true)
  })

  it('holds keys off a kept range in an unfocused region until the person is back in it', () => {
    const div = make('<div><div contenteditable="true">abc</div></div>')
    const region = div.firstElementChild!
    select(region.firstChild!, 0, 2)
    left.atClose()
    for (let i = 0; i < 3; i++) expect([key(), count()], `key ${i}`).toEqual([true, 1])
    person('mousedown', region)
    expect([key(), count()], 'after the press').toEqual([false, 1])
    left.atClose()
    active = region
    expect([key(), count()], 'in the focused region').toEqual([false, 1])
  })

  it('on a kept range leaves Tab to the page, and a focused control its own keys', () => {
    const div = make('<div><div contenteditable="true">abc</div><button>Go</button><input type="checkbox"></div>')
    const region = div.firstElementChild!
    select(region.firstChild!, 0, 2)
    left.atClose()
    const prevented = (names: string[]): boolean[] => names.map((name) => key(name))
    // Nothing has the focus.
    expect(prevented(['Tab', 'Enter', 'ArrowDown', '5', 'q', ' ', 'Backspace', 'Delete'])).toEqual([false, true, true, true, true, true, true, true])
    active = div.querySelector('button')
    expect(prevented(['Tab', 'Enter', 'ArrowDown', ' ', '5', 'q', 'Backspace', 'Delete'])).toEqual([false, false, false, false, true, true, true, true])
    // A control that is no button: its Space is a character like another.
    active = region.ownerDocument.createElement('div')
    expect(prevented(['Enter', 'ArrowDown', ' '])).toEqual([false, false, true])
    expect(count(), 'and the range is still there').toBe(1)
  })

  it('stays armed when a checkbox, a slider or a select takes the focus (R56)', () => {
    for (const html of ['<input type="checkbox">', '<input type="range">', '<select></select>']) {
      const div = make(`<div><div contenteditable="true">abc</div>${html}</div>`)
      active = document.body
      select(div.firstElementChild!.firstChild!, 0, 2)
      left.atClose()
      active = div.lastElementChild
      person('focusin', active!)
      expect(['q', '5', 'Backspace', 'Delete', 'Tab', 'Enter', 'ArrowDown'].map((name) => key(name)), html).toEqual([true, true, true, true, false, false, false])
      expect(count(), html).toBe(1)
    }
  })

  it('leaves a command chord on a kept range to whoever runs the command, and stays armed', () => {
    const div = make('<div><div contenteditable="true">abc</div></div>')
    select(div.firstElementChild!.firstChild!, 0, 2)
    left.atClose()
    const chords: [string, KeyboardEventInit][] = [['c', { ctrlKey: true }], ['c', { metaKey: true }], ['x', { metaKey: true }], ['v', { ctrlKey: true }]]
    expect(chords.map(([name, held]) => key(name, held))).toEqual([false, false, false, false])
    expect([key(), count()], 'the next key is still held off').toEqual([true, 1])
  })

  // macOS binds Ctrl to editing in any text the selection is in.
  const BINDINGS = ['a', 'b', 'd', 'e', 'f', 'h', 'k', 'n', 'o', 'p', 't', 'v', 'y', 'Backspace', 'Delete']

  it('holds Ctrl off a kept range where Ctrl is not the command key, and no command chord', () => {
    const div = make('<div><div contenteditable="true">abc</div><button>Go</button></div>')
    select(div.firstElementChild!.firstChild!, 0, 2)
    left.atClose()
    for (const focus of [document.body, div.querySelector('button')!]) {
      active = focus
      for (const name of BINDINGS) {
        expect(key(name, { ctrlKey: true }, 'meta'), `Ctrl+${name}, ${focus.tagName}`).toBe(true)
        expect(key(name, { metaKey: true }, 'meta'), `Cmd+${name}`).toBe(false)
        expect(key(name, { metaKey: true, ctrlKey: true }, 'meta'), `Ctrl+Cmd+${name}`).toBe(false)
        expect(key(name, { ctrlKey: true }, 'ctrl'), `command Ctrl+${name}`).toBe(false)
        expect(key(name, { metaKey: true }, 'ctrl'), `Meta+${name}`).toBe(false)
      }
    }
    // Tab stays the page's, and a focused control keeps its own keys.
    expect(['Tab', 'Enter', 'ArrowDown', ' '].map((name) => key(name, { ctrlKey: true }, 'meta'))).toEqual([false, false, false, false])
    expect(count(), 'and the range is still there').toBe(1)
  })

  it('takes a left caret from a Ctrl binding too', () => {
    const region = make('<div contenteditable="true">abc</div>').firstChild!
    select(region, 2)
    arm()
    expect([key('k', { ctrlKey: true }, 'meta'), count()]).toEqual([true, 0])
  })

  it('prevents a forwarded Ctrl binding where Ctrl is not the command key', () => {
    const writes = (name: string, held: Partial<{ ctrl: boolean; meta: boolean; alt: boolean }>, command: 'meta' | 'ctrl'): boolean =>
      forwardedWrites(name, { ctrl: false, meta: false, alt: false, ...held }, () => false, command)
    for (const name of BINDINGS) {
      expect(writes(name, { ctrl: true }, 'meta'), `Ctrl+${name}`).toBe(true)
      expect(writes(name, { ctrl: true, alt: true }, 'meta'), `Ctrl+Alt+${name}`).toBe(true)
      expect(writes(name, { meta: true }, 'meta'), `Cmd+${name}`).toBe(false)
      expect(writes(name, { ctrl: true }, 'ctrl'), `command Ctrl+${name}`).toBe(false)
    }
    expect(writes('F2', { ctrl: true }, 'meta')).toBe(false)
  })

  it('prevents a forwarded character whatever Shift and Alt are, and no chord', () => {
    const writes = (name: string, held: Partial<{ ctrl: boolean; meta: boolean; alt: boolean }> = {}, caret = false): boolean =>
      forwardedWrites(name, { ctrl: false, meta: false, alt: false, ...held }, () => caret, 'ctrl')
    for (const name of ['q', 'Q', 'œ', 'Backspace', 'Delete']) {
      expect(writes(name), name).toBe(true)
      expect(writes(name, { alt: true }), `Alt+${name}`).toBe(true)
      expect(writes(name, { ctrl: true }), `Ctrl+${name}`).toBe(false)
      expect(writes(name, { meta: true, alt: true }), `Meta+Alt+${name}`).toBe(false)
    }
    expect(writes('F2', { alt: true })).toBe(false)
    expect([writes(' '), writes(' ', {}, true), writes(' ', { alt: true }, true)]).toEqual([false, true, true])
  })

  it('runs only copy from Hew’s menu while the selection is in a field nobody is in', () => {
    const div = make('<div><div contenteditable="true">abc</div><input type="checkbox"></div>')
    const region = div.firstElementChild!
    select(region.firstChild!, 0, 2)
    active = div.querySelector('input')
    const ran: string[] = []
    const run = editCommand((command) => ran.push(command), () => takesText(active), left.inUnfocusedField, left.inRange)
    const all = (): void => {
      for (const name of ['cut', 'copy', 'paste', 'delete', 'undo', 'redo', 'select_all', 'constructor']) run(name, () => 'X')
    }
    all()
    expect(ran).toEqual(['copy'])
    // In the region itself every command runs.
    ran.length = 0
    active = region
    all()
    expect(ran).toEqual(['cut', 'copy', 'insertText', 'delete', 'undo', 'redo', 'selectAll'])
    // With no field focused, only copy of the range does (R54).
    ran.length = 0
    active = document.body
    all()
    expect(ran).toEqual(['copy'])
  })

  it('says whether the selection starts in a field that does not have the focus', () => {
    const div = make('<div><p>text</p><div contenteditable="true">abc</div></div>')
    const region = div.querySelector('[contenteditable]')!
    expect(left.inUnfocusedField()).toBe(false)
    select(div.querySelector('p')!.firstChild!, 2)
    expect(left.inUnfocusedField()).toBe(false)
    select(region.firstChild!, 2)
    expect(left.inUnfocusedField()).toBe(true)
    active = region
    expect(left.inUnfocusedField()).toBe(false)
    expect(count()).toBe(1)
  })

  it('calls nothing the page replaced, and throws nothing into it', () => {
    const host = make('<div></div>')
    const root = host.attachShadow({ mode: 'open' })
    root.innerHTML = '<input>'
    inside(host, 'Range')
    inner = () => [root, 0]
    const calls: string[] = []
    const trap = (name: string) => () => {
      calls.push(name)
      throw new Error(name)
    }
    const replaced: [object, string | symbol, PropertyDescriptor][] = [
      [Document.prototype, 'getSelection', { value: trap('getSelection') }],
      [Selection.prototype, 'removeAllRanges', { value: trap('removeAllRanges') }],
      [Selection.prototype, 'anchorNode', { get: trap('anchorNode') }],
      [Selection.prototype, 'getComposedRanges', { value: trap('getComposedRanges') }],
      [Node.prototype, 'parentNode', { get: trap('parentNode') }],
      [Node.prototype, 'childNodes', { get: trap('childNodes') }],
      [Element.prototype, 'shadowRoot', { get: trap('shadowRoot') }],
    ]
    const before = replaced.map(([proto, name]) => Object.getOwnPropertyDescriptor(proto, name) as PropertyDescriptor)
    let ranges = -1
    try {
      for (const [proto, name, descriptor] of replaced) Object.defineProperty(proto, name, { configurable: true, ...descriptor })
      expect(() => left.atClose()).not.toThrow()
    } finally {
      replaced.forEach(([proto, name], i) => Object.defineProperty(proto, name, before[i]))
      ranges = count()
    }
    expect(calls).toEqual([])
    expect(ranges).toBe(0)
  })
})
