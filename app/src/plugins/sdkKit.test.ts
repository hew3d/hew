// @vitest-environment jsdom
/**
 * The kit elements a plugin window's page has (`<hew-button>`, `<hew-field>`,
 * `<hew-length-field>`): the behavior rules of the kit note, section by
 * section. Styling and real key and focus behavior need a browser and are in
 * `e2e/plugin-surface-sdk.spec.ts`.
 *
 * `sdk/plugin/src/kit/index.ts` is expected to export `defineKit(units)`,
 * which registers the three elements with `customElements`; `units` is the
 * part of the page's `hew.units` the kit reads (`format`, `parse`,
 * `onChange`). The fake below stands in for it: lengths in meters with two
 * decimals, `~` when that rounds.
 */

import { afterEach, beforeAll, beforeEach, describe, expect, it } from 'vitest'
import { requiresPreview } from '../test/requiresPreview'
import { defineKit } from '../../../sdk/plugin/src/kit'

// ------------------------------------------------------------- fake units

let unit = 'm'
const changes = new Set<() => void>()
const show = (meters: number): string => {
  const v = unit === 'm' ? meters : meters * 1000
  const text = v.toFixed(2)
  return `${Math.abs(Number(text) - v) > 1e-9 ? '~' : ''}${text} ${unit}`
}
const parse = (text: string): number | null => {
  const m = /^~?\s*(-?\d+(?:\.\d+)?)\s*(mm|m)?$/.exec(text.trim())
  if (m === null) return null
  return Number(m[1]) * ((m[2] ?? unit) === 'mm' ? 0.001 : 1)
}
const units = {
  format: (meters: number) => show(meters),
  parse,
  onChange(fn: () => void) {
    changes.add(fn)
    return () => changes.delete(fn)
  },
}
const switchUnits = (to: string): void => {
  unit = to
  for (const fn of [...changes]) fn()
}

// ---------------------------------------------------------------- helpers

type El = HTMLElement & Record<string, any>

let defined = false
beforeAll(() => {
  if (!defined) {
    defineKit(units)
    defined = true
  }
})
afterEach(() => {
  document.body.innerHTML = ''
  unit = 'm'
})

/** An element made from markup, in a wrapper the tests listen on. */
function make(markup: string): { el: El; outer: HTMLElement } {
  const outer = document.createElement('div')
  document.body.appendChild(outer)
  outer.innerHTML = markup
  return { el: outer.firstElementChild as El, outer }
}

const part = <T extends Element = HTMLElement>(el: Element, name: string): T => el.shadowRoot!.querySelector(`[part~="${name}"]`) as unknown as T
const input = (el: Element): HTMLInputElement => part<HTMLInputElement>(el, 'input')
const text = (el: Element): string => input(el).value

/** What a person typing does to the inner input. */
function type(el: Element, value: string): void {
  const box = input(el)
  box.value = value
  box.dispatchEvent(new InputEvent('input', { bubbles: true, composed: true }))
}

function press(target: Element, key: string, kind: 'keydown' | 'keyup' = 'keydown'): KeyboardEvent {
  const event = new KeyboardEvent(kind, { key, bubbles: true, composed: true, cancelable: true })
  target.dispatchEvent(event)
  return event
}

const enter = (el: Element): void => {
  press(input(el), 'Enter')
}
const escape = (el: Element): void => {
  press(input(el), 'Escape')
}
const focus = (el: El): void => el.focus()
const blur = (el: Element): void => input(el).blur()

/** Counts events of `name` seen on `target`, with what `event.target` read. */
function heard(target: Element, name: string, read: (target: any) => unknown = () => null): { count: () => number; reads: unknown[]; targets: EventTarget[] } {
  const reads: unknown[] = []
  const targets: EventTarget[] = []
  target.addEventListener(name, (e) => {
    targets.push(e.target as EventTarget)
    reads.push(read(e.target))
  })
  return { count: () => targets.length, reads, targets }
}

// ------------------------------------------------------------ hew-button

