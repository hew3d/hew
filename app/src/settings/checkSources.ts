/**
 * "Check for new and changed items" (Settings ▸ Folders, Windows Settings,
 * Get plugins, Settings ▸ Plugins): whether the
 * Library looks at the sources you added when it opens, and says what is new
 * or changed there (docs/design/shared-library-sources.md 7.4, 7.5). On by
 * default. Stored like `libraryUpdates.ts`: localStorage, with a change
 * reaching every open window through the `storage` event.
 *
 * With this off nothing is checked by itself; pressing Refresh on a source
 * still checks it.
 */

import { msg } from '@lingui/core/macro'
import { useLayoutEffect, useState } from 'react'

/**
 * The one label and help text for the check-sources switch, shared by
 * Settings > Folders, Windows Settings, Get plugins and Settings > Plugins.
 * The stored key does not change.
 */
export const CHECK_SOURCES_LABEL = msg`Check for new and changed items`
export const CHECK_SOURCES_HELP = msg`Hew checks your Library sources and the plugin list when it starts and when you open the Library. Turn this off and Hew checks only when you press Refresh.`

const STORAGE_KEY = 'hew.settings.checkSources'
const CHANGE_EVENT = 'hew:check-sources'

/** Whether the Library checks sources when it opens (default true). */
export function getCheckSources(): boolean {
  try {
    return localStorage.getItem(STORAGE_KEY) !== 'false'
  } catch {
    return true
  }
}

export function setCheckSources(on: boolean): void {
  try {
    localStorage.setItem(STORAGE_KEY, on ? 'true' : 'false')
  } catch {
    /* storage unavailable: the choice lasts until the window closes */
  }
  window.dispatchEvent(new Event(CHANGE_EVENT))
}

/** The setting, kept current across this window and the Settings window. */
export function useCheckSources(): boolean {
  const [on, setOn] = useState(getCheckSources)
  // A layout effect: listening by the time the switch is on screen, so a change
  // made right then (here or in another window) is not missed.
  useLayoutEffect(() => {
    const read = (): void => setOn(getCheckSources())
    const onStorage = (e: StorageEvent): void => {
      if (e.key === null || e.key === STORAGE_KEY) read()
    }
    window.addEventListener(CHANGE_EVENT, read)
    window.addEventListener('storage', onStorage)
    return () => {
      window.removeEventListener(CHANGE_EVENT, read)
      window.removeEventListener('storage', onStorage)
    }
  }, [])
  return on
}
