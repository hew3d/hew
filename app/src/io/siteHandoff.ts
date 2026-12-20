// The site handoff: a page on a listed site opens this app in a new tab and
// sends it one .skp file with postMessage. This module owns that protocol.
import { isTauri } from './fileHost'

/**
 * Exact origins of the sites allowed to hand over a file. The receiving side
 * accepts only https://skpwright.com; adding a site takes a release.
 */
export const SITE_HANDOFF_ORIGINS: readonly string[] = ['https://skpwright.com']

export type SiteHandoffStatus = 'opened' | 'declined' | 'failed' | 'unsupported'

export interface SiteHandoffFile {
  /** Host of the sending origin, port included. */
  host: string
  /** Base name of the file, without any folder part. */
  name: string
  bytes: Uint8Array
  /** Sends the result to the sending origin. Only the first call sends. */
  reply(status: SiteHandoffStatus): void
}

const PROTOCOL = { hew: 'handoff', v: 1 } as const
const WAIT_MS = 120_000
const MAX_NAME_LENGTH = 255

// One handoff per page load: `current` is the wait in progress, and
// `finished` is set once a file arrived or the wait timed out.
let current: Promise<SiteHandoffFile | null> | null = null
let finished = false

/** Test builds and the dev server may accept local senders and send to any origin. */
function testAllowance(): boolean {
  return import.meta.env.DEV || import.meta.env.VITE_HEW_TEST === '1'
}

/**
 * True for a local sender (http://127.0.0.1:<port> or http://localhost:<port>)
 * in a test build. The gate is spelled out here, not read from
 * `testAllowance()`, so a shipped build drops the pattern with the branch:
 * scripts/check-production-artifacts.mjs fails a bundle that still holds it.
 */
function localTestSender(origin: string): boolean {
  if (import.meta.env.DEV || import.meta.env.VITE_HEW_TEST === '1') {
    return /^http:\/\/(127\.0\.0\.1|localhost):\d+$/.test(origin)
  }
  return false
}

/** True when the handoff can run: not Tauri, `handoff` in the query, an opener, and a usable origin list. */
export function siteHandoffRequested(): boolean {
  if (isTauri) return false
  if (!new URLSearchParams(window.location.search).has('handoff')) return false
  if (!window.opener) return false
  return SITE_HANDOFF_ORIGINS.length > 0 || testAllowance()
}

/** Removes `handoff` from the address, keeping the other parameters and the hash. */
export function stripSiteHandoffParam(): void {
  const { pathname, search, hash } = window.location
  // Names are compared decoded, as siteHandoffRequested() reads them.
  const params = new URLSearchParams(search)
  params.delete('handoff')
  const rest = params.toString()
  const newSearch = rest === '' ? '' : `?${rest}`
  window.history.replaceState(window.history.state, '', `${pathname}${newSearch}${hash}`)
}

/** Base name of a sent name, or null when the name is too long or has no base name. */
function baseName(name: unknown): string | null {
  if (typeof name !== 'string' || name.length > MAX_NAME_LENGTH) return null
  const base = name.split(/[/\\]/).pop() ?? ''
  return base === '' ? null : base
}

/** The name and bytes of a valid `file` message, or null for anything else. */
function parseFileMessage(data: unknown): { name: string; buffer: ArrayBuffer } | null {
  if (typeof data !== 'object' || data === null || Array.isArray(data)) return null
  const message = data as Record<string, unknown>
  if (message.hew !== PROTOCOL.hew || message.v !== PROTOCOL.v || message.type !== 'file') return null
  const name = baseName(message.name)
  if (name === null) return null
  if (Object.prototype.toString.call(message.bytes) !== '[object ArrayBuffer]') return null
  const buffer = message.bytes as ArrayBuffer
  if (buffer.byteLength === 0) return null
  return { name, buffer }
}

/**
 * Posts `ready` to the opener, waits for one valid `file` and sends `received`.
 * Resolves null after 120 seconds. Invalid messages are ignored silently.
 */
export function receiveSiteHandoffFile(): Promise<SiteHandoffFile | null> {
  if (finished) return Promise.resolve(null)
  if (current) return current
  if (!siteHandoffRequested()) return Promise.resolve(null)

  // The opener, origin list and allowance are read now, at call time.
  const opener = window.opener as Window
  const origins = [...SITE_HANDOFF_ORIGINS]
  const allowLocal = testAllowance()

  for (const origin of origins) {
    opener.postMessage({ ...PROTOCOL, type: 'ready' }, origin)
  }
  if (allowLocal) {
    opener.postMessage({ ...PROTOCOL, type: 'ready' }, '*')
  }

  current = new Promise<SiteHandoffFile | null>((resolve) => {
    const options = { capture: false }
    let timer: ReturnType<typeof setTimeout> | undefined

    const finish = (file: SiteHandoffFile | null) => {
      window.removeEventListener('message', onMessage, options)
      if (timer !== undefined) clearTimeout(timer)
      finished = true
      // The promise lives on in its callers; the module keeps no copy of the bytes.
      current = null
      resolve(file)
    }

    const onMessage = (event: MessageEvent) => {
      if (event.source !== opener) return
      const origin = event.origin
      const trusted = origins.includes(origin) || (allowLocal && localTestSender(origin))
      if (!trusted) return
      const parsed = parseFileMessage(event.data)
      if (parsed === null) return

      let sent = false
      finish({
        host: new URL(origin).host,
        name: parsed.name,
        bytes: new Uint8Array(parsed.buffer),
        reply(status) {
          if (sent) return
          sent = true
          opener.postMessage({ ...PROTOCOL, type: 'result', status }, origin)
        },
      })
      opener.postMessage({ ...PROTOCOL, type: 'received' }, origin)
    }

    timer = setTimeout(() => finish(null), WAIT_MS)
    window.addEventListener('message', onMessage, options)
  })
  return current
}
