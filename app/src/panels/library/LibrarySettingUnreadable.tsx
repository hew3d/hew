/**
 * The desktop app's Library while its folder setting cannot be read: says so
 * and offers the folder picker. Which folder is the Library is not known, so
 * nothing is read from or saved into one until a folder is chosen.
 */

import { Trans } from '@lingui/react/macro'
import { useEffect, useState } from 'react'
import { libraryStore } from '../../io/libraryStore'

/** Whether the Library setting cannot be read; re-asked when it changes. */
export function useLibrarySettingUnreadable(): boolean {
  const [unreadable, setUnreadable] = useState(false)
  useEffect(() => {
    const store = libraryStore()
    // A store that cannot describe its folder has no setting to fail to read.
    if (!store.available() || store.folderInfo === undefined) return
    let cancelled = false
    const refresh = (): void => {
      store.folderInfo().then(
        (info) => {
          if (!cancelled) setUnreadable(info.unreadable === true)
        },
        () => {},
      )
    }
    refresh()
    const unsubscribe = store.subscribe(refresh)
    return () => {
      cancelled = true
      unsubscribe()
    }
  }, [])
  return unreadable
}

export function LibrarySettingUnreadable() {
  return (
    <div className="hwlib__action-error" role="alert" data-testid="library-setting-unreadable">
      <div style={{ marginBottom: '8px' }}>
        <Trans>Hew could not read the Library setting</Trans>
      </div>
      <button
        type="button"
        onClick={() => {
          // A canceled or failed pick leaves this notice in place.
          void libraryStore()
            .chooseFolder()
            .catch(() => {})
        }}
      >
        <Trans>Choose Folder…</Trans>
      </button>
    </div>
  )
}
