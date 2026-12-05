/* oxlint-disable lingui/no-unlocalized-strings -- storage keys and event names; nothing here is shown to a person. */
/**
 * What Hew itself keeps about a plugin's UI: whether the person hid a
 * contributed toolbar, and where each of its windows was last. In `localStorage` under
 * `hew.pluginui.<plugin id>/`, apart from anything a plugin can read or
 * write, and shared by every window.
 *
 * As the settings do (`settings/view.ts`): web tabs hear each other through
 * `storage` events, and desktop windows, which do not share those, through
 * the `settings-changed` event.
 */

import { isTauri } from '../io/fileHost'

const PREFIX = 'hew.pluginui.'
/** This module's key in a `settings-changed` payload. */
const PAYLOAD_KEY = 'pluginUiState'
const HIDDEN = 'hidden'

const toolbarKey = (pluginId: string, toolbarId: string): string => `${PREFIX}${pluginId}/toolbar/${toolbarId}`

/** Where a window's last place and size are kept. */
export const windowStateKey = (pluginId: string, windowId: string): string => `${PREFIX}${pluginId}/window/${windowId}`

const subscribers = new Set<() => void>()
let version = 0

/** A number that changes with each change this window has heard of. */
export const pluginUiStateVersion = (): number => version

function changed(): void {
  version++
  for (const fn of [...subscribers]) fn()
}

function broadcast(): void {
  if (!isTauri) return
  import('@tauri-apps/api/event')
    .then(({ emit }) => emit('settings-changed', { [PAYLOAD_KEY]: true }))
    .catch(() => {
      /* the other windows read the setting when they next draw */
    })
}

export function toolbarShown(pluginId: string, toolbarId: string): boolean {
  try {
    return localStorage.getItem(toolbarKey(pluginId, toolbarId)) !== HIDDEN
  } catch {
    return true
  }
}

export function setToolbarShown(pluginId: string, toolbarId: string, shown: boolean): void {
  try {
    if (shown) localStorage.removeItem(toolbarKey(pluginId, toolbarId))
    else localStorage.setItem(toolbarKey(pluginId, toolbarId), HIDDEN)
  } catch {
    /* no storage: the setting does not last */
  }
  changed()
  broadcast()
}

/** Removes the keys under the prefix whose plugin id `gone` answers true
 *  for. */
function removeWhere(gone: (pluginId: string) => boolean): void {
  try {
    const keys: string[] = []
    for (let i = 0; i < localStorage.length; i++) {
      const key = localStorage.key(i)
      if (key === null || !key.startsWith(PREFIX)) continue
      const rest = key.slice(PREFIX.length)
      const slash = rest.indexOf('/')
      if (slash > 0 && gone(rest.slice(0, slash))) keys.push(key)
    }
    for (const key of keys) localStorage.removeItem(key)
  } catch {
    /* no storage: nothing is kept */
  }
}

/** For a plugin that was uninstalled. */
export function removePluginUiState(pluginId: string): void {
  removeWhere((id) => id === pluginId)
}

/** Drops what is kept for any plugin not in `present`, the ids of a
 *  listing that was read whole. */
export function sweepPluginUiState(present: ReadonlySet<string>): void {
  removeWhere((id) => !present.has(id))
}

/** Calls `fn` after a change made in this window or another. */
export function subscribePluginUiState(fn: () => void): () => void {
  const mine = (): void => fn()
  subscribers.add(mine)
  const onStorage = (ev: StorageEvent): void => {
    if (ev.key?.startsWith(PREFIX) !== true) return
    version++
    fn()
  }
  if (typeof window !== 'undefined') window.addEventListener('storage', onStorage)
  let stopped = false
  let unlisten: (() => void) | null = null
  if (isTauri) {
    import('@tauri-apps/api/event')
      .then(({ listen }) =>
        listen<Record<string, unknown> | null>('settings-changed', (event) => {
          if (event.payload === null || typeof event.payload !== 'object' || !(PAYLOAD_KEY in event.payload)) return
          version++
          fn()
        }),
      )
      .then((off) => {
        if (stopped) off()
        else unlisten = off
      })
      .catch(() => {
        /* no event bridge */
      })
  }
  return () => {
    stopped = true
    subscribers.delete(mine)
    if (typeof window !== 'undefined') window.removeEventListener('storage', onStorage)
    unlisten?.()
  }
}
