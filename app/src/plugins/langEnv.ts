/* oxlint-disable lingui/no-unlocalized-strings -- a storage key; nothing here is shown to a person. */
/**
 * What a window needs to find a plugin's language (M5 D33, Q2): Hew's
 * active locale, a way to hear it change, and a plugin's own storage for its
 * override. The editor's host and Settings > Plugins both use it.
 */

import { i18n } from '@lingui/core'
import { subscribe as subscribeLanguage } from '../i18n/language'
import { isTauri } from '../io/fileHost'
import { desktopStorage, webStorage } from './storageBackend'
import { invokeShell } from './storeAccess'

export interface LangEnv {
  /** Hew's language. */
  locale(): string
  /** Calls `fn` each time `locale` answers something else; returns the way
   *  to stop. */
  onLocaleChange(fn: () => void): () => void
  /** One key of a plugin's storage; null when it has none. */
  storageGet(id: string, key: string): Promise<string | null>
}

/** The plugin's storage key for its language override. */
export const LANG_OVERRIDE_KEY = 'hew.i18n.locale'

/** Calls `listener` when Hew's language (the active Lingui locale) is not
 *  the one it was last told of. Fed by the Language setting and by the
 *  activation that follows it, so the listener reads the new locale. */
export function onHewLocaleChange(listener: () => void): () => void {
  let last = i18n.locale
  const check = (): void => {
    if (i18n.locale === last) return
    last = i18n.locale
    listener()
  }
  const stopSetting = subscribeLanguage(check)
  const stopActive = i18n.on('change', check)
  return () => {
    stopSetting()
    stopActive()
  }
}

/** The app's own: Hew's active locale and this platform's plugin storage. */
export function defaultLangEnv(): LangEnv {
  let storage: ReturnType<typeof webStorage> | null = null
  return {
    locale: () => i18n.locale || 'en',
    onLocaleChange: onHewLocaleChange,
    storageGet: (id, key) => (storage ??= isTauri ? desktopStorage(invokeShell) : webStorage()).get(id, key),
  }
}
