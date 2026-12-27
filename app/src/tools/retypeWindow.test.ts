import { describe, it, expect, vi } from 'vitest'
import { EndedEntry, RetypeWindow, idleRetypeCapturesKey } from './retypeWindow'

/** A history stand-in: the generation moves on every recorded action, undo,
 *  and redo, like the kernel's; `record()` is "the tool committed something". */
function makeScene() {
  let gen = 1n
  const scene = {
    history_generation: vi.fn(() => gen),
    scene_undo: vi.fn(() => { gen += 1n; return { free: vi.fn() } }),
    scene_redo: vi.fn(() => { gen += 1n; return { free: vi.fn() } }),
    record: () => { gen += 1n },
  }
  return scene
}

type Spec = { size: number }

describe('RetypeWindow', () => {
  it('starts closed; arm opens it on the current generation', () => {
    const scene = makeScene()
    const w = new RetypeWindow<Spec>(scene)
    expect(w.isOpen).toBe(false)
    expect(w.spec).toBe(null)
    w.arm({ size: 1 })
    expect(w.isOpen).toBe(true)
    expect(w.spec).toEqual({ size: 1 })
    w.close()
    expect(w.isOpen).toBe(false)
  })

  it('armFrom with a zero generation delta leaves the window closed (nothing was recorded)', () => {
    const scene = makeScene()
    const w = new RetypeWindow<Spec>(scene)
    const before = scene.history_generation()
    w.armFrom({ size: 1 }, before)
    expect(w.isOpen).toBe(false)
    expect(w.status()).toBe('none')
    expect(w.apply(() => true, () => true, (s) => s)).toBe('closed')
    expect(scene.scene_undo).not.toHaveBeenCalled()
  })

  it('armFrom with a zero delta also closes a window that was open', () => {
    const scene = makeScene()
    const w = new RetypeWindow<Spec>(scene)
    w.arm({ size: 1 })
    w.armFrom({ size: 2 }, scene.history_generation())
    expect(w.isOpen).toBe(false)
  })

  it('armFrom after a recorded step opens it', () => {
    const scene = makeScene()
    const w = new RetypeWindow<Spec>(scene)
    const before = scene.history_generation()
    scene.record()
    w.armFrom({ size: 1 }, before)
    expect(w.isOpen).toBe(true)
  })

  it('a window armed on a recorded step goes stale when the undo depth moves without a generation change', () => {
    let gen = 1n
    let depth = 3
    const scene = {
      history_generation: vi.fn(() => gen),
      undo_depth: vi.fn(() => depth),
      scene_undo: vi.fn(() => { gen += 1n; depth -= 1; return { free: vi.fn() } }),
      scene_redo: vi.fn(() => { gen += 1n; depth += 1; return { free: vi.fn() } }),
    }
    const w = new RetypeWindow<Spec>(scene)
    const before = scene.history_generation()
    gen += 1n; depth += 1
    w.armFrom({ size: 1 }, before)
    depth -= 1 // the stack no longer ends in the armed step
    expect(w.apply(() => true, () => true, (s) => s)).toBe('stale')
    expect(scene.scene_undo).not.toHaveBeenCalled()
  })

  it('apply on a closed window does nothing', () => {
    const scene = makeScene()
    const w = new RetypeWindow<Spec>(scene)
    const recommit = vi.fn(() => true)
    expect(w.apply(recommit, () => true, (s) => s)).toBe('closed')
    expect(recommit).not.toHaveBeenCalled()
    expect(scene.scene_undo).not.toHaveBeenCalled()
  })

  it('ok: one undo, the re-commit, and the window re-armed on the next spec at the new generation', () => {
    const scene = makeScene()
    const w = new RetypeWindow<Spec>(scene)
    w.arm({ size: 1 })
    const recommit = vi.fn((_s: Spec) => { scene.record(); return true })
    expect(w.apply(recommit, () => true, () => ({ size: 2 }))).toBe('ok')
    expect(scene.scene_undo).toHaveBeenCalledTimes(1)
    expect(recommit).toHaveBeenCalledWith({ size: 1 })
    expect(w.spec).toEqual({ size: 2 })
    // Re-armed at the CURRENT generation: a second apply goes through.
    expect(w.apply(recommit, () => true, () => ({ size: 3 }))).toBe('ok')
    expect(scene.scene_undo).toHaveBeenCalledTimes(2)
  })

  it('a bracketed re-commit counts as ONE step by undo depth, though the generation moved several times', () => {
    // The kernel's generation counts every push: a bracket's inner edits
    // plus the compound it drains them into. The depth moves by one.
    let gen = 1n
    let depth = 5
    const scene = {
      history_generation: vi.fn(() => gen),
      undo_depth: vi.fn(() => depth),
      scene_undo: vi.fn(() => { gen += 1n; depth -= 1; return { free: vi.fn() } }),
      scene_redo: vi.fn(() => { gen += 1n; depth += 1; return { free: vi.fn() } }),
    }
    const bracketed = () => { gen += 4n; depth += 1 }
    const w = new RetypeWindow<Spec>(scene)
    bracketed()
    w.arm({ size: 1 })
    const recommit = vi.fn((_s: Spec) => { bracketed(); return true })
    expect(w.apply(recommit, () => true, () => ({ size: 2 }))).toBe('ok')
    expect(w.apply(recommit, () => true, () => ({ size: 3 }))).toBe('ok')
    // Two retypes, one undo each: earlier history (depth 5) is untouched.
    expect(scene.scene_undo).toHaveBeenCalledTimes(2)
    expect(depth).toBe(6)
  })

  it('stale: an intervening recorded action ends the window and nothing is undone', () => {
    const scene = makeScene()
    const w = new RetypeWindow<Spec>(scene)
    w.arm({ size: 1 })
    scene.record()
    const recommit = vi.fn(() => true)
    expect(w.apply(recommit, () => true, (s) => s)).toBe('stale')
    expect(scene.scene_undo).not.toHaveBeenCalled()
    expect(recommit).not.toHaveBeenCalled()
    expect(w.isOpen).toBe(false)
    // The tool puts the typed text back into the ended buffer (D41).
    expect(w.status()).toBe('ended')
    expect(w.endedKey('5')).toBe('5')
  })

  it('failed with nothing recorded: a redo restores the original and the window stays open', () => {
    const scene = makeScene()
    const w = new RetypeWindow<Spec>(scene)
    w.arm({ size: 1 })
    const restore = vi.fn(() => true)
    expect(w.apply(() => false, restore, () => ({ size: 9 }))).toBe('failed')
    expect(scene.scene_undo).toHaveBeenCalledTimes(1)
    expect(scene.scene_redo).toHaveBeenCalledTimes(1)
    expect(restore).not.toHaveBeenCalled()
    expect(w.spec).toEqual({ size: 1 })
    expect(w.isOpen).toBe(true)
    // Re-stamped: a good retype now goes through.
    expect(w.apply(() => { scene.record(); return true }, restore, () => ({ size: 2 }))).toBe('ok')
  })

  it('failed with a PARTIAL step recorded: undo it and redraw the original — never a redo', () => {
    const scene = makeScene()
    const w = new RetypeWindow<Spec>(scene)
    w.arm({ size: 1 })
    const restore = vi.fn((_s: Spec) => { scene.record(); return true })
    // The refused re-commit still recorded something (a partial gesture).
    expect(w.apply(() => { scene.record(); return false }, restore, () => ({ size: 9 }))).toBe('failed')
    expect(scene.scene_undo).toHaveBeenCalledTimes(2)
    expect(scene.scene_redo).not.toHaveBeenCalled()
    expect(restore).toHaveBeenCalledWith({ size: 1 })
    expect(w.isOpen).toBe(true)
    expect(w.spec).toEqual({ size: 1 })
  })

  it('failed and the restore itself refused: the window closes', () => {
    const scene = makeScene()
    const w = new RetypeWindow<Spec>(scene)
    w.arm({ size: 1 })
    expect(w.apply(() => { scene.record(); return false }, () => false, (s) => s)).toBe('failed')
    expect(w.isOpen).toBe(false)
  })

  it('a throwing redo closes the window rather than leaving a stale stamp', () => {
    const scene = makeScene()
    scene.scene_redo.mockImplementation(() => { throw new Error('nothing to redo') })
    const w = new RetypeWindow<Spec>(scene)
    w.arm({ size: 1 })
    expect(w.apply(() => false, () => true, (s) => s)).toBe('failed')
    expect(w.isOpen).toBe(false)
  })
})

