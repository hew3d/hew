/**
 * useAutoUpdateSetting — the state behind "Automatically download and
 * install updates", shared by the update window's checkbox, the macOS-style
 * macOS Settings window and the Settings page.
 *
 * The preference lives in the shell (update.json, beside server.json); it is
 * saved the moment it is toggled. `visible` is false on the web build, in a
 * build without an updater, and on a copy that cannot install by itself
 * (the shell reports `supported`), so no pane shows a switch that cannot work.
 */

import { useCallback, useEffect, useState } from 'react'
import { updateAutoGet, updateAutoSet, updaterAvailable, type AutoInstall } from '../updater/updateIpc'

export interface AutoUpdateSetting {
  visible: boolean
  enabled: boolean
  /** Saves at once; the shell's answer is what the box then shows. */
  setEnabled: (next: boolean) => void
}

type State = Pick<AutoUpdateSetting, 'visible' | 'enabled'>

/** The shell's last answer. A control mounted later starts from it, not from a
 *  value nobody read. */
let lastRead: State | null = null

const toState = (auto: AutoInstall): State => ({ visible: auto.supported, enabled: auto.supported && auto.enabled })

/** Asks the shell and keeps the answer for the next control. */
export async function readAutoUpdate(): Promise<AutoInstall> {
  const auto = await updateAutoGet()
  lastRead = toState(auto)
  return auto
}

export function useAutoUpdateSetting(): AutoUpdateSetting {
  const [state, setState] = useState<State>(() => lastRead ?? { visible: false, enabled: false })

  useEffect(() => {
    let cancelled = false
    void (async () => {
      if (!(await updaterAvailable())) return
      try {
        const auto = await readAutoUpdate()
        if (!cancelled) setState(toState(auto))
      } catch {
        /* the command is absent or refused: leave the row hidden */
      }
    })()
    return () => {
      cancelled = true
    }
  }, [])

  const setEnabled = useCallback((next: boolean) => {
    setState((s) => ({ ...s, enabled: next }))
    const keep = (auto: AutoInstall): void => {
      lastRead = toState(auto)
      setState(lastRead)
    }
    void updateAutoSet(next)
      .then(keep)
      .catch(() => {
        // The save failed: show what is really stored.
        void updateAutoGet()
          .then(keep)
          .catch(() => {})
      })
  }, [])

  return { visible: state.visible, enabled: state.enabled, setEnabled }
}
