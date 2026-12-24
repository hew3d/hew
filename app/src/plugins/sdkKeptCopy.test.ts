/**
 * The boot script's side of Copy (R54): Copy changes nothing, so it runs
 * with a field focused or with a range selected in the window, and a Copy
 * chord outside a field is left to the engine only on a range.
 */
import { describe, expect, it } from 'vitest'
import { copyChordKey, cutChordKey, editCommand } from '../../../sdk/plugin/src/pageEdits'

describe('R54: copy on a kept range', () => {
  it('runs with no field focused when the selection is a range', () => {
    const ran: string[] = []
    const run = editCommand((command) => ran.push(command), () => false, () => true, () => true)
    run('copy', () => undefined)
    expect(ran).toEqual(['copy'])
  })

  it('does nothing with no field focused and no range', () => {
    const ran: string[] = []
    const run = editCommand((command) => ran.push(command), () => false, () => false, () => false)
    run('copy', () => undefined)
    expect(ran).toEqual([])
  })

  it('keeps the field gate for every other command, range or not', () => {
    const ran: string[] = []
    const run = editCommand((command) => ran.push(command), () => false, () => false, () => true)
    for (const name of ['cut', 'paste', 'delete', 'undo', 'redo', 'select_all']) run(name, () => 'X')
    expect(ran).toEqual([])
  })

  it('runs copy in a field whatever the range', () => {
    const ran: string[] = []
    const run = editCommand((command) => ran.push(command), () => true, () => false, () => false)
    run('copy', () => undefined)
    expect(ran).toEqual(['copy'])
  })

  it('leaves a Copy chord to the engine only as C without Alt', () => {
    expect(copyChordKey('c', false)).toBe(true)
    expect(copyChordKey('C', false)).toBe(true)
    expect(copyChordKey('c', true)).toBe(false)
    for (const key of ['v', 'x', 'a', 'Enter']) expect(copyChordKey(key, false), key).toBe(false)
  })
})

describe('R55: the Cut chord', () => {
  it('is X without Alt or Shift', () => {
    expect(cutChordKey('x', false, false)).toBe(true)
    expect(cutChordKey('X', false, false)).toBe(true)
    expect(cutChordKey('x', true, false)).toBe(false)
    expect(cutChordKey('X', false, true)).toBe(false)
    for (const key of ['c', 'v', 'Delete']) expect(cutChordKey(key, false, false), key).toBe(false)
  })
})
