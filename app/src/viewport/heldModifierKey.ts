/**
 * The modifier keys a registered tool holds (Fillet's Alt, Round/Chamfer's
 * Ctrl or Meta) and forgets on a window blur. A keyup of any other key is
 * not a release of such a hold. Shift is not here: no tool's blur hook
 * resets it, so releasing it must not reach that hook.
 */
// oxlint-disable-next-line lingui/no-unlocalized-strings -- KeyboardEvent.key names
const HELD_MODIFIER_KEYS: ReadonlySet<string> = new Set(['Control', 'Alt', 'Meta'])

export function isHeldModifierKey(key: string): boolean {
  return HELD_MODIFIER_KEYS.has(key)
}
