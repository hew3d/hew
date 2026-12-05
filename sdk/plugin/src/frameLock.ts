/**
 * Makes the desktop shell's bridge inert in a plugin frame, before any code
 * of the plugin's runs there.
 *
 * On Windows the webview gives every frame, sandboxed ones included, the
 * shell's bridge: `__TAURI_INTERNALS__`, `ipc`, `isTauri` and two event
 * globals, all defined non-configurable, so none can be removed. What can be
 * done is to take away every global the bridge looks up after its invoke key
 * is in scope (`Headers`, `fetch`, `JSON`, `Object.prototype.__TAURI_TO_IPC_KEY__`,
 * `chrome.webview`), so a call throws before the key reaches anything a page
 * can hook, and to drop the dialog wrappers (`alert`, `confirm`) that hold
 * invoke references. Each name is redefined non-configurable and
 * non-writable with an inert value; non-configurable matters as much as the
 * value, because a page's top-level `let Headers` then throws a SyntaxError
 * instead of shadowing it for every script.
 *
 * Two places run it: the boot script, first, in both kinds of frame on every
 * platform; and the desktop shell's all-frames init script (preview builds),
 * which reaches the frames a plugin makes itself. The second run finds every
 * name already fixed, which is fine: each lock is judged by its end state,
 * never by whether its own `defineProperty` threw.
 *
 * On Linux and macOS the bridge is `webkit.messageHandlers`; the same rule
 * applies to `webkit`. Where a holder cannot be replaced, its bridge member
 * is removed, or failing that frozen, which is reported as a residual.
 */

/** The message a blocked call throws. */
export const BLOCKED = 'blocked in a plugin frame'

/** The own property every inert function carries, naming its kind. */
export const INERT = 'hewInert'

export interface FrameLock {
  /** The frame held a shell bridge before the lock ran. */
  bridge: boolean
  /** Names whose lock did not take, judged by end state. */
  failed: string[]
  /** Locks that took only in their weaker form: a bridge object frozen in
   *  place because its holder could not be replaced. */
  residual: string[]
}

/** The WebRTC constructors every plugin frame has poisoned (R46). */
export const RTC: readonly string[] = ['RTCPeerConnection', 'webkitRTCPeerConnection', 'RTCDataChannel', 'RTCSessionDescription', 'RTCIceCandidate']

/** What a window's page may not start (R47): its Workers would get none
 *  of the background's lockdown. */
export const WORKERS: readonly string[] = ['Worker', 'SharedWorker']

type Kind = 'poison' | 'noop' | 'false'
type Bag = Record<PropertyKey, unknown>

