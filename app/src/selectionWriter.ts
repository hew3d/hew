/**
 * The one way the app changes its selection.
 *
 * `hew.selection.get` reads the Scene's mirror, not React state, and a bus
 * caller may ask right after the call or the click that changed the
 * selection, before any render. So the next value is resolved at the call,
 * against the latest one, and the mirror is written in the same call; React
 * state follows. A call that resolves to the latest value itself changes
 * nothing and writes nothing: the mirror may already hold a newer selection a
 * bus command wrote, which the window has yet to apply.
 */

import { pumpEvents } from './api/eventPump'
import { uiSelectionJson } from './api/viewMirror'
import type { SelItem } from './panels/treeModel'
import type { Scene } from './wasm/loader'

export interface SelectionWriterDeps {
  /** The latest selection, current between renders. Only the writer assigns it. */
  ref: { current: SelItem[] }
  /** The Scene as of the call, or `null` before there is one. */
  scene: () => Scene | null
  /** React's state setter; it is handed resolved values, never updaters. */
  setState: (value: SelItem[]) => void
}

export type SelectionWriter = (next: SelItem[] | ((prev: SelItem[]) => SelItem[])) => void

export function createSelectionWriter({ ref, scene, setState }: SelectionWriterDeps): SelectionWriter {
  return (next) => {
    const value = typeof next === 'function' ? next(ref.current) : next
    if (Object.is(value, ref.current)) return
    ref.current = value
    const current = scene()
    if (current !== null) {
      current.set_ui_selection(uiSelectionJson(value))
      // `selection_changed` is owed to subscribers. After the task: one walk
      // may change the selection several times, and a bus reply goes out
      // before its events.
      queueMicrotask(() => pumpEvents(current))
    }
    setState(value)
  }
}