// Line holds a retraced segment (duplicate-draw-twin D6): the click recorded
// no step, yet a typed length must still replace that segment. `armHeld`
// opens the window with ZERO entries, so apply undoes nothing and re-commits.
describe('RetypeWindow — zero-entry arming (a held Line segment)', () => {
  it('armHeld opens the window without any history step behind it', () => {
    const scene = makeScene()
    const w = new RetypeWindow<Spec>(scene)
    w.armHeld({ size: 1 })
    expect(w.isOpen).toBe(true)
    expect(w.status()).toBe('open')
    expect(w.spec).toEqual({ size: 1 })
    // Nothing recorded since arming, so it is not stale.
    expect(w.isStale()).toBe(false)
  })

  it('apply on a held window undoes nothing and re-commits; the new step is then retractable', () => {
    const scene = makeScene()
    scene.record() // an earlier, unrelated step that must survive
    const w = new RetypeWindow<Spec>(scene)
    w.armHeld({ size: 1 })
    expect(w.apply(() => { scene.record(); return true }, () => true, () => ({ size: 2 }))).toBe('ok')
    expect(scene.scene_undo).not.toHaveBeenCalled()
    // The re-commit recorded one step, so the window now retracts one.
    expect(w.apply(() => { scene.record(); return true }, () => true, () => ({ size: 3 }))).toBe('ok')
    expect(scene.scene_undo).toHaveBeenCalledTimes(1)
  })

  it('retract on a held window undoes nothing', () => {
    const scene = makeScene()
    const w = new RetypeWindow<Spec>(scene)
    w.armHeld({ size: 1 })
    expect(w.retract()).toBe('ok')
    expect(scene.scene_undo).not.toHaveBeenCalled()
    expect(w.isOpen).toBe(false)
  })

  it('a refused re-commit from a held window undoes and redoes nothing', () => {
    const scene = makeScene()
    const w = new RetypeWindow<Spec>(scene)
    w.armHeld({ size: 1 })
    expect(w.apply(() => false, () => true, (s) => s)).toBe('failed')
    expect(scene.scene_undo).not.toHaveBeenCalled()
    expect(scene.scene_redo).not.toHaveBeenCalled()
  })

  it('a held window goes stale when anything records after it was armed', () => {
    const scene = makeScene()
    const w = new RetypeWindow<Spec>(scene)
    w.armHeld({ size: 1 })
    scene.record()
    expect(w.isStale()).toBe(true)
    expect(w.apply(() => true, () => true, (s) => s)).toBe('stale')
    expect(scene.scene_undo).not.toHaveBeenCalled()
  })

  it('armFrom with a zero delta still closes (only armHeld opens with no entries)', () => {
    const scene = makeScene()
    const w = new RetypeWindow<Spec>(scene)
    w.armFrom({ size: 1 }, scene.history_generation())
    expect(w.isOpen).toBe(false)
  })
})

