/**
 * The 3D mouse's reader: the desktop shell reads the device
 * (shells/tauri/src-tauri/src/spacemouse.rs) and sends its events to every
 * window; this passes them on as navigation device reports.
 */

import { reportMotion, reportPress, type SixAxisMotion } from './navigationDevice'

let started = false

/** Whether the shell has a 3D mouse to read now: the daemon on Linux, a
 * device on Windows. True when it cannot be asked. */
export function spaceMousePresent(): Promise<boolean> {
  return import('@tauri-apps/api/core')
    .then(({ invoke }) => invoke<boolean>('spacemouse_present'))
    .catch(() => true)
}

/** Starts passing the shell's events on, for the life of the window. Call
 * it only where the shell reads the device (`canReadSpaceMouse`). */
export function startSpaceMouseReader(): void {
  if (started) return
  started = true
  import('@tauri-apps/api/event')
    .then(({ listen }) =>
      Promise.all([
        listen<SixAxisMotion>('hew://spacemouse-motion', (ev) => reportMotion({ t: ev.payload.t, r: ev.payload.r })),
        listen<{ button: number; pressed: boolean }>('hew://spacemouse-button', (ev) => {
          if (ev.payload.pressed) reportPress(ev.payload.button)
        }),
      ]),
    )
    .catch(() => { started = false })
}
