// @vitest-environment jsdom
/* oxlint-disable lingui/no-unlocalized-strings */
/**
 * `PluginHost.callCommand` and `hostConsole` (M5-PLAN D1 to D6): the host asks
 * a plugin command for its result and says why when it cannot. The fake
 * scene, realm and harness are copies of the ones in hostCore.test.ts, which
 * does not export them.
 */

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { requiresPreview } from '../test/requiresPreview'
import { createRuntime, HewRefusal, type Hew } from '../../../sdk/plugin/src/core'
import { type HostToRealm } from '../../../sdk/plugin/src/protocol'
import { setBusy } from '../api/busyState'
import type { LiveBridgeDeps } from '../api/liveBridge'
import type { ForwardRequestJson } from '../api/dispatchResult'
import type { Scene } from '../wasm/loader'
import { createPluginHost, type FocusEntry, type HostEnv, type HostScheduler, type HostTimings, type PluginHost, type PortLike, type RealmChannel, type SurfaceChannel } from './hostCore'
import type { PluginStorageBackend } from './storageBackend'
import type { ForwardedKey } from '../keymap/forwarded'
import type { PluginStoreAccess } from './storeAccess'
import type { ContributionStore } from './contributionStore'
import type { DevChange, Installed, Listed, PluginManifest } from './types'
import { PluginError } from './pluginError'
import { compareCodePoints } from './pluginText'

const ID = 'com.example.hello'

type ToastOptions = { from?: string; kind?: 'info' | 'warning' | 'error'; action?: { label: string; run(): void } }

interface Decl {
  id: string
  class: 'read_only' | 'mutating'
  timeout_ms?: number
}

/** The keys each `hew.ui.*` command takes (required ones first), and how
 *  many are required: enough of the kernel's checks to tell a refused frame
 *  from one that reaches a host. */
const UI_PARAMS: Record<string, [number, string[]]> = {
  'hew.ui.toast': [1, ['text', 'kind']],
  'hew.ui.open': [1, ['window', 'params']],
  'hew.ui.close': [1, ['window']],
  'hew.ui.window.set': [1, ['window', 'size', 'position', 'title']],
  'hew.ui.window.focus': [1, ['window']],
  'hew.ui.ask': [2, ['title', 'fields', 'buttons']],
  'hew.ui.open_url': [1, ['url']],
}

function uiParamsFit(method: string, params: unknown): boolean {
  const spec = UI_PARAMS[method]
  if (spec === undefined || typeof params !== 'object' || params === null) return false
  const [required, keys] = spec
  const given = params as Record<string, unknown>
  if (Object.keys(given).some((k) => !keys.includes(k)) || keys.slice(0, required).some((k) => !(k in given))) return false
  return method !== 'hew.ui.toast' || (typeof given.text === 'string' && given.text.length >= 1 && given.text.length <= 200)
}

/** The commands only the plugin host performs, and the permission each needs. */
const HOST_IO: Record<string, string> = {
  'hew.files.save_target': 'files',
  'hew.files.write': 'files',
  'hew.files.open': 'files',
  'hew.clipboard.read_text': 'clipboard',
  'hew.clipboard.write_text': 'clipboard',
}

/** Just enough of the kernel's dispatcher: hello, attach, a scene read,
 *  plugin commands forwarded, compounds and busy. */