export function lockFrame(w: Window & typeof globalThis): FrameLock {
  'use strict'
  const O = w.Object
  const gopd = O.getOwnPropertyDescriptor
  const failed: string[] = []
  const residual: string[] = []

  const read = (f: () => unknown): unknown => {
    try {
      return f()
    } catch {
      return undefined
    }
  }
  const isObject = (v: unknown): v is Bag => (typeof v === 'object' && v !== null) || typeof v === 'function'
  const bridge =
    read(() => gopd(w, '__TAURI_INTERNALS__')) !== undefined ||
    read(() => gopd(w, 'isTauri')) !== undefined ||
    read(() => gopd(w, 'ipc')) !== undefined ||
    read(() => (w as unknown as { chrome?: Bag }).chrome?.webview) !== undefined ||
    read(() => (w as unknown as { webkit?: Bag }).webkit?.messageHandlers) !== undefined

  const inert = (kind: Kind): unknown => {
    const f =
      kind === 'poison'
        ? function blocked(): never {
            throw new TypeError(BLOCKED)
          }
        : kind === 'noop'
          ? function noop(): void {}
          : function no(): boolean {
              return false
            }
    O.defineProperty(f, INERT, { value: kind })
    O.freeze(f.prototype)
    return O.freeze(f)
  }
  const isInert = (kind: Kind) => (v: unknown): boolean => typeof v === 'function' && read(() => gopd(v, INERT)?.value) === kind
  const isEmpty = (v: unknown): boolean =>
    typeof v === 'object' && v !== null && O.isFrozen(v) && O.getPrototypeOf(v) === null && Reflect.ownKeys(v).length === 0

  const lock = (obj: object, name: string, value: unknown): void => {
    try {
      O.defineProperty(obj, name, { value, writable: false, enumerable: false, configurable: false })
    } catch {
      /* already fixed: the end state decides */
    }
  }
  /** `obj[name]` is a non-configurable, non-writable data property whose
   *  value passes `test`. */
  const fixed = (obj: object, name: string, test: (v: unknown) => boolean): boolean => {
    const d = read(() => gopd(obj, name)) as PropertyDescriptor | undefined
    return d !== undefined && d.configurable === false && 'value' in d && d.writable === false && test(d.value)
  }
  const ensure = (obj: object, name: string, value: unknown, test: (v: unknown) => boolean, label = name): void => {
    lock(obj, name, value)
    if (!fixed(obj, name, test)) failed.push(label)
  }

  // 1-2. The network the bridge's custom-protocol path uses.
  const poison = inert('poison')
  const poisoned = isInert('poison')
  for (const name of ['Headers', 'fetch', 'XMLHttpRequest']) ensure(w, name, poison, poisoned)
  const nav = read(() => w.Navigator.prototype) as object | undefined
  if (nav !== undefined) ensure(nav, 'sendBeacon', poison, poisoned, 'Navigator.prototype.sendBeacon')

  // 3. WebRTC (CB-RULINGS R46): a peer connection sends datagrams to any
  // address the page names, past the frame's `connect-src 'none'`. Locked
  // where the engine has it and pinned where it does not, so a page cannot
  // bring its own in under the name either.
  for (const name of RTC) ensure(w, name, poison, poisoned)

  // 4. The replacer's hook on every object.
  ensure(O.prototype, '__TAURI_TO_IPC_KEY__', undefined, (v) => v === undefined, 'Object.prototype.__TAURI_TO_IPC_KEY__')

  // 5. The JSON the postMessage path serializes the key with.
  const json = w.JSON
  try {
    O.freeze(json)
  } catch {
    /* judged below */
  }
  ensure(w, 'JSON', json, (v) => v === json && O.isFrozen(v))

  // 8. The dialog wrappers.
  ensure(w, 'alert', inert('noop'), isInert('noop'))
  ensure(w, 'confirm', inert('false'), isInert('false'))

  // 6-7. The webview's own message channel and its holder.
  // The member is removed from the original holder and from every prototype
  // that defines it (WebKit's `messageHandlers` is a getter on
  // `WebKitNamespace.prototype`), even when the holder itself is replaced:
  // WebKitGTK reports `window.webkit` non-configurable in a frame, yet lets a
  // page delete or redefine it, and a deleted name may come back.
  const removeMember = (h: Bag, member: string): boolean => {
    let ok = true
    for (let o: object | null = h; o !== null && o !== O.prototype; o = O.getPrototypeOf(o)) {
      const own = read(() => gopd(o as object, member)) as PropertyDescriptor | undefined
      if (own === undefined) {
        // Pinned on the holder itself where it can be (a frozen holder, such
        // as one an earlier run put there, needs nothing).
        if (o === h) lock(o, member, undefined)
        continue
      }
      if (own.configurable === true) lock(o, member, undefined)
      if (!fixed(o, member, (v) => v === undefined)) ok = false
    }
    return ok && read(() => h[member]) === undefined
  }
  const holder = (name: string, member: string): void => {
    const empty = O.freeze(O.create(null))
    const h = read(() => (w as unknown as Bag)[name])
    const removed = isObject(h) ? removeMember(h, member) : true
    // Only a holder that says it can be replaced is: redefining WebKitGTK's
    // `webkit` hands back a fresh namespace object without the removal.
    const d = read(() => gopd(w, name)) as PropertyDescriptor | undefined
    if (d === undefined || d.configurable === true) lock(w, name, empty)
    if (fixed(w, name, isEmpty) && removed) return
    if (!isObject(h)) {
      failed.push(name)
      return
    }
    if (removed) return
    const inner = read(() => h[member])
    if (isObject(inner)) {
      try {
        O.freeze(inner)
      } catch {
        /* judged below */
      }
      if (O.isFrozen(inner)) {
        residual.push(`${name}.${member} frozen in place`)
        return
      }
    }
    failed.push(`${name}.${member}`)
  }
  holder('chrome', 'webview')
  holder('webkit', 'messageHandlers')

  // 9. The bridge objects themselves: nothing can be added to them.
  for (const path of [['__TAURI_INTERNALS__'], ['__TAURI_INTERNALS__', 'plugins'], ['__TAURI_EVENT_PLUGIN_INTERNALS__']]) {
    const v = read(() => path.reduce<unknown>((o, k) => (o as Bag)[k], w))
    if (!isObject(v)) continue
    try {
      O.freeze(v)
    } catch {
      /* judged below */
    }
    if (!O.isFrozen(v)) failed.push(path.join('.'))
  }

  return { bridge, failed, residual }
}

/**
 * A plugin window's page starts no Worker (R47): the frame's policy refuses
 * them (`worker-src 'none'`), and these names throw a clear error first.
 * Run by the boot script in a window's frame only, after `lockFrame`; the
 * background's frame needs its Worker. Returns the names whose lock did not
 * take, judged by end state as `lockFrame` judges its own.
 */
export function lockWorkers(w: Window & typeof globalThis): string[] {
  'use strict'
  const O = w.Object
  const failed: string[] = []
  const f = function blocked(): never {
    throw new TypeError(`${BLOCKED}: a window's page cannot start a Worker; the plugin's background can`)
  }
  O.defineProperty(f, INERT, { value: 'poison' })
  O.freeze(f.prototype)
  O.freeze(f)
  for (const name of WORKERS) {
    try {
      O.defineProperty(w, name, { value: f, writable: false, enumerable: false, configurable: false })
    } catch {
      /* the end state decides */
    }
    let d: PropertyDescriptor | undefined
    try {
      d = O.getOwnPropertyDescriptor(w, name)
    } catch {
      d = undefined
    }
    if (d === undefined || d.configurable !== false || d.writable !== false || d.value !== f) failed.push(name)
  }
  return failed
}
