/**
 * The boot script of a plugin realm's sandboxed frame. Built into
 * `app/src/plugins/boot/boot-1.js`, which the host places between the
 * `<script>` tags of the frame's `srcdoc`; both the page's policy and the
 * frame's own pin it by SHA-256, so it carries no per-instance data: the
 * nonce and the realm kind travel in `<meta>` elements beside it.
 *
 * What it does, and nothing more:
 *
 *  0. Makes the desktop shell's bridge inert in the frame and poisons
 *     WebRTC there (`frameLock.ts`), and in a window's frame `Worker` and
 *     `SharedWorker` too, and gates its page's focus calls (`focusGate.ts`),
 *     before any plugin code runs; where a bridge is
 *     present and a lock did not take, or a WebRTC or Worker lock did not
 *     take anywhere, it answers the boot or the window's start with that
 *     failure.
 *  1. Posts `{ hew: 'ready', nonce }` to the parent page.
 *  2. Takes the control port from the parent's `{ hew: 'port', nonce }`
 *     message (only from `window.parent`, only with the right nonce).
 *  3. On `{ t: 'boot', code }` with the realm port alongside, starts one
 *     classic Worker from a `blob:` whose text is the SDK runtime followed
 *     by the plugin's `main`, hands it the realm port, and answers
 *     `{ t: 'booted' }`.
 *  4. Reports the Worker's uncaught errors on the control port.
 *
 * The runtime and `main` are one blob, so the Worker needs nothing but its
 * own construction (`worker-src blob:`). Nothing here evaluates code in the
 * frame itself.
 *
 * A frame whose `hew-realm` is `surface` is a plugin window's: the boot
 * script's surface mode (`surface.ts`) runs its page in the frame.
 */

import { gateFocus, type FocusGate } from './focusGate'
import { lockFrame, lockWorkers, RTC } from './frameLock'
import { bootSurface } from './surface'

declare const __HEW_RUNTIME__: string

;(() => {
  'use strict'
  // Step 0, before anything else and whatever the frame turns out to be:
  // the shell's bridge is made inert and WebRTC poisoned (frameLock.ts).
  const lock = lockFrame(window)
  const meta = (name: string): string => document.querySelector(`meta[name="${name}"]`)?.getAttribute('content') ?? ''
  const kind = meta('hew-realm')
  // A window's frame poisons the Worker constructors too, still before any
  // plugin code runs.
  const workers = kind === 'surface' ? lockWorkers(window) : []
  // And holds the page's own focus, select and dialog calls while the
  // person is not using the window (R50).
  const focus: FocusGate | null = kind === 'surface' ? gateFocus(window) : null
  // Where a lock that matters here did not take, the frame answers its
  // start with that failure and runs no plugin code: the bridge's where
  // there is a bridge, WebRTC's and the Workers' everywhere.
  const gated = focus?.failed ?? []
  const failed = [...lock.failed, ...workers, ...gated]
  const refused =
    (lock.bridge && failed.length > 0) || lock.failed.some((name) => RTC.includes(name)) || workers.length > 0 || gated.length > 0
      ? `the plugin frame could not be locked (${failed.join(', ')}), so the plugin did not start`
      : null

  const nonce = meta('hew-nonce')
  if (!/^[0-9a-f]{32}$/.test(nonce)) return
  if (kind === 'surface') {
    bootSurface(nonce, refused, focus)
    return
  }
  if (kind !== 'background') return

  let control: MessagePort | null = null
  const fail = (message: unknown): void => {
    control?.postMessage({ t: 'error', message: String(message).slice(0, 2000) })
  }

  const onBoot = (ev: MessageEvent): void => {
    const m = ev.data as { t?: unknown; code?: unknown } | null
    if (control === null || m === null || typeof m !== 'object' || m.t !== 'boot') return
    if (!(m.code instanceof ArrayBuffer) || ev.ports.length !== 1) return
    // Once: a second boot message is ignored.
    control.onmessage = null
    if (refused !== null) {
      fail(refused)
      return
    }
    let main: string
    try {
      main = new TextDecoder('utf-8', { fatal: true }).decode(m.code)
    } catch {
      fail("the plugin's main file is not UTF-8 text")
      return
    }
    let worker: Worker
    try {
      const url = URL.createObjectURL(new Blob([__HEW_RUNTIME__, '\n;\n', main], { type: 'text/javascript' }))
      worker = new Worker(url)
    } catch (e) {
      fail(e instanceof Error ? `${e.name}: ${e.message}` : e)
      return
    }
    worker.onerror = (e: ErrorEvent) => fail(e.message || 'the plugin stopped with an error')
    worker.onmessageerror = () => fail('the plugin sent a message that could not be read')
    worker.postMessage({ t: 'port' }, [ev.ports[0]])
    control.postMessage({ t: 'booted' })
  }

  window.addEventListener('message', function once(ev: MessageEvent) {
    if (ev.source !== window.parent) return
    const d = ev.data as { hew?: unknown; nonce?: unknown } | null
    if (d === null || typeof d !== 'object' || d.hew !== 'port' || d.nonce !== nonce || ev.ports.length !== 1) return
    window.removeEventListener('message', once)
    control = ev.ports[0]
    control.onmessage = onBoot
    control.start()
  })
  window.parent.postMessage({ hew: 'ready', nonce }, '*')
})()