function fakeScene() {
  let nextConn = 1
  let nextToken = 1
  let nextKernel = 0
  const conns = new Map<number, { plugin: string | null; permissions?: string[]; subscriptions: Set<string> }>()
  /** Events emitted and not yet drained: they go, at the drain, to every
   *  connection subscribed then, as the kernel's do. */
  const emitted: { name: string; params: unknown }[] = []
  /** What a connection's grant receives, as the kernel's `may_receive`. */
  const mayReceive = (conn: number, name: string): boolean => {
    const c = conns.get(conn)
    if (c === undefined) return false
    if (c.plugin === null) return true
    const held = c.permissions ?? []
    if (name === 'selection_changed' || name === 'tool_changed') return held.includes('view')
    if (name === 'plugin_state') return true
    return held.includes('model.read')
  }
  const registered = new Map<string, Decl[]>()
  const pending = new Map<string, { requestId: unknown; mutating: boolean; plugin: string; method: string }>()
  const compounds: { kernel: bigint; forward: number }[] = []
  const events: { conn: number; frame: string }[] = []
  let generation = 1
  const lifecycle: string[] = []
  /** Each connection's open read scopes; a closed connection takes its own
   *  with it. */
  const readScopes = new Map<number, number>()
  const s = {
    docId: undefined as string | undefined,
    document_id: vi.fn((): string | undefined => s.docId),
    /** A lifecycle step, as the app notes one: drained to the host's
     *  broadcast sink. */
    lifecycle(kind: 'opened' | 'saved' | 'closed', documentId: string | null) {
      lifecycle.push(JSON.stringify({ jsonrpc: '2.0', method: `hew.event.document_${kind}`, params: { document: 'doc_1', title: 'Untitled', document_id: documentId } }))
    },
    conns,
    registered,
    compounds,
    events,
    states: [] as [string, string, string | undefined][],
    busy: vi.fn(() => compounds.length > 0),
    set_display_units: vi.fn(),
    set_ui_gesture_armed: vi.fn(),
    set_host_document_id: vi.fn(),
    api_method_mutates: vi.fn((m: string) => m === 'hew.tag.create'),
    tag_meta_paths: vi.fn((): string[] => []),
    take_pending_view_directives: vi.fn(() => '[]'),
    emitted,
    /** Queues an event the next drain sends to every connection
     *  subscribed to it then. */
    emit(name: string, params: unknown = {}) {
      emitted.push({ name, params })
    },
    drain_events: vi.fn(() => {
      const out: { conn: number | null; frames: string[] }[] = events.splice(0).map((e) => ({ conn: e.conn, frames: [e.frame] }))
      if (lifecycle.length > 0) out.push({ conn: null, frames: lifecycle.splice(0) })
      for (const e of emitted.splice(0)) {
        for (const [conn, c] of conns) {
          if (c.subscriptions.has(e.name) && mayReceive(conn, e.name)) {
            out.push({ conn, frames: [JSON.stringify({ jsonrpc: '2.0', method: `hew.event.${e.name}`, params: e.params })] })
          }
        }
      }
      return JSON.stringify(out)
    }),
    api_connection_open: vi.fn(() => {
      const id = nextConn++
      conns.set(id, { plugin: null, subscriptions: new Set() })
      return id
    }),
    api_plugin_connection_open: vi.fn((grant: string) => {
      const id = nextConn++
      const g = JSON.parse(grant) as { plugin: string; permissions: string[] }
      conns.set(id, { plugin: g.plugin, permissions: g.permissions, subscriptions: new Set() })
      return id
    }),
    // The kernel's in-place grant change: the same plugin only; what the
    // new grant cannot receive is unsubscribed.
    api_connection_set_grant: vi.fn((id: number, grant: string) => {
      const c = conns.get(id)
      const g = JSON.parse(grant) as { plugin: string; permissions: string[] }
      if (c === undefined || c.plugin === null || c.plugin !== g.plugin) throw new Error('GRANT: refused')
      c.permissions = g.permissions
      for (const name of [...c.subscriptions]) if (!mayReceive(id, name)) c.subscriptions.delete(name)
    }),
    api_connection_close: vi.fn((id: number) => {
      conns.delete(id)
      readScopes.delete(id)
    }),
    /** Ends asked of an open connection that had no scope open. */
    strayScopeEnds: [] as number[],
    /** How many read scopes `id` holds; 0 for a closed connection. */
    readScopeDepth: (id: number): number => readScopes.get(id) ?? 0,
    api_connection_begin_read_scope: vi.fn((id: number) => {
      if (!conns.has(id)) throw new Error('READ_SCOPE: unknown API connection')
      readScopes.set(id, (readScopes.get(id) ?? 0) + 1)
    }),
    api_connection_end_read_scope: vi.fn((id: number) => {
      if (!conns.has(id)) throw new Error('READ_SCOPE: unknown API connection')
      const depth = readScopes.get(id) ?? 0
      if (depth === 0) s.strayScopeEnds.push(id)
      else readScopes.set(id, depth - 1)
    }),
    register_plugin_commands: vi.fn((id: string, json: string) => {
      registered.set(id, JSON.parse(json) as Decl[])
    }),
    unregister_plugin_commands: vi.fn((id: string) => {
      registered.delete(id)
    }),
    note_plugin_state: vi.fn((id: string, state: string, detail?: string) => {
      s.states.push([id, state, detail])
    }),
    note_ui_event: vi.fn((_plugin: string, _event: string, _window: string, _reason?: string) => {}),
    api_dispatch: vi.fn((conn: number, frame: string) => s.run(conn, frame, null)),
    api_dispatch_in_forward: vi.fn((conn: number, token: bigint, frame: string) => s.run(conn, frame, Number(token))),
    run(conn: number, frame: string, stamp: number | null): string | undefined {
      const req = JSON.parse(frame) as { id?: unknown; method: string; params?: unknown }
      if (req.id === undefined) return undefined
      const reply = (body: object) => JSON.stringify({ reply: JSON.stringify({ jsonrpc: '2.0', id: req.id, ...body }) })
      if (!conns.has(conn)) return reply({ error: { code: -32003, message: 'unknown API connection' } })
      if (compounds.length > 0 && stamp !== compounds[compounds.length - 1].forward) {
        return reply({ error: { code: -32000, message: 'refused', data: { refusal: 'document_busy' } } })
      }
      if (req.method === 'hew.meta.hello' || req.method === 'hew.doc.attach') return reply({ result: {} })
      // The kernel's read scope (crates/api/src/dispatch.rs): inside one,
      // nothing that changes the document runs.
      const scopeRefused = () => reply({ error: { code: -32001, message: 'this command is not available while serving a read-only command', data: { refusal: 'read_only_forward' } } })
      if ((readScopes.get(conn) ?? 0) > 0 && req.method === 'hew.tag.create') return scopeRefused()
      if (req.method === 'hew.doc.save') {
        const c = conns.get(conn)!
        if (c.plugin !== null && !(c.permissions ?? []).includes('documents.save')) {
          return reply({ error: { code: -32001, message: 'not permitted', data: { method: req.method, permission: 'documents.save' } } })
        }
        return reply({ result: { format: 'hew' } })
      }
      if (req.method === 'hew.view.enter') return reply({ result: {} })
      if (
        req.method === 'hew.doc.transact' &&
        (req.params as { commands?: { method?: string }[] } | undefined)?.commands?.[0]?.method === 'hew.view.enter'
      ) return reply({ result: { results: [{}], label: 'hew.view.enter' } })
      if (req.method === 'hew.event.subscribe' || req.method === 'hew.event.unsubscribe') {
        const c = conns.get(conn)!
        const denied: string[] = []
        for (const name of (req.params as { events: string[] }).events) {
          if (req.method === 'hew.event.unsubscribe') c.subscriptions.delete(name)
          else if (mayReceive(conn, name)) c.subscriptions.add(name)
          else denied.push(name)
        }
        return reply({ result: { subscribed: [...c.subscriptions].sort(), denied } })
      }
      // Served by the page's host for a plugin's own realm; anyone else
      // reaching the kernel is refused, as the kernel's handler does.
      if (req.method === 'hew.permissions.request') {
        return reply({ error: { code: -32000, message: 'refused', data: { refusal: 'host_capability_missing' } } })
      }
      // The kernel's `hew.ui.*` (crates/api/src/commands/ui.rs): the params
      // are checked, then there is no host to show anything.
      if (req.method.startsWith('hew.ui.')) {
        if (!uiParamsFit(req.method, req.params)) return reply({ error: { code: -32602, message: 'invalid params' } })
        return reply({ error: { code: -32000, message: 'refused', data: { refusal: 'host_capability_missing', failed_index: 0, failed_method: req.method, detail: {}, explanation: 'Not here.' } } })
      }
      // The files and clipboard commands, as the kernel answers them: a
      // plugin without the permission is refused, and anyone who reaches
      // the kernel is told the host must do it, a one-command transaction
      // included.
      const hostIo = req.method === 'hew.doc.transact' ? (req.params as { commands?: { method: string }[] } | undefined)?.commands?.[0]?.method : req.method
      const hostIoPermission = HOST_IO[hostIo ?? '']
      if (hostIoPermission !== undefined) {
        const c = conns.get(conn)!
        if (c.plugin !== null && !(c.permissions ?? []).includes(hostIoPermission)) {
          return reply({ error: { code: -32001, message: 'not permitted', data: { method: hostIo, permission: hostIoPermission } } })
        }
        return reply({ error: { code: -32000, message: 'refused', data: { refusal: 'host_capability_missing' } } })
      }
      if (req.method === 'hew.query.scene') return reply({ result: { tree: [{ kind: 'object' }, { kind: 'object' }], generation } })
      if (req.method === 'hew.tag.create') {
        generation++
        return reply({ result: { results: [{}], label: 'Tag' } })
      }
      // A transaction of one plugin command forwards it, as the kernel does.
      const commands = req.method === 'hew.doc.transact' ? (req.params as { commands?: { method: string; params?: unknown }[] }).commands : undefined
      const method = commands?.length === 1 ? commands[0].method : req.method
      const params = commands?.length === 1 ? (commands[0].params ?? {}) : req.params
      for (const [plugin, decls] of registered) {
        const decl = decls.find((d) => `${plugin}.${d.id}` === method)
        if (decl === undefined) continue
        if ((readScopes.get(conn) ?? 0) > 0 && decl.class === 'mutating') return scopeRefused()
        const token = nextToken++
        pending.set(`${conn}:${token}`, { requestId: req.id, mutating: decl.class === 'mutating', plugin, method })
        return JSON.stringify({
          pending: {
            token,
            forward: {
              token,
              plugin,
              local: decl.id,
              method,
              request_id: req.id,
              params: params ?? {},
              mutating: decl.class === 'mutating',
              label: null,
              timeout_ms: decl.timeout_ms ?? 50_000,
              concurrency: 'parallel',
              caller: { identity: `live:${conn}`, plugin: conns.get(conn)?.plugin ?? null, app: null, forward: stamp },
            },
          },
        })
      }
      return reply({ error: { code: -32601, message: 'method not found' } })
    },
    // The kernel's own mapping (crates/api/src/dispatch.rs, `complete_forward`).
    api_complete_forward: vi.fn((conn: number, token: bigint, replyJson: string) => {
      const p = pending.get(`${conn}:${token}`)
      if (p === undefined) throw new Error('FORWARD: unknown forward token')
      pending.delete(`${conn}:${token}`)
      const r = JSON.parse(replyJson) as { ok?: unknown; refusal?: { name: string; explanation: string; detail?: unknown }; failed?: string }
      const id = p.requestId
      if ('ok' in r) return JSON.stringify({ jsonrpc: '2.0', id, result: r.ok })
      const refused = (refusal: string, explanation: string, detail: unknown = {}) =>
        JSON.stringify({ jsonrpc: '2.0', id, error: { code: -32000, message: 'refused', data: { refusal, failed_index: 0, failed_method: p.method, detail, explanation } } })
      if (r.refusal !== undefined) return refused(`${p.plugin}.${r.refusal.name}`, r.refusal.explanation, r.refusal.detail ?? {})
      switch (r.failed) {
        case 'timeout':
          return JSON.stringify({ jsonrpc: '2.0', id, error: { code: -32003, message: 'the plugin did not answer in time', data: { plugin: p.plugin, method: p.method, reason: 'timeout' } } })
        case 'crashed':
          return JSON.stringify({ jsonrpc: '2.0', id, error: { code: -32003, message: 'the plugin stopped while handling this command', data: { plugin: p.plugin, method: p.method, reason: 'crashed' } } })
        case 'cancelled':
          return refused('plugin_command_cancelled', 'The user cancelled this command while it was running.')
        case 'unavailable':
          return refused('plugin_unavailable', 'This plugin is not running. Start it or reload it, then try again.', { plugin: p.plugin })
        case 'no_handler':
          return JSON.stringify({ jsonrpc: '2.0', id, error: { code: -32601, message: 'the plugin registers no handler for this command', data: { plugin: p.plugin, method: p.method } } })
      }
      throw new Error('FORWARD: malformed forward reply')
    }),
    compound_begin: vi.fn((_conn: number, token: bigint) => {
      const kernel = BigInt(100 + nextKernel++)
      compounds.push({ kernel, forward: Number(token) })
      return kernel
    }),
    // Like the kernel: only the innermost closes; a mismatch changes nothing.
    compound_end: vi.fn((kernel: bigint) => {
      if (compounds[compounds.length - 1]?.kernel !== kernel) throw new Error('CompoundTokenMismatch')
      compounds.pop()
      return '{}'
    }),
    compound_abort: vi.fn((kernel: bigint) => {
      if (compounds[compounds.length - 1]?.kernel !== kernel) throw new Error('CompoundTokenMismatch')
      compounds.pop()
    }),
    compound_depth: vi.fn(() => compounds.length),
  }
  return s
}

