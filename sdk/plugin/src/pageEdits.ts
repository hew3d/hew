/**
 * What the boot script's surface mode keeps from writing in a window's page:
 * the key it sends to Hew, and the edit commands Hew sends back. Both work on
 * whatever the document has selected, which can be in a field the person is
 * not in (`leftCaret.ts`).
 *
 * Runs beside the page's own code, so it calls only what it is handed.
 */

/** Whether a key is held as a command chord, which is for whoever runs the
 *  command. Where Meta is the command key (macOS), Ctrl is not one: the
 *  engine edits with it (Ctrl+D, Ctrl+H, Ctrl+K). */
export function commandChord(held: { ctrl: boolean; meta: boolean }, commandKey: 'meta' | 'ctrl'): boolean {
  return held.meta || (held.ctrl && commandKey === 'ctrl')
}

/** Whether a key on its way to Hew loses its default, so that it writes and
 *  deletes nothing in the page. */
export function forwardedWrites(key: string, held: { ctrl: boolean; meta: boolean; alt: boolean }, inUnfocusedField: () => boolean, commandKey: 'meta' | 'ctrl'): boolean {
  if (commandChord(held, commandKey)) return false
  return key === ' ' ? inUnfocusedField() : key.length === 1 || key === 'Backspace' || key === 'Delete'
}

/** Whether a key is the C of a Copy chord, with no Alt. The caller says
 *  which modifier is the command key. */
export function copyChordKey(key: string, alt: boolean): boolean {
  return !alt && (key === 'c' || key === 'C')
}

/** Whether a key is the X of a Cut chord, with no Alt or Shift. The caller
 *  says which modifier is the command key. */
export function cutChordKey(key: string, alt: boolean, shift: boolean): boolean {
  return !alt && !shift && (key === 'x' || key === 'X')
}

/** Runs an edit command from Hew's menu in the field that has the focus. */
export function editCommand(
  /** `document.execCommand`, as taken before any page code. */
  exec: (command: string, value?: string) => void,
  /** Whether a field has the focus, as the boot script defines one. */
  inField: () => boolean,
  inUnfocusedField: () => boolean,
  /** Whether the document's selection is a range, not a caret (R54). */
  inRange: () => boolean,
): (name: unknown, text: () => unknown) => void {
  return (name, text) => {
    // Copy changes nothing, so it runs in a field or on a range in the window,
    // and with neither does nothing (R11).
    if (name === 'copy') {
      if (inField() || inRange()) exec('copy')
      return
    }
    // What a command would work on is the selection, which can be left in a
    // field the person is not in while they type in another.
    if (!inField() || inUnfocusedField()) return
    if (name === 'paste') {
      const value = text()
      if (typeof value === 'string') exec('insertText', value)
    } else if (name === 'cut') exec('cut')
    else if (name === 'select_all') exec('selectAll')
    else if (name === 'delete') exec('delete')
    else if (name === 'undo') exec('undo')
    else if (name === 'redo') exec('redo')
  }
}
