// @vitest-environment jsdom
/**
 * What a plugin window takes for a control, which keeps Delete, Backspace and
 * Cut from Hew while it has the focus (`control.ts`, CB-RULINGS R55): a row
 * for each entry of the list and for each thing it leaves out.
 */

import { beforeEach, describe, expect, it } from 'vitest'
import { requiresPreview } from '../test/requiresPreview'
import { controls, focusStates } from '../../../sdk/plugin/src/control'
import { textTaker } from '../../../sdk/plugin/src/pressFocus'

// jsdom has no `isContentEditable`: the attribute stands in for it.
const editable = (node: unknown): boolean =>
  node instanceof HTMLElement && (/^(input|textarea|select)$/.test(node.localName) || node.getAttribute('contenteditable') === 'true')
const isControl = controls(window, editable)

const ROLES = [
  'button', 'link', 'checkbox', 'radio', 'switch', 'slider', 'spinbutton', 'combobox', 'listbox', 'option', 'menu', 'menubar',
  'menuitem', 'menuitemcheckbox', 'menuitemradio', 'tab', 'tablist', 'tree', 'treeitem', 'grid', 'gridcell', 'row',
]
const KEYLESS = ['button', 'checkbox', 'radio', 'range', 'color', 'file', 'submit', 'reset', 'image']

const CONTROLS = [
  '<button>x</button>',
  '<button tabindex="-1">x</button>',
  '<a href="#x">x</a>',
  '<svg xmlns="http://www.w3.org/2000/svg"><a href="#x"></a></svg>',
  '<svg xmlns="http://www.w3.org/2000/svg"><a xlink:href="#x"></a></svg>',
  '<map><area href="#x"></map>',
  '<details><summary>x</summary></details>',
  '<select></select>',
  ...KEYLESS.map((type) => `<input type="${type}">`),
  '<hew-button></hew-button>',
  '<hew-button tabindex="-1"></hew-button>',
  ...ROLES.map((role) => `<div role="${role}" tabindex="-1"></div>`),
  '<div role="  OPTION presentation" tabindex="-1"></div>',
  '<div tabindex="0"></div>',
  '<div tabindex=" 3"></div>',
  '<my-list tabindex="0"></my-list>',
]

const NOT_CONTROLS = [
  '<div tabindex="-1"></div>',
  '<section tabindex="-1"></section>',
  '<my-panel tabindex="-1"></my-panel>',
  '<my-panel></my-panel>',
  '<div tabindex="x"></div>',
  '<div tabindex=""></div>',
  '<a tabindex="-1">x</a>',
  '<svg xmlns="http://www.w3.org/2000/svg"><a tabindex="-1"></a></svg>',
  '<map><area tabindex="-1"></map>',
  '<div role="group" tabindex="-1"></div>',
  '<div role="dialog" tabindex="-1"></div>',
  '<div role="presentation button" tabindex="-1"></div>',
  '<div role="buttons" tabindex="-1"></div>',
  '<div role="" tabindex="-1"></div>',
  '<input>',
  '<input type="number">',
  '<input role="combobox">',
  '<textarea></textarea>',
  '<div contenteditable="true" tabindex="0" role="listbox"></div>',
]

/** The innermost element of the markup, which is the one the row is about. */
const make = (html: string): Element => {
  document.body.innerHTML = html
  let el = document.body.firstElementChild!
  while (el.firstElementChild !== null) el = el.firstElementChild
  return el
}

describe('what counts as a control of a plugin window (R55)', () => {
  beforeEach((ctx) => requiresPreview(ctx, 'plugins'))

  it.each(CONTROLS)('a control: %s', (html) => expect(isControl(make(html))).toBe(true))
  it.each(NOT_CONTROLS)('not a control: %s', (html) => expect(isControl(make(html))).toBe(false))
  it('nothing, the body and the root are not controls, whatever they are marked with', () => {
    document.body.setAttribute('tabindex', '0')
    document.documentElement.setAttribute('role', 'grid')
    try {
      expect([null, document.body, document.documentElement].map(isControl)).toEqual([false, false, false])
    } finally {
      document.body.removeAttribute('tabindex')
      document.documentElement.removeAttribute('role')
    }
  })
})

describe('what counts as a text field of a plugin window (R56)', () => {
  beforeEach((ctx) => requiresPreview(ctx, 'plugins'))

  const takesText = textTaker(window, editable)
  const stateOf = focusStates(window, editable)
  const TYPED = ['text', 'search', 'number', 'email', 'password', 'url', 'tel', 'date', 'time', 'month', 'week', 'datetime-local', 'nonsense']

  it.each(TYPED)('an input of type %s is one, and is reported as one', (type) => {
    const el = make(`<input type="${type}">`)
    expect(takesText(el)).toBe(true)
    expect(stateOf(el)).toEqual({ editable: true, control: false })
  })
  it.each(['<textarea></textarea>', '<div contenteditable="true"></div>'])('%s is one, and is reported as one', (html) => {
    const el = make(html)
    expect(takesText(el)).toBe(true)
    expect(stateOf(el)).toEqual({ editable: true, control: false })
  })
  it.each([...KEYLESS.map((type) => `<input type="${type}">`), '<select></select>', '<button>x</button>'])('%s is not one, and is reported as a control', (html) => {
    const el = make(html)
    expect(takesText(el)).toBe(false)
    expect(stateOf(el)).toEqual({ editable: false, control: true })
  })
  it('reports neither with nothing focused, nor for a panel', () => {
    for (const el of [null, document.body, make('<div tabindex="-1"></div>')]) expect(stateOf(el)).toEqual({ editable: false, control: false })
  })
})