describe('RetypeWindow — multi-step commits', () => {
  it('armFrom measures the entries from the generation before the commit; apply undoes that many', () => {
    const scene = makeScene()
    const w = new RetypeWindow<Spec>(scene)
    const g0 = scene.history_generation()
    scene.record(); scene.record() // a commit that recorded two steps
    w.armFrom({ size: 1 }, g0)
    expect(w.apply(() => { scene.record(); return true }, () => true, () => ({ size: 2 }))).toBe('ok')
    expect(scene.scene_undo).toHaveBeenCalledTimes(2)
    // The re-commit recorded ONE step, so the window now retracts one.
    expect(w.apply(() => { scene.record(); return true }, () => true, () => ({ size: 3 }))).toBe('ok')
    expect(scene.scene_undo).toHaveBeenCalledTimes(3)
  })

  it('a refused re-commit that recorded nothing redoes every retracted step', () => {
    const scene = makeScene()
    const w = new RetypeWindow<Spec>(scene)
    w.arm({ size: 1 }, 2)
    expect(w.apply(() => false, () => true, (s) => s)).toBe('failed')
    expect(scene.scene_undo).toHaveBeenCalledTimes(2)
    expect(scene.scene_redo).toHaveBeenCalledTimes(2)
    expect(w.isOpen).toBe(true)
  })

  it('a refused re-commit that recorded partial steps undoes exactly those, then restores', () => {
    const scene = makeScene()
    const w = new RetypeWindow<Spec>(scene)
    w.arm({ size: 1 }, 2)
    const restore = vi.fn((_s: Spec) => { scene.record(); scene.record(); return true })
    expect(w.apply(() => { scene.record(); scene.record(); scene.record(); return false }, restore, (s) => s)).toBe('failed')
    // 2 (retract) + 3 (the partial steps) undos, no redo, one restore.
    expect(scene.scene_undo).toHaveBeenCalledTimes(5)
    expect(scene.scene_redo).not.toHaveBeenCalled()
    expect(restore).toHaveBeenCalledTimes(1)
    // The restore recorded two steps: the window retracts two next time.
    expect(w.apply(() => { scene.record(); return true }, () => true, (s) => s)).toBe('ok')
    expect(scene.scene_undo).toHaveBeenCalledTimes(7)
  })
})

