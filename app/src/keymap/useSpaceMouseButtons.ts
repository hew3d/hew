/** Runs the command bound to a 3D mouse button (Settings ▸ 3D Mouse,
 *  settings/spaceMouseButtons.ts) when the device reports a press
 *  (input/navigationDevice.ts).
 *
 *  Every window hears every press; only the focused one acts on it. A press
 *  is treated like a bare key in the keymap dispatcher (dispatch.ts): nothing
 *  runs under the welcome screen, while a dialog or a text field has the
 *  keyboard, or while the Settings page is up, but for the commands that
 *  still work there. */

import { useEffect, useRef } from 'react'
import { onDevicePress } from '../input/navigationDevice'
import { commandForButton } from '../settings/spaceMouseButtons'
import { settingsPageOpen } from '../settingsEscape'
import { isTextField, OVER_SETTINGS } from './dispatch'
import { dialogOwnsKeyboard } from './useKeymap'

export interface SpaceMouseButtonOptions {
  /** Runs a command id: the same `run` the keymap dispatcher is given. */
  run: (id: string) => void
  /** Read on every press, so a ref-backed getter is enough. */
  welcomeOpen?: () => boolean
}

export function useSpaceMouseButtons(options: SpaceMouseButtonOptions): void {
  const ref = useRef(options)
  ref.current = options
  useEffect(
    () =>
      onDevicePress((button) => {
        if (!document.hasFocus() || isTextField(document.activeElement)) return
        const id = commandForButton(button)
        if (id === undefined) return
        const o = ref.current
        if (settingsPageOpen()) {
          if (OVER_SETTINGS.has(id)) o.run(id)
          return
        }
        if ((o.welcomeOpen?.() ?? false) || dialogOwnsKeyboard()) return
        o.run(id)
      }),
    [],
  )
}
