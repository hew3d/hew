/**
 * The shared table of cases for a tool's retype window that ENDED
 * (docs/design/lost-actions.md D35 to D41 and Fable's ruling Q1): a write that
 * is not the tool's own ends the window, the typed keys then land in a red
 * buffer with `RetypeEnded` and the tool's own sentence, and nothing is undone,
 * committed or toasted. Imported by every tool's test file, which supplies only
 * what differs: how to build the tool and open its window (`make`), which
 * message it shows, and one sample of its own buffer grammar.
 *
 * It is a plain module, not a `.test.ts`, so vitest does not run it by itself.
 * tools/PushPullTool.test.ts carries the first, hand-written version of the same
 * cases; this table is those cases for the other 17 users.
 *
 * Adding a tool = one `describeEndedWindow({...})` call in its test file. Each
 * tool needs:
 *  1. `make()`: build the tool with a history that can be moved from outside
 *     (see `shiftableHistory`), run the gesture that commits and leaves the
 *     retype window OPEN, clear the measurement spy, and return the fixture.
 *  2. `message`: the exact sentence from design section 6.
 *  3. `retypeValue`: a text that is a valid retype for the tool (typed, then
 *     Enter, it undoes and re-commits).
 *  4. `bufferKey`: a key that is NOT a digit but that the tool's own grammar
 *     takes once the buffer is non-empty (the `m` of `50mm`, the `s` of `6s`),
 *     with `bufferText` a text that uses it.
 */

import { beforeEach, describe, it, expect, vi } from 'vitest'
import type { Tool } from '../tools/types'
import { requiresPreview } from './requiresPreview'

type Mock = ReturnType<typeof vi.fn>

export interface EndedFixture {
  tool: Tool
  /** The measurement callback the tool was built with. */
  onMeasurement: Mock
  onToast: Mock
  /** The tool's commit callback, when it has one (the notice D36 says arrives
   *  inside a commit is simulated through it). */
  onCommit: Mock
  /** Someone else wrote: the history generation moves and nothing is undone. */
  foreignWrite(): void
  /** A write that was opened and then aborted or cancelled: the history
   *  generation ends where it began (D40). */
  abortedWrite(): void
  /** How many times the tool called `scene_undo` since `make()`. */
  undos(): number
  /** The tool's own pointer press that starts something new (a click on
   *  nothing in particular). It must end the ended state. */
  press(): void
}

export interface EndedSpec {
  /** The tool's name as the menu spells it, for the describe title. */
  name: string
  /** `RetypeEnded` reason, section 6, verbatim. */
  message: string
  make(): EndedFixture
  /** A valid retype: typed and Enter, the tool redoes its commit. */
  retypeValue: string
  /** A key the tool's own grammar accepts after a digit that is not a digit
   *  or `-` or `.`; null for a tool whose buffer takes nothing else (Rotate,
   *  Protractor: plain numbers only). */
  bufferKey: string | null
  /** Text using it, for example `5mm`. Its first character is a digit. */
  bufferText: string
  /** What the box shows for `bufferKey`, where that is not the key itself (a
   *  rectangle's comma reads `×`). */
  bufferShown?: string
  /** The Preview feature id a real retype of this tool needs (Follow Me's
   *  twist), so the production run skips the whole table (the window never opens without it). */
  retypeFeature?: string
  /** True for a tool that is mid-gesture while its window is open and so owns
   *  the keyboard whatever the buffer holds (Line's chain): the "not captured
   *  with an empty buffer" assertions are skipped for it. */
  capturesWhileDrawing?: boolean
}

export const key = (k: string): KeyboardEvent =>
  ({ key: k, repeat: false, ctrlKey: false, metaKey: false, altKey: false, shiftKey: false, preventDefault: () => { /* no-op */ } }) as unknown as KeyboardEvent

export const typeKeys = (tool: Tool, text: string): void => {
  for (const ch of text) tool.onKey(key(ch))
}

