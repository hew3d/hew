/**
 * The sender page for the site handoff (docs/design/skpwright-site-support.md, D28 to D31; section 8, H5).
 *
 * It stands in for a listed site: a page on its own origin (a second port, or `[::1]` for the
 * "origin not accepted" case) with an "Open in Hew" button. The button opens `<app>/?handoff=1` with
 * `window.open` and no `noopener`. When the app posts `ready` the page sends the chosen file as
 * `{ hew: 'handoff', v: 1, type: 'file', name, bytes }` with the bytes transferred, and it logs every
 * message it receives to a visible log and to `window.handoffLog`.
 *
 * The spec uses it through `startHandoffSender`. It also runs on its own, for the playtest:
 *
 *   node app/e2e/helpers/handoffSender.ts http://127.0.0.1:4173
 *
 * Node runs this file directly (type stripping; app/package.json is "type": "module"). Environment:
 * HANDOFF_SENDER_PORT (default 0: a free port) and HANDOFF_SENDER_HOST (`127.0.0.1` or `::1`). The
 * sender prints its URL and runs until interrupted.
 */
import { readFileSync } from 'node:fs'
import { createServer, type IncomingMessage, type Server, type ServerResponse } from 'node:http'
import { fileURLToPath, pathToFileURL } from 'node:url'

const FIXTURES = new URL('../fixtures/', import.meta.url)

function fixture(path: string): Buffer {
  return readFileSync(fileURLToPath(new URL(path, FIXTURES)))
}

/** The files the sender can send, by the name it sends them under. */
export const SENDER_FILES: Record<string, () => Buffer> = {
  'box.skp': () => fixture('skp/box.skp'),
  'box-v2023.skp': () => fixture('skp/box-v2023.skp'),
  // A .skp cut to its first half: the importer refuses it (playtest line 23).
  'box-half.skp': () => {
    const whole = fixture('skp/box.skp')
    return Buffer.from(whole.subarray(0, Math.floor(whole.length / 2)))
  },
  'drawings.hew': () => fixture('drawings.hew'),
  // The name decides the refusal; the bytes are a real STL so nothing else is wrong with the file.
  'model.stl': () => fixture('stl/cube_ascii.stl'),
}

export interface HandoffSender {
  /** The sender page, e.g. `http://127.0.0.1:53712/`. */
  url: string
  /** The sender's origin, e.g. `http://127.0.0.1:53712`. The app sees this as `event.origin`. */
  origin: string
  close(): Promise<void>
}

export interface HandoffSenderOptions {
  /** The app's URL, e.g. `http://127.0.0.1:4173`. Only its origin is used. */
  appUrl: string
  /** Loopback address to listen on. `::1` gives an origin the test allowance does not accept. */
  host?: '127.0.0.1' | '::1'
  /** Port to listen on; 0 picks a free one. */
  port?: number
}

/** The sender page's HTML. The app's origin and the file list are written in as data. */
function senderPage(appOrigin: string, names: string[]): string {
  const options = names.map((name) => `<option value="${name}">${name}</option>`).join('')
  return `<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<title>Hew handoff sender</title>
<style>body{font-family:sans-serif;margin:24px}pre{background:#f3f3f3;padding:8px;min-height:4em}</style>
</head>
<body>
<h1>Hew handoff sender</h1>
<p>Sends one file to the Hew tab this page opens. Hew is at <code>${appOrigin}</code>.</p>
<p><label>File <select id="file">${options}</select></label>
<button id="open" type="button">Open in Hew</button></p>
<h2>Messages received</h2>
<pre id="log" aria-live="polite"></pre>
<script>
(() => {
  const APP_ORIGIN = ${JSON.stringify(appOrigin)};
  const APP_URL = ${JSON.stringify(`${appOrigin}/?handoff=1`)};
  const log = [];
  window.handoffLog = log;
  const logEl = document.getElementById('log');
  const select = document.getElementById('file');
  let popup = null;
  let sent = false;

  function record(entry) {
    log.push(entry);
    logEl.textContent += JSON.stringify(entry) + '\\n';
  }

  async function sendSelected() {
    const name = select.value;
    const response = await fetch('/file/' + encodeURIComponent(name));
    const bytes = await response.arrayBuffer();
    popup.postMessage({ hew: 'handoff', v: 1, type: 'file', name, bytes }, APP_ORIGIN, [bytes]);
  }

  document.getElementById('open').addEventListener('click', () => {
    sent = false;
    popup = window.open(APP_URL, 'hew-handoff');
  });

  window.addEventListener('message', (event) => {
    const data = event.data;
    record({
      origin: event.origin,
      hew: data && typeof data === 'object' ? data.hew ?? null : null,
      type: data && typeof data === 'object' ? data.type ?? null : null,
      status: data && typeof data === 'object' ? data.status ?? null : null,
    });
    if (data && data.hew === 'handoff' && data.type === 'ready' && event.source === popup && event.origin === APP_ORIGIN && !sent) {
      sent = true;
      sendSelected();
    }
  });
})();
</script>
</body>
</html>
`;
}

/** Starts the sender on a loopback address. */
export async function startHandoffSender(options: HandoffSenderOptions): Promise<HandoffSender> {
  const appOrigin = new URL(options.appUrl).origin
  const host = options.host ?? '127.0.0.1'
  const names = Object.keys(SENDER_FILES)
  const page = senderPage(appOrigin, names)

  const server: Server = createServer((req: IncomingMessage, res: ServerResponse) => {
    const path = (req.url ?? '/').split('?')[0]
    res.setHeader('cache-control', 'no-store')
    if (path === '/') {
      res.writeHead(200, { 'content-type': 'text/html; charset=utf-8' })
      res.end(page)
      return
    }
    if (path.startsWith('/file/')) {
      const name = decodeURIComponent(path.slice('/file/'.length))
      const make = Object.prototype.hasOwnProperty.call(SENDER_FILES, name) ? SENDER_FILES[name] : undefined
      if (make === undefined) {
        res.writeHead(404, { 'content-type': 'text/plain' })
        res.end('no such file')
        return
      }
      res.writeHead(200, { 'content-type': 'application/octet-stream' })
      res.end(make())
      return
    }
    res.writeHead(404, { 'content-type': 'text/plain' })
    res.end('no such path')
  })

  await new Promise<void>((resolve, reject) => {
    server.once('error', reject)
    server.listen(options.port ?? 0, host, () => resolve())
  })
  const address = server.address()
  if (address === null || typeof address === 'string') throw new Error('the handoff sender has no port')
  const origin = host === '::1' ? `http://[::1]:${address.port}` : `http://127.0.0.1:${address.port}`
  return {
    url: `${origin}/`,
    origin,
    close: () => new Promise<void>((resolve) => server.close(() => resolve())),
  }
}

// Standalone: `node app/e2e/helpers/handoffSender.ts <app url>`.
if (process.argv[1] !== undefined && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const appUrl = process.argv[2]
  if (appUrl === undefined) {
    console.error('usage: node app/e2e/helpers/handoffSender.ts <app url>')
    process.exit(2)
  }
  const host = process.env.HANDOFF_SENDER_HOST === '::1' ? '::1' : '127.0.0.1'
  const port = Number(process.env.HANDOFF_SENDER_PORT ?? 0)
  const sender = await startHandoffSender({ appUrl, host, port })
  console.log(`handoff sender: ${sender.url}`)
  console.log(`app: ${new URL(appUrl).origin}  (Open in Hew opens ${new URL(appUrl).origin}/?handoff=1)`)
  console.log('Ctrl+C to stop.')
}