describe('RetypeWindow.retract', () => {
  it('undoes the committed steps and closes; stale when the generation moved', () => {
    const scene = makeScene()
    const w = new RetypeWindow<Spec>(scene)
    w.arm({ size: 1 }, 2)
    expect(w.retract()).toBe('ok')
    expect(scene.scene_undo).toHaveBeenCalledTimes(2)
    expect(w.isOpen).toBe(false)
    expect(w.retract()).toBe('closed')
    w.arm({ size: 1 })
    scene.record()
    expect(w.retract()).toBe('stale')
    expect(scene.scene_undo).toHaveBeenCalledTimes(2)
    expect(w.isOpen).toBe(false)
  })
})

describe('idleRetypeCapturesKey', () => {
  const grammar = (k: string) => k === '.' || k === 'm' || k === 'Backspace'

  it('a digit always opens the entry', () => {
    expect(idleRetypeCapturesKey('5', '', grammar)).toBe(true)
  })

  it('a leading minus or point opens the entry as well (a flipped or fractional value)', () => {
    expect(idleRetypeCapturesKey('-', '', grammar)).toBe(true)
    expect(idleRetypeCapturesKey('.', '', grammar)).toBe(true)
  })

  it('with an empty buffer nothing else is taken (letters keep their shortcuts, Space resets)', () => {
    for (const k of ['m', ' ', 'Enter', 'Backspace', 'p']) {
      expect(idleRetypeCapturesKey(k, '', grammar)).toBe(false)
    }
  })

  it('Space is never taken, buffer or not — it is the global reset-to-Select', () => {
    expect(idleRetypeCapturesKey(' ', '5', (k) => k === ' ')).toBe(false)
  })

  it('with something typed, Enter and the tool grammar follow; other keys still fall through', () => {
    expect(idleRetypeCapturesKey('Enter', '5', grammar)).toBe(true)
    expect(idleRetypeCapturesKey('m', '5', grammar)).toBe(true)
    expect(idleRetypeCapturesKey('.', '5', grammar)).toBe(true)
    expect(idleRetypeCapturesKey('p', '5', grammar)).toBe(false)
    expect(idleRetypeCapturesKey('q', '5', grammar)).toBe(false)
  })
})

