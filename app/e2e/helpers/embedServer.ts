/**
 * The test server for the `<hew-viewer>` embed specs (docs/design/model-viewer.md section 8, W12): the
 * built bundle (`app/dist-viewer/`) beside a page the spec writes, the fixture, and a few files that must
 * fail. Started once per spec file; a test sets the markup of the page it opens.
 */
import { existsSync, readFileSync } from 'node:fs'
import { createServer, type IncomingMessage, type Server, type ServerResponse } from 'node:http'
import { fileURLToPath } from 'node:url'
import { raiseFormatVersion } from './raiseFormatVersion'
import { PARTS_BYTES } from './viewerParts'

const BUNDLE = fileURLToPath(new URL('../../dist-viewer/', import.meta.url))
const PNG = Buffer.from(
  'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==',
  'base64',
)

/** One served page at a time: each test sets the markup of the page it opens. */

const hits = new Map<string, number>()
const flakyHits = new Map<string, number>()
let pageMarkup = ''
/** Serve with the Skpwright site's headers and a page with no inline script or style (design section 1). */
let sitePolicy = false
/** The next `hew-viewer-skp.js` request without a query gets the trap stub (design section 8, line 15). */
let trapNextGlue = false

/** The site's response headers, verbatim from design section 1 (the "site policy"). */
const SITE_POLICY_HEADERS: Record<string, string> = {
  'Content-Security-Policy':
    "default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; connect-src 'self'; style-src 'self'; img-src 'self' blob:; font-src 'self'; worker-src 'self'; manifest-src 'self'; form-action 'none'; base-uri 'none'; frame-ancestors 'none'",
  'Referrer-Policy': 'no-referrer',
  'X-Content-Type-Options': 'nosniff',
}

/** A glue module whose scene traps on its first use, as a wasm instance does after a fault. */
const TRAP_GLUE = `export async function createSkpKernel() {
  return {
    createScene() {
      return {
        load_skp_begin() { throw new WebAssembly.RuntimeError('unreachable') },
        load_skp_step() { return '{"phase":"failed","done":0,"total":0}' },
        load_skp_cancel() {},
      }
    },
  }
}
`

const SKP_DIRS = [
  fileURLToPath(new URL('../fixtures/skp/', import.meta.url)),
  fileURLToPath(new URL('../../../crates/skp-import/tests/fixtures/', import.meta.url)),
]

function count(path: string): void {
  hits.set(path, (hits.get(path) ?? 0) + 1)
}

function send(res: ServerResponse, status: number, type: string, body: Buffer | string): void {
  res.writeHead(status, { 'content-type': type, ...(sitePolicy ? SITE_POLICY_HEADERS : {}) })
  res.end(body)
}

function route(req: IncomingMessage, res: ServerResponse): void {
  const path = (req.url ?? '/').split('?')[0]
  count(path)
  if (path === '/page.html') return send(res, 200, 'text/html; charset=utf-8', pageMarkup)
  if (path === '/poster.png') return send(res, 200, 'image/png', PNG)
  if (path === '/favicon.ico') return send(res, 204, 'image/x-icon', '')
  if (path === '/site.css') {
    return send(res, 200, 'text/css', 'body { margin: 16px; font-family: sans-serif; } hew-viewer { display: block; width: 640px; }')
  }
  if (path.startsWith('/models/skp/')) {
    const name = path.slice('/models/skp/'.length)
    const dir = SKP_DIRS.find((d) => /^[\w.-]+\.skp$/.test(name) && existsSync(`${d}${name}`))
    if (dir === undefined) return send(res, 404, 'text/plain', 'no such file')
    return send(res, 200, 'application/octet-stream', readFileSync(`${dir}${name}`))
  }
  if (path === '/viewer/hew-viewer-skp.js' && req.url === path && trapNextGlue) {
    trapNextGlue = false
    return send(res, 200, 'text/javascript', TRAP_GLUE)
  }
  if (path.startsWith('/viewer/')) {
    const name = path.slice('/viewer/'.length)
    const file = `${BUNDLE}${name}`
    if (!/^[\w.-]+$/.test(name) || !existsSync(file)) return send(res, 404, 'text/plain', 'no such file')
    const type = name.endsWith('.wasm') ? 'application/wasm' : name.endsWith('.js') ? 'text/javascript' : 'application/octet-stream'
    return send(res, 200, type, readFileSync(file))
  }
  if (path === '/models/drawings.hew') {
    const drawings = fileURLToPath(new URL('../fixtures/drawings.hew', import.meta.url))
    return send(res, 200, 'application/octet-stream', readFileSync(drawings))
  }
  if (path === '/models/parts.hew') return send(res, 200, 'application/octet-stream', Buffer.from(PARTS_BYTES))
  if (path === '/models/raised.hew') {
    return send(res, 200, 'application/octet-stream', Buffer.from(raiseFormatVersion(new Uint8Array(PARTS_BYTES))))
  }
  if (path === '/models/text.txt') return send(res, 200, 'text/plain', 'Not a Hew file at all.\n')
  if (path === '/models/flaky.hew') {
    const seen = (flakyHits.get(path) ?? 0) + 1
    flakyHits.set(path, seen)
    if (seen === 1) return send(res, 404, 'text/plain', 'not here yet')
    return send(res, 200, 'application/octet-stream', Buffer.from(PARTS_BYTES))
  }
  return send(res, 404, 'text/plain', 'no such file')
}

