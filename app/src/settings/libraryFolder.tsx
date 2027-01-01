/**
 * What the library-folder block of Settings shows, in the Settings page and in
 * the Mac window alike. The folder is read and changed through the storage
 * seam (io/libraryStore.ts).
 */

import { useEffect, useState } from 'react'
import { Trans, useLingui } from '@lingui/react/macro'
import { libraryStore } from '../io/libraryStore'
import { useLibrarySettingUnreadable } from '../panels/library/LibrarySettingUnreadable'

/** Brave with File System Access disabled (its default) simply doesn't
 * define showDirectoryPicker, but it does identify itself — so the note
 * can name the exact flag instead of a generic "not supported". */
function isBrave(): boolean {
  return typeof (navigator as { brave?: unknown }).brave !== 'undefined'
}

export function useLibraryFolder() {
  const store = libraryStore()
  const available = store.available()
  const canChoose = store.capabilities().canChooseFolder
  const [path, setPath] = useState<string | null>(null)
  const settingUnreadable = useLibrarySettingUnreadable()
  const [webMode, setWebMode] = useState<'browser' | 'folder' | null>(null)

  useEffect(() => {
    if (!available) return
    let cancelled = false
    const refresh = (): void => {
      store
        .folderInfo()
        .then(({ path: p }) => {
          if (!cancelled) setPath(p)
        })
        .catch(() => {
          /* best-effort — leave the last known path displayed */
        })
      void store
        .webStorage?.()
        .then(({ mode }) => {
          if (!cancelled) setWebMode(mode)
        })
        .catch(() => {})
    }
    refresh()
    const unsubscribe = store.subscribe(refresh)
    return () => {
      cancelled = true
      unsubscribe()
    }
    // `store` is the module-level singleton libraryStore() always returns —
    // its identity is stable, so it's deliberately not in the dep array.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [available])

  async function choose(): Promise<void> {
    if (!available) return
    try {
      const next = await store.chooseFolder()
      if (next !== null) setPath(next)
    } catch {
      /* cancelled or unsupported — leave the current path displayed */
    }
  }

  function useBrowserStorage(): void {
    void store.useBrowserStorage?.()
    setWebMode('browser')
  }

  return { available, canChoose, path, webMode, settingUnreadable, choose, useBrowserStorage }
}

export type LibraryFolderState = ReturnType<typeof useLibraryFolder>

/** The note under the folder, or null where there is nothing to say. */
export function useLibraryFolderNote({ available, canChoose, webMode }: LibraryFolderState) {
  const { t } = useLingui()
  if (!available) return <Trans>The library is not available in this browser.</Trans>
  if (webMode === 'browser') {
    return canChoose
      ? t`Items are stored by this browser on this device. Choose a folder to keep them as ordinary .hew files on disk instead — a cloud-synced folder makes the library follow you.`
      : isBrave()
        ? t`Items are stored by this browser on this device. Brave ships with the folder-picker API turned off — enable "File System Access API" at brave://flags to keep items as ordinary .hew files in a folder instead.`
        : t`Items are stored by this browser on this device. This browser doesn’t offer the folder-picker API needed to keep them on disk (Chrome and Edge do).`
  }
  if (webMode === 'folder') {
    return (
      <Trans>
        The library is ordinary .hew files in the folder you picked. The browser may ask for
        permission to it again after a restart.
      </Trans>
    )
  }
  return null
}
