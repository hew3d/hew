/* oxlint-disable lingui/no-unlocalized-strings -- log lines, error texts a plugin or the log reads, ids and MIME types; no person string here. */
/**
 * The host's side of the plugin window layer for one document window. It
 * takes the rows the host lists (`PluginWindowLayer`), adds what a window is
 * drawn from beyond them (the plugin's icon, the manifest's sizes, the
 * focus, raise and place requests) and publishes the result for `App.tsx` to
 * give `PluginWindowLayer`. It also makes each window's frame in the element
 * that layer mounts.
 *
 * Keyboard focus moves into a window only for an act of the person in Hew's
 * own UI (`byUser`). A plugin that opens or focuses a window by itself
 * raises it and leaves the keys where they are.
 */

import { errorForLog } from './pluginError'
import type { PlaceRequest } from '../panels/FloatingWindow'
import type { PluginWindowLayerProps, PluginWindows, PluginWindowView } from '../preview/pluginUiTypes'
import { iconDataUrl, localText, MAX_ICON_BYTES, NO_LANG } from './contributionView'
import type { ContributionStore } from './contributionStore'
import { packagePath, type PluginWindowLayer, type PluginWindowRow, type SurfaceChannel, type SurfaceInfo, type WindowChange } from './hostCore'
import type { PluginManifest, WindowContribution } from './types'

/** How long a window's frame waits for the element it goes in. */
const MOUNT_TIMEOUT_MS = 15_000
/** The size `size: 'default'` asks for when the manifest names none. */
const FALLBACK_SIZE: [number, number] = [340, 560]

export interface WindowStoreDeps {
  contributions: Pick<ContributionStore, 'snapshot' | 'subscribe'>
  /** A file of a plugin's package. */
  readFile(id: string, path: string): Promise<ArrayBuffer>
  /** The person pressed a window's close button. */
  closeWindow(plugin: string, window: string): void
  /** The person pressed Reload on a stopped plugin's window. */
  restartPlugin(plugin: string): Promise<void>
  /** Makes a window's frame inside `node`. */
  createFrame(node: HTMLElement, info: SurfaceInfo, onLoadAgain: () => void): Promise<SurfaceChannel>
  log(message: string): void
  mountTimeoutMs?: number
}

export interface WindowStore {
  /** `HostEnv.windowLayer`. */
  layer: PluginWindowLayer
  /** `HostEnv.openSurface`. */
  openSurface(info: SurfaceInfo, onLoadAgain: () => void): Promise<SurfaceChannel>
  /** What the app draws the layer from. */
  windows: PluginWindows
  /** Runs `fn` as the person's own act in Hew's UI: a window it opens or
   *  focuses before it returns takes the keyboard focus. */
  byUser<T>(fn: () => T): T
  dispose(): void
}

interface Drawn {
  focusNonce: number
  raiseNonce: number
  placeRequest: PlaceRequest | null
  /** The requests the window has not said it applied, oldest first,
   *  `placeRequest` last. */
  unplaced: PlaceRequest[]
  born: number
  focusOnOpen: boolean
}

interface Waiter {
  resolve(node: HTMLElement): void
  reject(error: Error): void
}

const keyOf = (plugin: string, window: string): string => `${plugin}/${window}`

/** `[width, height]` from a manifest, or null for anything else. */
function sizeOf(value: unknown): [number, number] | null {
  if (!Array.isArray(value) || value.length !== 2) return null
  const [w, h] = value as unknown[]
  return typeof w === 'number' && typeof h === 'number' && Number.isFinite(w) && Number.isFinite(h) ? [w, h] : null
}

/** The plugin icon's bytes as a `data:` URL, or null when it is too large. */
function pluginIconUrl(path: string, bytes: ArrayBuffer): string | null {
  const url = iconDataUrl(bytes.byteLength > MAX_ICON_BYTES ? new ArrayBuffer(MAX_ICON_BYTES + 1) : bytes)
  if (url === null) return null
  return /\.png$/i.test(path) ? url.replace('data:image/svg+xml;', 'data:image/png;') : url
}

