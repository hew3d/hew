/**
 * The network rows' observers, in Node: a listener that records every TCP
 * connection, request line and datagram it gets, and a server for the
 * unguarded control page, which has no policy, sandbox or boot script.
 * Shared by the web probe, the hostile specs and the desktop probe.
 */
import { createSocket } from 'node:dgram'
import { createServer as createHttp, request as httpRequest, type Server } from 'node:http'
import { connect, createServer as createTcp, type AddressInfo, type Socket } from 'node:net'

export interface Listener {
  /** `http://127.0.0.1:<port>/` */
  url: string
  /** `connect` per TCP connection, a request line per request, `udp <bytes>`
   *  per datagram, in order of arrival. */
  seen: string[]
  close(): Promise<void>
}

const open = new Set<Socket>()

export async function listen(): Promise<Listener> {
  const seen: string[] = []
  const tcp = createTcp((s) => {
    seen.push('connect')
    open.add(s)
    s.on('close', () => open.delete(s))
    s.on('error', () => {})
    s.on('data', (d) => {
      const line = d.toString('latin1').split('\r\n')[0]
      if (!/^[A-Z]+ \S+ HTTP\//.test(line)) return void seen.push(`data ${d.length}`)
      seen.push(line.replace(/ HTTP\/.*$/, ''))
      s.end('HTTP/1.1 200 OK\r\nAccess-Control-Allow-Origin: *\r\nContent-Type: text/plain\r\nContent-Length: 0\r\nConnection: close\r\n\r\n')
    })
  })
  // The same port number for datagrams; a clash is retried.
  for (let attempt = 0; ; attempt++) {
    await new Promise<void>((res) => tcp.listen(0, '127.0.0.1', res))
    const port = (tcp.address() as AddressInfo).port
    const udp = createSocket('udp4')
    udp.on('message', (m) => seen.push(`udp ${m.length}`))
    const bound = await new Promise<boolean>((res) => {
      udp.once('error', () => res(false))
      udp.bind(port, '127.0.0.1', () => res(true))
    })
    if (!bound) {
      udp.close()
      await new Promise((res) => tcp.close(res))
      if (attempt > 5) throw new Error('no port free for both TCP and UDP')
      continue
    }
    return {
      url: `http://127.0.0.1:${port}/`,
      seen,
      async close() {
        for (const s of open) s.destroy()
        udp.close()
        await new Promise((res) => tcp.close(res))
      },
    }
  }
}

const closeServer = (s: Server): Promise<unknown> =>
  new Promise((res) => {
    s.closeAllConnections()
    s.close(res)
  })

export interface Control {
  /** `http://127.0.0.1:<port>` */
  origin: string
  /** Requests for this server's own origin, for the self-navigation row. */
  seen: string[]
  /** The next `/control` page runs `script`. */
  set(script: string): void
  close(): Promise<unknown>
}

/**
 * The unguarded control: a plain page, served with no policy, that runs the
 * script it is given and leaves what it returned in `window.__done`.
 */
export async function controlServer(): Promise<Control> {
  let script = ''
  const seen: string[] = []
  const server = createHttp((req, res) => {
    seen.push(`${req.method} ${req.url}`)
    if (req.url?.startsWith('/control')) {
      res.writeHead(200, { 'content-type': 'text/html' })
      res.end(`<!doctype html><html><head></head><body><script>${script}</script></body></html>`)
    } else {
      res.writeHead(200, { 'content-type': 'text/html' })
      res.end('<!doctype html>ok')
    }
  })
  await new Promise<void>((res) => server.listen(0, '127.0.0.1', res))
  return {
    origin: `http://127.0.0.1:${(server.address() as AddressInfo).port}`,
    seen,
    set(s) {
      script = s
    },
    close: () => closeServer(server),
  }
}

export interface Forwarder {
  /** `http://127.0.0.1:<port>`: Hew's origin, for a run through it. */
  origin: string
  /** Every request and upgrade that reached Hew's origin. */
  seen: string[]
  close(): Promise<unknown>
}

/**
 * Stands in front of the dev server as Hew's own origin, so a request to
 * that origin is heard by a real listener, and sends `csp` (given the
 * document's text) on each document.
 */
export async function forwarder(upstreamPort: number, csp: (body: string) => string): Promise<Forwarder> {
  const seen: string[] = []
  const server = createHttp((req, res) => {
    seen.push(`${req.method} ${req.url}`)
    const up = httpRequest(
      { host: '127.0.0.1', port: upstreamPort, method: req.method, path: req.url, headers: { ...req.headers, 'accept-encoding': 'identity' } },
      (got) => {
        const headers = { ...got.headers }
        if (!String(headers['content-type'] ?? '').startsWith('text/html')) {
          res.writeHead(got.statusCode ?? 502, headers)
          return void got.pipe(res)
        }
        const chunks: Buffer[] = []
        got.on('data', (c: Buffer) => chunks.push(c))
        got.on('end', () => {
          const body = Buffer.concat(chunks)
          delete headers['content-length']
          res.writeHead(got.statusCode ?? 502, { ...headers, 'content-security-policy': csp(body.toString('utf8')) })
          res.end(body)
        })
      },
    )
    up.on('error', () => res.destroy())
    req.pipe(up)
  })
  server.on('upgrade', (req, sock, head) => {
    const up = connect(upstreamPort, '127.0.0.1', () => {
      const headers = Object.entries(req.headers)
        .map(([k, v]) => `${k}: ${String(v)}`)
        .join('\r\n')
      up.write(`${req.method} ${req.url} HTTP/1.1\r\n${headers}\r\n\r\n`)
      up.write(head)
      up.pipe(sock).pipe(up)
    })
    up.on('error', () => sock.destroy())
    sock.on('error', () => up.destroy())
  })
  await new Promise<void>((res) => server.listen(0, '127.0.0.1', res))
  return {
    origin: `http://127.0.0.1:${(server.address() as AddressInfo).port}`,
    seen,
    close: () => closeServer(server),
  }
}