/** Add an offset to a scene's `history_generation`, so a test can move it as
 *  another writer would and put it back, without knowing how the stub counts. */
export function shiftableHistory(scene: object): { foreignWrite(): void; abortedWrite(): void } {
  const s = scene as { history_generation: () => bigint }
  const original = s.history_generation.bind(scene)
  let shift = 0n
  s.history_generation = vi.fn(() => original() + shift)
  return {
    foreignWrite: () => { shift += 1000n },
    abortedWrite: () => { shift += 1000n; shift -= 1000n },
  }
}

/** The history surface the draw tools' retype windows use, laid over a base
 *  stub: a generation that moves when a draft ends, on undo and on redo, and
 *  the offset `shiftableHistory` adds. `undos()` counts `scene_undo` calls. */
export function draftHistoryScene<S extends object>(base: S): {
  scene: S
  undos(): number
  foreignWrite(): void
  abortedWrite(): void
} {
  const b = base as unknown as Record<string, unknown>
  let gen = 1n
  const baseEnd = b.draft_end as (...args: unknown[]) => unknown
  const scene = {
    ...b,
    history_generation: vi.fn(() => gen),
    draft_end: vi.fn((...args: unknown[]) => { const r = baseEnd(...args); gen += 1n; return r }),
    scene_undo: vi.fn(() => { gen += 1n; return { free: vi.fn() } }),
    scene_redo: vi.fn(() => { gen += 1n; return { free: vi.fn() } }),
  }
  const shift = shiftableHistory(scene)
  return {
    scene: scene as unknown as S,
    undos: () => scene.scene_undo.mock.calls.length,
    ...shift,
  }
}

export const lastText = (m: Mock): string | undefined => m.mock.calls.at(-1)?.[0]
export const lastBlocked = (m: Mock) => m.mock.calls.at(-1)?.[1]?.blocked
export const blockedCalls = (m: Mock) => m.mock.calls.filter((c) => c[1]?.blocked !== undefined)

