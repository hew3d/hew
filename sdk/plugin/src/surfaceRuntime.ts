/**
 * What `globalThis.hew` is in a plugin window's page: the call and event
 * channel to the plugin's background, the window's params, and the units and
 * theme the host pushes.
 *
 * It shares its realm with the page, so it takes the port's methods and the
 * message data getter when it is made, before any package script runs: a
 * page that replaces them afterwards does not get the port from it. Nothing
 * is delivered from the port until `start`, so a listener the page registers
 * at top level misses nothing.
 */

import { HewRefusal } from './refusal'
import { createRealmState, type ThemeName } from './realmState'
import { createUnits, type HewUnits } from './units'
import { createI18n, type I18n } from './i18n'
import { NAME, REFUSAL_NAME, RUNTIME_LIMITS, type HostToSurface, type PageToBackground } from './protocol'

export interface PageHew {
  readonly plugin: { id: string; version: string }
  readonly window: {
    id: string
    readonly params: unknown
    onParams(fn: (params: unknown) => void): () => void
  }
  readonly background: {
    call(name: string, params?: unknown, opts?: { timeout_ms?: number; transfer?: ArrayBuffer[] }): Promise<unknown>
    on(event: string, fn: (data: any) => void): () => void
  }
  readonly units: HewUnits
  /** The plugin's languages, as in the background. `setLocale` goes to the
   *  background, which asks the host. */
  readonly i18n: I18n
  readonly t: I18n['t']
  readonly theme: ThemeName
  onThemeChange(fn: (theme: ThemeName) => void): () => void
}

export interface SurfaceRuntimeEnv {
  plugin: { id: string; version: string }
  /** `params` is JSON text. */
  window: { id: string; params: string }
  /** The page's end of the port to the background. */
  port: MessagePort
  reportError(message: string, stack?: string): void
}

export interface SurfaceRuntime {
  hew: PageHew
  /** A `units`, `theme`, `locale`, `params` or `stopped` message from the host. */
  receive(message: HostToSurface): void
  /** Lets what the background sent through. */
  start(): void
}

interface Pending {
  resolve(value: unknown): void
  reject(e: HewRefusal): void
  timer: ReturnType<typeof setTimeout>
}

const STOPPED = 'The plugin stopped, so the call has no answer.'

