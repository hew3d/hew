/**
 * The reading half of the plugin update mark (INDEX-PLAN I53): the stored
 * count and the dot, which shared surfaces draw on their first render and so
 * cannot load lazily. They live here, outside `plugins/` (a static import of
 * plugin code is not allowed) and outside `preview/` (the wall touches no
 * storage but its switches); `preview/loaderRoots.ts` hands them out behind
 * the build literal, so a production build drops this module. Writing the
 * count and the notice are `plugins/updateMark.ts`.
 *
 * Nothing here may have a side effect at load.
 */

import { useEffect, useState, type CSSProperties } from 'react'

/* oxlint-disable lingui/no-unlocalized-strings -- storage and event names */
export const UPDATES_KEY = 'hew.plugin.updates'
/** Tells this window; another window hears the `storage` event. */
export const UPDATES_EVENT = 'hew:plugin-updates'
/* oxlint-enable lingui/no-unlocalized-strings */

function readCount(): number {
  try {
    const n = Number(localStorage.getItem(UPDATES_KEY))
    return Number.isInteger(n) && n > 0 ? n : 0
  } catch {
    return 0
  }
}

/** The count as last written, by this window or another. */
export function useStoredUpdateCount(): number {
  const [count, setCount] = useState(readCount)
  useEffect(() => {
    const read = (): void => setCount(readCount())
    const onStorage = (e: StorageEvent): void => {
      if (e.key === null || e.key === UPDATES_KEY) read()
    }
    window.addEventListener(UPDATES_EVENT, read)
    window.addEventListener('storage', onStorage)
    read()
    return () => {
      window.removeEventListener(UPDATES_EVENT, read)
      window.removeEventListener('storage', onStorage)
    }
  }, [])
  return count
}

/** The dot that says an update is waiting. No text. */
export function StoredUpdateDot({ style }: { style?: CSSProperties }) {
  return (
    <span
      data-plugin-update-dot=""
      aria-hidden="true"
      style={{
        display: 'inline-block',
        width: '7px',
        height: '7px',
        borderRadius: '50%',
        background: 'var(--accent-base, #5b8cff)',
        flexShrink: 0,
        pointerEvents: 'none',
        ...style,
      }}
    />
  )
}
