/**
 * `hew.surfaces` in the background: the plugin's open windows, each with the
 * port straight to its page (the host hands one end to each side), the calls
 * pages make of the background's handlers, and the events it posts back.
 *
 * A call from a window is not a forward: nothing here ties its bus calls to
 * one.
 */

import { HewRefusal } from './refusal'
import { NAME, RUNTIME_LIMITS, type BackgroundToPage } from './protocol'

export interface SurfaceContext {
  window: string
  surface: number
  /** Aborts when the page cancels the call (or it times out there), the
   *  window goes, or the plugin stops. */
  signal: AbortSignal
}

export type SurfaceHandler = (params: any, ctx: SurfaceContext) => unknown

export interface Surfaces {
  /** Answers calls a window makes of `name`; registering a name again
   *  replaces its handler. */
  handle(name: string, fn: SurfaceHandler): void
  /** Sends `event` to the window's page; false when it is not open. Throws
   *  when `data` cannot be cloned. */
  post(window: string, event: string, data?: unknown, transfer?: ArrayBuffer[]): boolean
  /** Marks a handler's return value so `buffers` are moved, not copied. */
  transfer<T>(value: T, buffers: ArrayBuffer[]): T
  list(): { window: string; surface: number }[]
}

export interface SurfaceHub {
  api: Surfaces
  open(window: string, surface: number, port: MessagePort): void
  gone(surface: number): void
  closeAll(): void
}

const cut = (text: string, max: number): string => (text.length > max ? text.slice(0, max - 1) + '…' : text)

interface Page {
  window: string
  surface: number
  port: MessagePort
  calls: Map<number, AbortController>
  closed: boolean
}

export function createSurfaceHub(): SurfaceHub {
  const handlers = new Map<string, SurfaceHandler>()
  /** By surface number, in the order they opened. */
  const pages = new Map<number, Page>()
  const transfers = new WeakMap<object, ArrayBuffer[]>()

  const close = (page: Page): void => {
    page.closed = true
    pages.delete(page.surface)
    for (const controller of page.calls.values()) controller.abort()
    page.calls.clear()
    page.port.onmessage = null
    page.port.close()
  }

  const answer = (page: Page, message: BackgroundToPage, transfer: Transferable[] = []): void => {
    page.port.postMessage(message, transfer)
  }

  const refuse = (page: Page, id: number, name: string, message: string, detail: unknown = null): void => {
    answer(page, { t: 'reply', id, ok: false, error: { name, message: cut(message, RUNTIME_LIMITS.refusalExplanationChars), detail } })
  }

  const messageOf = (e: unknown): string => {
    try {
      return e instanceof Error ? e.message : String(e)
    } catch {
      return 'a value that could not be read'
    }
  }

  const fail = (page: Page, id: number, e: unknown): void => {
    if (e instanceof HewRefusal) {
      try {
        refuse(page, id, e.name, e.explanation, e.detail)
        return
      } catch (uncloneable) {
        e = uncloneable
      }
    }
    refuse(page, id, 'handler_failed', messageOf(e))
  }

  /** Ends the call `id` unless it was cancelled or its window went. */
  const finish = (page: Page, id: number, controller: AbortController, then: () => void): void => {
    if (page.closed || page.calls.get(id) !== controller) return
    page.calls.delete(id)
    then()
  }

  const onCall = (page: Page, data: unknown): void => {
    if (typeof data !== 'object' || data === null) return
    const m = data as { t?: unknown; id?: unknown; name?: unknown; params?: unknown }
    const id = m.id
    if (typeof id !== 'number') return
    if (m.t === 'cancel') {
      const controller = page.calls.get(id)
      page.calls.delete(id)
      controller?.abort()
      return
    }
    if (m.t !== 'call' || !Number.isSafeInteger(id) || typeof m.name !== 'string' || !NAME.test(m.name) || page.calls.has(id)) {
      refuse(page, id, 'invalid_call', 'The call was not understood.')
      return
    }
    if (page.calls.size >= RUNTIME_LIMITS.surfaceCallsOpen) {
      refuse(page, id, 'too_many_calls', `A window may have at most ${RUNTIME_LIMITS.surfaceCallsOpen} calls at once.`)
      return
    }
    const handler = handlers.get(m.name)
    if (handler === undefined) {
      refuse(page, id, 'no_handler', `The plugin has no handler "${m.name}".`)
      return
    }
    const controller = new AbortController()
    page.calls.set(id, controller)
    let result: unknown
    try {
      result = handler(m.params, { window: page.window, surface: page.surface, signal: controller.signal })
    } catch (e) {
      finish(page, id, controller, () => fail(page, id, e))
      return
    }
    Promise.resolve(result).then(
      (value) =>
        finish(page, id, controller, () => {
          const marked = typeof value === 'object' && value !== null ? transfers.get(value) : undefined
          if (marked !== undefined) transfers.delete(value as object)
          try {
            answer(page, { t: 'reply', id, ok: true, value }, marked ?? [])
          } catch (e) {
            refuse(page, id, 'handler_failed', messageOf(e))
          }
        }),
      (e: unknown) => finish(page, id, controller, () => fail(page, id, e)),
    )
  }

  const checkName = (name: unknown): void => {
    if (typeof name !== 'string' || !NAME.test(name)) throw new TypeError('a name is 1 to 64 of letters, digits, "_", ".", ":" and "-"')
  }

  return {
    api: {
      handle(name, fn) {
        checkName(name)
        if (typeof fn !== 'function') throw new TypeError('a handler is a function')
        handlers.set(name, fn)
      },
      post(window, event, data, transfer) {
        checkName(event)
        let page: Page | undefined
        for (const p of pages.values()) if (p.window === window) page = p
        if (page === undefined) return false
        answer(page, { t: 'event', name: event, data }, transfer ?? [])
        return true
      },
      transfer(value, buffers) {
        if (typeof value === 'object' && value !== null) transfers.set(value, [...buffers])
        return value
      },
      list: () => [...pages.values()].map((p) => ({ window: p.window, surface: p.surface })),
    },
    open(window, surface, port) {
      // A window has one page: a new one takes the place of any left.
      for (const old of [...pages.values()]) if (old.window === window) close(old)
      const page: Page = { window, surface, port, calls: new Map(), closed: false }
      pages.set(surface, page)
      port.onmessage = (e: MessageEvent) => onCall(page, e.data)
      port.start()
    },
    gone(surface) {
      const page = pages.get(surface)
      if (page !== undefined) close(page)
    },
    closeAll() {
      for (const page of [...pages.values()]) close(page)
    },
  }
}
