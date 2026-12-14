/**
 * Lost actions D28: on the macOS desktop a chord the native menu carries is
 * left to its item. A greyed item runs nothing, so while a plugin holds the
 * document the keymap treats a blocked command's native chord as absent and
 * resolves it in the page, where the attempt pulses.
 */
import { afterEach, beforeAll, describe, expect, it } from 'vitest'
import { setBusy } from '../api/busyState'
import { busyBlocks } from '../busy/commandClass'
import { buildKeymap } from './keymap'
import { defaultBindings } from './defaults'
import { resolveKeydown } from './dispatch'
import { dispatchContext } from './useKeymap'
import { JS_FIRST, nativeChord, startNativeMenuSync } from './nativeMenu'
import { parseChord } from './chord'

const keymap = buildKeymap(defaultBindings({ isMac: true, isDesktop: true }), {}, true)
const bindings = keymap.bindings

/** A real keydown's fields for a chord such as `Shift+Meta+S`. */
function press(chord: string) {
  const c = parseChord(chord, true)!
  const parts = chord.split('+')
  const name = chord.endsWith('++') ? '+' : parts[parts.length - 1]
  const code = /^[A-Z]$/.test(name) ? `Key${name}` : /^[0-9]$/.test(name) ? `Digit${name}` : name === ',' ? 'Comma' : name
  expect(c, `unreadable chord ${chord}`).not.toBeNull()
  return {
    key: name.length === 1 ? name.toLowerCase() : name,
    code,
    keyCode: 0,
    isComposing: false,
    metaKey: parts.includes('Meta'),
    shiftKey: parts.includes('Shift'),
    altKey: parts.includes('Alt'),
    ctrlKey: parts.includes('Ctrl'),
    target: null,
  }
}

const resolve = (chord: string) =>
  resolveKeydown(press(chord), {
    ...dispatchContext({ isMac: true, nativeMenu: true, run: () => {} }),
    commandForChord: (c) => keymap.byChord.get(c),
  })

/** Commands whose default chord the native item carries. */
let carried: { id: string; chord: string }[] = []

beforeAll(() => {
  startNativeMenuSync({
    isMac: true,
    defaults: bindings,
    current: () => bindings,
    subscribe: () => () => {},
    invoke: async (a) => Object.keys(a).filter((id) => a[id] !== null),
  })
  carried = Object.keys(bindings)
    .filter((id) => !JS_FIRST.has(id))
    .flatMap((id) => {
      const chord = nativeChord(id)
      return chord !== null && keymap.byChord.get(chord) === id ? [{ id, chord }] : []
    })
})

afterEach(() => setBusy(null))

const busy = () => setBusy({ plugin: 'p', pluginName: 'P', label: 'Hold', startedAt: 0, cancel: () => {} })

describe('native chords while busy (D28)', () => {
  const blocked = () => carried.filter((c) => busyBlocks(c.id, true))
  const live = () => carried.filter((c) => !busyBlocks(c.id, true))

  it('has both blocked and live commands with native chords to check', () => {
    expect(blocked().map((c) => c.id)).toEqual(expect.arrayContaining(['new', 'open', 'save', 'edit-group']))
    expect(live().length).toBeGreaterThan(0)
  })

  it('leaves every chord to the menu while free', () => {
    expect(carried.map((c) => resolve(c.chord).kind)).toEqual(carried.map(() => 'ignore'))
  })

  it('resolves every blocked command in the page while busy', () => {
    busy()
    expect(blocked().map((c) => resolve(c.chord))).toEqual(blocked().map((c) => ({ kind: 'run', id: c.id })))
  })

  it('leaves the live ones to the menu while busy', () => {
    busy()
    expect(live().map((c) => resolve(c.chord))).toEqual(live().map(() => ({ kind: 'ignore' })))
  })

  it('gives the chords back to the menu when busy ends', () => {
    busy()
    setBusy(null)
    expect(carried.map((c) => resolve(c.chord).kind)).toEqual(carried.map(() => 'ignore'))
  })
})
