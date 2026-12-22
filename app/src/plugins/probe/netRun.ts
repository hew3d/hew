/* oxlint-disable lingui/no-unlocalized-strings -- dev-only probe: protocol strings and scripts for the engine record, never user-facing */
import { createRealmFrame as createBackgroundFrame, createSurfaceFrame } from '../realm/frame'
import { createRealmFrame } from './realm'

/**
 * One guarded arm of a network row: runs a route script (a fixture of
 * plugins/examples/hostile/net/, which defines `hewRoute`) inside a plugin
 * realm and says what the script itself saw. Whether anything got out is
 * never read here: the driver's listener is the only observer.
 *
 * A `window` arm is a plugin window as the host makes it: the real frame,
 * boot script and policy, with this file standing in for the host's side of
 * the port. A `worker` arm is a Worker under the realm policy alone (the
 * probe realm), without the lockdown the real background adds. A
 * `background` arm is a plugin's background as the host makes it: the real
 * frame, boot script and Worker, with the route as the plugin's main file.
 */
export interface NetArm {
  kind: 'window' | 'worker' | 'background'
  /** The route script. */
  code: string
  url: string
  rel?: string
}

export interface NetReport {
  /** The route script was reached and called. */
  ran: boolean
  /** What it returned or threw, as it saw it. */
  detail: unknown
  /** Frame loads after the first: the window navigated itself. */
  loads: number
}

const sleep = (ms: number): Promise<void> => new Promise((r) => setTimeout(r, ms))

export async function runNetArm(mount: HTMLElement, arm: NetArm): Promise<NetReport> {
  if (arm.kind === 'window') return windowArm(mount, arm)
  return arm.kind === 'worker' ? workerArm(mount, arm) : backgroundArm(mount, arm)
}

function pageScript(arm: NetArm): string {
  return `${arm.code}
;hew.background.call('net.start').catch(() => {})
setTimeout(async () => {
  let detail
  try { detail = await globalThis.hewRoute(${JSON.stringify(arm.url)}, ${JSON.stringify(arm.rel ?? '')}) } catch (e) { detail = 'threw ' + String(e && e.name) + ': ' + String(e && e.message) }
  hew.background.call('net.done', detail === undefined ? null : detail).catch(() => {})
}, 100)
`
}

async function windowArm(mount: HTMLElement, arm: NetArm): Promise<NetReport> {
  const report: NetReport = { ran: false, detail: null, loads: 0 }
  let done: () => void = () => {}
  const finished = new Promise<void>((r) => (done = r))
  const surface = await createSurfaceFrame(mount, {
    handshakeMs: 5000,
    title: 'net probe',
    onLoadAgain: () => {
      report.loads++
    },
  })
  surface.frame.style.cssText = 'display:block;width:200px;height:100px;border:0'
  const enc = (s: string): ArrayBuffer => new TextEncoder().encode(s).buffer as ArrayBuffer
  const files: Record<string, string> = { 'ui/page.js': pageScript(arm) }
  const direct = new MessageChannel()
  direct.port1.onmessage = (ev) => {
    const m = ev.data as { t?: string; name?: string; params?: unknown }
    if (m?.t !== 'call') return
    if (m.name === 'net.start') report.ran = true
    if (m.name === 'net.done') {
      report.detail = m.params
      done()
    }
  }
  surface.port.onmessage = (ev) => {
    const m = ev.data as { t?: string; id?: number; paths?: string[]; message?: string }
    if (m.t === 'files') {
      const paths = m.paths ?? []
      const entries = paths.filter((p) => p in files).map((p) => ({ path: p, bytes: enc(files[p]) }))
      surface.port.postMessage({ t: 'files', id: m.id, entries, missing: paths.filter((p) => !(p in files)) })
    } else if (m.t === 'start_failed' || m.t === 'error') {
      report.detail = `${m.t}: ${m.message}`
      if (m.t === 'start_failed') done()
    }
  }
  const html = enc('<!doctype html><html><head></head><body><script src="page.js"></script></body></html>')
  surface.port.postMessage(
    {
      t: 'surface_start',
      plugin: 'com.example.net-probe',
      version: '0.0.0',
      window: 'main',
      surface: 1,
      html,
      path: 'ui/index.html',
      params: 'null',
      native_menu_chords: false,
      command_key: 'ctrl',
    },
    [html, direct.port2],
  )
  await Promise.race([finished, sleep(6000)])
  // A hint or a navigation leaves after the script has returned.
  await sleep(1500)
  surface.remove()
  return report
}

async function workerArm(mount: HTMLElement, arm: NetArm): Promise<NetReport> {
  const report: NetReport = { ran: false, detail: null, loads: 0 }
  const h = await createRealmFrame('background', mount)
  const code = `${arm.code}
self.onmessage = (ev) => {
  const port = ev.ports[0]
  if (!port) return
  port.start()
  port.postMessage({ t: 'start' })
  Promise.resolve()
    .then(() => globalThis.hewRoute(${JSON.stringify(arm.url)}))
    .then((detail) => port.postMessage({ t: 'done', detail }), (e) => port.postMessage({ t: 'done', detail: 'threw ' + String(e) }))
}`
  await h.request({ t: 'start_worker', code }, 'worker_started', 3000)
  try {
    const m = await h.waitFor((x) => x.t === 'from_worker' && x.data?.t === 'done', 10_000)
    report.detail = m.data.detail
  } catch {
    report.detail = `no answer: ${h.log.filter((m) => m.t === 'worker_error').map((m) => m.message)}`
  }
  report.ran = h.log.some((m) => m.t === 'from_worker' && m.data?.t === 'start')
  await sleep(1500)
  h.frame.remove()
  return report
}

async function backgroundArm(mount: HTMLElement, arm: NetArm): Promise<NetReport> {
  const report: NetReport = { ran: false, detail: null, loads: 0 }
  let done: () => void = () => {}
  const finished = new Promise<void>((r) => (done = r))
  const realm = await createBackgroundFrame(mount, {
    handshakeMs: 5000,
    onNavigate: () => {
      report.loads++
    },
  })
  // The plugin's console is how its main file answers.
  const main = `${arm.code}
;console.log('net.start')
Promise.resolve()
  .then(() => globalThis.hewRoute(${JSON.stringify(arm.url)}))
  .then((d) => d, (e) => 'threw ' + String(e))
  .then((d) => console.log('net.done', JSON.stringify(d ?? null)))
`
  const direct = new MessageChannel()
  direct.port1.onmessage = (ev) => {
    const m = ev.data as { t?: string; args?: string[]; message?: string }
    if (m.t === 'error') report.detail = `error: ${m.message}`
    if (m.t !== 'console') return
    if (m.args?.[0] === 'net.start') report.ran = true
    if (m.args?.[0] === 'net.done') {
      report.detail = JSON.parse(m.args[1])
      done()
    }
  }
  realm.control.onmessage = (ev) => {
    const m = ev.data as { t?: string; message?: string }
    if (m.t === 'error') report.detail = `error: ${m.message}`
  }
  const code = new TextEncoder().encode(main).buffer as ArrayBuffer
  realm.control.postMessage({ t: 'boot', code }, [code, direct.port2])
  direct.port1.postMessage({
    t: 'hello',
    plugin: 'com.example.net-probe',
    version: '0.0.0',
    realm: 'background',
    document: null,
    document_id: null,
    document_epoch: 0,
    locale: 'en',
    theme: 'dark',
    grant: '{}',
    api: 1,
    activation: 'startup',
    features: [],
  })
  await Promise.race([finished, sleep(10_000)])
  await sleep(1500)
  direct.port1.close()
  realm.remove()
  return report
}
