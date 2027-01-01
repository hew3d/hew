/**
 * Whether a focused panel row takes Enter and Space for itself
 * (docs/design/v16/working-in-a-model.md, decisions 27 and 29).
 *
 * It does only when the keyboard brought the focus there. A click also
 * leaves a row focused, and the person is then still working in the
 * viewport: Enter commits a typed measurement, a space belongs to the typed
 * value and Space switches to Select, so the row must let all three by.
 *
 * `:focus-visible` is not used: browsers differ on programmatic focus.
 */

// True until the pointer is used: before that nothing can have been
// clicked, and a screen reader moves the focus with no Tab at all.
let byKeyboard = true

if (typeof window !== 'undefined') {
  // Capture, so a handler that stops propagation cannot hide either event.
  window.addEventListener('pointerdown', () => { byKeyboard = false }, true)
  window.addEventListener(
    'keydown',
    // oxlint-disable-next-line lingui/no-unlocalized-strings -- KeyboardEvent.key identifier
    (e) => { if (e.key === 'Tab') byKeyboard = true },
    true,
  )
}

/** True for an Enter or Space that the focused row should act on. */
export function isRowActivationKey(ev: { key: string }): boolean {
  return byKeyboard && (ev.key === 'Enter' || ev.key === ' ')
}