describe('RetypeWindow — refusal rollback by generation', () => {
  /** A history that also reports its stack depth. */
  function makeDepthScene() {
    let gen = 1n
    let depth = 0
    return {
      history_generation: () => gen,
      undo_depth: () => depth,
      scene_undo: vi.fn(() => { gen += 1n; depth -= 1; return { free: vi.fn() } }),
      scene_redo: vi.fn(() => { gen += 1n; depth += 1; return { free: vi.fn() } }),
      record: () => { gen += 1n; depth += 1 },
    }
  }

  it('a refusal that never moved the generation redoes the retracted steps', () => {
    const scene = makeDepthScene()
    scene.record()
    const w = new RetypeWindow<Spec>(scene)
    w.arm({ size: 1 })
    expect(w.apply(() => false, () => true, (s) => s)).toBe('failed')
    expect(scene.scene_redo).toHaveBeenCalledTimes(1)
    expect(scene.undo_depth()).toBe(1)
    expect(w.isOpen).toBe(true)
  })

  it('a refusal that recorded (net) steps retracts exactly those, then restores', () => {
    const scene = makeDepthScene()
    scene.record()
    const w = new RetypeWindow<Spec>(scene)
    w.arm({ size: 1 })
    const restore = vi.fn(() => { scene.record(); return true })
    expect(w.apply(() => { scene.record(); return false }, restore, (s) => s)).toBe('failed')
    expect(restore).toHaveBeenCalledTimes(1)
    expect(scene.undo_depth()).toBe(1)
  })
})

// docs/design/lost-actions.md D35, D36: the ended state.
describe('RetypeWindow status', () => {
  it('starts none; arm and armFrom open it; close leaves none', () => {
    const scene = makeScene()
    const w = new RetypeWindow<Spec>(scene)
    expect(w.status()).toBe('none')
    w.arm({ size: 1 })
    expect(w.status()).toBe('open')
    w.close()
    expect(w.status()).toBe('none')
    const g0 = scene.history_generation()
    scene.record()
    w.armFrom({ size: 1 }, g0)
    expect(w.status()).toBe('open')
  })

  it('isStale is true only for an open window whose generation moved', () => {
    const scene = makeScene()
    const w = new RetypeWindow<Spec>(scene)
    expect(w.isStale()).toBe(false)
    w.arm({ size: 1 })
    expect(w.isStale()).toBe(false)
    scene.record()
    expect(w.isStale()).toBe(true)
    // Asking does not change anything.
    expect(w.status()).toBe('open')
    w.end()
    expect(w.isStale()).toBe(false)
    w.reset()
    expect(w.isStale()).toBe(false)
  })

  it('check ends an open stale window once, and answers whether it changed', () => {
    const scene = makeScene()
    const w = new RetypeWindow<Spec>(scene)
    expect(w.check()).toBe(false)
    w.arm({ size: 1 })
    expect(w.check()).toBe(false)
    expect(w.status()).toBe('open')
    scene.record()
    expect(w.check()).toBe(true)
    expect(w.status()).toBe('ended')
    expect(w.isOpen).toBe(false)
    expect(w.check()).toBe(false)
    expect(w.status()).toBe('ended')
  })

  it('an ended window cannot be retyped or retracted', () => {
    const scene = makeScene()
    const w = new RetypeWindow<Spec>(scene)
    w.arm({ size: 1 })
    w.end()
    const recommit = vi.fn(() => true)
    expect(w.apply(recommit, () => true, (s) => s)).not.toBe('ok')
    expect(w.retract()).not.toBe('ok')
    expect(recommit).not.toHaveBeenCalled()
    expect(scene.scene_undo).not.toHaveBeenCalled()
  })

  it('end moves open to ended and leaves the others; reset goes to none from anywhere', () => {
    const scene = makeScene()
    const w = new RetypeWindow<Spec>(scene)
    w.end()
    expect(w.status()).toBe('none')
    w.arm({ size: 1 })
    w.end()
    expect(w.status()).toBe('ended')
    w.end()
    expect(w.status()).toBe('ended')
    w.reset()
    expect(w.status()).toBe('none')
    w.arm({ size: 1 })
    w.reset()
    expect(w.status()).toBe('none')
    expect(w.isOpen).toBe(false)
  })
})