export function describeEndedWindow(spec: EndedSpec): void {
  const ENDED = { code: 'RetypeEnded', reason: spec.message }
  /** Make the window open, then end it by a foreign write and the notice. */
  const ended = () => {
    const f = spec.make()
    f.foreignWrite()
    f.tool.onDocumentChanged!()
    f.onMeasurement.mockClear()
    return f
  }

  describe(`${spec.name} - the retype window ends when the model changes (lost-actions D35 to D41)`, () => {
    // Without the feature the tool never opens a window, so there is nothing to end.
    beforeEach((ctx) => {
      if (spec.retypeFeature !== undefined) requiresPreview(ctx, spec.retypeFeature)
    })

    it('the reason is the tool\'s own sentence from section 6', () => {
      expect(spec.message).toBe(`${spec.name} already finished. Click to start again.`)
    })

    it('another write: onDocumentChanged ends it with no key, and the box clears', () => {
      const f = spec.make()
      typeKeys(f.tool, '5')
      expect(lastText(f.onMeasurement)).toContain('5')
      f.foreignWrite()
      f.tool.onDocumentChanged!()
      expect(lastText(f.onMeasurement)).toBe('')
      expect(lastBlocked(f.onMeasurement)).toBeUndefined()
    })

    it('then a typed key shows red with RetypeEnded, Enter does nothing, nothing is undone or toasted', () => {
      const f = ended()
      expect(f.tool.capturesKey!('5')).toBe(true)
      typeKeys(f.tool, '50')
      expect(lastText(f.onMeasurement)).toContain('50')
      expect(lastBlocked(f.onMeasurement)).toEqual(ENDED)
      expect(f.onMeasurement.mock.calls.at(-1)?.[1]?.frozen).toBeFalsy()
      const commits = f.onCommit.mock.calls.length
      f.tool.onKey(key('Enter'))
      expect(lastText(f.onMeasurement)).toContain('50')
      expect(lastBlocked(f.onMeasurement)).toEqual(ENDED)
      expect(f.undos()).toBe(0)
      expect(f.onCommit.mock.calls.length).toBe(commits)
      expect(f.onToast).not.toHaveBeenCalled()
    })

    it('is found at key time when nothing told the tool (D37 a): red, no undo, no toast', () => {
      const f = spec.make()
      f.foreignWrite()
      expect(f.tool.capturesKey!('7')).toBe(true)
      typeKeys(f.tool, '7')
      expect(lastText(f.onMeasurement)).toContain('7')
      expect(lastBlocked(f.onMeasurement)).toEqual(ENDED)
      expect(f.undos()).toBe(0)
      expect(f.onToast).not.toHaveBeenCalled()
    })

    it('a value half typed when the model changed is never applied or toasted at Enter', () => {
      const f = spec.make()
      const commits = f.onCommit.mock.calls.length
      typeKeys(f.tool, spec.retypeValue)
      f.foreignWrite()
      f.tool.onKey(key('Enter'))
      expect(f.undos()).toBe(0)
      expect(f.onCommit.mock.calls.length).toBe(commits)
      expect(f.onToast).not.toHaveBeenCalled()
    })

    it('a stale value is never replaced by a stale toast (the retype stale message is gone)', () => {
      const f = spec.make()
      f.foreignWrite()
      typeKeys(f.tool, spec.retypeValue)
      f.tool.onKey(key('Enter'))
      expect(f.onToast).not.toHaveBeenCalled()
      expect(lastBlocked(f.onMeasurement)).toEqual(ENDED)
    })

    it('endRetype, the host disarm for Undo, Redo and deletes, ends it (D38)', () => {
      const f = spec.make()
      typeKeys(f.tool, '5')
      f.tool.endRetype!()
      expect(lastText(f.onMeasurement)).toBe('')
      expect(lastBlocked(f.onMeasurement)).toBeUndefined()
      typeKeys(f.tool, '20')
      expect(lastText(f.onMeasurement)).toContain('20')
      expect(lastBlocked(f.onMeasurement)).toEqual(ENDED)
      expect(f.undos()).toBe(0)
      expect(f.onToast).not.toHaveBeenCalled()
    })

    it('digits 1 to 6 are the tool\'s while ended, so they join the buffer (D39)', () => {
      const f = spec.make()
      f.tool.endRetype!()
      for (const k of ['1', '2', '3', '4', '5', '6']) expect(f.tool.capturesKey!(k), k).toBe(true)
      typeKeys(f.tool, '123456')
      expect(lastText(f.onMeasurement)).toContain('123456')
      expect(lastBlocked(f.onMeasurement)).toEqual(ENDED)
    })

    it('Backspace edits the red buffer; empty hides the box', () => {
      const f = spec.make()
      f.tool.endRetype!()
      typeKeys(f.tool, '50')
      expect(f.tool.capturesKey!('Backspace')).toBe(true)
      f.tool.onKey(key('Backspace'))
      expect(lastText(f.onMeasurement)).toContain('5')
      expect(lastText(f.onMeasurement)).not.toContain('50')
      expect(lastBlocked(f.onMeasurement)).toEqual(ENDED)
      f.tool.onKey(key('Backspace'))
      expect(lastText(f.onMeasurement)).toBe('')
      expect(lastBlocked(f.onMeasurement)).toBeUndefined()
    })

    it.each([
      ['Escape', (f: EndedFixture) => f.tool.onKey(key('Escape'))],
      ['a pointer press', (f: EndedFixture) => f.press()],
      ['cancel (a tool switch)', (f: EndedFixture) => f.tool.cancel?.()],
    ])('%s clears the ended entry', (_name, act) => {
      const f = spec.make()
      f.tool.endRetype!()
      typeKeys(f.tool, '50')
      expect(lastBlocked(f.onMeasurement)).toEqual(ENDED)
      act(f)
      expect(lastText(f.onMeasurement)).toBe('')
      expect(lastBlocked(f.onMeasurement)).toBeUndefined()
      // And a digit after it is no longer shown as ended.
      f.onMeasurement.mockClear()
      typeKeys(f.tool, '5')
      expect(blockedCalls(f.onMeasurement)).toEqual([])
    })

    it('Escape leaves ended even with nothing typed', () => {
      const f = spec.make()
      f.tool.endRetype!()
      f.tool.onKey(key('Escape'))
      f.onMeasurement.mockClear()
      typeKeys(f.tool, '5')
      expect(blockedCalls(f.onMeasurement)).toEqual([])
    })

    it('the tool\'s own commit and retypes do not end it, though each tells it the document changed (D36)', () => {
      const f = spec.make()
      f.onCommit.mockImplementation(() => f.tool.onDocumentChanged!())
      typeKeys(f.tool, spec.retypeValue)
      f.tool.onKey(key('Enter'))
      typeKeys(f.tool, spec.retypeValue)
      f.tool.onKey(key('Enter'))
      expect(f.undos()).toBe(2)
      expect(blockedCalls(f.onMeasurement)).toEqual([])
      f.onMeasurement.mockClear()
      typeKeys(f.tool, '5')
      expect(lastText(f.onMeasurement)).toContain('5')
      expect(lastBlocked(f.onMeasurement)).toBeUndefined()
    })

    it('a cancelled or failed command rewinds the generation: the window stays open (D40)', () => {
      const f = spec.make()
      f.abortedWrite()
      f.tool.onDocumentChanged!()
      f.onMeasurement.mockClear()
      typeKeys(f.tool, '5')
      expect(lastText(f.onMeasurement)).toContain('5')
      expect(lastBlocked(f.onMeasurement)).toBeUndefined()
    })

    it('a document change that moved no history leaves it open (D40)', () => {
      const f = spec.make()
      typeKeys(f.tool, '3')
      f.tool.onDocumentChanged!()
      expect(lastText(f.onMeasurement)).toContain('3')
      expect(lastBlocked(f.onMeasurement)).toBeUndefined()
      f.tool.onKey(key('Backspace'))
      typeKeys(f.tool, spec.retypeValue)
      f.tool.onKey(key('Enter'))
      expect(f.undos()).toBe(1)
    })

    it('a tool whose window never opened is not disturbed by a change', () => {
      const f = spec.make()
      f.tool.cancel?.() // a tool switch: the window and anything ended are gone
      f.foreignWrite()
      f.tool.onDocumentChanged!()
      f.tool.endRetype!()
      f.onMeasurement.mockClear()
      f.tool.onDocumentChanged!()
      expect(blockedCalls(f.onMeasurement)).toEqual([])
    })

    describe('what the ended state captures (Q1: what the open window took, and nothing more)', () => {
      it('the tool\'s own buffer key, such as the m of 50mm, lands in the red buffer while it is non-empty', () => {
        if (spec.bufferKey === null) return
        const f = ended()
        typeKeys(f.tool, spec.bufferText.slice(0, 1))
        expect(f.tool.capturesKey!(spec.bufferKey)).toBe(true)
        typeKeys(f.tool, spec.bufferText.slice(1))
        expect(lastText(f.onMeasurement)).toContain(spec.bufferShown ?? spec.bufferKey)
        expect(lastBlocked(f.onMeasurement)).toEqual(ENDED)
      })

      it('with an empty buffer the letter is not captured, so a tool shortcut still works', () => {
        if (spec.capturesWhileDrawing || spec.bufferKey === null) return
        const f = ended()
        expect(f.tool.capturesKey!(spec.bufferKey)).toBe(false)
      })

      it('Space is never captured, with or without a buffer', () => {
        const f = ended()
        if (!spec.capturesWhileDrawing) expect(f.tool.capturesKey!(' ')).toBe(false)
        typeKeys(f.tool, '5')
        expect(f.tool.capturesKey!(' ')).toBe(false)
      })

      it('Backspace, Enter and Escape are the tool\'s only while the buffer is non-empty; Delete is not captured with an empty buffer (it still deletes)', () => {
        const f = ended()
        if (!spec.capturesWhileDrawing) {
          for (const k of ['Backspace', 'Enter', 'Escape', 'Delete']) expect(f.tool.capturesKey!(k), k).toBe(false)
        }
        typeKeys(f.tool, '5')
        for (const k of ['Backspace', 'Enter', 'Escape']) expect(f.tool.capturesKey!(k), k).toBe(true)
      })
    })
  })
}