export function createWindowStore(deps: WindowStoreDeps): WindowStore {
  let rows: PluginWindowRow[] = []
  const drawn = new Map<string, Drawn>()
  const frames = new Map<string, HTMLElement>()
  const waiters = new Map<string, Set<Waiter>>()
  const reloading = new Set<string>()
  /** Icons by plugin, for the manifest they were read under. */
  const icons = new Map<string, { manifest: PluginManifest; url: string | null }>()
  const subscribers = new Set<() => void>()
  let userActs = 0
  let nonce = 0
  let disposed = false

  const manifestOf = (id: string): PluginManifest | undefined => deps.contributions.snapshot().plugins.find((p) => p.id === id)?.manifest

  const declared = (id: string, window: string): WindowContribution | undefined => {
    const list = manifestOf(id)?.contributes?.windows
    return Array.isArray(list) ? list.find((w) => w?.id === window) : undefined
  }

  /** The plugin's icon as read so far; asks for it once per manifest. */
  function iconFor(id: string): string | null {
    const manifest = manifestOf(id)
    if (manifest === undefined) return icons.get(id)?.url ?? null
    const known = icons.get(id)
    if (known?.manifest === manifest) return known.url
    const entry = { manifest, url: known?.url ?? null }
    icons.set(id, entry)
    const path = typeof manifest.icon === 'string' ? packagePath(manifest.icon) : null
    if (path === null) entry.url = null
    else {
      void deps.readFile(id, path).then(
        (bytes) => {
          if (disposed || icons.get(id) !== entry) return
          entry.url = pluginIconUrl(path, bytes)
          publish()
        },
        () => {
          if (disposed || icons.get(id) !== entry) return
          entry.url = null
          publish()
        },
      )
    }
    return entry.url
  }

  const stateOf = (row: PluginWindowRow): PluginWindowView['state'] => {
    if (row.state === 'stopped') return { kind: 'stopped', reloading: reloading.has(row.plugin), ...(row.notice === undefined ? {} : { notice: row.notice }) }
    if (row.state === 'blocked') return { kind: 'blocked', reason: row.blocked ?? 'main_missing', ...(row.blockedLine === undefined ? {} : { line: row.blockedLine }) }
    return { kind: row.state }
  }

  const viewOf = (row: PluginWindowRow): PluginWindowView => {
    const window = declared(row.plugin, row.window)
    const { unplaced, ...state } = drawn.get(keyOf(row.plugin, row.window)) as Drawn
    return {
      plugin: row.plugin,
      window: row.window,
      pluginName: row.pluginName,
      title: row.title === '' ? localText(window?.title, deps.contributions.snapshot().langs?.get(row.plugin) ?? NO_LANG, row.window) : row.title,
      iconUrl: iconFor(row.plugin),
      state: stateOf(row),
      min: sizeOf(window?.min),
      defaultSize: sizeOf(window?.default),
      ...state,
      earlierPlaces: unplaced.slice(0, -1),
    }
  }

  const onClose = (plugin: string, window: string): void => deps.closeWindow(plugin, window)

  // Nothing drawn changes, so nothing is published.
  const onPlaced = (plugin: string, window: string, upTo: number): void => {
    const state = drawn.get(keyOf(plugin, window))
    if (state !== undefined) state.unplaced = state.unplaced.filter((r) => r.nonce > upTo)
  }

  const onReload = (plugin: string): void => {
    if (disposed || reloading.has(plugin)) return
    reloading.add(plugin)
    publish()
    void deps
      .restartPlugin(plugin)
      .catch((e: unknown) => deps.log(`Plugin ${plugin} could not be reloaded: ${errorForLog(e)}`))
      .finally(() => {
        reloading.delete(plugin)
        if (!disposed) publish()
      })
  }

  const onFrameMount = (plugin: string, window: string, node: HTMLElement | null): void => {
    const key = keyOf(plugin, window)
    if (node === null) {
      frames.delete(key)
      return
    }
    frames.set(key, node)
    const waiting = waiters.get(key)
    if (waiting === undefined) return
    // Looked at a step later: React's development checks give the element,
    // take it away and give it again in one go.
    queueMicrotask(() => {
      const now = frames.get(key)
      if (now === undefined) return
      for (const waiter of [...(waiters.get(key) ?? [])]) waiter.resolve(now)
    })
  }

  const build = (): PluginWindowLayerProps => ({ windows: rows.map(viewOf), onClose, onReload, onPlaced, onFrameMount })
  let current: PluginWindowLayerProps = build()
  function publish(): void {
    current = build()
    for (const fn of [...subscribers]) fn()
  }

  // A window listed before its plugin's manifest was published draws what
  // the manifest says once it is.
  const stopContributions = deps.contributions.subscribe(() => {
    if (rows.length > 0) publish()
  })

  const rejectWaiters = (key: string, why: string): void => {
    for (const waiter of [...(waiters.get(key) ?? [])]) waiter.reject(new Error(why))
  }

  /** The element window `key` is drawn in, once it is on the page. */
  function frameNode(key: string): Promise<HTMLElement> {
    const here = frames.get(key)
    if (here !== undefined) return Promise.resolve(here)
    return new Promise<HTMLElement>((resolve, reject) => {
      const list = waiters.get(key) ?? new Set<Waiter>()
      waiters.set(key, list)
      const done = (): void => {
        clearTimeout(limit)
        list.delete(waiter)
        if (list.size === 0) waiters.delete(key)
      }
      const waiter: Waiter = {
        resolve(node) {
          done()
          resolve(node)
        },
        reject(error) {
          done()
          reject(error)
        },
      }
      const limit = setTimeout(() => waiter.reject(new Error('the window was not drawn in time')), deps.mountTimeoutMs ?? MOUNT_TIMEOUT_MS)
      list.add(waiter)
    })
  }

  const layer: PluginWindowLayer = {
    show(next) {
      if (disposed) return
      rows = next
      const present = new Set(next.map((r) => keyOf(r.plugin, r.window)))
      for (const key of [...drawn.keys()]) {
        if (present.has(key)) continue
        drawn.delete(key)
        // The next opening of this window is drawn in an element of its own.
        frames.delete(key)
        rejectWaiters(key, 'the window closed')
      }
      for (const key of present) {
        if (!drawn.has(key)) drawn.set(key, { focusNonce: 0, raiseNonce: 0, placeRequest: null, unplaced: [], born: ++nonce, focusOnOpen: userActs > 0 })
      }
      publish()
    },
    focus(plugin, window) {
      const key = keyOf(plugin, window)
      const state = drawn.get(key)
      if (disposed || state === undefined) return
      drawn.set(key, userActs > 0 ? { ...state, focusNonce: state.focusNonce + 1 } : { ...state, raiseNonce: state.raiseNonce + 1 })
      publish()
    },
    set(plugin, window, change: WindowChange) {
      const key = keyOf(plugin, window)
      const state = drawn.get(key)
      if (disposed || state === undefined || (change.size === undefined && change.position === undefined)) return
      const request: PlaceRequest = { nonce: ++nonce }
      if (change.size !== undefined) {
        const [width, height] = change.size === 'default' ? (sizeOf(declared(plugin, window)?.default) ?? FALLBACK_SIZE) : change.size
        request.size = { width, height }
      }
      if (change.position !== undefined) {
        request.position = change.position === 'center' ? 'center' : { x: change.position[0], y: change.position[1] }
      }
      // One not applied yet is not lost: the window applies them in turn.
      drawn.set(key, { ...state, placeRequest: request, unplaced: [...state.unplaced, request] })
      publish()
    },
  }

  return {
    layer,
    async openSurface(info, onLoadAgain) {
      if (disposed) throw new Error('the plugin host has stopped')
      const node = await frameNode(keyOf(info.plugin, info.window))
      return deps.createFrame(node, info, onLoadAgain)
    },
    windows: {
      subscribe(fn) {
        subscribers.add(fn)
        return () => {
          subscribers.delete(fn)
        }
      },
      snapshot: () => current,
    },
    byUser(fn) {
      userActs++
      try {
        return fn()
      } finally {
        userActs--
      }
    },
    dispose() {
      if (disposed) return
      disposed = true
      stopContributions()
      for (const key of [...waiters.keys()]) rejectWaiters(key, 'the plugin host has stopped')
      rows = []
      drawn.clear()
      frames.clear()
      publish()
    },
  }
}