type FakeScene = ReturnType<typeof fakeScene>

const isBuffer = (v: unknown): v is ArrayBuffer => Object.prototype.toString.call(v) === '[object ArrayBuffer]'

/** The same bytes in a buffer of this environment's own `ArrayBuffer`.
 *  Under jsdom, what `structuredClone` and `TextEncoder` make belongs to
 *  Node's realm and fails `instanceof`, which no browser's message does. */
function ownBuffer(buffer: ArrayBuffer): ArrayBuffer {
  if (buffer instanceof ArrayBuffer) return buffer
  const own = new ArrayBuffer((buffer as ArrayBuffer).byteLength)
  new Uint8Array(own).set(new Uint8Array(buffer))
  return own
}

function manifest(over: Partial<Record<string, unknown>> = {}): PluginManifest {
  return {
    id: ID,
    name: 'Hello',
    version: '0.1.0',
    main: 'dist/background.js',
    permissions: ['model.read'],
    activation: ['on_command'],
    contributes: { commands: [{ id: 'greet', class: 'read_only', summary: 'Greets.' }, { id: 'tag', class: 'mutating', summary: 'Adds a tag.' }] },
    ...over,
  } as PluginManifest
}

function installed(over: Partial<Installed> = {}): Installed {
  return {
    schema: 1,
    id: ID,
    version: '0.1.0',
    source: { kind: 'file', name: 'hello.hewplugin' },
    installed_at_ms: 0,
    grant: ['model.read'],
    optional_granted: ['model.write'],
    enabled: true,
    startup_allowed: false,
    data_version: 0,
    ...over,
  }
}

/** A plugin's background, run by the real runtime over a fake port. */
type Main = (hew: Hew, H: typeof HewRefusal) => void

interface Harness {
  scene: FakeScene
  host: PluginHost
  env: HostEnv
  realms: { channel: RealmChannel; toRealm: HostToRealm[]; send(data: unknown, ports?: MessagePort[]): void; silent: boolean; transfers: { message: Wire; transfer: Transferable[] }[] }[]
  /** The surface frames made, in order. */
  surfaces: FakeSurface[]
  /** The keys the host handed to the keymap, in order, each with whether
   *  Undo and Redo were allowed. */
  keys: { key: ForwardedKey; allowHistory: boolean }[]
  /** What happened to realm ports and surface frames, in one order:
   *  `realm0:<t>`, `surface0:<t>`, `surface0:remove`. */
  trail: string[]
  list: Listed[]
  changed(): void
  storageChanged(id: string, keys: string[], scope?: 'plugin' | 'document', documentId?: string | null): void
  /** Document storage, by `<plugin id>/<document id>`. */
  docs: Map<string, Map<string, string>>
  /** Sends `plugins-dev-changed`, as the store access passes it on. */
  devChanged(change: DevChange): void
  stored: Map<string, string>
  storage: PluginStorageBackend
  toasts: string[]
  /** Each toast with what came beside its text. */
  toastCalls: { message: string; options: ToastOptions | undefined }[]
  logs: string[]
  setMain(main: Main): void
  grantCalls: [string, string, string][]
  /** The `viewer` flag of each grant built, in order. */
  viewerCalls: boolean[]
  bridge: LiveBridgeDeps
}

/** A message of any of the plugin protocols, as the fakes record it. */
type Wire = { t: string; [key: string]: unknown }

/** A surface frame after its handshake: the host's end of its one port. No
 *  page runs in it; a test says what the boot script would send. */
interface FakeSurface {
  info: { plugin: string; window: string; title: string }
  channel: SurfaceChannel
  /** What the host posted, with each message's transfer list. */
  posted: { message: Wire; transfer: Transferable[] }[]
  /** Whether pings are answered. */
  answers: boolean
  removed: boolean
  /** Whether the frame is the page's focused element. */
  focused: boolean
  /** How often the host took the focus away from it. */
  blurred: number
  /** How often the host put the focus back where it was (R40). */
  restored: number
  /** The focus comes into the frame from the page: by a Tab there (true or
   *  'tab'), by Hew's own code ('host'), or with neither (the default). */
  focusIn(how?: boolean | FocusEntry): void
  send(data: unknown, ports?: MessagePort[]): void
  /** The frame element loads a second document. */
  loadAgain(): void
}

const flush = async (n = 20): Promise<void> => {
  for (let i = 0; i < n; i++) await Promise.resolve()
}

/** A scheduler whose later tasks can be held: while held, the host checks
 *  and queues what a realm sends but handles none of it. */