describe('RetypeWindow.ownWrite (D36)', () => {
  it('check is false while the tool writes, and the return value passes through', () => {
    const scene = makeScene()
    const w = new RetypeWindow<Spec>(scene)
    w.arm({ size: 1 })
    const answer = w.ownWrite(() => {
      scene.record()
      expect(w.check()).toBe(false)
      expect(w.status()).toBe('open')
      w.arm({ size: 2 })
      return 7
    })
    expect(answer).toBe(7)
    expect(w.check()).toBe(false)
    expect(w.status()).toBe('open')
  })

  it('nests, and a write left unarmed is found after the outermost returns', () => {
    const scene = makeScene()
    const w = new RetypeWindow<Spec>(scene)
    w.arm({ size: 1 })
    w.ownWrite(() => {
      w.ownWrite(() => {})
      scene.record()
      expect(w.check()).toBe(false)
    })
    expect(w.check()).toBe(true)
    expect(w.status()).toBe('ended')
  })

  it('a throwing write does not leave check switched off', () => {
    const scene = makeScene()
    const w = new RetypeWindow<Spec>(scene)
    w.arm({ size: 1 })
    expect(() => w.ownWrite(() => { throw new Error('boom') })).toThrow('boom')
    scene.record()
    expect(w.check()).toBe(true)
  })

  it('apply runs inside it: a check made by the re-commit or restore does not end the window', () => {
    const scene = makeScene()
    const w = new RetypeWindow<Spec>(scene)
    w.arm({ size: 1 })
    const seen: boolean[] = []
    const write = () => { scene.record(); seen.push(w.check()); return true }
    expect(w.apply(write, write, () => ({ size: 2 }))).toBe('ok')
    // A refused re-commit that recorded something, then the restore.
    expect(w.apply(() => { write(); return false }, write, (s) => s)).toBe('failed')
    expect(seen).toEqual([false, false, false])
    expect(w.status()).toBe('open')
  })

  it('retract runs inside it', () => {
    const scene = makeScene()
    const w = new RetypeWindow<Spec>(scene)
    const seen: boolean[] = []
    scene.scene_undo.mockImplementation(() => {
      scene.record()
      seen.push(w.check())
      return { free: vi.fn() }
    })
    w.arm({ size: 1 })
    expect(w.retract()).toBe('ok')
    expect(seen).toEqual([false])
    expect(w.status()).toBe('none')
  })
})

describe.each([
  ['RetypeWindow', () => {
    const w = new RetypeWindow<Spec>(makeScene())
    return { w, arm: () => w.arm({ size: 1 }), armFrom: () => w.armFrom({ size: 1 }, 0n) }
  }],
  ['EndedEntry', () => {
    const w = new EndedEntry()
    return { w, arm: () => w.arm(), armFrom: () => w.arm() }
  }],
] as const)('%s: the ended buffer (D35, D39)', (_name, make) => {
  const ended = () => {
    const k = make()
    k.arm()
    k.w.end()
    return k
  }

  it('captures digits, minus and point; the editing keys only once something is typed', () => {
    const { w } = ended()
    for (const k of ['0', '1', '2', '3', '4', '5', '6', '7', '8', '9', '-', '.']) {
      expect(w.endedCaptures(k), k).toBe(true)
    }
    for (const k of ['Backspace', 'Enter', 'Escape', ' ', 'm', 'p', 'q']) {
      expect(w.endedCaptures(k), k).toBe(false)
    }
    expect(w.endedKey('5')).toBe('5')
    for (const k of ['Backspace', 'Enter', 'Escape', '3']) expect(w.endedCaptures(k), k).toBe(true)
    for (const k of [' ', 'm', 'p']) expect(w.endedCaptures(k), k).toBe(false)
  })

  it('captures nothing when it is not ended', () => {
    const { w, arm } = make()
    expect(w.endedCaptures('5')).toBe(false)
    arm()
    expect(w.endedCaptures('5')).toBe(false)
  })

  it('builds the text, Enter changes nothing, Backspace edits, empty is null', () => {
    const { w } = ended()
    expect(w.endedKey('5')).toBe('5')
    expect(w.endedKey('0')).toBe('50')
    expect(w.endedKey('Enter')).toBe('50')
    expect(w.status()).toBe('ended')
    expect(w.endedKey('Backspace')).toBe('5')
    expect(w.endedKey('Backspace')).toBe(null)
    expect(w.status()).toBe('ended')
    expect(w.endedCaptures('Backspace')).toBe(false)
    expect(w.endedKey('-')).toBe('-')
    expect(w.endedKey('.')).toBe('-.')
  })

  it('Escape clears and leaves none', () => {
    const { w } = ended()
    w.endedKey('5')
    expect(w.endedKey('Escape')).toBe(null)
    expect(w.status()).toBe('none')
  })

  it.each(['arm', 'armFrom'] as const)('%s opens it and clears the old buffer', (how) => {
    const k = ended()
    k.w.endedKey('5')
    k[how]()
    expect(k.w.status()).toBe('open')
    k.w.end()
    expect(k.w.endedCaptures('Backspace')).toBe(false)
    expect(k.w.endedKey('7')).toBe('7')
  })

  it('reset clears the buffer', () => {
    const { w, arm } = ended()
    w.endedKey('5')
    w.reset()
    expect(w.status()).toBe('none')
    arm()
    w.end()
    expect(w.endedKey('7')).toBe('7')
  })
})

