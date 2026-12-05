import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import { createSelectionWriter } from './selectionWriter'
import { registerEventSink } from './api/eventPump'
import type { SelItem } from './panels/treeModel'
import type { Scene } from './wasm/loader'

/**
 * The one way the app changes its selection: the next value is resolved at
 * the call against the latest one, the Scene's mirror
 * (`Scene.set_ui_selection`, which `hew.selection.get` reads) is written in
 * the same call, and React state follows.
 */

const box: SelItem = { kind: 'object', id: 1n }
const other: SelItem = { kind: 'object', id: 2n }
const target: SelItem = { kind: 'group', id: 3n }

const mirrorOf = (...items: SelItem[]): string =>
  JSON.stringify(items.map((s) => ({ kind: s.kind, id: String(s.id) })))

/** The slice of the Scene the writer and the event pump touch. */
function fakeScene() {
  const mirrored: string[] = []
  let drains = 0
  const scene = {
    set_ui_selection: (json: string) => {
      mirrored.push(json)
    },
    set_host_document_id: () => {},
    drain_events: () => {
      drains++
      return '[]'
    },
  }
  return {
    scene: scene as unknown as Scene,
    mirrored,
    mirror: () => mirrored[mirrored.length - 1],
    drains: () => drains,
  }
}

/** React's state as the writer sees it: what it is handed is applied later,
 *  in order, when the app next renders. */
function fakeReact(initial: SelItem[]) {
  const queue: unknown[] = []
  let state = initial
  return {
    setState: (value: SelItem[]) => {
      queue.push(value)
    },
    queue,
    render: (): SelItem[] => {
      for (const next of queue.splice(0)) {
        state = typeof next === 'function' ? (next as (p: SelItem[]) => SelItem[])(state) : (next as SelItem[])
      }
      return state
    },
  }
}

const microtasks = (): Promise<void> => new Promise((resolve) => setTimeout(resolve, 0))

describe('createSelectionWriter', () => {
  // The pump drains only when something listens.
  let unlisten: () => void = () => {}
  beforeEach(() => {
    unlisten = registerEventSink(() => {})
  })
  afterEach(() => unlisten())

  function setup(initial: SelItem[] = []) {
    const s = fakeScene()
    const react = fakeReact(initial)
    const ref = { current: initial }
    const write = createSelectionWriter({ ref, scene: () => s.scene, setState: react.setState })
    return { ...s, react, ref, write }
  }

  it('writes the ref, the mirror, and React state in the same call', () => {
    const { write, ref, mirror, react } = setup()
    write([box])
    expect(ref.current).toEqual([box])
    expect(mirror()).toBe(mirrorOf(box))
    expect(react.render()).toEqual([box])
  })

  it('writes an empty selection to the mirror at once', () => {
    const { write, mirror } = setup([box])
    write([])
    expect(mirror()).toBe(mirrorOf())
  })

  it('resolves two updaters in a row against each other, before any render', () => {
    const { write, ref, mirror, react } = setup()
    write((cur: SelItem[]) => [...cur, box])
    expect(mirror()).toBe(mirrorOf(box))
    write((cur: SelItem[]) => [...cur, other])
    expect(ref.current).toEqual([box, other])
    expect(mirror()).toBe(mirrorOf(box, other))
    expect(react.render()).toEqual([box, other])
  })

  it('resolves an updater against a plain value written just before it', () => {
    const { write, mirror } = setup([box])
    write([other])
    write((cur: SelItem[]) => [...cur, target])
    expect(mirror()).toBe(mirrorOf(other, target))
  })

  it('runs each updater once, and hands React a value, never the updater', () => {
    const { write, react } = setup([box])
    let runs = 0
    write((cur: SelItem[]) => {
      runs++
      return [...cur, other]
    })
    expect(runs).toBe(1)
    expect(react.queue).toEqual([[box, other]])
    react.render()
    expect(runs).toBe(1)
  })

  it('reads the ref as it stands at the call, not a copy taken when it was made', () => {
    const { write, ref, mirror } = setup()
    ref.current = [box]
    write((cur: SelItem[]) => [...cur, other])
    expect(mirror()).toBe(mirrorOf(box, other))
  })

  // Entering a node: the session change clears the selection, then the entry
  // selects the target, all in one task, with React rendering afterwards.
  it('does not let a session-change clear clobber the target selected after it', async () => {
    const { write, ref, mirror, react } = setup([box])
    write(() => [])
    write([target])
    expect(mirror()).toBe(mirrorOf(target))
    expect(react.render()).toEqual([target])
    await microtasks()
    expect(ref.current).toEqual([target])
    expect(mirror()).toBe(mirrorOf(target))
    expect(react.render()).toEqual([target])
  })

  // A refresh prunes the selection while the mirror may already hold what a
  // bus command selected and the window has yet to apply.
  it('leaves the mirror, React and the events alone when nothing changes', async () => {
    const { write, ref, mirrored, react, drains } = setup([box])
    write((cur: SelItem[]) => cur)
    write(ref.current)
    await microtasks()
    expect(mirrored).toEqual([])
    expect(react.queue).toEqual([])
    expect(drains()).toBe(0)
  })

  it('writes to the Scene that is current at each call', () => {
    const first = fakeScene()
    const second = fakeScene()
    let current = first.scene
    const write = createSelectionWriter({ ref: { current: [] }, scene: () => current, setState: () => {} })
    write([box])
    current = second.scene
    write([other])
    expect(first.mirrored).toEqual([mirrorOf(box)])
    expect(second.mirrored).toEqual([mirrorOf(other)])
  })

  it('still keeps the ref and React state before there is a Scene', () => {
    const react = fakeReact([])
    const ref = { current: [] as SelItem[] }
    const write = createSelectionWriter({ ref, scene: () => null, setState: react.setState })
    write([box])
    expect(ref.current).toEqual([box])
    expect(react.render()).toEqual([box])
  })

  // `selection_changed` still reaches subscribers for a plain click. The pump
  // waits for the task to end, so a walk that changes the selection more than
  // once is not drained halfway, and a bus reply goes out before its events.
  it('pumps the events after the current task, not during the call', async () => {
    const { write, drains } = setup()
    write([box])
    write([other])
    expect(drains()).toBe(0)
    await microtasks()
    expect(drains()).toBeGreaterThan(0)
  })
})
