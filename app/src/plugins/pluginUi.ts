/**
 * The seam a window draws plugin menus through: one object over this
 * window's contributions store, the toolbar settings and the host's action
 * runner. The host makes one when it starts and hands it to the window.
 */

import type { PluginUi } from '../preview/pluginUiTypes'
import type { ContributionStore, ContributionsSnapshot } from './contributionStore'
import { announceBusy } from '../api/busyState'
import { parseItemId, pluginBadge, viewContributions, whenContextFrom } from './contributionView'
import type { PluginHost } from './hostCore'
import { pluginUiStateVersion, setToolbarShown, subscribePluginUiState, toolbarShown } from './pluginUiState'

export type { PluginUi }

/** The two ids of a toolbar's key; neither holds a `/`. */
function splitKey(key: string): [string, string] {
  const slash = key.indexOf('/')
  return [key.slice(0, slash), key.slice(slash + 1)]
}

export function createPluginUi({
  store,
  host,
  noWindows,
}: {
  store: ContributionStore
  host: Pick<PluginHost, 'runAction'>
  /** Whether plugin windows cannot open here now (`ViewEnv.noWindows`),
   *  and how to hear that the answer may have changed. Absent: they can. */
  noWindows?: { now(): boolean; subscribe(fn: () => void): () => void }
}): PluginUi {
  let revision = 0
  let seen: ContributionsSnapshot = store.snapshot()
  let seenState = pluginUiStateVersion()
  let seenNoWindows = noWindows?.now() === true
  return {
    subscribe(fn) {
      const stopStore = store.subscribe(fn)
      const stopState = subscribePluginUiState(fn)
      const stopWindows = noWindows?.subscribe(fn)
      return () => {
        stopStore()
        stopState()
        stopWindows?.()
      }
    },
    revision() {
      const blocked = noWindows?.now() === true
      if (store.snapshot() !== seen || pluginUiStateVersion() !== seenState || blocked !== seenNoWindows) {
        seen = store.snapshot()
        seenState = pluginUiStateVersion()
        seenNoWindows = blocked
        revision++
      }
      return revision
    },
    view({ app, theme, busyReason }) {
      return viewContributions(store.snapshot(), {
        when: whenContextFrom(app),
        theme,
        toolbarShown: (key) => toolbarShown(...splitKey(key)),
        ...(noWindows?.now() === true ? { noWindows: true } : {}),
        ...(busyReason === undefined ? {} : { busyReason }),
      })
    },
    async run(itemId, app) {
      const target = parseItemId(itemId)
      if (target === null) return 'disabled'
      const outcome = await host.runAction(target.plugin, target.action, whenContextFrom(app))
      if (outcome === 'busy') announceBusy()
      return outcome
    },
    setToolbarShown(key, shown) {
      setToolbarShown(...splitKey(key), shown)
    },
    originBadge(connection) {
      return pluginBadge(store.snapshot(), connection)
    },
  }
}