export interface EndedArrayFixture extends EndedFixture {
  /** The commit callback for an array resolved by `3x` (MoveTool, RotateTool
   *  `onArrayCommit`). */
  onArrayCommit: Mock
  /** How many times the tool asked the kernel to lay an array of copies. */
  copies(): number
}

export interface EndedArraySpec {
  name: string
  /** Section 6: "The copies are already placed. Click to start again." */
  message: string
  /** Build the tool, make one copy (Alt, then the commit) so the array window
   *  is armed, clear the measurement spy. */
  make(): EndedArrayFixture
}

/** The ended array window of Move and Rotate (D35, D41, Q1, and section 9 row
 *  30). It captures what the open array window took: `x`, `X`, `*`, `/`, the
 *  digits and the decimal marks to open, and with a non-empty buffer
 *  Backspace, Delete (as Backspace), Enter (nothing) and Escape (clear). */
export function describeEndedArrayWindow(spec: EndedArraySpec): void {
  const ENDED = { code: 'RetypeEnded', reason: spec.message }
  const ended = () => {
    const f = spec.make()
    f.foreignWrite()
    f.tool.onDocumentChanged!()
    f.onMeasurement.mockClear()
    return f
  }

  describe(`${spec.name} - the array window that ended (lost-actions D35, D41, Q1, row 30)`, () => {
    it('another write ends it: the box clears and nothing toasts', () => {
      const f = spec.make()
      typeKeys(f.tool, '3')
      f.foreignWrite()
      f.tool.onDocumentChanged!()
      expect(lastText(f.onMeasurement)).toBe('')
      expect(lastBlocked(f.onMeasurement)).toBeUndefined()
      expect(f.onToast).not.toHaveBeenCalled()
    })

    it('then 3x is captured and shown red as 3×; Enter changes nothing, undoes nothing, lays no copies, toasts nothing', () => {
      const f = ended()
      const copies = f.copies()
      typeKeys(f.tool, '3x')
      expect(lastText(f.onMeasurement)).toBe('3×')
      expect(lastBlocked(f.onMeasurement)).toEqual(ENDED)
      f.tool.onKey(key('Enter'))
      expect(lastText(f.onMeasurement)).toBe('3×')
      expect(lastBlocked(f.onMeasurement)).toEqual(ENDED)
      expect(f.undos()).toBe(0)
      expect(f.copies()).toBe(copies)
      expect(f.onToast).not.toHaveBeenCalled()
    })

    it('found at key time with no notice: the same red buffer, no undo, no toast', () => {
      const f = spec.make()
      f.foreignWrite()
      expect(f.tool.capturesKey!('3')).toBe(true)
      typeKeys(f.tool, '3x')
      expect(lastText(f.onMeasurement)).toBe('3×')
      expect(lastBlocked(f.onMeasurement)).toEqual(ENDED)
      expect(f.undos()).toBe(0)
      expect(f.onToast).not.toHaveBeenCalled()
    })

    it('the host disarm (endRetype) ends it too', () => {
      const f = spec.make()
      f.tool.endRetype!()
      typeKeys(f.tool, '3x')
      expect(lastBlocked(f.onMeasurement)).toEqual(ENDED)
      expect(f.undos()).toBe(0)
    })

    it.each(['x', 'X', '*', '/', '0', '9', '-', '.'])('%s opens the red buffer', (k) => {
      const f = ended()
      expect(f.tool.capturesKey!(k)).toBe(true)
      f.tool.onKey(key(k))
      expect(lastBlocked(f.onMeasurement)).toEqual(ENDED)
    })

    it('x types as ×, so x3 reads ×3', () => {
      const f = ended()
      typeKeys(f.tool, 'x3')
      expect(lastText(f.onMeasurement)).toBe('×3')
    })

    it('the comma is a decimal mark, so it opens the buffer as the point does', () => {
      const f = ended()
      expect(f.tool.capturesKey!(',')).toBe(true)
      typeKeys(f.tool, '3')
      expect(f.tool.capturesKey!(',')).toBe(true)
    })

    it('with an empty buffer Backspace, Delete, Enter and Escape are not captured (Delete still deletes the copies)', () => {
      const f = ended()
      for (const k of ['Backspace', 'Delete', 'Enter', 'Escape']) expect(f.tool.capturesKey!(k), k).toBe(false)
    })

    it('with a non-empty buffer they are, and Delete edits like Backspace', () => {
      const f = ended()
      typeKeys(f.tool, '3x')
      for (const k of ['Backspace', 'Delete', 'Enter', 'Escape']) expect(f.tool.capturesKey!(k), k).toBe(true)
      f.tool.onKey(key('Delete'))
      expect(lastText(f.onMeasurement)).toBe('3')
      f.tool.onKey(key('Backspace'))
      expect(lastText(f.onMeasurement)).toBe('')
      expect(lastBlocked(f.onMeasurement)).toBeUndefined()
    })

    it('Space is never captured, buffer or not', () => {
      const f = ended()
      expect(f.tool.capturesKey!(' ')).toBe(false)
      typeKeys(f.tool, '3x')
      expect(f.tool.capturesKey!(' ')).toBe(false)
    })

    it('Escape clears the red buffer and leaves ended; a pointer press does too', () => {
      for (const leave of [(f: EndedFixture) => f.tool.onKey(key('Escape')), (f: EndedFixture) => f.press()]) {
        const f = ended()
        typeKeys(f.tool, '3x')
        leave(f)
        expect(lastText(f.onMeasurement)).toBe('')
        expect(lastBlocked(f.onMeasurement)).toBeUndefined()
        f.onMeasurement.mockClear()
        typeKeys(f.tool, '3x')
        // What is typed now belongs to whatever the press started: nothing is
        // red, except where that is a live gesture that cannot use "3x", and
        // then only for the text itself, never for the window that ended.
        for (const [, o] of blockedCalls(f.onMeasurement)) {
          expect(o?.blocked).toEqual({ code: 'TypedValueUnused', reason: 'Can\'t read “3x”.' })
        }
      }
    })

    it('the tool\'s own array resolve does not end it, though each tells it the document changed (D36)', () => {
      const f = spec.make()
      const tell = () => f.tool.onDocumentChanged!()
      f.onCommit.mockImplementation(tell)
      f.onArrayCommit.mockImplementation(tell)
      typeKeys(f.tool, '3x')
      f.tool.onKey(key('Enter'))
      typeKeys(f.tool, '4x')
      f.tool.onKey(key('Enter'))
      expect(f.copies()).toBe(3)
      expect(blockedCalls(f.onMeasurement)).toEqual([])
    })

    it('a cancelled command that rewound the generation, or a change that moved no history, leaves it open (D40)', () => {
      const f = spec.make()
      f.abortedWrite()
      f.tool.onDocumentChanged!()
      typeKeys(f.tool, '3x')
      expect(lastBlocked(f.onMeasurement)).toBeUndefined()
      f.tool.onKey(key('Enter'))
      expect(f.copies()).toBe(2)
      expect(f.onToast).not.toHaveBeenCalled()
    })
  })
}