export function createSurfaceRuntime(env: SurfaceRuntimeEnv): SurfaceRuntime {
  const port = env.port
  const postToPort = port.postMessage.bind(port) as (message: PageToBackground, transfer: Transferable[]) => void
  const listenToPort = port.addEventListener.bind(port)
  const startPort = port.start.bind(port)
  const apply = Reflect.apply
  const dataGetter = typeof MessageEvent === 'function' ? Object.getOwnPropertyDescriptor(MessageEvent.prototype, 'data')?.get : undefined
  const parse = JSON.parse
  const dataOf = (ev: MessageEvent): unknown => {
    if (dataGetter !== undefined) {
      try {
        return apply(dataGetter, ev, [])
      } catch {
        /* not one of this realm's events */
      }
    }
    return ev.data
  }

  const describe = (e: unknown): { message: string; stack: string | undefined } => {
    try {
      if (e instanceof Error) return { message: `${e.name}: ${e.message}`, stack: e.stack }
      return { message: String(e), stack: undefined }
    } catch {
      return { message: 'a value that could not be read', stack: undefined }
    }
  }
  const report = (what: string, e: unknown): void => {
    const { message, stack } = describe(e)
    env.reportError(`${what} threw: ${message}`, stack)
  }

  const state = createRealmState(report)
  const readParams = (text: string): unknown => {
    try {
      return parse(text)
    } catch {
      return {}
    }
  }
  let params = readParams(env.window.params)
  const paramsListeners = new Set<(params: unknown) => void>()
  const eventListeners = new Map<string, Set<(data: unknown) => void>>()

  const pending = new Map<number, Pending>()
  let lastId = 0
  let stopped = false

  const settle = (id: number): Pending | undefined => {
    const entry = pending.get(id)
    if (entry !== undefined) {
      pending.delete(id)
      clearTimeout(entry.timer)
    }
    return entry
  }

  const onPort = (ev: MessageEvent): void => {
    const m = dataOf(ev) as { t?: unknown; id?: unknown; ok?: unknown; value?: unknown; error?: unknown; name?: unknown; data?: unknown } | null
    if (m === null || typeof m !== 'object') return
    if (m.t === 'reply') {
      const entry = typeof m.id === 'number' ? settle(m.id) : undefined
      if (entry === undefined) return
      if (m.ok === true) {
        entry.resolve(m.value)
        return
      }
      const error = (m.error ?? {}) as { name?: unknown; message?: unknown; detail?: unknown }
      const name = typeof error.name === 'string' && REFUSAL_NAME.test(error.name) ? error.name : 'handler_failed'
      entry.reject(new HewRefusal(name, typeof error.message === 'string' ? error.message : 'The call failed.', error.detail))
      return
    }
    if (m.t === 'event' && typeof m.name === 'string') {
      for (const fn of [...(eventListeners.get(m.name) ?? [])]) {
        try {
          fn(m.data)
        } catch (e) {
          report(`a listener for ${m.name}`, e)
        }
      }
    }
  }

  const call = (name: string, callParams?: unknown, opts?: { timeout_ms?: number; transfer?: ArrayBuffer[] }): Promise<unknown> =>
    new Promise((resolve, reject) => {
      const refused = (refusal: string, explanation: string): void => reject(new HewRefusal(refusal, explanation))
      if (stopped) return refused('background_stopped', STOPPED)
      const timeout = opts?.timeout_ms ?? RUNTIME_LIMITS.surfaceCallTimeoutMs
      const transfer = opts?.transfer ?? []
      if (typeof name !== 'string' || !NAME.test(name)) return refused('invalid_call', 'That is not a call name.')
      if (!Number.isInteger(timeout) || timeout < 1 || timeout > RUNTIME_LIMITS.surfaceCallTimeoutMaxMs) {
        return refused('invalid_call', `timeout_ms is a whole number from 1 to ${RUNTIME_LIMITS.surfaceCallTimeoutMaxMs}.`)
      }
      if (!Array.isArray(transfer)) return refused('invalid_call', 'transfer is a list of ArrayBuffers.')
      if (pending.size >= RUNTIME_LIMITS.surfaceCallsOpen) {
        return refused('too_many_calls', `A window may have at most ${RUNTIME_LIMITS.surfaceCallsOpen} calls at once.`)
      }
      const id = ++lastId
      try {
        postToPort({ t: 'call', id, name, params: callParams }, transfer)
      } catch (e) {
        return refused('invalid_call', `The call could not be sent: ${describe(e).message}`)
      }
      const timer = setTimeout(() => {
        if (settle(id) === undefined) return
        postToPort({ t: 'cancel', id }, [])
        refused('timeout', `The plugin did not answer within ${timeout} ms.`)
      }, timeout)
      pending.set(id, { resolve, reject, timer })
    })

  const subscribe = <T>(set: Set<T>, fn: T): (() => void) => {
    if (typeof fn !== 'function') throw new TypeError('a listener is a function')
    set.add(fn)
    return () => {
      set.delete(fn)
    }
  }

  const i18n = createI18n({
    setLocale: (tag) => call('hew.i18n.set_locale', { locale: tag }),
    report,
  })

  const hew: PageHew = {
    plugin: { id: env.plugin.id, version: env.plugin.version },
    window: {
      id: env.window.id,
      get params() {
        return params
      },
      onParams: (fn) => subscribe(paramsListeners, fn),
    },
    background: {
      call,
      on(event, fn) {
        if (typeof event !== 'string' || !NAME.test(event)) throw new TypeError('an event name is 1 to 64 of letters, digits, "_", ".", ":" and "-"')
        let set = eventListeners.get(event)
        if (set === undefined) {
          set = new Set()
          eventListeners.set(event, set)
        }
        return subscribe(set, fn)
      },
    },
    units: createUnits(state),
    i18n: i18n.api,
    t: i18n.api.t,
    get theme() {
      return state.theme() ?? 'dark'
    },
    onThemeChange: (fn) => state.onThemeChange(fn),
  }

  let started = false
  return {
    hew,
    receive(message) {
      switch (message.t) {
        case 'units':
          state.receiveUnits(message)
          return
        case 'theme':
          state.receiveTheme(message)
          return
        case 'locale':
          i18n.receive(message)
          return
        case 'params': {
          if (typeof message.params !== 'string') return
          params = readParams(message.params)
          for (const fn of [...paramsListeners]) {
            try {
              fn(params)
            } catch (e) {
              report('a params listener', e)
            }
          }
          return
        }
        case 'stopped': {
          stopped = true
          for (const id of [...pending.keys()]) settle(id)?.reject(new HewRefusal('background_stopped', STOPPED))
          return
        }
      }
    },
    start() {
      if (started) return
      started = true
      listenToPort('message', onPort as EventListener)
      startPort()
    },
  }
}