describe('<hew-button>', () => {
  beforeEach((ctx) => requiresPreview(ctx, 'plugins'))

  it('is a custom element with an open shadow root, a button part and its label in the default slot', () => {
    const { el } = make('<hew-button>Export</hew-button>')
    expect(customElements.get('hew-button')).toBeDefined()
    expect(part(el, 'button')).not.toBeNull()
    expect(el.shadowRoot!.querySelector('slot:not([name])')).not.toBeNull()
    expect(el.textContent).toBe('Export')
  })

  it('rule 1: role button and tabindex 0; disabled gives aria-disabled and tabindex -1, and enabling undoes it', () => {
    const { el } = make('<hew-button>go</hew-button>')
    expect(el.getAttribute('role')).toBe('button')
    expect(el.getAttribute('tabindex')).toBe('0')
    expect(el.hasAttribute('aria-disabled')).toBe(false)
    el.disabled = true
    expect(el.getAttribute('aria-disabled')).toBe('true')
    expect(el.getAttribute('tabindex')).toBe('-1')
    el.removeAttribute('disabled')
    expect(el.hasAttribute('aria-disabled')).toBe(false)
    expect(el.getAttribute('tabindex')).toBe('0')
    const off = make('<hew-button disabled>no</hew-button>').el
    expect(off.getAttribute('aria-disabled')).toBe('true')
    expect(off.getAttribute('tabindex')).toBe('-1')
  })

  it('rule 2: a pointer click on the control, or element.click(), fires one click on the host element', () => {
    const { el, outer } = make('<hew-button>go</hew-button>')
    const host = heard(el, 'click')
    const above = heard(outer, 'click')
    part<HTMLElement>(el, 'button').click()
    expect([host.count(), above.count()]).toEqual([1, 1])
    expect(above.targets[0]).toBe(el)
    el.click()
    expect([host.count(), above.count()]).toEqual([2, 2])
  })

  it('rule 2: Enter fires one click on key-down, and none on key-up', () => {
    const { el } = make('<hew-button>go</hew-button>')
    const clicks = heard(el, 'click')
    press(el, 'Enter')
    expect(clicks.count()).toBe(1)
    press(el, 'Enter', 'keyup')
    expect(clicks.count()).toBe(1)
  })

  it('rule 2: Space fires one click on key-up, and none on key-down', () => {
    const { el } = make('<hew-button>go</hew-button>')
    const clicks = heard(el, 'click')
    press(el, ' ')
    expect(clicks.count()).toBe(0)
    press(el, ' ', 'keyup')
    expect(clicks.count()).toBe(1)
  })

  it('rule 2: other keys click nothing', () => {
    const { el } = make('<hew-button>go</hew-button>')
    const clicks = heard(el, 'click')
    for (const key of ['a', 'Tab', 'Escape']) {
      press(el, key)
      press(el, key, 'keyup')
    }
    expect(clicks.count()).toBe(0)
  })

  it('rule 3: disabled lets no click reach the host element or its ancestors, from pointer, keyboard or element.click()', () => {
    const { el, outer } = make('<hew-button disabled>go</hew-button>')
    const host = heard(el, 'click')
    const above = heard(outer, 'click')
    el.click()
    part<HTMLElement>(el, 'button').click()
    part(el, 'button').dispatchEvent(new MouseEvent('click', { bubbles: true, composed: true }))
    press(el, 'Enter')
    press(el, ' ')
    press(el, ' ', 'keyup')
    expect([host.count(), above.count()]).toEqual([0, 0])
    el.disabled = false
    el.click()
    expect([host.count(), above.count()]).toEqual([1, 1])
  })

  it('rule 4: variant and disabled reflect between attribute and property, with their defaults', () => {
    const { el } = make('<hew-button>go</hew-button>')
    expect(el.variant).toBe('default')
    expect(el.disabled).toBe(false)
    el.setAttribute('variant', 'primary')
    expect(el.variant).toBe('primary')
    el.variant = 'danger'
    expect(el.getAttribute('variant')).toBe('danger')
    el.setAttribute('disabled', '')
    expect(el.disabled).toBe(true)
    el.disabled = false
    expect(el.hasAttribute('disabled')).toBe(false)
  })
})

// ------------------------------------------------------------ hew-field

