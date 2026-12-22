/**
 * The mark and the notice for plugin updates (INDEX-PLAN I53, I54): the count
 * of installed plugins with an update, shared between windows through
 * localStorage, and the one toast per new version.
 *
 * The stored count's reader and the dot are `settings/pluginUpdateMark.tsx`,
 * which shared surfaces draw.
 */

import { i18n } from '@lingui/core'
import { msg, plural } from '@lingui/core/macro'
import { UPDATES_EVENT, UPDATES_KEY } from '../settings/pluginUpdateMark'
import { cleanText, MAX_NAME_CHARS } from './pluginText'
import type { ToastShown } from '../preview/pluginUiTypes'
import type { IndexView, PluginInstaller } from './types'

export { UPDATES_KEY, useStoredUpdateCount as useUpdateCount } from '../settings/pluginUpdateMark'
export const ANNOUNCED_KEY = 'hew.plugin.updates-announced'
/** The most plugins one notice names. */
const MAX_NAMED = 3

/** Writes the view's update count (zero while the list is off). */
export function writeUpdates(view: IndexView): void {
  try {
    localStorage.setItem(UPDATES_KEY, String(view.state === 'off' ? 0 : view.updates))
  } catch {
    /* storage unavailable: no mark */
    return
  }
  window.dispatchEvent(new Event(UPDATES_EVENT))
}

function readAnnounced(): Set<string> {
  try {
    const list: unknown = JSON.parse(localStorage.getItem(ANNOUNCED_KEY) ?? '[]')
    return new Set(Array.isArray(list) ? list.filter((k): k is string => typeof k === 'string') : [])
  } catch {
    return new Set()
  }
}

/** The names of the plugins a notice shows, joined; `rest` counts the rest.
 *  At most `MAX_NAMED` names are passed, so the shapes are written out. */
function listText(named: string[], rest: number): string {
  const [a = '', b = '', c = ''] = named
  if (rest > 0) return i18n._(msg`${a}, ${b}, ${c} and ${plural(rest, { one: '# more', other: '# more' })}`)
  if (named.length === 2) return i18n._(msg`${a} and ${b}`)
  if (named.length === 3) return i18n._(msg`${a}, ${b} and ${c}`)
  return a
}

function noticeText(entries: { name: string; version: string }[], platform?: 'shop'): string {
  const named = entries.slice(0, MAX_NAMED).map((e) => `${e.name} ${e.version}`)
  const rest = entries.length - named.length
  const list = listText(named, rest)
  const count = entries.length
  if (platform === 'shop') {
    return i18n._(msg`${list} ${plural(count, { one: 'is', other: 'are' })} available. Update in Settings > Plugins.`)
  }
  return i18n._(msg`${list} ${plural(count, { one: 'is', other: 'are' })} available. Update in Library > Plugins.`)
}

/** One toast for the `update` offers not announced yet. A version is
 *  remembered as announced once the toast is on screen; `pending` holds the
 *  ones still waiting to be. */
export function announceUpdates(
  view: IndexView,
  toast: (message: string) => void | ToastShown,
  pending: Set<string> = new Set(),
  platform?: 'shop',
): void {
  if (view.state === 'off') return
  const announced = readAnnounced()
  const fresh: { key: string; name: string; version: string }[] = []
  for (const { id, offer } of view.installed) {
    if (offer.kind !== 'update' || offer.version === undefined) continue
    const key = `${id}@${offer.version}`
    if (announced.has(key) || pending.has(key)) continue
    pending.add(key)
    const name = cleanText(view.plugins.find((p) => p.id === id)?.name ?? '', MAX_NAME_CHARS)
    fresh.push({ key, name: name === '' ? id : name, version: offer.version })
  }
  if (fresh.length === 0) return
  const mark = (): void => {
    const now = readAnnounced()
    for (const { key } of fresh) {
      now.add(key)
      pending.delete(key)
    }
    try {
      localStorage.setItem(ANNOUNCED_KEY, JSON.stringify([...now]))
    } catch {
      /* it may be said again next time */
    }
  }
  const later = toast(noticeText(fresh, platform))
  if (later) later(mark)
  else mark()
}

/** For the editor and Shop hosts: writes the mark and announces updates, now
 *  and after each change. It reads the cached view and never fetches.
 *  Returns the function that stops it. */
export function watchPluginUpdates(inst: PluginInstaller, toast: (message: string) => void | ToastShown, platform?: 'shop'): () => void {
  let stopped = false
  let latest = 0
  const pending = new Set<string>()
  const read = (): void => {
    const mine = ++latest
    void Promise.resolve()
      .then(() => inst.indexView())
      .then((view) => {
        if (stopped || mine !== latest) return
        writeUpdates(view)
        announceUpdates(view, toast, pending, platform)
      })
      .catch(() => {
        /* no view: the mark stays as it was */
      })
  }
  const off = inst.onChanged(read)
  // A fetch in another window, such as Settings, writes the count there.
  const onStorage = (e: StorageEvent): void => {
    if (e.key === UPDATES_KEY) read()
  }
  window.addEventListener('storage', onStorage)
  read()
  return () => {
    stopped = true
    off()
    window.removeEventListener('storage', onStorage)
  }
}