/** The bundle must be built; the spec says so rather than skipping. */
export function requireBundle(): void {
  const files = ['hew-viewer.js', 'hew-viewer.wasm', 'hew-viewer-skp.js', 'hew-viewer-skp.wasm']
  if (!files.every((name) => existsSync(`${BUNDLE}${name}`))) {
    throw new Error(
      `the viewer bundle is missing from ${BUNDLE}: run \`pnpm --dir app build:viewer\` first. ` +
        '(CI builds it in the e2e-chromium jobs before the specs run.)',
    )
  }
}

export interface EmbedServer {
  origin: string
  /** Requests served so far, by path. */
  hits: Map<string, number>
  /** Requests to the flaky file, which fails its first request. */
  flakyHits: Map<string, number>
  /** Sets the markup of the next page the server serves at /page.html. */
  setMarkup(markup: string): void
  /** The next `hew-viewer-skp.js` request (without a query) answers with a glue whose scene traps. */
  trapNextSkpGlue(): void
  close(): Promise<void>
}

export interface EmbedServerOptions {
  /** Serve every response with the site policy headers, and a page that needs no inline script or style. */
  sitePolicy?: boolean
}

/** Starts the server on a free port, on 127.0.0.1. */
export async function startEmbedServer(options: EmbedServerOptions = {}): Promise<EmbedServer> {
  requireBundle()
  sitePolicy = options.sitePolicy === true
  trapNextGlue = false
  const server: Server = createServer(route)
  await new Promise<void>((resolve) => server.listen(0, '127.0.0.1', () => resolve()))
  const address = server.address()
  if (address === null || typeof address === 'string') throw new Error('the test server has no port')
  return {
    origin: `http://127.0.0.1:${address.port}`,
    hits,
    flakyHits,
    setMarkup: (markup) => {
      pageMarkup = sitePolicy ? sitePage(markup) : htmlPage(markup)
    },
    trapNextSkpGlue: () => {
      trapNextGlue = true
    },
    close: () => new Promise<void>((resolve) => server.close(() => resolve())),
  }
}

/** The page under the site policy: no inline script or style, so the bundle and a stylesheet file only. */
export function sitePage(body: string): string {
  return (
    '<!doctype html><html lang="en"><head><meta charset="utf-8"><title>site</title>' +
    '<link rel="stylesheet" href="/site.css">' +
    '<script type="module" src="/viewer/hew-viewer.js"></script></head>' +
    `<body>${body}</body></html>`
  )
}

/** The page the server serves: the bundle's script, then the markup. */
export function htmlPage(body: string): string {
  return (
    '<!doctype html><html lang="en"><head><meta charset="utf-8"><title>embed</title>' +
    '<script type="module" src="/viewer/hew-viewer.js"></script></head>' +
    `<body style="margin:16px;font-family:sans-serif">${body}</body></html>`
  )
}