describe('<hew-field>', () => {
  beforeEach((ctx) => requiresPreview(ctx, 'plugins'))

  it('rule 1: a real text input in the shadow root, labeled by the label part, with label, message and placeholder shown', () => {
    const { el } = make('<hew-field label="Name" message="A hint" placeholder="e.g. Door"></hew-field>')
    const box = input(el)
    expect(box.tagName).toBe('INPUT')
    expect(box.type).toBe('text')
    const label = part(el, 'label')
    expect(label.textContent).toBe('Name')
    const labels = box.getAttribute('aria-labelledby') === label.id && label.id !== ''
    const forId = (label as HTMLLabelElement).htmlFor === box.id && box.id !== ''
    const wraps = label.contains(box)
    expect(labels || forId || wraps, 'the input is labeled by the label part').toBe(true)
    expect(part(el, 'message').textContent).toBe('A hint')
    expect(box.placeholder).toBe('e.g. Door')
    el.setAttribute('label', 'Title')
    el.setAttribute('message', 'Other')
    expect(part(el, 'label').textContent).toBe('Title')
    expect(part(el, 'message').textContent).toBe('Other')
  })

  it('rule 2: the value attribute sets the text and replaces it on change; the property reads and sets it silently; typing leaves the attribute', () => {
    const { el } = make('<hew-field value="first"></hew-field>')
    expect(el.value).toBe('first')
    expect(text(el)).toBe('first')
    const events = [heard(el, 'input'), heard(el, 'change')]
    el.value = 'second'
    expect(text(el)).toBe('second')
    el.setAttribute('value', 'third')
    expect([text(el), el.value]).toEqual(['third', 'third'])
    expect(events.map((e) => e.count())).toEqual([0, 0])
    type(el, 'typed')
    expect(el.value).toBe('typed')
    expect(el.getAttribute('value')).toBe('third')
    expect(make('<hew-field></hew-field>').el.value).toBe('')
  })

  it('focus() and select() act on the inner input', () => {
    const { el } = make('<hew-field value="abc"></hew-field>')
    el.focus()
    expect(el.shadowRoot!.activeElement).toBe(input(el))
    el.select()
    expect([input(el).selectionStart, input(el).selectionEnd]).toEqual([0, 3])
  })

  it('rule 3: each edit fires one bubbling input whose target is the host element and whose value is the new text', () => {
    const { el, outer } = make('<hew-field></hew-field>')
    const above = heard(outer, 'input', (t) => t.value)
    focus(el)
    type(el, 'a')
    type(el, 'ab')
    expect(above.reads).toEqual(['a', 'ab'])
    expect(above.targets.every((t) => t === el)).toBe(true)
  })

  it('rule 4: change fires on Enter and on blur only when the text differs from the last commit or from focus', () => {
    const { el, outer } = make('<hew-field value="a"></hew-field>')
    const changes = heard(outer, 'change', (t) => t.value)
    focus(el)
    enter(el)
    blur(el)
    expect(changes.count(), 'nothing edited').toBe(0)
    focus(el)
    type(el, 'ab')
    expect(changes.count(), 'not while typing').toBe(0)
    enter(el)
    expect(changes.reads).toEqual(['ab'])
    enter(el)
    blur(el)
    expect(changes.count(), 'already committed').toBe(1)
    focus(el)
    type(el, 'abc')
    blur(el)
    expect(changes.reads).toEqual(['ab', 'abc'])
    expect(changes.targets.every((t) => t === el)).toBe(true)
    focus(el)
    type(el, 'x')
    type(el, 'abc')
    blur(el)
    expect(changes.count(), 'edited back to what it was at focus').toBe(2)
  })

  it('rule 5: Escape restores the text it had at focus and fires no change, then or on the blur that follows', () => {
    const { el } = make('<hew-field value="start"></hew-field>')
    const changes = heard(el, 'change')
    focus(el)
    type(el, 'changed')
    escape(el)
    expect(el.value).toBe('start')
    blur(el)
    expect(changes.count()).toBe(0)
  })

  it('rule 5: the restore is to the text at focus, even after an Enter committed a change', () => {
    const { el } = make('<hew-field value="a"></hew-field>')
    focus(el)
    type(el, 'b')
    enter(el)
    type(el, 'c')
    escape(el)
    expect(el.value).toBe('a')
  })

  it('rule 7: disabled and readonly cannot be edited, fire neither input nor change, and only readonly can take focus', () => {
    for (const attribute of ['disabled', 'readonly']) {
      const { el, outer } = make(`<hew-field value="v" ${attribute}></hew-field>`)
      const events = [heard(outer, 'input'), heard(outer, 'change')]
      expect(attribute === 'disabled' ? input(el).disabled : input(el).readOnly, attribute).toBe(true)
      el.focus()
      expect(el.shadowRoot!.activeElement === input(el), `${attribute} focusable`).toBe(attribute === 'readonly')
      enter(el)
      escape(el)
      blur(el)
      expect(events.map((e) => e.count()), attribute).toEqual([0, 0])
      expect(el.value).toBe('v')
    }
  })

  it('reflects disabled, readonly and invalid, and invalid marks the input aria-invalid', () => {
    const { el } = make('<hew-field></hew-field>')
    for (const [property, attribute] of [
      ['disabled', 'disabled'],
      ['readOnly', 'readonly'],
      ['invalid', 'invalid'],
    ]) {
      expect(el[property], property).toBe(false)
      el[property] = true
      expect(el.hasAttribute(attribute), attribute).toBe(true)
      el.removeAttribute(attribute)
      expect(el[property], property).toBe(false)
    }
    el.invalid = true
    expect(input(el).getAttribute('aria-invalid')).toBe('true')
    el.invalid = false
    expect(input(el).getAttribute('aria-invalid')).not.toBe('true')
  })

  it('reflects label, placeholder and message', () => {
    const { el } = make('<hew-field></hew-field>')
    for (const name of ['label', 'placeholder', 'message']) {
      el[name] = `new ${name}`
      expect(el.getAttribute(name)).toBe(`new ${name}`)
    }
    expect(part(el, 'label').textContent).toBe('new label')
  })
})