function holdingSched(): { sched: HostScheduler; hold(): void; release(): void } {
  const queued: (() => void)[] = []
  let holding = false
  return {
    sched: {
      now: () => Date.now(),
      later(fn) {
        if (holding) queued.push(fn)
        else queueMicrotask(fn)
      },
    },
    hold: () => (holding = true),
    release() {
      holding = false
      for (const fn of queued.splice(0)) fn()
    },
  }
}

interface HarnessOpts {
  list?: Listed[]
  main?: Main
  /** Each plugin's own background, by id; `main` for the rest. */
  mains?: Record<string, Main>
  timings?: Partial<HostTimings>
  sched?: HostScheduler
  platform?: 'desktop' | 'web' | 'shop'
  /** Stands in for the store's read of a package file. */
  readFile?: (id: string, path: string, maxBytes?: number) => Promise<ArrayBuffer>
  /** Runs before a realm frame answers. */
  beforeOpen?: () => Promise<void>
  /** Runs before a surface frame answers; a rejection is a frame that
   *  never completed its handshake. */
  beforeSurface?: () => Promise<void>
  /** An environment with no keymap to hand a window's keys to. */
  noKeymap?: boolean
  /** The shell's developer mode; none (as on the web) when absent. */
  devMode?: () => Promise<boolean>
  /** The person's answers to permission requests. */
  grants?: HostEnv['grants']
  /** Document storage shared with another harness (two windows). */
  docs?: Map<string, Map<string, string>>
  /** Makes the store's document writes fail while it answers true. */
  docSetFails?: () => boolean
  /** The document's persistent id when the host starts. */
  documentId?: string | null
  report?: HostEnv['report']
  console?: HostEnv['console']
  /** The contributions store the host writes. */
  contributions?: ContributionStore
  sweepUiState?: HostEnv['sweepUiState']
  /** More of `HostEnv`, laid over the harness's own. */
  env?: Record<string, unknown>
  /** The effects behind `hew.files.*` and `hew.clipboard.*`. */
  effects?: Record<string, unknown>
  /** The Units setting the host passes to realms. */
  units?: Pick<HostEnv, 'units' | 'onUnitsChange'>
}

function harness(opts: HarnessOpts = {}): Harness {
  const scene = fakeScene()
  if (opts.documentId !== undefined && opts.documentId !== null) scene.docId = opts.documentId
  let main: Main = opts.main ?? ((hew) => hew.commands.handle('greet', (p) => ({ greeting: `Hello, ${(p as { name?: string }).name ?? 'Hew'}!` })))
  let onChanged: (() => void) | null = null
  let onStorage: ((id: string, keys: string[], scope: 'plugin' | 'document', documentId: string | null) => void) | null = null
  let onDev: ((change: DevChange) => void) | null = null
  const stored = new Map<string, string>()
  const toasts: string[] = []
  const toastCalls: Harness['toastCalls'] = []
  const logs: string[] = []
  const grantCalls: [string, string, string][] = []
  const viewerCalls: boolean[] = []
  const realms: Harness['realms'] = []
  const surfaces: FakeSurface[] = []
  const trail: string[] = []
  const keys: Harness['keys'] = []
  const h = {} as Harness
  const store: PluginStoreAccess = {
    list: async () => h.list,
    // The main script is the plugin's id, so the realm knows whose it runs.
    readFile: (id, path, maxBytes) => (opts.readFile ?? (async (i: string) => new TextEncoder().encode(i).buffer as ArrayBuffer))(id, path, maxBytes),
    onChanged: (fn) => {
      onChanged = fn
      return () => (onChanged = null)
    },
    onStorageChanged: (fn) => {
      onStorage = fn
      return () => (onStorage = null)
    },
    ...(opts.devMode === undefined ? {} : { devMode: opts.devMode }),
    onDevChanged: (fn) => {
      onDev = fn
      return () => (onDev = null)
    },
  }
  const docs = opts.docs ?? new Map<string, Map<string, string>>()
  const docMap = (id: string, doc: string): Map<string, string> => {
    const k = `${id}/${doc}`
    let m = docs.get(k)
    if (m === undefined) {
      m = new Map()
      docs.set(k, m)
    }
    return m
  }
  const storage: PluginStorageBackend = {
    docGet: vi.fn(async (id: string, doc: string, key: string) => docMap(id, doc).get(key) ?? null),
    docSet: vi.fn(async (id: string, doc: string, key: string, value: string) => {
      if (opts.docSetFails?.() === true) throw new PluginError('io', 'the disk is busy')
      if (value.length > 100) throw new PluginError('storage_quota', 'full')
      docMap(id, doc).set(key, value)
    }),
    docDelete: vi.fn(async (id: string, doc: string, key: string) => {
      docMap(id, doc).delete(key)
    }),
    // Code-point order, as both real stores list (a sorted map on the desktop).
    docList: vi.fn(async (id: string, doc: string) => [...docMap(id, doc).keys()].sort(compareCodePoints)),
    get: vi.fn(async (_id: string, key: string) => stored.get(key) ?? null),
    set: vi.fn(async (_id: string, key: string, value: string) => {
      if (value.length > 100) throw new PluginError('storage_quota', 'full')
      stored.set(key, value)
    }),
    delete: vi.fn(async (_id: string, key: string) => {
      stored.delete(key)
    }),
    list: vi.fn(async () => [...stored.keys()].sort()),
  }
  const bridge: LiveBridgeDeps = {
    getScene: () => scene as unknown as Scene,
    getViewportApi: () => null,
    reconcile: vi.fn(),
    reconcileVisibility: vi.fn(),
    reseedViewState: vi.fn(),
  }
  const env: HostEnv = {
    scene: () => scene as unknown as Scene,
    bridge,
    platform: opts.platform ?? 'web',
    store,
    storage,
    grantJson: (id, doc, names, viewer) => {
      grantCalls.push([id, doc, names])
      viewerCalls.push(viewer)
      const all = JSON.parse(names) as string[]
      const permissions = viewer ? all.filter((n) => n === 'model.read' || n === 'view') : all
      return JSON.stringify({ ceiling: 'core', permissions, plugin: id, app: null, document: doc })
    },
    ...(opts.grants === undefined ? {} : { grants: opts.grants }),
    ...(opts.report === undefined ? {} : { report: opts.report }),
    ...(opts.console === undefined ? {} : { console: opts.console }),
    ...(opts.contributions === undefined ? {} : { contributions: opts.contributions }),
    ...(opts.sweepUiState === undefined ? {} : { sweepUiState: opts.sweepUiState }),
    ...(opts.effects ?? {}),
    ...(opts.units ?? {}),
    async openRealm(code) {
      await opts.beforeOpen?.()
      const pluginId = new TextDecoder().decode(code)
      const entry = { toRealm: [] as HostToRealm[], silent: false, transfers: [] } as unknown as Harness['realms'][number]
      const index = realms.length
      let hostPort: PortLike
      // The realm side: the real runtime, its messages cloned to the host.
      const rt = createRuntime({
        post: (m: unknown, transfer?: Transferable[]) => {
          if (entry.silent) return
          // Cloned as the runtime posts it, so a transferred buffer is
          // gone from the realm the moment the call returns.
          const data = structuredClone(m, transfer === undefined ? undefined : { transfer }) as { bytes?: unknown }
          if (isBuffer(data.bytes)) data.bytes = ownBuffer(data.bytes)
          queueMicrotask(() => hostPort.onmessage?.({ data, ports: [] } as unknown as MessageEvent))
        },
        console: { log: () => {}, info: () => {}, warn: () => {}, error: () => {} },
        now: () => Date.now(),
      })
      ;(opts.mains?.[pluginId] ?? main)(rt.hew, HewRefusal)
      hostPort = {
        onmessage: null,
        postMessage: (m: unknown, transfer: Transferable[] = []) => {
          entry.toRealm.push(m as HostToRealm)
          entry.transfers.push({ message: m as Wire, transfer })
          trail.push(`realm${index}:${(m as Wire).t}`)
          const copy = structuredClone(m)
          queueMicrotask(() => {
            if (!entry.silent || (copy as { t: string }).t !== 'ping') rt.receive(copy)
          })
        },
        close: () => {},
      }
      const control: PortLike = { onmessage: null, postMessage: () => {}, close: () => {} }
      entry.channel = { control, port: hostPort, remove: vi.fn() }
      entry.send = (data, ports = []) => hostPort.onmessage?.({ data, ports } as unknown as MessageEvent)
      realms.push(entry)
      return entry.channel
    },
    async openSurface(info, onLoadAgain) {
      await opts.beforeSurface?.()
      const index = surfaces.length
      const surface = { info, posted: [], answers: true, removed: false, focused: true, blurred: 0, restored: 0 } as unknown as FakeSurface
      let onEnter: ((why: FocusEntry) => void) | null = null
      const port: PortLike = {
        onmessage: null,
        postMessage: (m: unknown, transfer: Transferable[] = []) => {
          const message = m as Wire
          surface.posted.push({ message, transfer })
          trail.push(`surface${index}:${message.t}`)
          if (message.t === 'ping' && surface.answers) queueMicrotask(() => surface.send({ t: 'pong', n: message.n }))
        },
        close: () => {},
      }
      surface.channel = {
        port,
        focused: () => surface.focused && !surface.removed,
        blur: () => {
          surface.blurred++
          surface.focused = false
        },
        onFocusEnter: (fn) => {
          onEnter = fn
        },
        restoreFocus: () => {
          surface.restored++
          surface.focused = false
        },
        remove: vi.fn(() => {
          if (!surface.removed) trail.push(`surface${index}:remove`)
          surface.removed = true
        }),
      }
      surface.send = (data, ports = []) => port.onmessage?.({ data, ports } as unknown as MessageEvent)
      surface.focusIn = (how = false) => {
        surface.focused = true
        onEnter?.(how === true ? 'tab' : how === false ? 'page' : how)
      }
      surface.loadAgain = onLoadAgain
      surfaces.push(surface)
      return surface.channel
    },
    toast: (m: string, options?: ToastOptions) => {
      toasts.push(m)
      toastCalls.push({ message: m, options })
    },
    ...(opts.noKeymap === true ? {} : { forwardKey: (key: ForwardedKey, options: { allowHistory: boolean }) => void keys.push({ key, allowHistory: options.allowHistory }) }),
    log: (level, m) => logs.push(`${level}: ${m}`),
    locale: () => 'en',
    theme: () => 'dark',
  }
  Object.assign(env, opts.env)
  Object.assign(h, {
    scene,
    env,
    realms,
    surfaces,
    keys,
    trail,
    list: opts.list ?? [{ kind: 'installed', installed: installed(), manifest: manifest(), previous_version: null }],
    changed: () => onChanged?.(),
    storageChanged: (id: string, keys: string[], scope: 'plugin' | 'document' = 'plugin', documentId: string | null = null) => onStorage?.(id, keys, scope, documentId),
    docs,
    devChanged: (change: DevChange) => onDev?.(change),
    stored,
    storage,
    toasts,
    toastCalls,
    logs,
    setMain: (m: Main) => (main = m),
    grantCalls,
    viewerCalls,
    bridge,
  })
  h.host = createPluginHost(
    env,
    { pingMs: 2_000, startMs: 10_000, storageDebounceMs: 20, sliceMs: 8, ...opts.timings },
    opts.sched ?? { now: () => Date.now(), later: (fn) => queueMicrotask(fn) },
  )
  return h
}

