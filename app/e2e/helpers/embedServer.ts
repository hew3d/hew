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

function count(path: string): void {
  hits.set(path, (hits.get(path) ?? 0) + 1)
}

function send(res: ServerResponse, status: number, type: string, body: Buffer | string): void {
  res.writeHead(status, { 'content-type': type })
  res.end(body)
}

function route(req: IncomingMessage, res: ServerResponse): void {
  const path = (req.url ?? '/').split('?')[0]
  count(path)
  if (path === '/page.html') return send(res, 200, 'text/html; charset=utf-8', pageMarkup)
  if (path === '/poster.png') return send(res, 200, 'image/png', PNG)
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
  if (!existsSync(`${BUNDLE}hew-viewer.js`) || !existsSync(`${BUNDLE}hew-viewer.wasm`)) {
    throw new Error(
      `the viewer bundle is missing from ${BUNDLE}: run \`pnpm --dir app build:viewer\` first. ` +
        'The CI e2e-chromium job does not build it.',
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
  close(): Promise<void>
}

/** Starts the server on a free port, on 127.0.0.1. */
export async function startEmbedServer(): Promise<EmbedServer> {
  requireBundle()
  const server: Server = createServer(route)
  await new Promise<void>((resolve) => server.listen(0, '127.0.0.1', () => resolve()))
  const address = server.address()
  if (address === null || typeof address === 'string') throw new Error('the test server has no port')
  return {
    origin: `http://127.0.0.1:${address.port}`,
    hits,
    flakyHits,
    setMarkup: (markup) => {
      pageMarkup = htmlPage(markup)
    },
    close: () => new Promise<void>((resolve) => server.close(() => resolve())),
  }
}

/** The page the server serves: the bundle's script, then the markup. */
export function htmlPage(body: string): string {
  return (
    '<!doctype html><html lang="en"><head><meta charset="utf-8"><title>embed</title>' +
    '<script type="module" src="/viewer/hew-viewer.js"></script></head>' +
    `<body style="margin:16px;font-family:sans-serif">${body}</body></html>`
  )
}