// ------------------------------------------------------------ hew-length-field

describe('<hew-length-field>', () => {
  beforeEach((ctx) => requiresPreview(ctx, 'plugins'))

  const length = (attributes = ''): { el: El; outer: HTMLElement; changes: ReturnType<typeof heard> } => {
    const { el, outer } = make(`<hew-length-field ${attributes}></hew-length-field>`)
    return { el, outer, changes: heard(outer, 'change', (t) => t.meters) }
  }
  const commit = (el: El, typed: string): void => {
    focus(el)
    type(el, typed)
    enter(el)
  }

  it('rule 1: without focus the text is units.format(meters), with ~ when it rounds, and empty for null', () => {
    expect(length('meters="1.5"').el.value).toBe('1.50 m')
    expect(length('meters="1.23456"').el.value).toBe('~1.23 m')
    const { el } = length()
    expect(el.meters).toBeNull()
    expect(el.value).toBe('')
    expect(text(el)).toBe('')
  })

  it('rule 2: setting meters from script updates the text and fires no event; a non-finite value sets null', () => {
    const { el, outer, changes } = length('meters="1"')
    const inputs = heard(outer, 'input')
    el.meters = 2.5
    expect([el.meters, el.value]).toEqual([2.5, '2.50 m'])
    for (const bad of [Number.NaN, Number.POSITIVE_INFINITY, 'abc', undefined]) {
      el.meters = 1
      el.meters = bad
      expect([el.meters, el.value], String(bad)).toEqual([null, ''])
    }
    el.setAttribute('meters', '4')
    expect([el.meters, el.value]).toEqual([4, '4.00 m'])
    expect([changes.count(), inputs.count()]).toEqual([0, 0])
  })

  it('value is the display text and a script cannot write it', () => {
    const { el } = length('meters="1"')
    try {
      el.value = '9 m'
    } catch {
      /* a property with no setter */
    }
    expect([text(el), el.meters]).toEqual(['1.00 m', 1])
  })

  it('rule 3: a commit within min and max becomes meters, re-formats, clears invalid, and fires one change', () => {
    const { el, changes } = length('meters="1" min="0" max="10"')
    commit(el, 'oops')
    expect(el.invalid).toBe(true)
    type(el, '2500 mm')
    enter(el)
    expect([el.meters, el.value, el.invalid]).toEqual([2.5, '2.50 m', false])
    expect(changes.reads).toEqual([2.5])
    expect(changes.targets[0]).toBe(el)
    blur(el)
    expect(changes.count()).toBe(1)
  })

  it('rule 3: blur commits too', () => {
    const { el, changes } = length('meters="1"')
    focus(el)
    type(el, '3')
    blur(el)
    expect([el.meters, el.value]).toEqual([3, '3.00 m'])
    expect(changes.reads).toEqual([3])
  })

  it('rule 3: min and max are inclusive', () => {
    const { el } = length('min="1" max="2"')
    commit(el, '1')
    expect([el.meters, el.invalid]).toEqual([1, false])
    type(el, '2')
    enter(el)
    expect([el.meters, el.invalid]).toEqual([2, false])
  })

  it('rule 4: a commit of unedited text leaves meters bit-identical and fires no change', () => {
    const exact = 1.2345678901234567
    const { el, changes } = length()
    el.meters = exact
    expect(el.value).toBe('~1.23 m')
    focus(el)
    enter(el)
    blur(el)
    expect(Object.is(el.meters, exact)).toBe(true)
    focus(el)
    blur(el)
    expect(Object.is(el.meters, exact)).toBe(true)
    expect(changes.count()).toBe(0)
  })

  it('rule 5: text that does not parse or is out of bounds sets invalid, keeps the text and meters, and fires nothing', () => {
    for (const bad of ['abc', '0.5', '11']) {
      const { el, changes } = length('meters="5" min="1" max="10"')
      commit(el, bad)
      expect([el.invalid, el.meters, text(el)], bad).toEqual([true, 5, bad])
      expect(input(el).getAttribute('aria-invalid')).toBe('true')
      blur(el)
      expect([el.invalid, el.meters, text(el), changes.count()], `${bad} after blur`).toEqual([true, 5, bad, 0])
    }
  })

  it('rule 6: empty text commits null with a change, and only when meters was not already null', () => {
    const { el, changes } = length('meters="1"')
    commit(el, '')
    expect([el.meters, el.value, el.invalid]).toEqual([null, '', false])
    expect(changes.reads).toEqual([null])
    blur(el)
    const empty = length()
    commit(empty.el, '1')
    commit(empty.el, '')
    expect(empty.changes.reads).toEqual([1, null])
    type(empty.el, '')
    enter(empty.el)
    expect(empty.changes.count()).toBe(2)
  })

  it('rule 6: with required, empty text is invalid and keeps meters', () => {
    const { el, changes } = length('meters="1" required')
    commit(el, '')
    expect([el.meters, el.invalid, text(el), changes.count()]).toEqual([1, true, '', 0])
  })

  it('rule 7: Escape returns the text to the format of meters, clears invalid, and fires no change', () => {
    const { el, changes } = length('meters="1.23456"')
    commit(el, 'abc')
    expect(el.invalid).toBe(true)
    escape(el)
    expect([text(el), el.invalid, el.meters]).toEqual(['~1.23 m', false, 1.23456])
    type(el, '9')
    escape(el)
    blur(el)
    expect([text(el), el.meters, changes.count()]).toEqual(['~1.23 m', 1.23456, 0])
  })

  it('rule 8: parsing is units.parse, so an explicit unit and a leading ~ are accepted', () => {
    const { el } = length()
    commit(el, '~12 mm')
    expect(el.meters).toBeCloseTo(0.012, 12)
    expect(el.value).toBe('~0.01 m')
  })

  it('rule 9: input fires while typing and meters does not change', () => {
    const { el, outer, changes } = length('meters="1"')
    const inputs = heard(outer, 'input', (t) => [t.value, t.meters])
    focus(el)
    type(el, '2')
    type(el, '23')
    expect(inputs.reads).toEqual([
      ['2', 1],
      ['23', 1],
    ])
    expect(changes.count()).toBe(0)
  })

  it('rule 10: a units change re-formats a field without focus at once, from meters, with no event', () => {
    const { el, outer, changes } = length('meters="1.5"')
    const inputs = heard(outer, 'input')
    switchUnits('mm')
    expect([el.value, el.meters]).toEqual(['1500.00 mm', 1.5])
    expect([changes.count(), inputs.count()]).toEqual([0, 0])
  })

  it('rule 10: a focused field keeps its text until its next commit or Escape', () => {
    const { el } = length('meters="1.5"')
    focus(el)
    switchUnits('mm')
    expect(text(el)).toBe('1.50 m')
    blur(el)
    expect([text(el), el.meters]).toEqual(['1500.00 mm', 1.5])
    focus(el)
    switchUnits('m')
    escape(el)
    expect(text(el)).toBe('1.50 m')
    focus(el)
    switchUnits('mm')
    type(el, '2 m')
    enter(el)
    expect([text(el), el.meters]).toEqual(['2000.00 mm', 2])
  })

  it('rule 10: a removed field leaves no units listener behind, and one put back follows again', () => {
    const before = changes.size
    const { el, outer } = length('meters="1"')
    el.remove()
    expect(changes.size).toBe(before)
    switchUnits('mm')
    outer.appendChild(el)
    expect(el.value).toBe('1000.00 mm')
  })

  it('has the field rules: label and parts, readonly fires nothing', () => {
    const { el, outer } = length('label="Width" meters="1" readonly')
    expect(part(el, 'label').textContent).toBe('Width')
    expect(part(el, 'input')).not.toBeNull()
    expect(part(el, 'message')).not.toBeNull()
    const events = [heard(outer, 'input'), heard(outer, 'change')]
    focus(el)
    enter(el)
    blur(el)
    expect(events.map((e) => e.count())).toEqual([0, 0])
  })

  it('reflects min, max and required, and meters reads null for an unparsable attribute', () => {
    const { el } = length()
    expect([el.min, el.max, el.required]).toEqual([null, null, false])
    el.min = 1
    el.max = 2
    el.required = true
    expect([el.getAttribute('min'), el.getAttribute('max'), el.hasAttribute('required')]).toEqual(['1', '2', true])
    el.setAttribute('meters', 'oops')
    expect(el.meters).toBeNull()
  })
})
