/**
 * A consent sheet's hold on its pending install (`holdPending`): taken when
 * the sheet opens and again on every change to the store, so the install does
 * not expire while the person reads, and Install is disabled before it is
 * pressed once nothing can be installed from it.
 */

import { useCallback, useEffect, useState } from 'react'
import { toPluginError } from './pluginError'
import type { PluginInstaller } from './types'

/** The commit refusals that say the same as a lost hold. */
const LOST: ReadonlySet<string> = new Set(['pending_unknown', 'pending_stale', 'pending_expired'])

export function useHeldPending(inst: PluginInstaller, token: string | undefined) {
  const [lostToken, setLostToken] = useState<string | null>(null)

  useEffect(() => {
    if (token === undefined) return
    let live = true
    const check = async (): Promise<void> => {
      try {
        if (!(await inst.holdPending(token)) && live) setLostToken(token)
      } catch {
        /* not known: Install answers for itself */
      }
    }
    void check()
    const stop = inst.onChanged(() => void check())
    return () => {
      live = false
      stop()
    }
  }, [inst, token])

  /** Takes a commit's refusal; true when it means the install is gone. */
  const lostBy = useCallback(
    (e: unknown): boolean => {
      if (token === undefined || !LOST.has(toPluginError(e).refusal)) return false
      setLostToken(token)
      return true
    },
    [token],
  )

  return { lost: token !== undefined && lostToken === token, lostBy }
}
