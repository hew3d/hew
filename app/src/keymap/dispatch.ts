/**
 * The one keydown dispatcher for commands: a keystroke is turned into a
 * chord (`chord.ts`), looked up in the keymap (`keymap.ts`), and the command
 * it names runs through the caller's `run` — App.tsx's `menuActionRef`, the
 * same path every menu click and palette pick takes.
 *
 * It replaces the hand-written if-chains that App.tsx and Viewport.tsx each
 * carried (and that had drifted apart). The guards are the ones those
 * chains applied, in the same order:
 *
 * 1. An input-method composition owns every keystroke.
 *    While the Settings page covers the window, only Command Palette, Close
 *    Window and Settings run, from a text field too; every other command
 *    does nothing, and a field keeps its own keys.
 * 2. Backspace outside a text field is always swallowed, bound or not: the
 *    webview would otherwise take it as "navigate back".
 * 3. A modal welcome screen blocks every command; a Cmd/Ctrl chord is still
 *    swallowed so the browser doesn't act on it (Ctrl+S "save page").
 * 4. A focused text field keeps its keys (its own copy, paste, select all).
 * 5. A chord with no Cmd/Ctrl/Option — a bare or shifted key — stays out of
 *    the commands while an open dialog owns the keyboard, or while the active
 *    tool is typing a measurement ("1cm", "5' 2-1/4\"": letters are unit
 *    suffixes there, digits are the value).
 * 6. On the macOS desktop a chord the native menu carries is left to it
 *    (`nativeMenu.ts`), unless a plugin command holds the document and the
 *    command is blocked (`busy/commandClass.ts`).
 */

import { isComposingKey } from '../input/keyboard'
import { chordFromEvent, chordToString, hasCommandModifier } from './chord'
import { JS_FIRST } from './nativeMenu'

/** Asks whether a typed entry takes a key. `code` and `shiftKey` come with a
 *  key they can change the typed character of: a shifted or keypad one. */
export type CapturesKey = (key: string, code?: string, shiftKey?: boolean) => boolean

/** `ctx.toolCapturesKey` for `ev`. */
function capturedByTool(ev: KeydownFields, ctx: DispatchContext): boolean {
  return ev.shiftKey || ev.code.startsWith('Numpad')
    ? ctx.toolCapturesKey(ev.key, ev.code, ev.shiftKey)
    : ctx.toolCapturesKey(ev.key)
}

export interface DispatchContext {
  isMac: boolean
  /** The macOS native menu bar is attached (macOS desktop shell). */
  nativeMenu: boolean
  welcomeOpen: boolean
  /** The Settings page covers this window. */
  settingsOpen?: boolean
  /** The active tool claims this key for its typed measurement. */
  toolCapturesKey: CapturesKey
  /** A dialog that owns the keyboard is open. */
  dialogOpen: () => boolean
  commandForChord: (chord: string) => string | undefined
  /** The chord a command's native menu item carries now (`nativeMenu.ts`). */
  nativeChord: (id: string) => string | null
  /** Command `id` is blocked while a plugin holds the document: its native
   *  item is greyed and runs nothing. */
  blockedNow?: (id: string) => boolean
}

/** The commands that still work while the Settings page is up (D30). */
// oxlint-disable-next-line lingui/no-unlocalized-strings -- command ids
export const OVER_SETTINGS: ReadonlySet<string> = new Set(['open-palette', 'close', 'open-settings'])

/** What the dispatcher reads of a keydown: a real event, or the raw fields
 *  of a key another frame reported (`forwarded.ts`), whose target is null. */
export type KeydownFields = Pick<KeyboardEvent, 'key' | 'code' | 'keyCode' | 'ctrlKey' | 'altKey' | 'shiftKey' | 'metaKey' | 'isComposing' | 'target'>

export type Resolution =
  | { kind: 'ignore' }
  /** preventDefault, run nothing. */
  | { kind: 'swallow' }
  | { kind: 'run'; id: string }

/** A text-entry field: its keys are the field's own. */
export function isTextField(target: EventTarget | null): boolean {
  const el = target as HTMLElement | null
  return el !== null && (el.tagName === 'INPUT' || el.tagName === 'TEXTAREA' || el.isContentEditable === true)
}

/** What a keydown should do. Pure: the hook below applies the answer. */
export function resolveKeydown(ev: KeydownFields, ctx: DispatchContext): Resolution {
  if (isComposingKey(ev)) return { kind: 'ignore' }
  const typing = isTextField(ev.target)
  const chord = chordFromEvent(ev, ctx.isMac)
  if (chord === null) return { kind: 'ignore' }
  const commandChord = hasCommandModifier(chord)

  // oxlint-disable-next-line lingui/no-unlocalized-strings -- KeyboardEvent.key identifier
  const backspace = ev.key === 'Backspace' && !commandChord
  if (ctx.settingsOpen === true) {
    const id = ctx.commandForChord(chordToString(chord))
    // A bare key bound to one of them stays a letter in a text field.
    if (id !== undefined && OVER_SETTINGS.has(id) && (commandChord || !typing)) return { kind: 'run', id }
    if (typing) return { kind: 'ignore' }
    // The page's own: up one level, and WebKit's Tab to every control.
    // oxlint-disable-next-line lingui/no-unlocalized-strings -- KeyboardEvent.key identifiers
    const pages = ev.altKey && !ev.ctrlKey && !ev.metaKey && (ev.key === 'ArrowLeft' || ev.key === 'Tab')
    if (pages) return { kind: 'ignore' }
    return backspace || (commandChord && !ctx.nativeMenu) ? { kind: 'swallow' } : { kind: 'ignore' }
  }
  if (ctx.welcomeOpen) {
    if (typing) return { kind: 'ignore' }
    return backspace || (commandChord && !ctx.nativeMenu) ? { kind: 'swallow' } : { kind: 'ignore' }
  }
  if (typing) return { kind: 'ignore' }

  if (!commandChord && (ctx.dialogOpen() || capturedByTool(ev, ctx))) {
    return backspace ? { kind: 'swallow' } : { kind: 'ignore' }
  }

  const text = chordToString(chord)
  const id = ctx.commandForChord(text)
  if (id === undefined) return backspace ? { kind: 'swallow' } : { kind: 'ignore' }

  // The native item carries exactly this chord: let the menu fire it. A
  // blocked command's item is greyed, so its chord is resolved here.
  if (ctx.nativeMenu && commandChord && !JS_FIRST.has(id) && ctx.nativeChord(id) === text && ctx.blockedNow?.(id) !== true) {
    return { kind: 'ignore' }
  }
  return { kind: 'run', id }
}