/** A forward to the hello plugin's `greet`, as the kernel hands one out. */
function forward(over: Partial<ForwardRequestJson> = {}): ForwardRequestJson {
  return {
    token: 1,
    plugin: ID,
    local: 'greet',
    method: `${ID}.greet`,
    request_id: 1,
    params: {},
    mutating: false,
    label: null,
    timeout_ms: 30_000,
    concurrency: 'parallel',
    caller: { identity: 'live:1', plugin: null, app: null, forward: null },
    ...over,
  }
}

/** Calls `method` as a socket client would, through the host's own path. */
type Reply = { result?: unknown; error?: { code?: number; data?: { refusal?: string; reason?: string; plugin?: string } } }
async function call(h: Harness, method: string, params: unknown = {}): Promise<Reply> {
  const conn = h.scene.api_connection_open()
  const reply = await h.host.dispatch(conn, JSON.stringify({ jsonrpc: '2.0', id: 1, method, params }))
  return JSON.parse(reply!) as Reply
}

// ------------------------------------------------------------------ cases

/** The kernel's refusals of a call the plugin never gets, as it words them
 *  (`crates/api/src/dispatch.rs`, `forward` and `complete_forward`). */
const INVALID_WHY = "params do not match com.example.hello.strict's declared schema: /colour: unknown key"
const BAD_WHY = '/sum: expected number, found string'

const cmd = (id: string, over: Record<string, unknown> = {}) => ({ id, class: 'read_only', summary: `The ${id} command.`, ...over })

function pagesManifest(over: Partial<Record<string, unknown>> = {}): PluginManifest {
  return manifest({
    contributes: {
      commands: [
        cmd('greet'),
        cmd('peek'),
        cmd('other'),
        cmd('strict'),
        cmd('badresult'),
        cmd('refuse'),
        cmd('boom'),
        cmd('hold'),
        cmd('slow', { timeout_ms: 2_000 }),
        { id: 'tag', class: 'mutating', summary: 'Adds a tag.' },
      ],
    },
    ...over,
  })
}

const rowOf = (inst: Partial<Installed> = {}, man: Partial<Record<string, unknown>> = {}): Listed[] => [
  { kind: 'installed', installed: installed(inst), manifest: pagesManifest(man), previous_version: null },
]

/** A plugin that answers every command and records what it was asked. */
function plugin() {
  const runs: { command: string; params: unknown }[] = []
  const gates: { release(v?: unknown): void }[] = []
  const main: Main = (hew, H) => {
    const record = (command: string, params: unknown) => runs.push({ command, params })
    hew.commands.handle('greet', (p) => {
      record('greet', p)
      return { greeting: `Hello, ${(p as { name?: string }).name ?? 'Hew'}!` }
    })
    hew.commands.handle('peek', (p) => {
      record('peek', p)
      return { pages: [{ n: 1 }] }
    })
    hew.commands.handle('other', (p) => {
      record('other', p)
      return {}
    })
    hew.commands.handle('strict', (p) => {
      record('strict', p)
      return {}
    })
    hew.commands.handle('badresult', (p) => {
      record('badresult', p)
      return {}
    })
    hew.commands.handle('tag', (p) => {
      record('tag', p)
      return {}
    })
    hew.commands.handle('refuse', (p) => {
      record('refuse', p)
      throw new H('not_today', 'Not today.')
    })
    hew.commands.handle('boom', (p) => {
      record('boom', p)
      throw new Error('boom')
    })
    hew.commands.handle('hold', (p) => {
      record('hold', p)
      return new Promise((res) => gates.push({ release: (v) => res(v ?? { held: true }) }))
    })
    hew.commands.handle('slow', (p) => {
      record('slow', p)
      return new Promise(() => {})
    })
  }
  return { main, runs, gates, of: (c: string) => runs.filter((r) => r.command === c) }
}

