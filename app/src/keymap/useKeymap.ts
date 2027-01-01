/** React bindings for the keymap: the keydown dispatcher and a re-render
 *  hook for everything that shows a shortcut. */

import { useEffect, useRef, useSyncExternalStore } from 'react'
import { getBusy } from '../api/busyState'
import { busyBlocks } from '../busy/commandClass'
import { settingsPageOpen } from '../settingsEscape'
import { resolveKeydown, type CapturesKey, type DispatchContext } from './dispatch'
import { commandForChord, currentKeymap, subscribeKeymap, type Keymap } from './keymap'
import { nativeChord } from './nativeMenu'

export interface KeymapDispatchOptions {
  isMac: boolean
  /** The macOS native menu bar is attached (macOS desktop shell). */
  nativeMenu: boolean
  /** Runs a command id (App.tsx's `menuActionRef.current`). */
  run: (id: string) => void
  /** Read on every keydown, so a ref-backed getter is enough. */
  welcomeOpen?: () => boolean
  /** Read on every keydown: the active tool claims `key` for its typed
   *  measurement. */
  toolCapturesKey?: CapturesKey
  /** A plugin command holds the document; read on every keydown. Defaults
   *  to the busy store. */
  busyNow?: () => boolean
  /** Restricts which commands this surface runs (Shop Mode's three tools);
   *  a chord of any other command is left alone. */
  allow?: (id: string) => boolean
}

/** A `role="dialog"` that owns the keyboard is open — the same test as
 *  Viewport.tsx's `keyboardBelongsToFieldOrDialog` (a non-blocking floating
 *  window says `aria-modal="false"`). */
export function dialogOwnsKeyboard(): boolean {
  return document.querySelector('[role="dialog"]:not([aria-modal="false"])') !== null
}

/** The context the dispatcher resolves a key in, from the options of the
 *  moment. */
export function dispatchContext(o: KeymapDispatchOptions): DispatchContext {
  return {
    isMac: o.isMac,
    nativeMenu: o.nativeMenu,
    welcomeOpen: o.welcomeOpen?.() ?? false,
    settingsOpen: settingsPageOpen(),
    toolCapturesKey: (...asked) => o.toolCapturesKey?.(...asked) ?? false,
    dialogOpen: dialogOwnsKeyboard,
    commandForChord,
    nativeChord,
    blockedNow: (id) => busyBlocks(id, o.busyNow?.() ?? getBusy() !== null),
  }
}

/** The options of each mounted dispatcher, oldest first. */
const mounted: { current: KeymapDispatchOptions }[] = []

/** The options of the dispatcher mounted last and still mounted, read now;
 *  null when none is. */
export function mountedDispatchOptions(): KeymapDispatchOptions | null {
  return mounted.length === 0 ? null : mounted[mounted.length - 1].current
}

/** Installs the window keydown listener that runs keymap commands. */
export function useKeymapDispatch(options: KeymapDispatchOptions): void {
  const ref = useRef(options)
  ref.current = options
  useEffect(() => {
    const onKeyDown = (ev: KeyboardEvent) => {
      const o = ref.current
      const res = resolveKeydown(ev, dispatchContext(o))
      if (res.kind === 'ignore') return
      if (res.kind === 'run' && o.allow !== undefined && !o.allow(res.id)) return
      ev.preventDefault()
      if (res.kind === 'run') o.run(res.id)
    }
    window.addEventListener('keydown', onKeyDown)
    mounted.push(ref)
    return () => {
      window.removeEventListener('keydown', onKeyDown)
      const at = mounted.lastIndexOf(ref)
      if (at >= 0) mounted.splice(at, 1)
    }
  }, [])
}

/** The current keymap; re-renders the caller whenever it changes. */
export function useKeymap(): Keymap {
  return useSyncExternalStore(subscribeKeymap, currentKeymap, currentKeymap)
}
