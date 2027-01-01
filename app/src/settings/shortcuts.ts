/**
 * What the Keyboard shortcuts block is built on: which commands are listed,
 * and recording a new shortcut with its conflict and refusal answers.
 *
 * "+" (or its equivalent) starts listening: the next keystroke with a real
 * key is taken, Esc cancels. A chord another command already uses asks
 * before moving it across; Esc, Enter, Tab and the arrows are refused (the
 * tools' own gesture keys), as are the macOS system chords (Cmd+Q, H, M)
 * and, on the macOS desktop, the fixed native Edit chords.
 */

import { useCallback, useEffect, useRef, useState } from 'react'
import { msg } from '@lingui/core/macro'
import type { MessageDescriptor } from '@lingui/core'
import { paletteEntries, type PaletteEntry } from '../palette/registry'
import { isComposingKey } from '../input/keyboard'
import { isTauri } from '../io/fileHost'
import { isMac } from '../platform'
import { chordFromEvent, chordToString, hasCommandModifier } from '../keymap/chord'
import { OVER_SETTINGS } from '../keymap/dispatch'
import {
  chordsFor,
  commandForChord,
  isMacSystemChord,
  isReservedChord,
  pinnedOwner,
  setChords,
  setRecordingChord,
} from '../keymap/keymap'

/** Commands bindable from the keyboard but not listed by the palette. */
// oxlint-disable lingui/no-unlocalized-strings -- command ids
export const EXTRA_COMMANDS: readonly { id: string; label: MessageDescriptor; description: MessageDescriptor; desktopOnly?: boolean }[] = [
  { id: 'open-palette', label: msg`Command Palette…`, description: msg`Search every tool and action.` },
  { id: 'close', label: msg`Close Window`, description: msg`Close this document window.`, desktopOnly: true },
]
// oxlint-enable lingui/no-unlocalized-strings

/**
 * Every command the shortcut editors list, in this build and on this
 * platform: the palette's entries, then the extras. The entries carry
 * resolved text, so a caller rebuilds the list on a language change.
 */
export function listedCommands(resolve: (d: MessageDescriptor) => string): PaletteEntry[] {
  const extras = EXTRA_COMMANDS.filter((c) => isTauri || c.desktopOnly !== true).map(
    (c): PaletteEntry => ({
      id: c.id,
      label: resolve(c.label),
      description: resolve(c.description),
      // oxlint-disable-next-line lingui/no-unlocalized-strings -- group id
      group: 'Actions',
    }),
  )
  return [...paletteEntries(), ...extras]
}

/** Where a recording stands for the one command being edited. */
export type Capture =
  | { id: string; phase: 'listening' }
  | { id: string; phase: 'conflict'; chord: string; owner: string }
  | { id: string; phase: 'refused'; chord: string; reason: 'tools' | 'system' | 'pinned'; owner?: string }

export interface ShortcutCapture {
  /** The recording in progress or its pending question, or null. */
  capture: Capture | null
  /** Starts listening for a new shortcut for command `id` (also "Try Another"). */
  listen(id: string): void
  cancel(): void
  /** Answers a conflict: the chord moves to the command being edited. */
  reassign(): void
}

export function useShortcutCapture(): ShortcutCapture {
  const [capture, setCapture] = useState<Capture | null>(null)

  // While listening, the next real keystroke is the new chord. Capture phase
  // on window, and stopped there, so no shortcut (the app's dispatcher in the
  // web build's modal) and no tool ever sees it. While a conflict or refusal
  // is being answered the keys stay out of the app as well (Space on the
  // focused Reassign button must not reach the Select tool, nor Delete the
  // selection behind the pane); they are left their default action, so
  // Tab moves between the prompt's buttons and Space or Enter presses one.
  // The exceptions are the shortcuts that work over Settings (D30).
  const captureRef = useRef(capture)
  captureRef.current = capture
  const phase = capture?.phase
  useEffect(() => {
    if (phase === undefined) return
    const onKeyDown = (ev: KeyboardEvent) => {
      if (isComposingKey(ev)) return
      const cur = captureRef.current
      if (cur === null) return
      // The search box keeps its typing in every phase.
      const target = ev.target as HTMLElement | null
      if (target !== null && (target.tagName === 'INPUT' || target.tagName === 'TEXTAREA' || target.isContentEditable === true)) return
      const plainEscape =
        // oxlint-disable-next-line lingui/no-unlocalized-strings -- KeyboardEvent.key identifier
        ev.key === 'Escape' && !ev.ctrlKey && !ev.altKey && !ev.shiftKey && !ev.metaKey
      if (cur.phase !== 'listening') {
        const pressed = chordFromEvent(ev, isMac)
        if (pressed !== null && hasCommandModifier(pressed)) {
          const id = commandForChord(chordToString(pressed))
          if (id !== undefined && OVER_SETTINGS.has(id)) return
        }
        ev.stopImmediatePropagation()
        const el = ev.target as HTMLElement | null
        // oxlint-disable-next-line lingui/no-unlocalized-strings -- KeyboardEvent.key identifier
        if (ev.key === 'Backspace' && el?.tagName !== 'INPUT' && el?.tagName !== 'TEXTAREA') ev.preventDefault()
        if (plainEscape) {
          ev.preventDefault()
          setCapture(null)
        }
        return
      }
      ev.preventDefault()
      ev.stopImmediatePropagation()
      if (plainEscape) {
        setCapture(null)
        return
      }
      const chord = chordFromEvent(ev, isMac)
      if (chord === null) return // a modifier on its own: keep listening
      const text = chordToString(chord)
      if (isReservedChord(text)) {
        setCapture({ id: cur.id, phase: 'refused', chord: text, reason: 'tools' })
        return
      }
      if (isMacSystemChord(text)) {
        setCapture({ id: cur.id, phase: 'refused', chord: text, reason: 'system' })
        return
      }
      // A fixed native menu accelerator (macOS desktop) stays with its item.
      const pinned = pinnedOwner(text)
      if (pinned !== undefined && pinned !== cur.id) {
        setCapture({ id: cur.id, phase: 'refused', chord: text, reason: 'pinned', owner: pinned })
        return
      }
      const owner = commandForChord(text)
      if (owner === cur.id) {
        setCapture(null)
        return
      }
      if (owner !== undefined) {
        setCapture({ id: cur.id, phase: 'conflict', chord: text, owner })
        return
      }
      setChords(cur.id, [...chordsFor(cur.id), text])
      setCapture(null)
    }
    window.addEventListener('keydown', onKeyDown, true)
    setRecordingChord(true, phase === 'listening')
    return () => {
      window.removeEventListener('keydown', onKeyDown, true)
      setRecordingChord(false)
    }
  }, [phase])

  const listen = useCallback((id: string) => setCapture({ id, phase: 'listening' }), [])
  const cancel = useCallback(() => setCapture(null), [])
  const reassign = useCallback(() => {
    const cur = captureRef.current
    if (cur?.phase !== 'conflict') return
    setChords(cur.id, [...chordsFor(cur.id), cur.chord])
    setCapture(null)
  }, [])

  return { capture, listen, cancel, reassign }
}