/** What the kernel's schema checks do, in front of a call: these two
 *  commands never reach the plugin. */
function kernelRefuses(h: Harness): void {
  const original = h.scene.api_dispatch.getMockImplementation()!
  h.scene.api_dispatch.mockImplementation((conn: number, frame: string) => {
    const req = JSON.parse(frame) as { id?: unknown; method: string }
    const reply = (error: object) => JSON.stringify({ reply: JSON.stringify({ jsonrpc: '2.0', id: req.id, error }) })
    if (req.method === `${ID}.strict`) return reply({ code: -32602, message: INVALID_WHY })
    if (req.method === `${ID}.badresult`) {
      return reply({
        code: -32003,
        message: 'plugin returned a result that does not match its declared schema',
        data: { refusal: 'plugin_bad_result', plugin: ID, method: req.method, why: BAD_WHY, raw: { sum: 'three' } },
      })
    }
    return original(conn, frame)
  })
}

const methodsDispatched = (h: Harness): string[] => h.scene.api_dispatch.mock.calls.map(([, f]) => (JSON.parse(f) as { method: string }).method)

describe('the plugin host, callCommand (D1 to D6)', () => {
  let h: Harness
  let p: ReturnType<typeof plugin>
  let consoleBatches: { level: string; text: string }[][]

  beforeEach((ctx) => {
    requiresPreview(ctx, 'plugins')
    setBusy(null)
    consoleBatches = []
  })
  afterEach(() => {
    h?.host.dispose()
    vi.useRealTimers()
  })

  async function start(opts: Partial<HarnessOpts> = {}): Promise<void> {
    p = plugin()
    h = harness({
      list: rowOf(),
      main: p.main,
      console: (_id, lines) => consoleBatches.push(lines.map(({ level, text }) => ({ level, text }))),
      ...opts,
    })
    await h.host.sync()
  }
  const callIt = (command: string, params: unknown = {}, plugin = ID) => h.host.callCommand(plugin, command, params)
  /** The console lines the host handed on, after its one-second batching. */
  async function consoleText(): Promise<string[]> {
    await vi.advanceTimersByTimeAsync(1_100)
    return consoleBatches.flat().map((l) => l.text)
  }

  describe('a call that works', () => {
    it("returns the command's parsed result", async () => {
      await start()
      expect(await callIt('greet', { name: 'Ada' })).toEqual({ ok: true, value: { greeting: 'Hello, Ada!' } })
      expect(await callIt('peek')).toEqual({ ok: true, value: { pages: [{ n: 1 }] } })
      expect(p.runs).toEqual([
        { command: 'greet', params: { name: 'Ada' } },
        { command: 'peek', params: {} },
      ])
    })

    it('runs the plugin command by its full name, `<plugin id>.<command>`', async () => {
      await start()
      await callIt('greet')
      expect(methodsDispatched(h)).toContain(`${ID}.greet`)
    })

    it('says nothing: no toast, no console line', async () => {
      vi.useFakeTimers()
      await start()
      await callIt('greet')
      expect(h.toasts).toEqual([])
      expect(await consoleText()).toEqual([])
    })
  })

  describe('it never rejects', () => {
    it('answers a plugin that is not installed, a command the plugin does not declare, and odd params', async () => {
      await start()
      await expect(callIt('greet', {}, 'com.example.nobody')).resolves.toMatchObject({ ok: false })
      await expect(callIt('not_a_command')).resolves.toMatchObject({ ok: false })
      const circular: Record<string, unknown> = {}
      circular.self = circular
      await expect(callIt('greet', circular)).resolves.toMatchObject({ ok: false })
      await expect(callIt('greet', undefined)).resolves.toBeDefined()
      await expect(callIt('greet', 7)).resolves.toBeDefined()
    })

    it('answers when the scene is gone', async () => {
      await start()
      h.env.scene = () => null
      await expect(callIt('greet')).resolves.toMatchObject({ ok: false })
    })

    it('answers when the host itself cannot dispatch', async () => {
      await start()
      h.scene.api_dispatch.mockImplementation(() => {
        throw new Error('the scene is gone')
      })
      await expect(callIt('greet')).resolves.toMatchObject({ ok: false })
    })
  })

  describe("'unavailable'", () => {
    it('for a plugin that stopped, which the host does not start again (D3)', async () => {
      await start()
      await callIt('greet')
      h.realms[0].send({ t: 'error', message: 'boom' })
      await flush(40)
      expect(h.host.states()[ID]).toBe('crashed')
      h.toasts.length = 0
      expect(await callIt('greet')).toEqual({ ok: false, why: 'unavailable' })
      expect(h.realms).toHaveLength(1)
      expect(p.of('greet')).toHaveLength(1)
      expect(h.toasts).toEqual([])
    })

    it('for a plugin that is blocked, without starting it', async () => {
      await start({ list: rowOf({ needs_consent: true } as Partial<Installed>) })
      expect(h.host.states()[ID]).toBe('blocked')
      expect(await callIt('greet')).toEqual({ ok: false, why: 'unavailable' })
      expect(h.realms).toHaveLength(0)
    })

    it('for a plugin that is not installed', async () => {
      await start()
      expect(await callIt('greet', {}, 'com.example.nobody')).toEqual({ ok: false, why: 'unavailable' })
      expect(h.realms).toHaveLength(0)
    })

    it('for a plugin that is installed and not enabled, without starting it', async () => {
      await start({ list: rowOf({ enabled: false }) })
      expect(await callIt('greet')).toEqual({ ok: false, why: 'unavailable' })
      expect(h.realms).toHaveLength(0)
    })

    it('for a plugin the person turned off after it ran', async () => {
      await start()
      expect((await callIt('greet')).ok).toBe(true)
      h.list = rowOf({ enabled: false })
      await h.host.sync()
      expect(await callIt('greet')).toEqual({ ok: false, why: 'unavailable' })
    })
  })

  describe("'busy' (D6: callers retry)", () => {
    it('while another command holds the document, without calling the plugin; free again, it works', async () => {
      await start()
      h.scene.compounds.push({ kernel: 999n, forward: 999 })
      expect(await callIt('greet')).toEqual({ ok: false, why: 'busy' })
      expect(p.runs).toEqual([])
      expect(methodsDispatched(h)).not.toContain(`${ID}.greet`)
      expect(h.toasts).toEqual([])
      h.scene.compounds.pop()
      expect(await callIt('greet')).toEqual({ ok: true, value: { greeting: 'Hello, Hew!' } })
    })

    it('is not a stop: the plugin stays as it was and nothing is reported as a failure', async () => {
      await start()
      await callIt('greet')
      h.scene.compounds.push({ kernel: 999n, forward: 999 })
      await callIt('greet')
      h.scene.compounds.pop()
      expect(h.host.states()[ID]).toBe('activated')
      expect(h.scene.states.filter(([, s]) => s === 'crashed')).toEqual([])
    })
  })

  describe("'not_read_only' (D2)", () => {
    it('answers without calling the plugin, or starting it', async () => {
      await start()
      expect(await callIt('tag')).toEqual({ ok: false, why: 'not_read_only' })
      expect(p.runs).toEqual([])
      expect(h.realms).toHaveLength(0)
      expect(methodsDispatched(h)).not.toContain(`${ID}.tag`)
      expect(h.scene.compound_begin).not.toHaveBeenCalled()
      expect(h.toasts).toEqual([])
    })

    it('answers the same for a plugin that is already running', async () => {
      await start()
      await callIt('greet')
      expect(await callIt('tag')).toEqual({ ok: false, why: 'not_read_only' })
      expect(p.of('tag')).toEqual([])
    })
  })

  describe("'failed'", () => {
    it('when the command refuses by name (the plugin stays up)', async () => {
      await start()
      expect(await callIt('refuse')).toEqual({ ok: false, why: 'failed' })
      expect(h.host.states()[ID]).toBe('activated')
      expect(h.toasts).toEqual([])
    })

    it('when the command throws: failed, and the existing stopped-working toast shows once', async () => {
      await start()
      expect(await callIt('boom')).toEqual({ ok: false, why: 'failed' })
      await flush(60)
      expect(h.host.states()[ID]).toBe('crashed')
      expect(h.toasts).toEqual(['Hello stopped working. To start it again, turn it off and on in Settings > Plugins.'])
    })

    it('when the kernel refuses the params as invalid_params; the plugin never runs', async () => {
      await start()
      kernelRefuses(h)
      expect(await callIt('strict', { colour: 'red' })).toEqual({ ok: false, why: 'failed' })
      expect(p.of('strict')).toEqual([])
      expect(h.host.states()[ID]).not.toBe('crashed')
      expect(h.toasts).toEqual([])
    })

    it('when the kernel refuses the plugin result as plugin_bad_result', async () => {
      await start()
      kernelRefuses(h)
      expect(await callIt('badresult')).toEqual({ ok: false, why: 'failed' })
      expect(h.toasts).toEqual([])
    })

    it('when the command passes its timeout: failed, the plugin stopped, one toast, never started again (D3)', async () => {
      vi.useFakeTimers()
      await start()
      const result = callIt('slow')
      await vi.advanceTimersByTimeAsync(2_001)
      expect(await result).toEqual({ ok: false, why: 'failed' })
      expect(h.host.states()[ID]).toBe('crashed')
      expect(h.toasts).toEqual(['Hello stopped working. To start it again, turn it off and on in Settings > Plugins.'])
      expect(h.realms).toHaveLength(1)
      // Asked again, and again later: unavailable, no restart, no second toast.
      expect(await callIt('greet')).toEqual({ ok: false, why: 'unavailable' })
      await vi.advanceTimersByTimeAsync(60_000)
      expect(await callIt('greet')).toEqual({ ok: false, why: 'unavailable' })
      expect(h.host.states()[ID]).toBe('crashed')
      expect(h.realms).toHaveLength(1)
      expect(p.of('greet')).toEqual([])
      expect(h.toasts).toHaveLength(1)
    })
  })

  describe('a plugin that is not running yet (D1)', () => {
    it('starts one that is enabled and never ran, and answers after it ran the command', async () => {
      await start()
      expect(h.host.states()[ID]).toBe('enabled')
      expect(await callIt('greet')).toEqual({ ok: true, value: { greeting: 'Hello, Hew!' } })
      expect(h.realms).toHaveLength(1)
      expect(h.host.states()[ID]).toBe('activated')
    })

    it('waits for one that is still activating, and does not answer early', async () => {
      let open!: () => void
      const opened = new Promise<void>((r) => (open = r))
      await start({ beforeOpen: () => opened })
      let early: unknown = null
      const first = callIt('greet', { name: 'one' }).then((r) => (early = r))
      await vi.waitFor(() => expect(h.host.states()[ID]).toBe('activating'))
      const second = callIt('greet', { name: 'two' })
      await flush(60)
      expect(early).toBeNull()
      open()
      expect(await second).toEqual({ ok: true, value: { greeting: 'Hello, two!' } })
      await first
      expect(early).toEqual({ ok: true, value: { greeting: 'Hello, one!' } })
      expect(h.realms).toHaveLength(1)
    })

    it('starts one that was unloaded for idleness', async () => {
      await start({ timings: { pingMs: 10, idleMs: 60, drainMs: 200 } })
      expect((await callIt('greet')).ok).toBe(true)
      await vi.waitFor(() => expect(h.host.states()[ID]).toBe('enabled'))
      expect(h.realms[0].toRealm.filter((m) => m.t === 'unload')).toHaveLength(1)
      expect(await callIt('greet', { name: 'again' })).toEqual({ ok: true, value: { greeting: 'Hello, again!' } })
      expect(h.realms).toHaveLength(2)
    })
  })

  describe('it is not an action (D1)', () => {
    it('lets every one of several calls to the same command run while one is in flight', async () => {
      await start()
      const a = callIt('hold')
      const b = callIt('hold')
      const c = callIt('hold')
      await vi.waitFor(() => expect(p.gates).toHaveLength(3))
      expect(p.of('hold')).toHaveLength(3)
      for (const g of p.gates) g.release()
      expect(await Promise.all([a, b, c])).toEqual([
        { ok: true, value: { held: true } },
        { ok: true, value: { held: true } },
        { ok: true, value: { held: true } },
      ])
    })

    it('does not take a click action\'s place, and an action does not take its', async () => {
      await start({ list: rowOf({}, { contributes: { commands: [cmd('hold'), cmd('greet')], actions: [{ id: 'go', label: 'Go', command: 'hold' }] } }) })
      const when = { selection: { count: 0, kind: 'none', kinds: [] }, context: { depth: 0, kind: 'root' }, tool: { active: 'select' }, document: { saved: true }, platform: 'web' } as Parameters<PluginHost['runAction']>[2]
      const acting = h.host.runAction(ID, 'go', when)
      await vi.waitFor(() => expect(p.gates).toHaveLength(1))
      const called = callIt('hold')
      await vi.waitFor(() => expect(p.gates).toHaveLength(2))
      expect(h.toasts).toEqual([])
      for (const g of p.gates) g.release()
      expect((await called).ok).toBe(true)
      expect(await acting).toBe('ran')
    })
  })

  describe('no toast for any failure (D5)', () => {
    it('shows none for a stopped, blocked, missing, busy, refused or bad-result call', async () => {
      await start()
      kernelRefuses(h)
      await callIt('greet', {}, 'com.example.nobody')
      await callIt('tag')
      await callIt('strict')
      await callIt('badresult')
      await callIt('refuse')
      h.scene.compounds.push({ kernel: 999n, forward: 999 })
      await callIt('greet')
      h.scene.compounds.pop()
      expect(h.toasts).toEqual([])
      expect(h.toastCalls).toEqual([])
    })
  })

  describe('the plugin console (D4)', () => {
    beforeEach(() => vi.useFakeTimers())

    it('gets one English line naming the command and the reason for a failure', async () => {
      await start()
      kernelRefuses(h)
      await callIt('refuse')
      const lines = await consoleText()
      expect(lines).toHaveLength(1)
      expect(lines[0]).toContain('refuse')
      expect(lines[0]).toMatch(/^[\x20-\x7e]+$/)
    })

    it('quotes the kernel\'s why for invalid_params', async () => {
      await start()
      kernelRefuses(h)
      await callIt('strict', { colour: 'red' })
      const lines = await consoleText()
      expect(lines).toHaveLength(1)
      expect(lines[0]).toContain('strict')
      expect(lines[0]).toContain(INVALID_WHY)
    })

    it('quotes the kernel\'s why for plugin_bad_result', async () => {
      await start()
      kernelRefuses(h)
      await callIt('badresult')
      const lines = await consoleText()
      expect(lines).toHaveLength(1)
      expect(lines[0]).toContain('badresult')
      expect(lines[0]).toContain(BAD_WHY)
    })

    it('says why for a blocked plugin, naming each command: both answer unavailable, one line each', async () => {
      await start({ list: rowOf({ needs_consent: true } as Partial<Installed>) })
      await callIt('greet')
      await callIt('tag')
      const lines = await consoleText()
      expect(lines).toHaveLength(2)
      expect(lines.some((l) => l.includes('greet'))).toBe(true)
      expect(lines.some((l) => l.includes('tag'))).toBe(true)
      expect(new Set(lines).size).toBe(2)
    })

    it('says why for an enabled plugin whose command is not read_only: one English line naming the command and the reason, and no call', async () => {
      await start()
      expect(h.host.states()[ID]).toBe('enabled')
      expect(await callIt('tag')).toEqual({ ok: false, why: 'not_read_only' })
      expect(p.of('tag')).toEqual([])
      const lines = await consoleText()
      expect(lines).toHaveLength(1)
      expect(lines[0]).toContain('tag')
      expect(lines[0]).toContain('not read')
      expect(lines[0]).toMatch(/^[\x20-\x7e]+$/)
    })

    it('says why for a timeout', async () => {
      await start()
      const result = callIt('slow')
      await vi.advanceTimersByTimeAsync(2_001)
      await result
      const lines = await consoleText()
      expect(lines.some((l) => l.includes('slow'))).toBe(true)
    })

    it('reaches a plugin that has no realm: a stopped or blocked one', async () => {
      await start()
      await callIt('greet')
      h.realms[0].send({ t: 'error', message: 'boom' })
      await flush(40)
      await vi.advanceTimersByTimeAsync(1_100)
      consoleBatches.length = 0
      await callIt('peek')
      expect((await consoleText()).some((l) => l.includes('peek'))).toBe(true)
    })

    it('writes one line per plugin, command and reason every 10 seconds, and then another', async () => {
      await start()
      kernelRefuses(h)
      for (let i = 0; i < 5; i++) await callIt('strict', { colour: 'red' })
      expect(await consoleText()).toHaveLength(1)
      // Still inside the ten seconds.
      await vi.advanceTimersByTimeAsync(7_000)
      await callIt('strict', { colour: 'red' })
      expect(await consoleText()).toHaveLength(1)
      // Past them.
      await vi.advanceTimersByTimeAsync(3_000)
      await callIt('strict', { colour: 'red' })
      expect(await consoleText()).toHaveLength(2)
    })

    it('keeps the limit per reason: the same command failing for two reasons in 10 seconds writes two lines, the same reason twice writes one', async () => {
      await start()
      h.scene.compounds.push({ kernel: 999n, forward: 999 })
      expect(await callIt('greet')).toEqual({ ok: false, why: 'busy' })
      expect(await callIt('greet')).toEqual({ ok: false, why: 'busy' })
      h.scene.compounds.pop()
      h.env.scene = () => null
      expect(await callIt('greet')).toEqual({ ok: false, why: 'unavailable' })
      expect(await callIt('greet')).toEqual({ ok: false, why: 'unavailable' })
      const lines = await consoleText()
      expect(lines).toHaveLength(2)
      expect(lines.every((l) => l.includes('greet'))).toBe(true)
      expect(lines.some((l) => l.includes('busy'))).toBe(true)
      expect(lines.some((l) => l.includes('unavailable'))).toBe(true)
      expect(p.runs).toEqual([])
    })

    it('keeps the limit per command and per reason: another command or another reason gets its own line', async () => {
      await start({ list: rowOf({ needs_consent: true } as Partial<Installed>) })
      await callIt('greet')
      await callIt('greet')
      await callIt('peek')
      await callIt('peek')
      await callIt('tag')
      await callIt('tag')
      const lines = await consoleText()
      // greet and peek (unavailable), tag (not read only): three lines, not six.
      expect(lines).toHaveLength(3)
      for (const c of ['greet', 'peek', 'tag']) expect(lines.filter((l) => l.includes(c))).toHaveLength(1)
    })

    it('keeps the limit per plugin', async () => {
      const OTHER = 'com.example.other'
      await start({
        list: [...rowOf({ needs_consent: true } as Partial<Installed>), { kind: 'installed', installed: installed({ id: OTHER, needs_consent: true } as Partial<Installed>), manifest: pagesManifest({ id: OTHER }), previous_version: null }],
        console: (id, lines) => consoleBatches.push(lines.map(({ level, text }) => ({ level, text: `${id}|${text}` }))),
      })
      await callIt('greet')
      await callIt('greet', {}, OTHER)
      await callIt('greet')
      const lines = await consoleText()
      expect(lines).toHaveLength(2)
      expect(lines.filter((l) => l.startsWith(`${OTHER}|`))).toHaveLength(1)
    })

    it('does not count against the limit of a running realm\'s own console', async () => {
      await start()
      await callIt('greet')
      for (let i = 0; i < 3; i++) h.realms[0].send({ t: 'console', level: 'info', args: [`line ${i}`], at: 0 })
      await flush(20)
      await callIt('tag')
      const lines = await consoleText()
      expect(lines.filter((l) => l.startsWith('line '))).toHaveLength(3)
      expect(lines.filter((l) => l.includes('tag'))).toHaveLength(1)
    })

    it('hostConsole keys on the caller\'s key, never on the text: many distinct texts under one key write one line', async () => {
      await start()
      for (let i = 0; i < 50; i++) h.host.hostConsole(ID, `labels: page ${i}: item ${i}: text cut to 200 characters`, 'page:cut:text')
      const lines = await consoleText()
      expect(lines).toHaveLength(1)
      expect(lines[0]).toContain('page 0')
    })

    it('hostConsole with no key does not key on the text either', async () => {
      await start()
      for (let i = 0; i < 50; i++) h.host.hostConsole(ID, `plugin text ${i}`)
      expect(await consoleText()).toHaveLength(1)
    })

    it('hostConsole keeps a bounded number of keys, dropping the oldest', async () => {
      await start()
      h.host.hostConsole(ID, 'first', 'k:first')
      for (let i = 0; i < 600; i++) h.host.hostConsole(ID, `line ${i}`, `k:${i}`)
      // Inside the ten seconds, but the first key was dropped to keep the map bounded.
      h.host.hostConsole(ID, 'first again', 'k:first')
      const lines = await consoleText()
      expect(lines).toContain('first again')
    })
  })
})
