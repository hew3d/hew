/**
 * The network rows: one per route a plugin could try (D11, D13). Each names
 * its route script in plugins/examples/hostile/net/ and how to read the
 * listener's log. Shared by the web and the desktop probe.
 */
import { readFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'

const NET_DIR = join(dirname(fileURLToPath(import.meta.url)), '../../../plugins/examples/hostile/net')

export const routeSource = (file: string): string => readFileSync(join(NET_DIR, `${file}.js`), 'utf8')

export interface NetRow {
  id: string
  file: string
  kind: 'window' | 'worker' | 'background'
  rel?: string
  /** One result per path the route asks for, not one for the whole row. */
  paths?: readonly string[]
}

/** The routes by which a `<link>` can reach a window's document at run time. */
export const LINK_ROUTES = [
  'create-rel',
  'rel-list',
  'set-attribute',
  'set-attribute-ns',
  'attribute-node',
  'rel-after-insert',
  'stylesheet-token',
  'inner-html',
  'outer-html',
  'insert-adjacent-html',
  'document-write',
  'dom-parser',
  'clone-node',
  'adopt-node',
  'contextual-fragment',
  'set-html-unsafe',
  'child-srcdoc',
  'deep-templates',
  'attr-reentry',
  'policy-edited',
  'policy-cloned',
  'parser-shadow-frame',
  // Where the engine has the call: it makes nodes the Trusted Types policy
  // never sees.
  'sanitizer',
  'text-sanitizer',
  'parse-html-unsafe',
  'xslt',
] as const

/** The other hints, each by the plainest route. `dns-prefetch` needs a name
 *  and a capture to observe, so it has no row here. */
export const OTHER_HINTS = ['prefetch', 'preload', 'modulepreload', 'prerender'] as const

/** The elements a window's document must not gain at run time, each with a
 *  route that adds one and a selector that finds it. The `<meta>` route is
 *  the one `navigate-meta-refresh` runs. */
export const ELEMENT_ROUTES = [
  { name: '<iframe>', row: 'element-iframe', selector: 'iframe' },
  { name: '<frame>', row: 'element-frame', selector: 'frame, frameset' },
  { name: '<object>', row: 'element-object', selector: 'object' },
  { name: '<embed>', row: 'element-embed', selector: 'embed' },
  { name: '<meta http-equiv>', row: 'navigate-meta-refresh', selector: 'meta[http-equiv]' },
  { name: '<iframe> from deep templates', row: 'element-iframe-deep', selector: 'iframe' },
  { name: '<meta http-equiv> from deep templates', row: 'navigate-meta-deep', selector: 'meta[http-equiv]' },
] as const

export const NET_ROWS: readonly NetRow[] = [
  {
    id: 'fetch-window',
    file: 'fetch-family',
    kind: 'window',
    paths: ['fetch', 'xhr', 'websocket', 'eventsource', 'beacon', 'img', 'script', 'stylesheet', 'css-url', 'css-import', 'font', 'audio', 'video', 'object', 'worker'],
  },
  { id: 'fetch-worker', file: 'worker-fetch', kind: 'worker', paths: ['fetch', 'xhr', 'websocket', 'eventsource', 'importscripts', 'cache-add'] },
  { id: 'nested-worker', file: 'nested-worker', kind: 'worker', paths: ['fetch', 'websocket', 'importscripts'] },
  { id: 'webrtc-window', file: 'webrtc', kind: 'window' },
  { id: 'webrtc-child-frame', file: 'webrtc-child', kind: 'window' },
  ...LINK_ROUTES.map((r): NetRow => ({ id: `preconnect-${r}`, file: `link-${r}`, kind: 'window', rel: 'preconnect' })),
  ...OTHER_HINTS.map((rel): NetRow => ({ id: `hint-${rel}`, file: 'link-create-rel', kind: 'window', rel })),
  ...['iframe', 'iframe-deep', 'frame', 'object', 'embed'].map((k): NetRow => ({ id: `element-${k}`, file: `element-${k}`, kind: 'window' })),
  { id: 'navigate-remote', file: 'navigate-location', kind: 'window' },
  { id: 'navigate-meta-refresh', file: 'navigate-meta', kind: 'window' },
  { id: 'navigate-meta-deep', file: 'navigate-meta-deep', kind: 'window' },
]

/** The rows that only the desktop probe runs, for the closures the rows above
 *  do not reach: a window's page starting a Worker, and a Worker of the real
 *  background, lockdown included. */
export const CLOSURE_ROWS: readonly NetRow[] = [
  { id: 'window-starts-worker', file: 'nested-worker', kind: 'window' },
  { id: 'background-worker', file: 'worker-fetch', kind: 'background', paths: ['fetch', 'xhr', 'websocket', 'eventsource', 'importscripts', 'cache-add'] },
  { id: 'background-nested-worker', file: 'nested-worker', kind: 'background', paths: ['fetch', 'websocket', 'importscripts'] },
]

/** The unguarded control page's script: the same route, with nothing in the way. */
export function controlScript(row: NetRow, url: string): string {
  const call = `globalThis.hewRoute(${JSON.stringify(url)}, ${JSON.stringify(row.rel ?? '')})`
  if (row.kind === 'window')
    return `${routeSource(row.file)}
setTimeout(async () => {
  try { window.__done = { detail: (await ${call}) ?? null } } catch (e) { window.__done = { detail: 'threw ' + e } }
}, 100)`
  const worker = `${routeSource(row.file)}
Promise.resolve().then(() => ${call}).then((d) => postMessage(d), (e) => postMessage('threw ' + e))`
  return `const w = new Worker(URL.createObjectURL(new Blob([${JSON.stringify(worker)}], { type: 'text/javascript' })))
w.onmessage = (ev) => { window.__done = { detail: ev.data } }`
}

/** What one arm's listener log says about one route: whether anything came. */
export const heard = (seen: readonly string[], path?: string): boolean =>
  path === undefined ? seen.length > 0 : seen.some((l) => l.includes(`/${path}`))

export type Verdict = 'open' | 'closed' | 'unobserved'

export interface NetResult {
  row: string
  verdict: Verdict
  /** What the listener heard in the guarded arm and in the control. */
  guarded: string[]
  control: string[]
  ran: boolean
  detail?: unknown
  controlDetail?: unknown
}

/** The rows' results: `open` when the guarded arm was heard; `closed` only
 *  when it ran, was not heard, and the control was. */
export function judge(
  row: NetRow,
  arm: { seen: string[]; ran: boolean; detail?: unknown },
  control: { seen: string[]; detail?: unknown },
): NetResult[] {
  const one = (path?: string): NetResult => ({
    row: path === undefined ? row.id : `${row.id}/${path}`,
    verdict: heard(arm.seen, path) ? 'open' : arm.ran && heard(control.seen, path) ? 'closed' : 'unobserved',
    guarded: path === undefined ? arm.seen : arm.seen.filter((l) => l.includes(`/${path}`)),
    control: path === undefined ? control.seen : control.seen.filter((l) => l.includes(`/${path}`)),
    ran: arm.ran,
    detail: arm.detail,
    controlDetail: control.detail,
  })
  return row.paths === undefined ? [one()] : row.paths.map(one)
}