// Fable's ruling Q1 (impl/FABLE-A1.md): the ended state takes what the open
// window took, and nothing more. The owner passes two predicates: `opener`
// (keys taken with an empty buffer) and `buffer` (keys taken only while the
// buffer is non-empty). With no predicates the defaults are the ones above:
// digits, `-` and `.` open it, and nothing else is a buffer key.
//
// Names chosen here (the design leaves them open): `new EndedEntry({ opener,
// buffer })` and `new RetypeWindow(scene, { buffer })`, both fields optional.
describe.each([
  ['RetypeWindow', (keys: { opener?: (k: string) => boolean; buffer?: (k: string) => boolean }) => {
    const w = new RetypeWindow<Spec>(makeScene(), keys)
    return { w, arm: () => w.arm({ size: 1 }) }
  }],
  ['EndedEntry', (keys: { opener?: (k: string) => boolean; buffer?: (k: string) => boolean }) => {
    const w = new EndedEntry(keys)
    return { w, arm: () => w.arm() }
  }],
] as const)('%s: the two predicates of the ended state (Q1)', (_name, make) => {
  const lengthKey = (k: string) => /^[0-9.\-'"/ mckftinMCKFTIN]$/.test(k)
  const arrayOpener = (k: string) => /^[0-9.\-xX*/]$/.test(k)

  const ended = (keys: Parameters<typeof make>[0]) => {
    const k = make(keys)
    k.arm()
    k.w.end()
    return k
  }

  it('the no-argument constructor still works, with the default predicates', () => {
    const k = make({})
    k.arm()
    k.w.end()
    expect(k.w.endedCaptures('5')).toBe(true)
    expect(k.w.endedCaptures('m')).toBe(false)
    k.w.endedKey('5')
    expect(k.w.endedCaptures('m')).toBe(false)
  })

  it('the tool\'s own buffer keys, such as the m of 50mm, are captured while the buffer is non-empty, and not before', () => {
    const { w } = ended({ buffer: lengthKey })
    expect(w.endedCaptures('m')).toBe(false)
    expect(w.endedKey('5')).toBe('5')
    expect(w.endedKey('0')).toBe('50')
    expect(w.endedCaptures('m')).toBe(true)
    expect(w.endedKey('m')).toBe('50m')
    expect(w.endedKey('m')).toBe('50mm')
    expect(w.endedCaptures('p')).toBe(false)
    expect(w.endedCaptures('q')).toBe(false)
  })

  it('a buffer key that is not an opener does not open the buffer', () => {
    const { w } = ended({ buffer: lengthKey })
    expect(w.endedCaptures('m')).toBe(false)
    expect(w.endedKey('m')).toBe(null)
    expect(w.status()).toBe('ended')
  })

  it('the opener predicate decides what an empty buffer takes: x, X, * and / for an array window', () => {
    const { w } = ended({ opener: arrayOpener, buffer: arrayOpener })
    for (const k of ['x', 'X', '*', '/', '3', '-', '.']) expect(w.endedCaptures(k), k).toBe(true)
    for (const k of ['m', ',', 'a']) expect(w.endedCaptures(k), k).toBe(false)
    expect(w.endedKey('3')).toBe('3')
    expect(w.endedKey('x')).toBe('3x')
  })

  it('a comma is a buffer key only where the owner says so (Move, not Rotate)', () => {
    const move = ended({ opener: arrayOpener, buffer: (k) => arrayOpener(k) || k === ',' })
    expect(move.w.endedCaptures(',')).toBe(false)
    move.w.endedKey('3')
    expect(move.w.endedCaptures(',')).toBe(true)
    expect(move.w.endedKey(',')).toBe('3,')

    const rotate = ended({ opener: arrayOpener, buffer: arrayOpener })
    rotate.w.endedKey('3')
    expect(rotate.w.endedCaptures(',')).toBe(false)
  })

  it('with an empty buffer none of Backspace, Delete, Enter and Escape is captured; with text all four are', () => {
    const { w } = ended({ buffer: lengthKey })
    for (const k of ['Backspace', 'Delete', 'Enter', 'Escape']) expect(w.endedCaptures(k), k).toBe(false)
    w.endedKey('5')
    for (const k of ['Backspace', 'Delete', 'Enter', 'Escape']) expect(w.endedCaptures(k), k).toBe(true)
  })

  it('Delete edits like Backspace', () => {
    const { w } = ended({ buffer: lengthKey })
    w.endedKey('5')
    w.endedKey('0')
    expect(w.endedKey('Delete')).toBe('5')
    expect(w.endedKey('Delete')).toBe(null)
    expect(w.endedCaptures('Delete')).toBe(false)
  })

  it('Space is never captured, whatever the predicates say and whatever the buffer holds', () => {
    const { w } = ended({ opener: () => true, buffer: () => true })
    expect(w.endedCaptures(' ')).toBe(false)
    w.endedKey('5')
    expect(w.endedCaptures(' ')).toBe(false)
    expect(w.endedKey(' ')).toBe('5')
  })

  it('Escape clears the buffer and leaves none', () => {
    const { w } = ended({ buffer: lengthKey })
    w.endedKey('5')
    w.endedKey('m')
    expect(w.endedKey('Escape')).toBe(null)
    expect(w.status()).toBe('none')
    expect(w.endedCaptures('5')).toBe(false)
  })
})

describe('RetypeWindow — a retype that records nothing', () => {
  it('leaves nothing for the next retype to undo', () => {
    const scene = makeScene()
    scene.record() // an earlier, unrelated step that must survive
    const w = new RetypeWindow<Spec>(scene)
    const g0 = scene.history_generation()
    scene.record()
    w.armFrom({ size: 1 }, g0)
    expect(w.apply(() => true, () => true, () => ({ size: 2 }))).toBe('ok')
    expect(w.apply(() => { scene.record(); return true }, () => true, () => ({ size: 3 }))).toBe('ok')
    expect(scene.scene_undo).toHaveBeenCalledTimes(1)
  })

  it('likewise when the original is restored without recording anything', () => {
    const scene = makeScene()
    const w = new RetypeWindow<Spec>(scene)
    const g0 = scene.history_generation()
    scene.record()
    w.armFrom({ size: 1 }, g0)
    // A refused retype that left a partial step, then a restore with nothing to do.
    expect(w.apply(() => { scene.record(); return false }, () => true, (s) => s)).toBe('failed')
    scene.scene_undo.mockClear()
    expect(w.apply(() => { scene.record(); return true }, () => true, (s) => s)).toBe('ok')
    expect(scene.scene_undo).not.toHaveBeenCalled()
  })
})
