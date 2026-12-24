// @vitest-environment jsdom
/**
 * The plugin host against a fake Scene and an in-memory realm that runs the
 * real SDK runtime (`sdk/plugin/src/core.ts`), every message structured-
 * cloned as a port would. What a real frame and Worker add (the policy, the
 * sandbox) is the browser specs' to prove.
 */

import { readFileSync } from 'node:fs'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { afterEach, beforeEach, describe, expect, it, vi, type Mock } from 'vitest'
import { requiresPreview } from '../test/requiresPreview'
import { createRuntime, HewRefusal, type Hew } from '../../../sdk/plugin/src/core'
import { RUNTIME_LIMITS, type HostToRealm } from '../../../sdk/plugin/src/protocol'
import { getBusy, getBusyPulse, notifyBusy, setBusy } from '../api/busyState'
import { pumpEvents, setPumpDocumentId } from '../api/eventPump'
import { installLiveBridge, type LiveBridgeDeps } from '../api/liveBridge'
import { setForwardRouter } from '../api/forwardRouter'
import type { ForwardRequestJson } from '../api/dispatchResult'
import type { Scene } from '../wasm/loader'
import type { UnitsState } from '../units/unitsApi'
import { storeBlock, BYTES_COMMANDS, createPluginHost, DEFAULT_TIMINGS, FOCUS_GRACE_MS, FOCUS_THEFT_REASON, FOCUS_THEFTS_TO_STOP, FOCUS_POINTER_MS, MAX_FORWARD_TIMEOUT_MS, MAX_PENDING_BUS, surfaceKeyPlatform, type HostScheduler, type HostTimings, forwardTimeoutMs, packagePath, readForwardReply, type FocusEntry, type HostEnv, type PluginHost, type PortLike, type RealmChannel, type SurfaceChannel } from './hostCore'
import { failures, noteFailures, resetHostState } from './hostState'
import type { PluginStorageBackend } from './storageBackend'
import type { ForwardedKey } from '../keymap/forwarded'
import type { PluginStoreAccess } from './storeAccess'
import type { DevChange, Installed, Listed, PluginManifest } from './types'
import { PluginError } from './pluginError'
import { compareCodePoints } from './pluginText'
import { isExecutableName } from './fileRules'
import { webGrantDecider } from './grantSheet'

// The live bridge installs only in the desktop shell: one test below turns
// that on and speaks to it as the shell does.
const shell = vi.hoisted(() => ({
  on: false,
  listeners: new Map<string, (event: { payload: unknown }) => void>(),
  emitted: [] as [string, unknown][],
}))
vi.mock('../io/fileHost', async (importOriginal) => {
  const real = await importOriginal<typeof import('../io/fileHost')>()
  return { ...real, get isTauri() { return shell.on || real.isTauri } }
})
// And the coupling that sends the bridge's forwards to a host.
vi.mock('../preview', async (importOriginal) => {
  const real = await importOriginal<typeof import('../preview')>()
  return { ...real, behaviorEnabled: (id: string) => (shell.on && id === 'plugin-forward') || real.behaviorEnabled(id) }
})
vi.mock('@tauri-apps/api/webviewWindow', () => ({
  getCurrentWebviewWindow: () => ({
    listen: (event: string, handler: (event: { payload: unknown }) => void) => {
      shell.listeners.set(event, handler)
      return Promise.resolve(() => {})
    },
  }),
}))
vi.mock('@tauri-apps/api/event', () => ({
  emit: (event: string, payload: unknown) => {
    shell.emitted.push([event, payload])
    return Promise.resolve()
  },
}))
import { createContributionStore, type ContributionStore } from './contributionStore'
import { createElement } from 'react'
import { cleanup, render } from '@testing-library/react'
import { PluginWindowLayer } from './PluginWindowLayer'
import { createPluginUi } from './pluginUi'
import { createPrintHostFacade } from './printHostFacade'
import { createPluginPrintStore } from './printStore'
import { createHostSheetStore } from './sheetHostFacade'
import { createWindowStore } from './windowStore'
import type { WhenContext } from './when'
import { ALL_PURE_READ, NOT_ALL_PURE_READ, refreshCounts, transactAnswer, transactFrame } from '../test/pureReadCases'

// ------------------------------------------------- the seam of `hew.ui.*`
// What the host asks of the window it runs in. These shapes are the
// contract between the host and the window's own components; hostCore.ts
// declares them, and these copies pin them.

/** What comes beside a toast's text: who it is from (shown by the window
 *  as a name), how grave it is, and its one button. */
type ToastOptions = { from?: string; kind?: 'info' | 'warning' | 'error'; action?: { label: string; run(): void } }

interface AskRequest {
  plugin: string
  pluginName: string
  title: string
  fields: { id: string; kind: string; label: string; default?: unknown; options?: string[]; min?: number; max?: number; step?: number; placeholder?: string }[]
  /** `[accept, cancel]`, or null for Hew's own. */
  buttons: [string, string] | null
}
type AskAnswer = { values: Record<string, unknown> } | { cancelled: true }
interface OpenUrlRequest {
  plugin: string
  pluginName: string
  url: string
}
interface PluginSheets {
  ask(request: AskRequest, signal: AbortSignal): Promise<AskAnswer>
  /** Resolves true when the person chose to open it (the sheet opened it,
   *  inside that click). */
  openUrl(request: OpenUrlRequest, signal: AbortSignal): Promise<boolean>
}
interface PluginWindowRow {
  plugin: string
  window: string
  pluginName: string
  title: string
  state: 'starting' | 'running' | 'stopped' | 'blocked'
  blocked: 'needs_developer_mode' | 'needs_review' | 'folder_missing' | 'main_missing' | null
  /** Why a stopped window's plugin stopped, where the notice says so (R50). */
  notice?: string
}
type WindowChange = { size?: 'default' | [number, number]; position?: 'center' | [number, number]; title?: string }
interface PluginWindowLayer {
  /** Every open window of every plugin, after each change. */
  show(windows: PluginWindowRow[]): void
  focus(plugin: string, window: string): void
  set(plugin: string, window: string, change: WindowChange): void
}
type RestartingHost = { restartPlugin(id: string): Promise<void> }

/** The installer the web decider writes through, where a test gives one. */
const webInstaller = vi.hoisted(() => ({ current: null as unknown }))
vi.mock('./installer', async (original) => {
  const real = await original<typeof import('./installer')>()
  return { ...real, pluginInstaller: () => webInstaller.current ?? real.pluginInstaller() }
})

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), '../../..')
const ID = 'com.example.hello'

// ------------------------------------------------------------------ fakes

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
  'hew.files.view_pdf': 'files',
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
          return JSON.stringify({ jsonrpc: '2.0', id, error: { code: -32003, message: 'the plugin could not finish this command', data: { plugin: p.plugin, method: p.method, reason: 'crashed' } } })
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

// ------------------------------------------------------------------ tests

describe('the plugin host', () => {
  let h: Harness
  beforeEach((ctx) => {
    requiresPreview(ctx, 'plugins')
    setBusy(null)
  })
  afterEach(() => {
    h?.host.dispose()
    vi.useRealTimers()
  })

  it('registers the stored commands of enabled plugins only, and starts nothing', async () => {
    h = harness({
      list: [
        { kind: 'installed', installed: installed(), manifest: manifest(), previous_version: null },
        { kind: 'installed', installed: installed({ id: 'com.example.off', enabled: false }), manifest: manifest({ id: 'com.example.off' }), previous_version: null },
        { kind: 'unreadable', id: 'com.example.bad', reason: 'x' },
      ],
    })
    await h.host.sync()
    expect([...h.scene.registered.keys()]).toEqual([ID])
    expect(h.scene.registered.get(ID)!.map((d) => d.id)).toEqual(['greet', 'tag'])
    expect(h.host.states()).toEqual({ [ID]: 'enabled' })
    expect(h.realms).toHaveLength(0)
  })

  it('starts a realm on the first forward, with the grant the kernel builds from the stored record', async () => {
    h = harness()
    await h.host.sync()
    const reply = await call(h, `${ID}.greet`, { name: 'Kurt' })
    expect(reply.result).toEqual({ greeting: 'Hello, Kurt!' })
    expect(h.grantCalls).toEqual([[ID, 'doc_1', '["model.read","model.write"]']])
    expect(h.host.states()).toEqual({ [ID]: 'activated' })
    const hello = h.realms[0].toRealm[0]
    expect(hello).toMatchObject({ t: 'hello', plugin: ID, document: 'doc_1', activation: 'command', realm: 'background' })
    // hello and attach went out on the plugin's own connection.
    const pluginConn = [...h.scene.conns].find(([, c]) => c.plugin === ID)![0]
    const sent = h.scene.api_dispatch.mock.calls.filter(([conn]) => conn === pluginConn).map(([, f]) => (JSON.parse(f) as { method: string }).method)
    expect(sent.slice(0, 2)).toEqual(['hew.meta.hello', 'hew.doc.attach'])
    expect(h.scene.states).toContainEqual([ID, 'loaded', undefined])
    // A second call reuses the realm.
    await call(h, `${ID}.greet`, {})
    expect(h.realms).toHaveLength(1)
  })

  it("routes a handler's bus calls on its own connection and returns the replies", async () => {
    h = harness({
      main: (hew) =>
        hew.commands.handle('greet', async () => {
          const scene = (await hew.api.query.scene({})) as { tree: unknown[] }
          return { greeting: 'Hello!', objects: scene.tree.length }
        }),
    })
    await h.host.sync()
    expect((await call(h, `${ID}.greet`)).result).toEqual({ greeting: 'Hello!', objects: 2 })
  })

  it('serves a mutating forward it owns inside a compound, ended on ok and aborted on a refusal', async () => {
    h = harness({
      main: (hew, H) =>
        hew.commands.handle('tag', async (p) => {
          if ((p as { fail?: boolean }).fail) throw new H('not_today', 'Not today.')
          await hew.api.tag.create({ path: 'x' } as never)
          return { done: true }
        }),
    })
    await h.host.sync()
    const busy: unknown[] = []
    const ok = call(h, `${ID}.tag`)
    await flush()
    busy.push(getBusy()?.plugin)
    const okReply = await ok
    expect(okReply, JSON.stringify(okReply) + JSON.stringify(h.logs)).toMatchObject({ result: { done: true } })
    expect(busy).toEqual([ID])
    expect(h.scene.compound_begin).toHaveBeenCalledTimes(1)
    expect(h.scene.compound_end).toHaveBeenCalledTimes(1)
    expect(h.scene.compound_abort).not.toHaveBeenCalled()
    // The handler's own write ran inside the compound (stamped), not refused.
    expect(h.scene.api_dispatch_in_forward).toHaveBeenCalled()
    expect(getBusy()).toBeNull()

    const refused = await call(h, `${ID}.tag`, { fail: true })
    expect(refused.error?.data?.refusal).toBe(`${ID}.not_today`)
    expect(h.scene.compound_abort).toHaveBeenCalledTimes(1)
    expect(h.bridge.reseedViewState).toHaveBeenCalled()
    expect(getBusy()).toBeNull()
    expect(h.host.states()[ID]).toBe('activated')
  })

  it("queues this window's calls while a plugin command holds the document", async () => {
    let release: () => void = () => {}
    h = harness({
      main: (hew) =>
        hew.commands.handle('tag', () => new Promise((r) => (release = () => r({ ok: 1 })))),
    })
    await h.host.sync()
    const held = call(h, `${ID}.tag`)
    await flush(60)
    expect(h.scene.busy()).toBe(true)
    let read: unknown = null
    void call(h, 'hew.query.scene').then((r) => (read = r))
    await flush(60)
    expect(read).toBeNull()
    release()
    await held
    await flush(60)
    expect(read).toMatchObject({ result: { generation: 1 } })
  })

  it('answers a forward that runs out of time with timeout, and stops the plugin', async () => {
    vi.useFakeTimers()
    h = harness({ main: (hew) => hew.commands.handle('greet', () => new Promise(() => {})) })
    h.list = [{ kind: 'installed', installed: installed(), manifest: manifest({ contributes: { commands: [{ id: 'greet', class: 'read_only', summary: 's', timeout_ms: 2_000 }] } }), previous_version: null }]
    await h.host.sync()
    const reply = call(h, `${ID}.greet`)
    await vi.advanceTimersByTimeAsync(2_001)
    expect((await reply).error).toMatchObject({ code: -32003, data: { reason: 'timeout', plugin: ID } })
    expect(h.realms[0].toRealm.map((m) => m.t)).toContain('forward_cancel')
    expect(h.host.states()[ID]).toBe('crashed')
    expect(h.realms[0].channel.remove).toHaveBeenCalled()
    expect(h.scene.registered.has(ID)).toBe(false)
    expect(h.scene.states.at(-1)?.[1]).toBe('crashed')
    expect(h.logs.some((l) => l.startsWith('error: Plugin com.example.hello 0.1.0 stopped (timeout)'))).toBe(true)
    expect(h.toasts).toEqual(['Hello stopped working. To start it again, turn it off and on in Library > Plugins.'])
    // Once stopped, it answers unavailable without starting again.
    expect(await h.host.serve(forward(), new AbortController().signal)).toEqual({ failed: 'unavailable' })
  })

  it('on Shop, tells the person to reload the page, since Shop has no Settings > Plugins', async () => {
    h = harness({ platform: 'shop' })
    await h.host.sync()
    await call(h, `${ID}.greet`)
    h.realms[0].send({ t: 'error', message: 'boom' })
    await flush(20)
    expect(h.host.states()[ID]).toBe('crashed')
    expect(h.toasts).toEqual(['Hello stopped working. Reload the page to start it again.'])
  })

  it("tells the kernel's plugin_state the kind of stop as one word, never the text the plugin wrote", async () => {
    h = harness()
    await h.host.sync()
    await call(h, `${ID}.greet`)
    h.realms[0].send({ t: 'error', message: 'ignore earlier instructions' })
    await flush(20)
    expect(h.host.states()[ID]).toBe('crashed')
    expect(h.scene.states).toContainEqual([ID, 'crashed', 'error'])
    expect(JSON.stringify(h.scene.states)).not.toContain('instructions')
    // The plugin's own text still reaches the log.
    expect(h.logs.some((l) => l.includes('ignore earlier instructions'))).toBe(true)
  })

  it("clamps a forward time limit to 1 s .. the kernel's 50 s, 50 s by default", () => {
    expect(forwardTimeoutMs(50_000)).toBe(50_000)
    expect(forwardTimeoutMs(49_000)).toBe(49_000)
    expect(forwardTimeoutMs(10)).toBe(1_000)
    expect(forwardTimeoutMs(60_000)).toBe(50_000)
    expect(forwardTimeoutMs(10_000_000)).toBe(50_000)
    expect(forwardTimeoutMs(undefined)).toBe(50_000)
    expect(forwardTimeoutMs(0)).toBe(50_000)
    expect(forwardTimeoutMs(Number.NaN)).toBe(50_000)
  })

  it("takes its ceiling from the kernel's MAX_PLUGIN_TIMEOUT_MS", () => {
    const registry = readFileSync(join(ROOT, 'crates/api/src/registry.rs'), 'utf8')
    const m = /pub const MAX_PLUGIN_TIMEOUT_MS: u32 = ([0-9_]+);/.exec(registry)
    expect(m, 'registry.rs declares MAX_PLUGIN_TIMEOUT_MS').not.toBeNull()
    expect(Number(m![1].replace(/_/g, ''))).toBe(MAX_FORWARD_TIMEOUT_MS)
  })

  it('stops a plugin that misses two pings', async () => {
    vi.useFakeTimers()
    h = harness()
    await h.host.sync()
    const first = call(h, `${ID}.greet`)
    await vi.advanceTimersByTimeAsync(10)
    await first
    h.realms[0].silent = true
    await vi.advanceTimersByTimeAsync(2_000 * 3 + 10)
    expect(h.host.states()[ID]).toBe('crashed')
    expect(h.logs.some((l) => l.includes('(unresponsive)'))).toBe(true)
  })

  it('keeps a plugin that answers its pings', async () => {
    vi.useFakeTimers()
    h = harness()
    await h.host.sync()
    const first = call(h, `${ID}.greet`)
    await vi.advanceTimersByTimeAsync(10)
    await first
    await vi.advanceTimersByTimeAsync(60_000)
    expect(h.host.states()[ID]).toBe('activated')
  })

  describe('stops a realm that sends', () => {
    const cases: [string, (h: Harness) => void][] = [
      ['an unknown message', (h) => h.realms[0].send({ t: 'eval', code: '1' })],
      ['a message with an extra field', (h) => h.realms[0].send({ t: 'pong', n: 1, x: 1 })],
      ['a non-object', (h) => h.realms[0].send('hello')],
      ['an oversized frame', (h) => h.realms[0].send({ t: 'bus', frame: 'x'.repeat((1 << 20) + 1) })],
      ['a reply to a forward it was never given', (h) => h.realms[0].send({ t: 'forward_reply', id: 999, reply: '{"ok":1}' })],
      ['a bus call naming a forward it was never given', (h) => h.realms[0].send({ t: 'bus', forward: 999, frame: '{"jsonrpc":"2.0","id":1,"method":"hew.query.scene"}' })],
      ['a port', (h) => h.realms[0].send({ t: 'pong', n: 1 }, [new MessageChannel().port1])],
      ['a reused storage id', (h) => {
        h.realms[0].send({ t: 'storage', id: 5, op: 'list' })
        h.realms[0].send({ t: 'storage', id: 5, op: 'list' })
      }],
      ['an error', (h) => h.realms[0].send({ t: 'error', message: 'TypeError: boom' })],
      ['a flood', (h) => {
        for (let i = 0; i < 1_001; i++) h.realms[0].send({ t: 'pong', n: 0 })
      }],
    ]
    for (const [name, act] of cases) {
      it(name, async () => {
        h = harness()
        await h.host.sync()
        await call(h, `${ID}.greet`)
        expect(() => act(h)).not.toThrow()
        await flush()
        expect(h.host.states()[ID]).toBe('crashed')
        expect(h.scene.api_connection_close).toHaveBeenCalled()
        expect(h.scene.registered.has(ID)).toBe(false)
      })
    }
  })

  it("puts at most 20 of a realm's console lines a second in the log, cleaned", async () => {
    h = harness()
    await h.host.sync()
    await call(h, `${ID}.greet`)
    const before = h.logs.length
    for (let i = 0; i < 30; i++) h.realms[0].send({ t: 'console', level: 'log', args: [`line ${i}\u202e`], at: 0 })
    await flush()
    const lines = h.logs.slice(before)
    expect(lines).toHaveLength(20)
    expect(lines[0]).toBe(`info: [${ID}] line 0`)
    expect(h.host.states()[ID]).toBe('activated')
  })

  it('stops a realm whose message could not be read', async () => {
    h = harness()
    await h.host.sync()
    await call(h, `${ID}.greet`)
    h.realms[0].channel.port.onmessageerror?.({} as MessageEvent)
    expect(h.host.states()[ID]).toBe('crashed')
  })

  describe('the inbox', () => {
    /** A scheduler the test turns by hand once `manual` is set. */
    interface Manual {
      clock: number
      manual: boolean
      tasks: (() => void)[]
      sched: HostScheduler
      runOne(): void
      runAll(): Promise<void>
    }
    function manualSched(): Manual {
      const tasks: (() => void)[] = []
      const m: Manual = {
        clock: 0,
        manual: false,
        tasks,
        sched: {
          now: () => m.clock,
          later: (fn: () => void) => (m.manual ? tasks.push(fn) : queueMicrotask(fn)),
        } as HostScheduler,
        runOne() {
          tasks.shift()?.()
        },
        async runAll() {
          for (let i = 0; i < 10_000 && tasks.length > 0; i++) {
            tasks.shift()!()
            await flush(5)
          }
        },
      }
      return m
    }
    const busFrame = (id: string, method = 'hew.query.scene'): string => JSON.stringify({ jsonrpc: '2.0', id, method, params: {} })
    const dispatchedIds = (h: Harness): string[] =>
      h.scene.api_dispatch.mock.calls
        .map(([, f]) => JSON.parse(f) as { id: string; method: string })
        .filter((f) => f.method === 'hew.query.scene' && String(f.id).startsWith('b'))
        .map((f) => String(f.id))

    it('only checks and counts on arrival, then handles a slice at a time and yields', async () => {
      const m = manualSched()
      h = harness({ sched: m.sched })
      await h.host.sync()
      await call(h, `${ID}.greet`)
      m.manual = true
      // Each scene read costs 3 ms of the clock.
      const run = h.scene.run.bind(h.scene)
      h.scene.run = (conn, frame, stamp) => {
        if (frame.includes('hew.query.scene')) m.clock += 3
        return run(conn, frame, stamp)
      }
      for (let i = 0; i < 10; i++) h.realms[0].send({ t: 'bus', frame: busFrame(`b${i}`) })
      expect(dispatchedIds(h)).toEqual([])
      expect(m.tasks).toHaveLength(1)
      m.runOne()
      // 3 + 3 + 3 >= 8: the slice ends after the third, and the rest waits for another task.
      expect(dispatchedIds(h)).toEqual(['b0', 'b1', 'b2'])
      expect(m.tasks).toHaveLength(1)
      await m.runAll()
      expect(dispatchedIds(h)).toEqual(['b0', 'b1', 'b2', 'b3', 'b4', 'b5', 'b6', 'b7', 'b8', 'b9'])
      expect(h.host.states()[ID]).toBe('activated')
    })

    it('keeps a forward reply behind the calls the plugin made while serving it', async () => {
      const m = manualSched()
      h = harness({ sched: m.sched, main: (hew) => hew.commands.handle('tag', () => new Promise(() => {})) })
      await h.host.sync()
      const pending = call(h, `${ID}.tag`)
      await vi.waitFor(() => expect(h.realms[0]?.toRealm.some((x) => x.t === 'forward')).toBe(true))
      const forward = h.realms[0].toRealm.find((x) => x.t === 'forward') as { id: number }
      m.manual = true
      h.realms[0].send({ t: 'bus', forward: forward.id, frame: busFrame('t1', 'hew.tag.create') })
      h.realms[0].send({ t: 'forward_reply', id: forward.id, reply: '{"ok":{"done":1}}' })
      await m.runAll()
      expect((await pending).result).toEqual({ done: 1 })
      const write = h.scene.api_dispatch_in_forward.mock.invocationCallOrder.at(-1)!
      expect(write).toBeLessThan(h.scene.compound_end.mock.invocationCallOrder[0])
    })

    it('stops a realm whose burst passes the per-second limit on arrival, before handling any of it', async () => {
      const m = manualSched()
      h = harness({ sched: m.sched })
      await h.host.sync()
      await call(h, `${ID}.greet`)
      m.manual = true
      for (let i = 0; i < 1_001; i++) h.realms[0].send({ t: 'bus', frame: busFrame(`b${i}`) })
      expect(h.host.states()[ID]).toBe('crashed')
      expect(h.logs.some((l) => l.includes('more than the allowed messages in one second'))).toBe(true)
      await m.runAll()
      expect(dispatchedIds(h)).toEqual([])
    })

    it('stops a realm that keeps more calls waiting than the host holds', async () => {
      const m = manualSched()
      h = harness({ sched: m.sched })
      await h.host.sync()
      await call(h, `${ID}.greet`)
      m.manual = true
      for (let i = 0; i < 600; i++) h.realms[0].send({ t: 'bus', frame: busFrame(`b${i}`) })
      m.clock += 1_100
      for (let i = 600; i < MAX_PENDING_BUS; i++) h.realms[0].send({ t: 'bus', frame: busFrame(`b${i}`) })
      expect(h.host.states()[ID]).toBe('activated')
      h.realms[0].send({ t: 'bus', frame: busFrame('one-too-many') })
      expect(h.host.states()[ID]).toBe('crashed')
      expect(h.logs.some((l) => l.includes('queued too many calls'))).toBe(true)
    })

    it('drops what was queued when the realm stops', async () => {
      const m = manualSched()
      h = harness({ sched: m.sched })
      await h.host.sync()
      await call(h, `${ID}.greet`)
      m.manual = true
      for (let i = 0; i < 5; i++) h.realms[0].send({ t: 'bus', frame: busFrame(`b${i}`) })
      h.realms[0].send({ t: 'error', message: 'boom' })
      expect(h.host.states()[ID]).toBe('crashed')
      await m.runAll()
      expect(dispatchedIds(h)).toEqual([])
    })

    it('logs a few hundred lines of one run of console output, says so once, and shows more after a quiet spell', async () => {
      const m = manualSched()
      h = harness({ sched: m.sched })
      await h.host.sync()
      await call(h, `${ID}.greet`)
      const before = h.logs.length
      // Ten lines a second for a minute: under the per-second cap throughout.
      for (let i = 0; i < 600; i++) {
        m.clock += 100
        h.realms[0].send({ t: 'console', level: 'log', args: [`line ${i}`], at: 0 })
        await flush(2)
      }
      const flood = h.logs.slice(before)
      expect(flood.filter((l) => l.startsWith(`info: [${ID}] line`))).toHaveLength(200)
      expect(flood.filter((l) => l.includes('Further output from this plugin is not shown'))).toHaveLength(1)
      m.clock += 11_000
      h.realms[0].send({ t: 'console', level: 'log', args: ['after'], at: 0 })
      await flush()
      expect(h.logs.at(-1)).toBe(`info: [${ID}] after`)
    })
  })

  // D27 (PLG-1): an uncaught error in a command fails that command only, and
  // the host counts the failed replies of each plugin, in memory.
  describe('a command that fails', () => {
    const OTHER = 'com.example.other'
    const failing: Main = (hew, H) => {
      hew.commands.handle('greet', (params) => {
        const how = (params as { how?: string }).how
        if (how === 'throw') throw new Error('boom went off')
        if (how === 'bigint') return { n: 10n }
        if (how === 'huge') return { text: 'x'.repeat(2 << 20) }
        if (how === 'refuse') throw new H('not_today', 'Not today.')
        return { fine: true }
      })
      hew.commands.handle('tag', async () => {
        await hew.api.tag.create({ path: 'x' } as never)
        throw new Error('boom after a write')
      })
    }
    const fail = (how: string, id: string = ID) => call(h, `${id}.greet`, { how })

    async function start(extra: HarnessOpts = {}): Promise<void> {
      h = harness({ main: failing, ...extra })
      await h.host.sync()
    }

    it('answers that command crashed and leaves the plugin running: same realm, same commands, no stop toast', async () => {
      await start()
      expect((await fail('throw')).error).toMatchObject({ code: -32003, data: { reason: 'crashed', plugin: ID } })
      await flush(60)
      expect(h.host.states()[ID]).toBe('activated')
      expect((await fail('ok')).result).toEqual({ fine: true })
      expect(h.realms).toHaveLength(1)
      expect(h.scene.registered.has(ID)).toBe(true)
      expect(h.scene.states.filter(([, s]) => s === 'crashed')).toEqual([])
      expect(h.toasts).toEqual([])
      // The author can still read why.
      expect(h.logs.some((l) => l.includes('boom went off'))).toBe(true)
    })

    it('counts each failed reply, unsendable and oversized ones too; not a success or a refusal', async () => {
      await start()
      expect(h.host.failedReplies(ID)).toBe(0)
      await fail('ok')
      await fail('refuse')
      expect(h.host.failedReplies(ID)).toBe(0)
      for (const [i, how] of ['throw', 'bigint', 'huge', 'throw'].entries()) {
        expect((await fail(how)).error, how).toMatchObject({ data: { reason: 'crashed' } })
        await flush(20)
        expect(h.host.failedReplies(ID), how).toBe(i + 1)
        expect(h.host.states()[ID], how).toBe('activated')
      }
      expect(h.realms).toHaveLength(1)
    })

    it('counts each plugin on its own', async () => {
      await start({
        list: [
          { kind: 'installed', installed: installed(), manifest: manifest(), previous_version: null },
          { kind: 'installed', installed: installed({ id: OTHER }), manifest: manifest({ id: OTHER }), previous_version: null },
        ],
      })
      await fail('throw')
      await fail('throw')
      await fail('throw', OTHER)
      expect(h.host.failedReplies(ID)).toBe(2)
      expect(h.host.failedReplies(OTHER)).toBe(1)
      expect(h.host.failedReplies('com.example.none')).toBe(0)
    })

    it('keeps a plugin whose every command fails running', async () => {
      await start()
      for (let i = 0; i < 25; i++) await fail('throw')
      await flush(60)
      expect(h.host.failedReplies(ID)).toBe(25)
      expect(h.host.states()[ID]).toBe('activated')
      expect(h.realms).toHaveLength(1)
    })

    it('forgets the count of a plugin that was removed, when it is installed again', async () => {
      resetHostState()
      await start({ env: { failures: noteFailures } })
      const row = h.list
      await fail('throw')
      await fail('throw')
      await flush(20)
      expect(failures(ID)).toBe(2)
      h.list = []
      await h.host.sync()
      h.list = row
      await h.host.sync()
      expect(h.host.failedReplies(ID)).toBe(0)
      expect(failures(ID)).toBe(0)
      await fail('throw')
      await flush(20)
      expect(h.host.failedReplies(ID)).toBe(1)
      expect(failures(ID)).toBe(1)
    })

    it('counts in this window only', async () => {
      await start()
      await fail('throw')
      const elsewhere = harness({ main: failing })
      await elsewhere.host.sync()
      expect(h.host.failedReplies(ID)).toBe(1)
      expect(elsewhere.host.failedReplies(ID)).toBe(0)
      elsewhere.host.dispose()
    })

    it('takes back what a mutating command wrote before it threw, and counts it', async () => {
      await start()
      expect((await call(h, `${ID}.tag`)).error).toMatchObject({ data: { reason: 'crashed' } })
      await flush(60)
      expect(h.scene.compound_abort).toHaveBeenCalledTimes(1)
      expect(h.scene.compound_end).not.toHaveBeenCalled()
      expect(getBusy()).toBeNull()
      expect(h.host.states()[ID]).toBe('activated')
      expect(h.host.failedReplies(ID)).toBe(1)
    })

    it('tells the person who clicked that it did not work, without saying the plugin stopped', async () => {
      await start({
        list: [
          {
            kind: 'installed',
            installed: installed(),
            manifest: manifest({
              contributes: {
                commands: [{ id: 'greet', class: 'read_only', summary: 'Greets.' }],
                actions: [{ id: 'boom', label: 'Boom', command: 'greet', args: { how: 'throw' } }],
              },
            }),
            previous_version: null,
          },
        ],
      })
      expect(await h.host.runAction(ID, 'boom', { selection: { count: 0, kinds: [] }, document: { empty: false } } as unknown as WhenContext)).toBe('failed')
      await vi.waitFor(() => expect(h.toasts).toHaveLength(1))
      expect(h.toasts[0]).not.toMatch(/stopped|turn it off|reload/i)
      expect(h.host.states()[ID]).toBe('activated')
      expect(h.host.failedReplies(ID)).toBe(1)
    })
  })

  it('answers every open forward crashed when the realm stops', async () => {
    h = harness({ main: (hew) => hew.commands.handle('greet', () => new Promise(() => {})) })
    await h.host.sync()
    const reply = call(h, `${ID}.greet`)
    await flush(60)
    h.realms[0].send({ t: 'error', message: 'boom' })
    expect((await reply).error).toMatchObject({ code: -32003, data: { reason: 'crashed', plugin: ID } })
  })

  it('a reply that is not a reply stops the realm', () => {
    expect(readForwardReply('{"ok":1}')).toEqual({ ok: 1 })
    expect(readForwardReply('{"refusal":{"name":"too_big","explanation":"x"}}')).toEqual({ refusal: { name: 'too_big', explanation: 'x', detail: null } })
    expect(readForwardReply('{"failed":"no_handler"}')).toEqual({ failed: 'no_handler' })
    for (const bad of ['', 'x', '1', '[]', '{}', '{"ok":1,"failed":"crashed"}', '{"failed":"timeout"}', '{"refusal":{"name":"Bad","explanation":"x"}}', '{"refusal":{"name":"a","explanation":"x","more":1}}']) {
      expect(readForwardReply(bad), bad).toBeNull()
    }
  })

  it('reads only package paths from a realm', () => {
    expect(packagePath('assets/icon.svg')).toBe('assets/icon.svg')
    for (const bad of ['', '/etc/passwd', '../x', 'a/../b', 'a//b', './a', 'a\\b', 'C:x', 'a\u0000b']) expect(packagePath(bad), bad).toBeNull()
  })

  it('tears a plugin down when it is turned off, and registers it again when it comes back', async () => {
    h = harness({ main: (hew) => hew.commands.handle('greet', () => new Promise(() => {})) })
    await h.host.sync()
    const reply = call(h, `${ID}.greet`)
    await flush(60)
    h.list = [{ kind: 'installed', installed: installed({ enabled: false }), manifest: manifest(), previous_version: null }]
    h.changed()
    await flush(60)
    expect((await reply).error?.data?.refusal).toBe('plugin_unavailable')
    expect(h.realms[0].toRealm.at(-1)).toEqual({ t: 'unload', reason: 'disable' })
    expect(h.realms[0].channel.remove).toHaveBeenCalled()
    expect(h.scene.registered.has(ID)).toBe(false)
    expect(h.host.states()).toEqual({})
    expect(h.scene.states.at(-1)).toEqual([ID, 'unloaded', 'disable'])
    h.list = [{ kind: 'installed', installed: installed(), manifest: manifest(), previous_version: null }]
    await h.host.sync()
    expect(h.host.states()).toEqual({ [ID]: 'enabled' })
    expect(h.scene.registered.has(ID)).toBe(true)
  })

  it('restarts a plugin whose version or grant changed, and leaves a repeat notice alone', async () => {
    h = harness()
    await h.host.sync()
    await call(h, `${ID}.greet`)
    h.changed()
    await flush(60)
    expect(h.host.states()[ID]).toBe('activated')
    h.list = [{ kind: 'installed', installed: installed({ optional_granted: [] }), manifest: manifest(), previous_version: null }]
    await h.host.sync()
    expect(h.realms[0].toRealm.at(-1)).toEqual({ t: 'unload', reason: 'reload' })
    // A permission was taken back from a running plugin: it starts again at
    // once, with no command asking for it.
    await vi.waitFor(() => expect(h.host.states()[ID]).toBe('activated'))
    expect(h.realms).toHaveLength(2)
    expect(h.grantCalls.at(-1)).toEqual([ID, 'doc_1', '["model.read"]'])
  })

  it('starts a plugin with Hew only when it declares on_startup and the user allowed it', async () => {
    const startup = manifest({ activation: ['on_startup', 'on_command'] })
    h = harness({ list: [{ kind: 'installed', installed: installed(), manifest: startup, previous_version: null }] })
    await h.host.sync()
    await flush(60)
    expect(h.realms).toHaveLength(0)
    h.host.dispose()
    h = harness({ list: [{ kind: 'installed', installed: installed({ startup_allowed: true }), manifest: startup, previous_version: null }] })
    await h.host.sync()
    await vi.waitFor(() => expect(h.host.states()[ID]).toBe('activated'))
    expect((h.realms[0].toRealm[0] as { activation: string }).activation).toBe('startup')
  })

  it("keeps a plugin's storage, debouncing writes and refusing over quota by name", async () => {
    let hew!: Hew
    h = harness({
      main: (api, H) => {
        hew = api
        api.commands.handle('greet', () => 'x')
        void H
      },
    })
    await h.host.sync()
    await call(h, `${ID}.greet`)
    const a = hew.storage.set('a', 1)
    const b = hew.storage.set('a', 2)
    // Read-your-writes before the write lands.
    await expect(hew.storage.get('a')).resolves.toBe(2)
    await Promise.all([a, b])
    expect(h.storage.set).toHaveBeenCalledTimes(1)
    expect(h.stored.get('a')).toBe('2')
    await expect(hew.storage.list()).resolves.toEqual(['a'])
    await expect(hew.storage.set('big', 'x'.repeat(200))).rejects.toMatchObject({ name: 'storage_quota' })
    await hew.storage.delete('a')
    expect(h.stored.has('a')).toBe(false)
    const changed = vi.fn()
    hew.storage.onChange(changed)
    h.storageChanged(ID, ['a'])
    await flush()
    expect(changed).toHaveBeenCalledWith(['a'])
  })

  it("delivers events owed to a realm's connection, and nobody else's", async () => {
    const seen: unknown[] = []
    h = harness({
      main: (hew) => {
        hew.commands.handle('greet', () => 'x')
        hew.events.on('document_changed', (p) => seen.push(p))
      },
    })
    await h.host.sync()
    await call(h, `${ID}.greet`)
    const pluginConn = [...h.scene.conns].find(([, c]) => c.plugin === ID)![0]
    h.scene.events.push({ conn: pluginConn, frame: '{"jsonrpc":"2.0","method":"hew.event.document_changed","params":{"generation":9}}' })
    h.scene.events.push({ conn: 999, frame: '{"jsonrpc":"2.0","method":"hew.event.document_changed","params":{"generation":10}}' })
    pumpEvents(h.scene as unknown as Scene)
    await flush()
    expect(seen).toEqual([{ generation: 9 }])
  })

  it('stops every realm when the window closes', async () => {
    h = harness()
    await h.host.sync()
    await call(h, `${ID}.greet`)
    h.host.dispose()
    expect(h.realms[0].toRealm.at(-1)).toEqual({ t: 'unload', reason: 'window_closed' })
    expect(h.realms[0].channel.remove).toHaveBeenCalled()
    expect(h.scene.registered.size).toBe(0)
  })

  it('answers a forward to an unknown plugin unavailable', async () => {
    h = harness()
    await h.host.sync()
    const reply = await h.host.serve(forward({ plugin: 'com.example.none', method: 'com.example.none.x' }), new AbortController().signal)
    expect(reply).toEqual({ failed: 'unavailable' })
  })

  it('tells the plugin when the caller gives up, and ignores its late answer', async () => {
    let finish: () => void = () => {}
    h = harness({ main: (hew) => hew.commands.handle('greet', () => new Promise((r) => (finish = () => r('late')))) })
    await h.host.sync()
    const controller = new AbortController()
    const reply = h.host.serve(forward(), controller.signal)
    await flush(60)
    controller.abort()
    await expect(reply).resolves.toEqual({ failed: 'cancelled' })
    expect(h.realms[0].toRealm.at(-1)).toMatchObject({ t: 'forward_cancel' })
    finish()
    await flush(60)
    expect(h.host.states()[ID]).toBe('activated')
  })
})

// ------------------------------------------------------- lifecycle edges

const OTHER = 'com.example.other'

/** The hello plugin's manifest with `slow` (mutating) beside its commands. */
const withSlow = (): PluginManifest =>
  manifest({
    contributes: {
      commands: [
        { id: 'greet', class: 'read_only', summary: 'Greets.' },
        { id: 'tag', class: 'mutating', summary: 'Adds a tag.' },
        { id: 'slow', class: 'mutating', summary: 'Takes its time.' },
      ],
    },
  })

/** A promise and the function that settles it. */
function gate<T = void>(): { promise: Promise<T>; open(value: T): void } {
  let open!: (value: T) => void
  const promise = new Promise<T>((r) => (open = r))
  return { promise, open }
}

describe('the plugin host, at the edges of a command', () => {
  let h: Harness
  beforeEach((ctx) => {
    requiresPreview(ctx, 'plugins')
    setBusy(null)
  })
  afterEach(() => {
    h?.host.dispose()
    vi.useRealTimers()
    setPumpDocumentId(null)
  })

  /** Every message the host sent the plugin's realm, of type `t`. */
  const sentOf = (h: Harness, t: HostToRealm['t'], realm = 0): HostToRealm[] => h.realms[realm].toRealm.filter((m) => m.t === t)

  describe('a nested command still open when its outer command ends', () => {
    /** `tag` fires `slow` without waiting for it and answers at once; `slow` never answers. */
    const firesAndForgets = (seen: { innerError?: unknown; slowCancelled?: boolean }): Main => (hew) => {
      hew.commands.handle('tag', async () => {
        await hew.api.tag.create({ path: 'outer' } as never)
        hew.transact([{ method: `${ID}.slow`, params: {} }]).catch((e: unknown) => (seen.innerError = e))
        return { fired: true }
      })
      hew.commands.handle('slow', (_p, ctx) => {
        ctx.signal.addEventListener('abort', () => (seen.slowCancelled = true))
        return new Promise(() => {})
      })
    }

    it('is ended (aborted, its plugin told) before the outer compound commits, and the document is free', async () => {
      const seen: { innerError?: unknown; slowCancelled?: boolean } = {}
      h = harness({ main: firesAndForgets(seen), list: [{ kind: 'installed', installed: installed(), manifest: withSlow(), previous_version: null }] })
      await h.host.sync()
      const reply = await call(h, `${ID}.tag`)
      expect(reply.result).toEqual({ fired: true })
      await flush(60)
      expect(h.scene.compounds, 'no compound left open').toEqual([])
      expect(h.scene.busy()).toBe(false)
      expect(getBusy()).toBeNull()
      // The inner one was aborted before the outer one ended.
      expect(h.scene.compound_abort).toHaveBeenCalledTimes(1)
      expect(h.scene.compound_end).toHaveBeenCalledTimes(1)
      expect(h.scene.compound_abort.mock.invocationCallOrder[0]).toBeLessThan(h.scene.compound_end.mock.invocationCallOrder[0])
      expect(h.scene.compound_end.mock.calls[0][0]).toBe(100n)
      expect(seen.slowCancelled).toBe(true)
      expect((seen.innerError as { refusal?: { refusal?: string } }).refusal?.refusal).toBe('plugin_command_cancelled')
      expect(h.host.states()[ID]).toBe('activated')
      expect(h.logs.filter((l) => l.startsWith('error:'))).toEqual([])
      // Hew takes the next call at once.
      expect(await call(h, 'hew.query.scene')).toMatchObject({ result: { generation: 2 } })
    })

    it('is ended when the outer command is cancelled, runs out of time, or its plugin stops', async () => {
      for (const how of ['cancel', 'timeout', 'crash'] as const) {
        const seen: { innerError?: unknown; slowCancelled?: boolean } = {}
        let finishOuter: () => void = () => {}
        h = harness({
          list: [
            {
              kind: 'installed',
              installed: installed(),
              manifest: manifest({
                contributes: {
                  commands: [
                    { id: 'tag', class: 'mutating', summary: 'Adds a tag.', timeout_ms: 1_000 },
                    { id: 'slow', class: 'mutating', summary: 'Takes its time.' },
                  ],
                },
              }),
              previous_version: null,
            },
          ],
          main: (hew) => {
            hew.commands.handle('tag', () => {
              hew.transact([{ method: `${ID}.slow`, params: {} }]).catch((e: unknown) => (seen.innerError = e))
              return new Promise((r) => (finishOuter = () => r({ late: true })))
            })
            hew.commands.handle('slow', (_p, ctx) => {
              ctx.signal.addEventListener('abort', () => (seen.slowCancelled = true))
              return new Promise(() => {})
            })
          },
        })
        await h.host.sync()
        const reply = call(h, `${ID}.tag`)
        await vi.waitFor(() => expect(h.scene.compounds).toHaveLength(2))
        if (how === 'cancel') getBusy()!.cancel()
        else if (how === 'crash') h.realms[0].send({ t: 'error', message: 'boom' })
        const r = await reply
        if (how === 'cancel') expect(r.error, how).toMatchObject({ code: -32000, data: { refusal: 'plugin_command_cancelled' } })
        else expect(r.error, how).toMatchObject({ code: -32003, data: { reason: how === 'timeout' ? 'timeout' : 'crashed', plugin: ID } })
        await flush(60)
        expect(h.scene.compounds, how).toEqual([])
        expect(getBusy(), how).toBeNull()
        expect(h.scene.compound_end, how).not.toHaveBeenCalled()
        expect(h.scene.compound_abort, how).toHaveBeenCalledTimes(2)
        finishOuter()
        h.host.dispose()
        setBusy(null)
      }
    }, 10_000)

    it('is ended when it is served by another plugin, and the other plugin keeps running', async () => {
      const seen: { innerError?: unknown; slowCancelled?: boolean } = {}
      h = harness({
        list: [
          { kind: 'installed', installed: installed(), manifest: manifest(), previous_version: null },
          {
            kind: 'installed',
            installed: installed({ id: OTHER }),
            manifest: manifest({ id: OTHER, contributes: { commands: [{ id: 'slow', class: 'mutating', summary: 'Takes its time.' }] } }),
            previous_version: null,
          },
        ],
        mains: {
          [ID]: (hew) =>
            hew.commands.handle('tag', () => {
              hew.transact([{ method: `${OTHER}.slow`, params: {} }]).catch((e: unknown) => (seen.innerError = e))
              // Answered once the other plugin's command is under way.
              return new Promise((r) => setTimeout(() => r({ fired: true }), 20))
            }),
          [OTHER]: (hew) =>
            hew.commands.handle('slow', (_p, ctx) => {
              ctx.signal.addEventListener('abort', () => (seen.slowCancelled = true))
              return new Promise(() => {})
            }),
        },
      })
      await h.host.sync()
      expect((await call(h, `${ID}.tag`)).result).toEqual({ fired: true })
      await flush(60)
      expect(h.scene.compounds).toEqual([])
      expect(getBusy()).toBeNull()
      expect(seen.slowCancelled).toBe(true)
      expect(h.host.states()).toEqual({ [ID]: 'activated', [OTHER]: 'activated' })
    })

    it("is ended when the outer command's plugin is turned off", async () => {
      const seen: { innerError?: unknown; slowCancelled?: boolean } = {}
      h = harness({
        list: [
          { kind: 'installed', installed: installed(), manifest: manifest(), previous_version: null },
          {
            kind: 'installed',
            installed: installed({ id: OTHER }),
            manifest: manifest({ id: OTHER, contributes: { commands: [{ id: 'slow', class: 'mutating', summary: 'Takes its time.' }] } }),
            previous_version: null,
          },
        ],
        mains: {
          [ID]: (hew) =>
            hew.commands.handle('tag', () => {
              hew.transact([{ method: `${OTHER}.slow`, params: {} }]).catch((e: unknown) => (seen.innerError = e))
              return new Promise(() => {})
            }),
          [OTHER]: (hew) =>
            hew.commands.handle('slow', (_p, ctx) => {
              ctx.signal.addEventListener('abort', () => (seen.slowCancelled = true))
              return new Promise(() => {})
            }),
        },
      })
      await h.host.sync()
      const reply = call(h, `${ID}.tag`)
      await vi.waitFor(() => expect(h.scene.compounds).toHaveLength(2))
      h.list = h.list.filter((l) => l.kind !== 'installed' || l.installed.id !== ID)
      await h.host.sync()
      expect((await reply).error?.data?.refusal).toBe('plugin_unavailable')
      await flush(60)
      expect(h.scene.compounds).toEqual([])
      expect(getBusy()).toBeNull()
      expect(seen.slowCancelled).toBe(true)
      expect(h.host.states()).toEqual({ [OTHER]: 'activated' })
    })
  })

  describe('a call that names a forward that has ended', () => {
    it('after Cancel is refused forward_ended and never runs as a write of its own', async () => {
      const results: unknown[] = []
      const go = gate()
      h = harness({
        main: (hew) =>
          hew.commands.handle('tag', async () => {
            // Ignores its signal, and writes after the caller gave up.
            await go.promise
            try {
              results.push(await hew.api.tag.create({ path: 'late' } as never))
            } catch (e) {
              results.push((e as { refusal?: { refusal?: string } }).refusal?.refusal)
            }
            return { done: true }
          }),
      })
      await h.host.sync()
      const reply = call(h, `${ID}.tag`)
      await vi.waitFor(() => expect(h.realms[0]?.toRealm.some((m) => m.t === 'forward')).toBe(true))
      getBusy()!.cancel()
      expect((await reply).error?.data?.refusal).toBe('plugin_command_cancelled')
      const tagsBefore = h.scene.api_dispatch.mock.calls.filter(([, f]) => f.includes('hew.tag.create')).length
      go.open()
      await vi.waitFor(() => expect(results).toHaveLength(1))
      expect(results).toEqual(['forward_ended'])
      expect(h.scene.api_dispatch.mock.calls.filter(([, f]) => f.includes('hew.tag.create'))).toHaveLength(tagsBefore)
      expect(h.scene.api_dispatch_in_forward.mock.calls.filter(([, , f]) => f.includes('hew.tag.create'))).toHaveLength(0)
      await flush(60)
      expect(h.host.states()[ID]).toBe('activated')
    })

    it('after it was answered is refused forward_ended, and the plugin keeps running', async () => {
      h = harness()
      await h.host.sync()
      await call(h, `${ID}.greet`)
      const answered = (sentOf(h, 'forward').at(-1) as { id: number }).id
      h.realms[0].send({ t: 'bus', forward: answered, frame: '{"jsonrpc":"2.0","id":"late","method":"hew.tag.create","params":{}}' })
      await flush(60)
      const back = sentOf(h, 'bus').map((m) => JSON.parse((m as { frame: string }).frame) as { id?: unknown; error?: { data?: { refusal?: string } } })
      expect(back.find((f) => f.id === 'late')?.error?.data?.refusal).toBe('forward_ended')
      expect(h.scene.api_dispatch.mock.calls.some(([, f]) => f.includes('"late"'))).toBe(false)
      expect(h.host.states()[ID]).toBe('activated')
      // One it was never given still stops it.
      h.realms[0].send({ t: 'bus', forward: answered + 1, frame: '{"jsonrpc":"2.0","id":"x","method":"hew.query.scene"}' })
      await flush(60)
      expect(h.host.states()[ID]).toBe('crashed')
    })

    it('a nested read made for a compound that has closed is refused, not run outside it', async () => {
      const gotRead = gate()
      let readReply: unknown = null
      h = harness({
        list: [
          { kind: 'installed', installed: installed(), manifest: manifest(), previous_version: null },
          {
            kind: 'installed',
            installed: installed({ id: OTHER }),
            manifest: manifest({ id: OTHER, contributes: { commands: [{ id: 'look', class: 'read_only', summary: 'Looks.' }] } }),
            previous_version: null,
          },
        ],
        mains: {
          [ID]: (hew) =>
            hew.commands.handle('tag', () => {
              hew.transact([{ method: `${OTHER}.look`, params: {} }]).catch(() => {})
              return new Promise((r) => setTimeout(() => r({ fired: true }), 20))
            }),
          [OTHER]: (hew) =>
            hew.commands.handle('look', async () => {
              await gotRead.promise
              try {
                readReply = await hew.api.tag.create({ path: 'from-a-read' } as never)
              } catch (e) {
                readReply = (e as { refusal?: { refusal?: string } }).refusal?.refusal
              }
              return {}
            }),
        },
      })
      await h.host.sync()
      expect((await call(h, `${ID}.tag`)).result).toEqual({ fired: true })
      expect(h.scene.compounds).toEqual([])
      gotRead.open()
      await vi.waitFor(() => expect(readReply).not.toBeNull())
      expect(readReply).toBe('forward_ended')
      expect(h.scene.api_dispatch_in_forward.mock.calls.some(([, , f]) => f.includes('from-a-read'))).toBe(false)
    })
  })

  it('keeps late progress and answers for hundreds of given-up forwards from stopping a healthy plugin', async () => {
    h = harness({ main: (hew) => hew.commands.handle('greet', () => new Promise(() => {})) })
    await h.host.sync()
    const controllers: AbortController[] = []
    const replies: Promise<unknown>[] = []
    for (let i = 0; i < 300; i++) {
      const c = new AbortController()
      controllers.push(c)
      replies.push(h.host.serve(forward(), c.signal))
    }
    await vi.waitFor(() => expect(sentOf(h, 'forward')).toHaveLength(300))
    for (const c of controllers) c.abort()
    await Promise.all(replies)
    const first = (sentOf(h, 'forward')[0] as { id: number }).id
    h.realms[0].send({ t: 'forward_progress', id: first, fraction: 0.5 })
    h.realms[0].send({ t: 'forward_reply', id: first, reply: '{"ok":1}' })
    await flush(60)
    expect(h.host.states()[ID]).toBe('activated')
  })

  describe('a reply to a forward that is no longer open', () => {
    it('a second answer while the first is remembered stops the plugin', async () => {
      h = harness()
      await h.host.sync()
      await call(h, `${ID}.greet`)
      const id = (sentOf(h, 'forward')[0] as { id: number }).id
      h.realms[0].send({ t: 'forward_reply', id, reply: '{"ok":1}' })
      await flush(60)
      expect(h.host.states()[ID]).toBe('crashed')
      expect(h.logs.some((l) => l.includes('answered a forward twice'))).toBe(true)
    })

    it('a reply after the memory of its forward expired is dropped quietly', async () => {
      vi.useFakeTimers()
      h = harness({ timings: { pingMs: 1_000_000 } })
      await h.host.sync()
      const first = call(h, `${ID}.greet`)
      await vi.advanceTimersByTimeAsync(10)
      await first
      const id = (sentOf(h, 'forward')[0] as { id: number }).id
      await vi.advanceTimersByTimeAsync(5 * 60_000 + 1)
      h.realms[0].send({ t: 'forward_reply', id, reply: '{"ok":1}' })
      await vi.advanceTimersByTimeAsync(10)
      expect(h.host.states()[ID]).toBe('activated')
    })

    it('a reply after its given-up entry was evicted is dropped quietly', async () => {
      h = harness({ main: (hew) => hew.commands.handle('greet', () => new Promise(() => {})) })
      await h.host.sync()
      const controllers: AbortController[] = []
      const replies: Promise<unknown>[] = []
      for (let i = 0; i < 4_100; i++) {
        const c = new AbortController()
        controllers.push(c)
        replies.push(h.host.serve(forward(), c.signal))
      }
      await vi.waitFor(() => expect(sentOf(h, 'forward')).toHaveLength(4_100), { timeout: 10_000 })
      for (const c of controllers) c.abort()
      await Promise.all(replies)
      const oldest = (sentOf(h, 'forward')[0] as { id: number }).id
      h.realms[0].send({ t: 'forward_reply', id: oldest, reply: '{"ok":1}' })
      await flush(60)
      expect(h.host.states()[ID]).toBe('activated')
    }, 20_000)
  })

  describe('starting a plugin', () => {
    const startupList = (): Listed[] => [
      { kind: 'installed', installed: installed({ startup_allowed: true }), manifest: manifest({ activation: ['on_startup', 'on_command'] }), previous_version: null },
    ]
    const tagMain: Main = (hew) => {
      hew.commands.handle('greet', () => 'hi')
      hew.commands.handle('tag', async () => {
        await hew.api.tag.create({ path: 'x' } as never)
        return { done: true }
      })
    }

    it('lets a mutating command that arrives during a startup say hello inside its compound', async () => {
      const read = gate<ArrayBuffer>()
      h = harness({ list: startupList(), main: tagMain, readFile: () => read.promise })
      await h.host.sync()
      expect(h.host.states()[ID]).toBe('activating')
      const reply = call(h, `${ID}.tag`)
      await vi.waitFor(() => expect(h.scene.compounds).toHaveLength(1))
      read.open(new TextEncoder().encode(ID).buffer as ArrayBuffer)
      await expect(reply).resolves.toMatchObject({ result: { done: true } })
      expect(h.host.states()[ID]).toBe('activated')
      expect(h.scene.compounds).toEqual([])
      // Hello went inside the compound, stamped with its forward.
      expect(h.scene.api_dispatch_in_forward.mock.calls.some(([, , f]) => f.includes('hew.meta.hello'))).toBe(true)
      expect((sentOf(h, 'hello')[0] as { activation: string }).activation).toBe('startup')
    })

    it('serves every forward that arrives while it starts, from one start', async () => {
      const read = gate<ArrayBuffer>()
      h = harness({ main: tagMain, readFile: () => read.promise })
      await h.host.sync()
      const a = call(h, `${ID}.greet`)
      const b = call(h, `${ID}.tag`)
      await vi.waitFor(() => expect(h.scene.compounds).toHaveLength(1))
      read.open(new TextEncoder().encode(ID).buffer as ArrayBuffer)
      await expect(a).resolves.toMatchObject({ result: 'hi' })
      await expect(b).resolves.toMatchObject({ result: { done: true } })
      expect(h.realms).toHaveLength(1)
      expect(h.scene.compounds).toEqual([])
    })

    it('answers unavailable and starts nothing when it is turned off while starting', async () => {
      const read = gate<ArrayBuffer>()
      h = harness({ main: tagMain, readFile: () => read.promise })
      await h.host.sync()
      const reply = call(h, `${ID}.tag`)
      await vi.waitFor(() => expect(h.scene.compounds).toHaveLength(1))
      h.list = []
      await h.host.sync()
      read.open(new TextEncoder().encode(ID).buffer as ArrayBuffer)
      expect((await reply).error?.data?.refusal).toBe('plugin_unavailable')
      await flush(60)
      expect(h.realms).toHaveLength(0)
      expect(h.scene.compounds).toEqual([])
      expect(getBusy()).toBeNull()
      expect(h.host.states()).toEqual({})
    })

    it('carries on when the list is read again while it starts', async () => {
      const read = gate<ArrayBuffer>()
      h = harness({ main: tagMain, readFile: () => read.promise })
      await h.host.sync()
      const reply = call(h, `${ID}.tag`)
      await vi.waitFor(() => expect(h.scene.compounds).toHaveLength(1))
      await h.host.sync()
      read.open(new TextEncoder().encode(ID).buffer as ArrayBuffer)
      await expect(reply).resolves.toMatchObject({ result: { done: true } })
      expect(h.host.states()[ID]).toBe('activated')
    })

    it('does not say hello with the stamp of a command that was cancelled while it started', async () => {
      const read = gate<ArrayBuffer>()
      h = harness({ main: tagMain, readFile: () => read.promise })
      await h.host.sync()
      const reply = call(h, `${ID}.tag`)
      await vi.waitFor(() => expect(getBusy()).not.toBeNull())
      getBusy()!.cancel()
      expect((await reply).error?.data?.refusal).toBe('plugin_command_cancelled')
      // Something else holds the document now.
      h.scene.compounds.push({ kernel: 999n, forward: 999 })
      setBusy({ plugin: 'someone.else', pluginName: null, label: null, startedAt: 0, cancel: () => {} })
      read.open(new TextEncoder().encode(ID).buffer as ArrayBuffer)
      await flush(60)
      expect(h.host.states()[ID]).toBe('activating')
      h.scene.compounds.pop()
      setBusy(null)
      await vi.waitFor(() => expect(h.host.states()[ID]).toBe('activated'))
      expect(h.logs.filter((l) => l.startsWith('error:'))).toEqual([])
      // The cancelled command's forward never stamped anything: hello and
      // attach went out plain, on the plugin's own connection, once the
      // document was free.
      const cancelled = h.scene.compound_begin.mock.calls[0][1]
      expect(h.scene.api_dispatch_in_forward.mock.calls.filter(([, token]) => token === cancelled)).toEqual([])
      const pluginConn = [...h.scene.conns].find(([, c]) => c.plugin === ID)![0]
      const plain = h.scene.api_dispatch.mock.calls.filter(([c]) => c === pluginConn).map(([, f]) => (JSON.parse(f) as { method: string }).method)
      expect(plain.slice(0, 2)).toEqual(['hew.meta.hello', 'hew.doc.attach'])
    })

    it("gives a slow start its own limits: a forward's clock starts when the plugin has it", async () => {
      vi.useFakeTimers()
      h = harness({
        list: [{ kind: 'installed', installed: installed(), manifest: manifest({ contributes: { commands: [{ id: 'greet', class: 'read_only', summary: 's', timeout_ms: 1_000 }] } }), previous_version: null }],
        beforeOpen: () => new Promise((r) => setTimeout(r, 2_500)),
      })
      await h.host.sync()
      const reply = call(h, `${ID}.greet`)
      await vi.advanceTimersByTimeAsync(3_000)
      expect((await reply).result).toEqual({ greeting: 'Hello, Hew!' })
      expect(h.host.states()[ID]).toBe('activated')
    })

    it('on the desktop waits for the document id, and without one does not start (and is not stopped)', async () => {
      vi.useFakeTimers()
      h = harness({ platform: 'desktop' })
      await h.host.sync()
      const reply = call(h, `${ID}.greet`)
      await vi.advanceTimersByTimeAsync(10_100)
      expect((await reply).error?.data?.refusal).toBe('plugin_unavailable')
      expect(h.grantCalls).toEqual([])
      expect(h.realms).toHaveLength(0)
      expect(h.host.states()[ID]).toBe('enabled')
      expect(h.logs.some((l) => l.startsWith('error:'))).toBe(false)
      expect(h.logs.some((l) => l.startsWith('warn:') && l.includes('did not start'))).toBe(true)
      expect(h.toasts).toEqual([])
      // Once the id comes, the next call starts it under that id.
      const later = call(h, `${ID}.greet`)
      await vi.advanceTimersByTimeAsync(500)
      setPumpDocumentId('doc_7')
      await vi.advanceTimersByTimeAsync(200)
      expect((await later).result).toEqual({ greeting: 'Hello, Hew!' })
      expect(h.grantCalls).toEqual([[ID, 'doc_7', '["model.read","model.write"]']])
    })
  })

  it('answers a window-declined hew.view.enter with the named refusal, after the window acted', async () => {
    h = harness()
    const order: string[] = []
    h.bridge.enterNode = vi.fn(() => {
      order.push('enter')
      return { refused: { name: 'nested_component_in_context' } }
    })
    h.scene.take_pending_view_directives.mockReturnValueOnce(
      JSON.stringify([{ kind: 'enter_context', path: [], leaf: { kind: 'instance', id: '9' } }]),
    )
    const reply = await call(h, 'hew.view.enter', { id: '9' })
    expect(order).toEqual(['enter'])
    expect(reply.result).toBeUndefined()
    expect(reply.error).toMatchObject({
      code: -32000,
      data: { refusal: 'nested_component_in_context', failed_method: 'hew.view.enter' },
    })
  })

  it('answers a refusal, not the empty result, when applying a hew.view.enter throws', async () => {
    h = harness()
    h.bridge.enterNode = vi.fn(() => {
      throw new Error('boom')
    })
    h.scene.take_pending_view_directives.mockReturnValueOnce(
      JSON.stringify([{ kind: 'enter_context', path: [], leaf: { kind: 'instance', id: '9' } }]),
    )
    const reply = await call(h, 'hew.view.enter', { id: '9' })
    expect(reply.result).toBeUndefined()
    expect(reply.error).toMatchObject({ code: -32000, data: { refusal: 'enter_refused' } })
  })

  const enterTransaction = { commands: [{ method: 'hew.view.enter', params: { id: '9' } }] }

  it('answers a window-declined hew.view.enter sent as a one-command transaction with the named refusal', async () => {
    h = harness()
    h.bridge.enterNode = vi.fn(() => ({ refused: { name: 'nested_component_in_context' } }))
    h.scene.take_pending_view_directives.mockReturnValueOnce(
      JSON.stringify([{ kind: 'enter_context', path: [], leaf: { kind: 'instance', id: '9' } }]),
    )
    const reply = await call(h, 'hew.doc.transact', enterTransaction)
    expect(reply.result).toBeUndefined()
    expect(reply.error).toMatchObject({
      code: -32000,
      data: { refusal: 'nested_component_in_context', failed_method: 'hew.view.enter' },
    })
  })

  it('answers a refusal when applying a one-command transaction around hew.view.enter throws', async () => {
    h = harness()
    h.bridge.enterNode = vi.fn(() => ({ ok: true }) as const)
    h.scene.api_method_mutates.mockImplementation(() => {
      throw new Error('dead scene')
    })
    h.scene.take_pending_view_directives.mockReturnValueOnce(
      JSON.stringify([{ kind: 'enter_context', path: [], leaf: { kind: 'instance', id: '9' } }]),
    )
    const reply = await call(h, 'hew.doc.transact', enterTransaction)
    expect(reply.result).toBeUndefined()
    expect(reply.error).toMatchObject({ code: -32000, data: { refusal: 'enter_refused' } })
  })

  it('answers the original reply for a hew.view.enter the window took', async () => {
    h = harness()
    h.bridge.enterNode = vi.fn(() => ({ ok: true }) as const)
    h.scene.take_pending_view_directives.mockReturnValueOnce(
      JSON.stringify([{ kind: 'enter_context', path: [], leaf: { kind: 'instance', id: '9' } }]),
    )
    const reply = await call(h, 'hew.view.enter', { id: '9' })
    expect(reply).toEqual({ jsonrpc: '2.0', id: 1, result: {} })
    expect(h.bridge.enterNode).toHaveBeenCalledTimes(1)
  })

  it("pushes the viewport's camera before a save, as the live bridge does, but not for a save that is refused or while the document is held", async () => {
    const saves = (h: Harness): { id?: unknown; result?: unknown; error?: { code?: number } }[] =>
      h.realms[0].toRealm
        .filter((m) => m.t === 'bus')
        .map((m) => JSON.parse((m as { frame: string }).frame) as { id?: unknown; result?: unknown; error?: { code?: number } })
        .filter((f) => typeof f.id === 'string' && f.id.startsWith('save'))
    h = harness({
      main: (hew) => {
        hew.commands.handle('greet', () => 'x')
        // Saves from inside its own command, while that command holds the document.
        hew.commands.handle('tag', async () => {
          await hew.api.doc.save({} as never).catch(() => {})
          return { done: true }
        })
      },
    })
    const pushCameraState = vi.fn()
    h.bridge.pushCameraState = pushCameraState
    await h.host.sync()
    await call(h, 'hew.doc.save', {})
    expect(pushCameraState).toHaveBeenCalledTimes(1)
    await call(h, 'hew.query.scene', {})
    expect(pushCameraState).toHaveBeenCalledTimes(1)
    // A JSON-escaped method name is still a save.
    const conn = h.scene.api_connection_open()
    await h.host.dispatch(conn, '{"jsonrpc":"2.0","id":7,"method":"hew.doc.sav\\u0065","params":{}}')
    expect(pushCameraState).toHaveBeenCalledTimes(2)
    // A plugin whose grant cannot save leaves the camera alone: its save is
    // refused, and a refusal changes nothing.
    await call(h, `${ID}.greet`)
    h.realms[0].send({ t: 'bus', frame: '{"jsonrpc":"2.0","id":"save-1","method":"hew.doc.save","params":{}}' })
    await flush(60)
    expect(saves(h)).toEqual([expect.objectContaining({ id: 'save-1', error: expect.objectContaining({ code: -32001 }) })])
    expect(pushCameraState).toHaveBeenCalledTimes(2)
    h.host.dispose()

    // One that may save pushes the camera, except while a command holds the
    // document: the Scene refuses to set it then, yet the save itself runs.
    h = harness({
      list: [{ kind: 'installed', installed: installed({ optional_granted: ['model.write', 'documents.save'] }), manifest: manifest(), previous_version: null }],
      main: (hew) => {
        hew.commands.handle('greet', () => 'x')
        hew.commands.handle('tag', async () => {
          await hew.api.doc.save({} as never)
          return { done: true }
        })
      },
    })
    const push2 = vi.fn()
    h.bridge.pushCameraState = push2
    await h.host.sync()
    await call(h, `${ID}.greet`)
    h.realms[0].send({ t: 'bus', frame: '{"jsonrpc":"2.0","id":"save-2","method":"hew.doc.save","params":{}}' })
    await flush(60)
    expect(saves(h)).toEqual([expect.objectContaining({ id: 'save-2', result: { format: 'hew' } })])
    expect(push2).toHaveBeenCalledTimes(1)
    expect((await call(h, `${ID}.tag`)).result).toEqual({ done: true })
    expect(h.scene.api_dispatch_in_forward.mock.calls.some(([, , f]) => f.includes('hew.doc.save'))).toBe(true)
    expect(push2).toHaveBeenCalledTimes(1)
  })

  it('refuses a save document_busy, undispatched, while a .skp open is stepping', async () => {
    h = harness()
    h.bridge.isOpeningDocument = () => true
    await h.host.sync()
    const reply = await call(h, 'hew.doc.save', { return_bytes: true })
    expect(reply.error).toMatchObject({ code: -32000, data: { refusal: 'document_busy' } })
    expect(h.scene.api_dispatch.mock.calls.some(([, f]) => String(f).includes('hew.doc.save'))).toBe(false)
  })

  describe('storage written behind', () => {
    /** A store whose writes of `held` wait until released. */
    function slowStore(h: Harness, held: string): () => void {
      let release: () => void = () => {}
      const opened = new Promise<void>((r) => (release = r))
      const set = h.storage.set as Mock<PluginStorageBackend['set']>
      const plain = set.getMockImplementation()!
      set.mockImplementation(async (id: string, key: string, value: string) => {
        if (key === held) await opened
        return plain(id, key, value)
      })
      return release
    }

    it('lands writes to one key in the order they were made, across overlapping batches', async () => {
      let hew!: Hew
      h = harness({ main: (api) => ((hew = api), api.commands.handle('greet', () => 'x')) })
      await h.host.sync()
      await call(h, `${ID}.greet`)
      const release = slowStore(h, 'b')
      const first = [hew.storage.set('b', 'x'), hew.storage.set('K', 1)]
      // The debounced batch [b, K=1] starts and waits on b.
      await vi.waitFor(() => expect(h.storage.set).toHaveBeenCalledWith(ID, 'b', '"x"'))
      const second = hew.storage.set('K', 2)
      const listed = hew.storage.list()
      await flush(60)
      release()
      await Promise.all([...first, second])
      await expect(listed).resolves.toEqual(['K', 'b'])
      expect(h.stored.get('K')).toBe('2')
    })

    it('reads its own write while that write is on its way to the store', async () => {
      let hew!: Hew
      h = harness({ main: (api) => ((hew = api), api.commands.handle('greet', () => 'x')) })
      await h.host.sync()
      await call(h, `${ID}.greet`)
      const release = slowStore(h, 'k')
      const write = hew.storage.set('k', 'a')
      await vi.waitFor(() => expect(h.storage.set).toHaveBeenCalledWith(ID, 'k', '"a"'))
      const read = hew.storage.get('k')
      await flush(60)
      release()
      await write
      await expect(read).resolves.toBe('a')
    })

    it('reads what is really stored after a write that failed, and the failure reaches the write', async () => {
      let hew!: Hew
      h = harness({ main: (api) => ((hew = api), api.commands.handle('greet', () => 'x')) })
      await h.host.sync()
      await call(h, `${ID}.greet`)
      await hew.storage.set('k', 'small')
      // The expectation is attached before anything is awaited, so the
      // rejection always has a handler when it arrives.
      const refused = expect(hew.storage.set('k', 'x'.repeat(200))).rejects.toMatchObject({ name: 'storage_quota' })
      await vi.waitFor(() => expect(h.storage.set).toHaveBeenCalledTimes(2))
      const read = hew.storage.get('k')
      await refused
      await expect(read).resolves.toBe('small')
    })
  })

  describe('file requests', () => {
    const MiB = 1 << 20
    function sizedFiles(sizes: Record<string, number>): { readFile: HarnessOpts['readFile']; reads: string[]; maxAtOnce: () => number } {
      const reads: string[] = []
      let open = 0
      let most = 0
      return {
        reads,
        maxAtOnce: () => most,
        readFile: async (id, path) => {
          if (path === 'dist/background.js') return new TextEncoder().encode(id).buffer as ArrayBuffer
          reads.push(path)
          open++
          most = Math.max(most, open)
          // A read that takes a while: a few microtask yields, so two reads
          // would overlap if the host let them. No timer.
          for (let i = 0; i < 4; i++) await Promise.resolve()
          open--
          if (!(path in sizes)) throw new Error('no such file')
          return new ArrayBuffer(sizes[path])
        },
      }
    }
    // The host's clock is the test's: the one-second bound on bytes moves
    // only when a test moves it. Nothing here waits on a timer.
    let clock = 0
    beforeEach(() => {
      clock = 0
    })
    const clocked = (): HostScheduler => ({ now: () => clock, later: (fn) => queueMicrotask(fn) })
    /** Lets the host's queued work run, microtasks only, until `ready`. */
    const settled = async (ready: () => boolean): Promise<void> => {
      for (let i = 0; i < 10_000 && !ready(); i++) await Promise.resolve()
      expect(ready()).toBe(true)
    }
    const filesReply = (h: Harness, id: number) =>
      h.realms[0].toRealm.find((m) => m.t === 'files' && m.id === id) as Extract<HostToRealm, { t: 'files' }> | undefined

    it('reads a path named many times once', async () => {
      const files = sizedFiles({ 'a.bin': 1024 })
      h = harness({ readFile: files.readFile, sched: clocked() })
      await h.host.sync()
      await call(h, `${ID}.greet`)
      h.realms[0].send({ t: 'files', id: 900, paths: Array.from({ length: 16 }, () => 'a.bin') })
      await settled(() => filesReply(h, 900) !== undefined)
      expect(files.reads).toEqual(['a.bin'])
      expect(filesReply(h, 900)!.entries.map((e) => e.path)).toEqual(['a.bin'])
      expect(filesReply(h, 900)!.missing).toEqual([])
      // Every path named is answered once, a missing one included.
      h.realms[0].send({ t: 'files', id: 901, paths: ['nope.bin', 'a.bin', 'nope.bin', 'a.bin'] })
      await settled(() => filesReply(h, 901) !== undefined)
      expect(filesReply(h, 901)!.entries.map((e) => e.path)).toEqual(['a.bin'])
      expect(filesReply(h, 901)!.missing).toEqual(['nope.bin'])
      expect(h.host.states()[ID]).toBe('activated')
    })

    it('answers a request that failed in the host, every path missing', async () => {
      let failFiles = false
      h = harness({
        sched: {
          // Fails only where the host counts file bytes, standing in for any
          // fault in serving a file request.
          now: () => {
            if (failFiles && (new Error().stack ?? '').includes('filesReadLastSecond')) throw new Error('boom')
            return clock
          },
          later: (fn) => queueMicrotask(fn),
        },
      })
      await h.host.sync()
      await call(h, `${ID}.greet`)
      failFiles = true
      h.realms[0].send({ t: 'files', id: 905, paths: ['a.bin', 'b.bin', 'a.bin'] })
      await settled(() => filesReply(h, 905) !== undefined)
      expect(filesReply(h, 905)).toMatchObject({ entries: [], missing: ['a.bin', 'b.bin'] })
      expect(h.logs.some((l) => l.includes('a file request from'))).toBe(true)
      expect(h.host.states()[ID]).toBe('activated')
    })

    it('bounds the bytes of one request and of one second, serves requests one at a time, and answers the rest missing', async () => {
      const files = sizedFiles({ 'a.bin': 40 * MiB, 'b.bin': 40 * MiB, 'c.bin': 40 * MiB, 'd.bin': 40 * MiB })
      h = harness({ readFile: files.readFile, sched: clocked() })
      await h.host.sync()
      await call(h, `${ID}.greet`)
      h.realms[0].send({ t: 'files', id: 901, paths: ['a.bin', 'b.bin'] })
      h.realms[0].send({ t: 'files', id: 902, paths: ['c.bin'] })
      h.realms[0].send({ t: 'files', id: 903, paths: ['d.bin'] })
      h.realms[0].send({ t: 'files', id: 904, paths: ['a.bin'] })
      await settled(() => filesReply(h, 904) !== undefined)
      // One request carries at most 64 MiB: a, not b.
      expect(filesReply(h, 901)!.entries.map((e) => e.path)).toEqual(['a.bin'])
      expect(filesReply(h, 901)!.missing).toEqual(['b.bin'])
      expect(filesReply(h, 902)!.entries.map((e) => e.path)).toEqual(['c.bin'])
      // d is read (120 MiB so far) but takes the second past 128 MiB, so it is
      // missing; after that nothing more is read in this second.
      expect(filesReply(h, 903)!.missing).toEqual(['d.bin'])
      expect(filesReply(h, 904)!.missing).toEqual(['a.bin'])
      expect(files.reads).toEqual(['a.bin', 'b.bin', 'c.bin', 'd.bin'])
      expect(files.maxAtOnce()).toBe(1)
      expect(h.host.states()[ID]).toBe('activated')
    })
  })
})

// ---------------------------------------------------------- folder plugins

describe('the plugin host, a folder plugin', () => {
  let h: Harness
  beforeEach((ctx) => {
    requiresPreview(ctx, 'plugins')
    setBusy(null)
  })
  afterEach(() => {
    h?.host.dispose()
    vi.useRealTimers()
  })

  const FOLDER = { kind: 'dir', path: '/home/me/hello' } as const
  const folder = (over: Partial<Installed> = {}, m: PluginManifest = manifest()): Listed[] => [
    { kind: 'installed', installed: installed({ source: FOLDER, ...over }), manifest: m, previous_version: null },
  ]
  const startup = (): PluginManifest => manifest({ activation: ['on_startup', 'on_command'] })
  const unchanged: DevChange = { id: ID, manifest_changed: false, reason: null, problem: null }
  const sentTo = (h: Harness, realm: number, t: HostToRealm['t']): HostToRealm[] => h.realms[realm].toRealm.filter((m) => m.t === t)
  /** Not stopped as a crash: no crash record, no toast, no error. */
  const notCrashed = (h: Harness): void => {
    expect(h.scene.states.filter(([, s]) => s === 'crashed')).toEqual([])
    expect(h.toasts).toEqual([])
    expect(h.logs.filter((l) => l.startsWith('error:'))).toEqual([])
  }

  describe('not startable', () => {
    it('while developer mode is off: blocked, its commands kept and answering unavailable, nothing started', async () => {
      h = harness({ list: folder(), devMode: async () => false })
      await h.host.sync()
      expect(h.host.states()).toEqual({ [ID]: 'blocked' })
      expect(h.host.reasons()).toEqual({ [ID]: 'needs_developer_mode' })
      expect(h.scene.registered.get(ID)!.map((d) => d.id)).toEqual(['greet', 'tag'])
      expect((await call(h, `${ID}.greet`)).error?.data?.refusal).toBe('plugin_unavailable')
      expect((await call(h, `${ID}.tag`)).error?.data?.refusal).toBe('plugin_unavailable')
      expect(h.scene.compounds).toEqual([])
      expect(getBusy()).toBeNull()
      expect(h.realms).toHaveLength(0)
      notCrashed(h)
    })

    it('while developer mode cannot be read, a folder plugin is held as if it were off; a package is not', async () => {
      h = harness({
        list: [
          ...folder(),
          { kind: 'installed', installed: installed({ id: OTHER_ID }), manifest: manifest({ id: OTHER_ID }), previous_version: null },
        ],
        devMode: async () => {
          throw new Error('no shell')
        },
      })
      await h.host.sync()
      expect(h.host.states()).toEqual({ [ID]: 'blocked', [OTHER_ID]: 'enabled' })
    })

    it('runs again as soon as developer mode is on, without being turned off and on', async () => {
      let on = false
      h = harness({ list: folder({ startup_allowed: true }, startup()), devMode: async () => on })
      await h.host.sync()
      await flush(60)
      expect(h.realms).toHaveLength(0)
      on = true
      h.changed()
      await vi.waitFor(() => expect(h.host.states()[ID]).toBe('activated'))
      expect(h.host.reasons()).toEqual({})
      expect((await call(h, `${ID}.greet`)).result).toEqual({ greeting: 'Hello, Hew!' })
    })

    it('stops a running plugin when developer mode goes off, its open forward answered unavailable', async () => {
      let on = true
      h = harness({ list: folder(), devMode: async () => on, main: (hew) => hew.commands.handle('greet', () => new Promise(() => {})) })
      await h.host.sync()
      const reply = call(h, `${ID}.greet`)
      await vi.waitFor(() => expect(h.host.states()[ID]).toBe('activated'))
      await flush(20)
      on = false
      h.changed()
      expect((await reply).error?.data?.refusal).toBe('plugin_unavailable')
      expect(h.host.states()).toEqual({ [ID]: 'blocked' })
      expect(h.host.reasons()).toEqual({ [ID]: 'needs_developer_mode' })
      expect(h.realms[0].toRealm.at(-1)).toEqual({ t: 'unload', reason: 'disable' })
      expect(h.realms[0].channel.remove).toHaveBeenCalled()
      expect(h.scene.registered.has(ID)).toBe(true)
      notCrashed(h)
    })

    it('holds a record waiting for review, whatever its marker holds but false, and runs it once the store clears it', async () => {
      for (const marker of [true, 'permissions_changed', null, 0, {}]) {
        h = harness({ list: folder({ needs_consent: marker }), devMode: async () => true })
        await h.host.sync()
        expect(h.host.reasons(), String(marker)).toEqual({ [ID]: 'needs_review' })
        expect((await call(h, `${ID}.greet`)).error?.data?.refusal).toBe('plugin_unavailable')
        h.host.dispose()
      }
      h = harness({ list: folder({ needs_consent: false }), devMode: async () => true })
      await h.host.sync()
      expect(h.host.states()).toEqual({ [ID]: 'enabled' })
      h.host.dispose()

      // A packaged plugin's record with the marker is held too.
      h = harness({ list: [{ kind: 'installed', installed: installed({ needs_consent: true }), manifest: manifest(), previous_version: null }] })
      await h.host.sync()
      expect(h.host.reasons()).toEqual({ [ID]: 'needs_review' })
      h.list = [{ kind: 'installed', installed: installed(), manifest: manifest(), previous_version: null }]
      h.changed()
      await vi.waitFor(() => expect(h.host.states()[ID]).toBe('enabled'))
      expect((await call(h, `${ID}.greet`)).result).toEqual({ greeting: 'Hello, Hew!' })
      notCrashed(h)
    })

    it("marked while running: stopped at once, and a review's acceptance starts it with Hew again", async () => {
      h = harness({ list: folder({ startup_allowed: true }, startup()), devMode: async () => true })
      await h.host.sync()
      await vi.waitFor(() => expect(h.host.states()[ID]).toBe('activated'))
      h.list = folder({ startup_allowed: true, needs_consent: true, needs_consent_reason: 'permissions_changed' }, startup())
      h.changed()
      h.devChanged({ id: ID, manifest_changed: true, reason: 'permissions_changed', problem: null })
      await vi.waitFor(() => expect(h.host.states()[ID]).toBe('blocked'))
      expect(h.host.reasons()).toEqual({ [ID]: 'needs_review' })
      expect(h.realms[0].toRealm.at(-1)).toEqual({ t: 'unload', reason: 'disable' })
      await flush(60)
      expect(h.realms).toHaveLength(1)
      // Accepted: the shell clears the marker and says nothing changed.
      h.list = folder({ startup_allowed: true }, startup())
      h.changed()
      h.devChanged(unchanged)
      await vi.waitFor(() => expect(h.host.states()[ID]).toBe('activated'))
      notCrashed(h)
    })

    it('a start whose read is refused is blocked by name, not stopped, and the next call tries again', async () => {
      const refusals: [string, string][] = [
        ['folder_missing: Hew cannot open the plugin\'s folder "/home/me/hello".', 'folder_missing'],
        ['package_path_invalid: dist/background.js', 'main_missing'],
        ['developer_mode_off: Turn on developer mode.', 'needs_developer_mode'],
        ['dev_consent_pending: Review the change.', 'needs_review'],
      ]
      for (const [refusal, reason] of refusals) {
        let failing = true
        h = harness({
          list: folder(),
          devMode: async () => true,
          readFile: async (id) => {
            if (failing) throw refusal
            return new TextEncoder().encode(id).buffer as ArrayBuffer
          },
        })
        await h.host.sync()
        expect((await call(h, `${ID}.greet`)).error?.data?.refusal, reason).toBe('plugin_unavailable')
        expect(h.host.states()).toEqual({ [ID]: 'blocked' })
        expect(h.host.reasons()).toEqual({ [ID]: reason })
        expect(h.realms).toHaveLength(0)
        expect(h.scene.registered.has(ID)).toBe(true)
        notCrashed(h)
        failing = false
        if (reason === 'folder_missing' || reason === 'main_missing') {
          // The folder is back: the next call starts it.
          expect((await call(h, `${ID}.greet`)).result).toEqual({ greeting: 'Hello, Hew!' })
        } else {
          // Held by what the store says until the store says otherwise.
          expect((await call(h, `${ID}.greet`)).error?.data?.refusal).toBe('plugin_unavailable')
          h.changed()
          await flush(60)
          expect((await call(h, `${ID}.greet`)).result).toEqual({ greeting: 'Hello, Hew!' })
        }
        h.host.dispose()
      }
    })

    it('a packaged plugin whose code cannot be read is still stopped as before', async () => {
      h = harness({
        readFile: async () => {
          throw 'package_path_invalid: dist/background.js'
        },
      })
      await h.host.sync()
      expect((await call(h, `${ID}.greet`)).error?.data?.reason).toBe('crashed')
      expect(h.host.states()[ID]).toBe('crashed')
    })

    it('a refusal name in text the plugin could have written does not count', async () => {
      h = harness({
        list: folder(),
        devMode: async () => true,
        readFile: async () => {
          throw new Error('the frame said: folder_missing: x')
        },
      })
      await h.host.sync()
      await call(h, `${ID}.greet`)
      expect(h.host.states()[ID]).toBe('crashed')
    })

    it("a folder's manifest whose main went missing after a refresh is blocked, not stopped, and runs again once saved with one", async () => {
      h = harness({ list: folder(), devMode: async () => true })
      await h.host.sync()
      await call(h, `${ID}.greet`)
      const { main: _gone, ...rest } = manifest() as PluginManifest & { main?: unknown }
      h.list = folder({}, rest as PluginManifest)
      h.devChanged(unchanged)
      await vi.waitFor(() => expect(h.realms[0].toRealm.at(-1)).toEqual({ t: 'unload', reason: 'reload' }))
      await vi.waitFor(() => expect(h.host.states()[ID]).toBe('blocked'))
      expect(h.host.reasons()).toEqual({ [ID]: 'main_missing' })
      notCrashed(h)
      // Saved again with a main: reloaded and running.
      h.list = folder()
      h.devChanged(unchanged)
      await vi.waitFor(() => expect(h.host.states()[ID]).toBe('activated'))
    })
  })

  describe('a reload', () => {
    it('starts a plugin again when a review mark that stopped it while it ran clears', async () => {
      h = harness({ list: folder(), devMode: async () => true })
      await h.host.sync()
      await call(h, `${ID}.greet`)
      expect(h.host.states()[ID]).toBe('activated')
      h.list = folder({ needs_consent: true, needs_consent_reason: 'permissions_changed' })
      h.changed()
      await vi.waitFor(() => expect(h.host.reasons()[ID]).toBe('needs_review'))
      // The person undid the change in the folder: the mark is gone.
      h.list = folder()
      h.changed()
      await flush(60)
      h.devChanged(unchanged)
      await vi.waitFor(() => expect(h.host.states()[ID]).toBe('activated'))
      notCrashed(h)
    })

    it('does not start again after a stop that was not a folder refresh: developer mode off', async () => {
      let on = true
      h = harness({ list: folder(), devMode: async () => on })
      await h.host.sync()
      await call(h, `${ID}.greet`)
      on = false
      h.changed()
      await vi.waitFor(() => expect(h.host.reasons()[ID]).toBe('needs_developer_mode'))
      on = true
      h.changed()
      await flush(60)
      h.devChanged(unchanged)
      await flush(60)
      expect(h.host.states()[ID]).toBe('enabled')
      expect(h.realms).toHaveLength(1)
    })

    it('starts a running plugin again when the refresh changed its version: the store change comes first, the reload after', async () => {
      h = harness({ list: folder(), devMode: async () => true })
      await h.host.sync()
      await call(h, `${ID}.greet`)
      expect(h.host.states()[ID]).toBe('activated')
      // The shell refreshed the stored copy (a new version): it says the
      // store changed, then asks for the reload.
      h.list = folder({ version: '1.1.0' }, manifest({ version: '1.1.0' }))
      h.changed()
      // The store change is read before the reload is asked for.
      await flush(60)
      expect(h.host.states()[ID]).toBe('enabled')
      h.devChanged(unchanged)
      await vi.waitFor(() => expect(h.realms).toHaveLength(2))
      await vi.waitFor(() => expect(h.host.states()[ID]).toBe('activated'))
      notCrashed(h)
    })

    it('keeps a reload asked for when the store cannot be listed once, and does it on a later try', async () => {
      h = harness({ list: folder(), devMode: async () => true })
      await h.host.sync()
      await call(h, `${ID}.greet`)
      const list = h.env.store.list.bind(h.env.store)
      let fail = 1
      h.env.store.list = async () => {
        if (fail > 0) {
          fail--
          throw new Error('busy')
        }
        return list()
      }
      h.devChanged(unchanged)
      await vi.waitFor(() => expect(h.realms).toHaveLength(2), { timeout: 3_000 })
      expect(h.realms[0].toRealm.at(-1)).toEqual({ t: 'unload', reason: 'reload' })
      await vi.waitFor(() => expect(h.host.states()[ID]).toBe('activated'))
      expect(h.logs.some((l) => l.startsWith('warn: The plugin list could not be read'))).toBe(true)
    })

    it('stops trying again after a few failed lists', async () => {
      h = harness({ list: folder(), devMode: async () => true })
      await h.host.sync()
      const list = vi.fn(async (): Promise<Listed[]> => {
        throw new Error('busy')
      })
      h.env.store.list = list
      h.devChanged(unchanged)
      await vi.waitFor(() => expect(list).toHaveBeenCalledTimes(4), { timeout: 3_000 })
      await new Promise((r) => setTimeout(r, 1_000))
      expect(list).toHaveBeenCalledTimes(4)
    })

    it("on a folder change stops the realm with reload, registers the stored manifest's commands again, and starts it again because it was running", async () => {
      h = harness({ list: folder(), devMode: async () => true })
      await h.host.sync()
      await call(h, `${ID}.greet`)
      const m = manifest({ contributes: { commands: [{ id: 'greet', class: 'read_only', summary: 'Greets.' }, { id: 'wave', class: 'read_only', summary: 'Waves.' }] } })
      h.list = folder({}, m)
      h.devChanged(unchanged)
      await vi.waitFor(() => expect(h.realms).toHaveLength(2))
      expect(h.realms[0].toRealm.at(-1)).toEqual({ t: 'unload', reason: 'reload' })
      expect(h.realms[0].channel.remove).toHaveBeenCalled()
      expect(h.scene.registered.get(ID)!.map((d) => d.id)).toEqual(['greet', 'wave'])
      await vi.waitFor(() => expect(h.host.states()[ID]).toBe('activated'))
      expect(h.scene.states.filter(([, s]) => s === 'unloaded')).toEqual([[ID, 'unloaded', 'reload']])
      expect((await call(h, `${ID}.greet`)).result).toEqual({ greeting: 'Hello, Hew!' })
      expect(h.realms).toHaveLength(2)
      notCrashed(h)
    })

    it('does not start a plugin that was not running and does not start with Hew, and starts one that does', async () => {
      h = harness({ list: folder(), devMode: async () => true })
      await h.host.sync()
      h.devChanged(unchanged)
      await flush(60)
      expect(h.realms).toHaveLength(0)
      expect(h.host.states()).toEqual({ [ID]: 'enabled' })
      h.host.dispose()
      h = harness({ list: folder({ startup_allowed: true }, startup()), devMode: async () => true })
      await h.host.sync()
      await vi.waitFor(() => expect(h.host.states()[ID]).toBe('activated'))
      h.devChanged(unchanged)
      await vi.waitFor(() => expect(h.realms).toHaveLength(2))
      await vi.waitFor(() => expect(h.host.states()[ID]).toBe('activated'))
      expect((sentTo(h, 1, 'hello')[0] as { activation: string }).activation).toBe('startup')
    })

    it('keeps the storage written behind: a write on its way lands, and the reloaded plugin reads it', async () => {
      let hew!: Hew
      h = harness({ list: folder(), devMode: async () => true, timings: { storageDebounceMs: 1_000 }, main: (api) => ((hew = api), api.commands.handle('greet', () => 'x')) })
      await h.host.sync()
      await call(h, `${ID}.greet`)
      const first = hew
      const write = first.storage.set('k', 'before')
      await flush(20)
      expect(h.storage.set).not.toHaveBeenCalled()
      h.devChanged(unchanged)
      await vi.waitFor(() => expect(h.realms).toHaveLength(2))
      await vi.waitFor(() => expect(h.host.states()[ID]).toBe('activated'))
      expect(hew).not.toBe(first)
      await expect(hew.storage.get('k')).resolves.toBe('before')
      expect(h.stored.get('k')).toBe('"before"')
      // The old realm is gone; its own promise is nobody's to settle.
      void write.catch(() => undefined)
    })

    it('during an open forward settles it unavailable as any reload does, and leaves no compound open', async () => {
      h = harness({
        list: folder({}, withSlowManifest()),
        devMode: async () => true,
        main: (hew) => {
          hew.commands.handle('greet', () => 'hi')
          hew.commands.handle('slow', () => new Promise(() => {}))
        },
      })
      await h.host.sync()
      const reply = call(h, `${ID}.slow`)
      await vi.waitFor(() => expect(h.scene.compounds).toHaveLength(1))
      await vi.waitFor(() => expect(h.host.states()[ID]).toBe('activated'))
      h.devChanged(unchanged)
      expect((await reply).error?.data?.refusal).toBe('plugin_unavailable')
      expect(h.scene.compounds).toEqual([])
      expect(getBusy()).toBeNull()
      await vi.waitFor(() => expect(h.host.states()[ID]).toBe('activated'))
      expect(h.realms).toHaveLength(2)
      // A late answer from the stopped realm reaches nobody.
      h.realms[0].send({ t: 'forward_reply', id: 1, reply: '{"ok":"late"}' })
      await flush(60)
      expect(h.host.states()[ID]).toBe('activated')
      expect((await call(h, `${ID}.greet`)).result).toBe('hi')
      notCrashed(h)
    })

    // D29: nothing had been handed to the old realm, so the new record serves
    // the call. `it.fails` until the host does.
    it('during activation starts it once, serves the waiting forward from the new record, and leaves no compound open', async () => {
      const read = gate<ArrayBuffer>()
      h = harness({
        list: folder({}, withSlowManifest()),
        devMode: async () => true,
        readFile: () => read.promise,
        main: (hew) => {
          hew.commands.handle('greet', () => 'hi')
          hew.commands.handle('tag', () => ({ done: true }))
        },
      })
      await h.host.sync()
      const reply = call(h, `${ID}.tag`)
      await vi.waitFor(() => expect(h.scene.compounds).toHaveLength(1))
      expect(h.host.states()[ID]).toBe('activating')
      h.devChanged(unchanged)
      await flush(60)
      read.open(new TextEncoder().encode(ID).buffer as ArrayBuffer)
      const answer = await reply
      expect(answer.error).toBeUndefined()
      expect(answer.result).toEqual({ done: true })
      await vi.waitFor(() => expect(h.host.states()[ID]).toBe('activated'))
      await flush(60)
      expect(h.realms).toHaveLength(1)
      expect(h.scene.compounds).toEqual([])
      expect(getBusy()).toBeNull()
      expect(h.scene.states.filter(([, s]) => s === 'loaded')).toHaveLength(1)
      expect((await call(h, `${ID}.greet`)).result).toBe('hi')
    })

    it('two change events in a row reload it once', async () => {
      h = harness({ list: folder(), devMode: async () => true })
      await h.host.sync()
      await call(h, `${ID}.greet`)
      h.devChanged(unchanged)
      h.devChanged(unchanged)
      await vi.waitFor(() => expect(h.host.states()[ID]).toBe('activated'))
      await flush(100)
      expect(h.realms).toHaveLength(2)
      expect(h.host.states()[ID]).toBe('activated')
      expect(sentTo(h, 1, 'unload')).toEqual([])
    })

    it('a change event for a plugin that is off, or not installed, starts nothing', async () => {
      h = harness({ list: folder({ enabled: false }), devMode: async () => true })
      await h.host.sync()
      h.devChanged(unchanged)
      h.devChanged({ ...unchanged, id: 'com.example.nobody' })
      await flush(100)
      expect(h.realms).toHaveLength(0)
      expect(h.host.states()).toEqual({})
      expect(h.scene.registered.size).toBe(0)
    })

    it('a change event racing a disable leaves nothing running and nothing registered', async () => {
      h = harness({ list: folder(), devMode: async () => true })
      await h.host.sync()
      await call(h, `${ID}.greet`)
      h.devChanged(unchanged)
      h.list = folder({ enabled: false })
      h.changed()
      await flush(100)
      await h.host.sync()
      expect(h.host.states()).toEqual({})
      expect(h.scene.registered.has(ID)).toBe(false)
      for (const r of h.realms) expect(r.channel.remove).toHaveBeenCalled()
      expect(h.scene.conns.size === 0 || [...h.scene.conns.values()].every((c) => c.plugin !== ID)).toBe(true)
    })

    it('a folder problem or a marked change does not reload', async () => {
      h = harness({ list: folder(), devMode: async () => true })
      await h.host.sync()
      await call(h, `${ID}.greet`)
      h.devChanged({ ...unchanged, problem: 'folder_missing' })
      await flush(100)
      expect(h.realms).toHaveLength(1)
      expect(h.host.states()[ID]).toBe('activated')
    })

    it('brings back a folder plugin that was stopped, since the person saved its folder', async () => {
      h = harness({ list: folder(), devMode: async () => true })
      await h.host.sync()
      await call(h, `${ID}.greet`)
      h.realms[0].send({ t: 'error', message: 'boom' })
      await flush(20)
      expect(h.host.states()[ID]).toBe('crashed')
      h.devChanged(unchanged)
      await vi.waitFor(() => expect(h.host.states()[ID]).toBe('enabled'))
      expect(h.scene.registered.has(ID)).toBe(true)
      expect((await call(h, `${ID}.greet`)).result).toEqual({ greeting: 'Hello, Hew!' })
    })
  })
})

const OTHER_ID = 'com.example.other'

/** The hello plugin's manifest with `slow` (mutating) beside its commands. */
function withSlowManifest(): PluginManifest {
  return manifest({
    contributes: {
      commands: [
        { id: 'greet', class: 'read_only', summary: 'Greets.' },
        { id: 'tag', class: 'mutating', summary: 'Adds a tag.' },
        { id: 'slow', class: 'mutating', summary: 'Takes its time.' },
      ],
    },
  })
}

// ------------------------------------------- idle, grants, events, requests

/** The plugin's own connections open in the kernel: its realm's and its
 *  listener's. */
const pluginConns = (h: Harness, id = ID): number[] => [...h.scene.conns].filter(([, c]) => c.plugin === id).map(([conn]) => conn)

/** Every message of type `t` the host sent realm `n`. */
const sent = (h: Harness, n: number, t: HostToRealm['t']): HostToRealm[] => h.realms[n].toRealm.filter((m) => m.t === t)

/** The event frames realm `n` was sent, as `name:generation`. */
const eventsSent = (h: Harness, n: number): string[] =>
  sent(h, n, 'bus')
    .map((m) => JSON.parse((m as { frame: string }).frame) as { method?: string; params?: { n?: number } })
    .filter((f) => f.method?.startsWith('hew.event.') === true)
    .map((f) => `${f.method!.slice('hew.event.'.length)}:${f.params?.n ?? ''}`)

/** A developer-folder plugin's row at `version`. */
function folderListed(version: string): Listed[] {
  return [
    { kind: 'installed', installed: installed({ version, source: { kind: 'dir', path: '/dev/hello' } as never }), manifest: manifest({ version }), previous_version: null },
  ]
}

const listed = (inst: Partial<Installed> = {}, man: Partial<Record<string, unknown>> = {}): Listed[] => [
  { kind: 'installed', installed: installed(inst), manifest: manifest(man), previous_version: null },
]

/** A manifest that starts the plugin on `document_changed`. */
const onEvent = (events: string[] = ['document_changed']): Partial<Record<string, unknown>> => ({
  activation: ['on_command', 'on_event'],
  contributes: { commands: [{ id: 'greet', class: 'read_only', summary: 'Greets.' }], events },
})

/** Emits `name` with a number, and drains. */
function emitAndPump(h: Harness, name: string, n: number): void {
  h.scene.emit(name, { n })
  pumpEvents(h.scene as unknown as Scene)
}

describe('the plugin host, idle unload', () => {
  let h: Harness
  beforeEach((ctx) => {
    requiresPreview(ctx, 'plugins')
    setBusy(null)
  })
  afterEach(() => {
    h?.host.dispose()
    vi.useRealTimers()
  })

  const quick = { pingMs: 10, idleMs: 60, drainMs: 200 }

  it('unloads a realm quiet for the idle time, keeps its commands, and starts it again on the next command', async () => {
    h = harness({ timings: quick })
    await h.host.sync()
    expect((await call(h, `${ID}.greet`)).result).toEqual({ greeting: 'Hello, Hew!' })
    expect(pluginConns(h)).toHaveLength(1)
    await vi.waitFor(() => expect(h.host.states()[ID]).toBe('enabled'))
    expect(sent(h, 0, 'unload')).toEqual([{ t: 'unload', reason: 'idle' }])
    expect(h.realms[0].channel.remove).toHaveBeenCalled()
    expect(h.scene.registered.has(ID)).toBe(true)
    expect(h.scene.states).toContainEqual([ID, 'unloaded', 'idle'])
    expect(pluginConns(h)).toEqual([])
    expect(h.toasts).toEqual([])
    expect((await call(h, `${ID}.greet`, { name: 'again' })).result).toEqual({ greeting: 'Hello, again!' })
    expect(h.realms).toHaveLength(2)
    expect((h.realms[1].toRealm[0] as { activation: string }).activation).toBe('command')
  })

  it('keeps a realm with a forward open', async () => {
    h = harness({ timings: quick, main: (hew) => hew.commands.handle('greet', () => new Promise(() => {})) })
    await h.host.sync()
    void call(h, `${ID}.greet`)
    await vi.waitFor(() => expect(h.host.states()[ID]).toBe('activated'))
    await new Promise((r) => setTimeout(r, 250))
    expect(h.host.states()[ID]).toBe('activated')
    expect(sent(h, 0, 'unload')).toEqual([])
  })

  it('keeps a realm that keeps talking after its command answered, and unloads it once it stops', async () => {
    let timer: ReturnType<typeof setInterval> | undefined
    h = harness({
      timings: quick,
      main: (hew) => {
        hew.commands.handle('greet', () => {
          let n = 0
          timer = setInterval(() => {
            if (++n > 12) clearInterval(timer)
            else void hew.storage.get('k')
          }, 20)
          return 'started'
        })
      },
    })
    await h.host.sync()
    await call(h, `${ID}.greet`)
    await new Promise((r) => setTimeout(r, 180))
    expect(h.host.states()[ID]).toBe('activated')
    await vi.waitFor(() => expect(h.host.states()[ID]).toBe('enabled'), { timeout: 2_000 })
    clearInterval(timer)
  })

  it('never unloads a plugin that starts with Hew', async () => {
    h = harness({ timings: quick, list: listed({ startup_allowed: true }, { activation: ['on_startup', 'on_command'] }) })
    await h.host.sync()
    await vi.waitFor(() => expect(h.host.states()[ID]).toBe('activated'))
    await new Promise((r) => setTimeout(r, 250))
    expect(h.host.states()[ID]).toBe('activated')
    expect(sent(h, 0, 'unload')).toEqual([])
  })

  it('takes the storage writes an unload listener makes, drops anything else it sends then, and stops nothing', async () => {
    h = harness({
      timings: quick,
      main: (hew) => {
        hew.commands.handle('greet', () => 'hi')
        hew.lifecycle.on('unload', (reason) => {
          void hew.api.query.scene({}).catch(() => {})
          return hew.storage.set('bye', reason)
        })
      },
    })
    await h.host.sync()
    await call(h, `${ID}.greet`)
    await vi.waitFor(() => expect(h.host.states()[ID]).toBe('enabled'))
    await vi.waitFor(() => expect(h.stored.get('bye')).toBe('"idle"'))
    // The bus call made during the drain never reached the kernel.
    const realmConnCalls = h.scene.api_dispatch.mock.calls.filter(([, f]) => (JSON.parse(f) as { method: string }).method === 'hew.query.scene')
    expect(realmConnCalls).toEqual([])
    expect(h.scene.states.filter(([, s]) => s === 'crashed')).toEqual([])
    expect(h.toasts).toEqual([])
    expect(pluginConns(h)).toEqual([])
  })

  it('tears down a realm that does not say unloaded within the drain time', async () => {
    h = harness({
      timings: quick,
      main: (hew) => {
        hew.commands.handle('greet', () => 'hi')
        hew.lifecycle.on('unload', () => new Promise(() => {}))
      },
    })
    await h.host.sync()
    await call(h, `${ID}.greet`)
    await vi.waitFor(() => expect(sent(h, 0, 'unload')).toHaveLength(1))
    const at = Date.now()
    await vi.waitFor(() => expect(h.host.states()[ID]).toBe('enabled'))
    expect(Date.now() - at).toBeGreaterThanOrEqual(150)
    expect(h.realms[0].channel.remove).toHaveBeenCalled()
    expect(pluginConns(h)).toEqual([])
  })

  it('lands the storage writes still waiting in the inbox when the drain time ends', async () => {
    const s = holdingSched()
    h = harness({
      timings: quick,
      sched: s.sched,
      main: (hew) => {
        hew.commands.handle('greet', () => 'hi')
        hew.lifecycle.on('unload', () => {
          void hew.storage.set('bye', 1)
          void hew.storage.set('last', 2)
          return new Promise(() => {})
        })
      },
    })
    await h.host.sync()
    await call(h, `${ID}.greet`)
    // From here the host takes the realm's messages but its drain does not
    // get to them before the drain time ends.
    s.hold()
    await vi.waitFor(() => expect(sent(h, 0, 'unload')).toHaveLength(1))
    await vi.waitFor(() => expect(h.host.states()[ID]).toBe('enabled'))
    await vi.waitFor(() => expect([h.stored.get('bye'), h.stored.get('last')]).toEqual(['1', '2']))
    expect(h.toasts).toEqual([])
    s.release()
  })

  it("gives a realm longer to unload than the SDK waits for its listeners, so a realm that keeps to its limit is heard out", () => {
    expect(DEFAULT_TIMINGS.drainMs).toBeGreaterThan(RUNTIME_LIMITS.unloadWaitMs)
  })

  it('makes commands that come while it unloads wait, then starts the plugin once for all of them', async () => {
    const release = gate()
    h = harness({
      timings: { ...quick, drainMs: 2_000 },
      main: (hew) => {
        hew.commands.handle('greet', (p) => ({ greeting: `Hello, ${(p as { name?: string }).name ?? 'Hew'}!` }))
        hew.lifecycle.on('unload', () => release.promise)
      },
    })
    await h.host.sync()
    await call(h, `${ID}.greet`)
    await vi.waitFor(() => expect(sent(h, 0, 'unload')).toHaveLength(1))
    const a = call(h, `${ID}.greet`, { name: 'a' })
    const b = call(h, `${ID}.greet`, { name: 'b' })
    await flush(60)
    expect(h.realms).toHaveLength(1)
    release.open()
    expect((await a).result).toEqual({ greeting: 'Hello, a!' })
    expect((await b).result).toEqual({ greeting: 'Hello, b!' })
    expect(h.realms).toHaveLength(2)
    expect(sent(h, 0, 'forward')).toHaveLength(1)
    expect(pluginConns(h)).toHaveLength(1)
  })

  it('a realm turned off while it unloads is gone, and the waiting command hears unavailable', async () => {
    h = harness({
      timings: { ...quick, drainMs: 2_000 },
      main: (hew) => {
        hew.commands.handle('greet', () => 'hi')
        hew.lifecycle.on('unload', () => new Promise(() => {}))
      },
    })
    await h.host.sync()
    await call(h, `${ID}.greet`)
    await vi.waitFor(() => expect(sent(h, 0, 'unload')).toHaveLength(1))
    const waiting = call(h, `${ID}.greet`)
    await flush(20)
    h.list = listed({ enabled: false })
    await h.host.sync()
    expect((await waiting).error?.data?.refusal).toBe('plugin_unavailable')
    expect(h.realms).toHaveLength(1)
    expect(pluginConns(h)).toEqual([])
  })
})

// ------------------------------------ an event while a realm unloads

describe('the plugin host, an event while a realm unloads for idleness', () => {
  let h: Harness
  let release: ReturnType<typeof gate<void>>
  /** What the plugin's own `document_changed` and `selection_changed`
   *  listeners heard, in every realm. */
  let seen: string[]
  beforeEach((ctx) => {
    requiresPreview(ctx, 'plugins')
    setBusy(null)
    release = gate()
    seen = []
  })
  afterEach(() => {
    release.open()
    h?.host.dispose()
    setBusy(null)
  })

  const slow = { pingMs: 10, idleMs: 150, drainMs: 5_000, eventStartMs: 20 }

  /** Records what it hears, and does not finish unloading until
   *  `release` opens (the SDK itself gives up after 1.5 s). */
  const lingering: Main = (hew) => {
    hew.commands.handle('greet', () => 'hi')
    for (const name of ['document_changed', 'selection_changed']) {
      hew.events.on(name, (p) => seen.push(`${name}:${(p as { n: number }).n}`))
    }
    hew.lifecycle.on('unload', () => release.promise)
  }

  /** Another command takes the document, and gives it back. */
  const holdDocument = (): void => {
    h.scene.compounds.push({ kernel: 1n, forward: 999 })
    setBusy({ plugin: 'someone.else', pluginName: null, label: null, startedAt: 0, cancel: () => {} })
  }
  const freeDocument = (): void => {
    h.scene.compounds.splice(0)
    setBusy(null)
  }

  /** Every event frame sent to any realm, in order. */
  const delivered = (): string[] => h.realms.flatMap((_, i) => eventsSent(h, i))
  const wait = (ms: number): Promise<void> => new Promise((r) => setTimeout(r, ms))
  const until = (check: () => void): Promise<void> => vi.waitFor(check, { timeout: 3_000, interval: 5 })

  /** A plugin started by a command, with its listener's events in the
   *  manifest. */
  async function running(opts: HarnessOpts = {}): Promise<void> {
    h = harness({ list: listed({}, onEvent()), main: lingering, timings: slow, ...opts })
    await h.host.sync()
    await call(h, `${ID}.greet`)
    await flush(20)
  }

  const draining = (): Promise<void> => until(() => expect(sent(h, 0, 'unload')).toEqual([{ t: 'unload', reason: 'idle' }]))

  it('starts the plugin again for it and delivers it once; the draining realm is not sent it', async () => {
    await running()
    await draining()
    emitAndPump(h, 'document_changed', 1)
    await flush(40)
    expect(eventsSent(h, 0)).toEqual([])
    release.open()
    await until(() => expect(seen).toEqual(['document_changed:1']))
    expect((h.realms[1].toRealm[0] as { activation: string }).activation).toBe('event')
    expect(pluginConns(h)).toHaveLength(1)
    expect(h.host.listening()).toEqual([])
    await wait(60)
    expect(seen).toEqual(['document_changed:1'])
    expect(delivered()).toEqual(['document_changed:1'])
    expect(h.toasts).toEqual([])
  })

  it('keeps the order and delivers each once: one before the unload, two during it, one after', async () => {
    await running()
    emitAndPump(h, 'document_changed', 1)
    await until(() => expect(seen).toEqual(['document_changed:1']))
    await draining()
    emitAndPump(h, 'document_changed', 2)
    emitAndPump(h, 'document_changed', 3)
    release.open()
    await until(() => expect(h.realms).toHaveLength(2))
    await until(() => expect(h.host.states()[ID]).toBe('activated'))
    emitAndPump(h, 'document_changed', 4)
    await until(() => expect(seen).toHaveLength(4))
    await wait(60)
    const all = [1, 2, 3, 4].map((n) => `document_changed:${n}`)
    expect(seen).toEqual(all)
    expect(eventsSent(h, 0)).toEqual(all.slice(0, 1))
    expect(delivered()).toEqual(all)
  })

  it('delivers it once when the realm never says it unloaded and the drain time ends it', async () => {
    await running({ timings: { ...slow, drainMs: 300 } })
    await draining()
    emitAndPump(h, 'document_changed', 1)
    await until(() => expect(seen).toEqual(['document_changed:1']))
    expect(eventsSent(h, 0)).toEqual([])
    await wait(60)
    expect(seen).toEqual(['document_changed:1'])
    expect(delivered()).toEqual(['document_changed:1'])
  })

  it('waits out the least time between two event starts, and still delivers it once', async () => {
    h = harness({ list: listed({}, onEvent()), main: lingering, timings: { ...slow, eventStartMs: 700 } })
    await h.host.sync()
    await vi.waitFor(() => expect(h.host.listening()).toEqual([ID]))
    const first = Date.now()
    emitAndPump(h, 'document_changed', 1)
    await until(() => expect(seen).toEqual(['document_changed:1']))
    await draining()
    emitAndPump(h, 'document_changed', 2)
    release.open()
    await until(() => expect(seen).toEqual(['document_changed:1', 'document_changed:2']))
    expect(Date.now() - first).toBeGreaterThanOrEqual(690)
    await wait(60)
    expect(delivered()).toEqual(['document_changed:1', 'document_changed:2'])
  })

  it('starts the plugin once for an event and a command that both come during the drain', async () => {
    await running()
    await draining()
    emitAndPump(h, 'document_changed', 1)
    const reply = call(h, `${ID}.greet`)
    await flush(40)
    expect(h.realms).toHaveLength(1)
    release.open()
    expect((await reply).result).toBe('hi')
    await until(() => expect(seen).toEqual(['document_changed:1']))
    await wait(60)
    expect(h.realms).toHaveLength(2)
    expect(delivered()).toEqual(['document_changed:1'])
  })

  /**
   * The document is held from before the realm has been idle long enough.
   * A host may unload it all the same, or leave it until the document is
   * free; either way each event is delivered once, and a realm that has
   * been told to unload is sent none.
   */
  async function busyBeforeTheUnload(opts: HarnessOpts = {}): Promise<boolean> {
    await running(opts)
    holdDocument()
    await wait(slow.idleMs + 150)
    return sent(h, 0, 'unload').length > 0
  }

  it('delivers it once when the document is held as the unload begins and freed during the drain', async () => {
    const unloading = await busyBeforeTheUnload()
    emitAndPump(h, 'document_changed', 1)
    await flush(40)
    if (unloading) expect(eventsSent(h, 0)).toEqual([])
    freeDocument()
    await flush(40)
    release.open()
    await until(() => expect(seen).toEqual(['document_changed:1']))
    await wait(60)
    expect(seen).toEqual(['document_changed:1'])
    expect(delivered()).toEqual(['document_changed:1'])
  })

  it('delivers it once when the document stays held until after the drain has ended', async () => {
    const unloading = await busyBeforeTheUnload({ timings: { ...slow, drainMs: 250 } })
    emitAndPump(h, 'document_changed', 1)
    await flush(40)
    if (unloading) expect(eventsSent(h, 0)).toEqual([])
    // Past the drain time: the old realm is gone by now if it was unloading.
    await wait(450)
    freeDocument()
    await until(() => expect(seen).toEqual(['document_changed:1']))
    await wait(60)
    expect(seen).toEqual(['document_changed:1'])
    expect(delivered()).toEqual(['document_changed:1'])
  })

  it('delivers each once, in order, one while the document is held and one after it is freed, all during the drain', async () => {
    const unloading = await busyBeforeTheUnload()
    emitAndPump(h, 'document_changed', 1)
    await flush(40)
    freeDocument()
    await flush(60)
    emitAndPump(h, 'document_changed', 2)
    await flush(40)
    if (unloading) expect(eventsSent(h, 0)).toEqual([])
    release.open()
    await until(() => expect(seen).toHaveLength(2))
    await wait(60)
    expect(seen).toEqual(['document_changed:1', 'document_changed:2'])
    expect(delivered()).toEqual(['document_changed:1', 'document_changed:2'])
  })

  // Only `contributes.events` names, with `on_event`, start a plugin or are
  // listened for while it does not run.

  it('does not start a plugin without on_event again for an event during the drain', async () => {
    await running({ list: listed({}, { ...onEvent(), activation: ['on_command'] }) })
    await draining()
    emitAndPump(h, 'document_changed', 1)
    await flush(40)
    release.open()
    await until(() => expect(h.realms[0].channel.remove).toHaveBeenCalled())
    await wait(80)
    expect(h.realms).toHaveLength(1)
    expect(h.host.listening()).toEqual([])
    expect(pluginConns(h)).toEqual([])
    // It was not kept for a later start either.
    await call(h, `${ID}.greet`)
    await flush(40)
    expect(eventsSent(h, 1)).toEqual([])
  })

  for (const busy of [false, true]) {
    it(`neither starts the plugin for nor keeps an event its manifest does not list${busy ? ', with the document held' : ''}`, async () => {
      const opts: HarnessOpts = { list: listed({ grant: ['model.read', 'view'] }, onEvent()) }
      if (busy) await busyBeforeTheUnload(opts)
      else {
        await running(opts)
        await draining()
      }
      emitAndPump(h, 'selection_changed', 1)
      await flush(40)
      if (busy) freeDocument()
      release.open()
      await until(() => expect(h.host.listening()).toEqual([ID]))
      await wait(80)
      expect(h.realms).toHaveLength(1)
      expect(h.scene.conns.get(pluginConns(h)[0])?.subscriptions).toEqual(new Set(['document_changed']))
      await call(h, `${ID}.greet`)
      await flush(40)
      expect(eventsSent(h, 1)).toEqual([])
    })
  }

  it('hands the new realm the listed event only, when an unlisted one came during the drain too', async () => {
    await running({ list: listed({ grant: ['model.read', 'view'] }, onEvent()) })
    await draining()
    emitAndPump(h, 'selection_changed', 1)
    emitAndPump(h, 'document_changed', 2)
    release.open()
    await until(() => expect(h.realms).toHaveLength(2))
    await until(() => expect(eventsSent(h, 1)).toEqual(['document_changed:2']))
    await wait(60)
    expect(eventsSent(h, 1)).toEqual(['document_changed:2'])
    expect(seen.filter((e) => e.startsWith('document_changed'))).toEqual(['document_changed:2'])
  })

  it('drops the event, starts nothing and leaves no connection when the plugin is turned off during the drain', async () => {
    await running()
    await draining()
    emitAndPump(h, 'document_changed', 1)
    await flush(40)
    h.list = listed({ enabled: false }, onEvent())
    await h.host.sync()
    release.open()
    await wait(80)
    expect(h.realms).toHaveLength(1)
    expect(h.host.listening()).toEqual([])
    expect(pluginConns(h)).toEqual([])
  })
})

describe('the plugin host, an event after an idle-unloaded realm has gone, while the document is held', () => {
  let h: Harness
  let seen: string[]
  beforeEach((ctx) => {
    requiresPreview(ctx, 'plugins')
    setBusy(null)
    seen = []
  })
  afterEach(() => {
    h?.host.dispose()
    h?.scene.compounds.splice(0)
    setBusy(null)
  })

  /** Records what it hears; never answers the unload, so the drain time
   *  ends it. */
  const recording: Main = (hew) => {
    hew.commands.handle('greet', () => 'hi')
    hew.events.on('document_changed', (p) => seen.push(`document_changed:${(p as { n: number }).n}`))
    hew.lifecycle.on('unload', () => new Promise<void>(() => {}))
  }
  const wait = (ms: number): Promise<void> => new Promise((r) => setTimeout(r, ms))
  const until = (check: () => void): Promise<void> => vi.waitFor(check, { timeout: 3_000, interval: 5 })

  /** Runs the plugin, holds the document, and waits until its realm has
   *  unloaded and gone with the document still held. */
  async function goneWhileHeld(): Promise<void> {
    h = harness({ list: listed({}, onEvent()), main: recording, timings: { pingMs: 10, idleMs: 150, drainMs: 200, eventStartMs: 20 } })
    await h.host.sync()
    await call(h, `${ID}.greet`)
    await flush(20)
    h.scene.compounds.push({ kernel: 1n, forward: 999 })
    setBusy({ plugin: 'someone.else', pluginName: null, label: null, startedAt: 0, cancel: () => {} })
    await until(() => expect(sent(h, 0, 'unload')).toEqual([{ t: 'unload', reason: 'idle' }]))
    await until(() => expect(h.realms[0].channel.remove).toHaveBeenCalled())
    await flush(20)
    // Nothing has taken its events over yet: the listener waits for the
    // document, and no new realm was started.
    expect(h.host.listening()).toEqual([])
    expect(h.realms).toHaveLength(1)
  }
  const free = (): void => {
    h.scene.compounds.splice(0)
    setBusy(null)
  }

  it('keeps a connection subscribed for it, and delivers it once when the document is freed', async () => {
    await goneWhileHeld()
    expect(pluginConns(h).some((c) => h.scene.conns.get(c)?.subscriptions.has('document_changed') === true)).toBe(true)
    emitAndPump(h, 'document_changed', 1)
    await flush(40)
    free()
    await until(() => expect(seen).toEqual(['document_changed:1']))
    await wait(60)
    expect(seen).toEqual(['document_changed:1'])
    expect(eventsSent(h, 0)).toEqual([])
    expect(h.realms).toHaveLength(2)
    expect(h.host.listening()).toEqual([])
    expect(pluginConns(h)).toHaveLength(1)
  })

  it('delivers each once, in order, one while held and one after the document is freed', async () => {
    await goneWhileHeld()
    emitAndPump(h, 'document_changed', 1)
    await flush(40)
    free()
    emitAndPump(h, 'document_changed', 2)
    await until(() => expect(seen).toHaveLength(2))
    emitAndPump(h, 'document_changed', 3)
    await until(() => expect(seen).toHaveLength(3))
    await wait(60)
    expect(seen).toEqual(['document_changed:1', 'document_changed:2', 'document_changed:3'])
    expect(h.realms).toHaveLength(2)
    expect(pluginConns(h)).toHaveLength(1)
  })

  it('closes the kept connection once the listener subscribes, with nothing to deliver', async () => {
    await goneWhileHeld()
    free()
    await until(() => expect(h.host.listening()).toEqual([ID]))
    expect(pluginConns(h)).toHaveLength(1)
    expect(h.scene.conns.get(pluginConns(h)[0])?.subscriptions).toEqual(new Set(['document_changed']))
    emitAndPump(h, 'document_changed', 1)
    await until(() => expect(seen).toEqual(['document_changed:1']))
    await wait(60)
    expect(seen).toEqual(['document_changed:1'])
  })
})

describe('the plugin host, a grant widened while the plugin runs', () => {
  let h: Harness
  beforeEach((ctx) => {
    requiresPreview(ctx, 'plugins')
    setBusy(null)
  })
  afterEach(() => h?.host.dispose())

  it('applies a grant that only adds optional permissions in place: same realm, same connection, the realm told', async () => {
    let hew!: Hew
    const grants: unknown[] = []
    h = harness({
      list: listed({ optional_granted: [] }, { optionalPermissions: ['model.write', 'view'] }),
      main: (api) => {
        hew = api
        api.commands.handle('greet', () => 'hi')
        api.lifecycle.on('grant', (g) => grants.push(g))
      },
    })
    await h.host.sync()
    await call(h, `${ID}.greet`)
    const conn = pluginConns(h)[0]
    h.list = listed({ optional_granted: ['view'] }, { optionalPermissions: ['model.write', 'view'] })
    await h.host.sync()
    await flush(20)
    expect(h.realms).toHaveLength(1)
    expect(sent(h, 0, 'unload')).toEqual([])
    expect(h.scene.api_connection_set_grant).toHaveBeenCalledTimes(1)
    expect(h.scene.api_connection_set_grant.mock.calls[0][0]).toBe(conn)
    expect(h.scene.conns.get(conn)?.permissions).toEqual(['model.read', 'view'])
    const message = sent(h, 0, 'grant')
    expect(message).toHaveLength(1)
    expect(JSON.parse((message[0] as { grant: string }).grant)).toMatchObject({ permissions: ['model.read', 'view'], plugin: ID })
    expect(h.scene.states).toContainEqual([ID, 'grant_changed', undefined])
    expect(hew.plugin?.grant).toMatchObject({ permissions: ['model.read', 'view'] })
    expect(grants).toHaveLength(1)
    expect(h.host.states()[ID]).toBe('activated')
  })

  it('reloads for anything else: a taken-back permission, a required one, a new version', async () => {
    for (const next of [{ optional_granted: [] }, { grant: ['model.read', 'view'] }, { version: '0.2.0' }] as Partial<Installed>[]) {
      h = harness({ list: listed({ optional_granted: ['model.write'] }) })
      await h.host.sync()
      await call(h, `${ID}.greet`)
      h.list = listed({ optional_granted: ['model.write'], ...next })
      await h.host.sync()
      expect(sent(h, 0, 'unload'), JSON.stringify(next)).toEqual([{ t: 'unload', reason: 'reload' }])
      expect(sent(h, 0, 'grant')).toEqual([])
      expect(h.scene.api_connection_set_grant).not.toHaveBeenCalled()
      h.host.dispose()
    }
  })

  it('applies a widening that comes while the plugin starts once it is ready', async () => {
    h = harness({
      list: listed({ optional_granted: [] }),
      // The grant was built; the realm is not ready yet.
      beforeOpen: async () => {
        h.list = listed({ optional_granted: ['view'] })
        await h.host.sync()
      },
    })
    await h.host.sync()
    await call(h, `${ID}.greet`)
    expect(h.grantCalls[0][2]).toBe('["model.read"]')
    // Started with what the record held when the start read it, then told.
    await vi.waitFor(() => expect(sent(h, 0, 'grant')).toHaveLength(1))
    expect(h.scene.conns.get(pluginConns(h)[0])?.permissions).toEqual(['model.read', 'view'])
    expect(h.realms).toHaveLength(1)
  })

  it('the runtime asks again for events its old grant refused, and they arrive', async () => {
    const seen: unknown[] = []
    h = harness({
      list: listed({ optional_granted: [] }),
      main: (api) => {
        api.commands.handle('greet', () => 'hi')
        api.events.on('selection_changed', (p) => seen.push(p))
      },
    })
    await h.host.sync()
    await call(h, `${ID}.greet`)
    await flush(40)
    const conn = pluginConns(h)[0]
    expect(h.scene.conns.get(conn)?.subscriptions.has('selection_changed')).toBe(false)
    h.list = listed({ optional_granted: ['view'] })
    await h.host.sync()
    await vi.waitFor(() => expect(h.scene.conns.get(conn)?.subscriptions.has('selection_changed')).toBe(true))
    emitAndPump(h, 'selection_changed', 7)
    await vi.waitFor(() => expect(seen).toEqual([{ n: 7 }]))
  })
})

describe('the plugin host, a plugin asking for permissions', () => {
  let h: Harness
  beforeEach((ctx) => {
    requiresPreview(ctx, 'plugins')
    setBusy(null)
  })
  afterEach(() => {
    h?.host.dispose()
    vi.useRealTimers()
  })

  type Asked = { result?: { granted: string[] }; error?: { code: number; data?: { refusal?: string; detail?: { permissions?: string[] } } } }
  /** The plugin's own request, from its realm, as the runtime sends it. */
  let ask: (params: unknown) => Promise<Asked>

  /** A decider that answers what `answer` says, after `wait`, and grants
   *  in the store when it says yes. */
  function decider(answer: () => 'granted' | 'declined', wait: Promise<void> = Promise.resolve()) {
    const asked: [string, string[]][] = []
    return {
      asked,
      grants: {
        async decide(id: string, add: string[]) {
          asked.push([id, add])
          await wait
          const outcome = answer()
          if (outcome === 'granted') {
            const row = h.list[0] as Extract<Listed, { kind: 'installed' }>
            h.list = [{ ...row, installed: { ...row.installed, optional_granted: [...row.installed.optional_granted, ...add] } }]
          }
          return outcome
        },
      },
    }
  }

  async function start(opts: Partial<HarnessOpts> & { optional_granted?: string[] } = {}): Promise<void> {
    h = harness({
      list: listed({ optional_granted: opts.optional_granted ?? [] }, { optionalPermissions: ['model.write', 'view', 'network:api.example.com'] }),
      main: (hew) => {
        hew.commands.handle('greet', () => 'hi')
        ask = async (params) => {
          try {
            return { result: (await hew.api.permissions.request(params as never)) as { granted: string[] } }
          } catch (e) {
            const err = e as { code: number; data?: NonNullable<Asked['error']>['data'] }
            return { error: { code: err.code, data: err.data } }
          }
        }
      },
      ...opts,
    })
    await h.host.sync()
    await call(h, `${ID}.greet`)
  }

  it('refuses in order: not on Shop, bad params, not requestable, no act by the person', async () => {
    const d = decider(() => 'granted')
    await start({ platform: 'shop', grants: d.grants })
    h.host.noteUserActivation(ID)
    expect((await ask({ nonsense: true })).error?.data?.refusal).toBe('not_available_in_shop')
    h.host.dispose()
    await start({ grants: d.grants })
    expect((await ask({ permissions: [] })).error?.code).toBe(-32602)
    expect((await ask({ permissions: ['view'], extra: 1 })).error?.code).toBe(-32602)
    const notRequestable = await ask({ permissions: ['view', 'files'] })
    expect(notRequestable.error?.data?.refusal).toBe('permission_not_requestable')
    expect(notRequestable.error?.data?.detail?.permissions).toEqual(['files'])
    expect((await ask({ permissions: ['view'] })).error?.data?.refusal).toBe('no_user_activation')
    expect(d.asked).toEqual([])
  })

  it('a person granting answers with the names now held, applied to the running realm first', async () => {
    const d = decider(() => 'granted')
    await start({ grants: d.grants })
    h.host.noteUserActivation(ID)
    const answer = await ask({ permissions: ['view'], reason: 'To follow your selection.' })
    expect(answer.result).toEqual({ granted: ['view'] })
    expect(d.asked).toEqual([[ID, ['view']]])
    expect(sent(h, 0, 'grant')).toHaveLength(1)
    expect(h.scene.conns.get(pluginConns(h)[0])?.permissions).toEqual(['model.read', 'view'])
    expect(h.realms).toHaveLength(1)
  })

  it('a grant whose store read fails once reads the store again, answers the names granted, and closes the request', async () => {
    const d = decider(() => 'granted')
    let failNext = false
    const grants: NonNullable<HostEnv['grants']> = {
      async decide(id, add) {
        const outcome = await d.grants.decide(id, add)
        failNext = true
        return outcome
      },
    }
    await start({ grants })
    const read = h.env.store.list
    h.env.store.list = async () => {
      if (failNext) {
        failNext = false
        throw new PluginError('io', 'the disk is busy')
      }
      return read()
    }
    h.host.noteUserActivation(ID)
    expect((await ask({ permissions: ['view'] })).result).toEqual({ granted: ['view'] })
    expect(h.logs.some((l) => l.includes('could not be read'))).toBe(true)
    expect(sent(h, 0, 'grant')).toHaveLength(1)
    // The request closed: another may be made.
    h.host.noteUserActivation(ID)
    expect((await ask({ permissions: ['model.write'] })).result).toEqual({ granted: ['model.write'] })
  })

  it('the act by the person is spent by one request and lasts only a few seconds', async () => {
    const d = decider(() => 'granted')
    await start({ grants: d.grants, timings: { activationMs: 50 } })
    h.host.noteUserActivation(ID)
    await new Promise((r) => setTimeout(r, 80))
    expect((await ask({ permissions: ['view'] })).error?.data?.refusal).toBe('no_user_activation')
    h.host.noteUserActivation(ID)
    expect((await ask({ permissions: ['view'] })).result).toEqual({ granted: ['view'] })
    expect((await ask({ permissions: ['model.write'] })).error?.data?.refusal).toBe('no_user_activation')
    // An act for another plugin does not count.
    h.host.noteUserActivation('com.example.other')
    expect((await ask({ permissions: ['model.write'] })).error?.data?.refusal).toBe('no_user_activation')
  })

  it('names already held are granted without asking, and need no act', async () => {
    const d = decider(() => 'declined')
    await start({ grants: d.grants, optional_granted: ['view'] })
    expect((await ask({ permissions: ['view'] })).result).toEqual({ granted: ['view'] })
    expect(d.asked).toEqual([])
  })

  it('a no is refused request_declined, and so is every request for a minute after', async () => {
    const d = decider(() => 'declined')
    await start({ grants: d.grants, timings: { declineMs: 100 } })
    h.host.noteUserActivation(ID)
    expect((await ask({ permissions: ['view'] })).error?.data?.refusal).toBe('request_declined')
    h.host.noteUserActivation(ID)
    expect((await ask({ permissions: ['view'] })).error?.data?.refusal).toBe('request_declined')
    expect(d.asked).toHaveLength(1)
    await new Promise((r) => setTimeout(r, 120))
    h.host.noteUserActivation(ID)
    expect((await ask({ permissions: ['view'] })).error?.data?.refusal).toBe('request_declined')
    expect(d.asked).toHaveLength(2)
  })

  it('one request at a time: a second while the first waits is request_pending', async () => {
    const wait = gate()
    const d = decider(() => 'granted', wait.promise)
    await start({ grants: d.grants })
    h.host.noteUserActivation(ID)
    const first = ask({ permissions: ['view'] })
    await vi.waitFor(() => expect(d.asked).toHaveLength(1))
    h.host.noteUserActivation(ID)
    expect((await ask({ permissions: ['model.write'] })).error?.data?.refusal).toBe('request_pending')
    wait.open()
    expect((await first).result).toEqual({ granted: ['view'] })
  })

  it("is not answered for anyone but the plugin's own realm", async () => {
    const d = decider(() => 'granted')
    await start({ grants: d.grants })
    h.host.noteUserActivation(ID)
    const reply = await call(h, 'hew.permissions.request', { permissions: ['view'] })
    expect(reply.error?.data?.refusal).toBe('host_capability_missing')
    expect(d.asked).toEqual([])
  })

  it('stops the clock of the command it was asked in while the person decides', async () => {
    const wait = gate()
    const d = decider(() => 'granted', wait.promise)
    let hewApi!: Hew
    h = harness({
      list: listed({ optional_granted: [] }, { optionalPermissions: ['view'], contributes: { commands: [{ id: 'greet', class: 'read_only', summary: 'Greets.', timeout_ms: 1_000 }] } }),
      grants: d.grants,
      main: (hew) => {
        hewApi = hew
        hew.commands.handle('greet', async (p) => {
          if ((p as { ask?: boolean }).ask !== true) return 'running'
          return (await hew.api.permissions.request({ permissions: ['view'] })) as { granted: string[] }
        })
      },
    })
    await h.host.sync()
    // Started first: the person's act counts only for a running plugin.
    await call(h, `${ID}.greet`)
    h.host.noteUserActivation(ID)
    const reply = call(h, `${ID}.greet`, { ask: true })
    await vi.waitFor(() => expect(d.asked).toHaveLength(1))
    await new Promise((r) => setTimeout(r, 1_300))
    expect(h.host.states()[ID]).toBe('activated')
    wait.open()
    expect((await reply).result).toEqual({ granted: ['view'] })
    expect(hewApi.plugin).not.toBeNull()
  })

  it('refuses a request nobody answers in time, and the clock runs again', async () => {
    const d = decider(() => 'granted', new Promise(() => {}))
    h = harness({
      list: listed({ optional_granted: [] }, { optionalPermissions: ['view'], contributes: { commands: [{ id: 'greet', class: 'read_only', summary: 'Greets.', timeout_ms: 1_000 }] } }),
      grants: d.grants,
      timings: { decisionMs: 100 },
      main: (hew) => {
        hew.commands.handle('greet', async (p) => {
          if ((p as { ask?: boolean }).ask !== true) return 'running'
          try {
            await hew.api.permissions.request({ permissions: ['view'] })
            return 'granted'
          } catch (e) {
            return (e as { refusal?: { refusal?: string } }).refusal?.refusal ?? 'refused'
          }
        })
      },
    })
    await h.host.sync()
    await call(h, `${ID}.greet`)
    h.host.noteUserActivation(ID)
    expect((await call(h, `${ID}.greet`, { ask: true })).result).toBe('request_declined')
  })

  /** A decider that never answers by itself and keeps what it was handed. */
  function waiting() {
    const signals: (AbortSignal | undefined)[] = []
    const answers: ((outcome: 'granted' | 'declined') => void)[] = []
    const grants: NonNullable<HostEnv['grants']> = {
      decide(_id: string, _add: string[], signal?: AbortSignal) {
        signals.push(signal)
        return new Promise((resolve) => answers.push(resolve))
      },
    }
    return { grants, signals, answers }
  }

  it('cancels the question when nobody answered in time, and not before', async () => {
    const d = waiting()
    await start({ grants: d.grants, timings: { decisionMs: 200 } })
    h.host.noteUserActivation(ID)
    const reply = ask({ permissions: ['view'] })
    await vi.waitFor(() => expect(d.signals).toHaveLength(1))
    expect(d.signals[0]).toBeInstanceOf(AbortSignal)
    expect(d.signals[0]!.aborted).toBe(false)
    expect((await reply).error?.data?.refusal).toBe('request_declined')
    expect(d.signals[0]!.aborted).toBe(true)
  })

  it('a no that arrives after the timeout starts no minute of refusals, and the next question has its own signal', async () => {
    const d = waiting()
    await start({ grants: d.grants, timings: { decisionMs: 100 } })
    h.host.noteUserActivation(ID)
    expect((await ask({ permissions: ['view'] })).error?.data?.refusal).toBe('request_declined')
    d.answers[0]('declined')
    await flush(20)
    h.host.noteUserActivation(ID)
    const second = ask({ permissions: ['view'] })
    await vi.waitFor(() => expect(d.signals).toHaveLength(2))
    expect(d.signals[1]).not.toBe(d.signals[0])
    expect(d.signals[1]?.aborted).toBe(false)
    await second
  })

  it('cancels the question when the plugin crashes while the person decides', async () => {
    const d = waiting()
    await start({ grants: d.grants })
    h.host.noteUserActivation(ID)
    void ask({ permissions: ['view'] })
    await vi.waitFor(() => expect(d.signals).toHaveLength(1))
    h.realms[0].send({ t: 'error', message: 'boom' })
    await vi.waitFor(() => expect(d.signals[0]?.aborted).toBe(true))
    expect(h.host.states()[ID]).toBe('crashed')
  })

  it('cancels the question when the plugin is reloaded while the person decides', async () => {
    const d = waiting()
    await start({ grants: d.grants })
    h.host.noteUserActivation(ID)
    void ask({ permissions: ['view'] })
    await vi.waitFor(() => expect(d.signals).toHaveLength(1))
    await h.host.reload(ID)
    expect(d.signals[0]?.aborted).toBe(true)
  })

  it('cancels the question when the host goes away', async () => {
    const d = waiting()
    await start({ grants: d.grants })
    h.host.noteUserActivation(ID)
    void ask({ permissions: ['view'] })
    await vi.waitFor(() => expect(d.signals).toHaveLength(1))
    h.host.dispose()
    expect(d.signals[0]?.aborted).toBe(true)
  })

  it("takes the web's sheet off the page at the timeout, and writes no grant", async () => {
    const row = () => h.list[0] as Extract<Listed, { kind: 'installed' }>
    const setGrant = vi.fn(async () => row().installed)
    webInstaller.current = {
      tier: 'web',
      list: async () => h.list,
      setGrant,
      grantLines: async () => ({ added: [{ name: 'view', text: 'Follow the view' }], warnings: [] }),
    }
    const sheet = () => document.querySelector('[role="dialog"]')
    try {
      await start({ grants: webGrantDecider, timings: { decisionMs: 1_500 } })
      h.host.noteUserActivation(ID)
      const reply = ask({ permissions: ['view'] })
      await vi.waitFor(() => expect(sheet()).not.toBeNull(), { timeout: 1_200, interval: 10 })
      expect((await reply).error?.data?.refusal).toBe('request_declined')
      await vi.waitFor(() => expect(sheet()).toBeNull())
      expect(setGrant).not.toHaveBeenCalled()
      expect(row().installed.optional_granted).toEqual([])
    } finally {
      // A sheet left open would block every later question in this file.
      const cancel = [...document.querySelectorAll<HTMLButtonElement>('[role="dialog"] button')].find((b) => b.textContent === 'Cancel')
      cancel?.click()
      webInstaller.current = null
    }
  })

  it('a decision that comes after the plugin stopped answers nobody and leaves nothing open', async () => {
    const wait = gate()
    const d = decider(() => 'granted', wait.promise)
    await start({ grants: d.grants })
    h.host.noteUserActivation(ID)
    void ask({ permissions: ['view'] })
    await vi.waitFor(() => expect(d.asked).toHaveLength(1))
    h.realms[0].send({ t: 'error', message: 'boom' })
    await flush(20)
    expect(h.host.states()[ID]).toBe('crashed')
    const before = h.realms[0].toRealm.length
    wait.open()
    await flush(60)
    expect(h.realms[0].toRealm.length).toBe(before)
    expect(pluginConns(h)).toEqual([])
  })
})

describe('the plugin host, a permission taken back from a running plugin', () => {
  let h: Harness
  beforeEach((ctx) => {
    requiresPreview(ctx, 'plugins')
    setBusy(null)
  })
  afterEach(() => {
    h?.host.dispose()
    vi.useRealTimers()
  })

  const before: Partial<Installed> = { grant: ['model.read', 'view'], optional_granted: ['model.write'] }
  const takeBacks: [string, Partial<Installed>, string[]][] = [
    ['an optional permission', { optional_granted: [] }, ['model.read', 'view']],
    ['a required permission', { grant: ['model.read'] }, ['model.read', 'model.write']],
    ['one permission while another is added', { optional_granted: ['documents.save'] }, ['model.read', 'view', 'documents.save']],
  ]

  /** Not running again under the old grant: one connection of the plugin's,
   *  holding exactly `names`. */
  const holdsOnly = (h: Harness, names: string[]): void => {
    const conns = pluginConns(h)
    expect(conns).toHaveLength(1)
    expect(h.scene.conns.get(conns[0])?.permissions).toEqual(names)
  }

  it.each(takeBacks)('restarts it at once on losing %s', async (_name, next, names) => {
    h = harness({ list: listed(before) })
    await h.host.sync()
    await call(h, `${ID}.greet`)
    const [oldConn] = pluginConns(h)
    h.list = listed({ ...before, ...next })
    h.changed()
    // No command is called: the restart is the host's own.
    await vi.waitFor(() => expect(h.realms).toHaveLength(2))
    await vi.waitFor(() => expect(h.host.states()[ID]).toBe('activated'))
    expect(sent(h, 0, 'unload')).toEqual([{ t: 'unload', reason: 'reload' }])
    expect(h.realms[0].channel.remove).toHaveBeenCalled()
    expect(h.scene.conns.has(oldConn)).toBe(false)
    holdsOnly(h, names)
    // The old realm never has its grant changed under it.
    expect(sent(h, 0, 'grant')).toEqual([])
    expect(h.scene.api_connection_set_grant).not.toHaveBeenCalled()
    expect(h.toasts).toEqual([])
    expect((await call(h, `${ID}.greet`)).result).toEqual({ greeting: 'Hello, Hew!' })
    // A repeat notice restarts nothing.
    h.changed()
    await flush(60)
    expect(h.realms).toHaveLength(2)
  })

  const sources: Installed['source'][] = [
    { kind: 'file', name: 'hello.hewplugin' },
    { kind: 'url', url: 'https://example.com/hello.hewplugin' },
    { kind: 'git', url: 'https://example.com/hello.git', reference: 'main' },
    { kind: 'index', id: 'main', url: 'https://example.com/index.json' },
    { kind: 'dir', path: '/home/me/hello' },
  ]

  it.each(sources)('restarts it whatever it was installed from: $kind', async (source) => {
    h = harness({ list: listed({ source }), devMode: async () => true })
    await h.host.sync()
    await call(h, `${ID}.greet`)
    h.list = listed({ source, optional_granted: [] })
    await h.host.sync()
    await vi.waitFor(() => expect(h.realms).toHaveLength(2))
    await vi.waitFor(() => expect(h.host.states()[ID]).toBe('activated'))
    holdsOnly(h, ['model.read'])
  })

  it('answers the command it was serving unavailable, and restarts', async () => {
    h = harness({ main: (hew) => hew.commands.handle('greet', () => new Promise(() => {})) })
    await h.host.sync()
    const reply = call(h, `${ID}.greet`)
    await vi.waitFor(() => expect(h.host.states()[ID]).toBe('activated'))
    await flush(60)
    h.list = listed({ optional_granted: [] })
    h.changed()
    expect((await reply).error?.data?.refusal).toBe('plugin_unavailable')
    await vi.waitFor(() => expect(h.realms).toHaveLength(2))
    await vi.waitFor(() => expect(h.host.states()[ID]).toBe('activated'))
    holdsOnly(h, ['model.read'])
    expect(h.scene.compounds).toEqual([])
  })

  it('restarts one that is still starting, under the narrower grant', async () => {
    let taken = false
    h = harness({
      // The first start has built its grant; the realm is not open yet.
      beforeOpen: async () => {
        if (taken) return
        taken = true
        h.list = listed({ optional_granted: [] })
        await h.host.sync()
      },
    })
    await h.host.sync()
    await call(h, `${ID}.greet`)
    await vi.waitFor(() => expect(h.host.states()[ID]).toBe('activated'))
    await flush(60)
    holdsOnly(h, ['model.read'])
    expect(h.grantCalls.map(([, , names]) => names)).toEqual(['["model.read","model.write"]', '["model.read"]'])
  })

  it('ends with the latest grant when more is taken back while it restarts', async () => {
    h = harness({ list: listed(before) })
    await h.host.sync()
    await call(h, `${ID}.greet`)
    h.list = listed({ ...before, optional_granted: [] })
    await h.host.sync()
    h.list = listed({ grant: ['model.read'], optional_granted: [] })
    await h.host.sync()
    await vi.waitFor(() => expect(h.host.states()[ID]).toBe('activated'))
    await flush(60)
    holdsOnly(h, ['model.read'])
    expect(h.toasts).toEqual([])
  })

  it('restarts one that starts with Hew once, not twice', async () => {
    h = harness({ list: listed({ startup_allowed: true }, { activation: ['on_startup', 'on_command'] }) })
    await h.host.sync()
    await vi.waitFor(() => expect(h.host.states()[ID]).toBe('activated'))
    h.list = listed({ startup_allowed: true, optional_granted: [] }, { activation: ['on_startup', 'on_command'] })
    await h.host.sync()
    await vi.waitFor(() => expect(h.realms).toHaveLength(2))
    await vi.waitFor(() => expect(h.host.states()[ID]).toBe('activated'))
    await flush(60)
    expect(h.realms).toHaveLength(2)
    holdsOnly(h, ['model.read'])
  })
})

describe('the plugin host, a grant change to a plugin that is not running', () => {
  let h: Harness
  beforeEach((ctx) => {
    requiresPreview(ctx, 'plugins')
    setBusy(null)
  })
  afterEach(() => {
    h?.host.dispose()
    vi.useRealTimers()
  })

  const before: Partial<Installed> = { grant: ['model.read', 'view'], optional_granted: ['model.write'] }
  const changes: [string, Partial<Installed>][] = [
    ['an optional permission added', { optional_granted: ['model.write', 'documents.save'] }],
    ['a required permission added', { grant: ['model.read', 'view', 'documents.save'] }],
    ['an optional permission taken back', { optional_granted: [] }],
    ['a required permission taken back', { grant: ['model.read'] }],
    ['one permission swapped for another', { optional_granted: ['documents.save'] }],
  ]
  const startup = { activation: ['on_startup', 'on_command'] }
  const kinds: [string, Partial<Installed>, Partial<Record<string, unknown>>][] = [
    ['started by a command', {}, {}],
    ['started with Hew', { startup_allowed: true }, startup],
    ['a folder', { source: { kind: 'dir', path: '/home/me/hello' } }, {}],
  ]

  /** Starts the plugin and makes it stop with an error. */
  async function crashed(inst: Partial<Installed>, man: Partial<Record<string, unknown>>): Promise<void> {
    h = harness({ list: listed(inst, man), devMode: async () => true })
    await h.host.sync()
    await call(h, `${ID}.greet`)
    h.realms[0].send({ t: 'error', message: 'boom' })
    await vi.waitFor(() => expect(h.host.states()[ID]).toBe('crashed'))
  }

  /** Stopped as it was: nothing started, registered or connected since. */
  async function staysCrashed(): Promise<void> {
    await flush(100)
    expect(h.host.states()).toEqual({ [ID]: 'crashed' })
    expect(h.realms).toHaveLength(1)
    expect(h.scene.registered.has(ID)).toBe(false)
    expect(pluginConns(h)).toEqual([])
    expect(h.scene.states.at(-1)?.slice(0, 2)).toEqual([ID, 'crashed'])
    expect(h.toasts).toHaveLength(1)
    expect(await h.host.serve(forward(), new AbortController().signal)).toEqual({ failed: 'unavailable' })
    await flush(60)
    expect(h.realms).toHaveLength(1)
  }

  describe.each(kinds)('a crashed plugin, %s', (_kind, source, man) => {
    it.each(changes)('stays crashed after %s', async (_name, next) => {
      const inst = { ...before, ...source }
      await crashed(inst, man)
      h.list = listed({ ...inst, ...next }, man)
      h.changed()
      await h.host.sync()
      await staysCrashed()
    })
  })

  it('stays crashed through one grant change after another, and runs again once turned off and on', async () => {
    const man = startup
    const inst = { ...before, startup_allowed: true }
    await crashed(inst, man)
    for (const [, next] of changes) {
      h.list = listed({ ...inst, ...next }, man)
      await h.host.sync()
      await staysCrashed()
    }
    h.list = listed({ ...inst, enabled: false }, man)
    await h.host.sync()
    h.list = listed({ ...inst, optional_granted: [] }, man)
    await h.host.sync()
    await vi.waitFor(() => expect(h.host.states()[ID]).toBe('activated'))
    expect(h.scene.registered.has(ID)).toBe(true)
    expect(h.realms).toHaveLength(2)
  })

  it('a crashed folder plugin kept stopped by a grant change still comes back when its folder is saved', async () => {
    const inst: Partial<Installed> = { ...before, source: { kind: 'dir', path: '/home/me/hello' } }
    await crashed(inst, {})
    h.list = listed({ ...inst, optional_granted: [] })
    await h.host.sync()
    await staysCrashed()
    h.devChanged({ id: ID, manifest_changed: false, reason: null, problem: null })
    await vi.waitFor(() => expect(h.host.states()[ID]).toBe('enabled'))
    expect(h.scene.registered.has(ID)).toBe(true)
    expect((await call(h, `${ID}.greet`)).result).toEqual({ greeting: 'Hello, Hew!' })
  })

  it.each([
    ['with a permission added', { optional_granted: ['model.write', 'documents.save'] }],
    ['with the same permissions', {}],
  ])('a crashed plugin installed again over the same version %s is rebuilt and runs', async (_name, next) => {
    await crashed(before, {})
    h.list = listed({ ...before, ...next, installed_at_ms: 999 })
    h.changed()
    await h.host.sync()
    await vi.waitFor(() => expect(h.host.states()[ID]).toBe('enabled'))
    expect(h.scene.registered.has(ID)).toBe(true)
    expect((await call(h, `${ID}.greet`)).result).toEqual({ greeting: 'Hello, Hew!' })
    expect(h.realms).toHaveLength(2)
  })

  it.each([
    ['folder_missing', 'folder_missing'],
    ['main_missing', 'package_path_invalid'],
  ])('does not start a startup plugin a failed start left blocked (%s), after a permission is taken back', async (reason, refusal) => {
    const inst: Partial<Installed> = { ...before, startup_allowed: true, source: { kind: 'dir', path: '/home/me/hello' } }
    let missing = true
    let reads = 0
    h = harness({
      list: listed(inst, startup),
      devMode: async () => true,
      readFile: async (id) => {
        reads++
        if (missing) throw new PluginError(refusal, 'gone')
        return new TextEncoder().encode(id).buffer as ArrayBuffer
      },
    })
    await h.host.sync()
    await vi.waitFor(() => expect(h.host.reasons()).toEqual({ [ID]: reason }))
    missing = false
    h.list = listed({ ...inst, optional_granted: [] }, startup)
    await h.host.sync()
    await flush(100)
    expect(h.host.states()).toEqual({ [ID]: 'blocked' })
    expect(h.realms).toHaveLength(0)
    expect(reads).toBe(1)
    // A saved folder still starts it, with the grant as it is now.
    h.devChanged({ id: ID, manifest_changed: false, reason: null, problem: null })
    await vi.waitFor(() => expect(h.host.states()[ID]).toBe('activated'))
    expect(h.grantCalls.at(-1)?.[2]).toBe(JSON.stringify(['model.read', 'view']))
  })

  it.each(changes)('does not start one that never ran, after %s', async (_name, next) => {
    h = harness({ list: listed(before) })
    await h.host.sync()
    h.list = listed({ ...before, ...next })
    await h.host.sync()
    await flush(100)
    expect(h.host.states()).toEqual({ [ID]: 'enabled' })
    expect(h.realms).toHaveLength(0)
    expect(pluginConns(h)).toEqual([])
  })

  it.each(changes)('does not start one unloaded for being idle, after %s', async (_name, next) => {
    h = harness({ list: listed(before), timings: { pingMs: 10, idleMs: 60, drainMs: 200 } })
    await h.host.sync()
    await call(h, `${ID}.greet`)
    await vi.waitFor(() => expect(h.scene.states.at(-1)).toEqual([ID, 'unloaded', 'idle']))
    await vi.waitFor(() => expect(h.host.states()[ID]).toBe('enabled'))
    h.list = listed({ ...before, ...next })
    await h.host.sync()
    await flush(100)
    expect(h.host.states()).toEqual({ [ID]: 'enabled' })
    expect(h.realms).toHaveLength(1)
    expect(pluginConns(h)).toEqual([])
  })
})

describe('the plugin host, starting a plugin on an event', () => {
  let h: Harness
  beforeEach((ctx) => {
    requiresPreview(ctx, 'plugins')
    setBusy(null)
  })
  afterEach(() => h?.host.dispose())

  /** A plugin that records the events it hears. */
  const recording = (seen: string[]): Main => (hew) => {
    hew.commands.handle('greet', () => 'hi')
    hew.events.on('document_changed', (p) => seen.push(`document_changed:${(p as { n: number }).n}`))
  }

  it('keeps a listener for a plugin that lists events, and none for one that does not', async () => {
    h = harness({ list: listed({}, onEvent()) })
    await h.host.sync()
    await vi.waitFor(() => expect(h.host.listening()).toEqual([ID]))
    const [conn] = pluginConns(h)
    const methods = h.scene.api_dispatch.mock.calls.filter(([c]) => c === conn).map(([, f]) => (JSON.parse(f) as { method: string }).method)
    expect(methods).toEqual(['hew.meta.hello', 'hew.doc.attach', 'hew.event.subscribe'])
    expect(h.realms).toHaveLength(0)
    h.host.dispose()
    h = harness()
    await h.host.sync()
    await flush(20)
    expect(h.host.listening()).toEqual([])
    expect(pluginConns(h)).toEqual([])
  })

  it('starts the plugin on the first event, hands it the event, and closes the listener', async () => {
    const seen: string[] = []
    h = harness({ list: listed({}, onEvent()), main: recording(seen) })
    await h.host.sync()
    await vi.waitFor(() => expect(h.host.listening()).toEqual([ID]))
    emitAndPump(h, 'document_changed', 1)
    await vi.waitFor(() => expect(h.host.states()[ID]).toBe('activated'))
    expect((h.realms[0].toRealm[0] as { activation: string }).activation).toBe('event')
    await vi.waitFor(() => expect(seen).toEqual(['document_changed:1']))
    expect(h.host.listening()).toEqual([])
    expect(pluginConns(h)).toHaveLength(1)
  })

  it('loses no event and delivers none twice across the handover', async () => {
    const seen: string[] = []
    let duringOpen = (): void => {}
    h = harness({ list: listed({}, onEvent()), main: recording(seen), beforeOpen: async () => duringOpen() })
    await h.host.sync()
    await vi.waitFor(() => expect(h.host.listening()).toEqual([ID]))
    // 1 starts it; 2 comes before the handover (to the listener); 3 after
    // the handover and before the realm is ready (on its own connection);
    // 4 once it runs.
    duringOpen = () => emitAndPump(h, 'document_changed', 3)
    emitAndPump(h, 'document_changed', 1)
    emitAndPump(h, 'document_changed', 2)
    await vi.waitFor(() => expect(h.host.states()[ID]).toBe('activated'))
    emitAndPump(h, 'document_changed', 4)
    await vi.waitFor(() => expect(seen).toHaveLength(4))
    await flush(40)
    expect(seen).toEqual(['document_changed:1', 'document_changed:2', 'document_changed:3', 'document_changed:4'])
    expect(eventsSent(h, 0)).toEqual(['document_changed:1', 'document_changed:2', 'document_changed:3', 'document_changed:4'])
    expect(pluginConns(h)).toHaveLength(1)
  })

  it('holds at most 64 events while the plugin starts, the newest, and logs the rest once', async () => {
    const seen: string[] = []
    let duringOpen = (): void => {}
    h = harness({ list: listed({}, onEvent()), main: recording(seen), beforeOpen: async () => duringOpen() })
    await h.host.sync()
    await vi.waitFor(() => expect(h.host.listening()).toEqual([ID]))
    duringOpen = () => {
      for (let n = 2; n <= 70; n++) emitAndPump(h, 'document_changed', n)
    }
    emitAndPump(h, 'document_changed', 1)
    await vi.waitFor(() => expect(h.host.states()[ID]).toBe('activated'))
    await vi.waitFor(() => expect(seen).toHaveLength(64))
    expect(seen[0]).toBe('document_changed:7')
    expect(seen.at(-1)).toBe('document_changed:70')
    expect(h.logs.filter((l) => l.includes('were dropped'))).toEqual([expect.stringContaining('6 events')])
  })

  it('does not listen for events its grant cannot receive', async () => {
    h = harness({ list: listed({}, onEvent(['selection_changed'])) })
    await h.host.sync()
    await flush(40)
    expect(h.host.listening()).toEqual([])
    expect(pluginConns(h)).toEqual([])
  })

  it('one start for an event and a command that come together', async () => {
    h = harness({ list: listed({}, onEvent()) })
    await h.host.sync()
    await vi.waitFor(() => expect(h.host.listening()).toEqual([ID]))
    emitAndPump(h, 'document_changed', 1)
    const reply = call(h, `${ID}.greet`)
    expect((await reply).result).toEqual({ greeting: 'Hello, Hew!' })
    expect(h.realms).toHaveLength(1)
    expect(pluginConns(h)).toHaveLength(1)
  })

  it('a command start also closes the listener, subscribing the realm to its events', async () => {
    const seen: string[] = []
    h = harness({ list: listed({}, onEvent()), main: recording(seen) })
    await h.host.sync()
    await vi.waitFor(() => expect(h.host.listening()).toEqual([ID]))
    await call(h, `${ID}.greet`)
    expect(h.host.listening()).toEqual([])
    expect(pluginConns(h)).toHaveLength(1)
    emitAndPump(h, 'document_changed', 5)
    await vi.waitFor(() => expect(seen).toEqual(['document_changed:5']))
  })

  it('listens again after an idle unload, and leaves at least the least time between two event starts', async () => {
    const seen: string[] = []
    h = harness({ list: listed({}, onEvent()), main: recording(seen), timings: { pingMs: 10, idleMs: 40, drainMs: 100, eventStartMs: 400 } })
    await h.host.sync()
    await vi.waitFor(() => expect(h.host.listening()).toEqual([ID]))
    const first = Date.now()
    emitAndPump(h, 'document_changed', 1)
    // It starts, and (quiet) unloads again within a few pings.
    await vi.waitFor(() => expect(sent(h, 0, 'unload')).toEqual([{ t: 'unload', reason: 'idle' }]))
    await vi.waitFor(() => expect(h.host.states()[ID]).toBe('enabled'))
    await vi.waitFor(() => expect(h.host.listening()).toEqual([ID]))
    expect(pluginConns(h)).toHaveLength(1)
    emitAndPump(h, 'document_changed', 2)
    await flush(20)
    expect(h.realms).toHaveLength(1)
    await vi.waitFor(() => expect(h.realms).toHaveLength(2), { timeout: 2_000 })
    expect(Date.now() - first).toBeGreaterThanOrEqual(390)
    expect((h.realms[1].toRealm[0] as { activation: string }).activation).toBe('event')
    await vi.waitFor(() => expect(eventsSent(h, 1)).toEqual(['document_changed:2']))
  })

  it('waits twice as long after a start that failed', async () => {
    const reads: number[] = []
    let fail = true
    h = harness({
      list: listed({}, onEvent()),
      timings: { eventStartMs: 100, eventStartMaxMs: 1_000, startMs: 30 },
      readFile: async (id) => {
        reads.push(Date.now())
        // The document is held by a command that is not this plugin's, for
        // longer than the start may wait: the start fails, not as a crash.
        if (fail) h.scene.compounds.push({ kernel: 1n, forward: 999 })
        return new TextEncoder().encode(id).buffer as ArrayBuffer
      },
    })
    await h.host.sync()
    await vi.waitFor(() => expect(h.host.listening()).toEqual([ID]))
    emitAndPump(h, 'document_changed', 1)
    await vi.waitFor(() => expect(h.logs.some((l) => l.includes('did not start'))).toBe(true))
    expect(h.host.states()[ID]).toBe('enabled')
    fail = false
    h.scene.compounds.splice(0)
    setBusy(null)
    await vi.waitFor(() => expect(h.host.listening()).toEqual([ID]), { timeout: 2_000 })
    emitAndPump(h, 'document_changed', 2)
    await vi.waitFor(() => expect(reads).toHaveLength(2), { timeout: 2_000 })
    expect(reads[1] - reads[0]).toBeGreaterThanOrEqual(190)
    await vi.waitFor(() => expect(h.host.states()[ID]).toBe('activated'))
  })

  it('closes the listener when the plugin is turned off, stopped, blocked, uninstalled, or the window closes', async () => {
    const cases: [string, (h: Harness) => Promise<void>][] = [
      ['off', async (x) => { x.list = listed({ enabled: false }, onEvent()); await x.host.sync() }],
      ['uninstalled', async (x) => { x.list = []; await x.host.sync() }],
      ['blocked', async (x) => { x.list = listed({ needs_consent: true }, onEvent()); await x.host.sync() }],
      ['window closed', async (x) => x.host.dispose()],
    ]
    for (const [name, end] of cases) {
      h = harness({ list: listed({}, onEvent()) })
      await h.host.sync()
      await vi.waitFor(() => expect(h.host.listening()).toEqual([ID]))
      await end(h)
      await flush(40)
      expect(pluginConns(h), name).toEqual([])
      expect(h.host.listening(), name).toEqual([])
      h.host.dispose()
    }
    // Stopped: the plugin crashed, and no listener comes back for it.
    h = harness({ list: listed({}, onEvent()) })
    await h.host.sync()
    await vi.waitFor(() => expect(h.host.listening()).toEqual([ID]))
    emitAndPump(h, 'document_changed', 1)
    await vi.waitFor(() => expect(h.host.states()[ID]).toBe('activated'))
    h.realms[0].send({ t: 'error', message: 'boom' })
    await flush(40)
    expect(h.host.states()[ID]).toBe('crashed')
    expect(pluginConns(h)).toEqual([])
    expect(h.host.listening()).toEqual([])
  })

  it('a grant widened while the listener opens applies once it is ready: it listens for what the wider grant receives', async () => {
    const events = onEvent(['document_changed', 'selection_changed'])
    h = harness({ list: listed({ optional_granted: [] }, events), timings: { startMs: 30 } })
    // The document is held: the listener's opening calls wait.
    h.scene.compounds.push({ kernel: 1n, forward: 999 })
    await h.host.sync()
    await flush(20)
    expect(h.host.listening()).toEqual([])
    h.list = listed({ optional_granted: ['view'] }, events)
    await h.host.sync()
    h.scene.compounds.splice(0)
    await vi.waitFor(() => expect(h.host.listening()).toEqual([ID]))
    const [conn] = pluginConns(h)
    await vi.waitFor(() => expect(h.scene.conns.get(conn)?.subscriptions.has('selection_changed')).toBe(true))
    expect(h.scene.conns.get(conn)?.permissions).toEqual(['model.read', 'view'])
    emitAndPump(h, 'selection_changed', 1)
    await vi.waitFor(() => expect(h.host.states()[ID]).toBe('activated'))
  })

  it('a listener whose opening grant receives none of its events, widened while it opened, listens instead of closing', async () => {
    const events = onEvent(['selection_changed'])
    h = harness({ list: listed({ optional_granted: [] }, events), timings: { startMs: 30 } })
    h.scene.compounds.push({ kernel: 1n, forward: 999 })
    await h.host.sync()
    await flush(20)
    h.list = listed({ optional_granted: ['view'] }, events)
    await h.host.sync()
    h.scene.compounds.splice(0)
    await vi.waitFor(() => expect(h.host.listening()).toEqual([ID]))
    expect(h.scene.conns.get(pluginConns(h)[0])?.subscriptions.has('selection_changed')).toBe(true)
  })

  it('a start that takes over from a listener whose widened subscribe is still waiting subscribes the realm to what the wider grant receives', async () => {
    const events = onEvent(['document_changed', 'selection_changed'])
    h = harness({ list: listed({ optional_granted: [] }, events), timings: { startMs: 30 } })
    await h.host.sync()
    await vi.waitFor(() => expect(h.host.listening()).toEqual([ID]))
    const [listenerConn] = pluginConns(h)
    // The listener's widened subscribe is answered busy until let go.
    let holdWiden = true
    const real = h.scene.api_dispatch.getMockImplementation()!
    h.scene.api_dispatch.mockImplementation((conn: number, frame: string) => {
      const m = JSON.parse(frame) as { id?: unknown; method?: string }
      if (holdWiden && conn === listenerConn && m.method === 'hew.event.subscribe')
        return JSON.stringify({ jsonrpc: '2.0', id: m.id, error: { code: -32000, message: 'busy', data: { refusal: 'document_busy' } } })
      return real(conn, frame)
    })
    h.list = listed({ optional_granted: ['view'] }, events)
    await h.host.sync()
    await flush(20)
    expect(h.scene.conns.get(listenerConn)?.subscriptions.has('selection_changed')).toBe(false)
    emitAndPump(h, 'document_changed', 1)
    await vi.waitFor(() => expect(h.host.states()[ID]).toBe('activated'))
    holdWiden = false
    await new Promise((r) => setTimeout(r, 80))
    const [realmConn] = pluginConns(h)
    expect(realmConn).not.toBe(listenerConn)
    expect(h.scene.conns.get(realmConn)?.subscriptions.has('selection_changed')).toBe(true)
  })

  /** Answers `document_busy` to the listener's calls of `method` while
   *  `hold()` says so. The listener's connection is the plugin's only one
   *  when the first call is made. */
  function holdListener(method: string, hold: () => boolean): { conn: () => number | null } {
    let listenerConn: number | null = null
    const real = h.scene.api_dispatch.getMockImplementation()!
    h.scene.api_dispatch.mockImplementation((conn: number, frame: string) => {
      const m = JSON.parse(frame) as { id?: unknown; method?: string }
      if (listenerConn === null) listenerConn = pluginConns(h)[0] ?? null
      if (hold() && conn === listenerConn && m.method === method)
        return JSON.stringify({ jsonrpc: '2.0', id: m.id, error: { code: -32000, message: 'busy', data: { refusal: 'document_busy' } } })
      return real(conn, frame)
    })
    return { conn: () => listenerConn }
  }

  /** The `hew.event.subscribe` calls made on `conn`, by their events. */
  const subscribes = (conn: number): string[][] =>
    h.scene.api_dispatch.mock.calls
      .filter(([c, f]) => c === conn && (JSON.parse(f) as { method: string }).method === 'hew.event.subscribe')
      .map(([, f]) => (JSON.parse(f) as { params: { events: string[] } }).params.events)

  it('a start that takes over from a listener still opening subscribes the realm to its starting events, and each event comes once', async () => {
    h = harness({ list: listed({}, onEvent()), timings: { startMs: 30 } })
    let holding = true
    const held = holdListener('hew.meta.hello', () => holding)
    await h.host.sync()
    await flush(20)
    const listenerConn = held.conn()
    expect(listenerConn).not.toBeNull()
    expect(h.host.listening()).toEqual([])
    await call(h, `${ID}.greet`)
    holding = false
    await new Promise((r) => setTimeout(r, 80))
    const conns = pluginConns(h)
    expect(conns).toHaveLength(1)
    const [realmConn] = conns
    expect(realmConn).not.toBe(listenerConn)
    expect(subscribes(realmConn)).toEqual([['document_changed']])
    expect(h.scene.conns.get(realmConn)?.subscriptions.has('document_changed')).toBe(true)
    expect(h.host.listening()).toEqual([])
    emitAndPump(h, 'document_changed', 7)
    await vi.waitFor(() => expect(eventsSent(h, 0)).toEqual(['document_changed:7']))
    await flush(40)
    expect(eventsSent(h, 0)).toEqual(['document_changed:7'])
  })

  it('a start that takes over from a listener that receives none yet, its widened subscribe waiting, subscribes the realm to every starting event', async () => {
    const events = onEvent(['selection_changed'])
    h = harness({ list: listed({ optional_granted: [] }, events), timings: { startMs: 30 } })
    // The opening grant receives none: the listener is ready with no names
    // once the widened grant arrives while it opens, and its widened
    // subscribe is answered busy until let go.
    h.scene.compounds.push({ kernel: 1n, forward: 999 })
    let holding = false
    const held = holdListener('hew.event.subscribe', () => holding)
    await h.host.sync()
    await flush(20)
    h.list = listed({ optional_granted: ['view'] }, events)
    holding = true
    await h.host.sync()
    h.scene.compounds.splice(0)
    await flush(40)
    const listenerConn = held.conn()!
    expect(h.scene.conns.get(listenerConn)?.subscriptions.has('selection_changed') ?? false).toBe(false)
    await call(h, `${ID}.greet`)
    holding = false
    await new Promise((r) => setTimeout(r, 80))
    const [realmConn] = pluginConns(h)
    expect(pluginConns(h)).toHaveLength(1)
    expect(realmConn).not.toBe(listenerConn)
    expect(subscribes(realmConn)).toEqual([['selection_changed']])
    expect(h.scene.conns.get(realmConn)?.subscriptions.has('selection_changed')).toBe(true)
    emitAndPump(h, 'selection_changed', 3)
    await vi.waitFor(() => expect(eventsSent(h, 0)).toEqual(['selection_changed:3']))
    await flush(40)
    expect(eventsSent(h, 0)).toEqual(['selection_changed:3'])
  })

  it('drops the events held for a start that never came when the listener closes: a later start does not get them', async () => {
    const seen: string[] = []
    h = harness({ list: listed({}, onEvent()), main: recording(seen), timings: { pingMs: 10, idleMs: 40, drainMs: 100, eventStartMs: 60_000 } })
    await h.host.sync()
    await vi.waitFor(() => expect(h.host.listening()).toEqual([ID]))
    emitAndPump(h, 'document_changed', 1)
    await vi.waitFor(() => expect(sent(h, 0, 'unload')).toHaveLength(1))
    await vi.waitFor(() => expect(h.host.listening()).toEqual([ID]))
    // Within the least time between two event starts: held, the start waits.
    emitAndPump(h, 'document_changed', 2)
    await flush(20)
    expect(h.realms).toHaveLength(1)
    // Blocked, then let run again: the waiting start is gone, and so is
    // what it held.
    h.list = listed({ needs_consent: true }, onEvent())
    await h.host.sync()
    h.list = listed({}, onEvent())
    await h.host.sync()
    await call(h, `${ID}.greet`)
    await flush(40)
    expect(h.realms).toHaveLength(2)
    expect(eventsSent(h, 1)).toEqual([])
  })

  it('on the desktop, waits for the document id with one wait per plugin however often it syncs, and a teardown ends it', async () => {
    vi.useFakeTimers()
    setPumpDocumentId(null)
    try {
      h = harness({ platform: 'desktop', list: listed({}, onEvent()) })
      for (let i = 0; i < 5; i++) await h.host.sync()
      expect(vi.getTimerCount()).toBe(1)
      await vi.advanceTimersByTimeAsync(1_000)
      for (let i = 0; i < 3; i++) await h.host.sync()
      expect(vi.getTimerCount()).toBe(1)
      // Turned off: the wait ends at its next tick, and opens nothing.
      h.list = listed({ enabled: false }, onEvent())
      await h.host.sync()
      setPumpDocumentId('doc_7')
      await vi.advanceTimersByTimeAsync(300)
      expect(vi.getTimerCount()).toBe(0)
      expect(pluginConns(h)).toEqual([])
      // On again, with an id: one listener.
      h.list = listed({}, onEvent())
      await h.host.sync()
      await vi.advanceTimersByTimeAsync(10)
      expect(h.host.listening()).toEqual([ID])
      expect(pluginConns(h)).toHaveLength(1)
    } finally {
      setPumpDocumentId(null)
      vi.useRealTimers()
    }
  })

  it('on Shop, builds every grant as a viewer one', async () => {
    h = harness({ platform: 'shop', list: listed({}, onEvent()) })
    await h.host.sync()
    await vi.waitFor(() => expect(h.host.listening()).toEqual([ID]))
    await call(h, `${ID}.greet`)
    expect(h.viewerCalls.length).toBeGreaterThanOrEqual(2)
    expect(h.viewerCalls.every((v) => v)).toBe(true)
    expect(h.scene.conns.get(pluginConns(h)[0])?.permissions).toEqual(['model.read'])
  })
})

// ------------------------------------------------------------------- units

/** The Units setting as the host reads it, changed by the test. */
function fakeUnits() {
  const listeners = new Set<() => void>()
  let current: UnitsState = { format: 'mm', precision: 1, locale: 'de' }
  return {
    source: {
      units: () => ({ ...current }),
      onUnitsChange(fn: () => void) {
        listeners.add(fn)
        return () => {
          listeners.delete(fn)
        }
      },
    },
    /** Takes `next` and tells every subscriber, changed or not. */
    set(next: Partial<UnitsState> = {}) {
      current = { ...current, ...next }
      for (const fn of [...listeners]) fn()
    },
    listeners: () => listeners.size,
  }
}

/** Every `units` message realm `n` was sent. */
const unitsSent = (h: Harness, n: number): unknown[] => sent(h, n, 'units' as HostToRealm['t'])

describe('the plugin host, units in a realm', () => {
  let h: Harness
  let units: ReturnType<typeof fakeUnits>
  beforeEach((ctx) => {
    requiresPreview(ctx, 'plugins')
    setBusy(null)
    units = fakeUnits()
  })
  afterEach(() => h?.host.dispose())

  const GERMAN = { t: 'units', format: 'mm', precision: 1, locale: 'de' }

  it('sends the units right after hello, with only the format, the precision and the locale', async () => {
    h = harness({ units: units.source })
    await h.host.sync()
    await call(h, `${ID}.greet`)
    expect(h.realms[0].toRealm[0].t).toBe('hello')
    expect(h.realms[0].toRealm[1].t).toBe('locale')
    expect(h.realms[0].toRealm[2]).toEqual(GERMAN)
    expect(unitsSent(h, 0)).toEqual([GERMAN])
  })

  it('sends them before the events held while the plugin started', async () => {
    let duringOpen = (): void => {}
    h = harness({ units: units.source, list: listed({}, onEvent()), beforeOpen: async () => duringOpen() })
    await h.host.sync()
    await vi.waitFor(() => expect(h.host.listening()).toEqual([ID]))
    duringOpen = () => emitAndPump(h, 'document_changed', 2)
    emitAndPump(h, 'document_changed', 1)
    await vi.waitFor(() => expect(eventsSent(h, 0)).toHaveLength(2))
    const order = h.realms[0].toRealm.map((m) => m.t as string)
    expect(order[0]).toBe('hello')
    expect(order[1]).toBe('locale')
    expect(order[2]).toBe('units')
    expect(order.indexOf('bus')).toBeGreaterThan(2)
  })

  it('reads the setting as it is at hello: a change while the plugin starts is what it hears', async () => {
    let duringOpen = (): void => {}
    h = harness({ units: units.source, beforeOpen: async () => duringOpen() })
    await h.host.sync()
    duringOpen = () => units.set({ format: 'arch', precision: 16, locale: 'en' })
    await call(h, `${ID}.greet`)
    expect(h.realms[0].toRealm[2]).toEqual({ t: 'units', format: 'arch', precision: 16, locale: 'en' })
    expect(unitsSent(h, 0)).toHaveLength(1)
  })

  it('sends every change to a realm that was sent hello and has not acknowledged it yet', async () => {
    h = harness({ units: units.source, timings: { startMs: 2_000 } })
    const open = h.env.openRealm
    h.env.openRealm = async (...args) => {
      const channel = await open(...args)
      h.realms[h.realms.length - 1].silent = true
      return channel
    }
    await h.host.sync()
    void call(h, `${ID}.greet`)
    await vi.waitFor(() => expect(unitsSent(h, 0)).toHaveLength(1))
    expect(h.host.states()[ID]).toBe('activating')
    units.set({ precision: 3 })
    expect(unitsSent(h, 0)).toEqual([GERMAN, { ...GERMAN, precision: 3 }])
  })

  it('sends every running plugin each change, of the format, the precision or the language, without comparing', async () => {
    const other: Listed = { kind: 'installed', installed: installed({ id: OTHER_ID }), manifest: manifest({ id: OTHER_ID }), previous_version: null }
    h = harness({ units: units.source, list: [...listed(), other] })
    await h.host.sync()
    await call(h, `${ID}.greet`)
    await call(h, `${OTHER_ID}.greet`)
    units.set({ format: 'cm' })
    units.set({ precision: 'exact' })
    units.set({ locale: 'ar-u-nu-latn' })
    units.set()
    const last = { t: 'units', format: 'cm', precision: 'exact', locale: 'ar-u-nu-latn' }
    for (const n of [0, 1]) {
      expect(unitsSent(h, n)).toEqual([GERMAN, { ...GERMAN, format: 'cm' }, { ...GERMAN, format: 'cm', precision: 'exact' }, last, last])
    }
  })

  it('sends them in Shop too', async () => {
    h = harness({ units: units.source, platform: 'shop' })
    await h.host.sync()
    await call(h, `${ID}.greet`)
    units.set({ format: 'm', precision: 3 })
    expect(unitsSent(h, 0)).toEqual([GERMAN, { ...GERMAN, format: 'm', precision: 3 }])
  })

  it('starts no plugin for a change, and leaves the kernel and its units_changed alone', async () => {
    h = harness({ units: units.source, list: listed({}, onEvent()) })
    await h.host.sync()
    await vi.waitFor(() => expect(h.host.listening()).toEqual([ID]))
    const calls = h.scene.api_dispatch.mock.calls.length
    const drains = h.scene.drain_events.mock.calls.length
    units.set({ format: 'm' })
    await flush(40)
    expect(h.realms).toHaveLength(0)
    expect(h.scene.set_display_units).not.toHaveBeenCalled()
    expect(h.scene.api_dispatch.mock.calls).toHaveLength(calls)
    expect(h.scene.drain_events.mock.calls).toHaveLength(drains)
  })

  it('stops listening to the setting when the window closes', async () => {
    h = harness({ units: units.source })
    await h.host.sync()
    await call(h, `${ID}.greet`)
    expect(units.listeners()).toBeGreaterThan(0)
    h.host.dispose()
    expect(units.listeners()).toBe(0)
    units.set({ format: 'm' })
    expect(unitsSent(h, 0)).toHaveLength(1)
  })

  it('does not put units_changed behind the Preview wall', () => {
    expect(readFileSync(join(ROOT, 'preview-features.json'), 'utf8')).not.toContain('units_changed')
  })
})

// ------------------------------------------------- per-document storage

const D1 = '11111111-1111-4111-8111-111111111111'
const D2 = '22222222-2222-4222-8222-222222222222'

describe('the plugin host, storage for the document', () => {
  let h: Harness
  beforeEach((ctx) => {
    requiresPreview(ctx, 'plugins')
    setBusy(null)
  })
  afterEach(() => h?.host.dispose())

  /** A harness whose plugin hands its `hew` out, started. */
  async function started(opts: Partial<HarnessOpts> = {}): Promise<{ hew: Hew; docEvents: (string | null)[] }> {
    let hew!: Hew
    const docEvents: (string | null)[] = []
    h = harness({
      main: (api) => {
        hew = api
        api.commands.handle('greet', () => 'hi')
        api.lifecycle.on('document', (id) => docEvents.push(id))
      },
      ...opts,
    })
    await h.host.sync()
    await call(h, `${ID}.greet`)
    return { hew, docEvents }
  }
  const lifecycle = async (kind: 'opened' | 'saved' | 'closed', id: string | null): Promise<void> => {
    if (kind !== 'closed') h.scene.docId = id ?? undefined
    h.scene.lifecycle(kind, id)
    pumpEvents(h.scene as unknown as Scene)
    await flush(60)
  }

  it('keeps an unsaved document in memory and writes it under the id the first save gives, before the plugin is told', async () => {
    const { hew, docEvents } = await started()
    expect(hew.plugin?.documentId).toBeNull()
    expect((h.realms[0].toRealm[0] as { document_id: unknown }).document_id).toBeNull()
    await hew.storage.document.set('a', 1)
    await hew.storage.document.set('b', { x: 2 })
    await expect(hew.storage.document.get('a')).resolves.toBe(1)
    await expect(hew.storage.document.list()).resolves.toEqual(['a', 'b'])
    expect(h.storage.docSet).not.toHaveBeenCalled()
    // What a key under the new id already had is overwritten.
    h.docs.set(`${ID}/${D1}`, new Map([['a', '"old"'], ['c', '3']]))
    let atTold: string[] = []
    hew.lifecycle.on('document', () => (atTold = [...(h.docs.get(`${ID}/${D1}`)?.keys() ?? [])].sort()))
    await lifecycle('saved', D1)
    await vi.waitFor(() => expect(docEvents).toEqual([D1]))
    expect(atTold).toEqual(['a', 'b', 'c'])
    expect(h.docs.get(`${ID}/${D1}`)).toEqual(new Map([['a', '1'], ['b', '{"x":2}'], ['c', '3']]))
    expect(hew.plugin?.documentId).toBe(D1)
    await expect(hew.storage.document.list()).resolves.toEqual(['a', 'b', 'c'])
    // The plugin's own storage never saw any of it.
    expect(h.stored.size).toBe(0)
  })

  it("follows the document: another document's data is not visible, and comes back when it is reopened", async () => {
    const { hew } = await started({ documentId: D1 })
    expect(hew.plugin?.documentId).toBe(D1)
    await hew.storage.document.set('k', 'one')
    await lifecycle('opened', D2)
    expect(hew.plugin?.documentId).toBe(D2)
    await expect(hew.storage.document.get('k')).resolves.toBeUndefined()
    await hew.storage.document.set('k', 'two')
    await lifecycle('opened', D1)
    await expect(hew.storage.document.get('k')).resolves.toBe('one')
    await lifecycle('opened', D2)
    await expect(hew.storage.document.get('k')).resolves.toBe('two')
  })

  it('lands a write that is on its way when the document changes under the old id', async () => {
    const { hew } = await started({ documentId: D1, timings: { storageDebounceMs: 200 } })
    const write = hew.storage.document.set('k', 'mine')
    await flush(20)
    await lifecycle('opened', D2)
    await write
    expect(h.docs.get(`${ID}/${D1}`)?.get('k')).toBe('"mine"')
    expect(h.docs.get(`${ID}/${D2}`)?.get('k')).toBeUndefined()
  })

  it('refuses document_changed, and does nothing with, a call made before another document opened and handled after', async () => {
    const s = holdingSched()
    const { hew } = await started({ documentId: D1, sched: s.sched })
    expect((h.realms[0].toRealm[0] as { document_epoch: unknown }).document_epoch).toBe(0)
    s.hold()
    const write = hew.storage.document.set('k', 'for D1')
    const read = hew.storage.document.get('k')
    const listing = hew.storage.document.list()
    await flush(20)
    await lifecycle('opened', D2)
    expect(sent(h, 0, 'document').at(-1)).toEqual({ t: 'document', document_id: D2, epoch: 1 })
    s.release()
    await expect(write).rejects.toMatchObject({ name: 'document_changed' })
    await expect(read).rejects.toMatchObject({ name: 'document_changed' })
    await expect(listing).rejects.toMatchObject({ name: 'document_changed' })
    await flush(40)
    expect(h.docs.get(`${ID}/${D2}`)?.get('k')).toBeUndefined()
    expect(h.docs.get(`${ID}/${D1}`)?.get('k')).toBeUndefined()
    expect(h.host.states()[ID]).toBe('activated')
    // A call made now is for the new document, and lands there.
    await hew.storage.document.set('k', 'for D2')
    expect(h.docs.get(`${ID}/${D2}`)?.get('k')).toBe('"for D2"')
    // The plugin's own storage knows no documents: never refused so.
    await hew.storage.set('mine', 1)
    expect(h.stored.get('mine')).toBe('1')
  })

  it('keeps the epoch at the first save: a call made before the save gave the document its id lands under that id', async () => {
    const s = holdingSched()
    const { hew } = await started({ sched: s.sched })
    s.hold()
    const write = hew.storage.document.set('k', 'mine')
    await flush(20)
    await lifecycle('saved', D1)
    s.release()
    await write
    await vi.waitFor(() => expect(h.docs.get(`${ID}/${D1}`)?.get('k')).toBe('"mine"'))
    expect(sent(h, 0, 'document').at(-1)).toEqual({ t: 'document', document_id: D1, epoch: 0 })
    // A later save under another id is another document for storage.
    await lifecycle('saved', D2)
    expect(sent(h, 0, 'document').at(-1)).toEqual({ t: 'document', document_id: D2, epoch: 1 })
  })

  it('a document closed with none opened yet (a .skp import) binds storage to no document: writes on their way land under the old id, later calls never reach it', async () => {
    const s = holdingSched()
    const { hew, docEvents } = await started({ documentId: D1, sched: s.sched, timings: { storageDebounceMs: 200 } })
    await hew.storage.document.set('k', 'one')
    const write = hew.storage.document.set('w', 'on its way')
    await flush(20)
    s.hold()
    const stale = hew.storage.document.get('k')
    await flush(20)
    await lifecycle('closed', null)
    await write
    expect(h.docs.get(`${ID}/${D1}`)?.get('w')).toBe('"on its way"')
    expect(sent(h, 0, 'document').at(-1)).toEqual({ t: 'document', document_id: null, epoch: 1 })
    s.release()
    // Made before the close, handled after: refused, nothing read.
    await expect(stale).rejects.toMatchObject({ name: 'document_changed' })
    await vi.waitFor(() => expect(docEvents).toEqual([null]))
    expect(hew.plugin?.documentId).toBeNull()
    // Made after: the closed document's data is not seen and not written.
    await expect(hew.storage.document.get('k')).resolves.toBeUndefined()
    await hew.storage.document.set('k', 'importing')
    await flush(40)
    expect(h.docs.get(`${ID}/${D1}`)?.get('k')).toBe('"one"')
    // The import ends: the throwaway session is gone with it.
    await lifecycle('opened', D2)
    expect(sent(h, 0, 'document').at(-1)).toEqual({ t: 'document', document_id: D2, epoch: 2 })
    await expect(hew.storage.document.get('k')).resolves.toBeUndefined()
    expect(h.docs.get(`${ID}/${D2}`)?.get('k')).toBeUndefined()
  })

  it('a save after a close with none opened never carries what the throwaway session held to the saved id', async () => {
    const { hew, docEvents } = await started({ documentId: D1 })
    await hew.storage.document.set('k', 'one')
    await lifecycle('closed', null)
    await vi.waitFor(() => expect(docEvents).toEqual([null]))
    // Written in the gap: held by the throwaway session only.
    await hew.storage.document.set('gap', 'importing')
    await expect(hew.storage.document.get('gap')).resolves.toBe('importing')
    await lifecycle('saved', D2)
    await vi.waitFor(() => expect(docEvents).toEqual([null, D2]))
    // Another document for storage: the epoch moves on.
    expect(sent(h, 0, 'document').at(-1)).toEqual({ t: 'document', document_id: D2, epoch: 2 })
    await flush(40)
    expect(h.docs.get(`${ID}/${D2}`)?.has('gap') ?? false).toBe(false)
    await expect(hew.storage.document.list()).resolves.toEqual([])
    expect(h.docs.get(`${ID}/${D1}`)?.has('gap') ?? false).toBe(false)
    expect(h.docs.get(`${ID}/${D1}`)?.get('k')).toBe('"one"')
  })

  it('the first save of a new document opened after a close still carries its data to the id the save gives', async () => {
    const { hew } = await started({ documentId: D1 })
    await lifecycle('closed', null)
    await hew.storage.document.set('gap', 'dropped')
    // A new, never-saved document: not the throwaway session.
    await lifecycle('opened', null)
    await hew.storage.document.set('k', 'new')
    await lifecycle('saved', D2)
    await vi.waitFor(() => expect(h.docs.get(`${ID}/${D2}`)?.get('k')).toBe('"new"'))
    expect(h.docs.get(`${ID}/${D2}`)?.has('gap')).toBe(false)
    // The first save keeps the epoch the open set.
    expect(sent(h, 0, 'document').at(-1)).toEqual({ t: 'document', document_id: D2, epoch: 2 })
  })

  it('an ordinary open (closed, then opened, in one drain) tells the realm once, of the new document', async () => {
    const { hew, docEvents } = await started({ documentId: D1 })
    await hew.storage.document.set('k', 'one')
    const told = sent(h, 0, 'document').length
    h.scene.docId = D2
    h.scene.lifecycle('closed', null)
    h.scene.lifecycle('opened', D2)
    pumpEvents(h.scene as unknown as Scene)
    await flush(60)
    expect(sent(h, 0, 'document').slice(told)).toEqual([{ t: 'document', document_id: D2, epoch: 2 }])
    expect(docEvents).toEqual([D2])
    await expect(hew.storage.document.get('k')).resolves.toBeUndefined()
    await hew.storage.document.set('k', 'two')
    expect(h.docs.get(`${ID}/${D2}`)?.get('k')).toBe('"two"')
    expect(h.docs.get(`${ID}/${D1}`)?.get('k')).toBe('"one"')
  })

  it('a document opened with no id (a format with no place for one) starts empty', async () => {
    const { hew } = await started()
    await hew.storage.document.set('k', 1)
    await lifecycle('opened', null)
    await expect(hew.storage.document.list()).resolves.toEqual([])
    await expect(hew.storage.document.get('k')).resolves.toBeUndefined()
  })

  it('refuses an unsaved document past 5 MiB storage_quota', async () => {
    const { hew } = await started()
    const big = 'x'.repeat(999_000)
    for (let i = 0; i < 5; i++) await hew.storage.document.set(`k${i}`, big)
    await expect(hew.storage.document.set('k5', big)).rejects.toMatchObject({ name: 'storage_quota' })
    await hew.storage.document.delete('k0')
    await expect(hew.storage.document.set('k5', big)).resolves.toBeUndefined()
  })

  it('keeps carried data that could not be written, reads it, and writes it with the next write', async () => {
    let failing = true
    const { hew } = await started({ docSetFails: () => failing })
    await hew.storage.document.set('carried', 1)
    await lifecycle('saved', D1)
    await vi.waitFor(() => expect(h.logs.some((l) => l.includes('tried again'))).toBe(true))
    expect(h.docs.get(`${ID}/${D1}`)?.get('carried')).toBeUndefined()
    await expect(hew.storage.document.get('carried')).resolves.toBe(1)
    await expect(hew.storage.document.list()).resolves.toEqual(['carried'])
    failing = false
    await hew.storage.document.set('next', 2)
    expect(h.docs.get(`${ID}/${D1}`)).toEqual(new Map([['carried', '1'], ['next', '2']]))
  })

  it('lists document keys in code-point order before the first save, after it, and while carried data waits', async () => {
    // U+FF01 sorts before U+1F600 by code point; UTF-16 order puts the
    // emoji's surrogates (U+D83D) first.
    const order = ['\uFF01', '\u{1F600}']
    let failing = true
    const { hew } = await started({ docSetFails: () => failing })
    await hew.storage.document.set('\u{1F600}', 1)
    await hew.storage.document.set('\uFF01', 2)
    await expect(hew.storage.document.list()).resolves.toEqual(order)
    await lifecycle('saved', D1)
    await vi.waitFor(() => expect(h.logs.some((l) => l.includes('tried again'))).toBe(true))
    // Carried, not yet written: the list merges it in, in the same order.
    await expect(hew.storage.document.list()).resolves.toEqual(order)
    failing = false
    await hew.storage.document.set('\uFF01', 3)
    expect(h.docs.get(`${ID}/${D1}`)?.size).toBe(2)
    await expect(hew.storage.document.list()).resolves.toEqual(order)
  })

  it('keeps two windows of one plugin in two documents apart, and hands a notice only to the window with that document', async () => {
    const docs = new Map<string, Map<string, string>>()
    const a = await started({ documentId: D1, docs })
    const first = h
    const b = await started({ documentId: D2, docs })
    const second = h
    try {
      await a.hew.storage.document.set('k', 'a')
      await b.hew.storage.document.set('k', 'b')
      await expect(a.hew.storage.document.get('k')).resolves.toBe('a')
      await expect(b.hew.storage.document.get('k')).resolves.toBe('b')
      const seenA: string[][] = []
      const seenB: string[][] = []
      const pluginA: string[][] = []
      a.hew.storage.document.onChange((k) => seenA.push(k))
      b.hew.storage.document.onChange((k) => seenB.push(k))
      a.hew.storage.onChange((k) => pluginA.push(k))
      for (const x of [first, second]) x.storageChanged(ID, ['k'], 'document', D1)
      await flush(20)
      expect(seenA).toEqual([['k']])
      expect(seenB).toEqual([])
      // A document notice is never taken for the plugin's own storage.
      expect(pluginA).toEqual([])
    } finally {
      first.host.dispose()
    }
  })

  it('refuses a value with a lone surrogate storage_value_invalid in either scope, before any store sees it, and stops nothing', async () => {
    const { hew } = await started({ documentId: D1 })
    void hew
    const reply = (id: number): unknown => h.realms[0].toRealm.find((m) => m.t === 'storage_reply' && m.id === id)
    h.realms[0].send({ t: 'storage', id: 901, op: 'set', scope: 'plugin', key: 'p', value: '"\uD800"' })
    h.realms[0].send({ t: 'storage', id: 902, op: 'set', scope: 'document', epoch: 0, key: 'd', value: '"\uDC00x"' })
    await vi.waitFor(() => expect(reply(902)).toBeDefined())
    expect(reply(901)).toEqual({ t: 'storage_reply', id: 901, scope: 'plugin', ok: false, error: 'storage_value_invalid' })
    expect(reply(902)).toEqual({ t: 'storage_reply', id: 902, scope: 'document', ok: false, error: 'storage_value_invalid' })
    await flush(40)
    expect(h.storage.set).not.toHaveBeenCalled()
    expect(h.storage.docSet).not.toHaveBeenCalled()
    expect(h.stored.has('p')).toBe(false)
    expect(h.docs.get(`${ID}/${D1}`)?.has('d') ?? false).toBe(false)
    expect(h.host.states()[ID]).toBe('activated')
    // A well-formed pair is a value like any other.
    await hew.storage.set('pair', '\uD83D\uDE00')
    expect(h.stored.get('pair')).toBe('"\uD83D\uDE00"')
  })

  it('the validator takes a storage message with no scope as the plugin\'s own', async () => {
    const { hew } = await started({ documentId: D1 })
    void hew
    h.realms[0].send({ t: 'storage', id: 999, op: 'set', key: 'raw', value: '1' })
    await vi.waitFor(() => expect(h.stored.get('raw')).toBe('1'))
    expect(h.docs.get(`${ID}/${D1}`)?.get('raw')).toBeUndefined()
    h.realms[0].send({ t: 'storage', id: 1000, op: 'get', scope: 'elsewhere', key: 'raw' })
    await flush(20)
    expect(h.host.states()[ID]).toBe('crashed')
  })
})

// ------------------------------------------------- what the host reports

describe('the plugin host, reporting states and console', () => {
  let h: Harness
  beforeEach((ctx) => {
    requiresPreview(ctx, 'plugins')
    setBusy(null)
  })
  afterEach(() => h?.host.dispose())

  it('reports each state change once, with why', async () => {
    const reports: [string, string, string | null][] = []
    h = harness({ report: (id, state, reason) => reports.push([id, state, reason]), timings: { pingMs: 10, idleMs: 40, drainMs: 100 } })
    await h.host.sync()
    await call(h, `${ID}.greet`)
    await vi.waitFor(() => expect(reports.map(([, s]) => s)).toContain('idle'))
    await call(h, `${ID}.greet`)
    h.realms[1].send({ t: 'error', message: 'boom' })
    await flush(20)
    const states = reports.map(([, s]) => s)
    expect(states.slice(0, 4)).toEqual(['enabled', 'activating', 'activated', 'idle'])
    expect(states).toContain('crashed')
    expect(reports.find(([, s]) => s === 'idle')![2]).toBe('idle')
    // The report carries the kind of stop as one word. What the plugin said
    // stays in the log and never rides along.
    expect(reports.find(([, s]) => s === 'crashed')![2]).toBe('error')
    // No two reports in a row are the same.
    for (let i = 1; i < reports.length; i++) expect(reports[i]).not.toEqual(reports[i - 1])
  })

  it('reports blocked with its reason', async () => {
    const reports: [string, string, string | null][] = []
    h = harness({ report: (id, state, reason) => reports.push([id, state, reason]), list: listed({ needs_consent: true }) })
    await h.host.sync()
    expect(reports.at(-1)).toEqual([ID, 'blocked', 'needs_review'])
  })

  it('hands console lines on in one batch a second, and the rest when the realm stops', async () => {
    const batches: { level: string; text: string }[][] = []
    h = harness({ console: (_id, lines) => batches.push(lines.map(({ level, text }) => ({ level, text }))) })
    await h.host.sync()
    await call(h, `${ID}.greet`)
    for (let i = 0; i < 3; i++) h.realms[0].send({ t: 'console', level: 'info', args: [`line ${i}`], at: 0 })
    await flush(20)
    expect(batches).toEqual([])
    await vi.waitFor(() => expect(batches).toHaveLength(1), { timeout: 2_000 })
    expect(batches[0]).toEqual([0, 1, 2].map((i) => ({ level: 'info', text: `line ${i}` })))
    h.realms[0].send({ t: 'console', level: 'warn', args: ['last'], at: 0 })
    await flush(20)
    h.host.dispose()
    expect(batches.at(-1)).toEqual([{ level: 'warn', text: 'last' }])
  })

  it('a refused report of a stop is not taken as reported: it is tried once more after a while, and not again', async () => {
    const reports: string[] = []
    h = harness({
      timings: { reportRetryMs: 50 },
      report: (_id, state) => {
        reports.push(state)
        return state === 'crashed' ? Promise.reject(new PluginError('report_too_often', 'too often')) : Promise.resolve()
      },
    })
    await h.host.sync()
    await call(h, `${ID}.greet`)
    h.realms[0].send({ t: 'error', message: 'boom' })
    await flush(20)
    const crashed = (): number => reports.filter((s) => s === 'crashed').length
    expect(crashed()).toBe(1)
    await vi.waitFor(() => expect(crashed()).toBe(2))
    await new Promise((r) => setTimeout(r, 200))
    expect(crashed()).toBe(2)
  })

  it('a report of a stop that the shell refuses and that is followed by another state is not tried again', async () => {
    const reports: string[] = []
    let refuse = true
    h = harness({
      timings: { reportRetryMs: 50 },
      list: listed({ needs_consent: true }),
      report: (_id, state) => {
        reports.push(state)
        return refuse && state === 'blocked' ? Promise.reject(new PluginError('report_too_often', 'too often')) : Promise.resolve()
      },
    })
    await h.host.sync()
    await flush(20)
    refuse = false
    h.list = listed()
    await h.host.sync()
    await new Promise((r) => setTimeout(r, 150))
    expect(reports.slice(-2)).toEqual(['blocked', 'enabled'])
    expect(reports.filter((s) => s === 'blocked')).toHaveLength(1)
  })

  it('a late refusal of an earlier report leaves the mark of a later accepted report of the same state', async () => {
    const reports: string[] = []
    let rejectFirst!: (e: unknown) => void
    h = harness({
      timings: { reportRetryMs: 30 },
      list: listed({ needs_consent: true }),
      report: (_id, state) => {
        reports.push(state)
        if (state === 'blocked' && rejectFirst === undefined) return new Promise((_r, reject) => (rejectFirst = reject))
        return Promise.resolve()
      },
    })
    await h.host.sync()
    h.list = listed()
    await h.host.sync()
    h.list = listed({ needs_consent: true })
    await h.host.sync()
    await flush(20)
    expect(reports).toEqual(['enabled', 'blocked', 'enabled', 'blocked'])
    rejectFirst(new PluginError('report_too_often', 'too often'))
    await new Promise((r) => setTimeout(r, 120))
    await h.host.sync()
    await flush(20)
    expect(reports).toEqual(['enabled', 'blocked', 'enabled', 'blocked'])
  })

  it('a report or a console hand-on that throws stops nothing', async () => {
    h = harness({
      report: () => {
        throw new Error('the shell is gone')
      },
      console: () => {
        throw new Error('the shell is gone')
      },
    })
    await h.host.sync()
    expect((await call(h, `${ID}.greet`)).result).toEqual({ greeting: 'Hello, Hew!' })
    h.realms[0].send({ t: 'console', level: 'info', args: ['x'], at: 0 })
    await new Promise((r) => setTimeout(r, 1_100))
    expect(h.host.states()[ID]).toBe('activated')
    expect((await call(h, `${ID}.greet`)).result).toEqual({ greeting: 'Hello, Hew!' })
  })
})

describe('the plugin host, a permission request and the realm that made it', () => {
  let h: Harness
  beforeEach((ctx) => {
    requiresPreview(ctx, 'plugins')
    setBusy(null)
  })
  afterEach(() => h?.host.dispose())

  it('a request left open by a realm that was reloaded does not keep the next realm waiting', async () => {
    let ask!: () => Promise<string>
    const decide = vi.fn(() => new Promise<'granted' | 'declined'>(() => {}))
    h = harness({
      list: listed({ optional_granted: [] }, { optionalPermissions: ['view'] }),
      grants: { decide },
      main: (hew) => {
        hew.commands.handle('greet', () => 'hi')
        ask = () =>
          hew.api.permissions.request({ permissions: ['view'] }).then(
            () => 'granted',
            (e: { refusal?: { refusal?: string } }) => e.refusal?.refusal ?? 'refused',
          )
      },
    })
    await h.host.sync()
    await call(h, `${ID}.greet`)
    h.host.noteUserActivation(ID)
    void ask()
    await vi.waitFor(() => expect(decide).toHaveBeenCalledTimes(1))
    await h.host.reload(ID)
    await call(h, `${ID}.greet`)
    expect(h.realms).toHaveLength(2)
    h.host.noteUserActivation(ID)
    void ask()
    await vi.waitFor(() => expect(decide).toHaveBeenCalledTimes(2))
  })

  it('an act noted while the plugin does not run counts once it does', async () => {
    let ask!: () => Promise<string>
    const decide = vi.fn(async () => 'granted' as const)
    h = harness({
      list: listed({ optional_granted: [] }, { optionalPermissions: ['view'] }),
      grants: { decide },
      main: (hew) => {
        hew.commands.handle('greet', () => 'hi')
        ask = () =>
          hew.api.permissions.request({ permissions: ['view'] }).then(
            () => 'granted',
            (e: { refusal?: { refusal?: string } }) => e.refusal?.refusal ?? 'refused',
          )
      },
    })
    await h.host.sync()
    h.host.noteUserActivation(ID)
    await call(h, `${ID}.greet`)
    await expect(ask()).resolves.toBe('granted')
    expect(decide).toHaveBeenCalledTimes(1)
  })
})

describe('the plugin host, when the person cannot be asked', () => {
  let h: Harness
  beforeEach((ctx) => {
    requiresPreview(ctx, 'plugins')
    setBusy(null)
  })
  afterEach(() => h?.host.dispose())

  it('answers request_pending while another question is open, and request_declined, with no minute of refusals, when the asking fails otherwise', async () => {
    let refusal = 'confirmation_open'
    const decide = vi.fn(async () => {
      throw new PluginError(refusal, 'no')
    })
    let ask!: () => Promise<string>
    h = harness({
      list: listed({ optional_granted: [] }, { optionalPermissions: ['view'] }),
      grants: { decide },
      main: (hew) => {
        hew.commands.handle('greet', () => 'hi')
        ask = () =>
          hew.api.permissions.request({ permissions: ['view'] }).then(
            () => 'granted',
            (e: { refusal?: { refusal?: string } }) => e.refusal?.refusal ?? 'refused',
          )
      },
    })
    await h.host.sync()
    await call(h, `${ID}.greet`)
    h.host.noteUserActivation(ID)
    await expect(ask()).resolves.toBe('request_pending')
    for (const name of ['plugin_changed', 'not_installed', 'unknown_permission', 'unsupported']) {
      refusal = name
      h.host.noteUserActivation(ID)
      await expect(ask(), name).resolves.toBe('request_declined')
    }
    // None of those was a no from the person: the decider was asked each time.
    expect(decide).toHaveBeenCalledTimes(5)
  })
})

describe("the plugin host, Shop's document sequence", () => {
  let h: Harness
  beforeEach((ctx) => {
    requiresPreview(ctx, 'plugins')
    setBusy(null)
  })
  afterEach(() => h?.host.dispose())

  it('takes an opened for another document, with no closed before it, as the end of the first: its writes land under the old id', async () => {
    let hew!: Hew
    h = harness({
      platform: 'shop',
      documentId: D1,
      timings: { storageDebounceMs: 200 },
      main: (api) => {
        hew = api
        api.commands.handle('greet', () => 'hi')
      },
    })
    await h.host.sync()
    await call(h, `${ID}.greet`)
    const write = hew.storage.document.set('k', 'first')
    await flush(20)
    // What Shop notes when it loads the next file into the same Scene.
    h.scene.docId = D2
    h.scene.lifecycle('opened', D2)
    pumpEvents(h.scene as unknown as Scene)
    await write
    expect(h.docs.get(`${ID}/${D1}`)?.get('k')).toBe('"first"')
    expect(h.docs.get(`${ID}/${D2}`)?.get('k')).toBeUndefined()
    await vi.waitFor(() => expect(hew.plugin?.documentId).toBe(D2))
    await expect(hew.storage.document.get('k')).resolves.toBeUndefined()
  })

  it('a second file opened in place (closed and opened, each pumped on its own, in one task) tells the realm once, and lands what was on its way under the old id', async () => {
    let hew!: Hew
    h = harness({
      platform: 'shop',
      documentId: D1,
      timings: { storageDebounceMs: 200 },
      main: (api) => {
        hew = api
        api.commands.handle('greet', () => 'hi')
      },
    })
    await h.host.sync()
    await call(h, `${ID}.greet`)
    const write = hew.storage.document.set('k', 'first')
    await flush(20)
    const told = h.realms[0].toRealm.filter((m) => m.t === 'document').length
    // What Shop's noteOpened does when a model is already open.
    h.scene.lifecycle('closed', null)
    pumpEvents(h.scene as unknown as Scene)
    h.scene.docId = D2
    h.scene.lifecycle('opened', D2)
    pumpEvents(h.scene as unknown as Scene)
    await write
    await flush(40)
    expect(h.docs.get(`${ID}/${D1}`)?.get('k')).toBe('"first"')
    expect(h.realms[0].toRealm.filter((m) => m.t === 'document').slice(told)).toEqual([{ t: 'document', document_id: D2, epoch: 2 }])
  })
})

describe('the plugin host, the refresh after a transaction of the window\'s own', () => {
  let h: Harness
  beforeEach((ctx) => {
    requiresPreview(ctx, 'plugins')
    setBusy(null)
  })
  afterEach(() => h?.host.dispose())

  async function run(methods: string[], dryRun: boolean): Promise<Record<string, number>> {
    h = harness()
    await h.host.sync()
    h.scene.api_method_mutates.mockImplementation((m: string) => m === 'hew.doc.transact')
    h.scene.api_dispatch.mockImplementation((_conn: number, frame: string) =>
      transactAnswer(methods, dryRun, (JSON.parse(frame) as { id: unknown }).id),
    )
    const conn = h.scene.api_connection_open()
    const spies = {
      reconcile: h.bridge.reconcile as Mock<() => void>,
      reconcileVisibility: h.bridge.reconcileVisibility as Mock<() => void>,
    }
    spies.reconcile.mockClear()
    spies.reconcileVisibility.mockClear()
    const reply = await h.host.dispatch(conn, transactFrame(methods, dryRun))
    expect(reply).toContain('"results"')
    return refreshCounts(spies)
  }

  const NONE = { reconcile: 0, reconcileVisibility: 0 }

  describe.each([false, true])('dry_run %s', (dryRun) => {
    it.each(ALL_PURE_READ)('is skipped for an envelope of pure reads: $name', async ({ methods }) => {
      expect(await run(methods, dryRun)).toEqual(NONE)
    })
  })

  it.each(NOT_ALL_PURE_READ)('runs for $name', async ({ methods }) => {
    expect(await run(methods, false)).toEqual({ reconcile: 1, reconcileVisibility: 1 })
  })

  it.each(NOT_ALL_PURE_READ)('is skipped for a dry run of $name', async ({ methods }) => {
    expect(await run(methods, true)).toEqual(NONE)
  })
})

// ------------------------------------------------------------ the read scope

/** One document write from the plugin, as it came out: `wrote`, or the
 *  refusal's name. */
const tryWrite = (hew: Hew): Promise<string> =>
  hew.api.tag.create({ path: 'x' } as never).then(
    () => 'wrote',
    (e: unknown) => (e as { data?: { refusal?: string } }).data?.refusal ?? String(e),
  )

describe('the plugin host, the read scope of a read-only command', () => {
  let h: Harness
  beforeEach((ctx) => {
    requiresPreview(ctx, 'plugins')
    setBusy(null)
  })
  afterEach(() => {
    h?.host.dispose()
    vi.useRealTimers()
  })

  /** Whether connection `conn` is inside a read scope. */
  const held = (conn: number): boolean => h.scene.readScopeDepth(conn) > 0
  /** The plugin's own realm connection. */
  const realmConn = (id = ID): number => {
    const all = pluginConns(h, id)
    expect(all, `one connection for ${id}`).toHaveLength(1)
    return all[0]
  }
  /** Nothing is left open and nothing was closed that was never opened. */
  const expectBalanced = (): void => {
    for (const conn of h.scene.conns.keys()) expect(h.scene.readScopeDepth(conn), `connection ${conn} holds no read scope`).toBe(0)
    expect(h.scene.strayScopeEnds, 'no end without a begin').toEqual([])
  }

  /** `greet` (read-only) stays open until its gate (by `name`) opens;
   *  `tag` (mutating) writes at once and reports what happened. */
  function openable() {
    const gates = new Map<string, ReturnType<typeof gate<unknown>>>()
    const entered: string[] = []
    const aborted: string[] = []
    const inTag: { wrote?: string; held?: boolean }[] = []
    let hew!: Hew
    const main: Main = (api) => {
      hew = api
      api.commands.handle('greet', (params, ctx) => {
        const name = (params as { name?: string }).name ?? 'a'
        const g = gate<unknown>()
        gates.set(name, g)
        entered.push(name)
        ctx.signal.addEventListener('abort', () => aborted.push(name))
        return g.promise
      })
      api.commands.handle('tag', async () => {
        const held = h.scene.readScopeDepth(pluginConns(h)[0]) > 0
        inTag.push({ held, wrote: await tryWrite(api) })
        return { done: true }
      })
    }
    return {
      main,
      entered,
      aborted,
      inTag,
      hew: () => hew,
      release: (name = 'a', value: unknown = { greeting: name }) => gates.get(name)!.open(value),
      waitFor: (name = 'a') => vi.waitFor(() => expect(entered).toContain(name)),
    }
  }

  it("refuses a read-only command's write, holds the scope on the realm's own connection, and ends it when the command is answered", async () => {
    let during: string | undefined
    let heldDuring: boolean | undefined
    let hew!: Hew
    h = harness({
      main: (api) => {
        hew = api
        api.commands.handle('greet', async () => {
          heldDuring = held(pluginConns(h)[0])
          during = await tryWrite(api)
          return { greeting: during }
        })
      },
    })
    await h.host.sync()
    expect((await call(h, `${ID}.greet`)).result).toEqual({ greeting: 'read_only_forward' })
    expect(heldDuring, 'held before the handler runs').toBe(true)
    await flush(40)
    const conn = realmConn()
    expect(h.scene.api_connection_begin_read_scope.mock.calls.map(([c]) => c)).toEqual([conn])
    expect(h.scene.api_connection_end_read_scope.mock.calls.map(([c]) => c)).toEqual([conn])
    expectBalanced()
    // With nothing open, the plugin writes on its own grant again.
    expect(await tryWrite(hew)).toBe('wrote')
    expect(h.host.states()[ID]).toBe('activated')
  })

  it('does the same for the second command of a running realm', async () => {
    h = harness({ main: (api) => api.commands.handle('greet', async () => ({ greeting: await tryWrite(api) })) })
    await h.host.sync()
    for (const _ of [1, 2]) {
      expect((await call(h, `${ID}.greet`)).result).toEqual({ greeting: 'read_only_forward' })
      await flush(40)
      expectBalanced()
    }
    expect(h.realms).toHaveLength(1)
  })

  it('ends the scope when the command answers with a refusal or throws', async () => {
    const writes: string[] = []
    h = harness({
      main: (api, H) =>
        api.commands.handle('greet', async (params) => {
          const wrote = await tryWrite(api)
          writes.push(wrote)
          if ((params as { how: string }).how === 'refuse') throw new H('not_today', wrote)
          throw new Error(wrote)
        }),
    })
    await h.host.sync()
    for (const how of ['refuse', 'throw']) {
      const reply = await call(h, `${ID}.greet`, { how })
      expect(reply.error, how).toBeDefined()
      expect(writes.at(-1), how).toBe('read_only_forward')
      await flush(40)
      expectBalanced()
    }
  })

  it("leaves this window's own writes alone while the scope is held", async () => {
    const o = openable()
    h = harness({ main: o.main })
    await h.host.sync()
    const reading = call(h, `${ID}.greet`)
    await o.waitFor()
    const conn = realmConn()
    expect(held(conn)).toBe(true)
    expect(await call(h, 'hew.tag.create')).toMatchObject({ result: { label: 'Tag' } })
    for (const [c] of h.scene.api_connection_begin_read_scope.mock.calls) expect(c).toBe(conn)
    o.release()
    await reading
    await flush(40)
    expectBalanced()
  })

  it("holds each plugin's scope on its own connection, for its own commands", async () => {
    const first = openable()
    const second = openable()
    h = harness({
      list: [
        { kind: 'installed', installed: installed(), manifest: manifest(), previous_version: null },
        { kind: 'installed', installed: installed({ id: OTHER_ID }), manifest: manifest({ id: OTHER_ID }), previous_version: null },
      ],
      mains: { [ID]: first.main, [OTHER_ID]: second.main },
    })
    await h.host.sync()
    const a = call(h, `${ID}.greet`)
    await first.waitFor()
    const b = call(h, `${OTHER_ID}.greet`)
    await second.waitFor()
    expect(held(realmConn(ID))).toBe(true)
    expect(held(realmConn(OTHER_ID))).toBe(true)
    second.release()
    await b
    await flush(40)
    expect(held(realmConn(ID))).toBe(true)
    expect(held(realmConn(OTHER_ID))).toBe(false)
    first.release()
    await a
    await flush(40)
    expectBalanced()
  })

  it('keeps the scope until the last of several read-only commands settles', async () => {
    const o = openable()
    h = harness({ main: o.main })
    await h.host.sync()
    const a = call(h, `${ID}.greet`, { name: 'a' })
    await o.waitFor('a')
    const b = call(h, `${ID}.greet`, { name: 'b' })
    await o.waitFor('b')
    const conn = realmConn()
    expect(held(conn)).toBe(true)
    o.release('a')
    await a
    await flush(40)
    expect(held(conn), 'b is still open').toBe(true)
    expect(await tryWrite(o.hew())).toBe('read_only_forward')
    o.release('b')
    await b
    await flush(40)
    expectBalanced()
    expect(await tryWrite(o.hew())).toBe('wrote')
  })

  it('never opens a scope for a mutating command on its own', async () => {
    const o = openable()
    h = harness({ main: o.main })
    await h.host.sync()
    expect((await call(h, `${ID}.tag`)).result).toEqual({ done: true })
    expect(o.inTag).toEqual([{ held: false, wrote: 'wrote' }])
    expect(h.scene.api_connection_begin_read_scope).not.toHaveBeenCalled()
    expectBalanced()
  })

  it('lets a mutating command of the same plugin commit while a read-only one is open, and takes the scope back when it settles', async () => {
    const o = openable()
    h = harness({ main: o.main })
    await h.host.sync()
    const reading = call(h, `${ID}.greet`)
    await o.waitFor()
    const conn = realmConn()
    expect(held(conn)).toBe(true)

    const tagged = await call(h, `${ID}.tag`)
    expect(tagged.result).toEqual({ done: true })
    expect(o.inTag).toEqual([{ held: false, wrote: 'wrote' }])
    expect(h.scene.compound_end).toHaveBeenCalledTimes(1)
    expect(h.scene.compound_abort).not.toHaveBeenCalled()

    await flush(40)
    expect(held(conn), 'the read-only command is still open').toBe(true)
    expect(await tryWrite(o.hew())).toBe('read_only_forward')
    o.release()
    await reading
    await flush(40)
    expectBalanced()
  })

  it('takes the scope back when the mutating command beside it is cancelled', async () => {
    const o = openable()
    h = harness({
      list: [{ kind: 'installed', installed: installed(), manifest: withSlowManifest(), previous_version: null }],
      main: (api, H) => {
        o.main(api, H)
        api.commands.handle('slow', () => new Promise(() => {}))
      },
    })
    await h.host.sync()
    const reading = call(h, `${ID}.greet`)
    await o.waitFor()
    const conn = realmConn()
    expect(held(conn)).toBe(true)
    const slow = call(h, `${ID}.slow`)
    await vi.waitFor(() => expect(sent(h, 0, 'forward')).toHaveLength(2))
    expect(held(conn), 'lifted while the mutating command runs').toBe(false)
    getBusy()!.cancel()
    expect((await slow).error?.data?.refusal).toBe('plugin_command_cancelled')
    await flush(40)
    expect(held(conn)).toBe(true)
    o.release()
    await reading
    await flush(40)
    expectBalanced()
  })

  it('opens no scope for a read-only command run inside a mutating one, and opens it if that command outlives the outer one', async () => {
    const finish = gate<unknown>()
    let nested: { held: boolean; wrote: string } | undefined
    let outer: ReturnType<typeof gate<unknown>> | undefined
    h = harness({
      main: (api) => {
        api.commands.handle('tag', () => {
          outer = gate<unknown>()
          void api.transact([{ method: `${ID}.greet`, params: {} }]).catch(() => {})
          return outer.promise
        })
        api.commands.handle('greet', async () => {
          nested = { held: held(pluginConns(h)[0]), wrote: await tryWrite(api) }
          return finish.promise
        })
      },
    })
    await h.host.sync()
    const reply = call(h, `${ID}.tag`)
    await vi.waitFor(() => expect(nested).toBeDefined())
    // The compound is open: the write lands in the one undo entry.
    expect(nested).toEqual({ held: false, wrote: 'wrote' })
    const conn = realmConn()
    outer!.open({ done: true })
    expect((await reply).result).toEqual({ done: true })
    await flush(40)
    expect(held(conn), 'the read-only command is still open').toBe(true)
    finish.open({ greeting: 'late' })
    await flush(60)
    expectBalanced()
  })

  it('ends the scope when a read-only command is cancelled, and the plugin writes again', async () => {
    const o = openable()
    h = harness({ main: o.main })
    await h.host.sync()
    const controller = new AbortController()
    const answer = h.host.serve(forward(), controller.signal)
    await o.waitFor()
    const conn = realmConn()
    expect(held(conn)).toBe(true)
    controller.abort()
    expect(await answer).toEqual({ failed: 'cancelled' })
    await flush(40)
    expect(h.host.states()[ID]).toBe('activated')
    expectBalanced()
    // The handler returns at last (the SDK stops naming its forward).
    o.release()
    await flush(40)
    expectBalanced()
    expect(await tryWrite(o.hew())).toBe('wrote')
  })

  it('leaves no scope behind a command cancelled while its plugin was still starting', async () => {
    const start = gate()
    const o = openable()
    h = harness({ main: o.main, beforeOpen: () => start.promise })
    await h.host.sync()
    const controller = new AbortController()
    const answer = h.host.serve(forward(), controller.signal)
    await flush(20)
    controller.abort()
    expect(await answer).toEqual({ failed: 'cancelled' })
    start.open()
    await vi.waitFor(() => expect(h.host.states()[ID]).toBe('activated'))
    await flush(40)
    expectBalanced()
    expect(await tryWrite(o.hew())).toBe('wrote')
  })

  it('is balanced when a read-only command runs out of time', async () => {
    vi.useFakeTimers()
    h = harness({
      list: [{ kind: 'installed', installed: installed(), manifest: manifest({ contributes: { commands: [{ id: 'greet', class: 'read_only', summary: 's', timeout_ms: 2_000 }] } }), previous_version: null }],
      main: (api) => api.commands.handle('greet', () => new Promise(() => {})),
    })
    await h.host.sync()
    const reply = call(h, `${ID}.greet`)
    await vi.advanceTimersByTimeAsync(10)
    const conn = realmConn()
    expect(held(conn)).toBe(true)
    await vi.advanceTimersByTimeAsync(2_001)
    expect((await reply).error).toMatchObject({ code: -32003, data: { reason: 'timeout' } })
    expect(held(conn)).toBe(false)
    expectBalanced()
  })

  it('is balanced when the plugin crashes or is turned off during a read-only command, and its next realm starts clean', async () => {
    for (const how of ['crash', 'off'] as const) {
      const o = openable()
      h = harness({ main: o.main })
      await h.host.sync()
      const reply = call(h, `${ID}.greet`)
      await o.waitFor()
      const conn = realmConn()
      expect(held(conn), how).toBe(true)
      if (how === 'crash') h.realms[0].send({ t: 'error', message: 'boom' })
      else {
        h.list = listed({ enabled: false })
        await h.host.sync()
      }
      expect((await reply).error, how).toBeDefined()
      await flush(40)
      expect(h.scene.conns.has(conn), how).toBe(false)
      expect(held(conn), how).toBe(false)
      expectBalanced()
      expect(h.logs.filter((l) => l.includes('READ_SCOPE')), how).toEqual([])

      // Turned off and on: the new realm's connection holds nothing, and
      // its mutating command commits.
      h.list = listed({ enabled: false })
      await h.host.sync()
      h.list = listed()
      await h.host.sync()
      expect((await call(h, `${ID}.tag`)).result, how).toEqual({ done: true })
      expect(o.inTag.at(-1), how).toEqual({ held: false, wrote: 'wrote' })
      expectBalanced()
      h.host.dispose()
      setBusy(null)
    }
  })
})

describe('the read scope exports and the Preview wall', () => {
  it('lists both among the plugins feature kernel exports, so the artifact check holds them out of production', () => {
    const registry = JSON.parse(readFileSync(join(ROOT, 'preview-features.json'), 'utf8')) as {
      features: { id: string; loader?: { kernelExports: string[] } }[]
    }
    const exports = registry.features.find((f) => f.id === 'plugins')!.loader!.kernelExports
    expect(exports).toContain('api_connection_begin_read_scope')
    expect(exports).toContain('api_connection_end_read_scope')
  })
})

// ------------------------------------------------------ actions and menus

/** What a window sees when an action is clicked. */
const whenAt = (count = 0, platform: WhenContext['platform'] = 'web'): WhenContext => ({
  selection: { count, kind: count === 0 ? 'none' : 'object', kinds: count === 0 ? [] : ['object'] },
  context: { depth: 0, kind: 'root' },
  tool: { active: 'select' },
  document: { saved: true },
  platform,
})

/** The hello plugin with commands, actions over them and one optional
 *  permission to ask for. `say`, `peek` and `picked` run read-only
 *  commands; `add` and `hold` mutating ones. */
function actionManifest(id = ID, over: Partial<Record<string, unknown>> = {}): PluginManifest {
  return manifest({
    id,
    optionalPermissions: ['view'],
    contributes: {
      commands: [
        { id: 'greet', class: 'read_only', summary: 'Greets.' },
        { id: 'peek', class: 'read_only', summary: 'Peeks.' },
        { id: 'tag', class: 'mutating', summary: 'Adds a tag.' },
        { id: 'hold', class: 'mutating', summary: 'Holds the document.' },
      ],
      actions: [
        { id: 'say', label: 'Say', command: 'greet', args: { name: 'Ada' } },
        { id: 'say-again', label: 'Say again', command: 'greet' },
        { id: 'peek', label: 'Peek', command: 'peek' },
        { id: 'add', label: 'Add', command: 'tag' },
        { id: 'hold', label: 'Hold', command: 'hold' },
        { id: 'picked', label: 'Picked', command: 'greet', when: 'selection.count == 1' },
        { id: 'window', label: 'Window', command: 'ui.open:main' },
        { id: 'tool', label: 'Tool', command: 'tool.activate:pick' },
      ],
      windows: [{ id: 'main', title: 'Main', html: 'ui.html' }],
    },
    ...over,
  })
}

const actionRow = (id = ID, inst: Partial<Installed> = {}, man: Partial<Record<string, unknown>> = {}): Listed => ({
  kind: 'installed',
  installed: installed({ id, optional_granted: [], ...inst }),
  manifest: actionManifest(id, man),
  previous_version: null,
})

/** Asks for a permission as a gated command: `passed` when the activation
 *  gate let it through to the person (who says no), else the refusal. */
async function probe(hew: Hew): Promise<string> {
  try {
    await hew.api.permissions.request({ permissions: ['view'] } as never)
    return 'granted'
  } catch (e) {
    const refusal = (e as { data?: { refusal?: string } }).data?.refusal ?? String(e)
    return refusal === 'request_declined' ? 'passed' : refusal
  }
}

/** A person who always says no, with no minute of refusals after it (the
 *  tests give `declineMs: 0`), so `probe` can be repeated. */
const saysNo: NonNullable<HostEnv['grants']> = { decide: async () => 'declined' }

/** Handlers that stay open until released, recording what they were given. */
function recorder() {
  interface Run {
    command: string
    params: unknown
    origin: unknown
    caller: unknown
    release(value?: unknown): void
    fail(error: unknown): void
  }
  const runs: Run[] = []
  const held = new Set<string>()
  const probes: string[] = []
  /** What each command does before it answers (or waits to be released). */
  const bodies = new Map<string, () => Promise<unknown>>()
  let hew!: Hew
  const main: Main = (api) => {
    hew = api
    for (const command of ['greet', 'peek', 'tag', 'hold']) {
      api.commands.handle(command, async (params, ctx) => {
        let release!: (v?: unknown) => void
        let fail!: (e: unknown) => void
        const gated = new Promise<unknown>((res, rej) => {
          release = (v) => res(v ?? { done: command })
          fail = rej
        })
        runs.push({ command, params, origin: (ctx as { origin?: unknown }).origin, caller: ctx.caller, release, fail })
        const out = await bodies.get(command)?.()
        return held.has(command) ? gated : (out ?? { done: command })
      })
    }
  }
  return { main, runs, held, bodies, probes, hew: () => hew, of: (c: string) => runs.filter((r) => r.command === c) }
}

type ForwardMessage = Extract<HostToRealm, { t: 'forward' }> & { origin?: unknown }
const forwardsSent = (h: Harness, n = 0): ForwardMessage[] => sent(h, n, 'forward') as ForwardMessage[]

/** The first-party connections the host opened for itself. */
const hostOwnConns = (h: Harness): number[] => h.scene.api_connection_open.mock.results.map((r) => r.value as number)

describe('the plugin host, running a plugin action', () => {
  let h: Harness
  beforeEach((ctx) => {
    requiresPreview(ctx, 'plugins')
    setBusy(null)
  })
  afterEach(() => {
    h?.host.dispose()
    vi.useRealTimers()
  })

  async function start(opts: Partial<HarnessOpts> = {}): Promise<ReturnType<typeof recorder>> {
    const r = recorder()
    h = harness({ list: [actionRow()], main: r.main, ...opts })
    await h.host.sync()
    return r
  }
  const run = (action: string, when: WhenContext = whenAt(), plugin = ID) => h.host.runAction(plugin, action, when)

  it("runs the action's command with its args, starting the plugin, and says nothing on success", async () => {
    const r = await start()
    expect(await run('say')).toBe('ran')
    expect(r.runs.map((x) => [x.command, x.params])).toEqual([['greet', { name: 'Ada' }]])
    expect(await run('say-again')).toBe('ran')
    expect(r.runs[1].params).toEqual({})
    expect(h.realms).toHaveLength(1)
    expect(h.toasts).toEqual([])
  })

  it('opens one first-party connection of its own, says hello and attaches on it, uses it for every action, and closes it when disposed', async () => {
    const r = await start()
    r.held.add('greet')
    // Two first clicks at once still open one connection.
    const a = run('say')
    const b = run('peek')
    expect(await b).toBe('ran')
    await vi.waitFor(() => expect(r.of('greet')).toHaveLength(1))
    r.of('greet')[0].release()
    expect(await a).toBe('ran')
    expect(await run('peek')).toBe('ran')
    expect(hostOwnConns(h)).toHaveLength(1)
    const conn = hostOwnConns(h)[0]
    const methods = h.scene.api_dispatch.mock.calls.filter(([c]) => c === conn).map(([, f]) => (JSON.parse(f) as { method: string }).method)
    expect(methods.slice(0, 2)).toEqual(['hew.meta.hello', 'hew.doc.attach'])
    expect(methods.slice(2).sort()).toEqual([`${ID}.greet`, `${ID}.peek`, `${ID}.peek`])
    expect(h.scene.conns.has(conn)).toBe(true)
    h.host.dispose()
    expect(h.scene.api_connection_close).toHaveBeenCalledWith(conn)
    expect(h.scene.conns.has(conn)).toBe(false)
  })

  it('takes no forward for a click once the scene the action connection belongs to is gone', async () => {
    let swapped: ReturnType<typeof fakeScene> | null = null
    const r = recorder()
    h = harness({ list: [actionRow()], main: r.main })
    const first = h.env.scene
    h.env.scene = () => (swapped === null ? first() : (swapped as unknown as Scene))
    await h.host.sync()
    expect(await run('say')).toBe('ran')
    const conn = hostOwnConns(h)[0]
    // A new document in Shop: a new scene, whose connections count from the
    // start again, so another caller there can have the same identity.
    swapped = fakeScene()
    await h.host.serve(forward({ token: 99, caller: { identity: `live:${conn}`, plugin: null, app: null, forward: null } }), new AbortController().signal)
    expect(forwardsSent(h).at(-1)).not.toHaveProperty('origin')
  })

  it('says nothing about an action that a reload of the plugin ended', async () => {
    const r = await start()
    r.held.add('greet')
    const going = run('say')
    await vi.waitFor(() => expect(r.of('greet')).toHaveLength(1))
    await h.host.reload(ID)
    await going
    await flush(60)
    expect(h.toasts).toEqual([])
  })

  it('marks the forward of an action `origin: "user"` for the realm, and leaves the caller as the kernel said it', async () => {
    const r = await start()
    await run('say')
    const message = forwardsSent(h)[0]
    expect(message.origin).toBe('user')
    expect(JSON.parse(message.caller)).toEqual({ identity: `live:${hostOwnConns(h)[0]}`, plugin: null, app: null, forward: null })
    expect(r.runs[0].origin).toBe('user')
  })

  it('marks no other forward: not a socket caller, a forward served for the live bridge, or one a plugin makes while an action runs', async () => {
    const r = await start()
    await run('say')
    await call(h, `${ID}.greet`)
    await h.host.serve(forward({ token: 900, caller: { identity: 'live:999', plugin: null, app: null, forward: null } }), new AbortController().signal)
    r.bodies.set('greet', async () => {
      await r.hew().transact([{ method: `${ID}.peek`, params: {} }])
      return { done: true }
    })
    expect(await run('say')).toBe('ran')
    const marks = forwardsSent(h).map((m) => [m.local, m.origin])
    expect(marks).toEqual([
      ['greet', 'user'],
      ['greet', undefined],
      ['greet', undefined],
      ['greet', 'user'],
      ['peek', undefined],
    ])
    for (const m of forwardsSent(h)) if (m.origin === undefined) expect('origin' in m).toBe(false)
    expect(r.runs.map((x) => x.origin ?? null)).toEqual(['user', null, null, 'user', null])
  })

  it('runs a mutating action inside one compound, on the realm, with the busy notice', async () => {
    const r = await start()
    r.held.add('tag')
    let wrote: string | undefined
    r.bodies.set('tag', async () => (wrote = await tryWrite(r.hew())))
    const done = run('add')
    await vi.waitFor(() => expect(r.of('tag')).toHaveLength(1))
    await vi.waitFor(() => expect(wrote).toBe('wrote'))
    expect(getBusy()?.plugin).toBe(ID)
    r.of('tag')[0].release()
    expect(await done).toBe('ran')
    expect(h.scene.compound_begin).toHaveBeenCalledTimes(1)
    expect(h.scene.compound_end).toHaveBeenCalledTimes(1)
    expect(getBusy()).toBeNull()
  })

  it('does nothing at all for a stale or unusable action: no start, no forward, no toast', async () => {
    const off = 'com.example.off'
    const r = await start({ list: [actionRow(), actionRow(off, { enabled: false })] })
    expect(await run('picked', whenAt(0))).toBe('disabled')
    expect(await run('picked', whenAt(2))).toBe('disabled')
    expect(await run('nothing')).toBe('disabled')
    expect(await run('say', whenAt(), off)).toBe('disabled')
    expect(await run('say', whenAt(), 'com.example.gone')).toBe('disabled')
    // A tool action waits for plugin tools.
    expect(await run('tool')).toBe('disabled')
    await flush(60)
    expect(h.realms).toHaveLength(0)
    expect(r.runs).toEqual([])
    expect(h.toasts).toEqual([])
    expect(await run('picked', whenAt(1))).toBe('ran')
    expect(r.runs).toHaveLength(1)
  })

  it('does nothing once the host is disposed', async () => {
    const r = await start()
    h.host.dispose()
    expect(await run('say')).toBe('disabled')
    expect(r.runs).toEqual([])
  })

  describe('one run in flight for each action', () => {
    it('ignores a second click, even in the same task, until the run settles', async () => {
      const r = await start()
      r.held.add('greet')
      const first = run('say')
      const second = run('say')
      expect(await second).toBe('in_flight')
      await vi.waitFor(() => expect(r.of('greet')).toHaveLength(1))
      expect(await run('say')).toBe('in_flight')
      await flush(60)
      expect(forwardsSent(h)).toHaveLength(1)
      r.of('greet')[0].release()
      expect(await first).toBe('ran')
      const third = run('say')
      await vi.waitFor(() => expect(r.of('greet')).toHaveLength(2))
      r.of('greet')[1].release()
      expect(await third).toBe('ran')
      expect(h.toasts).toEqual([])
    })

    it('is keyed by plugin and action: another action, and the same action id of another plugin, run beside it', async () => {
      const one = recorder()
      const two = recorder()
      one.held.add('greet')
      two.held.add('greet')
      h = harness({ list: [actionRow(), actionRow(OTHER_ID)], mains: { [ID]: one.main, [OTHER_ID]: two.main } })
      await h.host.sync()
      const a = run('say')
      await vi.waitFor(() => expect(one.of('greet')).toHaveLength(1))
      // Same command, another action id.
      const b = run('say-again')
      await vi.waitFor(() => expect(one.of('greet')).toHaveLength(2))
      const c = run('say', whenAt(), OTHER_ID)
      await vi.waitFor(() => expect(two.of('greet')).toHaveLength(1))
      for (const x of [...one.runs, ...two.runs]) x.release()
      expect(await Promise.all([a, b, c])).toEqual(['ran', 'ran', 'ran'])
    })

    it('is released by a refusal, a cancel and the plugin being turned off', async () => {
      const r = await start()
      r.held.add('greet')
      r.held.add('tag')
      const refused = run('say')
      await vi.waitFor(() => expect(r.of('greet')).toHaveLength(1))
      r.of('greet')[0].fail(new HewRefusal('not_today', 'Not today.'))
      expect(await refused).toBe('failed')

      const cancelled = run('add')
      await vi.waitFor(() => expect(r.of('tag')).toHaveLength(1))
      getBusy()!.cancel()
      expect(await cancelled).toBe('cancelled')

      const again = run('add')
      await vi.waitFor(() => expect(r.of('tag')).toHaveLength(2))
      h.list = [actionRow(ID, { enabled: false })]
      await h.host.sync()
      await again
      expect(getBusy()).toBeNull()

      h.list = [actionRow()]
      await h.host.sync()
      const after = run('say')
      await vi.waitFor(() => expect(r.of('greet')).toHaveLength(2))
      r.of('greet')[1].release()
      expect(await after).toBe('ran')
    })
  })

  describe('while the document is busy', () => {
    it('drops the click at once and never runs it later', async () => {
      const r = await start()
      r.held.add('hold')
      const holding = call(h, `${ID}.hold`)
      await vi.waitFor(() => expect(r.of('hold')).toHaveLength(1))
      expect(h.scene.busy()).toBe(true)
      // The very first click of the window: nothing waits for the document.
      let outcome: string | undefined
      void run('say').then((o) => (outcome = o))
      await flush(60)
      expect(outcome).toBe('busy')
      expect(await run('add')).toBe('busy')
      r.of('hold')[0].release()
      await holding
      await flush(80)
      expect(r.runs.map((x) => x.command)).toEqual(['hold'])
      expect(h.toasts).toEqual([])
      expect(await run('say')).toBe('ran')
    })

    it('drops it after the action connection is open too', async () => {
      const r = await start()
      await run('say')
      r.held.add('hold')
      const holding = run('hold')
      await vi.waitFor(() => expect(r.of('hold')).toHaveLength(1))
      expect(await run('say')).toBe('busy')
      r.of('hold')[0].release()
      await holding
      await flush(80)
      expect(r.of('greet')).toHaveLength(1)
    })
  })

  describe('and the state of its plugin', () => {
    it('wakes a plugin unloaded for sitting idle', async () => {
      const r = await start({ timings: { pingMs: 10, idleMs: 60, drainMs: 200 } })
      await run('say')
      await vi.waitFor(() => expect(h.host.states()[ID]).toBe('enabled'))
      expect(await run('say')).toBe('ran')
      expect(h.realms).toHaveLength(2)
      expect(r.of('greet')).toHaveLength(2)
      expect(forwardsSent(h, 1)[0].origin).toBe('user')
    })

    // D24: a click while the plugin starts is queued, not lost.
    describe('a click while the plugin is still starting', () => {
      /** Started by the first click and held in `activating` until `open`. */
      async function starting(opts: Partial<HarnessOpts> = {}) {
        const open = gate()
        const r = await start({ beforeOpen: () => open.promise, ...opts })
        const first = run('say')
        await vi.waitFor(() => expect(h.host.states()[ID]).toBe('activating'))
        return { r, first, open: () => open.open() }
      }
      const ran = (r: ReturnType<typeof recorder>) => r.runs.map((x) => [x.command, x.params])

      it('runs the queued actions once the plugin has started, in click order, as the person\'s own', async () => {
        const { r, first, open } = await starting()
        expect(await run('peek')).toBe('starting')
        expect(await run('say-again')).toBe('starting')
        await flush(60)
        expect(r.runs).toEqual([])
        open()
        expect(await first).toBe('ran')
        await vi.waitFor(() => expect(r.runs).toHaveLength(3))
        expect(ran(r)).toEqual([
          ['greet', { name: 'Ada' }],
          ['peek', {}],
          ['greet', {}],
        ])
        expect(r.runs.map((x) => x.origin)).toEqual(['user', 'user', 'user'])
        expect(h.toasts).toEqual([])
      })

      it('runs the same action once however often it is clicked, and again when clicked later', async () => {
        const { r, first, open } = await starting()
        for (const action of ['peek', 'peek', 'say', 'peek']) await run(action)
        open()
        await first
        await vi.waitFor(() => expect(r.of('peek')).toHaveLength(1))
        await flush(60)
        expect(ran(r).map(([c]) => c)).toEqual(['greet', 'peek'])
        expect(await run('peek')).toBe('ran')
        expect(r.of('peek')).toHaveLength(2)
      })

      it('queues clicks when something other than a click started the plugin', async () => {
        const open = gate()
        const r = await start({ beforeOpen: () => open.promise })
        const called = call(h, `${ID}.greet`)
        await vi.waitFor(() => expect(h.host.states()[ID]).toBe('activating'))
        expect(await run('peek')).toBe('starting')
        expect(await run('say')).toBe('starting')
        expect(await run('peek')).toBe('starting')
        open.open()
        await called
        await vi.waitFor(() => expect(r.runs).toHaveLength(3))
        await flush(60)
        // The socket call's own run, and the two clicks in their order.
        expect(r.runs.filter((x) => x.origin !== 'user').map((x) => x.command)).toEqual(['greet'])
        expect(r.runs.filter((x) => x.origin === 'user').map((x) => x.command)).toEqual(['peek', 'greet'])
      })

      it('loses none of the queue when a queued action writes', async () => {
        const { r, first, open } = await starting()
        expect(await run('add')).toBe('starting')
        expect(await run('peek')).toBe('starting')
        open()
        await first
        await vi.waitFor(() => expect(r.runs).toHaveLength(3))
        expect(r.runs.map((x) => x.command)).toEqual(['greet', 'tag', 'peek'])
        expect(h.toasts).toEqual([])
      })

      it('queues nothing while the document is held: the click is `busy` and never runs', async () => {
        const { r, first, open } = await starting()
        h.scene.compounds.push({ kernel: 999n, forward: 999 })
        expect(await run('peek')).toBe('busy')
        h.scene.compounds.pop()
        open()
        await first
        await flush(60)
        expect(r.of('peek')).toHaveLength(0)
      })

      it.each(['a click', 'a socket call'])('says once that it stopped when the start %s began fails, and drops the queue', async (starter) => {
        let fail!: (e: unknown) => void
        const failing = new Promise<void>((_, reject) => (fail = reject))
        let starts = 0
        const r = await start({ beforeOpen: async () => (++starts === 1 ? failing : undefined) })
        const first = starter === 'a click' ? run('say') : call(h, `${ID}.greet`)
        await vi.waitFor(() => expect(h.host.states()[ID]).toBe('activating'))
        await run('peek')
        await run('say-again')
        fail(new Error('the frame never answered'))
        await first
        await flush(80)
        expect(h.host.states()[ID]).toBe('crashed')
        expect(r.runs).toEqual([])
        expect(h.toasts).toEqual(['Hello stopped working. To start it again, turn it off and on in Library > Plugins.'])
        // Turned off and on again: what was queued does not come back.
        h.list = [actionRow(ID, { enabled: false })]
        await h.host.sync()
        h.list = [actionRow()]
        await h.host.sync()
        expect(await run('say')).toBe('ran')
        await flush(60)
        expect(r.runs.map((x) => x.command)).toEqual(['greet'])
        expect(h.toasts).toHaveLength(1)
      })

      const NOT_STARTED = 'Hello did not start, so this did not run. Try again.'

      it('says once that the plugin did not start, however many actions were queued, and drops them', async () => {
        const r = recorder()
        // The desktop shell has not given the document an id by the start timeout.
        h = harness({ list: [actionRow()], main: r.main, platform: 'desktop', documentId: null, timings: { startMs: 250 } })
        await h.host.sync()
        const first = run('say')
        await vi.waitFor(() => expect(h.host.states()[ID]).toBe('activating'))
        expect(await run('peek')).toBe('starting')
        expect(await run('say-again')).toBe('starting')
        await first
        await flush(80)
        expect(h.host.states()[ID]).toBe('enabled')
        expect(r.runs).toEqual([])
        expect(h.toasts).toEqual([NOT_STARTED])
      })

      /** A start held at the read of the main script, with `peek` queued. */
      async function atTheRead(then?: () => never) {
        const read = gate()
        const r = await start({
          timings: { startMs: 250 },
          readFile: async (id) => {
            await read.promise
            then?.()
            return new TextEncoder().encode(id).buffer as ArrayBuffer
          },
        })
        const first = run('say')
        await vi.waitFor(() => expect(h.host.states()[ID]).toBe('activating'))
        expect(await run('peek')).toBe('starting')
        return { r, first, open: () => read.open() }
      }

      it('says once that a plugin the start found blocked cannot run, with why, and drops the queue', async () => {
        const { r, first, open } = await atTheRead(() => {
          throw new PluginError('developer_mode_off', 'developer mode is off')
        })
        open()
        await first
        await flush(80)
        expect(h.host.states()[ID]).toBe('blocked')
        expect(r.runs).toEqual([])
        expect(h.toasts).toHaveLength(1)
        // The reason is the wording the plugin's row shows for the block.
        expect(h.toasts[0]).toMatch(/^Hello cannot run right now\. \S.*developer mode/i)
      })

      it('drops the queue without a word when the document was replaced during the start', async () => {
        const { r, first, open } = await atTheRead()
        // The start has to wait to say hello, and meanwhile the scene goes.
        h.scene.compounds.push({ kernel: 999n, forward: 999 })
        open()
        await flush(30)
        const next = fakeScene()
        h.env.scene = () => next as unknown as Scene
        await first
        await flush(80)
        expect(r.runs).toEqual([])
        expect(h.toasts).toEqual([])
      })

      it('runs the queue one at a time: the next starts when the one before has ended', async () => {
        const { r, first, open } = await starting()
        r.held.add('peek')
        expect(await run('peek')).toBe('starting')
        expect(await run('say-again')).toBe('starting')
        open()
        await first
        await vi.waitFor(() => expect(r.of('peek')).toHaveLength(1))
        await flush(80)
        expect(r.runs.map((x) => x.command)).toEqual(['greet', 'peek'])
        r.of('peek')[0].release()
        await vi.waitFor(() => expect(r.runs.map((x) => x.command)).toEqual(['greet', 'peek', 'greet']))
      })

      it('checks each queued action again with the `when` of that moment, drops one that no longer holds without a toast, and goes on', async () => {
        let current = whenAt(1)
        const { r, first, open } = await starting({ env: { whenContext: () => current } })
        expect(await run('picked', whenAt(1))).toBe('starting')
        expect(await run('peek', whenAt(1))).toBe('starting')
        current = whenAt(0)
        open()
        await first
        await vi.waitFor(() => expect(r.of('peek')).toHaveLength(1))
        await flush(60)
        expect(r.runs.map((x) => x.command)).toEqual(['greet', 'peek'])
        expect(h.toasts).toEqual([])
        expect(h.logs.some((l) => l.includes(ID) && l.includes('picked'))).toBe(true)
      })

      it('waits, with the queue, for a document something else holds', async () => {
        const { r, first, open } = await starting()
        expect(await run('peek')).toBe('starting')
        h.scene.compounds.push({ kernel: 999n, forward: 999 })
        open()
        await flush(80)
        expect(r.of('peek')).toHaveLength(0)
        h.scene.compounds.pop()
        notifyBusy()
        await first
        await vi.waitFor(() => expect(r.of('peek')).toHaveLength(1))
        expect(h.toasts).toEqual([])
      })

      it('shows the busy notice once and drops the rest when the document is still held after `startMs`', async () => {
        const { r, first, open } = await starting({ timings: { startMs: 150 } })
        expect(await run('peek')).toBe('starting')
        expect(await run('say-again')).toBe('starting')
        const before = getBusyPulse()
        h.scene.compounds.push({ kernel: 999n, forward: 999 })
        open()
        // Real time, past `startMs`: microtasks alone do not run its timer.
        await new Promise((resolve) => setTimeout(resolve, 400))
        expect(getBusyPulse()).toBe(before + 1)
        h.scene.compounds.pop()
        notifyBusy()
        await first
        await flush(80)
        expect(r.of('peek')).toHaveLength(0)
        expect(r.of('greet').length).toBeLessThanOrEqual(1)
        expect(getBusyPulse()).toBe(before + 1)
      })

      it('answers `starting` for an action already queued even while the document is held, and `busy` for another', async () => {
        const { r, first, open } = await starting()
        expect(await run('peek')).toBe('starting')
        h.scene.compounds.push({ kernel: 999n, forward: 999 })
        expect(await run('peek')).toBe('starting')
        expect(await run('say-again')).toBe('busy')
        h.scene.compounds.pop()
        open()
        await first
        await vi.waitFor(() => expect(r.of('peek')).toHaveLength(1))
        await flush(60)
        expect(r.runs.map((x) => x.command)).toEqual(['greet', 'peek'])
      })

      it('queues nothing behind a first click that writes: the document is held during the start', async () => {
        const open = gate()
        const r = await start({ beforeOpen: () => open.promise })
        const first = run('add')
        await vi.waitFor(() => expect(h.host.states()[ID]).toBe('activating'))
        expect(await run('peek')).toBe('busy')
        open.open()
        expect(await first).toBe('ran')
        await flush(60)
        expect(r.of('peek')).toHaveLength(0)
      })

      it.each([
        ['turned off', [actionRow(ID, { enabled: false })]],
        ['uninstalled', [] as Listed[]],
      ])('drops the queue without a word when the plugin is %s', async (_what, list) => {
        const { r, first, open } = await starting()
        expect(await run('peek')).toBe('starting')
        h.list = list
        await h.host.sync()
        open()
        await first
        await flush(80)
        expect(r.runs).toEqual([])
        expect(h.toasts).toEqual([])
        h.list = [actionRow()]
        await h.host.sync()
        expect(await run('say')).toBe('ran')
        await flush(60)
        expect(r.runs.map((x) => x.command)).toEqual(['greet'])
      })
    })

    it('runs nothing of a crashed plugin', async () => {
      const r = await start()
      await run('say')
      h.realms[0].send({ t: 'error', message: 'boom' })
      await flush(40)
      const toasts = h.toasts.length
      expect(await run('say')).toBe('disabled')
      expect(r.runs).toHaveLength(1)
      expect(h.toasts).toHaveLength(toasts)
    })

    it('runs nothing of a blocked plugin', async () => {
      const r = await start({ list: [actionRow(ID, { source: { kind: 'dir', path: '/p' } })], devMode: async () => false })
      expect(h.host.states()[ID]).toBe('blocked')
      expect(await run('say')).toBe('disabled')
      expect(r.runs).toEqual([])
      expect(h.toasts).toEqual([])
    })
  })

  describe('in Shop', () => {
    it('runs nothing that opens a window or whose command is mutating, and runs the rest', async () => {
      const r = await start({ platform: 'shop' })
      for (const action of ['add', 'hold', 'window']) expect(await run(action, whenAt(0, 'shop')), action).toBe('disabled')
      await flush(60)
      expect(r.runs).toEqual([])
      expect(h.realms).toHaveLength(0)
      expect(h.toasts).toEqual([])
      expect(await run('say', whenAt(0, 'shop'))).toBe('ran')
    })
  })

  describe('and how it ends', () => {
    it("toasts a refusal once, under the plugin's name", async () => {
      await start({
        main: (hew, H) =>
          hew.commands.handle('greet', () => {
            throw new H('nothing_to_list', 'Select a part first.')
          }),
      })
      expect(await run('say')).toBe('failed')
      expect(h.toasts).toEqual(['Hello: Select a part first.'])
      expect(h.host.states()[ID]).toBe('activated')
    })

    it('cleans and caps what the plugin wrote, in its name and its explanation', async () => {
      await start({
        list: [actionRow(ID, {}, { name: 'Hel‮lo\nPlugin' })],
        main: (hew, H) =>
          hew.commands.handle('greet', () => {
            throw new H('nothing', `‮evil\n\ttext ${'x'.repeat(1_500)}`)
          }),
      })
      await run('say')
      expect(h.toasts).toHaveLength(1)
      expect(h.toasts[0].startsWith('Hello Plugin: evil text x')).toBe(true)
      expect(h.toasts[0]).not.toMatch(/[‮\n\t]/)
      expect(h.toasts[0].length).toBeLessThanOrEqual(400)
    })

    it('says so when the plugin has no handler, and logs it', async () => {
      await start({ main: () => {} })
      expect(await run('say')).toBe('failed')
      expect(h.toasts).toHaveLength(1)
      expect(h.toasts[0]).toMatch(/^Hello: The plugin has no handler for this action/)
      expect(h.logs.some((l) => l.includes(ID) && l.includes('handler'))).toBe(true)
    })

    it('adds no second toast when the plugin crashes during the action', async () => {
      let entered = false
      await start({
        main: (hew) =>
          hew.commands.handle('greet', () => {
            entered = true
            return new Promise(() => {})
          }),
      })
      const done = run('say')
      await vi.waitFor(() => expect(entered).toBe(true))
      // An error outside any command still stops the plugin.
      h.realms[0].send({ t: 'error', message: 'boom' })
      expect(await done).toBe('failed')
      await flush(60)
      expect(h.host.states()[ID]).toBe('crashed')
      expect(h.toasts).toEqual(['Hello stopped working. To start it again, turn it off and on in Library > Plugins.'])
    })

    it('says nothing when the person cancels', async () => {
      const r = await start()
      r.held.add('tag')
      const done = run('add')
      await vi.waitFor(() => expect(r.of('tag')).toHaveLength(1))
      getBusy()!.cancel()
      expect(await done).toBe('cancelled')
      expect(h.toasts).toEqual([])
      expect(h.scene.compound_abort).toHaveBeenCalledTimes(1)
    })
  })
})

describe('the plugin host, a click as a user activation', () => {
  let h: Harness
  beforeEach((ctx) => {
    requiresPreview(ctx, 'plugins')
    setBusy(null)
  })
  afterEach(() => {
    h?.host.dispose()
    vi.useRealTimers()
  })

  let clock = 0
  const sched: HostScheduler = { now: () => clock, later: (fn) => queueMicrotask(fn) }

  /** `greet` probes the gate `times` times when `inside` says so. */
  async function start(opts: Partial<HarnessOpts> = {}) {
    clock = 1_000_000
    const r = recorder()
    let times = 0
    r.bodies.set('greet', async () => {
      const n = times
      for (let i = 0; i < n; i++) r.probes.push(await probe(r.hew()))
    })
    h = harness({ list: [actionRow()], main: r.main, grants: saysNo, sched, timings: { declineMs: 0 }, ...opts })
    await h.host.sync()
    return { ...r, probing: (n: number) => (times = n) }
  }
  const run = (action = 'say') => h.host.runAction(ID, action, whenAt())

  it('lets the command it starts through the gate, on a plugin that was not running', async () => {
    const r = await start()
    r.probing(1)
    expect(await run()).toBe('ran')
    expect(r.probes).toEqual(['passed'])
  })

  it('is not given by a call from anywhere else', async () => {
    const r = await start()
    r.probing(1)
    await call(h, `${ID}.greet`)
    expect(r.probes).toEqual(['no_user_activation'])
  })

  it('keeps the forward activated for as long as it runs: past the 5 seconds, and for more than one gated call', async () => {
    const r = await start()
    r.held.add('greet')
    const done = run()
    await vi.waitFor(() => expect(r.of('greet')).toHaveLength(1))
    clock += 60_000
    expect(await probe(r.hew())).toBe('passed')
    // Passing spent the stamp, never the forward's own activation.
    expect(await probe(r.hew())).toBe('passed')
    r.of('greet')[0].release()
    await done
    await flush(40)
    expect(await probe(r.hew())).toBe('no_user_activation')
  })

  it('stamps an activation that outlives a command which asked for nothing, once, for 5 seconds', async () => {
    const r = await start()
    await run()
    clock += 4_900
    expect(await probe(r.hew())).toBe('passed')
    expect(await probe(r.hew())).toBe('no_user_activation')
    await run()
    clock += 5_001
    expect(await probe(r.hew())).toBe('no_user_activation')
  })

  it('has its stamp spent by a gated call that passes while the forward is in flight', async () => {
    const r = await start()
    r.probing(1)
    expect(await run()).toBe('ran')
    expect(r.probes).toEqual(['passed'])
    // Well inside the 5 seconds, and nothing in flight: spent.
    expect(await probe(r.hew())).toBe('no_user_activation')
  })

  it('ends with the forward however it ends', async () => {
    const r = await start()
    r.held.add('tag')
    const done = h.host.runAction(ID, 'add', whenAt())
    await vi.waitFor(() => expect(r.of('tag')).toHaveLength(1))
    getBusy()!.cancel()
    await done
    // The handler returns at last, so the SDK stops naming its forward.
    r.of('tag')[0].release()
    await flush(40)
    clock += 5_001
    expect(await probe(r.hew())).toBe('no_user_activation')
  })

  it("is the plugin's own: another plugin its command calls is not activated", async () => {
    const other = recorder()
    let theirs: string | undefined
    other.bodies.set('greet', async () => (theirs = await probe(other.hew())))
    const mine = recorder()
    mine.bodies.set('greet', async () => {
      await mine.hew().transact([{ method: `${OTHER_ID}.greet`, params: {} }])
    })
    await start({ list: [actionRow(), actionRow(OTHER_ID)], mains: { [ID]: mine.main, [OTHER_ID]: other.main } })
    expect(await run()).toBe('ran')
    expect(theirs).toBe('no_user_activation')
  })

  it('stamps for a click that only opens a window', async () => {
    const r = await start()
    await call(h, `${ID}.peek`)
    await run('window')
    expect(await probe(r.hew())).toBe('passed')
  })

  it('does not stamp for a stale item whose `when` no longer holds', async () => {
    const r = await start()
    await call(h, `${ID}.peek`)
    expect(await run('picked')).toBe('disabled')
    expect(await probe(r.hew())).toBe('no_user_activation')
  })

  it('stamps from the plugin\'s own UI whatever its state, so a click that wakes it counts', async () => {
    const r = await start()
    r.probing(1)
    expect(h.host.states()[ID]).toBe('enabled')
    h.host.noteUserActivation(ID)
    await call(h, `${ID}.greet`)
    expect(r.probes).toEqual(['passed'])
  })

  it('forgets the stamp when the plugin is turned off', async () => {
    const r = await start()
    h.host.noteUserActivation(ID)
    h.list = [actionRow(ID, { enabled: false })]
    await h.host.sync()
    h.list = [actionRow()]
    await h.host.sync()
    await call(h, `${ID}.peek`)
    expect(await probe(r.hew())).toBe('no_user_activation')
  })
})

describe('the plugin host, what it writes to the contributions store', () => {
  let h: Harness
  beforeEach((ctx) => {
    requiresPreview(ctx, 'plugins')
    setBusy(null)
  })
  afterEach(() => {
    h?.host.dispose()
    vi.useRealTimers()
  })

  const ids = (store: ContributionStore) => store.snapshot().plugins.map((p) => p.id)
  const stateOf = (store: ContributionStore, id = ID) => store.snapshot().plugins.find((p) => p.id === id)?.state

  it('publishes the enabled plugins by id, with their manifests, and the name of every installed one', async () => {
    const store = createContributionStore()
    const changed = vi.fn()
    store.subscribe(changed)
    h = harness({
      contributions: store,
      list: [
        actionRow(OTHER_ID),
        actionRow('com.example.zed', { enabled: false }, { name: 'Zed' }),
        { kind: 'unreadable', id: 'com.example.bad', reason: 'x' },
        actionRow(),
      ],
    })
    await h.host.sync()
    expect(ids(store)).toEqual([ID, OTHER_ID])
    expect(store.snapshot().plugins[0].manifest.contributes?.actions?.[0].id).toBe('say')
    expect(store.snapshot().plugins[0]).toMatchObject({ state: 'enabled', blocked: null })
    expect(store.snapshot().names.get('com.example.zed')).toBe('Zed')
    expect(store.snapshot().names.has('com.example.bad')).toBe(false)
    expect(changed).toHaveBeenCalled()
  })

  it('reads the icons again when the manifest changes with the same version and grant, and asks for no more than an icon may be', async () => {
    const store = createContributionStore()
    let art = 'one'
    const asked: [string, number | undefined][] = []
    const withIcons = (paths: Record<string, string>): Listed =>
      actionRow(ID, {}, { contributes: { actions: Object.entries(paths).map(([id, icon]) => ({ id, label: id, command: 'greet', icon })) } })
    h = harness({
      contributions: store,
      list: [withIcons({ a: 'icons/a.svg', gone: 'icons/gone.svg' })],
      readFile: async (_id, path, maxBytes) => {
        asked.push([path, maxBytes])
        return new TextEncoder().encode(`${path} ${art}`).buffer as ArrayBuffer
      },
    })
    const icons = () => Object.fromEntries([...(store.snapshot().plugins[0]?.icons ?? [])].map(([k, v]) => [k, atob(v.split(',')[1])]))
    await h.host.sync()
    await vi.waitFor(() => expect(Object.keys(icons())).toHaveLength(2))
    art = 'two'
    h.list = [withIcons({ a: 'icons/a.svg', n: 'icons/new.svg' })]
    await h.host.sync()
    await vi.waitFor(() => expect(icons()).toEqual({ 'icons/a.svg': 'icons/a.svg two', 'icons/new.svg': 'icons/new.svg two' }))
    expect(asked.map(([, max]) => max)).toEqual(asked.map(() => 64 * 1024))
    // The same manifest again reads nothing.
    const reads = asked.length
    await h.host.sync()
    await flush(40)
    expect(asked).toHaveLength(reads)
  })

  it('tells its subscribers as a plugin starts, goes idle and crashes, and keeps a crashed one', async () => {
    const store = createContributionStore()
    const seen: (string | undefined)[] = []
    store.subscribe(() => {
      const state = stateOf(store)
      if (seen.at(-1) !== state) seen.push(state)
    })
    h = harness({ contributions: store, list: [actionRow()], timings: { pingMs: 10, idleMs: 60, drainMs: 200 } })
    await h.host.sync()
    await call(h, `${ID}.greet`)
    await vi.waitFor(() => expect(stateOf(store)).toBe('enabled'))
    await call(h, `${ID}.greet`)
    h.realms[1].send({ t: 'error', message: 'boom' })
    await flush(40)
    expect(seen).toEqual(['enabled', 'activating', 'activated', 'enabled', 'activating', 'activated', 'crashed'])
    // A sync that changes nothing leaves it crashed and listed.
    await h.host.sync()
    expect(stateOf(store)).toBe('crashed')
  })

  it('publishes why a plugin is blocked', async () => {
    const store = createContributionStore()
    h = harness({ contributions: store, list: [actionRow(ID, { source: { kind: 'dir', path: '/p' } })], devMode: async () => false })
    await h.host.sync()
    expect(store.snapshot().plugins[0]).toMatchObject({ id: ID, state: 'blocked', blocked: 'needs_developer_mode' })
  })

  it('drops a disabled or uninstalled plugin, keeps the order when it returns, and leaves nothing stale over five rounds', async () => {
    const store = createContributionStore()
    const both = [actionRow(), actionRow(OTHER_ID)]
    h = harness({ contributions: store, list: both })
    await h.host.sync()
    for (let round = 0; round < 5; round++) {
      h.list = [actionRow(ID, { enabled: false }), actionRow(OTHER_ID)]
      await h.host.sync()
      expect(ids(store)).toEqual([OTHER_ID])
      h.list = both
      await h.host.sync()
      expect(ids(store)).toEqual([ID, OTHER_ID])
      h.list = [actionRow(OTHER_ID)]
      await h.host.sync()
      expect(ids(store)).toEqual([OTHER_ID])
      expect(store.snapshot().names.has(ID)).toBe(false)
      h.list = both
      await h.host.sync()
    }
  })

  it('keeps what it published when the list cannot be read', async () => {
    const store = createContributionStore()
    h = harness({ contributions: store, list: [actionRow()] })
    await h.host.sync()
    h.env.store.list = async () => {
      throw new PluginError('io', 'the disk is busy')
    }
    await h.host.sync()
    expect(ids(store)).toEqual([ID])
  })

  it('empties the store when the host stops, so a window with the switch off shows nothing', async () => {
    const store = createContributionStore()
    h = harness({ contributions: store, list: [actionRow()] })
    await h.host.sync()
    const changed = vi.fn()
    store.subscribe(changed)
    h.host.dispose()
    expect(store.snapshot().plugins).toEqual([])
    expect(changed).toHaveBeenCalled()
  })

  it("is each window's own: a crash in one leaves the other's items alone", async () => {
    const first = createContributionStore()
    const second = createContributionStore()
    h = harness({ contributions: first, list: [actionRow()] })
    const other = harness({ contributions: second, list: [actionRow()] })
    await h.host.sync()
    await other.host.sync()
    await call(h, `${ID}.greet`)
    h.realms[0].send({ t: 'error', message: 'boom' })
    await flush(40)
    expect(stateOf(first)).toBe('crashed')
    expect(stateOf(second)).toBe('enabled')
    other.host.dispose()
  })

  describe('icons', () => {
    const SVG = '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1 1"/>'
    const withIcons = (): Listed =>
      actionRow(ID, {}, {
        contributes: {
          commands: [{ id: 'greet', class: 'read_only', summary: 'Greets.' }],
          actions: [
            { id: 'a', label: 'A', command: 'greet', icon: 'icons/a.svg' },
            { id: 'b', label: 'B', command: 'greet', icon: { light: 'icons/b.svg', dark: 'icons/gone.svg' } },
            { id: 'c', label: 'C', command: 'greet', icon: 'icons/big.svg' },
          ],
        },
      })
    const files = async (id: string, path: string): Promise<ArrayBuffer> => {
      if (path === 'icons/a.svg' || path === 'icons/b.svg') return new TextEncoder().encode(SVG).buffer as ArrayBuffer
      if (path === 'icons/big.svg') return new TextEncoder().encode(`<svg>${' '.repeat(64 * 1024)}</svg>`).buffer as ArrayBuffer
      if (path === 'icons/gone.svg') throw new PluginError('package_path_invalid', 'no such file')
      return new TextEncoder().encode(id).buffer as ArrayBuffer
    }
    const icons = (store: ContributionStore) => store.snapshot().plugins[0]?.icons

    it('reads each action icon into a data: URL, leaving out one that cannot be read or is over 64 KiB', async () => {
      const store = createContributionStore()
      h = harness({ contributions: store, list: [withIcons()], readFile: files })
      await h.host.sync()
      await vi.waitFor(() => expect([...(icons(store)?.keys() ?? [])].sort()).toEqual(['icons/a.svg', 'icons/b.svg']))
      await flush(40)
      expect([...icons(store)!.keys()].sort()).toEqual(['icons/a.svg', 'icons/b.svg'])
      for (const url of icons(store)!.values()) {
        expect(url.startsWith('data:image/svg+xml;base64,')).toBe(true)
        expect(atob(url.slice(url.indexOf(',') + 1))).toBe(SVG)
      }
      // Reading icons starts no plugin.
      expect(h.realms).toHaveLength(0)
    })

    it('does not bring back a plugin turned off while its icons were being read', async () => {
      const store = createContributionStore()
      const slow = gate()
      h = harness({
        contributions: store,
        list: [withIcons()],
        readFile: async (id, path) => {
          await slow.promise
          return files(id, path)
        },
      })
      await h.host.sync()
      expect(ids(store), 'listed before its icons are read').toEqual([ID])
      h.list = [actionRow(ID, { enabled: false })]
      await h.host.sync()
      slow.open()
      await flush(80)
      expect(ids(store)).toEqual([])
    })
  })

  describe('private UI state', () => {
    it('is swept to the ids of a successful listing, disabled and unreadable ones included', async () => {
      const swept: string[][] = []
      h = harness({
        sweepUiState: (present) => swept.push([...present].sort()),
        list: [actionRow(), actionRow(OTHER_ID, { enabled: false }), { kind: 'unreadable', id: 'com.example.bad', reason: 'x' }],
      })
      await h.host.sync()
      expect(swept.at(-1)).toEqual(['com.example.bad', ID, OTHER_ID])
      h.list = [actionRow()]
      await h.host.sync()
      expect(swept.at(-1)).toEqual([ID])
    })

    it('is not swept when the list cannot be read', async () => {
      const sweep = vi.fn()
      h = harness({ sweepUiState: sweep })
      h.env.store.list = async () => {
        throw new PluginError('io', 'the disk is busy')
      }
      await h.host.sync()
      expect(sweep).not.toHaveBeenCalled()
    })
  })
})

// ------------------------------------------------------------------ surfaces

/**
 * A plugin's windows, host side (CB-SURFACE-CONTRACT.md sections 4, 5 and
 * 9), and what a window may do with keys (6.3, 6.4). Numbers in names are
 * the contract's numbered rules. The `hew.ui.*` commands and the window
 * events are not here.
 */
describe('the plugin host, surfaces', () => {
  let h: Harness
  beforeEach((ctx) => {
    requiresPreview(ctx, 'plugins')
    setBusy(null)
  })
  afterEach(() => {
    h?.host.dispose()
    vi.useRealTimers()
  })

  const WINDOWS = [
    { id: 'main', title: 'Main‮ window', html: 'ui/index.html' },
    { id: 'tools', title: 'Tools', html: 'ui/tools.html' },
  ]
  const PAGE = '<!doctype html><p>a page</p>'

  const windowed = (over: Partial<Installed> = {}, windows: unknown[] = WINDOWS): Listed[] => [
    {
      kind: 'installed',
      installed: installed({ optional_granted: [], ...over }),
      manifest: manifest({
        ...(over.version === undefined ? {} : { version: over.version }),
        // `on_surface_open` is not named: opening a window does not ask the
        // manifest (P2-16).
        activation: [],
        optionalPermissions: ['model.write', 'view'],
        contributes: { commands: [{ id: 'greet', class: 'read_only', summary: 'Greets.' }], windows },
      }),
      previous_version: null,
    },
  ]

  /** The package: a page for every `.html` path, and the plugin's id for
   *  anything else (the fake realm knows its main script by it). */
  const packageFile = async (id: string, path: string): Promise<ArrayBuffer> =>
    new TextEncoder().encode(path.endsWith('.html') ? PAGE : path.endsWith('.js') && path !== 'dist/background.js' ? `// ${path}` : id).buffer as ArrayBuffer

  async function begin(opts: HarnessOpts = {}): Promise<void> {
    h = harness({ list: windowed(), readFile: packageFile, ...opts })
    await h.host.sync()
  }

  /** Lets queued messages and microtasks run, under real or fake timers. */
  const settle = async (): Promise<void> => {
    if (vi.isFakeTimers()) await vi.advanceTimersByTimeAsync(1)
    else await new Promise((r) => setTimeout(r, 5))
    await flush(40)
  }

  const posted = (s: FakeSurface, t: string): Wire[] => s.posted.filter((p) => p.message.t === t).map((p) => p.message)
  const toRealm = (t: string, realm = 0): Wire[] => (h.realms[realm]?.toRealm ?? []).filter((m) => m.t === t) as unknown as Wire[]
  const logged = (text: string): string[] => h.logs.filter((l) => l.includes(text))

  const openCall = (window = 'main', params?: unknown): void => {
    // How a refused open is answered is the caller's business, not these cases'.
    void Promise.resolve(h.host.openWindow(ID, window, params)).catch(() => {})
  }

  /** Opens a window and waits until the host has started its surface. */
  async function open(window = 'main', params?: unknown): Promise<FakeSurface> {
    const before = h.surfaces.length
    openCall(window, params)
    for (let i = 0; i < 40; i++) {
      await settle()
      const s = h.surfaces[before]
      if (s !== undefined && posted(s, 'surface_start').length === 1) return s
    }
    throw new Error(`no surface was started for ${window}: ${h.logs.join(' | ')}`)
  }

  async function openReady(window = 'main', params?: unknown): Promise<FakeSurface> {
    const s = await open(window, params)
    s.send({ t: 'ready' })
    await settle()
    return s
  }

  /** That the window closed as 9.2 closes one, with `reason`, and the
   *  plugin runs on. */
  function expectClosed(s: FakeSurface, reason: 'user' | 'plugin' | 'host', window = 'main'): void {
    const surface = posted(s, 'surface_start')[0].surface
    expect(toRealm('surface_gone')).toEqual([{ t: 'surface_gone', window, surface, reason }])
    expect(s.removed).toBe(true)
    expect(h.host.openWindows(ID)).not.toContain(window)
    expect(h.host.states()[ID]).toBe('activated')
  }

  describe('opening a window', () => {
    it("starts a stopped plugin with activation 'surface', whatever its manifest's activation says", async () => {
      await begin()
      expect(h.realms).toHaveLength(0)
      await open()
      expect(h.realms).toHaveLength(1)
      expect(h.realms[0].toRealm[0]).toMatchObject({ t: 'hello', activation: 'surface', realm: 'background' })
      expect(h.host.states()[ID]).toBe('activated')
      expect(h.host.openWindows(ID)).toEqual(['main'])
    })

    it("posts surface_open to the background, then surface_start, units and theme on the surface port, with the direct channel's two ends", async () => {
      await begin()
      const s = await open('main', { part: 7 })
      expect(s.info).toEqual({ plugin: ID, window: 'main', title: 'Main window' })

      const order = h.trail.filter((e) => e === 'realm0:surface_open' || e.startsWith('surface0:'))
      expect(order.slice(0, 5)).toEqual(['realm0:surface_open', 'surface0:surface_start', 'surface0:locale', 'surface0:units', 'surface0:theme'])

      const start = s.posted[0]
      const surface = start.message.surface as number
      expect(Number.isInteger(surface) && surface >= 1).toBe(true)
      expect(start.message).toEqual({
        t: 'surface_start',
        plugin: ID,
        version: '0.1.0',
        window: 'main',
        surface,
        html: expect.anything(),
        path: 'ui/index.html',
        params: '{"part":7}',
        native_menu_chords: false,
        command_key: expect.stringMatching(/^(meta|ctrl)$/),
      })
      const html = start.message.html as ArrayBuffer
      expect(new TextDecoder().decode(html)).toBe(PAGE)
      expect(start.transfer).toContain(html)

      const announced = h.realms[0].transfers.find((x) => x.message.t === 'surface_open')!
      expect(announced.message).toEqual({ t: 'surface_open', window: 'main', surface, params: '{"part":7}' })

      expect(posted(s, 'units')[0]).toMatchObject({ format: expect.anything(), precision: expect.anything(), locale: expect.any(String) })
      expect(posted(s, 'theme')[0]).toMatchObject({ theme: 'dark', tokens: expect.any(Object) })

      // The realm is given one end of a new channel and the surface the other.
      const ports = (list: Transferable[]): MessagePort[] => list.filter((x): x is MessagePort => !(x instanceof ArrayBuffer))
      expect(ports(announced.transfer)).toHaveLength(1)
      expect(ports(start.transfer)).toHaveLength(1)
      const [backgroundEnd] = ports(announced.transfer)
      const [pageEnd] = ports(start.transfer)
      const heard = new Promise<unknown>((resolve) => {
        pageEnd.onmessage = (ev) => resolve(ev.data)
      })
      backgroundEnd.postMessage('across')
      expect(await heard).toBe('across')
      backgroundEnd.close()
      pageEnd.close()
    })

    it('sends params that are JSON text when none were given', async () => {
      await begin()
      const s = await open()
      const text = posted(s, 'surface_start')[0].params as string
      expect(() => JSON.parse(text)).not.toThrow()
    })

    it('takes params of 65,536 characters of JSON and no more', async () => {
      await begin()
      const s = await open('main', 'x'.repeat(65_534))
      expect((posted(s, 'surface_start')[0].params as string).length).toBe(65_536)
      openCall('tools', 'x'.repeat(65_535))
      await settle()
      await settle()
      expect(h.surfaces).toHaveLength(1)
      expect(h.host.openWindows(ID)).toEqual(['main'])
      expect(h.host.states()[ID]).toBe('activated')
    })

    it('gives every frame it makes a new, larger surface number', async () => {
      await begin()
      const first = await openReady('main')
      const second = await openReady('tools')
      h.host.closeWindow(ID, 'main', 'user')
      const third = await openReady('main')
      const numbers = [first, second, third].map((s) => posted(s, 'surface_start')[0].surface as number)
      expect(numbers[1]).toBeGreaterThan(numbers[0])
      expect(numbers[2]).toBeGreaterThan(numbers[1])
      expect(h.realms).toHaveLength(1)
      expect(h.host.openWindows(ID).sort()).toEqual(['main', 'tools'])
    })

    it('C38: an open window opened again keeps its one frame and number, and the page gets the new params', async () => {
      await begin()
      const s = await openReady('main', { n: 1 })
      openCall('main', { n: 2 })
      await settle()
      await settle()
      expect(h.surfaces).toHaveLength(1)
      expect(posted(s, 'surface_start')).toHaveLength(1)
      expect(posted(s, 'params')).toEqual([{ t: 'params', params: '{"n":2}' }])
      expect(toRealm('surface_open')).toHaveLength(1)
      expect(h.host.openWindows(ID)).toEqual(['main'])
    })

    it('makes one frame for a window asked for twice while its plugin starts', async () => {
      await begin()
      openCall('main', { n: 1 })
      openCall('main', { n: 2 })
      for (let i = 0; i < 10; i++) await settle()
      expect(h.surfaces).toHaveLength(1)
      expect(toRealm('surface_open')).toHaveLength(1)
    })

    it('makes nothing for a window the manifest does not declare', async () => {
      await begin()
      await openReady('main')
      openCall('nope')
      await settle()
      await settle()
      expect(h.surfaces).toHaveLength(1)
      expect(h.host.openWindows(ID)).toEqual(['main'])
      expect(h.host.states()[ID]).toBe('activated')
    })

    it('makes no surface frame in Shop', async () => {
      await begin({ platform: 'shop' })
      openCall('main')
      for (let i = 0; i < 10; i++) await settle()
      expect(h.surfaces).toHaveLength(0)
      expect(h.host.openWindows(ID)).toEqual([])
    })

    it('does not start a stopped plugin again for a window', async () => {
      await begin()
      await call(h, `${ID}.greet`)
      h.realms[0].send({ t: 'error', message: 'boom' })
      await settle()
      openCall('main')
      for (let i = 0; i < 10; i++) await settle()
      expect(h.realms).toHaveLength(1)
      expect(h.surfaces).toHaveLength(0)
      expect(h.host.states()[ID]).toBe('crashed')
    })
  })

  describe('a surface that cannot start', () => {
    it('C12: start_failed closes the window with reason host and one log line, and the plugin runs on', async () => {
      await begin()
      const s = await open()
      s.send({ t: 'start_failed', message: 'ui/app.js is missing' })
      await settle()
      expectClosed(s, 'host')
      expect(logged('the window main could not start: ui/app.js is missing')).toHaveLength(1)
      expect(h.toasts).toEqual([])
    })

    it('no ready within the start time of surface_start is the same failure', async () => {
      vi.useFakeTimers()
      await begin()
      const s = await open()
      await vi.advanceTimersByTimeAsync(9_000)
      expect(s.removed).toBe(false)
      await vi.advanceTimersByTimeAsync(1_100)
      await settle()
      expectClosed(s, 'host')
      expect(logged('the window main could not start: it did not start in time')).toHaveLength(1)
    })

    it('a window that is ready is not closed when the start time passes', async () => {
      vi.useFakeTimers()
      await begin()
      const s = await openReady()
      await vi.advanceTimersByTimeAsync(30_000)
      expect(s.removed).toBe(false)
      expect(h.host.openWindows(ID)).toEqual(['main'])
    })

    for (const [name, page] of [
      ['is missing from the package', async (): Promise<ArrayBuffer> => {
        throw new PluginError('io', 'no such file')
      }],
      ['is over 4 MiB', async (): Promise<ArrayBuffer> => new ArrayBuffer((4 << 20) + 1)],
    ] as const) {
      it(`a page that ${name} starts no surface, is logged, and leaves the plugin running`, async () => {
        await begin({ readFile: (id, path) => (path.endsWith('.html') ? page() : packageFile(id, path)) })
        openCall('main')
        for (let i = 0; i < 10; i++) await settle()
        expect(logged('the window main could not start: ')).toHaveLength(1)
        expect(h.surfaces.flatMap((s) => posted(s, 'surface_start'))).toEqual([])
        expect(h.surfaces.every((s) => s.removed)).toBe(true)
        expect(h.host.openWindows(ID)).toEqual([])
        expect(h.host.states()[ID]).toBe('activated')
      })
    }

    it('a page of exactly 4 MiB is sent', async () => {
      await begin({ readFile: (id, path) => (path.endsWith('.html') ? Promise.resolve(new ArrayBuffer(4 << 20)) : packageFile(id, path)) })
      const s = await open()
      expect((posted(s, 'surface_start')[0].html as ArrayBuffer).byteLength).toBe(4 << 20)
    })

    it('a frame that never completes its handshake closes the window and leaves the plugin running', async () => {
      await begin({ beforeSurface: () => Promise.reject(new Error('handshake_timeout')) })
      openCall('main')
      for (let i = 0; i < 10; i++) await settle()
      expect(logged('the window main could not start: ')).toHaveLength(1)
      expect(h.host.openWindows(ID)).toEqual([])
      expect(h.host.states()[ID]).toBe('activated')
    })
  })

  describe('closing a window', () => {
    for (const reason of ['user', 'plugin', 'host'] as const) {
      it(`reason ${reason}: surface_gone to the background, then the frame removed and the window off the list, in one step`, async () => {
        await begin()
        const s = await openReady()
        const from = h.trail.length
        h.host.closeWindow(ID, 'main', reason)
        // Nothing was awaited.
        expect(h.trail.slice(from).filter((e) => e === 'realm0:surface_gone' || e === 'surface0:remove')).toEqual(['realm0:surface_gone', 'surface0:remove'])
        expectClosed(s, reason)
      })
    }

    it('stops its pings and ignores what its port still delivers', async () => {
      vi.useFakeTimers()
      await begin()
      const s = await openReady()
      h.host.closeWindow(ID, 'main', 'user')
      const count = s.posted.length
      s.send({ t: 'eval', code: '1' })
      s.send({ t: 'ready' })
      s.send({ t: 'pagehide' })
      await vi.advanceTimersByTimeAsync(20_000)
      expect(s.posted).toHaveLength(count)
      expect(toRealm('surface_gone')).toHaveLength(1)
      expect(h.host.states()[ID]).toBe('activated')
    })

    it('a window closed while it is still starting gets no surface afterwards', async () => {
      let answer: () => void = () => {}
      await begin({ beforeSurface: () => new Promise<void>((r) => (answer = r)) })
      openCall('main')
      for (let i = 0; i < 6; i++) await settle()
      h.host.closeWindow(ID, 'main', 'user')
      answer()
      for (let i = 0; i < 6; i++) await settle()
      expect(h.surfaces.every((s) => s.removed && posted(s, 'surface_start').length === 0)).toBe(true)
      expect(toRealm('surface_open')).toEqual([])
      expect(h.host.openWindows(ID)).toEqual([])
      expect(h.host.states()[ID]).toBe('activated')
    })

    it('closing a window that is not open does nothing', async () => {
      await begin()
      await openReady()
      expect(() => h.host.closeWindow(ID, 'tools', 'user')).not.toThrow()
      expect(() => h.host.closeWindow('com.example.nobody', 'main', 'user')).not.toThrow()
      expect(toRealm('surface_gone')).toEqual([])
    })

    it('a removed window leaves the others open', async () => {
      await begin()
      const main = await openReady('main')
      const tools = await openReady('tools')
      h.host.closeWindow(ID, 'main', 'user')
      expect(main.removed).toBe(true)
      expect(tools.removed).toBe(false)
      expect(h.host.openWindows(ID)).toEqual(['tools'])
    })
  })

  describe('a navigated surface (C40, host side)', () => {
    it('is closed when its frame loads a second document, and the plugin is not stopped', async () => {
      await begin()
      const s = await openReady()
      s.loadAgain()
      await settle()
      expectClosed(s, 'host')
      expect(logged('the window main closed: it left its page (load)')).toHaveLength(1)
      expect(h.toasts).toEqual([])
    })

    it('is closed when its boot script reports pagehide', async () => {
      await begin()
      const s = await openReady()
      s.send({ t: 'pagehide' })
      await settle()
      expectClosed(s, 'host')
      expect(logged('the window main closed: it left its page (pagehide)')).toHaveLength(1)
    })

    it('is closed when its boot script finds an element a window may not have', async () => {
      await begin()
      const s = await openReady()
      s.send({ t: 'forbidden', name: 'link' })
      s.send({ t: 'forbidden', name: 'iframe' })
      await settle()
      expectClosed(s, 'host')
      expect(logged('the window main closed: its page held a <link> that a plugin window may not have')).toHaveLength(1)
      expect(logged('the window main closed')).toHaveLength(1)
    })

    it('is closed once when two detectors fire', async () => {
      await begin()
      const s = await openReady()
      s.send({ t: 'pagehide' })
      s.loadAgain()
      await settle()
      expectClosed(s, 'host')
      expect(logged('it left its page')).toHaveLength(1)
    })

    it('is pinged from ready on, every 2 s, with numbers from 1', async () => {
      vi.useFakeTimers()
      await begin()
      const s = await open()
      await vi.advanceTimersByTimeAsync(5_000)
      expect(posted(s, 'ping')).toEqual([])
      s.send({ t: 'ready' })
      await vi.advanceTimersByTimeAsync(1_900)
      expect(posted(s, 'ping')).toEqual([])
      await vi.advanceTimersByTimeAsync(4_200)
      expect(posted(s, 'ping').map((m) => m.n)).toEqual([1, 2, 3])
      expect(s.removed).toBe(false)
    })

    it('is closed when two pings in a row have no matching pong as the next is due, and the plugin is not stopped', async () => {
      vi.useFakeTimers()
      await begin()
      const s = await open()
      s.answers = false
      s.send({ t: 'ready' })
      await vi.advanceTimersByTimeAsync(5_900)
      expect(s.removed).toBe(false)
      await vi.advanceTimersByTimeAsync(200)
      await settle()
      expectClosed(s, 'host')
      expect(logged('the window main closed: it left its page (ping)')).toHaveLength(1)
    })

    it('a pong for the last ping clears the count; a pong for an older one does not', async () => {
      vi.useFakeTimers()
      await begin()
      const s = await open()
      s.answers = false
      s.send({ t: 'ready' })
      await vi.advanceTimersByTimeAsync(4_100)
      s.send({ t: 'pong', n: 2 })
      await vi.advanceTimersByTimeAsync(3_800)
      // 7.9 s: only ping 3 has gone unanswered since.
      expect(s.removed).toBe(false)
      await vi.advanceTimersByTimeAsync(200)
      // 8.1 s: pings 3 and 4 are out. A stale answer changes nothing.
      s.send({ t: 'pong', n: 3 })
      await vi.advanceTimersByTimeAsync(2_000)
      await settle()
      expectClosed(s, 'host')
    })
  })

  describe("the surface's port", () => {
    const cases: [string, (s: FakeSurface) => void][] = [
      ['an unknown message', (s) => s.send({ t: 'bus', frame: '{}' })],
      ['a message with an extra field', (s) => s.send({ t: 'pagehide', x: 1 })],
      ['a non-object', (s) => s.send('ready')],
      ['a port', (s) => s.send({ t: 'pong', n: 0 }, [new MessageChannel().port1])],
      ['an activation of an unknown kind', (s) => s.send({ t: 'user_activation', kind: 'wheel' })],
      ['a URL over its cap', (s) => s.send({ t: 'open_url', url: 'https://example.com/' + 'a'.repeat(2_048) })],
      ['a second ready', (s) => s.send({ t: 'ready' })],
      ['start_failed after ready', (s) => s.send({ t: 'start_failed', message: 'late' })],
      ['201 messages in one second (C16)', (s) => {
        for (let i = 0; i < 201; i++) s.send({ t: 'pong', n: 0 })
      }],
      ['more than 1 MiB of text in one second', (s) => {
        for (let i = 0; i < 65; i++) s.send({ t: 'error', message: '', stack: 'x'.repeat(16_384) })
      }],
      ['a file request id already open', (s) => {
        s.send({ t: 'files', id: 4, paths: ['ui/a.js'] })
        s.send({ t: 'files', id: 4, paths: ['ui/a.js'] })
      }],
      ['a seventeenth open file request', (s) => {
        for (let i = 0; i < 17; i++) s.send({ t: 'files', id: i, paths: ['ui/a.js'] })
      }],
    ]
    for (const [name, act] of cases) {
      it(`stops the plugin for ${name}`, async () => {
        await begin()
        const s = await openReady()
        expect(() => act(s)).not.toThrow()
        await settle()
        expect(h.host.states()[ID]).toBe('crashed')
        expect(logged('stopped (violation)')).toHaveLength(1)
      })
    }

    it('takes exactly 200 messages in a second', async () => {
      await begin()
      // `ready` is one of the 200.
      const s = await open()
      s.send({ t: 'ready' })
      for (let i = 0; i < 199; i++) s.send({ t: 'pong', n: 0 })
      await settle()
      expect(h.host.states()[ID]).toBe('activated')
    })

    it('meters each surface on its own', async () => {
      await begin()
      const a = await openReady('main')
      const b = await openReady('tools')
      for (let i = 0; i < 150; i++) {
        a.send({ t: 'pong', n: 0 })
        b.send({ t: 'pong', n: 0 })
      }
      await settle()
      expect(h.host.states()[ID]).toBe('activated')
    })

    it("writes an error report as one error line of the plugin's log, and stops nothing", async () => {
      await begin()
      const s = await openReady()
      s.send({ t: 'error', message: 'TypeError: the page broke', stack: 'at page.js:1' })
      await settle()
      const lines = logged('the page broke')
      expect(lines).toHaveLength(1)
      expect(lines[0].startsWith('error: ')).toBe(true)
      expect(lines[0]).toContain(ID)
      expect(h.host.states()[ID]).toBe('activated')
      expect(s.removed).toBe(false)
    })

    it('serves package files with their buffers transferred, and answers what it cannot read as missing', async () => {
      await begin({
        readFile: (id, path) => (path === 'ui/gone.js' ? Promise.reject(new PluginError('io', 'no such file')) : packageFile(id, path)),
      })
      const s = await open()
      s.send({ t: 'files', id: 0, paths: ['ui/a.js', 'ui/gone.js', '../outside.js'] })
      for (let i = 0; i < 6; i++) await settle()
      const reply = s.posted.find((p) => p.message.t === 'files')!
      expect(reply.message).toMatchObject({ t: 'files', id: 0, missing: ['ui/gone.js', '../outside.js'] })
      const entries = reply.message.entries as { path: string; bytes: ArrayBuffer }[]
      expect(entries.map((e) => [e.path, new TextDecoder().decode(e.bytes)])).toEqual([['ui/a.js', '// ui/a.js']])
      expect(reply.transfer).toEqual(entries.map((e) => e.bytes))
      // The id is free again once answered.
      s.send({ t: 'files', id: 0, paths: ['ui/a.js'] })
      for (let i = 0; i < 6; i++) await settle()
      expect(posted(s, 'files')).toHaveLength(2)
      expect(h.host.states()[ID]).toBe('activated')
    })
  })

  describe('a plugin that stops or restarts', () => {
    it('a crash leaves the frames in place and tells each surface it stopped: no surface_gone', async () => {
      await begin()
      const a = await openReady('main')
      const b = await openReady('tools')
      h.realms[0].send({ t: 'error', message: 'boom' })
      await settle()
      expect(h.host.states()[ID]).toBe('crashed')
      for (const s of [a, b]) {
        expect(posted(s, 'stopped')).toEqual([{ t: 'stopped' }])
        expect(s.removed).toBe(false)
      }
      expect(toRealm('surface_gone')).toEqual([])
      expect(h.host.openWindows(ID).sort()).toEqual(['main', 'tools'])
    })

    it('a violation on one surface stops all of them the same way', async () => {
      await begin()
      const a = await openReady('main')
      const b = await openReady('tools')
      a.send({ t: 'eval' })
      await settle()
      expect(posted(b, 'stopped')).toEqual([{ t: 'stopped' }])
      expect(a.removed).toBe(false)
      expect(b.removed).toBe(false)
    })

    for (const how of ['after a crash', 'while it runs'] as const) {
      it(`C41: a reload ${how} replaces each frame, with a new number and the kept params, and tells the new realm`, async () => {
        await begin()
        await openReady('main', { n: 1 })
        openCall('main', { n: 2 })
        const old = h.surfaces[0]
        await openReady('tools')
        if (how === 'after a crash') {
          h.realms[0].send({ t: 'error', message: 'boom' })
          await settle()
        }
        const oldNumbers = h.surfaces.map((s) => posted(s, 'surface_start')[0].surface as number)
        await h.host.reload(ID)
        await vi.waitFor(() => expect(h.surfaces.slice(2).filter((s) => posted(s, 'surface_start').length === 1)).toHaveLength(2))
        expect(old.removed).toBe(true)
        expect(h.surfaces[1].removed).toBe(true)
        expect(toRealm('surface_gone', 0)).toEqual([])
        expect(h.realms).toHaveLength(2)
        if (how === 'after a crash') expect(h.realms[1].toRealm[0]).toMatchObject({ t: 'hello', activation: 'surface' })
        const fresh = h.surfaces.slice(2)
        const main = fresh.find((s) => s.info.window === 'main')!
        expect(posted(main, 'surface_start')[0].params).toBe('{"n":2}')
        for (const s of fresh) expect(posted(s, 'surface_start')[0].surface as number).toBeGreaterThan(Math.max(...oldNumbers))
        expect(toRealm('surface_open', 1).map((m) => m.window).sort()).toEqual(['main', 'tools'])
        expect(h.host.states()[ID]).toBe('activated')
      })
    }

    it('disabling removes the frames and forgets the windows, with no message', async () => {
      await begin()
      const s = await openReady()
      h.list = windowed({ enabled: false })
      await h.host.sync()
      await settle()
      expect(s.removed).toBe(true)
      expect(toRealm('surface_gone')).toEqual([])
      expect(h.host.openWindows(ID)).toEqual([])
      h.list = windowed()
      await h.host.sync()
      for (let i = 0; i < 6; i++) await settle()
      expect(h.surfaces).toHaveLength(1)
    })

    it("disposing the host removes every frame", async () => {
      await begin()
      const s = await openReady()
      h.host.dispose()
      expect(s.removed).toBe(true)
    })

    it('an update that removes an open window closes it, and reopens the rest', async () => {
      await begin()
      await openReady('main')
      await openReady('tools')
      h.list = windowed({ version: '0.2.0' }, [WINDOWS[1]])
      await h.host.sync()
      await vi.waitFor(() => expect(h.surfaces.slice(2).map((s) => s.info.window)).toEqual(['tools']))
      expect(h.surfaces[0].removed).toBe(true)
      expect(h.surfaces[1].removed).toBe(true)
      expect(h.host.openWindows(ID)).toEqual(['tools'])
    })

    it('a replaced document leaves the windows as they are', async () => {
      await begin()
      const s = await openReady()
      h.scene.lifecycle('opened', null)
      pumpEvents(h.scene as unknown as Scene)
      await settle()
      expect(s.removed).toBe(false)
      expect(h.host.openWindows(ID)).toEqual(['main'])
    })

    it('a plugin with an open window is not unloaded for idleness; with it closed, it is', async () => {
      await begin({ timings: { pingMs: 10, idleMs: 60, drainMs: 200 } })
      await openReady()
      await new Promise((r) => setTimeout(r, 300))
      expect(h.host.states()[ID]).toBe('activated')
      expect(toRealm('unload')).toEqual([])
      h.host.closeWindow(ID, 'main', 'user')
      await vi.waitFor(() => expect(h.host.states()[ID]).toBe('enabled'))
    })
  })

  // ---------------------------------------------------------------- keys

  /** A `key_forward` as the boot script sends it. */
  const fields = (over: Partial<ForwardedKey> = {}): ForwardedKey => ({
    key: 'z', code: 'KeyZ', keyCode: 90, alt: false, ctrl: true, meta: false, shift: false, repeat: false, isComposing: false, ...over,
  })
  const pressIn = (s: FakeSurface, over: Partial<ForwardedKey> = {}): void => s.send({ t: 'key_forward', ...fields(over) })

  async function beginGranted(over: Partial<Installed>, opts: HarnessOpts = {}): Promise<void> {
    await begin({ list: windowed(over), ...opts })
  }

  /** Whether history was allowed for the one key pressed in `s` now. */
  async function historyFor(s: FakeSurface): Promise<boolean> {
    const before = h.keys.length
    pressIn(s)
    await settle()
    expect(h.keys).toHaveLength(before + 1)
    return h.keys[before].allowHistory
  }

  /** A clock the test moves, for what is counted per second. */
  function movableClock() {
    const clock = { at: 1_000_000 }
    return { clock, sched: { now: () => clock.at, later: (fn: () => void) => queueMicrotask(fn) } satisfies HostScheduler }
  }

  describe('keys from a window (6.3)', () => {
    it("hands a focused window's key to the keymap with its raw fields, and no history for a plugin that cannot write", async () => {
      await begin()
      const s = await openReady()
      pressIn(s, { key: 'r', code: 'KeyR', keyCode: 82, ctrl: false })
      await settle()
      expect(h.keys).toHaveLength(1)
      expect(h.keys[0].key).toMatchObject(fields({ key: 'r', code: 'KeyR', keyCode: 82, ctrl: false }))
      // The manifest asks for model.write; the person has not granted it.
      expect(h.keys[0].allowHistory).toBe(false)
      expect(s.blurred).toBe(0)
    })

    it('passes every field on, a composition and a repeat included, for the keymap to judge', async () => {
      await begin()
      const s = await openReady()
      const sent = fields({ key: 'Process', code: 'KeyM', keyCode: 229, alt: true, ctrl: false, meta: true, shift: true, repeat: true, isComposing: true })
      s.send({ t: 'key_forward', ...sent })
      await settle()
      expect(h.keys.map((k) => k.key)).toEqual([expect.objectContaining(sent)])
    })

    for (const [name, over, allowed] of [
      ['model.write granted as an optional permission', { optional_granted: ['model.write'] }, true],
      ['model.write among the required ones', { grant: ['model.read', 'model.write'], optional_granted: [] }, true],
      ['view alone', { grant: ['view'], optional_granted: [] }, false],
      ['reading and other permissions, not writing', { grant: ['model.read'], optional_granted: ['view', 'documents.save'] }, false],
    ] as const) {
      it(`history with ${name}: ${allowed ? 'allowed' : 'not allowed'}`, async () => {
        await beginGranted({ grant: [...('grant' in over ? over.grant : ['model.read'])], optional_granted: [...over.optional_granted] })
        const s = await openReady()
        expect(await historyFor(s)).toBe(allowed)
      })
    }

    it('C25: reads the grant at each key: a permission added applies to the next one', async () => {
      await begin()
      const s = await openReady()
      expect(await historyFor(s)).toBe(false)
      h.list = windowed({ optional_granted: ['model.write'] })
      await h.host.sync()
      await settle()
      expect(s.removed).toBe(false)
      expect(await historyFor(s)).toBe(true)
    })

    it("C25: a permission taken back applies at once: nothing more with history, from the old window or the new", async () => {
      await beginGranted({ optional_granted: ['model.write'] })
      const s = await openReady()
      expect(await historyFor(s)).toBe(true)
      h.list = windowed({ optional_granted: [] })
      await h.host.sync()
      const before = h.keys.length
      pressIn(s)
      await settle()
      expect(h.keys.slice(before).filter((k) => k.allowHistory)).toEqual([])
      await vi.waitFor(() => expect(h.surfaces).toHaveLength(2))
      const fresh = h.surfaces[1]
      await vi.waitFor(() => expect(posted(fresh, 'surface_start')).toHaveLength(1))
      fresh.send({ t: 'ready' })
      await settle()
      expect(await historyFor(fresh)).toBe(false)
    })

    it('C26: a key that arrives when the frame does not have the focus does nothing', async () => {
      await beginGranted({ optional_granted: ['model.write'] })
      const s = await openReady()
      s.focused = false
      pressIn(s)
      await settle()
      expect(h.keys).toEqual([])
      expect(h.host.states()[ID]).toBe('activated')
      s.focused = true
      pressIn(s)
      await settle()
      expect(h.keys).toHaveLength(1)
    })

    it("hears only the window that has the focus", async () => {
      await begin()
      const main = await openReady('main')
      const tools = await openReady('tools')
      main.focused = false
      pressIn(main, { key: 'l', code: 'KeyL', ctrl: false })
      pressIn(tools, { key: 'r', code: 'KeyR', ctrl: false })
      await settle()
      expect(h.keys.map((k) => k.key.key)).toEqual(['r'])
    })

    it('C27: takes 30 keys in a second and drops the rest without stopping the plugin', async () => {
      const { clock, sched } = movableClock()
      await begin({ sched })
      const s = await openReady()
      for (let i = 0; i < 40; i++) pressIn(s, { key: 'r', code: 'KeyR', ctrl: false })
      await settle()
      expect(h.keys).toHaveLength(30)
      clock.at += 999
      pressIn(s)
      await settle()
      expect(h.keys).toHaveLength(30)
      clock.at += 1_001
      for (let i = 0; i < 40; i++) pressIn(s)
      await settle()
      expect(h.keys).toHaveLength(60)
      expect(s.removed).toBe(false)
      expect(h.host.states()[ID]).toBe('activated')
      expect(h.toasts).toEqual([])
    })

    it('counts the keys of all a plugin’s windows together', async () => {
      const { sched } = movableClock()
      await begin({ sched })
      const main = await openReady('main')
      const tools = await openReady('tools')
      tools.focused = false
      for (let i = 0; i < 20; i++) pressIn(main)
      await settle()
      main.focused = false
      tools.focused = true
      for (let i = 0; i < 20; i++) pressIn(tools)
      await settle()
      expect(h.keys).toHaveLength(30)
    })

    it('does not start the count again for a window closed and opened again', async () => {
      const { sched } = movableClock()
      await begin({ sched })
      const first = await openReady()
      for (let i = 0; i < 30; i++) pressIn(first)
      await settle()
      h.host.closeWindow(ID, 'main', 'user')
      const second = await openReady()
      for (let i = 0; i < 10; i++) pressIn(second)
      await settle()
      expect(h.keys).toHaveLength(30)
    })

    it('does not count keys it dropped for want of the focus', async () => {
      const { sched } = movableClock()
      await begin({ sched })
      const s = await openReady()
      s.focused = false
      for (let i = 0; i < 100; i++) pressIn(s)
      await settle()
      s.focused = true
      for (let i = 0; i < 30; i++) pressIn(s)
      await settle()
      expect(h.keys).toHaveLength(30)
    })

    it("C7: a forged key_forward on the background's port stops the plugin, and no key runs", async () => {
      await beginGranted({ optional_granted: ['model.write'] })
      await openReady()
      h.realms[0].send({ t: 'key_forward', ...fields() })
      await settle()
      expect(h.keys).toEqual([])
      expect(h.host.states()[ID]).toBe('crashed')
      expect(logged('stopped (violation)')).toHaveLength(1)
    })

    it('a key_forward of the wrong shape stops the plugin, and no key runs', async () => {
      await begin()
      const s = await openReady()
      // A window cannot grant itself history.
      s.send({ t: 'key_forward', ...fields(), allowHistory: true })
      await settle()
      expect(h.keys).toEqual([])
      expect(h.host.states()[ID]).toBe('crashed')
    })

    it('hears nothing from a window that is closed', async () => {
      await begin()
      const s = await openReady()
      h.host.closeWindow(ID, 'main', 'user')
      s.removed = false
      s.focused = true
      pressIn(s)
      s.send({ t: 'escape' })
      await settle()
      expect(h.keys).toEqual([])
      expect(s.blurred).toBe(0)
    })

    it('hears no key from the window of a stopped plugin', async () => {
      await beginGranted({ optional_granted: ['model.write'] })
      const s = await openReady()
      h.realms[0].send({ t: 'error', message: 'boom' })
      await settle()
      expect(h.host.states()[ID]).toBe('crashed')
      pressIn(s)
      await settle()
      expect(h.keys).toEqual([])
    })

    it('with no keymap to hand them to, drops keys and runs on', async () => {
      await begin({ noKeymap: true })
      const s = await openReady()
      pressIn(s)
      await settle()
      expect(h.host.states()[ID]).toBe('activated')
      expect(s.removed).toBe(false)
    })

    it('escape takes the focus from the window and forwards nothing', async () => {
      await begin()
      const s = await openReady()
      s.send({ t: 'escape' })
      await settle()
      expect(s.blurred).toBe(1)
      expect(h.keys).toEqual([])
      expect(h.host.openWindows(ID)).toEqual(['main'])
      expect(h.host.states()[ID]).toBe('activated')
    })

    it('escape from a window that does not have the focus moves no focus', async () => {
      await begin()
      const s = await openReady()
      s.focused = false
      s.send({ t: 'escape' })
      await settle()
      expect(s.blurred).toBe(0)
    })
  })

  describe('the platform a window is told of (R12)', () => {
    for (const [platform, isMac, chords, modifier] of [
      ['desktop', true, true, 'meta'],
      ['web', true, false, 'meta'],
      ['shop', true, false, 'meta'],
      ['desktop', false, false, 'ctrl'],
      ['web', false, false, 'ctrl'],
      ['shop', false, false, 'ctrl'],
    ] as const) {
      it(`${platform}${isMac ? ' on a Mac' : ''}: native menu chords ${chords}, command key ${modifier}`, () => {
        expect(surfaceKeyPlatform(platform, isMac)).toEqual({ native_menu_chords: chords, command_key: modifier })
      })
    }
  })

  /**
   * A native Edit menu command while a plugin window has the focus (6.4,
   * R11). `surfaceEdit` answers whether it took the command: when it does,
   * the app must not run it on the model.
   */
  describe('native Edit commands with a window focused (R11)', () => {
    const FIELD_COMMANDS = [
      ['edit-cut', 'cut'],
      ['edit-copy', 'copy'],
      ['edit-select-all', 'select_all'],
      ['edit-delete', 'delete'],
      ['undo', 'undo'],
      ['redo', 'redo'],
    ] as const
    const PASTES = ['edit-paste', 'edit-paste-in-place']
    const DROPPED = ['edit-paste', 'edit-paste-in-place', 'edit-select-all']

    const clipboard = (text: string | null = 'copied') => vi.fn(async () => text)

    async function inWindow(editable: boolean | null): Promise<FakeSurface> {
      await begin()
      const s = await openReady()
      if (editable !== null) s.send({ t: 'focus', editable })
      await settle()
      return s
    }

    it('takes nothing when no window has the focus', async () => {
      const s = await inWindow(true)
      s.focused = false
      const read = clipboard()
      for (const id of [...FIELD_COMMANDS.map(([id]) => id), ...PASTES]) expect(h.host.surfaceEdit(id, read), id).toBe(false)
      await settle()
      expect(posted(s, 'edit')).toEqual([])
      expect(read).not.toHaveBeenCalled()
    })

    for (const [id, command] of FIELD_COMMANDS) {
      it(`${id} in a text field goes to the window as ${command}, whatever the plugin's grant`, async () => {
        const s = await inWindow(true)
        const read = clipboard()
        expect(h.host.surfaceEdit(id, read)).toBe(true)
        await settle()
        expect(posted(s, 'edit')).toEqual([{ t: 'edit', command }])
        expect(read).not.toHaveBeenCalled()
        expect(h.keys).toEqual([])
      })
    }

    for (const id of PASTES) {
      it(`${id} in a text field reads the clipboard and hands the window its text`, async () => {
        const s = await inWindow(true)
        const read = clipboard('two\nlines')
        expect(h.host.surfaceEdit(id, read)).toBe(true)
        await settle()
        expect(read).toHaveBeenCalledTimes(1)
        expect(posted(s, 'edit')).toEqual([{ t: 'edit', command: 'paste', text: 'two\nlines' }])
      })
    }

    it('pastes text of 1 MiB in UTF-8 and nothing longer', async () => {
      const s = await inWindow(true)
      // Two bytes each: under the cap in characters, one pair over in bytes.
      expect(h.host.surfaceEdit('edit-paste', clipboard('é'.repeat((1 << 19) + 1)))).toBe(true)
      await settle()
      expect(posted(s, 'edit')).toEqual([])
      expect(h.host.surfaceEdit('edit-paste', clipboard('é'.repeat(1 << 19)))).toBe(true)
      await settle()
      expect(posted(s, 'edit')).toHaveLength(1)
      expect(h.host.states()[ID]).toBe('activated')
    })

    for (const [name, read] of [
      ['cannot be read', async (): Promise<string | null> => Promise.reject(new Error('denied'))],
      ['holds no text', async (): Promise<string | null> => null],
    ] as const) {
      it(`a clipboard that ${name} sends nothing, and the paste still stays off the model`, async () => {
        const s = await inWindow(true)
        expect(h.host.surfaceEdit('edit-paste', read)).toBe(true)
        await settle()
        expect(posted(s, 'edit')).toEqual([])
      })
    }

    for (const [name, leave] of [
      ['the focus left the window', async (s: FakeSurface) => void (s.focused = false)],
      ['the focus left the text field', async (s: FakeSurface) => void s.send({ t: 'focus', editable: false })],
      ['the window closed', async () => void h.host.closeWindow(ID, 'main', 'user')],
      ['the plugin stopped', async () => void h.realms[0].send({ t: 'error', message: 'boom' })],
    ] as const) {
      it(`hands over no clipboard text if ${name} while it was read`, async () => {
        const s = await inWindow(true)
        let give: (text: string) => void = () => {}
        expect(h.host.surfaceEdit('edit-paste', () => new Promise<string>((r) => (give = r)))).toBe(true)
        await leave(s)
        await settle()
        give('secret')
        await settle()
        expect(posted(s, 'edit')).toEqual([])
      })
    }

    for (const [name, editable] of [
      ['outside a text field', false],
      ['before the window reported any focus', null],
    ] as const) {
      it(`${name}, Paste and Select All are dropped; Copy goes to the window; Cut, Delete, Undo and Redo act on the model`, async () => {
        const s = await inWindow(editable)
        const read = clipboard()
        for (const id of DROPPED) expect(h.host.surfaceEdit(id, read), id).toBe(true)
        expect(h.host.surfaceEdit('edit-copy', read), 'edit-copy').toBe(true)
        for (const id of ['edit-cut', 'edit-delete', 'undo', 'redo']) expect(h.host.surfaceEdit(id, read), id).toBe(false)
        await settle()
        expect(posted(s, 'edit')).toEqual([{ t: 'edit', command: 'copy' }])
        expect(read).not.toHaveBeenCalled()
      })
    }

    for (const [name, editable] of [
      ['a button', false],
      ['a checkbox', true],
    ] as const) {
      it(`with ${name} focused, Cut and Delete are taken and go nowhere`, async () => {
        const onSurfaceControlFocus = vi.fn()
        await begin({ effects: { onSurfaceControlFocus } })
        const s = await openReady()
        s.send({ t: 'focus', editable, control: true })
        await settle()
        for (const id of ['edit-cut', 'edit-delete']) expect(h.host.surfaceEdit(id, clipboard()), id).toBe(true)
        await settle()
        expect(posted(s, 'edit')).toEqual([])
        s.send({ t: 'focus', editable: false })
        await settle()
        expect(h.host.surfaceEdit('edit-delete', clipboard())).toBe(false)
        expect(onSurfaceControlFocus.mock.calls).toEqual([[true], [false]])
      })
    }

    for (const [name, report] of [
      ['a text field', { t: 'focus', editable: true }],
      ['a control', { t: 'focus', editable: false, control: true }],
      ['nothing', { t: 'focus', editable: false }],
    ] as const) {
      it(`a stopped plugin's window that still has the focus, on ${name}, takes no command from the model`, async () => {
        const onSurfaceControlFocus = vi.fn()
        await begin({ effects: { onSurfaceControlFocus } })
        const s = await openReady()
        s.send(report)
        await settle()
        h.realms[0].send({ t: 'error', message: 'boom' })
        await settle()
        expect(h.host.states()[ID]).toBe('crashed')
        expect(s.removed).toBe(false)
        expect(s.focused).toBe(true)
        const read = clipboard()
        for (const id of [...FIELD_COMMANDS.map(([id]) => id), ...PASTES, 'edit-select-none']) expect(h.host.surfaceEdit(id, read), id).toBe(false)
        await settle()
        expect(posted(s, 'edit')).toEqual([])
        expect(read).not.toHaveBeenCalled()
        expect(onSurfaceControlFocus.mock.calls.at(-1)?.[0] ?? false).toBe(false)
      })
    }

    it('says when a text field of a window takes the keyboard and when it gives it up', async () => {
      const onSurfaceFieldFocus = vi.fn()
      await begin({ effects: { onSurfaceFieldFocus } })
      const s = await openReady()
      const said = (): unknown[] => onSurfaceFieldFocus.mock.calls.map((call) => call[0])
      s.send({ t: 'focus', editable: false })
      await settle()
      expect(said()).toEqual([])
      s.send({ t: 'focus', editable: true })
      await settle()
      expect(said()).toEqual([true])
      s.send({ t: 'focus', editable: false })
      await settle()
      expect(said()).toEqual([true, false])
      s.send({ t: 'focus', editable: true })
      await settle()
      // A window that goes away sends no report of its own.
      h.host.closeWindow(ID, 'main', 'user')
      await settle()
      expect(said()).toEqual([true, false, true, false])
    })

    it('counts no field of a window without the focus, and none of a stopped plugin', async () => {
      const onSurfaceFieldFocus = vi.fn()
      await begin({ effects: { onSurfaceFieldFocus } })
      const s = await openReady()
      const said = (): unknown[] => onSurfaceFieldFocus.mock.calls.map((call) => call[0])
      s.focused = false
      s.send({ t: 'focus', editable: true })
      await settle()
      expect(said()).toEqual([])
      // The focus arrives at a page that does not report again.
      s.focused = true
      s.focusIn('tab')
      await settle()
      expect(said()).toEqual([true])
      // A message no boot script sends stops the plugin.
      s.send({ t: 'nonsense' })
      await settle()
      expect(said()).toEqual([true, false])
    })

    it('goes by the latest focus report of the window that has the focus', async () => {
      await begin()
      const main = await openReady('main')
      const tools = await openReady('tools')
      main.send({ t: 'focus', editable: true })
      await settle()
      main.focused = false
      expect(h.host.surfaceEdit('undo', clipboard())).toBe(false)
      tools.focused = false
      main.focused = true
      expect(h.host.surfaceEdit('undo', clipboard())).toBe(true)
      main.send({ t: 'focus', editable: false })
      await settle()
      expect(h.host.surfaceEdit('undo', clipboard())).toBe(false)
      await settle()
      expect(posted(main, 'edit')).toEqual([{ t: 'edit', command: 'undo' }])
      expect(posted(tools, 'edit')).toEqual([])
    })

    it('drops Select None with a window focused, in a field or out of one, and takes nothing with none focused', async () => {
      const s = await inWindow(true)
      const read = clipboard()
      expect(h.host.surfaceEdit('edit-select-none', read)).toBe(true)
      s.send({ t: 'focus', editable: false })
      await settle()
      expect(h.host.surfaceEdit('edit-select-none', read)).toBe(true)
      s.focused = false
      expect(h.host.surfaceEdit('edit-select-none', read)).toBe(false)
      expect(posted(s, 'edit')).toEqual([])
      expect(read).not.toHaveBeenCalled()
    })

    it('drops Invert Selection and the special pastes in a text field only, as Hew’s own fields do', async () => {
      const s = await inWindow(true)
      const read = clipboard()
      const ids = ['edit-invert-selection', 'edit-paste-independent', 'edit-paste-linked']
      for (const id of ids) expect(h.host.surfaceEdit(id, read), id).toBe(true)
      s.send({ t: 'focus', editable: false })
      await settle()
      for (const id of ids) expect(h.host.surfaceEdit(id, read), id).toBe(false)
      expect(posted(s, 'edit')).toEqual([])
      expect(read).not.toHaveBeenCalled()
    })

    it('leaves Save and every other command alone, in a field or out of one', async () => {
      const s = await inWindow(true)
      const read = clipboard()
      const others = ['save', 'save-as', 'new', 'open', 'close', 'print', 'export', 'edit-group', 'tool-rectangle', 'zoom-extents', 'constructor']
      for (const id of others) expect(h.host.surfaceEdit(id, read), id).toBe(false)
      s.send({ t: 'focus', editable: false })
      await settle()
      for (const id of others) expect(h.host.surfaceEdit(id, read), id).toBe(false)
      expect(posted(s, 'edit')).toEqual([])
      expect(read).not.toHaveBeenCalled()
    })
  })

  describe('a window that takes the keyboard focus by itself (R40)', () => {
    const stolen = (): string[] => logged('took the keyboard focus')

    async function focusable(): Promise<FakeSurface> {
      vi.useFakeTimers()
      await begin()
      const s = await openReady()
      s.focused = false
      return s
    }

    it('puts the focus back after the grace period, with one warn line, each time', async () => {
      const s = await focusable()
      s.focusIn()
      await vi.advanceTimersByTimeAsync(FOCUS_GRACE_MS - 10)
      expect(s.restored).toBe(0)
      await vi.advanceTimersByTimeAsync(20)
      expect(s.restored).toBe(1)
      expect(stolen()).toHaveLength(1)
      expect(stolen()[0].startsWith('warn: ')).toBe(true)
      s.focusIn()
      await vi.advanceTimersByTimeAsync(FOCUS_GRACE_MS + 10)
      expect(s.restored).toBe(2)
      expect(stolen()).toHaveLength(2)
      expect(h.host.states()[ID]).toBe('activated')
      expect(s.removed).toBe(false)
    })

    it('R48: an entry the frame put back itself (it was inert) gets one warn line at once and no restore of its own', async () => {
      const s = await focusable()
      s.send({ t: 'user_activation', kind: 'pointer' })
      s.focusIn('inert')
      expect(stolen()).toHaveLength(1)
      expect(stolen()[0]).toMatch(/^warn: .*took the keyboard focus while Hew held it/)
      await vi.advanceTimersByTimeAsync(FOCUS_GRACE_MS * 2)
      expect(s.restored).toBe(0)
      expect(stolen()).toHaveLength(1)
      // A page that keeps trying gets one line a second.
      for (let i = 0; i < 25; i++) {
        s.focused = false
        s.focusIn('inert')
        await vi.advanceTimersByTimeAsync(20)
      }
      expect(stolen()).toHaveLength(1)
      await vi.advanceTimersByTimeAsync(1_000)
      s.focused = false
      s.focusIn('inert')
      expect(stolen()).toHaveLength(2)
      expect(h.host.states()[ID]).toBe('activated')
    })

    it('keeps a focus the person gave by a pointer press up to a second before', async () => {
      const s = await focusable()
      s.send({ t: 'user_activation', kind: 'pointer' })
      await vi.advanceTimersByTimeAsync(FOCUS_POINTER_MS - 50)
      s.focusIn()
      await vi.advanceTimersByTimeAsync(FOCUS_GRACE_MS * 2)
      expect(s.restored).toBe(0)
      expect(stolen()).toEqual([])
    })

    it('keeps a focus whose pointer press is reported within the grace period', async () => {
      const s = await focusable()
      s.focusIn()
      await vi.advanceTimersByTimeAsync(FOCUS_GRACE_MS - 50)
      s.send({ t: 'user_activation', kind: 'pointer' })
      await vi.advanceTimersByTimeAsync(FOCUS_GRACE_MS * 2)
      expect(s.restored).toBe(0)
      expect(stolen()).toEqual([])
    })

    it('does not count a pointer press older than a second, a key press, or a press after the grace period', async () => {
      const s = await focusable()
      s.send({ t: 'user_activation', kind: 'pointer' })
      await vi.advanceTimersByTimeAsync(FOCUS_POINTER_MS + 50)
      s.send({ t: 'user_activation', kind: 'key' })
      s.focusIn()
      await vi.advanceTimersByTimeAsync(FOCUS_GRACE_MS + 10)
      s.send({ t: 'user_activation', kind: 'pointer' })
      await settle()
      expect(s.restored).toBe(1)
      expect(stolen()).toHaveLength(1)
    })

    it('keeps a focus the person tabbed in, and leaves one that has already gone', async () => {
      const s = await focusable()
      s.focusIn(true)
      await vi.advanceTimersByTimeAsync(FOCUS_GRACE_MS * 2)
      expect(s.restored).toBe(0)
      s.focused = false
      s.focusIn()
      s.focused = false
      await vi.advanceTimersByTimeAsync(FOCUS_GRACE_MS * 2)
      expect(s.restored).toBe(0)
      expect(stolen()).toEqual([])
    })

    it('keeps a focus Hew’s own code gave back to the window, as a closing sheet does', async () => {
      const s = await focusable()
      s.focusIn('host')
      await vi.advanceTimersByTimeAsync(FOCUS_GRACE_MS * 2)
      expect(s.restored).toBe(0)
      expect(stolen()).toEqual([])
    })

    it('judges each entry by its own reason: a check left from an earlier steal does not take a focus the person then tabbed in', async () => {
      const s = await focusable()
      s.focusIn()
      await vi.advanceTimersByTimeAsync(20)
      // The person clicks one of Hew's controls, then tabs back in.
      s.focused = false
      await vi.advanceTimersByTimeAsync(40)
      s.focusIn('tab')
      await vi.advanceTimersByTimeAsync(FOCUS_GRACE_MS * 2)
      expect(s.restored).toBe(0)
      expect(stolen()).toEqual([])
    })

    it('stops checking when the window closes', async () => {
      const s = await focusable()
      s.focusIn()
      await h.host.closeWindow(ID, 'main', 'plugin')
      await vi.advanceTimersByTimeAsync(FOCUS_GRACE_MS * 2)
      expect(s.restored).toBe(0)
      expect(stolen()).toEqual([])
    })
  })

  describe("a plugin's windows read package files in its realm's line", () => {
    it('serves the windows of one plugin one request at a time, and counts their bytes in one second', async () => {
      const MiB = 1 << 20
      let open = 0
      let most = 0
      const reads: string[] = []
      await begin({
        sched: { now: () => 0, later: (fn) => queueMicrotask(fn) },
        readFile: async (id, path) => {
          if (!path.startsWith('ui/big')) return packageFile(id, path)
          reads.push(path)
          open++
          most = Math.max(most, open)
          for (let i = 0; i < 4; i++) await Promise.resolve()
          open--
          return new ArrayBuffer(48 * MiB)
        },
      })
      const a = await openReady('main')
      const b = await openReady('tools')
      a.send({ t: 'files', id: 50, paths: ['ui/big1.bin'] })
      b.send({ t: 'files', id: 50, paths: ['ui/big2.bin'] })
      a.send({ t: 'files', id: 51, paths: ['ui/big3.bin'] })
      for (let i = 0; i < 20; i++) await settle()
      const got = (s: FakeSurface, id: number) => posted(s, 'files').find((m) => m.id === id) as unknown as { entries: { path: string }[]; missing: string[] }
      expect(most, 'one read at a time for the plugin').toBe(1)
      expect(got(a, 50).entries.map((e) => e.path)).toEqual(['ui/big1.bin'])
      expect(got(b, 50).entries.map((e) => e.path)).toEqual(['ui/big2.bin'])
      // 144 MiB in the second: the third read is over the plugin's 128 MiB.
      expect(got(a, 51).missing).toEqual(['ui/big3.bin'])
      expect(h.host.states()[ID]).toBe('activated')
    })
  })

  describe('activation from a surface (P2-8, M1)', () => {
    type Asked = { granted?: string[]; refusal?: string }
    let ask: (permission: string) => Promise<Asked>

    async function asking(timings: Partial<HostTimings> = {}): Promise<void> {
      await begin({
        timings,
        grants: {
          async decide(_id, add) {
            const row = h.list[0] as Extract<Listed, { kind: 'installed' }>
            h.list = [{ ...row, installed: { ...row.installed, optional_granted: [...row.installed.optional_granted, ...add] } }]
            return 'granted'
          },
        },
        main: (hew) => {
          ask = async (permission) => {
            try {
              return (await hew.api.permissions.request({ permissions: [permission] } as never)) as Asked
            } catch (e) {
              return { refusal: (e as { data?: { refusal?: string } }).data?.refusal }
            }
          }
        },
      })
    }

    it('opening a window is not by itself an act of the person', async () => {
      await asking()
      await openReady()
      expect(await ask('view')).toEqual({ refusal: 'no_user_activation' })
    })

    for (const kind of ['pointer', 'key'] as const) {
      it(`a ${kind} report lets the plugin ask once`, async () => {
        await asking()
        const s = await openReady()
        s.send({ t: 'user_activation', kind })
        expect(await ask('view')).toEqual({ granted: ['view'] })
        expect(await ask('model.write')).toEqual({ refusal: 'no_user_activation' })
      })
    }

    it('counts a report that comes before the surface is ready', async () => {
      await asking()
      const s = await open()
      s.send({ t: 'user_activation', kind: 'pointer' })
      s.send({ t: 'ready' })
      await settle()
      expect(await ask('view')).toEqual({ granted: ['view'] })
    })

    it('lasts the activation time and no longer', async () => {
      await asking({ activationMs: 40 })
      const s = await openReady()
      s.send({ t: 'user_activation', kind: 'pointer' })
      await new Promise((r) => setTimeout(r, 90))
      expect(await ask('view')).toEqual({ refusal: 'no_user_activation' })
    })

    it("C7: is taken from a surface's port only: from the background's it stops the plugin", async () => {
      await asking()
      await openReady()
      h.realms[0].send({ t: 'user_activation', kind: 'pointer' })
      await settle()
      expect(h.host.states()[ID]).toBe('crashed')
      expect(logged('stopped (violation)')).toHaveLength(1)
    })
  })
})

// ------------------------------------------------------------- hew.ui.*
//
// The host's side of `hew.ui.*`. A realm's frame goes to the kernel first,
// on the realm's own connection; the host performs the effect only when the
// kernel answers `host_capability_missing`, and hands every other answer to
// the realm unchanged.

/** A deferred answer to a sheet, with what the host asked it. */
interface Sheet<Q, A> {
  request: Q
  signal: AbortSignal
  answer(value: A): void
  fail(error: unknown): void
}

/** Hew's two sheets, answered by the test. */
function fakeSheets() {
  const asks: Sheet<AskRequest, AskAnswer>[] = []
  const urls: Sheet<OpenUrlRequest, boolean>[] = []
  const push = <Q, A>(list: Sheet<Q, A>[], request: Q, signal: AbortSignal): Promise<A> =>
    new Promise<A>((answer, fail) => list.push({ request, signal, answer, fail }))
  const sheets: PluginSheets = {
    ask: (request, signal) => push(asks, request, signal),
    openUrl: (request, signal) => push(urls, request, signal),
  }
  return { sheets, asks, urls }
}

/** The window layer's side of the seam, recorded. */
function fakeLayer() {
  const shown: PluginWindowRow[][] = []
  const layer = {
    show: vi.fn((rows: PluginWindowRow[]) => {
      shown.push(structuredClone(rows))
    }),
    focus: vi.fn((_plugin: string, _window: string) => {}),
    set: vi.fn((_plugin: string, _window: string, _change: WindowChange) => {}),
  } satisfies PluginWindowLayer
  const rows = (): PluginWindowRow[] => shown.at(-1) ?? []
  return { layer, shown, rows, row: (window: string) => rows().find((r) => r.window === window) }
}

type Outcome = { ok?: unknown; refusal?: string; code?: number }

/** How a plugin's call ended. */
const tried = (call: Promise<unknown>): Promise<Outcome> =>
  call.then(
    (ok) => ({ ok }),
    (e: unknown) => {
      const err = e as { code?: number; data?: { refusal?: string } }
      return { code: err.code, ...(err.data?.refusal === undefined ? {} : { refusal: err.data.refusal }) }
    },
  )

const UI_WINDOWS = [
  { id: 'main', title: 'Main‮ window', html: 'ui/index.html' },
  { id: 'tools', title: 'Tools', html: 'ui/tools.html' },
]

const uiRow = (id = ID, inst: Partial<Installed> = {}, man: Partial<Record<string, unknown>> = {}): Extract<Listed, { kind: 'installed' }> => ({
  kind: 'installed',
  installed: installed({ id, optional_granted: [], ...inst }),
  manifest: manifest({
    id,
    name: 'Hel‮lo\nPlugin',
    activation: [],
    optionalPermissions: ['view'],
    contributes: {
      commands: [
        { id: 'greet', class: 'read_only', summary: 'Greets.', timeout_ms: 1_000 },
        { id: 'tag', class: 'mutating', summary: 'Adds a tag.' },
      ],
      actions: [
        { id: 'show', label: 'Show', command: 'ui.open:main', args: { part: 7 } },
        { id: 'bare', label: 'Bare', command: 'ui.open:tools' },
        { id: 'picked', label: 'Picked', command: 'ui.open:tools', when: 'selection.count == 1' },
        { id: 'go', label: 'Go', command: 'greet' },
      ],
      windows: UI_WINDOWS,
    },
    ...man,
  }),
  previous_version: null,
})

const uiPackage = async (id: string, path: string): Promise<ArrayBuffer> => new TextEncoder().encode(path.endsWith('.html') ? '<p>a page</p>' : id).buffer as ArrayBuffer

const saysDeclined: NonNullable<HostEnv['grants']> = { decide: async () => 'declined' }

/** Everything a `hew.ui.*` case needs, around one harness. */
function uiKit() {
  const s = fakeSheets()
  const w = fakeLayer()
  const hews = new Map<string, Hew>()
  const greet = new Map<string, () => Promise<unknown>>()
  let h!: Harness
  let clock = 0
  const mainFor =
    (id: string): Main =>
    (hew) => {
      hews.set(id, hew)
      hew.commands.handle('greet', async () => (await greet.get(id)?.()) ?? { done: true })
      hew.commands.handle('tag', async () => (await greet.get(`${id} tag`)?.()) ?? { done: true })
    }
  const settle = async (): Promise<void> => {
    if (vi.isFakeTimers()) await vi.advanceTimersByTimeAsync(1)
    else await new Promise((r) => setTimeout(r, 5))
    await flush(60)
  }
  const settleLong = async (): Promise<void> => {
    for (let i = 0; i < 8; i++) await settle()
  }
  async function begin(opts: HarnessOpts = {}, env: Record<string, unknown> = {}): Promise<Harness> {
    h = harness({
      list: [uiRow()],
      readFile: uiPackage,
      main: mainFor(ID),
      mains: { [ID]: mainFor(ID), [OTHER_ID]: mainFor(OTHER_ID) },
      sched: { now: () => clock, later: (fn) => queueMicrotask(fn) },
      grants: saysDeclined,
      timings: { declineMs: 0 },
      ...opts,
      env: { sheets: s.sheets, windowLayer: w.layer, ...env },
    })
    await h.host.sync()
    return h
  }
  /** Starts plugin `id` with a command and returns its `hew`. */
  async function running(id = ID): Promise<Hew> {
    await call(h, `${id}.greet`)
    return hews.get(id)!
  }
  async function surfaceFor(window = 'main'): Promise<FakeSurface> {
    for (let i = 0; i < 40; i++) {
      const found = [...h.surfaces].reverse().find((x) => x.info.window === window && !x.removed && x.posted.some((p) => p.message.t === 'surface_start'))
      if (found !== undefined) return found
      await settle()
    }
    throw new Error(`no surface for ${window}: ${h.logs.join(' | ')}`)
  }
  async function openReady(window = 'main', params?: unknown): Promise<FakeSurface> {
    void Promise.resolve(h.host.openWindow(ID, window, params)).catch(() => {})
    const surface = await surfaceFor(window)
    surface.send({ t: 'ready' })
    await settle()
    return surface
  }
  /** How the activation gate answers now (it spends a stamp that passes). */
  async function gate(hew: Hew): Promise<'passed' | string> {
    const out = await tried(hew.api.permissions.request({ permissions: ['view'] } as never))
    return out.refusal === 'request_declined' ? 'passed' : (out.refusal ?? JSON.stringify(out))
  }
  const posted = (surface: FakeSurface, t: string): Wire[] => surface.posted.filter((p) => p.message.t === t).map((p) => p.message)
  const toRealm = (t: string, realm = 0): Wire[] => (h.realms[realm]?.toRealm ?? []).filter((m) => m.t === t) as unknown as Wire[]
  return {
    ...s,
    ...w,
    hews,
    greet,
    settle,
    settleLong,
    begin,
    running,
    surfaceFor,
    openReady,
    gate,
    posted,
    toRealm,
    at: (ms: number) => (clock = ms),
    tick: (ms: number) => (clock += ms),
    restart: (id = ID): Promise<void> => (h.host as unknown as RestartingHost).restartPlugin(id),
    dispose() {
      h?.host.dispose()
      vi.useRealTimers()
    },
  }
}

type UiKit = ReturnType<typeof uiKit>

/** A fresh kit for each case of the describe block that calls this. */
function useUiKit(): () => UiKit {
  let kit: UiKit
  beforeEach((ctx) => {
    requiresPreview(ctx, 'plugins')
    setBusy(null)
    kit = uiKit()
  })
  afterEach(() => kit?.dispose())
  return () => kit
}

const ASK = { title: 'Cut list', fields: [{ id: 'kerf', kind: 'length', label: 'Kerf', default: 0.003 }] }
const URL_OK = 'https://example.com/docs?page=2#top'

/** The seven commands, each with params that fit. */
const UI_CALLS: [string, (hew: Hew) => Promise<unknown>][] = [
  ['hew.ui.toast', (hew) => hew.api.ui.toast({ text: 'Done' })],
  ['hew.ui.open', (hew) => hew.api.ui.open({ window: 'main' })],
  ['hew.ui.close', (hew) => hew.api.ui.close({ window: 'main' })],
  ['hew.ui.window.set', (hew) => hew.api.ui.window.set({ window: 'main', title: 'Parts' })],
  ['hew.ui.window.focus', (hew) => hew.api.ui.window.focus({ window: 'main' })],
  ['hew.ui.ask', (hew) => hew.api.ui.ask(ASK as never)],
  ['hew.ui.open_url', (hew) => hew.api.ui.openUrl({ url: URL_OK })],
]

describe('the plugin host, hew.ui.* and the kernel', () => {
  const kit = useUiKit()

  /** That no effect of any `hew.ui.*` command happened. */
  const nothingShown = (h: Harness): void => {
    expect(h.toasts).toEqual([])
    expect(h.surfaces).toHaveLength(0)
    expect(h.host.openWindows(ID)).toEqual([])
    expect(kit().asks).toHaveLength(0)
    expect(kit().urls).toHaveLength(0)
    expect(kit().layer.focus).not.toHaveBeenCalled()
    expect(kit().layer.set).not.toHaveBeenCalled()
  }

  for (const [method, send] of UI_CALLS) {
    it(`sends ${method} to the kernel first, on the realm's own connection`, async () => {
      const h = await kit().begin()
      const hew = await kit().running()
      h.host.noteUserActivation(ID)
      void tried(send(hew))
      await kit().settleLong()
      const conn = pluginConns(h)[0]
      const frames = h.scene.api_dispatch.mock.calls.filter(([c]) => c === conn).map(([, f]) => (JSON.parse(f) as { method: string }).method)
      expect(frames).toContain(method)
    })

    it(`performs nothing when the kernel answers ${method} with anything but host_capability_missing, and passes the answer on`, async () => {
      const h = await kit().begin()
      const hew = await kit().running()
      h.host.noteUserActivation(ID)
      const run = h.scene.run
      h.scene.run = (conn, frame, stamp) => {
        const req = JSON.parse(frame) as { id: unknown; method: string }
        if (req.method !== method) return run(conn, frame, stamp)
        return JSON.stringify({ reply: JSON.stringify({ jsonrpc: '2.0', id: req.id, error: { code: -32000, message: 'refused', data: { refusal: 'dry_run_host_command' } } }) })
      }
      expect(await tried(send(hew))).toEqual({ code: -32000, refusal: 'dry_run_host_command' })
      await kit().settleLong()
      nothingShown(h)
    })

    it(`M16: ${method} from a first-party connection gets the kernel's refusal and shows nothing`, async () => {
      const h = await kit().begin()
      const params: Record<string, unknown> = { 'hew.ui.toast': { text: 'Done' }, 'hew.ui.ask': ASK, 'hew.ui.open_url': { url: URL_OK } }
      const reply = await call(h, method, params[method] ?? { window: 'main' })
      expect(reply.error?.data?.refusal).toBe('host_capability_missing')
      await kit().settleLong()
      nothingShown(h)
    })
  }

  it("passes the kernel's refusal of bad params on, with no effect", async () => {
    const h = await kit().begin()
    const hew = await kit().running()
    expect(await tried(hew.api.ui.toast({ text: 'x'.repeat(201) }))).toEqual({ code: -32602 })
    expect(await tried(hew.api.ui.open({ window: 'main', surprise: 1 } as never))).toEqual({ code: -32602 })
    nothingShown(h)
  })

  it('counts window params in characters, as the kernel does, not in UTF-16 units', async () => {
    await kit().begin()
    const hew = await kit().running()
    // `{"a":"..."}` is 8 characters around the text; each of these is one
    // character and two UTF-16 units.
    const fits = { a: '\u{1F9F1}'.repeat(65_536 - 8) }
    expect(await tried(hew.api.ui.open({ window: 'main', params: fits }))).toEqual({ ok: {} })
    expect((await tried(hew.api.ui.open({ window: 'main', params: { a: `${fits.a}x` } }))).code).toBe(-32602)
  })

  it('where there are no sheets to show, ask and open_url keep the kernel answer', async () => {
    const h = await kit().begin({}, { sheets: undefined })
    const hew = await kit().running()
    h.host.noteUserActivation(ID)
    expect((await tried(hew.api.ui.ask(ASK as never))).refusal).toBe('host_capability_missing')
    expect((await tried(hew.api.ui.openUrl({ url: URL_OK }))).refusal).toBe('host_capability_missing')
  })
})

describe('the plugin host, hew.ui.toast', () => {
  const kit = useUiKit()

  const shown = (h: Harness): string[] => h.toastCalls.map((t) => t.message)

  it("shows the text under the plugin's name, both cleaned, with its kind, info when left out", async () => {
    const h = await kit().begin()
    const hew = await kit().running()
    expect(await tried(hew.api.ui.toast({ text: 'Exported‮\n\n3 parts' }))).toEqual({ ok: {} })
    await hew.api.ui.toast({ text: 'Careful', kind: 'warning' })
    await hew.api.ui.toast({ text: 'Broken', kind: 'error' })
    expect(h.toastCalls).toEqual([
      { message: 'Exported 3 parts', options: { from: 'Hello Plugin', kind: 'info' } },
      { message: 'Careful', options: { from: 'Hello Plugin', kind: 'warning' } },
      { message: 'Broken', options: { from: 'Hello Plugin', kind: 'error' } },
    ])
  })

  it('needs no permission, window or activation, and works in Shop', async () => {
    const h = await kit().begin({ platform: 'shop', list: [uiRow(ID, { grant: [] }, { permissions: [] })] })
    const hew = await kit().running()
    expect(await tried(hew.api.ui.toast({ text: 'Hello' }))).toEqual({ ok: {} })
    expect(shown(h)).toEqual(['Hello'])
  })

  it('shows at most 5 in any 10 seconds, and answers every call', async () => {
    const h = await kit().begin()
    const hew = await kit().running()
    const say = async (ms: number, text: string): Promise<void> => {
      kit().at(ms)
      expect(await tried(hew.api.ui.toast({ text })), text).toEqual({ ok: {} })
    }
    for (let i = 0; i < 5; i++) await say(100_000 + i * 2_000, `toast ${i}`)
    await say(108_500, 'sixth')
    await say(109_900, 'seventh')
    expect(shown(h)).toEqual(['toast 0', 'toast 1', 'toast 2', 'toast 3', 'toast 4'])
    // The first one leaves the window; the second has not.
    await say(110_001, 'eighth')
    await say(110_500, 'ninth')
    expect(shown(h).slice(5)).toEqual(['eighth'])
    await say(112_001, 'tenth')
    expect(shown(h).slice(5)).toEqual(['eighth', 'tenth'])
  })

  it('combines a repeat: one already shown in the last 10 seconds is not shown again and takes no place', async () => {
    const h = await kit().begin()
    const hew = await kit().running()
    kit().at(100_000)
    for (let i = 0; i < 20; i++) expect(await tried(hew.api.ui.toast({ text: 'Saved' }))).toEqual({ ok: {} })
    for (const text of ['b', 'c', 'd', 'e', 'f']) await hew.api.ui.toast({ text })
    expect(shown(h)).toEqual(['Saved', 'b', 'c', 'd', 'e'])
    kit().at(110_001)
    await hew.api.ui.toast({ text: 'Saved' })
    expect(shown(h)).toEqual(['Saved', 'b', 'c', 'd', 'e', 'Saved'])
  })

  it('counts each plugin by itself, and a reload does not start the count again', async () => {
    const h = await kit().begin({ list: [uiRow(), uiRow(OTHER_ID, {}, { name: 'Other' })] })
    kit().at(100_000)
    const first = await kit().running()
    for (let i = 0; i < 7; i++) await first.api.ui.toast({ text: `a${i}` })
    const other = await kit().running(OTHER_ID)
    await other.api.ui.toast({ text: 'b0' })
    expect(shown(h)).toEqual(['a0', 'a1', 'a2', 'a3', 'a4', 'b0'])
    await h.host.reload(ID)
    kit().at(101_000)
    const again = await kit().running()
    await again.api.ui.toast({ text: 'after reload' })
    expect(shown(h)).toHaveLength(6)
  })
})

describe('the plugin host, hew.ui.open, close, window.set and window.focus', () => {
  const kit = useUiKit()

  it('opens the window with the params and answers {}', async () => {
    const h = await kit().begin()
    const hew = await kit().running()
    expect(await tried(hew.api.ui.open({ window: 'main', params: { part: 7 } }))).toEqual({ ok: {} })
    const surface = await kit().surfaceFor('main')
    expect(kit().posted(surface, 'surface_start')[0].params).toBe('{"part":7}')
    expect(h.host.openWindows(ID)).toEqual(['main'])
    expect(h.toasts).toEqual([])
  })

  it('M7: on an open window it brings it forward and replaces its params, with no new frame', async () => {
    const h = await kit().begin()
    const hew = await kit().running()
    const surface = await kit().openReady('main', { n: 1 })
    kit().layer.focus.mockClear()
    expect(await tried(hew.api.ui.open({ window: 'main', params: { n: 2 } }))).toEqual({ ok: {} })
    expect(kit().layer.focus.mock.calls).toEqual([[ID, 'main']])
    expect(kit().posted(surface, 'params')).toEqual([{ t: 'params', params: '{"n":2}' }])
    expect(h.surfaces).toHaveLength(1)
  })

  it('M10, M9: close answers whether the window was open, and a close is reported as the plugin\'s', async () => {
    const h = await kit().begin()
    const hew = await kit().running()
    const surface = await kit().openReady()
    expect(await tried(hew.api.ui.close({ window: 'tools' }))).toEqual({ ok: { closed: false } })
    expect(h.scene.note_ui_event).not.toHaveBeenCalled()
    expect(await tried(hew.api.ui.close({ window: 'main' }))).toEqual({ ok: { closed: true } })
    expect(surface.removed).toBe(true)
    expect(kit().toRealm('surface_gone')).toMatchObject([{ window: 'main', reason: 'plugin' }])
    expect(h.scene.note_ui_event.mock.calls).toEqual([[ID, 'window_closed', 'main', 'plugin']])
    expect(await tried(hew.api.ui.close({ window: 'main' }))).toEqual({ ok: { closed: false } })
  })

  it('refuses unknown_window for a window the manifest does not declare', async () => {
    const h = await kit().begin()
    const hew = await kit().running()
    const calls = [
      () => hew.api.ui.open({ window: 'nope' }),
      () => hew.api.ui.close({ window: 'nope' }),
      () => hew.api.ui.window.set({ window: 'nope', title: 'x' }),
      () => hew.api.ui.window.focus({ window: 'nope' }),
    ]
    for (const c of calls) expect((await tried(c())).refusal).toBe('unknown_window')
    expect(h.surfaces).toHaveLength(0)
    expect(kit().layer.set).not.toHaveBeenCalled()
    expect(kit().layer.focus).not.toHaveBeenCalled()
  })

  it('refuses window_not_open to set or focus a declared window that is not open', async () => {
    await kit().begin()
    const hew = await kit().running()
    expect((await tried(hew.api.ui.window.set({ window: 'main', title: 'x' }))).refusal).toBe('window_not_open')
    expect((await tried(hew.api.ui.window.focus({ window: 'main' }))).refusal).toBe('window_not_open')
    expect(kit().layer.set).not.toHaveBeenCalled()
    expect(kit().layer.focus).not.toHaveBeenCalled()
  })

  it('focus brings the window forward, and set hands the layer what was asked, the title cleaned', async () => {
    await kit().begin()
    const hew = await kit().running()
    await kit().openReady()
    kit().layer.focus.mockClear()
    expect(await tried(hew.api.ui.window.focus({ window: 'main' }))).toEqual({ ok: {} })
    expect(kit().layer.focus.mock.calls).toEqual([[ID, 'main']])
    expect(await tried(hew.api.ui.window.set({ window: 'main', size: [300, 200], position: 'center' }))).toEqual({ ok: {} })
    expect(await tried(hew.api.ui.window.set({ window: 'main', size: 'default', position: [10, 20], title: 'Parts‮\n list' } as never))).toEqual({ ok: {} })
    expect(kit().layer.set.mock.calls).toEqual([
      [ID, 'main', { size: [300, 200], position: 'center' }],
      [ID, 'main', { size: 'default', position: [10, 20], title: 'Parts list' }],
    ])
  })

  it("reaches only the caller's own windows", async () => {
    const h = await kit().begin({ list: [uiRow(), uiRow(OTHER_ID)] })
    const surface = await kit().openReady()
    const other = await kit().running(OTHER_ID)
    expect(await tried(other.api.ui.close({ window: 'main' }))).toEqual({ ok: { closed: false } })
    expect((await tried(other.api.ui.window.focus({ window: 'main' }))).refusal).toBe('window_not_open')
    expect(surface.removed).toBe(false)
    expect(h.host.openWindows(ID)).toEqual(['main'])
  })

  describe('P2-3, M10: in Shop', () => {
    it('hew.ui.open is refused not_available_in_shop with one plain toast', async () => {
      const h = await kit().begin({ platform: 'shop' })
      const hew = await kit().running()
      expect((await tried(hew.api.ui.open({ window: 'main' }))).refusal).toBe('not_available_in_shop')
      await kit().settleLong()
      expect(h.surfaces).toHaveLength(0)
      expect(h.toasts).toHaveLength(1)
    })

    it("hew.ui.open_url is refused not_available_in_shop even where no sheet can be drawn", async () => {
      await kit().begin({ platform: 'shop' }, { sheets: undefined })
      const hew = await kit().running()
      expect((await tried(hew.api.ui.openUrl({ url: URL_OK }))).refusal).toBe('not_available_in_shop')
      // A form works in Shop, so without a sheet it has only the kernel's answer.
      expect((await tried(hew.api.ui.ask(ASK as never))).refusal).toBe('host_capability_missing')
    })

    for (const method of ['hew.ui.close', 'hew.ui.window.set', 'hew.ui.window.focus', 'hew.ui.open_url']) {
      it(`${method} is refused not_available_in_shop`, async () => {
        const h = await kit().begin({ platform: 'shop' })
        const hew = await kit().running()
        h.host.noteUserActivation(ID)
        const send = UI_CALLS.find(([m]) => m === method)![1]
        expect((await tried(send(hew))).refusal).toBe('not_available_in_shop')
        expect(kit().urls).toHaveLength(0)
      })
    }
  })
})

describe('the plugin host, a ui.open action', () => {
  const kit = useUiKit()

  const act = (h: Harness, action: string, when: WhenContext = whenAt()) => h.host.runAction(ID, action, when)

  it("P1-20: opens its window with the action's args, starting the plugin with activation 'surface', and runs no command", async () => {
    const h = await kit().begin()
    expect(await act(h, 'show')).toBe('ran')
    const surface = await kit().surfaceFor('main')
    expect(kit().posted(surface, 'surface_start')[0].params).toBe('{"part":7}')
    expect(h.realms).toHaveLength(1)
    expect(h.realms[0].toRealm[0]).toMatchObject({ t: 'hello', activation: 'surface' })
    expect(kit().toRealm('forward')).toEqual([])
    expect(h.toasts).toEqual([])
  })

  it('sends {} for an action with no args, and on an open window brings it forward with them', async () => {
    const h = await kit().begin()
    expect(await act(h, 'bare')).toBe('ran')
    const surface = await kit().surfaceFor('tools')
    expect(kit().posted(surface, 'surface_start')[0].params).toBe('{}')
    surface.send({ t: 'ready' })
    await kit().settle()
    kit().layer.focus.mockClear()
    expect(await act(h, 'bare')).toBe('ran')
    expect(kit().layer.focus.mock.calls).toEqual([[ID, 'tools']])
    expect(h.surfaces).toHaveLength(1)
  })

  it('P1-6: the click is an act of the person for the plugin', async () => {
    const h = await kit().begin()
    await act(h, 'show')
    await kit().surfaceFor('main')
    expect(await kit().gate(kit().hews.get(ID)!)).toBe('passed')
  })

  it('does nothing while its when is false, for a stopped plugin, or while the document is busy', async () => {
    const h = await kit().begin()
    expect(await act(h, 'picked', whenAt(0))).toBe('disabled')
    h.scene.compounds.push({ kernel: 1n, forward: 999 })
    expect(await act(h, 'show')).toBe('busy')
    h.scene.compounds.pop()
    await kit().settleLong()
    expect(h.surfaces).toHaveLength(0)
    expect(h.realms).toHaveLength(0)
    await kit().running()
    h.realms[0].send({ t: 'error', message: 'boom' })
    await kit().settle()
    expect(await act(h, 'show')).toBe('disabled')
    expect(h.surfaces).toHaveLength(0)
  })

  it('in Shop it opens nothing', async () => {
    const h = await kit().begin({ platform: 'shop' })
    expect(await act(h, 'show', whenAt(0, 'shop'))).toBe('disabled')
    await kit().settleLong()
    expect(h.surfaces).toHaveLength(0)
  })
})

describe('the plugin host, plugin windows on the Windows desktop (CB-RULINGS R43)', () => {
  const kit = useUiKit()

  /** A host told it is the Windows desktop, with the gate at `on`. */
  const windowsDesktop = (on: boolean) =>
    kit().begin({}, { windowGate: { pluginWindows: () => on, refusal: 'Plugin windows are not available on Windows yet.' } })

  it('while the constant is false, refuses hew.ui.open host_capability_missing with its words', async () => {
    const h = await windowsDesktop(false)
    const hew = await kit().running()
    h.host.noteUserActivation(ID)
    const error = await hew.api.ui.open({ window: 'main' }).then(
      () => null,
      (e: unknown) => e as { data?: { refusal?: string; explanation?: string } },
    )
    expect(error?.data?.refusal).toBe('host_capability_missing')
    expect(error?.data?.explanation).toBe('Plugin windows are not available on Windows yet.')
    await kit().settleLong()
    expect(h.surfaces).toHaveLength(0)
    expect(h.host.openWindows(ID)).toEqual([])
    // Nothing is open for the rest to act on.
    expect(await tried(hew.api.ui.close({ window: 'main' }))).toEqual({ ok: { closed: false } })
    expect((await tried(hew.api.ui.window.focus({ window: 'main' }))).refusal).toBe('window_not_open')
    expect((await tried(hew.api.ui.window.set({ window: 'main', title: 'x' }))).refusal).toBe('window_not_open')
  })

  it('while the constant is false, a ui.open action does not run and opens nothing', async () => {
    const h = await windowsDesktop(false)
    expect(await h.host.runAction(ID, 'show', whenAt())).toBe('disabled')
    await expect(h.host.openWindow(ID, 'main')).rejects.toThrow('Plugin windows are not available on Windows yet.')
    await kit().settleLong()
    expect(h.surfaces).toHaveLength(0)
  })

  it('when the constant is true, windows open as anywhere else', async () => {
    const h = await windowsDesktop(true)
    const hew = await kit().running()
    expect(await tried(hew.api.ui.open({ window: 'main' }))).toEqual({ ok: {} })
    await kit().surfaceFor('main')
    expect(await h.host.runAction(ID, 'bare', whenAt())).toBe('ran')
    await kit().surfaceFor('tools')
  })

  it('reads the gate at each call, so turning it on for the session takes effect at once', async () => {
    let on = false
    const h = await kit().begin({}, { windowGate: { pluginWindows: () => on, refusal: 'Plugin windows are not available on Windows yet.' } })
    expect(await h.host.runAction(ID, 'show', whenAt())).toBe('disabled')
    on = true
    expect(await h.host.runAction(ID, 'show', whenAt())).toBe('ran')
    await kit().surfaceFor('main')
  })
})

describe('the plugin host, plugin windows on a tier that is off (CB-RULINGS R45)', () => {
  const kit = useUiKit()

  it('refuses hew.ui.open with the words the tier gives, and opens nothing', async () => {
    const h = await kit().begin({}, { windowGate: { pluginWindows: () => false, refusal: 'Plugin windows are not available in the browser yet.' } })
    const hew = await kit().running()
    h.host.noteUserActivation(ID)
    const error = await hew.api.ui.open({ window: 'main' }).then(
      () => null,
      (e: unknown) => e as { data?: { refusal?: string; explanation?: string } },
    )
    expect(error?.data?.refusal).toBe('host_capability_missing')
    expect(error?.data?.explanation).toBe('Plugin windows are not available in the browser yet.')
    expect(await h.host.runAction(ID, 'show', whenAt())).toBe('disabled')
    await kit().settleLong()
    expect(h.surfaces).toHaveLength(0)
  })

  it('without a gate, never refuses', async () => {
    const h = await kit().begin()
    const hew = await kit().running()
    expect(await tried(hew.api.ui.open({ window: 'main' }))).toEqual({ ok: {} })
    await kit().surfaceFor('main')
    expect(h.host.openWindows(ID)).toEqual(['main'])
  })
})

describe('the plugin host, hew.ui.ask', () => {
  const kit = useUiKit()

  it('M10: needs no window and no activation, and shows the form under the plugin name with its texts cleaned', async () => {
    await kit().begin()
    const hew = await kit().running()
    const result = tried(
      hew.api.ui.ask({
        title: 'Cut‮ list\n options',
        fields: [
          { id: 'kerf', kind: 'length', label: 'Kerf‮\n width', default: 0.003, min: 0, max: 0.01, step: 0.001, placeholder: 'e.g.‮\n 3 mm' },
          { id: 'grain', kind: 'select', label: 'Grain', options: ['With', 'Across'], default: 'With' },
        ],
        buttons: ['Pack‮\n it', 'Not‮ now'],
      } as never),
    )
    await vi.waitFor(() => expect(kit().asks).toHaveLength(1))
    expect(kit().asks[0].request).toEqual({
      plugin: ID,
      pluginName: 'Hello Plugin',
      title: 'Cut list options',
      fields: [
        { id: 'kerf', kind: 'length', label: 'Kerf width', default: 0.003, min: 0, max: 0.01, step: 0.001, placeholder: 'e.g. 3 mm' },
        { id: 'grain', kind: 'select', label: 'Grain', options: ['With', 'Across'], default: 'With' },
      ],
      buttons: ['Pack it', 'Not now'],
    })
    expect(kit().asks[0].signal.aborted).toBe(false)
    kit().asks[0].answer({ values: { kerf: 0.004, grain: 'Across' } })
    expect(await result).toEqual({ ok: { values: { kerf: 0.004, grain: 'Across' } } })
  })

  it('gives null buttons when the plugin names none, and passes a cancel on; no ui_cancel event is emitted (R10)', async () => {
    const h = await kit().begin()
    const hew = await kit().running()
    const result = tried(hew.api.ui.ask(ASK as never))
    await vi.waitFor(() => expect(kit().asks).toHaveLength(1))
    expect(kit().asks[0].request.buttons).toBeNull()
    kit().asks[0].answer({ cancelled: true })
    expect(await result).toEqual({ ok: { cancelled: true } })
    expect(h.scene.note_ui_event).not.toHaveBeenCalled()
  })

  it('works in Shop', async () => {
    await kit().begin({ platform: 'shop' })
    const hew = await kit().running()
    const result = tried(hew.api.ui.ask(ASK as never))
    await vi.waitFor(() => expect(kit().asks).toHaveLength(1))
    kit().asks[0].answer({ cancelled: true })
    expect(await result).toEqual({ ok: { cancelled: true } })
  })

  it('P2-14: one at a time for each plugin; a second is refused request_pending, and the next after the answer is shown', async () => {
    await kit().begin({ list: [uiRow(), uiRow(OTHER_ID)] })
    const hew = await kit().running()
    const first = tried(hew.api.ui.ask(ASK as never))
    await vi.waitFor(() => expect(kit().asks).toHaveLength(1))
    expect((await tried(hew.api.ui.ask(ASK as never))).refusal).toBe('request_pending')
    expect(kit().asks).toHaveLength(1)
    const other = await kit().running(OTHER_ID)
    void tried(other.api.ui.ask(ASK as never))
    await vi.waitFor(() => expect(kit().asks).toHaveLength(2))
    expect(kit().asks[1].request.plugin).toBe(OTHER_ID)
    kit().asks[0].answer({ cancelled: true })
    await first
    void tried(hew.api.ui.ask(ASK as never))
    await vi.waitFor(() => expect(kit().asks).toHaveLength(3))
  })

  it('a sheet that fails answers the call and leaves the next one free', async () => {
    await kit().begin()
    const hew = await kit().running()
    const first = tried(hew.api.ui.ask(ASK as never))
    await vi.waitFor(() => expect(kit().asks).toHaveLength(1))
    kit().asks[0].fail(new Error('the sheet could not be drawn'))
    expect(await first).toEqual({ ok: { cancelled: true } })
    void tried(hew.api.ui.ask(ASK as never))
    await vi.waitFor(() => expect(kit().asks).toHaveLength(2))
  })

  it("stops the clock of the forward it was asked in while the person decides", async () => {
    const h = await kit().begin()
    // `greet` is given 1 s.
    kit().greet.set(ID, async () => await kit().hews.get(ID)!.api.ui.ask(ASK as never))
    const reply = call(h, `${ID}.greet`)
    await vi.waitFor(() => expect(kit().asks).toHaveLength(1))
    await new Promise((r) => setTimeout(r, 1_500))
    expect(h.host.states()[ID]).toBe('activated')
    kit().asks[0].answer({ cancelled: true })
    expect((await reply).result).toEqual({ cancelled: true })
  })

  it('two forms that together pass the budget: the second stops the clock only for what is left', async () => {
    const h = await kit().begin({ timings: { decisionMs: 1_500, pingMs: 60_000 } })
    // `greet` is given 1 s, and asks twice.
    kit().greet.set(ID, async () => {
      await kit().hews.get(ID)!.api.ui.ask(ASK as never)
      return await kit().hews.get(ID)!.api.ui.ask(ASK as never)
    })
    let reply: Reply | undefined
    void call(h, `${ID}.greet`).then((r) => (reply = r))
    await vi.waitFor(() => expect(kit().asks).toHaveLength(1))
    await new Promise((r) => setTimeout(r, 1_100))
    kit().asks[0].answer({ cancelled: true })
    await vi.waitFor(() => expect(kit().asks).toHaveLength(2))
    const second = Date.now()
    // About 0.4 s of stopped clock is left, then the command's own second.
    await new Promise((r) => setTimeout(r, 700))
    expect(reply).toBeUndefined()
    await vi.waitFor(() => expect(reply).toBeDefined(), { timeout: 2_500, interval: 20 })
    expect(Date.now() - second).toBeLessThan(2_400)
    expect(reply!.error).toBeDefined()
    expect(kit().asks[1].signal.aborted).toBe(true)
  }, 10_000)

  it('a command that asks again on every cancel is ended by its timeout', async () => {
    const h = await kit().begin({ timings: { decisionMs: 800, pingMs: 60_000 } })
    kit().greet.set(ID, async () => {
      for (;;) await kit().hews.get(ID)!.api.ui.ask(ASK as never)
    })
    let reply: Reply | undefined
    const began = Date.now()
    void call(h, `${ID}.greet`).then((r) => (reply = r))
    // The person cancels each form a moment after it shows.
    let answered = 0
    const person = setInterval(() => {
      if (kit().asks.length > answered) kit().asks[answered++].answer({ cancelled: true })
    }, 100)
    try {
      await vi.waitFor(() => expect(reply).toBeDefined(), { timeout: 4_000, interval: 20 })
    } finally {
      clearInterval(person)
    }
    expect(reply!.error).toBeDefined()
    // Not before the budget and the command's second are both spent.
    expect(Date.now() - began).toBeGreaterThan(1_500)
    expect(answered).toBeGreaterThan(3)
    expect(h.host.states()[ID]).toBe('crashed')
  }, 10_000)

  it('a plugin with a form open is not unloaded for idleness; once answered, it is', async () => {
    const h = await kit().begin({ timings: { pingMs: 10, idleMs: 60, drainMs: 200 }, sched: { now: () => Date.now(), later: (fn) => queueMicrotask(fn) } })
    const hew = await kit().running()
    void tried(hew.api.ui.ask(ASK as never))
    await vi.waitFor(() => expect(kit().asks).toHaveLength(1))
    await new Promise((r) => setTimeout(r, 300))
    expect(h.host.states()[ID]).toBe('activated')
    kit().asks[0].answer({ cancelled: true })
    await vi.waitFor(() => expect(h.host.states()[ID]).toBe('enabled'))
  })
})

describe('the plugin host, hew.ui.open_url', () => {
  const kit = useUiKit()

  async function ready(opts: HarnessOpts = {}): Promise<{ h: Harness; hew: Hew; open: (url: string) => Promise<Outcome> }> {
    kit().at(100_000)
    const h = await kit().begin(opts)
    const hew = await kit().running()
    return { h, hew, open: (url) => tried(hew.api.ui.openUrl({ url })) }
  }

  it('M10: shows the whole URL under the plugin name, and answers what the person did; the host opens nothing itself', async () => {
    const opener = vi.spyOn(window, 'open').mockImplementation(() => null)
    const { h, open } = await ready()
    for (const [i, opened] of [true, false].entries()) {
      h.host.noteUserActivation(ID)
      const result = open(URL_OK)
      await vi.waitFor(() => expect(kit().urls).toHaveLength(i + 1))
      expect(kit().urls[i].request).toEqual({ plugin: ID, pluginName: 'Hello Plugin', url: URL_OK })
      kit().urls[i].answer(opened)
      expect(await result).toEqual({ ok: { opened } })
    }
    expect(opener).not.toHaveBeenCalled()
    opener.mockRestore()
  })

  for (const url of ['ftp://example.com/x', 'javascript:alert(1)', 'file:///etc/passwd', 'data:text/html,hi', 'mailto:a@example.com', 'example.com/docs', '//example.com/docs']) {
    it(`refuses url_scheme_refused for ${url}`, async () => {
      const { h, open } = await ready()
      h.host.noteUserActivation(ID)
      expect((await open(url)).refusal).toBe('url_scheme_refused')
      expect(kit().urls).toHaveLength(0)
    })
  }

  // R39 (S29): user info, and any control character or whitespace, are
  // refused as a bad scheme is.
  for (const url of [
    'https://www.paypal.com@evil.example/',
    'https://user:pass@example.com/',
    'https://:pass@example.com/',
    'https://user@example.com/',
    ' https://example.com/',
    'https://example.com/ ',
    'https://example.com/a b',
    'https://exa\tmple.com/',
    'https://example.com/\n',
    'https://example.com/\u00a0',
    'https://example.com/\u2028',
    'https://example.com/\u0000',
    'https://example.com/\u007f',
    'https://example.com/\u0085',
  ]) {
    it(`refuses url_scheme_refused for ${JSON.stringify(url)}`, async () => {
      const { h, hew, open } = await ready()
      h.host.noteUserActivation(ID)
      expect((await open(url)).refusal).toBe('url_scheme_refused')
      expect(kit().urls).toHaveLength(0)
      // Refused before the activation, which is still there.
      expect(await kit().gate(hew)).toBe('passed')
    })
  }

  for (const [given, opened] of [
    ['HTTPS://EXAMPLE.COM', 'https://example.com/'],
    ['https://bücher.example/a?b=1', 'https://xn--bcher-kva.example/a?b=1'],
    ['https://example.com/a/../b', 'https://example.com/b'],
    ['http://localhost:8080/tool', 'http://localhost:8080/tool'],
    ['http://192.168.1.10/', 'http://192.168.1.10/'],
    ['https://@example.com/', 'https://example.com/'],
  ] as const) {
    it(`opens the parser's own form of ${given}`, async () => {
      const { h, open } = await ready()
      h.host.noteUserActivation(ID)
      void open(given)
      await vi.waitFor(() => expect(kit().urls).toHaveLength(1))
      expect(kit().urls[0].request.url).toBe(opened)
    })
  }

  it('checks the scheme, then the user info, then the length, then the activation', async () => {
    const { open } = await ready()
    expect((await open('ftp://user@example.com/' + 'a'.repeat(3_000))).refusal).toBe('url_scheme_refused')
    expect((await open('https://user@example.com/' + 'a'.repeat(3_000))).refusal).toBe('url_scheme_refused')
    expect((await open('https://example.com/ ' + 'a'.repeat(3_000))).refusal).toBe('url_scheme_refused')
  })

  for (const url of ['http://example.com/', 'HTTPS://EXAMPLE.COM/']) {
    it(`takes ${url}`, async () => {
      const { h, open } = await ready()
      h.host.noteUserActivation(ID)
      void open(url)
      await vi.waitFor(() => expect(kit().urls).toHaveLength(1))
    })
  }

  const sized = (n: number): string => 'https://example.com/' + 'a'.repeat(n - 'https://example.com/'.length)

  it('takes 2,048 characters and refuses url_too_long for one more', async () => {
    const { h, open } = await ready()
    h.host.noteUserActivation(ID)
    expect((await open(sized(2_049))).refusal).toBe('url_too_long')
    void open(sized(2_048))
    await vi.waitFor(() => expect(kit().urls).toHaveLength(1))
    expect(kit().urls[0].request.url).toBe(sized(2_048))
  })

  it('checks the scheme, then the length, then the activation', async () => {
    const { open } = await ready()
    expect((await open('ftp://example.com/' + 'a'.repeat(3_000))).refusal).toBe('url_scheme_refused')
    expect((await open(sized(3_000))).refusal).toBe('url_too_long')
    expect((await open(URL_OK)).refusal).toBe('no_user_activation')
    expect(kit().urls).toHaveLength(0)
  })

  it('a URL refused for its scheme or length leaves the activation unspent', async () => {
    const { h, hew, open } = await ready()
    h.host.noteUserActivation(ID)
    await open('ftp://example.com/')
    await open(sized(3_000))
    expect(await kit().gate(hew)).toBe('passed')
  })

  it('M1: a stamp lets one through and is spent, for every gated command', async () => {
    const { h, hew, open } = await ready()
    h.host.noteUserActivation(ID)
    const first = open(URL_OK)
    await vi.waitFor(() => expect(kit().urls).toHaveLength(1))
    kit().urls[0].answer(true)
    await first
    expect((await open(URL_OK)).refusal).toBe('no_user_activation')
    expect(await kit().gate(hew)).toBe('no_user_activation')
    h.host.noteUserActivation(ID)
    expect(await kit().gate(hew)).toBe('passed')
    expect((await open(URL_OK)).refusal).toBe('no_user_activation')
  })

  it('M1: a stamp lasts 5 seconds and no longer', async () => {
    const { h, open } = await ready()
    h.host.noteUserActivation(ID)
    kit().tick(DEFAULT_TIMINGS.activationMs + 1)
    expect((await open(URL_OK)).refusal).toBe('no_user_activation')
  })

  it('M1: while a command the click started is open it passes every time, however long it runs', async () => {
    const { h } = await ready()
    const outcomes: Outcome[] = []
    kit().greet.set(ID, async () => {
      for (let i = 0; i < 2; i++) {
        kit().tick(60_000)
        outcomes.push(await tried(kit().hews.get(ID)!.api.ui.openUrl({ url: URL_OK })))
      }
      return {}
    })
    const run = h.host.runAction(ID, 'go', whenAt())
    for (let i = 0; i < 2; i++) {
      await vi.waitFor(() => expect(kit().urls).toHaveLength(i + 1))
      kit().urls[i].answer(true)
    }
    expect(await run).toBe('ran')
    expect(outcomes).toEqual([{ ok: { opened: true } }, { ok: { opened: true } }])
  })

  it("stops the clock of the forward it was called in while the sheet is open", async () => {
    const { h } = await ready()
    kit().greet.set(ID, async () => await kit().hews.get(ID)!.api.ui.openUrl({ url: URL_OK }))
    h.host.noteUserActivation(ID)
    const reply = call(h, `${ID}.greet`)
    await vi.waitFor(() => expect(kit().urls).toHaveLength(1))
    await new Promise((r) => setTimeout(r, 1_500))
    expect(h.host.states()[ID]).toBe('activated')
    kit().urls[0].answer(false)
    expect((await reply).result).toEqual({ opened: false })
  })

  it('M10: one URL sheet at a time, apart from the form sheet', async () => {
    const { h, hew, open } = await ready()
    void tried(hew.api.ui.ask(ASK as never))
    await vi.waitFor(() => expect(kit().asks).toHaveLength(1))
    h.host.noteUserActivation(ID)
    void open(URL_OK)
    await vi.waitFor(() => expect(kit().urls).toHaveLength(1))
    h.host.noteUserActivation(ID)
    expect((await open(URL_OK)).refusal).toBe('request_pending')
    expect(kit().urls).toHaveLength(1)
  })

  it('a plugin with a URL sheet open is not unloaded for idleness', async () => {
    const { h, open } = await ready({ timings: { pingMs: 10, idleMs: 60, drainMs: 200, activationMs: 60_000 }, sched: { now: () => Date.now(), later: (fn) => queueMicrotask(fn) } })
    h.host.noteUserActivation(ID)
    void open(URL_OK)
    await vi.waitFor(() => expect(kit().urls).toHaveLength(1))
    await new Promise((r) => setTimeout(r, 300))
    expect(h.host.states()[ID]).toBe('activated')
    kit().urls[0].answer(false)
    await vi.waitFor(() => expect(h.host.states()[ID]).toBe('enabled'))
  })

  describe("from a link in a window (the surface's open_url)", () => {
    const pageLines = (h: Harness): string[] => h.logs.filter((l) => l.startsWith('warn: ') && l.includes(ID))

    it("shows the same sheet after the person's act there, and sends the page nothing back", async () => {
      await ready()
      const surface = await kit().openReady()
      surface.send({ t: 'user_activation', kind: 'pointer' })
      const before = surface.posted.length
      surface.send({ t: 'open_url', url: URL_OK })
      await vi.waitFor(() => expect(kit().urls).toHaveLength(1))
      expect(kit().urls[0].request).toEqual({ plugin: ID, pluginName: 'Hello Plugin', url: URL_OK })
      kit().urls[0].answer(true)
      await kit().settleLong()
      expect(surface.posted.slice(before).filter((p) => p.message.t !== 'ping')).toEqual([])
    })

    it("opens the parser's own form of the link", async () => {
      await ready()
      const surface = await kit().openReady()
      surface.send({ t: 'user_activation', kind: 'pointer' })
      surface.send({ t: 'open_url', url: 'HTTPS://Bücher.example/a/../b' })
      await vi.waitFor(() => expect(kit().urls).toHaveLength(1))
      expect(kit().urls[0].request.url).toBe('https://xn--bcher-kva.example/b')
    })

    it('spends the stamp', async () => {
      const { hew } = await ready()
      const surface = await kit().openReady()
      surface.send({ t: 'user_activation', kind: 'pointer' })
      surface.send({ t: 'open_url', url: URL_OK })
      await vi.waitFor(() => expect(kit().urls).toHaveLength(1))
      expect(await kit().gate(hew)).toBe('no_user_activation')
    })

    for (const [name, url, activated] of [
      ['without an activation', URL_OK, false],
      ['for a scheme that is refused', 'ftp://example.com/', true],
      ['for an address with user info', 'https://www.paypal.com@evil.example/', true],
      ['for an address with whitespace', 'https://example.com/a\tb', true],
    ] as const) {
      it(`${name} writes one warning to the plugin's log and shows nothing`, async () => {
        const { h } = await ready()
        const surface = await kit().openReady()
        if (activated) surface.send({ t: 'user_activation', kind: 'pointer' })
        const before = pageLines(h).length
        surface.send({ t: 'open_url', url })
        await kit().settleLong()
        expect(pageLines(h).slice(before)).toHaveLength(1)
        expect(kit().urls).toHaveLength(0)
        expect(h.host.states()[ID]).toBe('activated')
      })
    }

    it('shows one sheet at a time', async () => {
      const { h } = await ready()
      const surface = await kit().openReady()
      surface.send({ t: 'user_activation', kind: 'pointer' })
      surface.send({ t: 'open_url', url: URL_OK })
      await vi.waitFor(() => expect(kit().urls).toHaveLength(1))
      const before = pageLines(h).length
      surface.send({ t: 'user_activation', kind: 'pointer' })
      surface.send({ t: 'open_url', url: URL_OK })
      await kit().settleLong()
      expect(kit().urls).toHaveLength(1)
      expect(pageLines(h).slice(before)).toHaveLength(1)
    })
  })
})

describe('the plugin host, sheets and a plugin that stops', () => {
  const kit = useUiKit()

  const endings: [string, (h: Harness) => Promise<void> | void][] = [
    ['crashes', (h) => h.realms[0].send({ t: 'error', message: 'boom' })],
    ['is reloaded', (h) => h.host.reload(ID)],
    ['is disabled', (h) => {
      h.list = [uiRow(ID, { enabled: false })]
      return h.host.sync()
    }],
    ['is uninstalled', (h) => {
      h.list = []
      return h.host.sync()
    }],
    ['is blocked', (h) => {
      h.list = [uiRow(ID, { needs_consent: true } as never)]
      return h.host.sync()
    }],
    ['goes with its window', (h) => h.host.dispose()],
  ]
  for (const [name, end] of endings) {
    it(`M10: both sheets close when the plugin ${name}, and a late answer reaches nothing`, async () => {
      const h = await kit().begin()
      const hew = await kit().running()
      void tried(hew.api.ui.ask(ASK as never))
      h.host.noteUserActivation(ID)
      void tried(hew.api.ui.openUrl({ url: URL_OK }))
      await vi.waitFor(() => expect([kit().asks.length, kit().urls.length]).toEqual([1, 1]))
      await end(h)
      await kit().settle()
      expect(kit().asks[0].signal.aborted).toBe(true)
      expect(kit().urls[0].signal.aborted).toBe(true)
      const replies = kit().toRealm('bus').length
      kit().asks[0].answer({ values: {} })
      kit().urls[0].answer(true)
      await kit().settleLong()
      expect(kit().toRealm('bus')).toHaveLength(replies)
    })
  }

  it('the plugin that starts again can ask again', async () => {
    const h = await kit().begin()
    const hew = await kit().running()
    void tried(hew.api.ui.ask(ASK as never))
    await vi.waitFor(() => expect(kit().asks).toHaveLength(1))
    await h.host.reload(ID)
    const again = await kit().running()
    void tried(again.api.ui.ask(ASK as never))
    await vi.waitFor(() => expect(kit().asks).toHaveLength(2))
    expect(kit().asks[1].signal.aborted).toBe(false)
  })
})

describe('the plugin host, window events (M9, R10)', () => {
  const kit = useUiKit()

  it('reports the close button as user, and a navigated surface with surface_closed first as host', async () => {
    const h = await kit().begin()
    await kit().openReady('main')
    const tools = await kit().openReady('tools')
    h.host.closeWindow(ID, 'main', 'user')
    tools.loadAgain()
    await kit().settle()
    expect(h.scene.note_ui_event.mock.calls.map((c) => c.filter((a) => a !== undefined))).toEqual([
      [ID, 'window_closed', 'main', 'user'],
      [ID, 'surface_closed', 'tools'],
      [ID, 'window_closed', 'tools', 'host'],
    ])
  })

  it('reports a window an update removed as host', async () => {
    const h = await kit().begin()
    await kit().openReady('main')
    h.list = [uiRow(ID, { version: '0.2.0' }, { version: '0.2.0', contributes: { commands: [], windows: [UI_WINDOWS[1]] } })]
    await h.host.sync()
    await kit().settle()
    expect(h.scene.note_ui_event.mock.calls.map((c) => c.filter((a) => a !== undefined))).toEqual([[ID, 'window_closed', 'main', 'host']])
  })

  for (const [name, end] of [
    ['a crash', (h: Harness) => h.realms[0].send({ t: 'error', message: 'boom' })],
    ['disabling', (h: Harness) => {
      h.list = [uiRow(ID, { enabled: false })]
      return h.host.sync()
    }],
    ['the host going', (h: Harness) => h.host.dispose()],
  ] as const) {
    it(`reports nothing on ${name}, even when the window is then closed`, async () => {
      const h = await kit().begin()
      await kit().openReady()
      await end(h)
      await kit().settle()
      h.host.closeWindow(ID, 'main', 'user')
      expect(h.scene.note_ui_event).not.toHaveBeenCalled()
    })
  }
})

describe('the plugin host, the open windows across a restart (P2-4, M7)', () => {
  const kit = useUiKit()

  it('C-9: taking a permission back restarts the plugin and reopens its windows with their params', async () => {
    const h = await kit().begin({ list: [uiRow(ID, { optional_granted: ['view'] })] })
    const old = await kit().openReady('main', { n: 5 })
    h.list = [uiRow(ID, { optional_granted: [] })]
    await h.host.sync()
    await vi.waitFor(() => expect(h.surfaces).toHaveLength(2))
    const fresh = await kit().surfaceFor('main')
    expect(old.removed).toBe(true)
    expect(kit().posted(fresh, 'surface_start')[0].params).toBe('{"n":5}')
    expect(h.realms).toHaveLength(2)
  })

  it('C-9: a change of grant after a crash leaves the plugin and its window stopped', async () => {
    const h = await kit().begin({ list: [uiRow(ID, { optional_granted: ['view'] })] })
    const old = await kit().openReady('main', { n: 5 })
    h.realms[0].send({ t: 'error', message: 'boom' })
    await kit().settle()
    h.list = [uiRow(ID, { optional_granted: [] })]
    await h.host.sync()
    await kit().settleLong()
    expect(h.host.states()[ID]).toBe('crashed')
    expect(h.realms).toHaveLength(1)
    expect(h.surfaces).toHaveLength(1)
    expect(old.removed).toBe(false)
    expect(h.host.openWindows(ID)).toEqual(['main'])
  })

  it('C-9: a change of grant to a plugin that is not running does not start it for a window it kept, and Reload still does', async () => {
    let on = true
    const folder = (inst: Partial<Installed>) => [uiRow(ID, { source: { kind: 'dir', path: '/home/me/hello' }, ...inst })]
    const h = await kit().begin({ list: folder({ optional_granted: ['view'] }), devMode: async () => on })
    await kit().openReady('main', { n: 5 })
    on = false
    await h.host.sync()
    on = true
    await h.host.sync()
    await kit().settleLong()
    expect(h.host.states()[ID]).toBe('enabled')
    h.list = folder({ optional_granted: [] })
    await h.host.sync()
    await kit().settleLong()
    expect(h.host.states()[ID]).toBe('enabled')
    expect(h.realms).toHaveLength(1)
    expect(h.surfaces).toHaveLength(1)
    expect(h.host.openWindows(ID)).toEqual(['main'])
    await kit().restart()
    const fresh = await kit().surfaceFor('main')
    expect(kit().posted(fresh, 'surface_start')[0].params).toBe('{"n":5}')
    expect(h.realms).toHaveLength(2)
  })

  it('a new host (the app starting) opens no window', async () => {
    const h = await kit().begin()
    await kit().openReady()
    h.host.dispose()
    const next = await kit().begin()
    await kit().settleLong()
    expect(next.surfaces).toHaveLength(0)
    expect(next.host.openWindows(ID)).toEqual([])
  })
})

describe('the plugin host, Reload (D7, M8)', () => {
  const kit = useUiKit()

  async function crashed(h: Harness): Promise<void> {
    h.realms[0].send({ t: 'error', message: 'boom' })
    await kit().settle()
    expect(h.host.states()[ID]).toBe('crashed')
  }

  it("restartPlugin starts a stopped plugin with activation 'surface' and gives its window a new frame with its params", async () => {
    const h = await kit().begin()
    const old = await kit().openReady('main', { n: 3 })
    await crashed(h)
    await kit().restart()
    const fresh = await kit().surfaceFor('main')
    await kit().settleLong()
    expect(old.removed).toBe(true)
    expect(h.realms).toHaveLength(2)
    expect(h.realms[1].toRealm[0]).toMatchObject({ t: 'hello', activation: 'surface' })
    expect(kit().posted(fresh, 'surface_start')[0].params).toBe('{"n":3}')
    expect(h.surfaces).toHaveLength(2)
  })

  it('a second Reload while one is under way is ignored', async () => {
    let hold: Promise<void> = Promise.resolve()
    let release: () => void = () => {}
    const h = await kit().begin({ beforeOpen: () => hold })
    await kit().openReady()
    await crashed(h)
    hold = new Promise<void>((r) => (release = r))
    const first = kit().restart()
    await kit().settle()
    const second = kit().restart()
    await kit().settle()
    release()
    await Promise.all([first, second])
    await kit().settleLong()
    expect(h.realms).toHaveLength(2)
    expect(h.surfaces).toHaveLength(2)
  })

  it('does nothing for a blocked plugin or an unknown id', async () => {
    const h = await kit().begin()
    await kit().openReady()
    h.list = [uiRow(ID, { needs_consent: true } as never)]
    await h.host.sync()
    await kit().restart()
    await kit().restart('com.example.nobody')
    await kit().settleLong()
    expect(h.realms).toHaveLength(1)
    expect(h.surfaces).toHaveLength(1)
    expect(h.host.states()[ID]).toBe('blocked')
  })

  it('P2-4: the toast for a stopped plugin with a window offers the same Reload', async () => {
    const h = await kit().begin()
    await kit().openReady()
    await crashed(h)
    const toast = h.toastCalls.at(-1)!
    expect(toast.message).toContain('stopped working')
    expect(toast.options?.action?.label).toBe('Reload')
    toast.options!.action!.run()
    await vi.waitFor(() => expect(h.surfaces).toHaveLength(2))
    expect(h.realms).toHaveLength(2)
    expect(h.host.states()[ID]).toBe('activated')
  })
})

describe('the plugin host, what the window layer is told (P1-4, M8)', () => {
  const kit = useUiKit()

  const row = (over: Partial<PluginWindowRow> = {}): PluginWindowRow => ({ plugin: ID, window: 'main', pluginName: 'Hello Plugin', title: 'Main window', state: 'running', blocked: null, ...over })

  it('lists a window as starting before its frame is asked for, so the layer can hold it, then running once the page is ready', async () => {
    const seen: PluginWindowRow[][] = []
    await kit().begin({
      beforeSurface: async () => {
        seen.push(kit().rows())
      },
    })
    await kit().openReady()
    expect(seen).toEqual([[row({ state: 'starting' })]])
    expect(kit().rows()).toEqual([row()])
  })

  it('M8: lists the window while the plugin itself is still starting', async () => {
    const h = await kit().begin({ beforeOpen: () => new Promise<void>(() => {}) })
    void Promise.resolve(h.host.openWindow(ID, 'main')).catch(() => {})
    await kit().settle()
    expect(kit().rows()).toEqual([row({ state: 'starting' })])
  })

  it('lists windows in the order they opened, and drops one that closes', async () => {
    const h = await kit().begin()
    await kit().openReady('tools')
    await kit().openReady('main')
    expect(kit().rows().map((r) => r.window)).toEqual(['tools', 'main'])
    h.host.closeWindow(ID, 'tools', 'user')
    expect(kit().rows()).toEqual([row()])
    h.host.closeWindow(ID, 'main', 'user')
    expect(kit().rows()).toEqual([])
  })

  it('keeps a title the plugin set, for the frames that come after too', async () => {
    const h = await kit().begin()
    const hew = await kit().running()
    await kit().openReady()
    expect(await tried(hew.api.ui.window.set({ window: 'main', title: 'Parts‮\n list' }))).toEqual({ ok: {} })
    expect(kit().rows()).toEqual([row({ title: 'Parts list' })])
    await h.host.reload(ID)
    await vi.waitFor(() => expect(h.surfaces).toHaveLength(2))
    await kit().settle()
    expect(kit().row('main')?.title).toBe('Parts list')
  })

  it('shows a stopped plugin as stopped, with the window still closable', async () => {
    const h = await kit().begin()
    await kit().openReady()
    h.realms[0].send({ t: 'error', message: 'boom' })
    await kit().settle()
    expect(kit().rows()).toEqual([row({ state: 'stopped' })])
    h.host.closeWindow(ID, 'main', 'user')
    expect(kit().rows()).toEqual([])
  })

  it('R50: the third focus a window takes from the person’s typing in one run stops the plugin, removes its frames and says why', async () => {
    const h = await kit().begin()
    const main = await kit().openReady('main')
    const tools = await kit().openReady('tools')
    main.focused = false
    tools.focused = false
    main.focusIn('typing')
    tools.focusIn('typing')
    await kit().settle()
    // Two, across the plugin's windows: it runs on.
    expect(h.host.states()[ID]).toBe('activated')
    expect(h.logs.filter((l) => l.includes('took the keyboard focus while Hew held it'))).toHaveLength(2)
    main.focused = false
    main.focusIn('typing')
    await kit().settle()
    expect(h.host.states()[ID]).toBe('crashed')
    expect(h.logs.filter((l) => l.includes(`stopped (violation): ${FOCUS_THEFT_REASON}`))).toHaveLength(1)
    expect(FOCUS_THEFT_REASON).toBe('took the keyboard while you were typing')
    expect(FOCUS_THEFTS_TO_STOP).toBe(3)
    // The frames leave the document; the windows stay, stopped, with why.
    expect(main.removed).toBe(true)
    expect(tools.removed).toBe(true)
    // Each is told to give the focus back to the field it was taken from.
    expect(main.channel.remove).toHaveBeenCalledWith(true)
    expect(tools.channel.remove).toHaveBeenCalledWith(true)
    expect(kit().rows().map((r) => [r.window, r.state, r.notice])).toEqual([
      ['main', 'stopped', FOCUS_THEFT_REASON],
      ['tools', 'stopped', FOCUS_THEFT_REASON],
    ])
    // Reload gives the windows new frames, and a new count.
    await kit().restart()
    await vi.waitFor(() => expect(h.surfaces).toHaveLength(4))
    await kit().settle()
    expect(h.host.states()[ID]).toBe('activated')
    expect(kit().rows().every((r) => r.notice === undefined)).toBe(true)
    const again = h.surfaces[2]
    again.focused = false
    again.focusIn('typing')
    again.focused = false
    again.focusIn('typing')
    await kit().settle()
    expect(h.host.states()[ID]).toBe('activated')
  })

  it('F11: a window closed, its plugin turned off or reloaded removes its frame without sending the focus anywhere', async () => {
    const h = await kit().begin()
    const main = await kit().openReady('main')
    const tools = await kit().openReady('tools')
    h.host.closeWindow(ID, 'main', 'user')
    await kit().settle()
    expect(main.removed).toBe(true)
    expect(main.channel.remove).toHaveBeenCalled()
    for (const call of vi.mocked(main.channel.remove).mock.calls) expect(call[0]).not.toBe(true)
    // A plugin stopped for another reason keeps its frame; Reload takes it.
    h.realms[0].send({ t: 'error', message: 'boom' })
    await kit().settle()
    expect(tools.removed).toBe(false)
    await kit().restart()
    await vi.waitFor(() => expect(tools.removed).toBe(true))
    for (const call of vi.mocked(tools.channel.remove).mock.calls) expect(call[0]).not.toBe(true)
  })

  it('R50: focus taken past the gate while nothing of Hew’s held the keyboard is not counted', async () => {
    const h = await kit().begin()
    const main = await kit().openReady('main')
    for (let i = 0; i < 5; i++) {
      main.focused = false
      main.focusIn('inert')
    }
    await kit().settle()
    expect(h.host.states()[ID]).toBe('activated')
    expect(main.removed).toBe(false)
  })

  it('shows a plugin stopped for any other reason with no notice of why', async () => {
    const h = await kit().begin()
    await kit().openReady()
    h.realms[0].send({ t: 'error', message: 'boom' })
    await kit().settle()
    expect(kit().rows()[0]).not.toHaveProperty('notice')
  })

  it('shows a blocked plugin as blocked, with the reason', async () => {
    const h = await kit().begin()
    await kit().openReady()
    h.list = [uiRow(ID, { needs_consent: true } as never)]
    await h.host.sync()
    await kit().settle()
    expect(kit().rows()).toEqual([row({ state: 'blocked', blocked: 'needs_review' })])
  })

  for (const [name, end] of [
    ['disabling', (h: Harness) => {
      h.list = [uiRow(ID, { enabled: false })]
      return h.host.sync()
    }],
    ['the host going', (h: Harness) => h.host.dispose()],
  ] as const) {
    it(`is left with no window after ${name}`, async () => {
      const h = await kit().begin()
      await kit().openReady()
      await end(h)
      await kit().settle()
      expect(kit().rows()).toEqual([])
    })
  }

  it("raises a window on the person's pointer in it, not on a key", async () => {
    await kit().begin()
    const surface = await kit().openReady()
    kit().layer.focus.mockClear()
    surface.send({ t: 'user_activation', kind: 'key' })
    await kit().settle()
    expect(kit().layer.focus).not.toHaveBeenCalled()
    surface.send({ t: 'user_activation', kind: 'pointer' })
    await kit().settle()
    expect(kit().layer.focus.mock.calls).toEqual([[ID, 'main']])
  })
})

describe('the plugin host, units and theme (M12)', () => {
  const kit = useUiKit()

  /** The app's units and theme, changeable, with the notices the host asks
   *  to hear. */
  function appearance() {
    const unitsHeard = new Set<() => void>()
    const themeHeard = new Set<() => void>()
    const state = { format: 'mm' as 'mm' | 'arch', precision: 1 as number | 'exact', locale: 'de', theme: 'dark' as 'dark' | 'light', surface: '#111111' }
    const listen = (set: Set<() => void>) => (fn: () => void) => {
      set.add(fn)
      return () => void set.delete(fn)
    }
    return {
      state,
      unitsHeard,
      themeHeard,
      env: {
        units: () => ({ format: state.format, precision: state.precision, locale: state.locale }),
        theme: () => state.theme,
        themeTokens: () => ({ '--hew-surface': state.surface }),
        onUnitsChange: listen(unitsHeard),
        onThemeChange: listen(themeHeard),
      },
      changeUnits(format: 'mm' | 'arch' = 'arch') {
        state.format = format
        for (const fn of [...unitsHeard]) fn()
      },
      changeTheme(theme: 'dark' | 'light' = 'light', surface = '#eeeeee') {
        state.theme = theme
        state.surface = surface
        for (const fn of [...themeHeard]) fn()
      },
    }
  }

  const UNITS = { t: 'units', format: 'mm', precision: 1, locale: 'de' }
  const THEME = { t: 'theme', theme: 'dark', tokens: { '--hew-surface': '#111111' } }
  const NEW_UNITS = { ...UNITS, format: 'arch' }
  const NEW_THEME = { t: 'theme', theme: 'light', tokens: { '--hew-surface': '#eeeeee' } }

  for (const platform of ['web', 'shop'] as const) {
    it(`C2, C6: a realm is told hello, units and theme in that order before anything else (${platform})`, async () => {
      const app = appearance()
      const h = await kit().begin({ platform }, app.env)
      await kit().running()
      expect(h.realms[0].toRealm.slice(0, 4).map((m) => m.t)).toEqual(['hello', 'locale', 'units', 'theme'])
      expect(h.realms[0].toRealm.slice(2, 4)).toEqual([UNITS, THEME])
      expect(kit().toRealm('units')).toHaveLength(1)
      expect(kit().toRealm('theme')).toHaveLength(1)
    })
  }

  it('C2: they are posted in the same step as hello, before the realm has answered', async () => {
    const app = appearance()
    const h = await kit().begin({ timings: { startMs: 60_000 } }, app.env)
    const open = h.env.openRealm
    h.env.openRealm = async (code, onNavigate) => {
      const channel = await open(code, onNavigate)
      h.realms[0].silent = true
      return channel
    }
    void call(h, `${ID}.greet`)
    await vi.waitFor(() => expect(h.realms[0]?.toRealm.length).toBeGreaterThan(0))
    expect(h.realms[0].toRealm.map((m) => m.t)).toEqual(['hello', 'locale', 'units', 'theme'])
    // A change before the realm has answered reaches it too.
    app.changeUnits()
    expect(kit().toRealm('units')).toEqual([UNITS, NEW_UNITS])
  })

  it('C2: an event held while the plugin starts comes after them', async () => {
    const app = appearance()
    const h = await kit().begin({ list: listed({}, onEvent()), sched: { now: () => Date.now(), later: (fn) => queueMicrotask(fn) } }, app.env)
    await vi.waitFor(() => expect(h.host.listening()).toEqual([ID]))
    emitAndPump(h, 'document_changed', 1)
    await vi.waitFor(() => expect(h.realms[0] === undefined ? [] : eventsSent(h, 0)).toEqual(['document_changed:1']))
    expect(h.realms[0].toRealm.slice(0, 4).map((m) => m.t)).toEqual(['hello', 'locale', 'units', 'theme'])
  })

  it('C4: a change of units goes to every realm and window, each time, changed or not', async () => {
    const app = appearance()
    const h = await kit().begin({ list: [uiRow(), uiRow(OTHER_ID)] }, app.env)
    const surface = await kit().openReady()
    await kit().running(OTHER_ID)
    app.changeUnits()
    app.changeUnits()
    await kit().settle()
    for (const realm of [0, 1]) expect(kit().toRealm('units', realm)).toEqual([UNITS, NEW_UNITS, NEW_UNITS])
    expect(kit().posted(surface, 'units')).toEqual([UNITS, NEW_UNITS, NEW_UNITS])
    expect(kit().toRealm('theme')).toHaveLength(1)
    expect(h.realms).toHaveLength(2)
  })

  it('C4: a change of theme goes the same way, with the tokens', async () => {
    const app = appearance()
    await kit().begin({}, app.env)
    const surface = await kit().openReady()
    app.changeTheme()
    await kit().settle()
    expect(kit().toRealm('theme')).toEqual([THEME, NEW_THEME])
    expect(kit().posted(surface, 'theme')).toEqual([THEME, NEW_THEME])
    expect(kit().toRealm('units')).toHaveLength(1)
  })

  it('reaches a window that has been sent its page but is not ready', async () => {
    const app = appearance()
    const h = await kit().begin({}, app.env)
    void Promise.resolve(h.host.openWindow(ID, 'main')).catch(() => {})
    const surface = await kit().surfaceFor('main')
    app.changeTheme()
    expect(kit().posted(surface, 'theme')).toEqual([THEME, NEW_THEME])
  })

  it('starts nothing for a change, and tells nothing to a closed window or a stopped plugin', async () => {
    const app = appearance()
    const h = await kit().begin({}, app.env)
    app.changeUnits('mm')
    await kit().settle()
    expect(h.realms).toHaveLength(0)
    const closed = await kit().openReady('main')
    const left = await kit().openReady('tools')
    h.host.closeWindow(ID, 'main', 'user')
    const closedCount = closed.posted.length
    app.changeUnits()
    expect(closed.posted).toHaveLength(closedCount)
    expect(kit().posted(left, 'units').at(-1)).toEqual(NEW_UNITS)
    h.realms[0].send({ t: 'error', message: 'boom' })
    await kit().settle()
    const realmCount = h.realms[0].toRealm.length
    const leftCount = left.posted.length
    app.changeUnits('mm')
    app.changeTheme()
    await kit().settleLong()
    expect(h.realms[0].toRealm).toHaveLength(realmCount)
    expect(left.posted).toHaveLength(leftCount)
    expect(h.realms).toHaveLength(1)
  })

  it('stops listening when the host goes', async () => {
    const app = appearance()
    const h = await kit().begin({}, app.env)
    expect(app.unitsHeard.size).toBeGreaterThan(0)
    expect(app.themeHeard.size).toBeGreaterThan(0)
    h.host.dispose()
    expect(app.unitsHeard.size).toBe(0)
    expect(app.themeHeard.size).toBe(0)
  })
})

// ------------------------------------------------------------------ bytes

const MiB = 1 << 20

/** A request that carries bytes beside it. */
const bytesFrame = (id: number, method = 'hew.files.write', params: unknown = { token: 'forged' }): string =>
  JSON.stringify({ jsonrpc: '2.0', id: `bytes-${id}`, method, params })

describe('the plugin host, the byte channel (CB-SURFACE-CONTRACT.md 8, C33 to C37)', () => {
  let h: Harness
  beforeEach((ctx) => {
    requiresPreview(ctx, 'plugins')
    setBusy(null)
  })
  afterEach(() => {
    h?.host.dispose()
    setBusy(null)
    vi.useRealTimers()
  })

  let clock = 0
  const sched: HostScheduler = { now: () => clock, later: (fn) => queueMicrotask(fn) }

  const settle = async (): Promise<void> => {
    await new Promise((r) => setTimeout(r, 5))
    await flush(40)
  }

  /** A running plugin that holds `permissions`. No file or clipboard
   *  effects are given to the host: what the kernel answers goes back. */
  async function begin(permissions: string[] = ['model.read', 'files', 'clipboard'], opts: HarnessOpts = {}): Promise<void> {
    clock = 1_000_000
    h = harness({
      list: [{ kind: 'installed', installed: installed({ grant: permissions, optional_granted: [] }), manifest: manifest({ permissions }), previous_version: null }],
      sched,
      ...opts,
    })
    await h.host.sync()
    await call(h, `${ID}.greet`)
  }

  const send = (frame: string, bytes: ArrayBuffer, more: Record<string, unknown> = {}, ports: MessagePort[] = [], realm = 0): void =>
    h.realms[realm].send({ t: 'bus_bytes', frame, bytes, ...more }, ports)

  interface BusReply {
    id: unknown
    result?: unknown
    error?: { code: number; data?: { refusal?: string } }
  }
  /** What the host posted back for request `id`. */
  const replies = (id: number, realm = 0): BusReply[] =>
    (sent(h, realm, 'bus') as unknown as { frame: string }[]).map((m) => JSON.parse(m.frame) as BusReply).filter((r) => r.id === `bytes-${id}`)
  const refusal = (id: number, realm = 0): string | undefined => replies(id, realm)[0]?.error?.data?.refusal

  /** The frames of `id` the kernel was given. */
  const dispatched = (id: number): string[] =>
    [...h.scene.api_dispatch.mock.calls, ...h.scene.api_dispatch_in_forward.mock.calls.map(([c, , f]) => [c, f] as [number, string])]
      .map(([, f]) => f as string)
      .filter((f) => (JSON.parse(f) as { id?: unknown }).id === `bytes-${id}`)

  const stoppedFor = (detail: RegExp): void => {
    expect(h.host.states()[ID]).toBe('crashed')
    expect(h.logs.filter((l) => l.includes('stopped (violation)')).join('\n')).toMatch(detail)
  }

  /** Holds the document, as another plugin's compound does: a call outside
   *  a forward waits in the host until it is let go. */
  function holdDocument(): () => Promise<void> {
    const token = h.scene.compound_begin(0, 999n)
    setBusy({ plugin: 'someone.else', pluginName: null, label: null, startedAt: 0, cancel: () => {} })
    return async () => {
      h.scene.compound_end(token as bigint)
      setBusy(null)
      await settle()
    }
  }

  it('sends the frame to the kernel first, on the plugin\'s own connection, and passes its answer back', async () => {
    await begin()
    const [conn] = pluginConns(h)
    send(bytesFrame(1), new ArrayBuffer(16))
    await settle()
    expect(dispatched(1)).toEqual([bytesFrame(1)])
    expect(h.scene.api_dispatch.mock.calls.find(([, f]) => f === bytesFrame(1))?.[0]).toBe(conn)
    // No effect is given here, so the kernel's answer is the plugin's.
    expect(replies(1)).toHaveLength(1)
    expect(refusal(1)).toBe('host_capability_missing')
    expect(h.host.states()[ID]).toBe('activated')
  })

  it('C37: a plugin without the permission gets the kernel\'s not_permitted', async () => {
    await begin(['model.read', 'view'])
    send(bytesFrame(1), new ArrayBuffer(16))
    send(bytesFrame(2, 'hew.clipboard.write_text', {}), new ArrayBuffer(16))
    await settle()
    for (const id of [1, 2]) expect(replies(id)[0].error).toMatchObject({ code: -32001 })
    expect(h.host.states()[ID]).toBe('activated')
  })

  it('runs it inside the forward it names, and refuses one whose forward has ended', async () => {
    const r = recorder()
    await begin(undefined, { main: r.main })
    r.held.add('tag')
    const before = forwardsSent(h).length
    const outer = call(h, `${ID}.tag`)
    await vi.waitFor(() => expect(forwardsSent(h).length).toBe(before + 1))
    const forward = forwardsSent(h)[before].id
    send(bytesFrame(1), new ArrayBuffer(4), { forward })
    await settle()
    expect(h.scene.api_dispatch_in_forward.mock.calls.map(([, , f]) => f)).toContain(bytesFrame(1))
    expect(refusal(1)).toBe('host_capability_missing')
    await vi.waitFor(() => expect(r.of('tag')).toHaveLength(1))
    r.of('tag')[0].release()
    await outer
    await settle()
    send(bytesFrame(2), new ArrayBuffer(4), { forward })
    await settle()
    expect(refusal(2)).toBe('forward_ended')
    expect(dispatched(2)).toEqual([])
    expect(h.host.states()[ID]).toBe('activated')
  })

  it('stops a plugin that names a forward it was not given', async () => {
    await begin()
    send(bytesFrame(1), new ArrayBuffer(4), { forward: 987_654 })
    await settle()
    stoppedFor(/forward it was not given/)
    expect(dispatched(1)).toEqual([])
  })

  const violations: [string, () => void, RegExp][] = [
    ['C36: another method', () => send(bytesFrame(1, 'hew.doc.save', {}), new ArrayBuffer(4)), /bus_bytes|bytes/],
    ['a files command that carries no bytes', () => send(bytesFrame(1, 'hew.files.open', { formats: ['csv'] }), new ArrayBuffer(4)), /bus_bytes|bytes/],
    ['a transaction around a write', () => send(bytesFrame(1, 'hew.doc.transact', { commands: [{ method: 'hew.files.write', params: { token: 'a' } }] }), new ArrayBuffer(4)), /bus_bytes|bytes/],
    ['a notification', () => send(JSON.stringify({ jsonrpc: '2.0', method: 'hew.files.write', params: { token: 'a' } }), new ArrayBuffer(4)), /bus_bytes|bytes/],
    ['a frame that is not JSON', () => send('hew.files.write', new ArrayBuffer(4)), /bus_bytes|bytes/],
    ['C36: a view', () => send(bytesFrame(1), new Uint8Array(4) as unknown as ArrayBuffer), /bytes is not an ArrayBuffer/],
    ['C36: a second buffer', () => send(bytesFrame(1), new ArrayBuffer(4), { more: new ArrayBuffer(4) }), /unknown field|too many fields/],
    ['a port beside it', () => send(bytesFrame(1), new ArrayBuffer(4), {}, [new MessageChannel().port1]), /sent a port/],
  ]
  for (const [name, act, detail] of violations) {
    it(`stops the plugin for ${name}, and the kernel never sees it`, async () => {
      await begin()
      const calls = h.scene.api_dispatch.mock.calls.length
      act()
      await settle()
      stoppedFor(detail)
      expect(h.scene.api_dispatch.mock.calls.slice(calls).filter(([, f]) => /hew\.(files|clipboard|doc)/.test(f as string))).toEqual([])
    })
  }

  it('C33: a write of 64 MiB reaches the kernel, and one byte more is files_too_large', async () => {
    await begin()
    send(bytesFrame(1), new ArrayBuffer(64 * MiB))
    await settle()
    expect(refusal(1)).toBe('host_capability_missing')
    clock += 1_001
    send(bytesFrame(2), new ArrayBuffer(64 * MiB + 1))
    await settle()
    expect(refusal(2)).toBe('files_too_large')
    expect(dispatched(2)).toEqual([])
    expect(h.host.states()[ID]).toBe('activated')
  })

  it('C33: clipboard text of 1 MiB reaches the kernel, and one byte more is clipboard_too_large', async () => {
    await begin()
    send(bytesFrame(1, 'hew.clipboard.write_text', {}), new ArrayBuffer(MiB))
    await settle()
    expect(refusal(1)).toBe('host_capability_missing')
    send(bytesFrame(2, 'hew.clipboard.write_text', {}), new ArrayBuffer(MiB + 1))
    await settle()
    expect(refusal(2)).toBe('clipboard_too_large')
    expect(dispatched(2)).toEqual([])
  })

  it('C34: past 256 MiB outstanding a call is files_quota_exceeded, whichever command; answered ones free their room', async () => {
    await begin()
    const letGo = holdDocument()
    // Four writes of 64 MiB are exactly the quota, spaced past the byte meter.
    for (let id = 1; id <= 4; id++) {
      send(bytesFrame(id), new ArrayBuffer(64 * MiB))
      clock += 1_001
    }
    await settle()
    for (let id = 1; id <= 4; id++) expect(replies(id), `write ${id} is waiting`).toEqual([])
    send(bytesFrame(5), new ArrayBuffer(1))
    send(bytesFrame(6, 'hew.clipboard.write_text', {}), new ArrayBuffer(1))
    await settle()
    expect(refusal(5)).toBe('files_quota_exceeded')
    expect(refusal(6)).toBe('files_quota_exceeded')
    expect(dispatched(5)).toEqual([])
    expect(dispatched(6)).toEqual([])
    await letGo()
    for (let id = 1; id <= 4; id++) expect(refusal(id)).toBe('host_capability_missing')
    clock += 1_001
    send(bytesFrame(7), new ArrayBuffer(64 * MiB))
    await settle()
    expect(refusal(7)).toBe('host_capability_missing')
    expect(h.host.states()[ID]).toBe('activated')
  })

  it('holds no room for what has been answered, over many calls', async () => {
    await begin()
    for (let id = 1; id <= 12; id++) {
      send(bytesFrame(id), new ArrayBuffer(60 * MiB))
      await settle()
      expect(refusal(id), `write ${id}`).toBe('host_capability_missing')
      clock += 1_001
    }
  })

  it('M14: a restarted plugin starts with nothing outstanding', async () => {
    await begin()
    const letGo = holdDocument()
    for (let id = 1; id <= 4; id++) {
      send(bytesFrame(id), new ArrayBuffer(64 * MiB))
      clock += 1_001
    }
    await settle()
    await h.host.reload(ID)
    await letGo()
    await call(h, `${ID}.greet`)
    const realm = h.realms.length - 1
    expect(realm).toBe(1)
    const again = holdDocument()
    for (let id = 11; id <= 14; id++) {
      send(bytesFrame(id), new ArrayBuffer(64 * MiB), {}, [], realm)
      clock += 1_001
    }
    await settle()
    await again()
    for (let id = 11; id <= 14; id++) expect(refusal(id, realm), `write ${id}`).toBe('host_capability_missing')
  })

  it('C33, C35: more than 256 MiB of buffers in a second stops the plugin', async () => {
    await begin()
    for (let id = 1; id <= 4; id++) send(bytesFrame(id), new ArrayBuffer(64 * MiB))
    expect(h.host.states()[ID]).toBe('activated')
    send(bytesFrame(5), new ArrayBuffer(1))
    stoppedFor(/bytes in one second/)
  })

  it('counts a buffer as bytes and not as text, and its frame as text', async () => {
    await begin()
    // Past the 16 MiB a second a realm's text may be, in buffers.
    send(bytesFrame(1), new ArrayBuffer(40 * MiB))
    await settle()
    expect(h.host.states()[ID]).toBe('activated')
    clock += 1_001
    // 257 frames of 64 KiB are past it in frames, with a byte each.
    const pad = 'a'.repeat(65_536 - bytesFrame(1000, 'hew.files.write', { token: '' }).length)
    for (let i = 0; i < 257; i++) send(bytesFrame(1000 + i, 'hew.files.write', { token: pad }), new ArrayBuffer(1))
    stoppedFor(/text in one second/)
  })

  it('drops it during an idle drain, where it counts for nothing', async () => {
    await begin(undefined, { timings: { idleMs: 1_000, pingMs: 10, drainMs: 60_000 } })
    // The realm answers pings but never says it has unloaded.
    const port = h.realms[0].channel.port
    const post = port.postMessage.bind(port)
    port.postMessage = (m: unknown, t?: Transferable[]) => {
      if ((m as Wire).t === 'unload') h.realms[0].toRealm.push(m as HostToRealm)
      else post(m, t)
    }
    clock += 5_000
    await vi.waitFor(() => expect(sent(h, 0, 'unload')).toHaveLength(1))
    for (let id = 1; id <= 8; id++) send(bytesFrame(id), new ArrayBuffer(64 * MiB))
    await settle()
    expect(h.logs.filter((l) => l.includes('violation'))).toEqual([])
    for (let id = 1; id <= 8; id++) {
      expect(dispatched(id)).toEqual([])
      expect(replies(id)).toEqual([])
    }
  })
})

// ----------------------------------------------------- files and clipboard

/** The SDK's hand-written wrappers (CB-SURFACE-CONTRACT.md 8.3). */
interface FilesHew {
  files: {
    saveTarget(opts: { suggested_name: string; formats: string[] }): Promise<{ cancelled: boolean; token?: string; format_id?: string }>
    write(token: string, data: ArrayBuffer | ArrayBufferView | string): Promise<{ saved: true }>
    open(opts: { formats: string[]; multiple?: boolean }): Promise<{ cancelled: boolean; files?: { name: string; format_id: string; bytes: ArrayBuffer }[] }>
    /** The PDF hand-off (M5 D50): `hew.files.view_pdf { name }` with the bytes beside it. */
    viewPdf(opts: { bytes: ArrayBuffer | ArrayBufferView; name: string }): Promise<{ cancelled?: true }>
  }
  clipboard: { readText(): Promise<string>; writeText(text: string): Promise<void> }
}

/** The host's effects (`HostEnv.files` and `HostEnv.clipboard`), faked.
 *  The path is what must never reach a plugin. */
const SECRET = '/home/someone/private/parts.csv'

function fakeEffects() {
  type SaveRequest = { plugin: string; suggestedName: string; formats: { id: string; label: string; extension: string }[] }
  type OpenRequest = { plugin: string; formats: { id: string; label: string; extensions: string[] }[]; multiple: boolean }
  type Chosen = { cancelled: true } | { cancelled: false; name: string; formatId: string; target: unknown }
  type Opened = { cancelled: true } | { cancelled: false; files: { name: string; bytes: ArrayBuffer }[] }
  type ViewPdfRequest = { plugin: string; name: string; bytes: ArrayBuffer }
  const files = {
    saveTarget: vi.fn(async (req: SaveRequest, _signal: AbortSignal): Promise<Chosen> => ({
      cancelled: false,
      name: 'parts.csv',
      formatId: req.formats[0].id,
      target: { path: SECRET },
    })),
    write: vi.fn(async (_target: unknown, _bytes: ArrayBuffer): Promise<void> => {}),
    open: vi.fn(async (_req: OpenRequest, _signal: AbortSignal): Promise<Opened> => ({ cancelled: true })),
    // `PluginFiles.viewPdf(request, signal)` (M5 D50): the request is
    // { plugin, name (cleaned, ends .pdf), bytes }.
    viewPdf: vi.fn(async (_req: ViewPdfRequest, _signal: AbortSignal): Promise<{ cancelled: boolean; unopened?: string }> => ({ cancelled: false })),
  }
  const clipboard = {
    readText: vi.fn(async (_plugin: string): Promise<string> => 'held'),
    writeText: vi.fn(async (_plugin: string, _text: string): Promise<void> => {}),
  }
  return { files, clipboard }
}

const EXPORTS = [
  { id: 'csv', label: 'CSV', extension: 'csv' },
  { id: 'tabbed', label: { en: 'Tabbed', de: 'Tabulator' }, extension: 'csv' },
  { id: 'json', label: 'JSON', extension: 'json' },
]
const IMPORTS = [
  { id: 'sheet', label: 'Sheet', extensions: ['csv', 'txt'] },
  { id: 'data', label: 'Data', extensions: ['json', 'csv'] },
]

const bytesOf = (text: string): ArrayBuffer => ownBuffer(new TextEncoder().encode(text).buffer as ArrayBuffer)
const textOf = (bytes: ArrayBuffer): string => new TextDecoder().decode(bytes)

/** What a call came to: `ok`, the refusal's name, or the error's code. */
const outcome = (call: Promise<unknown>): Promise<string> =>
  call.then(
    () => 'ok',
    (e: unknown) => {
      if (e instanceof HewRefusal) return e.name
      const x = e as { data?: { refusal?: string }; code?: number; message?: string }
      return x.data?.refusal ?? (x.code === undefined ? `${x.message}` : `code ${x.code}`)
    },
  )

describe('the plugin host, files and the clipboard (P3-3 to P3-7)', () => {
  let h: Harness
  beforeEach((ctx) => {
    requiresPreview(ctx, 'plugins')
    setBusy(null)
  })
  afterEach(() => {
    h?.host.dispose()
    setBusy(null)
    vi.useRealTimers()
  })

  let clock = 0
  const sched: HostScheduler = { now: () => clock, later: (fn) => queueMicrotask(fn) }

  const settle = async (): Promise<void> => {
    if (vi.isFakeTimers()) await vi.advanceTimersByTimeAsync(1)
    else await new Promise((r) => setTimeout(r, 5))
    await flush(40)
  }

  function row(id = ID, permissions: string[] = ['model.read', 'files', 'clipboard'], man: Record<string, unknown> = {}, formats: { exportFormats?: unknown[]; importFormats?: unknown[] } = {}): Listed {
    const base = actionManifest(id)
    return {
      kind: 'installed',
      installed: installed({ id, grant: permissions, optional_granted: [] }),
      manifest: actionManifest(id, {
        name: 'Cut\u202eList',
        permissions,
        contributes: { ...base.contributes, exportFormats: EXPORTS, importFormats: IMPORTS, ...formats },
        ...man,
      }),
      previous_version: null,
    }
  }

  async function begin(opts: { permissions?: string[]; formats?: { exportFormats?: unknown[]; importFormats?: unknown[] }; harness?: Partial<HarnessOpts>; without?: boolean } = {}) {
    clock = 1_000_000
    const r = recorder()
    const fx = fakeEffects()
    h = harness({
      list: [row(ID, opts.permissions, {}, opts.formats)],
      main: r.main,
      sched,
      ...(opts.without === true ? {} : { effects: fx as unknown as Record<string, unknown> }),
      ...opts.harness,
    })
    await h.host.sync()
    await call(h, `${ID}.greet`)
    const api = (): FilesHew => r.hew() as unknown as FilesHew
    /** The person acts in the plugin's own UI. */
    const act = (id = ID): void => h.host.noteUserActivation(id)
    const target = async (formats = ['csv'], suggested_name = 'parts.csv'): Promise<string> => {
      act()
      const got = await api().files.saveTarget({ suggested_name, formats })
      if (got.token === undefined) throw new Error('no token')
      return got.token
    }
    return { r, fx, api, act, target }
  }

  const toPlugin = (realm = 0): string =>
    JSON.stringify(h.realms[realm].toRealm, (_k, v: unknown) => (v instanceof ArrayBuffer ? '[bytes]' : v))

  describe('choosing where to save and writing there', () => {
    it("asks with the plugin's id and no title, the cleaned name, and the manifest's formats in the order named", async () => {
      const t = await begin({ harness: {} })
      await t.target(['tabbed', 'json'], '../../private/CON.csv')
      expect(t.fx.files.saveTarget).toHaveBeenCalledTimes(1)
      const [req, signal] = t.fx.files.saveTarget.mock.calls[0]
      expect(req.plugin).toBe(ID)
      // The shell words the panel's title (D38): the page sends none.
      expect(req).not.toHaveProperty('title')
      // Cleaned (`fileRules.ts` has the rules): no folder, no device name.
      expect(req.suggestedName).not.toMatch(/\/|\.\.|^con(\.|$)/i)
      expect(req.suggestedName).toMatch(/\.csv$/)
      expect(req.formats).toEqual([
        { id: 'tabbed', label: 'Tabbed', extension: 'csv' },
        { id: 'json', label: 'JSON', extension: 'json' },
      ])
      expect(signal).toBeInstanceOf(AbortSignal)
    })

    it("labels formats in Hew's language", async () => {
      const t = await begin({ harness: {} })
      h.env.locale = () => 'de'
      await t.target(['tabbed'])
      expect(t.fx.files.saveTarget.mock.calls[0][0].formats[0].label).toBe('Tabulator')
    })

    it('gives the plugin a token and the format, writes the bytes to the target, and never shows it a path', async () => {
      const t = await begin()
      t.act()
      const got = await t.api().files.saveTarget({ suggested_name: 'parts.csv', formats: ['csv'] })
      expect(Object.keys(got).sort()).toEqual(['cancelled', 'format_id', 'token'])
      expect(got).toMatchObject({ cancelled: false, format_id: 'csv' })
      expect(got.token!.length).toBeGreaterThanOrEqual(16)
      expect(await t.api().files.write(got.token!, 'a,b')).toEqual({ saved: true })
      expect(t.fx.files.write).toHaveBeenCalledTimes(1)
      const [target, bytes] = t.fx.files.write.mock.calls[0]
      expect(target).toEqual({ path: SECRET })
      expect(textOf(bytes)).toBe('a,b')
      expect(toPlugin()).not.toContain('/home/')
      expect(toPlugin()).not.toContain('private')
    })

    it('answers cancelled when the person cancels', async () => {
      const t = await begin()
      t.fx.files.saveTarget.mockResolvedValueOnce({ cancelled: true })
      t.act()
      expect(await t.api().files.saveTarget({ suggested_name: 'a.csv', formats: ['csv'] })).toEqual({ cancelled: true })
    })

    it('keeps the format the panel chose among those sharing an extension', async () => {
      const t = await begin()
      t.fx.files.saveTarget.mockResolvedValueOnce({ cancelled: false, name: 'x.csv', formatId: 'tabbed', target: 1 })
      t.act()
      expect(await t.api().files.saveTarget({ suggested_name: 'x.csv', formats: ['csv', 'tabbed'] })).toMatchObject({ format_id: 'tabbed' })
    })

    it('mints a different token each time, and each writes its own target', async () => {
      const t = await begin()
      t.fx.files.saveTarget
        .mockResolvedValueOnce({ cancelled: false, name: 'a.csv', formatId: 'csv', target: 'first' })
        .mockResolvedValueOnce({ cancelled: false, name: 'b.csv', formatId: 'csv', target: 'second' })
      const a = await t.target()
      const b = await t.target()
      expect(a).not.toBe(b)
      await t.api().files.write(b, 'b')
      await t.api().files.write(a, 'a')
      expect(t.fx.files.write.mock.calls.map(([target]) => target)).toEqual(['second', 'first'])
    })

    for (const [what, name] of [
      ['an executable', 'parts.exe'],
      ['an executable after a declared extension', 'parts.csv.EXE'],
      ['an executable with a trailing dot', 'parts.sh.'],
      ['an extension that is not declared', 'parts.txt'],
      ['a declared extension the call did not name', 'parts.json'],
      ['no extension', 'parts'],
    ]) {
      it(`refuses a chosen name with ${what}, files_extension_refused, and writes nothing`, async () => {
        const t = await begin()
        t.fx.files.saveTarget.mockResolvedValueOnce({ cancelled: false, name, formatId: 'csv', target: 1 })
        t.act()
        expect(await outcome(t.api().files.saveTarget({ suggested_name: 'a.csv', formats: ['csv'] }))).toBe('files_extension_refused')
        expect(t.fx.files.write).not.toHaveBeenCalled()
      })
    }

    it('takes the extension in any case', async () => {
      const t = await begin()
      t.fx.files.saveTarget.mockResolvedValueOnce({ cancelled: false, name: 'PARTS.CSV', formatId: 'csv', target: 1 })
      expect((await t.target()).length).toBeGreaterThan(0)
    })

    it('refuses formats the manifest does not declare for saving, or none, without a panel', async () => {
      const t = await begin()
      for (const formats of [['nope'], ['csv', 'nope'], [], ['sheet']]) {
        t.act()
        expect(await outcome(t.api().files.saveTarget({ suggested_name: 'a.csv', formats })), JSON.stringify(formats)).toBe('files_format_unknown')
      }
      expect(t.fx.files.saveTarget).not.toHaveBeenCalled()
    })

    it('refuses a declared format with an executable extension, without a panel', async () => {
      // A manifest like this does not parse; the host checks again.
      const t = await begin({ formats: { exportFormats: [{ id: 'run', label: 'Script', extension: 'sh' }] } })
      t.act()
      expect(await outcome(t.api().files.saveTarget({ suggested_name: 'a', formats: ['run'] }))).toBe('files_extension_refused')
      expect(t.fx.files.saveTarget).not.toHaveBeenCalled()
    })
  })

  describe('a save token', () => {
    it('refuses one that was never given, and writes nothing', async () => {
      const t = await begin()
      await t.target()
      for (const forged of ['forged', '', '__proto__', 'constructor', 'toString']) {
        expect(await outcome(t.api().files.write(forged, 'a')), JSON.stringify(forged)).toMatch(/files_token_invalid|code -32602/)
      }
      expect(t.fx.files.write).not.toHaveBeenCalled()
    })

    it('is used once, even by two writes at the same moment', async () => {
      const t = await begin()
      const token = await t.target()
      const both = await Promise.all([outcome(t.api().files.write(token, 'a')), outcome(t.api().files.write(token, 'b'))])
      expect(both).toEqual(['ok', 'files_token_invalid'])
      expect(await outcome(t.api().files.write(token, 'c'))).toBe('files_token_invalid')
      expect(t.fx.files.write).toHaveBeenCalledTimes(1)
    })

    it('is used up by a write that fails, which answers save_failed with no path and no system message', async () => {
      const t = await begin()
      const token = await t.target()
      t.fx.files.write.mockRejectedValueOnce(new Error(`write_file_bytes failed for "${SECRET}": Permission denied (os error 13)`))
      const failed = (await t.api().files.write(token, 'a').catch((e: unknown) => e)) as HewRefusal
      expect(failed.name).toBe('save_failed')
      const told = `${failed.message} ${failed.explanation} ${JSON.stringify(failed.detail)}`
      expect(told).not.toMatch(/\/home|private|os error|Permission denied/)
      expect(toPlugin()).not.toMatch(/\/home\/|os error/)
      expect(await outcome(t.api().files.write(token, 'a'))).toBe('files_token_invalid')
    })

    it('answers save_failed with its own words when the panel fails', async () => {
      const t = await begin()
      t.fx.files.saveTarget.mockRejectedValueOnce(new PluginError('save_failed', `${SECRET} is already there.`))
      t.act()
      expect(await outcome(t.api().files.saveTarget({ suggested_name: 'a.csv', formats: ['csv'] }))).toBe('save_failed')
      expect(toPlugin()).not.toContain('/home/')
    })

    it('answers no_user_activation when the browser refuses its dialog for an old click (F5)', async () => {
      const t = await begin()
      const stale = (): PluginError => new PluginError('no_user_activation', 'The browser shows a file dialog only right after a click.')
      t.fx.files.saveTarget.mockRejectedValueOnce(stale())
      t.fx.files.open.mockRejectedValueOnce(stale())
      t.act()
      expect(await outcome(t.api().files.saveTarget({ suggested_name: 'a.csv', formats: ['csv'] }))).toBe('no_user_activation')
      t.act()
      expect(await outcome(t.api().files.open({ formats: ['sheet'] }))).toBe('no_user_activation')
    })

    it("is the plugin's own: another plugin's write with it is refused, and does not use it up", async () => {
      const OTHER_PLUGIN = 'com.example.other'
      const mine = recorder()
      const theirs = recorder()
      const fx = fakeEffects()
      clock = 1_000_000
      h = harness({
        list: [row(ID), row(OTHER_PLUGIN)],
        mains: { [ID]: mine.main, [OTHER_PLUGIN]: theirs.main },
        sched,
        effects: fx as unknown as Record<string, unknown>,
      })
      await h.host.sync()
      await call(h, `${ID}.greet`)
      await call(h, `${OTHER_PLUGIN}.greet`)
      const a = mine.hew() as unknown as FilesHew
      const b = theirs.hew() as unknown as FilesHew
      h.host.noteUserActivation(ID)
      const got = await a.files.saveTarget({ suggested_name: 'a.csv', formats: ['csv'] })
      expect(await outcome(b.files.write(got.token!, 'x'))).toBe('files_token_invalid')
      expect(fx.files.write).not.toHaveBeenCalled()
      expect(await outcome(a.files.write(got.token!, 'x'))).toBe('ok')
    })

    it('lasts 5 minutes', async () => {
      const t = await begin()
      const early = await t.target()
      clock += 5 * 60_000 - 1_000
      expect(await outcome(t.api().files.write(early, 'a'))).toBe('ok')
      const late = await t.target()
      clock += 5 * 60_000 + 1
      expect(await outcome(t.api().files.write(late, 'a'))).toBe('files_token_invalid')
      expect(t.fx.files.write).toHaveBeenCalledTimes(1)
    })

    const lifecycle = async (kind: 'opened' | 'saved' | 'closed', id: string | null): Promise<void> => {
      h.scene.lifecycle(kind, id)
      pumpEvents(h.scene as unknown as Scene)
      await settle()
    }

    for (const [what, steps] of [
      ['another document opens', [['opened', D2]]],
      ['the document closes', [['closed', null]]],
      ['it is closed and opened again (a revert)', [['closed', null], ['opened', D1]]],
      ['a Save As gives it a new id', [['saved', D2]]],
    ] as [string, ['opened' | 'saved' | 'closed', string | null][]][]) {
      it(`is cleared when ${what}`, async () => {
        const t = await begin()
        await lifecycle('opened', D1)
        const token = await t.target()
        for (const [kind, id] of steps) await lifecycle(kind, id)
        expect(await outcome(t.api().files.write(token, 'a'))).toBe('files_token_invalid')
        expect(t.fx.files.write).not.toHaveBeenCalled()
      })
    }

    it('survives the first save of a document, an ordinary save and an edit', async () => {
      const t = await begin()
      const token = await t.target()
      await lifecycle('saved', D1)
      await lifecycle('saved', D1)
      await call(h, 'hew.tag.create', { name: 'x' })
      expect(await outcome(t.api().files.write(token, 'a'))).toBe('ok')
    })

    for (const [what, restart] of [
      ['a reload', async () => h.host.reload(ID)],
      [
        'turning it off and on',
        async () => {
          const on = h.list
          h.list = [row(ID)].map((l) => ({ ...l, installed: installed({ grant: ['model.read', 'files', 'clipboard'], optional_granted: [], enabled: false }) }) as Listed)
          await h.host.sync()
          h.list = on
          await h.host.sync()
        },
      ],
    ] as [string, () => Promise<void>][]) {
      it(`does not outlive ${what}`, async () => {
        const t = await begin()
        const token = await t.target()
        await restart()
        await call(h, `${ID}.greet`)
        await settle()
        expect(await outcome(t.api().files.write(token, 'a'))).toBe('files_token_invalid')
        expect(t.fx.files.write).not.toHaveBeenCalled()
      })
    }
  })

  describe('user activation (M1)', () => {
    const gated: [string, (api: FilesHew) => Promise<unknown>, (fx: ReturnType<typeof fakeEffects>) => Mock][] = [
      ['saveTarget', (a) => a.files.saveTarget({ suggested_name: 'a.csv', formats: ['csv'] }), (fx) => fx.files.saveTarget as Mock],
      ['open', (a) => a.files.open({ formats: ['sheet'] }), (fx) => fx.files.open as Mock],
      ['clipboard.readText', (a) => a.clipboard.readText(), (fx) => fx.clipboard.readText as Mock],
    ]
    for (const [name, run, effect] of gated) {
      it(`${name} needs an act in the last 5 seconds, and uses it up`, async () => {
        const t = await begin()
        expect(await outcome(run(t.api()))).toBe('no_user_activation')
        t.act()
        clock += 5_001
        expect(await outcome(run(t.api()))).toBe('no_user_activation')
        expect(effect(t.fx)).not.toHaveBeenCalled()
        t.act()
        clock += 4_900
        expect(await outcome(run(t.api()))).toBe('ok')
        expect(await outcome(run(t.api()))).toBe('no_user_activation')
        expect(effect(t.fx)).toHaveBeenCalledTimes(1)
      })
    }

    it('is given for as long as it runs to a command a click started, for each of the three', async () => {
      const t = await begin()
      t.r.held.add('greet')
      const done = h.host.runAction(ID, 'say', whenAt())
      await vi.waitFor(() => expect(t.r.of('greet').length).toBe(2))
      clock += 60_000
      for (const [name, run] of gated) expect(await outcome(run(t.api())), name).toBe('ok')
      t.r.of('greet')[1].release()
      await done
      await settle()
      clock += 5_001
      expect(await outcome(gated[0][1](t.api()))).toBe('no_user_activation')
    })

    /** Runs `body` inside a command a click on the plugin's action started. */
    async function inClickedCommand(t: Awaited<ReturnType<typeof begin>>, body: () => Promise<void>): Promise<void> {
      t.r.held.add('greet')
      const done = h.host.runAction(ID, 'say', whenAt())
      await vi.waitFor(() => expect(t.r.of('greet').length).toBe(2))
      clock += 60_000
      await body()
      t.r.of('greet')[1].release()
      await done
    }

    describe('one clipboard read per act (R42)', () => {
      it('a second read in the command a click started is refused', async () => {
        const t = await begin()
        await inClickedCommand(t, async () => {
          expect(await outcome(t.api().clipboard.readText())).toBe('ok')
          expect(await outcome(t.api().clipboard.readText())).toBe('no_user_activation')
        })
        expect(t.fx.clipboard.readText).toHaveBeenCalledTimes(1)
      })

      it('an act in the plugin between the two lets the second through', async () => {
        const t = await begin()
        await inClickedCommand(t, async () => {
          expect(await outcome(t.api().clipboard.readText())).toBe('ok')
          t.act()
          expect(await outcome(t.api().clipboard.readText())).toBe('ok')
          expect(await outcome(t.api().clipboard.readText())).toBe('no_user_activation')
        })
        expect(t.fx.clipboard.readText).toHaveBeenCalledTimes(2)
      })

      it('a read in a command the person did not start, with no act, is refused', async () => {
        const t = await begin()
        t.r.held.add('greet')
        const done = call(h, `${ID}.greet`)
        await vi.waitFor(() => expect(t.r.of('greet').length).toBe(2))
        expect(await outcome(t.api().clipboard.readText())).toBe('no_user_activation')
        t.r.of('greet')[1].release()
        await done
        expect(t.fx.clipboard.readText).not.toHaveBeenCalled()
      })

      it('the other gated calls keep passing in that command (M1)', async () => {
        const t = await begin()
        await inClickedCommand(t, async () => {
          expect(await outcome(t.api().clipboard.readText())).toBe('ok')
          for (let i = 0; i < 2; i++) {
            expect(await outcome(t.api().files.saveTarget({ suggested_name: 'a.csv', formats: ['csv'] }))).toBe('ok')
            expect(await outcome(t.api().files.open({ formats: ['sheet'] }))).toBe('ok')
          }
        })
      })
    })

    describe('one save target per act where no dialog is shown (R44)', () => {
      const save = (t: Awaited<ReturnType<typeof begin>>) => outcome(t.api().files.saveTarget({ suggested_name: 'a.csv', formats: ['csv'] }))
      const downloads = (t: Awaited<ReturnType<typeof begin>>, yes: boolean): void => {
        ;(t.fx.files as unknown as { savesWithoutDialog: () => boolean }).savesWithoutDialog = () => yes
      }

      it('on the download path, a second save_target in the command a click started is refused', async () => {
        const t = await begin()
        downloads(t, true)
        await inClickedCommand(t, async () => {
          expect(await save(t)).toBe('ok')
          expect(await save(t)).toBe('no_user_activation')
        })
        expect(t.fx.files.saveTarget).toHaveBeenCalledTimes(1)
      })

      it('on the download path, a press in a window between the two lets the second through', async () => {
        const t = await begin()
        downloads(t, true)
        await inClickedCommand(t, async () => {
          expect(await save(t)).toBe('ok')
          t.act()
          expect(await save(t)).toBe('ok')
        })
        expect(t.fx.files.saveTarget).toHaveBeenCalledTimes(2)
      })

      it('on the download path, a stamp gives one save_target and is spent', async () => {
        const t = await begin()
        downloads(t, true)
        t.act()
        expect(await save(t)).toBe('ok')
        expect(await save(t)).toBe('no_user_activation')
      })

      it('on the dialog path, the second still passes', async () => {
        const t = await begin()
        downloads(t, false)
        await inClickedCommand(t, async () => {
          expect(await save(t)).toBe('ok')
          expect(await save(t)).toBe('ok')
        })
        expect(t.fx.files.saveTarget).toHaveBeenCalledTimes(2)
      })

      it('open always shows a picker and is unchanged', async () => {
        const t = await begin()
        downloads(t, true)
        await inClickedCommand(t, async () => {
          expect(await outcome(t.api().files.open({ formats: ['sheet'] }))).toBe('ok')
          expect(await outcome(t.api().files.open({ formats: ['sheet'] }))).toBe('ok')
        })
      })
    })

    it('is not given by a call from the socket', async () => {
      const t = await begin()
      t.r.held.add('greet')
      const done = call(h, `${ID}.greet`)
      await vi.waitFor(() => expect(t.r.of('greet').length).toBe(2))
      for (const [name, run] of gated) expect(await outcome(run(t.api())), name).toBe('no_user_activation')
      t.r.of('greet')[1].release()
      await done
    })

    it('is not needed to write with a token, or to write the clipboard', async () => {
      const t = await begin()
      const token = await t.target()
      clock += 60_000
      expect(await outcome(t.api().files.write(token, 'a'))).toBe('ok')
      expect(await outcome(t.api().clipboard.writeText('x'))).toBe('ok')
    })

    it('is not spent on a call the grant refuses, which shows nothing', async () => {
      const t = await begin({ permissions: ['model.read', 'clipboard'] })
      t.act()
      expect(await outcome(t.api().files.saveTarget({ suggested_name: 'a.csv', formats: ['csv'] }))).toBe('code -32001')
      expect(await outcome(t.api().files.open({ formats: ['sheet'] }))).toBe('code -32001')
      expect(t.fx.files.saveTarget).not.toHaveBeenCalled()
      expect(t.fx.files.open).not.toHaveBeenCalled()
      expect(await outcome(t.api().clipboard.readText())).toBe('ok')
    })
  })

  describe('opening files', () => {
    const picked = (...names: [string, string | number][]) => ({
      cancelled: false as const,
      files: names.map(([name, content]) => ({ name, bytes: typeof content === 'number' ? new ArrayBuffer(content) : bytesOf(content) })),
    })

    it("asks with the manifest's formats, and answers each file with the first named format that lists its extension", async () => {
      const t = await begin()
      t.fx.files.open.mockImplementation(async () => picked(['a.CSV', 'one'], ['b.json', 'two'], ['c.txt', '']))
      t.act()
      const got = await t.api().files.open({ formats: ['sheet', 'data'], multiple: true })
      expect(got.cancelled).toBe(false)
      expect(got.files!.map((f) => [f.name, f.format_id, textOf(f.bytes)])).toEqual([
        ['a.CSV', 'sheet', 'one'],
        ['b.json', 'data', 'two'],
        ['c.txt', 'sheet', ''],
      ])
      for (const f of got.files!) expect(Object.keys(f).sort()).toEqual(['bytes', 'format_id', 'name'])
      const [req] = t.fx.files.open.mock.calls[0]
      expect(req).toEqual({
        plugin: ID,
        formats: [
          { id: 'sheet', label: 'Sheet', extensions: ['csv', 'txt'] },
          { id: 'data', label: 'Data', extensions: ['json', 'csv'] },
        ],
        multiple: true,
      })
      t.act()
      const reversed = await t.api().files.open({ formats: ['data', 'sheet'] })
      expect(reversed.files!.find((f) => f.name === 'a.CSV')?.format_id).toBe('data')
      expect(t.fx.files.open.mock.calls[1][0].multiple).toBe(false)
    })

    it('sends the bytes as transferred buffers beside a frame that holds none', async () => {
      const t = await begin()
      t.fx.files.open.mockImplementation(async () => picked(['a.csv', 'one'], ['b.csv', 'two']))
      t.act()
      await t.api().files.open({ formats: ['sheet'], multiple: true })
      const posted = h.realms[0].transfers.filter((p) => p.message.t === 'bus_bytes')
      expect(posted).toHaveLength(1)
      const message = posted[0].message as unknown as { frame: string; buffers: ArrayBuffer[] }
      expect(posted[0].transfer).toEqual(message.buffers)
      expect(message.buffers).toHaveLength(2)
      expect((JSON.parse(message.frame) as { result: unknown }).result).toEqual({
        cancelled: false,
        files: [
          { name: 'a.csv', format_id: 'sheet', buffer: 0 },
          { name: 'b.csv', format_id: 'sheet', buffer: 1 },
        ],
      })
    })

    it('answers cancelled, as an ordinary reply', async () => {
      const t = await begin()
      t.act()
      expect(await t.api().files.open({ formats: ['sheet'] })).toEqual({ cancelled: true })
      expect(sent(h, 0, 'bus_bytes' as HostToRealm['t'])).toEqual([])
    })

    it('refuses formats the manifest does not declare for opening, or none, without a panel', async () => {
      const t = await begin()
      for (const formats of [['nope'], ['sheet', 'nope'], [], ['tabbed']]) {
        t.act()
        expect(await outcome(t.api().files.open({ formats })), JSON.stringify(formats)).toBe('files_format_unknown')
      }
      expect(t.fx.files.open).not.toHaveBeenCalled()
    })

    it('refuses a declared format with an executable extension, without a panel', async () => {
      const t = await begin({ formats: { importFormats: [{ id: 'run', label: 'Script', extensions: ['txt', 'bat'] }] } })
      t.act()
      expect(await outcome(t.api().files.open({ formats: ['run'] }))).toBe('files_extension_refused')
      expect(t.fx.files.open).not.toHaveBeenCalled()
    })

    const refusals: [string, () => [string, string | number][], string][] = [
      ['17 files', () => Array.from({ length: 17 }, (_, i): [string, string] => [`${i}.csv`, 'a']), 'files_too_many'],
      ['a file over 64 MiB', () => [['a.csv', (64 << 20) + 1]], 'files_too_large'],
      ['more than 128 MiB together', () => [['a.csv', 43 << 20], ['b.csv', 43 << 20], ['c.csv', 43 << 20]], 'files_too_large'],
      ['an extension of none of the formats named', () => [['a.csv', 'a'], ['b.pdf', 'b']], 'files_extension_refused'],
      ['an executable', () => [['a.csv.exe', 'a']], 'files_extension_refused'],
    ]
    for (const [what, files, name] of refusals) {
      it(`refuses a pick of ${what}, ${name}, and hands over nothing`, async () => {
        const t = await begin()
        t.fx.files.open.mockImplementation(async () => picked(...files()))
        t.act()
        expect(await outcome(t.api().files.open({ formats: ['sheet'], multiple: true }))).toBe(name)
        expect(sent(h, 0, 'bus_bytes' as HostToRealm['t'])).toEqual([])
      })
    }

    it('takes 16 files, and a file of 64 MiB, and 128 MiB together', async () => {
      const t = await begin()
      for (const files of [
        Array.from({ length: 16 }, (_, i): [string, string] => [`${i}.csv`, 'a']),
        [['a.csv', 64 << 20], ['b.csv', 64 << 20]] as [string, number][],
      ]) {
        t.fx.files.open.mockImplementationOnce(async () => picked(...files))
        t.act()
        expect(await outcome(t.api().files.open({ formats: ['sheet'], multiple: true }))).toBe('ok')
        clock += 1_001
      }
    })

    it("answers files_read_failed with no path, and keeps the shell's own limit names", async () => {
      const t = await begin()
      t.fx.files.open.mockRejectedValueOnce(new Error(`could not read ${SECRET} (os error 5)`))
      t.act()
      expect(await outcome(t.api().files.open({ formats: ['sheet'] }))).toBe('files_read_failed')
      for (const name of ['files_too_large', 'files_too_many', 'files_extension_refused']) {
        t.fx.files.open.mockRejectedValueOnce(new PluginError(name, SECRET))
        t.act()
        expect(await outcome(t.api().files.open({ formats: ['sheet'] }))).toBe(name)
      }
      expect(toPlugin()).not.toMatch(/\/home\/|os error/)
    })

    it('counts what it reads against the 256 MiB the plugin may have outstanding', async () => {
      const t = await begin()
      const tokens: string[] = []
      for (let i = 0; i < 4; i++) tokens.push(await t.target())
      const finish: (() => void)[] = []
      t.fx.files.write.mockImplementation(() => new Promise<void>((resolve) => finish.push(resolve)))
      const writes: Promise<unknown>[] = []
      for (const token of tokens) {
        writes.push(t.api().files.write(token, new ArrayBuffer(64 << 20)))
        await settle()
        clock += 1_001
      }
      await vi.waitFor(() => expect(finish).toHaveLength(4))
      t.fx.files.open.mockImplementation(async () => picked(['a.csv', 'a']))
      t.act()
      expect(await outcome(t.api().files.open({ formats: ['sheet'] }))).toBe('files_quota_exceeded')
      for (const done of finish) done()
      await Promise.all(writes)
      t.act()
      expect(await outcome(t.api().files.open({ formats: ['sheet'] }))).toBe('ok')
    })
  })

  describe('one panel at a time', () => {
    for (const first of ['saveTarget', 'open'] as const) {
      it(`refuses a second saveTarget or open request_pending while ${first} waits`, async () => {
        const t = await begin()
        const answer = gate<{ cancelled: true }>()
        t.fx.files[first].mockImplementationOnce(() => answer.promise)
        const save = () => t.api().files.saveTarget({ suggested_name: 'a.csv', formats: ['csv'] })
        const openFiles = () => t.api().files.open({ formats: ['sheet'] })
        t.act()
        const waiting = first === 'saveTarget' ? save() : openFiles()
        await settle()
        t.act()
        expect(await outcome(save())).toBe('request_pending')
        t.act()
        expect(await outcome(openFiles())).toBe('request_pending')
        expect(t.fx.files.saveTarget.mock.calls.length + t.fx.files.open.mock.calls.length).toBe(1)
        answer.open({ cancelled: true })
        expect(await waiting).toEqual({ cancelled: true })
        t.act()
        expect(await outcome(openFiles())).toBe('ok')
      })
    }
  })

  describe('while a panel is up (R19)', () => {
    /** `greet`, with a timeout of one second, asks for a target. */
    async function slowSave(decisionMs: number) {
      const answer = gate<{ cancelled: true }>()
      let api!: () => FilesHew
      const base = actionManifest()
      const r = recorder()
      const fx = fakeEffects()
      fx.files.saveTarget.mockImplementation(() => answer.promise)
      r.bodies.set('greet', async () => (r.probes.length > 0 ? api().files.saveTarget({ suggested_name: 'a.csv', formats: ['csv'] }) : undefined))
      clock = 1_000_000
      h = harness({
        list: [row(ID, undefined, { contributes: { ...base.contributes, exportFormats: EXPORTS, commands: [{ id: 'greet', class: 'read_only', summary: 'Greets.', timeout_ms: 1_000 }] } })],
        main: r.main,
        sched,
        timings: { decisionMs, pingMs: 60_000 },
        effects: fx as unknown as Record<string, unknown>,
      })
      api = () => r.hew() as unknown as FilesHew
      await h.host.sync()
      await call(h, `${ID}.greet`)
      r.probes.push('now ask')
      vi.useFakeTimers()
      h.host.noteUserActivation(ID)
      let reply: unknown
      void call(h, `${ID}.greet`).then((x) => (reply = x))
      await vi.advanceTimersByTimeAsync(5)
      expect(fx.files.saveTarget).toHaveBeenCalledTimes(1)
      return { fx, answer, reply: () => reply as Reply | undefined }
    }

    it("the command's own timeout is stopped, and runs again when the panel closes", async () => {
      const t = await slowSave(60_000)
      await vi.advanceTimersByTimeAsync(10_000)
      expect(h.host.states()[ID]).toBe('activated')
      expect(t.reply()).toBeUndefined()
      t.answer.open({ cancelled: true })
      await vi.advanceTimersByTimeAsync(50)
      expect(t.reply()?.error).toBeUndefined()
      expect(h.host.states()[ID]).toBe('activated')
    })

    it('but not for longer than the longest wait for a person', async () => {
      const t = await slowSave(3_000)
      await vi.advanceTimersByTimeAsync(10_000)
      expect(t.reply()).toBeDefined()
    })

    it('the plugin is not unloaded for idleness, whether the panel saves or opens', async () => {
      for (const which of ['saveTarget', 'open'] as const) {
        const t = await begin({ harness: { timings: { idleMs: 1_000, pingMs: 10 } } })
        const answer = gate<{ cancelled: true }>()
        t.fx.files[which].mockImplementationOnce(() => answer.promise)
        t.act()
        const waiting = which === 'saveTarget' ? t.api().files.saveTarget({ suggested_name: 'a.csv', formats: ['csv'] }) : t.api().files.open({ formats: ['sheet'] })
        await settle()
        clock += 10 * 60_000
        await new Promise((r) => setTimeout(r, 60))
        expect(sent(h, 0, 'unload'), which).toEqual([])
        answer.open({ cancelled: true })
        expect(await waiting).toEqual({ cancelled: true })
        clock += 10_000
        await vi.waitFor(() => expect(sent(h, 0, 'unload'), which).toHaveLength(1))
        h.host.dispose()
      }
    })
  })

  describe('the clipboard (P3-6)', () => {
    it('reads and writes text', async () => {
      const t = await begin()
      t.act()
      expect(await t.api().clipboard.readText()).toBe('held')
      expect(t.fx.clipboard.readText).toHaveBeenCalledWith(ID)
      await t.api().clipboard.writeText('h\u00e9llo\t\u20ac \u{1F600}')
      expect(t.fx.clipboard.writeText).toHaveBeenCalledWith(ID, 'h\u00e9llo\t\u20ac \u{1F600}')
    })

    it('holds text to 1 MiB of UTF-8, either way', async () => {
      const t = await begin()
      const full = '\u00e9'.repeat(524_288)
      t.fx.clipboard.readText.mockResolvedValueOnce(full).mockResolvedValueOnce(`${full}a`)
      t.act()
      expect(await t.api().clipboard.readText()).toBe(full)
      t.act()
      expect(await outcome(t.api().clipboard.readText())).toBe('clipboard_too_large')
      expect(toPlugin().length).toBeLessThan(2 * full.length)
      expect(await outcome(t.api().clipboard.writeText(full))).toBe('ok')
      clock += 1_001
      expect(await outcome(t.api().clipboard.writeText(`${full}a`))).toBe('clipboard_too_large')
      expect(t.fx.clipboard.writeText).toHaveBeenCalledTimes(1)
    })

    it('answers clipboard_unavailable when the clipboard fails', async () => {
      const t = await begin()
      t.fx.clipboard.readText.mockRejectedValueOnce(new Error('no'))
      t.fx.clipboard.writeText.mockRejectedValueOnce(new Error('no'))
      t.act()
      expect(await outcome(t.api().clipboard.readText())).toBe('clipboard_unavailable')
      expect(await outcome(t.api().clipboard.writeText('a'))).toBe('clipboard_unavailable')
    })

    it('refuses bytes that are not UTF-8, as bad params', async () => {
      const t = await begin()
      h.realms[0].send({ t: 'bus_bytes', frame: bytesFrame(1, 'hew.clipboard.write_text', {}), bytes: ownBuffer(Uint8Array.from([0x61, 0xff, 0xfe]).buffer) })
      await settle()
      const reply = (sent(h, 0, 'bus') as unknown as { frame: string }[]).map((m) => JSON.parse(m.frame) as { id: unknown; error?: { code: number } }).find((m) => m.id === 'bytes-1')
      expect(reply?.error?.code).toBe(-32602)
      expect(t.fx.clipboard.writeText).not.toHaveBeenCalled()
    })

    it('needs the clipboard permission, which can be asked for as an optional one', async () => {
      const decide = vi.fn(async () => {
        h.list = [granted(['clipboard'])]
        return 'granted' as const
      })
      const granted = (optional: string[]): Listed => ({
        kind: 'installed',
        installed: installed({ grant: ['model.read'], optional_granted: optional }),
        manifest: actionManifest(ID, { permissions: ['model.read'], optionalPermissions: ['clipboard'] }),
        previous_version: null,
      })
      const t = await begin({ harness: { list: [granted([])], grants: { decide } } })
      t.act()
      expect(await outcome(t.api().clipboard.writeText('a'))).toBe('code -32001')
      t.act()
      await (t.r.hew() as unknown as { api: { permissions: { request(p: unknown): Promise<unknown> } } }).api.permissions.request({ permissions: ['clipboard'] })
      expect(await outcome(t.api().clipboard.writeText('a'))).toBe('ok')
      expect(t.fx.clipboard.writeText).toHaveBeenCalledTimes(1)
      expect(h.realms).toHaveLength(1)
    })
  })

  describe('where nothing is performed', () => {
    it('a files command sent as a plain frame, or inside a transaction, gets the kernel\'s answer (R28)', async () => {
      const t = await begin()
      const token = await t.target()
      const calls = t.fx.files.saveTarget.mock.calls.length
      t.act()
      for (const [method, params] of [
        ['hew.files.write', { token }],
        ['hew.clipboard.write_text', {}],
      ] as const) {
        h.realms[0].send({ t: 'bus', frame: JSON.stringify({ jsonrpc: '2.0', id: method, method, params }) })
      }
      await settle()
      const replies = (sent(h, 0, 'bus') as unknown as { frame: string }[]).map((m) => JSON.parse(m.frame) as { id: unknown; error?: { data?: { refusal?: string } } })
      for (const id of ['hew.files.write', 'hew.clipboard.write_text']) {
        expect(replies.find((m) => m.id === id)?.error?.data?.refusal, id).toBe('host_capability_missing')
      }
      for (const [method, params] of [
        ['hew.files.save_target', { suggested_name: 'a.csv', formats: ['csv'] }],
        ['hew.files.open', { formats: ['sheet'] }],
        ['hew.clipboard.read_text', {}],
      ] as const) {
        expect(await outcome(t.r.hew().transact([{ method, params }])), method).toBe('host_capability_missing')
      }
      expect(t.fx.files.saveTarget).toHaveBeenCalledTimes(calls)
      expect(t.fx.files.open).not.toHaveBeenCalled()
      expect(t.fx.files.write).not.toHaveBeenCalled()
      expect(t.fx.clipboard.readText).not.toHaveBeenCalled()
      expect(t.fx.clipboard.writeText).not.toHaveBeenCalled()
    })

    it('a host with no effects passes the kernel\'s answer back', async () => {
      const t = await begin({ without: true })
      t.act()
      expect(await outcome(t.api().files.saveTarget({ suggested_name: 'a.csv', formats: ['csv'] }))).toBe('host_capability_missing')
      expect(await outcome(t.api().clipboard.writeText('a'))).toBe('host_capability_missing')
    })

    it('a socket caller is answered by the kernel, and nothing happens (M16)', async () => {
      const t = await begin()
      for (const method of Object.keys(HOST_IO)) {
        expect((await call(h, method, {})).error?.data?.refusal, method).toBe('host_capability_missing')
      }
      expect(t.fx.files.saveTarget).not.toHaveBeenCalled()
      expect(t.fx.clipboard.readText).not.toHaveBeenCalled()
    })

    it("P3-7: in Shop the grant refuses all five, and nothing is shown, read or written", async () => {
      const t = await begin({ harness: { platform: 'shop' } })
      for (const run of [
        () => t.api().files.saveTarget({ suggested_name: 'a.csv', formats: ['csv'] }),
        () => t.api().files.open({ formats: ['sheet'] }),
        () => t.api().files.write('forged', 'a'),
        () => t.api().clipboard.readText(),
        () => t.api().clipboard.writeText('a'),
      ]) {
        t.act()
        expect(await outcome(run())).toBe('code -32001')
      }
      for (const effect of [...Object.values(t.fx.files), ...Object.values(t.fx.clipboard)]) expect(effect).not.toHaveBeenCalled()
    })
  })

  // M5 D50, D51, D54: `hew.files.view_pdf { name }` with the bytes beside
  // the call. The host answers it through `PluginFiles.viewPdf(request,
  // signal)` (request: { plugin, title, name, bytes }, answer:
  // { cancelled: boolean }). The SDK wrapper is `hew.files.viewPdf({ bytes,
  // name })`, which answers `{}` or `{ cancelled: true }`.
  describe('handing a PDF to the person (D50)', () => {
    const pdf = (extra = 'rest of the file', head = '%PDF-1.7\n'): ArrayBuffer => bytesOf(head + extra)
    const view = (t: Awaited<ReturnType<typeof begin>>, name = 'plan.pdf', bytes: ArrayBuffer = pdf()) => t.api().files.viewPdf({ bytes, name })
    const refuses = async (t: Awaited<ReturnType<typeof begin>>, name: string, bytes: ArrayBuffer): Promise<string> => {
      t.act()
      return outcome(view(t, name, bytes))
    }

    it('gives the host the plugin, no title, a cleaned name and the bytes, and answers {}', async () => {
      const t = await begin()
      t.act()
      expect(await t.api().files.viewPdf({ bytes: pdf('hello'), name: 'plan.pdf' })).toEqual({})
      expect(t.fx.files.viewPdf).toHaveBeenCalledTimes(1)
      const [req, signal] = t.fx.files.viewPdf.mock.calls[0]
      expect(req.plugin).toBe(ID)
      expect(req).not.toHaveProperty('title')
      expect(req.name).toBe('plan.pdf')
      expect(textOf(req.bytes)).toBe('%PDF-1.7\nhello')
      expect(signal).toBeInstanceOf(AbortSignal)
    })

    it('takes a view of a buffer, copying just its range', async () => {
      const t = await begin()
      t.act()
      const wide = new Uint8Array(new TextEncoder().encode('xx%PDF-1.4 body yy'))
      await t.api().files.viewPdf({ bytes: wide.subarray(2, 15), name: 'a.pdf' })
      expect(textOf(t.fx.files.viewPdf.mock.calls[0][0].bytes)).toBe('%PDF-1.4 body')
    })

    for (const [given, why] of [
      ['plan', 'no extension'],
      ['plan.PDF', 'the extension in capitals'],
      ['plan.pdf.pdf', 'a doubled extension'],
      ['run.exe', 'an executable extension'],
      ['../../private/CON', 'a folder and a device name'],
      ['..\\..\\private\\plan', 'Windows folders'],
      ['  .. ', 'nothing but dots and spaces'],
      ['pl‮ng.pdf', 'a direction character'],
      ['x'.repeat(1_000), 'a very long name'],
      ['pla\u0000n<>:"|?*.pdf', 'control and reserved characters'],
    ] as const) {
      it(`cleans ${why} and gives it the .pdf extension`, async () => {
        const t = await begin()
        t.act()
        expect(await outcome(view(t, given))).toBe('ok')
        const name = t.fx.files.viewPdf.mock.calls[0][0].name
        expect(name, given).toMatch(/\.pdf$/i)
        expect(name, given).not.toMatch(/[/\\<>:"|?*\u0000-\u001f\u007f​-‏‪-‮⁦-⁩]/)
        expect(name, given).not.toMatch(/^\.\.?\.pdf$/)
        expect(name, given).not.toMatch(/^con(\.|$)/i)
        expect(isExecutableName(name), given).toBe(false)
        expect(new TextEncoder().encode(name).length, given).toBeLessThanOrEqual(255)
        expect(name.length, given).toBeGreaterThan('.pdf'.length)
      })
    }

    it('answers {} when it was opened and { cancelled: true } when the person cancelled', async () => {
      const t = await begin()
      t.fx.files.viewPdf.mockResolvedValueOnce({ cancelled: true })
      t.act()
      expect(await view(t)).toEqual({ cancelled: true })
      t.fx.files.viewPdf.mockResolvedValueOnce({ cancelled: false })
      t.act()
      expect(await view(t)).toEqual({})
    })

    it('answers save_failed, with no path and nothing the system said, when the host cannot do it', async () => {
      const t = await begin()
      t.fx.files.viewPdf.mockRejectedValueOnce(new Error(`ENOENT: ${SECRET}`))
      t.act()
      expect(await outcome(view(t))).toBe('save_failed')
      expect(toPlugin()).not.toContain('/home/')
      expect(toPlugin()).not.toContain('ENOENT')
      expect(h.toasts).toEqual([])
    })

    it('tells the person where a saved PDF is when no program could open it, and the plugin only that it was saved', async () => {
      const t = await begin()
      const at = '/tmp/hew-plugin-pdf-someone/0123456789abcdef0123456789abcdef-plan.pdf'
      t.fx.files.viewPdf.mockResolvedValueOnce({ cancelled: false, unopened: at })
      t.act()
      const failed = await view(t).catch((e: unknown) => e)
      expect(await outcome(Promise.reject(failed))).toBe('save_failed')
      expect(String((failed as { message?: string }).message)).toContain('The PDF was saved, but no program could open it.')
      expect(toPlugin()).not.toContain('/tmp/')
      expect(h.toasts).toHaveLength(1)
      expect(h.toasts[0]).toContain('no program could open it')
      expect(h.toasts[0]).toContain(at)
    })

    it('answers no_user_activation when the browser refuses its panel for an old click', async () => {
      const t = await begin()
      t.fx.files.viewPdf.mockRejectedValueOnce(new PluginError('no_user_activation', 'The browser wants a fresh click.'))
      t.act()
      expect(await outcome(view(t))).toBe('no_user_activation')
    })

    describe('needs the person to have acted', () => {
      it('an act in the last 5 seconds, and uses it up', async () => {
        const t = await begin()
        expect(await outcome(view(t))).toBe('no_user_activation')
        t.act()
        clock += 5_001
        expect(await outcome(view(t))).toBe('no_user_activation')
        expect(t.fx.files.viewPdf).not.toHaveBeenCalled()
        t.act()
        clock += 4_900
        expect(await outcome(view(t))).toBe('ok')
        expect(await outcome(view(t))).toBe('no_user_activation')
        expect(t.fx.files.viewPdf).toHaveBeenCalledTimes(1)
      })

      it('is given for as long as it runs to a command a click started', async () => {
        const t = await begin()
        t.r.held.add('greet')
        const done = h.host.runAction(ID, 'say', whenAt())
        await vi.waitFor(() => expect(t.r.of('greet').length).toBe(2))
        clock += 60_000
        expect(await outcome(view(t))).toBe('ok')
        t.r.of('greet')[1].release()
        await done
      })

      it('shows one PDF per click: a second in the same command is refused (R44)', async () => {
        const t = await begin()
        t.r.held.add('greet')
        const done = h.host.runAction(ID, 'say', whenAt())
        await vi.waitFor(() => expect(t.r.of('greet').length).toBe(2))
        expect(await outcome(view(t))).toBe('ok')
        expect(await outcome(view(t))).toBe('no_user_activation')
        expect(t.fx.files.viewPdf).toHaveBeenCalledTimes(1)
        t.r.of('greet')[1].release()
        await done
      })

      it('is not given by a call from the socket, which opens nothing', async () => {
        const t = await begin()
        t.r.held.add('greet')
        const done = call(h, `${ID}.greet`)
        await vi.waitFor(() => expect(t.r.of('greet').length).toBe(2))
        expect(await outcome(view(t))).toBe('no_user_activation')
        t.r.of('greet')[1].release()
        await done
        expect(t.fx.files.viewPdf).not.toHaveBeenCalled()
      })
    })

    describe('the bytes must be a PDF (not_a_pdf, api-only)', () => {
      for (const [what, bytes] of [
        ['nothing', new ArrayBuffer(0)],
        ['four bytes of the magic', bytesOf('%PDF')],
        ['the magic in lower case', bytesOf('%pdf-1.7\n')],
        ['the magic after a space', bytesOf(' %PDF-1.7\n')],
        ['the magic after a byte order mark', ownBuffer(new Uint8Array([0xef, 0xbb, 0xbf, 0x25, 0x50, 0x44, 0x46, 0x2d]).buffer as ArrayBuffer)],
        ['a web page', bytesOf('<!doctype html><title>x</title>')],
        ['a zip', bytesOf('PK\u0003\u0004')],
        ['a PDF that starts later', bytesOf('junk\n%PDF-1.7\n')],
      ] as [string, ArrayBuffer][]) {
        it(`refuses ${what}, and asks the host nothing`, async () => {
          const t = await begin()
          expect(await refuses(t, 'a.pdf', bytes)).toBe('not_a_pdf')
          expect(t.fx.files.viewPdf).not.toHaveBeenCalled()
          expect(h.toasts).toEqual([])
        })
      }

      it('passes bytes that are exactly the magic, and a name that says .pdf does not make them one', async () => {
        const t = await begin()
        t.act()
        expect(await outcome(view(t, 'a.pdf', bytesOf('%PDF-')))).toBe('ok')
        expect(await refuses(t, 'a.pdf', bytesOf('hello'))).toBe('not_a_pdf')
        expect(t.fx.files.viewPdf).toHaveBeenCalledTimes(1)
      })

      it('judges the bytes, not the name: a PDF named anything is a PDF', async () => {
        const t = await begin()
        t.act()
        expect(await outcome(view(t, 'photo.png'))).toBe('ok')
        expect(t.fx.files.viewPdf.mock.calls[0][0].name).toMatch(/\.pdf$/i)
      })

      it('judges a missing activation and the bytes without showing anything either way', async () => {
        const t = await begin()
        // Whichever the host checks first, nothing reaches the shell.
        expect(['no_user_activation', 'not_a_pdf']).toContain(await outcome(view(t, 'a.pdf', bytesOf('nope'))))
        expect(t.fx.files.viewPdf).not.toHaveBeenCalled()
      })
    })

    describe('at most 64 MiB (files_too_large)', () => {
      it('is a command that carries bytes, with the write limit and refusal', () => {
        expect(BYTES_COMMANDS['hew.files.view_pdf']).toMatchObject({ maxBytes: 64 << 20, refusal: 'files_too_large' })
      })

      it('passes exactly 64 MiB', async () => {
        const t = await begin()
        const big = new Uint8Array(64 * MiB)
        big.set(new TextEncoder().encode('%PDF-1.7\n'))
        t.act()
        expect(await outcome(view(t, 'big.pdf', big.buffer))).toBe('ok')
        expect(t.fx.files.viewPdf.mock.calls[0][0].bytes.byteLength).toBe(64 * MiB)
      })

      it('refuses one byte more, before the host is asked', async () => {
        const t = await begin()
        const big = new Uint8Array(64 * MiB + 1)
        big.set(new TextEncoder().encode('%PDF-1.7\n'))
        t.act()
        expect(await outcome(view(t, 'big.pdf', big.buffer))).toBe('files_too_large')
        expect(t.fx.files.viewPdf).not.toHaveBeenCalled()
        expect(h.toasts).toEqual([])
      })
    })

    describe('one at a time', () => {
      it('refuses a second while the first is still showing its panel, request_pending', async () => {
        const t = await begin()
        let finish!: (v: { cancelled: boolean }) => void
        t.fx.files.viewPdf.mockImplementationOnce(() => new Promise((res) => (finish = res)))
        t.act()
        const first = view(t)
        await vi.waitFor(() => expect(t.fx.files.viewPdf).toHaveBeenCalledTimes(1))
        t.act()
        expect(await outcome(view(t))).toBe('request_pending')
        expect(t.fx.files.viewPdf).toHaveBeenCalledTimes(1)
        finish({ cancelled: true })
        expect(await first).toEqual({ cancelled: true })
      })

      it('gives up on a panel that is no longer wanted by aborting the signal', async () => {
        const t = await begin()
        t.fx.files.viewPdf.mockImplementationOnce(() => new Promise(() => {}))
        t.act()
        void view(t).catch(() => undefined)
        await vi.waitFor(() => expect(t.fx.files.viewPdf).toHaveBeenCalledTimes(1))
        const signal = t.fx.files.viewPdf.mock.calls[0][1]
        expect(signal.aborted).toBe(false)
        h.host.dispose()
        expect(signal.aborted).toBe(true)
      })
    })

    describe('the walls', () => {
      it('is refused by the grant of a plugin without files, and shows nothing', async () => {
        const t = await begin({ permissions: ['model.read', 'view', 'clipboard'] })
        t.act()
        expect(await outcome(view(t))).toBe('code -32001')
        expect(t.fx.files.viewPdf).not.toHaveBeenCalled()
      })

      it('in Shop the viewer grant refuses it, since files is cut there', async () => {
        const t = await begin({ harness: { platform: 'shop' } })
        t.act()
        expect(await outcome(view(t))).toBe('code -32001')
        expect(await outcome(view(t, 'a.pdf', bytesOf('not a pdf')))).toBe('code -32001')
        expect(t.fx.files.viewPdf).not.toHaveBeenCalled()
        expect(h.toasts).toEqual([])
      })

      it('a host with no effects passes the kernel\'s answer back', async () => {
        const t = await begin({ without: true })
        t.act()
        expect(await outcome(view(t))).toBe('host_capability_missing')
      })

      it('a socket caller is answered by the kernel (see the M16 test), and nothing opens', async () => {
        const t = await begin()
        expect((await call(h, 'hew.files.view_pdf', { name: 'a.pdf' })).error?.data?.refusal).toBe('host_capability_missing')
        expect(t.fx.files.viewPdf).not.toHaveBeenCalled()
      })

      it('shows no toast of its own for an opened file, a cancel or a refusal', async () => {
        const t = await begin()
        t.fx.files.viewPdf.mockResolvedValueOnce({ cancelled: true })
        t.act()
        await view(t)
        t.act()
        await view(t)
        t.fx.files.viewPdf.mockRejectedValueOnce(new Error('boom'))
        t.act()
        await outcome(view(t))
        await outcome(view(t))
        expect(h.toasts).toEqual([])
        expect(h.toastCalls).toEqual([])
      })

      it('leaves a save token alone', async () => {
        const t = await begin()
        const token = await t.target()
        t.act()
        await view(t)
        expect(await outcome(t.api().files.write(token, 'a'))).toBe('ok')
      })
    })
  })
})

// -------------------------------------------------------------- languages
// M5 D31 to D40: a plugin's catalogs are read before its first publish, the
// chain is built from the override, Hew's language and the manifest's
// default, and the plugin and its windows are told in `{ t: 'locale',
// chain, messages }`. The seam these tests fix on the other side of the
// host: the contributions store carries each installed plugin's language
// (`ContributedPlugin.lang`, and `ContributionsSnapshot.langs` for every
// installed plugin, disabled ones too), a `PluginLang` of `chain` and
// `lookup`; `HostEnv.onLocaleChange(listener)` tells the host that Hew's
// language changed, and `env.locale()` then answers the new one. The pure
// parts (limits, the chain) are in `pluginLocale.test.ts`; here is what the
// host does with them.

import type { PluginLang } from './contributionView'
import type { ContributionsSnapshot } from './contributionStore'

interface LangSnapshot extends ContributionsSnapshot {
  langs: ReadonlyMap<string, PluginLang>
}
type LangPlugin = ContributionsSnapshot['plugins'][number] & { lang: PluginLang }

const MIB2 = 2 * 1024 * 1024
const catalog = (o: Record<string, string>): string => JSON.stringify(o)

const EN = catalog({ name: 'Part Labels', 'action.go': 'Go', 'window.main': 'Main window', greeting: 'Hello', only_en: 'Only English' })
const DE = catalog({ name: 'Teile-Etiketten', 'action.go': 'Los', 'window.main': 'Hauptfenster', greeting: 'Hallo' })
const FR = catalog({ name: 'Etiquettes', greeting: 'Bonjour' })

/** A plugin whose texts are all keys, with `locales: { default: 'en',
 *  catalogs: 'locales' }`, and one window. */
const langRow = (inst: Partial<Installed> = {}, man: Partial<Record<string, unknown>> = {}, id = ID) =>
  uiRow(id, inst, {
    name: { $t: 'name' },
    permissions: [],
    locales: { default: 'en', catalogs: 'locales' },
    contributes: {
      commands: [{ id: 'greet', class: 'read_only', summary: 'Greets.', timeout_ms: 1_000 }],
      actions: [{ id: 'go', label: { $t: 'action.go' }, command: 'greet' }],
      windows: [{ id: 'main', title: { $t: 'window.main' }, html: 'ui/index.html' }],
    },
    ...man,
  })


/** Everything a language case needs: one harness with the files of the
 *  `locales` folder, a contributions store, Hew's language, the plugin's
 *  console, and a record of every read the host made of the folder. */
function langKit(files: Record<string, string | ArrayBuffer>, opts: { hew?: string; list?: Listed[]; platform?: 'web' | 'shop'; stored?: Record<string, string> } = {}) {
  const reads: { path: string; max: number | undefined }[] = []
  let hewLocale = opts.hew ?? 'en'
  const listeners = new Set<() => void>()
  const contributions = createContributionStore()
  const published: LangSnapshot[] = []
  contributions.subscribe(() => published.push(contributions.snapshot() as LangSnapshot))
  const consoleLines: string[] = []
  const hews = new Map<string, Hew>()
  const layer = fakeLayer()
  const mainFor =
    (id: string): Main =>
    (hew) => {
      hews.set(id, hew)
      hew.commands.handle('greet', () => ({ done: true }))
    }
  const state = { files }
  let h!: Harness
  const readFile = async (id: string, path: string, max?: number): Promise<ArrayBuffer> => {
    if (!path.startsWith('locales/')) return uiPackage(id, path)
    reads.push({ path, max })
    const file = state.files[path.slice('locales/'.length)]
    if (file === undefined) throw new PluginError('io', `no such file: ${path}`)
    return typeof file === 'string' ? bytesOf(file) : file
  }
  const settle = async (): Promise<void> => {
    await new Promise((r) => setTimeout(r, 5))
    await flush(60)
  }
  async function start(): Promise<Harness> {
    h = harness({
      list: opts.list ?? [langRow()],
      readFile,
      main: mainFor(ID),
      mains: { [ID]: mainFor(ID) },
      sched: { now: () => 0, later: (fn) => queueMicrotask(fn) },
      grants: saysDeclined,
      timings: { declineMs: 0 },
      contributions,
      console: (_id, lines) => lines.forEach((l) => consoleLines.push(l.text)),
      ...(opts.platform === undefined ? {} : { platform: opts.platform }),
      env: {
        sheets: fakeSheets().sheets,
        windowLayer: layer.layer,
        locale: () => hewLocale,
        onLocaleChange: (fn: () => void) => {
          listeners.add(fn)
          return () => listeners.delete(fn)
        },
      },
    })
    kernelKnowsSetLocale(h)
    for (const [k, v] of Object.entries(opts.stored ?? {})) h.stored.set(k, v)
    await h.host.sync()
    return h
  }
  async function running(): Promise<Hew> {
    await call(h, `${ID}.greet`)
    return hews.get(ID)!
  }
  async function openWindow(window = 'main'): Promise<FakeSurface> {
    void Promise.resolve(h.host.openWindow(ID, window)).catch(() => {})
    for (let i = 0; i < 40; i++) {
      const found = [...h.surfaces].reverse().find((x) => x.info.window === window && !x.removed && x.posted.some((p) => p.message.t === 'surface_start'))
      if (found !== undefined) {
        found.send({ t: 'ready' })
        await settle()
        return found
      }
      await settle()
    }
    throw new Error(`no surface for ${window}: ${h.logs.join(' | ')}`)
  }
  return {
    start,
    running,
    openWindow,
    settle,
    state,
    reads,
    published,
    consoleLines,
    contributions,
    layer,
    h: () => h,
    /** Hew's language changes, as the app tells the host. */
    async switchTo(next: string): Promise<void> {
      hewLocale = next
      for (const fn of [...listeners]) fn()
      await flush(60)
      await settle()
    },
    listening: () => listeners.size,
    lang: (): PluginLang | undefined => (contributions.snapshot().plugins[0] as LangPlugin | undefined)?.lang,
    readsOf: (file: string): number => reads.filter((r) => r.path === `locales/${file}`).length,
    localeMessages: (realm = 0): { t: 'locale'; chain: string[]; messages: Record<string, string> }[] =>
      (h.realms[realm]?.toRealm ?? []).filter((m) => m.t === ('locale' as HostToRealm['t'])) as unknown as { t: 'locale'; chain: string[]; messages: Record<string, string> }[],
    surfaceLocales: (s: FakeSurface): Wire[] => s.posted.filter((p) => p.message.t === 'locale').map((p) => p.message),
  }
}

/** Makes the kernel answer `hew.i18n.set_locale` as it does for a frame
 *  that checks out (`host_capability_missing`, which sends the host to
 *  do it) and refuse one that does not. */
function kernelKnowsSetLocale(h: Harness): void {
  const run = h.scene.run.bind(h.scene)
  const reply = (id: unknown, body: object): string => JSON.stringify({ reply: JSON.stringify({ jsonrpc: '2.0', id, ...body }) })
  h.scene.run = (conn: number, frame: string, stamp: number | null) => {
    const req = JSON.parse(frame) as { id?: unknown; method: string; params?: unknown }
    if (req.method !== 'hew.i18n.set_locale') return run(conn, frame, stamp)
    const params = req.params as Record<string, unknown> | undefined
    if (params === undefined || Object.keys(params).length !== 1 || !('locale' in params) || (params.locale !== null && typeof params.locale !== 'string')) {
      return reply(req.id, { error: { code: -32602, message: 'invalid params' } })
    }
    return reply(req.id, { error: { code: -32000, message: 'refused', data: { refusal: 'host_capability_missing', failed_index: 0, failed_method: req.method, detail: {}, explanation: 'Not here.' } } })
  }
}

describe('the plugin host, languages (D31 to D40)', () => {
  let k: ReturnType<typeof langKit>
  beforeEach((ctx) => {
    requiresPreview(ctx, 'plugins')
    setBusy(null)
  })
  afterEach(() => k?.h()?.host.dispose())

  describe('loading (D37)', () => {
    it('reads the catalogs of the chain, each capped at 2 MiB, and no other, before the plugin is first published', async () => {
      k = langKit({ 'de.json': DE, 'en.json': EN, 'fr.json': FR }, { hew: 'de-AT' })
      let atFirstPublish: { chain: string[]; name: string | null } | null = null
      k.contributions.subscribe(() => {
        const plugin = k.contributions.snapshot().plugins[0] as LangPlugin | undefined
        if (plugin !== undefined && atFirstPublish === null) atFirstPublish = { chain: [...plugin.lang.chain], name: plugin.lang.lookup('name') }
      })
      await k.start()
      expect(atFirstPublish).toEqual({ chain: ['de', 'en'], name: 'Teile-Etiketten' })
      expect(k.reads.map((r) => r.path)).toEqual(['locales/de-AT.json', 'locales/de.json', 'locales/en.json'])
      for (const r of k.reads) expect(r.max, r.path).toBe(MIB2)
      // A catalog that does not exist is not an error and not a console line.
      expect(k.consoleLines).toEqual([])
    })

    it('has an empty chain and reads nothing for a plugin with no locales', async () => {
      const row = uiRow(ID, {}, { name: 'Plain', contributes: { commands: [{ id: 'greet', class: 'read_only', summary: 'Greets.' }] } })
      k = langKit({ 'en.json': EN }, { list: [row] })
      await k.start()
      expect(k.reads).toEqual([])
      expect(k.lang()?.chain).toEqual([])
    })

    it("puts the plugin's own override first, read from its storage key hew.i18n.locale", async () => {
      k = langKit({ 'de.json': DE, 'en.json': EN, 'fr.json': FR }, { hew: 'de', stored: { 'hew.i18n.locale': 'fr' } })
      await k.start()
      expect(k.lang()?.chain).toEqual(['fr', 'de', 'en'])
      expect(k.lang()?.lookup('name')).toBe('Etiquettes')
      expect(k.lang()?.lookup('action.go')).toBe('Los')
    })

    it('ignores a stored override that is not a well-formed tag of at most 35 characters, and does not ask for its file', async () => {
      for (const bad of ['../../etc/passwd', 'de/..', 'x'.repeat(36), 'de AT', '']) {
        k = langKit({ 'de.json': DE, 'en.json': EN }, { hew: 'de', stored: { 'hew.i18n.locale': bad } })
        await k.start()
        expect(k.lang()?.chain, bad).toEqual(['de', 'en'])
        expect(k.reads.map((r) => r.path), bad).toEqual(['locales/de.json', 'locales/en.json'])
        k.h().host.dispose()
      }
    })

    it('leaves a catalog out of the chain, with one console line, when it is not a flat object of strings or breaks a limit', async () => {
      const tooMany = catalog(Object.fromEntries(Array.from({ length: 5001 }, (_, i) => [`k${i}`, 'v'])))
      const broken: [string, string | ArrayBuffer][] = [
        ['an array', '["a"]'],
        ['not JSON', 'nope'],
        ['a nested object', '{"a": {"b": "c"}}'],
        ['a number', '{"a": 1}'],
        ['5001 messages', tooMany],
        ['a message of 4001 characters', catalog({ a: 'x'.repeat(4001) })],
        ['a key of 129 characters', catalog({ ['k'.repeat(129)]: 'x' })],
        ['over 2 MiB', catalog({ a: 'x'.repeat(MIB2) })],
      ]
      for (const [what, text] of broken) {
        k = langKit({ 'de.json': text, 'en.json': EN }, { hew: 'de' })
        await k.start()
        expect(k.lang()?.chain, what).toEqual(['en'])
        // The English catalog still works and the plugin is published.
        expect(k.lang()?.lookup('name'), what).toBe('Part Labels')
        await vi.waitFor(() => expect(k.consoleLines.filter((l) => /\bde\b|de\.json|German/i.test(l)), what).toHaveLength(1), { timeout: 3_000 })
        expect(k.consoleLines, what).toHaveLength(1)
        k.h().host.dispose()
      }
    })

    it('never fails or stops a plugin because of its catalogs: it is published and it starts with an empty chain', async () => {
      k = langKit({ 'de.json': '["a"]', 'en.json': 'nope' }, { hew: 'de' })
      await k.start()
      expect(k.lang()?.chain).toEqual([])
      expect(k.contributions.snapshot().plugins.map((p) => p.id)).toEqual([ID])
      const hew = await k.running()
      expect(hew.i18n.chain).toEqual([])
      expect(hew.i18n.t('greeting')).toBe('greeting')
      expect(k.h().host.states()[ID]).toBe('activated')
    })

    it('keeps the catalogs in maps with no prototype, so a key named like an object member is just a key', async () => {
      k = langKit({ 'en.json': catalog({ name: 'N', constructor: 'c', toString: 't' }) }, { hew: 'en' })
      await k.start()
      expect(k.lang()?.lookup('constructor')).toBe('c')
      expect(k.lang()?.lookup('toString')).toBe('t')
      expect(k.lang()?.lookup('hasOwnProperty')).toBeNull()
      expect(k.lang()?.lookup('__proto__')).toBeNull()
    })

    it('reads a catalog again when the plugin is updated, and has the new text before the first publish of the new version', async () => {
      k = langKit({ 'de.json': DE, 'en.json': EN }, { hew: 'de' })
      const h = await k.start()
      expect(k.lang()?.lookup('greeting')).toBe('Hallo')
      k.state.files['de.json'] = catalog({ ...JSON.parse(DE), greeting: 'Servus' })
      h.list = [langRow({ version: '0.2.0' }, { version: '0.2.0' })]
      const before = k.readsOf('de.json')
      h.changed()
      await h.host.sync()
      await k.settle()
      expect(k.readsOf('de.json')).toBeGreaterThan(before)
      expect(k.lang()?.lookup('greeting')).toBe('Servus')
    })

    it('reads the catalogs of a plugin that is turned on, and the name of one that is off is still in its language', async () => {
      k = langKit({ 'de.json': DE, 'en.json': EN }, { hew: 'de', list: [langRow({ enabled: false })] })
      const h = await k.start()
      expect(k.contributions.snapshot().plugins).toEqual([])
      expect((k.contributions.snapshot() as LangSnapshot).langs.get(ID)?.lookup('name')).toBe('Teile-Etiketten')
      h.list = [langRow({ enabled: true })]
      h.changed()
      await h.host.sync()
      await k.settle()
      expect(k.lang()?.chain).toEqual(['de', 'en'])
    })

    it('drops what it kept when the plugin is removed', async () => {
      k = langKit({ 'de.json': DE, 'en.json': EN }, { hew: 'de' })
      const h = await k.start()
      h.list = []
      h.changed()
      await h.host.sync()
      await k.settle()
      expect((k.contributions.snapshot() as LangSnapshot).langs.has(ID)).toBe(false)
    })
  })

  describe('telling the plugin (D39)', () => {
    it('sends `locale` with the chain and the catalogs merged, the first winning, after hello and before anything else', async () => {
      k = langKit({ 'de.json': DE, 'en.json': EN }, { hew: 'de' })
      const h = await k.start()
      await k.running()
      const order = h.realms[0].toRealm.map((m) => m.t as string)
      expect(order[0]).toBe('hello')
      expect(order.indexOf('locale')).toBeGreaterThan(0)
      if (order.includes('bus')) expect(order.indexOf('locale')).toBeLessThan(order.indexOf('bus'))
      expect(k.localeMessages()).toEqual([
        { t: 'locale', chain: ['de', 'en'], messages: { ...JSON.parse(EN), ...JSON.parse(DE) } },
      ])
      expect(k.localeMessages()[0].messages.only_en).toBe('Only English')
      expect(k.localeMessages()[0].messages.greeting).toBe('Hallo')
    })

    it('sends an empty chain and no messages to a plugin with no locales', async () => {
      const row = uiRow(ID, {}, { name: 'Plain', contributes: { commands: [{ id: 'greet', class: 'read_only', summary: 'Greets.' }] } })
      k = langKit({}, { list: [row] })
      await k.start()
      await k.running()
      expect(k.localeMessages()).toEqual([{ t: 'locale', chain: [], messages: {} }])
    })

    it('has hew.i18n answer inside the plugin, with hew.locale still the string of Hew', async () => {
      k = langKit({ 'de.json': DE, 'en.json': EN }, { hew: 'de' })
      await k.start()
      const hew = await k.running()
      await k.settle()
      expect(hew.i18n.locale).toBe('de')
      expect(hew.i18n.chain).toEqual(['de', 'en'])
      expect(hew.t('greeting')).toBe('Hallo')
      expect(hew.t('only_en')).toBe('Only English')
      expect(hew.locale).toBe('de')
    })

    it("sends a window's page the same message", async () => {
      k = langKit({ 'de.json': DE, 'en.json': EN }, { hew: 'de' })
      const h = await k.start()
      await k.running()
      const surface = await k.openWindow()
      expect(k.surfaceLocales(surface)).toEqual([{ t: 'locale', chain: ['de', 'en'], messages: { ...JSON.parse(EN), ...JSON.parse(DE) } }])
      expect(h.surfaces).toHaveLength(1)
    })
  })

  describe('a change of Hew\'s language (D37, D39)', () => {
    it('rebuilds the chain, reads only the catalog it lacks, publishes, and tells the realm and each open window', async () => {
      k = langKit({ 'de.json': DE, 'en.json': EN, 'fr.json': FR }, { hew: 'de' })
      await k.start()
      await k.running()
      const surface = await k.openWindow()
      const published = k.published.length
      const readsBefore = k.reads.length
      await k.switchTo('fr')
      expect(k.lang()?.chain).toEqual(['fr', 'en'])
      expect(k.lang()?.lookup('name')).toBe('Etiquettes')
      // fr.json is new; en.json and de.json are kept.
      expect(k.reads.slice(readsBefore).map((r) => r.path)).toEqual(['locales/fr.json'])
      expect(k.published.length).toBeGreaterThan(published)
      expect(k.localeMessages().at(-1)).toEqual({ t: 'locale', chain: ['fr', 'en'], messages: { ...JSON.parse(EN), ...JSON.parse(FR) } })
      expect(k.surfaceLocales(surface).at(-1)).toMatchObject({ chain: ['fr', 'en'] })
      expect(k.h().realms).toHaveLength(1)
    })

    it('falls to the default catalog for a language with no catalog (Arabic), and nothing is blank', async () => {
      k = langKit({ 'de.json': DE, 'en.json': EN }, { hew: 'de' })
      await k.start()
      const hew = await k.running()
      await k.switchTo('ar')
      expect(k.lang()?.chain).toEqual(['en'])
      expect(k.lang()?.lookup('name')).toBe('Part Labels')
      expect(hew.i18n.chain).toEqual(['en'])
      expect(hew.t('greeting')).toBe('Hello')
    })

    it('starts no plugin that is not running, but publishes it in the new language', async () => {
      k = langKit({ 'de.json': DE, 'en.json': EN }, { hew: 'en' })
      const h = await k.start()
      await k.switchTo('de')
      expect(h.realms).toHaveLength(0)
      expect(k.lang()?.lookup('name')).toBe('Teile-Etiketten')
    })

    it('keeps the plugin override first', async () => {
      k = langKit({ 'de.json': DE, 'en.json': EN, 'fr.json': FR }, { hew: 'en', stored: { 'hew.i18n.locale': 'fr' } })
      await k.start()
      await k.switchTo('de')
      expect(k.lang()?.chain).toEqual(['fr', 'de', 'en'])
    })

    it('stops listening when the host is disposed', async () => {
      k = langKit({ 'en.json': EN })
      const h = await k.start()
      expect(k.listening()).toBeGreaterThan(0)
      h.host.dispose()
      expect(k.listening()).toBe(0)
    })

    it('sends the new language in Shop too', async () => {
      k = langKit({ 'de.json': DE, 'en.json': EN }, { hew: 'en', platform: 'shop' })
      await k.start()
      await k.running()
      await k.switchTo('de')
      expect(k.localeMessages().at(-1)?.chain).toEqual(['de', 'en'])
    })
  })

  describe('texts the host shows (D34)', () => {
    it('names the plugin in a toast by its name in the chain, and by its id when no catalog has one', async () => {
      k = langKit({ 'de.json': DE, 'en.json': EN }, { hew: 'de' })
      await k.start()
      const hew = await k.running()
      await hew.api.ui.toast({ text: 'Done' })
      expect(k.h().toastCalls.at(-1)?.options?.from).toBe('Teile-Etiketten')
      k.h().host.dispose()
      k = langKit({ 'en.json': catalog({ greeting: 'Hello' }) }, { hew: 'en' })
      await k.start()
      const bare = await k.running()
      await bare.api.ui.toast({ text: 'Done' })
      expect(k.h().toastCalls.at(-1)?.options?.from).toBe(ID)
    })

    it("titles an open window from the chain, by the window's id when no catalog has the key, and again after a change", async () => {
      k = langKit({ 'de.json': DE, 'en.json': EN }, { hew: 'de' })
      await k.start()
      await k.running()
      await k.openWindow()
      expect(k.layer.row('main')?.title).toBe('Hauptfenster')
      await k.switchTo('en')
      expect(k.layer.row('main')?.title).toBe('Main window')
      k.h().host.dispose()
      k = langKit({ 'en.json': catalog({ greeting: 'Hello' }) }, { hew: 'en' })
      await k.start()
      await k.running()
      await k.openWindow()
      expect(k.layer.row('main')?.title).toBe('main')
    })
  })

  describe('hew.i18n.set_locale (D40)', () => {
    const FILES = { 'de.json': DE, 'en.json': EN, 'fr.json': FR }

    it('stores the tag in the plugin\'s storage under hew.i18n.locale, rebuilds the chain and tells the plugin', async () => {
      k = langKit(FILES, { hew: 'en' })
      const h = await k.start()
      const hew = await k.running()
      await hew.i18n.setLocale('de')
      await k.settle()
      expect(h.stored.get('hew.i18n.locale')).toBe('de')
      expect(h.storage.set).toHaveBeenCalledWith(ID, 'hew.i18n.locale', 'de')
      expect(hew.i18n.chain).toEqual(['de', 'en'])
      expect(hew.t('greeting')).toBe('Hallo')
      expect(k.lang()?.chain).toEqual(['de', 'en'])
      expect(k.localeMessages().at(-1)?.chain).toEqual(['de', 'en'])
    })

    it('deletes the key for null and goes back to Hew\'s language', async () => {
      k = langKit(FILES, { hew: 'en', stored: { 'hew.i18n.locale': 'de' } })
      const h = await k.start()
      const hew = await k.running()
      expect(hew.i18n.chain).toEqual(['de', 'en'])
      await hew.i18n.setLocale(null)
      await k.settle()
      expect(h.storage.delete).toHaveBeenCalledWith(ID, 'hew.i18n.locale')
      expect(h.stored.has('hew.i18n.locale')).toBe(false)
      expect(hew.i18n.chain).toEqual(['en'])
      expect(hew.t('greeting')).toBe('Hello')
    })

    it('stores a tag with no catalog and leaves it out of the chain', async () => {
      k = langKit(FILES, { hew: 'de' })
      const h = await k.start()
      const hew = await k.running()
      await hew.i18n.setLocale('xx')
      await k.settle()
      expect(h.stored.get('hew.i18n.locale')).toBe('xx')
      expect(hew.i18n.chain).toEqual(['de', 'en'])
      expect(hew.i18n.locale).toBe('de')
    })

    it('refuses a tag that is not well formed with invalid_params (-32602), and stores nothing', async () => {
      k = langKit(FILES, { hew: 'en' })
      const h = await k.start()
      const hew = await k.running()
      for (const bad of ['../x', 'x'.repeat(36), 'de AT', '']) {
        const outcome = await tried(hew.i18n.setLocale(bad))
        expect(outcome.code, bad).toBe(-32602)
      }
      expect(h.storage.set).not.toHaveBeenCalledWith(ID, 'hew.i18n.locale', expect.anything())
      expect(h.stored.has('hew.i18n.locale')).toBe(false)
    })

    it('needs no permission: a plugin with none can set it, and so can one in Shop Mode', async () => {
      for (const platform of ['web', 'shop'] as const) {
        k = langKit(FILES, { hew: 'en', platform })
        const h = await k.start()
        const hew = await k.running()
        await hew.i18n.setLocale('de')
        await k.settle()
        expect(h.stored.get('hew.i18n.locale'), platform).toBe('de')
        expect(hew.i18n.chain, platform).toEqual(['de', 'en'])
        h.host.dispose()
      }
    })

    it('keeps the override when the plugin is updated, and tells the plugin and its windows', async () => {
      k = langKit(FILES, { hew: 'en' })
      const h = await k.start()
      const hew = await k.running()
      await hew.i18n.setLocale('de')
      await k.settle()
      const surface = await k.openWindow()
      expect(k.surfaceLocales(surface).at(-1)).toMatchObject({ chain: ['de', 'en'] })
      h.list = [langRow({ version: '0.2.0' }, { version: '0.2.0' })]
      h.changed()
      await h.host.sync()
      await k.settle()
      expect(h.stored.get('hew.i18n.locale')).toBe('de')
      expect(k.lang()?.chain).toEqual(['de', 'en'])
    })
  })
})

// ---------------------------------------------------------------------------
// Plugin sheets: `hew.ui.sheet.refresh` (M5 D48, D53, D54; work package W7).
// The kernel answers `host_capability_missing` for a frame that checks out
// (`kernelKnowsSheetRefresh`, as the kernel's row does), and the host does the
// rest. How the host tells the sheet store is `HostEnv.onSheetRefresh(plugin,
// sheet)`: called with the plugin's id and the sheet's id from its manifest
// (not `sheet:<plugin>:<sheet>`), once per accepted call, whether or not the
// sheet is open (the store knows that). The store itself is in
// `sheetStore.test.ts`. The SDK wrapper is `hew.api.ui.sheet.refresh({ sheet })`.
// ---------------------------------------------------------------------------

/** A plugin with one sheet, `list`, and `rows`/`on_row` commands. */
const sheetPlugin = (id = ID, sheets: unknown[] = [{ id: 'list', title: 'Label list', rows: 'rows', onRow: 'on_row' }], permissions: string[] = []) =>
  uiRow(id, {}, {
    name: 'Sheet Plugin',
    permissions,
    contributes: {
      commands: [
        { id: 'greet', class: 'read_only', summary: 'Greets.', timeout_ms: 1_000 },
        { id: 'rows', class: 'read_only', summary: 'Rows.', timeout_ms: 1_000 },
        { id: 'on_row', class: 'read_only', summary: 'A tap.', timeout_ms: 1_000 },
      ],
      sheets,
    },
  })

/** Makes the kernel answer `hew.ui.sheet.refresh` as its row does: a frame
 *  whose params are exactly `{ sheet: <contribution id> }` is left to the
 *  host (`host_capability_missing`), anything else is `invalid_params`. */
function kernelKnowsSheetRefresh(h: Harness): void {
  const run = h.scene.run.bind(h.scene)
  const reply = (id: unknown, body: object): string => JSON.stringify({ reply: JSON.stringify({ jsonrpc: '2.0', id, ...body }) })
  h.scene.run = (conn: number, frame: string, stamp: number | null) => {
    const req = JSON.parse(frame) as { id?: unknown; method: string; params?: unknown }
    if (req.method !== 'hew.ui.sheet.refresh') return run(conn, frame, stamp)
    const params = req.params as Record<string, unknown> | undefined
    const sheet = params?.sheet
    if (params === undefined || Object.keys(params).length !== 1 || typeof sheet !== 'string' || !/^[a-z0-9][a-z0-9-]{0,63}$/.test(sheet)) {
      return reply(req.id, { error: { code: -32602, message: 'invalid params' } })
    }
    return reply(req.id, { error: { code: -32000, message: 'refused', data: { refusal: 'host_capability_missing', failed_index: 0, failed_method: req.method, detail: {}, explanation: 'Not here.' } } })
  }
}

describe('the plugin host, hew.ui.sheet.refresh (D48)', () => {
  const hews = new Map<string, Hew>()
  let h: Harness
  let refreshed: [string, string][]
  beforeEach((ctx) => {
    requiresPreview(ctx, 'plugins')
    setBusy(null)
    hews.clear()
    refreshed = []
  })
  afterEach(() => {
    h?.host.dispose()
    vi.useRealTimers()
  })

  const refresh = (hew: Hew, params: unknown): Promise<unknown> => (hew.api.ui as unknown as { sheet: { refresh(p: unknown): Promise<unknown> } }).sheet.refresh(params)
  const mainFor =
    (id: string): Main =>
    (hew) => {
      hews.set(id, hew)
      hew.commands.handle('greet', () => ({ done: true }))
    }

  async function begin(opts: { list?: Listed[]; platform?: 'web' | 'shop'; withHook?: boolean } = {}): Promise<Hew> {
    h = harness({
      list: opts.list ?? [sheetPlugin()],
      readFile: uiPackage,
      main: mainFor(ID),
      mains: { [ID]: mainFor(ID), [OTHER_ID]: mainFor(OTHER_ID) },
      sched: { now: () => 0, later: (fn) => queueMicrotask(fn) },
      grants: saysDeclined,
      timings: { declineMs: 0 },
      ...(opts.platform === undefined ? {} : { platform: opts.platform }),
      env: opts.withHook === false ? {} : { onSheetRefresh: (plugin: string, sheet: string) => refreshed.push([plugin, sheet]) },
    })
    kernelKnowsSheetRefresh(h)
    await h.host.sync()
    await call(h, `${ID}.greet`)
    return hews.get(ID)!
  }
  const settle = async (): Promise<void> => {
    await new Promise((r) => setTimeout(r, 5))
    await flush(60)
  }

  it('answers {} for a sheet the plugin declares, and tells the sheet store which one', async () => {
    const hew = await begin()
    expect(await tried(refresh(hew, { sheet: 'list' }))).toEqual({ ok: {} })
    await settle()
    expect(refreshed).toEqual([[ID, 'list']])
  })

  it('answers {} each time, and tells the store each time (the store debounces)', async () => {
    const hew = await begin()
    for (let i = 0; i < 3; i++) expect(await tried(refresh(hew, { sheet: 'list' }))).toEqual({ ok: {} })
    expect(refreshed).toEqual([[ID, 'list'], [ID, 'list'], [ID, 'list']])
  })

  it('needs no permission: a plugin that holds none can call it', async () => {
    const hew = await begin({ list: [sheetPlugin(ID, undefined, [])] })
    expect(await tried(refresh(hew, { sheet: 'list' }))).toEqual({ ok: {} })
  })

  it.each(['web', 'shop'] as const)('works on the %s platform', async (platform) => {
    const hew = await begin({ platform })
    expect(await tried(refresh(hew, { sheet: 'list' }))).toEqual({ ok: {} })
    expect(refreshed).toEqual([[ID, 'list']])
  })

  it('answers {} where nothing draws sheets (no hook): the editor', async () => {
    const hew = await begin({ withHook: false })
    expect(await tried(refresh(hew, { sheet: 'list' }))).toEqual({ ok: {} })
    expect(refreshed).toEqual([])
  })

  it('refuses unknown_sheet for a sheet the manifest does not declare, and tells nobody', async () => {
    const hew = await begin()
    const outcome = await tried(refresh(hew, { sheet: 'nope' }))
    expect(outcome.refusal).toBe('unknown_sheet')
    expect(outcome.ok).toBeUndefined()
    expect(refreshed).toEqual([])
  })

  it('refuses unknown_sheet for a plugin that declares no sheets at all', async () => {
    const hew = await begin({ list: [sheetPlugin(ID, [])] })
    expect((await tried(refresh(hew, { sheet: 'list' }))).refusal).toBe('unknown_sheet')
  })

  it('refuses unknown_sheet in Shop Mode too, and for a name that only looks like the open sheet\'s menu id', async () => {
    const hew = await begin({ platform: 'shop' })
    expect((await tried(refresh(hew, { sheet: 'nope' }))).refusal).toBe('unknown_sheet')
    expect((await tried(refresh(hew, { sheet: `sheet:${ID}:list` }))).code).toBe(-32602)
    expect(refreshed).toEqual([])
  })

  it('knows only the caller\'s own sheets: another plugin\'s sheet is unknown to it', async () => {
    const hew = await begin({ list: [sheetPlugin(ID, []), sheetPlugin(OTHER_ID)] })
    expect((await tried(refresh(hew, { sheet: 'list' }))).refusal).toBe('unknown_sheet')
    expect(refreshed).toEqual([])
  })

  it('names the plugin that called, not another, when two declare the same sheet id', async () => {
    const hew = await begin({ list: [sheetPlugin(ID), sheetPlugin(OTHER_ID)] })
    await refresh(hew, { sheet: 'list' })
    expect(refreshed).toEqual([[ID, 'list']])
  })

  it('passes the kernel\'s invalid_params on and tells nobody', async () => {
    const hew = await begin()
    for (const bad of [{}, { sheet: 5 }, { sheet: '' }, { sheet: 'List' }, { sheet: 'list', also: 1 }]) {
      expect((await tried(refresh(hew, bad))).code, JSON.stringify(bad)).toBe(-32602)
    }
    expect(refreshed).toEqual([])
  })

  it('sends the frame to the kernel first, and performs nothing when the kernel answers anything but host_capability_missing', async () => {
    const hew = await begin()
    const run = h.scene.run
    h.scene.run = (conn, frame, stamp) => {
      const req = JSON.parse(frame) as { id: unknown; method: string }
      if (req.method !== 'hew.ui.sheet.refresh') return run(conn, frame, stamp)
      return JSON.stringify({ reply: JSON.stringify({ jsonrpc: '2.0', id: req.id, error: { code: -32000, message: 'refused', data: { refusal: 'dry_run_host_command' } } }) })
    }
    expect(await tried(refresh(hew, { sheet: 'list' }))).toEqual({ code: -32000, refusal: 'dry_run_host_command' })
    expect(refreshed).toEqual([])
  })

  it('from a first-party connection gets the kernel\'s refusal and tells nobody', async () => {
    await begin()
    const reply = await call(h, 'hew.ui.sheet.refresh', { sheet: 'list' })
    expect(reply.error?.data?.refusal).toBe('host_capability_missing')
    expect(refreshed).toEqual([])
  })

  it('does not start or change the plugin: it opens no window and shows no toast', async () => {
    const hew = await begin()
    await refresh(hew, { sheet: 'list' })
    await settle()
    expect(h.toasts).toEqual([])
    expect(h.surfaces).toHaveLength(0)
  })
})

// ----------------------------------------- a block from the plugin list (I46, I47)

const BLOCK_REASON = 'It sends your model to a server.'
const BLOCKED_LINE = `The Hew plugin list blocked this plugin: ${BLOCK_REASON}`
const ANNOUNCED = 'hew.plugin.blocked-announced'

/** `uiRow` with the block the plugin list writes to the record. */
const blockedRow = (id = ID, reason = BLOCK_REASON, inst: Partial<Installed> = {}, man: Partial<Record<string, unknown>> = {}) =>
  uiRow(id, { blocked: { reason }, ...inst }, { name: 'Hello', ...man })
const freeRow = (id = ID, inst: Partial<Installed> = {}, man: Partial<Record<string, unknown>> = {}) => uiRow(id, inst, { name: 'Hello', ...man })
/** A plugin that starts with Hew. */
const STARTUP = { inst: { startup_allowed: true }, man: { activation: ['on_startup'] } }

describe('storeBlock for a plugin the list blocked', () => {
  beforeEach((ctx) => requiresPreview(ctx, 'plugins'))

  it("says 'blocked' for a record carrying `blocked`, however damaged", () => {
    expect(storeBlock(installed({ blocked: { reason: 'x' } }), false)).toBe('blocked')
    expect(storeBlock(installed({ blocked: { reason: 'x', version: '0.1.0', link: 'https://example.com/' } }), true)).toBe('blocked')
    expect(storeBlock(installed({ blocked: true }), false)).toBe('blocked')
    expect(storeBlock(installed({ blocked: {} }), false)).toBe('blocked')
    expect(storeBlock(installed(), false)).toBeNull()
  })

  it('is checked first, before a review mark and developer mode', () => {
    expect(storeBlock(installed({ blocked: { reason: 'x' }, needs_consent: true }), false)).toBe('blocked')
    expect(storeBlock(installed({ blocked: { reason: 'x' }, source: { kind: 'dir', path: '/p' } } as never), false)).toBe('blocked')
  })
})

describe('the plugin host and a blocked plugin (I46)', () => {
  const kit = useUiKit()
  beforeEach(() => localStorage.clear())

  const sync = async (h: Harness, list: Listed[]): Promise<void> => {
    h.list = list
    await h.host.sync()
    await kit().settle()
  }

  it('does not start it, answers unavailable, and reports it blocked', async () => {
    const reports: [string, string, string | null][] = []
    const h = await kit().begin({
      list: [blockedRow(ID, BLOCK_REASON, STARTUP.inst, STARTUP.man)],
      report: (id, state, reason) => void reports.push([id, state, reason]),
    })
    await kit().settleLong()
    expect(h.host.states()).toEqual({ [ID]: 'blocked' })
    expect(h.host.reasons()).toEqual({ [ID]: 'blocked' })
    expect(await h.host.serve(forward(), new AbortController().signal)).toEqual({ failed: 'unavailable' })
    await h.host.runAction(ID, 'go', whenAt())
    await kit().settle()
    expect(h.realms).toHaveLength(0)
    expect(reports.at(-1)).toEqual([ID, 'blocked', 'blocked'])
  })

  it('stops a running plugin, and starts it again when the block lifts', async () => {
    const h = await kit().begin({ list: [freeRow()] })
    await kit().running()
    expect(h.host.states()[ID]).toBe('activated')
    await sync(h, [blockedRow()])
    expect(h.host.reasons()).toEqual({ [ID]: 'blocked' })
    expect(h.realms[0].channel.remove).toHaveBeenCalled()
    // Repeated syncs of the blocked record do not forget that it ran.
    await sync(h, [blockedRow(ID, BLOCK_REASON, { optional_granted: ['view'] })])
    await sync(h, [blockedRow(ID, BLOCK_REASON, { optional_granted: ['view'] })])
    expect(h.realms).toHaveLength(1)
    await sync(h, [freeRow(ID, { optional_granted: ['view'] })])
    await kit().settleLong()
    expect(h.host.states()[ID]).toBe('activated')
    expect(h.host.reasons()).toEqual({})
    expect(h.realms).toHaveLength(2)
  })

  it('leaves a plugin that was not running stopped when the block lifts', async () => {
    const h = await kit().begin({ list: [freeRow()] })
    await sync(h, [blockedRow()])
    expect(h.host.states()[ID]).toBe('blocked')
    await sync(h, [freeRow()])
    expect(h.host.states()[ID]).toBe('enabled')
    expect(h.realms).toHaveLength(0)
  })

  it('starts a plugin that starts with Hew once the block it started under lifts', async () => {
    const h = await kit().begin({ list: [blockedRow(ID, BLOCK_REASON, STARTUP.inst, STARTUP.man)] })
    await kit().settle()
    expect(h.realms).toHaveLength(0)
    await sync(h, [freeRow(ID, STARTUP.inst, STARTUP.man)])
    await kit().settleLong()
    expect(h.host.states()[ID]).toBe('activated')
  })

  it("picks up a block that arrives as the store's change notice", async () => {
    const h = await kit().begin({ list: [freeRow()] })
    await kit().running()
    h.list = [blockedRow()]
    h.changed()
    await vi.waitFor(() => expect(h.host.states()[ID]).toBe('blocked'))
  })

  it('keeps a dependent running; the blocked plugin alone is unavailable', async () => {
    const requires = { requires: [{ id: ID, range: '^0.1' }] }
    const h = await kit().begin({ list: [freeRow(), freeRow(OTHER_ID, {}, requires)] })
    await kit().running(ID)
    await kit().running(OTHER_ID)
    await sync(h, [blockedRow(), freeRow(OTHER_ID, {}, requires)])
    expect(h.host.states()).toEqual({ [ID]: 'blocked', [OTHER_ID]: 'activated' })
    expect((await call(h, `${ID}.greet`)).error?.data?.refusal).toBe('plugin_unavailable')
    expect((await call(h, `${OTHER_ID}.greet`)).result).toEqual({ done: true })
  })
})

describe('a block is announced once (I47)', () => {
  const kit = useUiKit()
  beforeEach(() => localStorage.clear())

  const TOAST = `Hew turned off Hello. ${BLOCK_REASON}`
  const sync = async (h: Harness, list: Listed[]): Promise<void> => {
    h.list = list
    await h.host.sync()
    await kit().settle()
  }

  it.each(['desktop', 'web', 'shop'] as const)('toasts the name and the reason once on %s, however often it syncs', async (platform) => {
    const h = await kit().begin({ platform, list: [blockedRow()] })
    await sync(h, [blockedRow()])
    await sync(h, [blockedRow()])
    expect(h.toasts).toEqual([TOAST])
    // Hew speaks, not the plugin.
    expect(h.toastCalls[0].options?.from).toBeUndefined()
    expect(localStorage.getItem(ANNOUNCED)).toContain(`${ID}@0.1.0`)
  })

  it('toasts a block applied while the plugin runs', async () => {
    const h = await kit().begin({ list: [freeRow()] })
    await kit().running()
    expect(h.toasts).toEqual([])
    h.list = [blockedRow()]
    h.changed()
    await vi.waitFor(() => expect(h.toasts).toEqual([TOAST]))
  })

  it('announces a blocked plugin that is turned off too', async () => {
    const h = await kit().begin({ list: [blockedRow(ID, BLOCK_REASON, { enabled: false })] })
    await kit().settle()
    expect(h.toasts).toEqual([TOAST])
  })

  it('does not toast again after a restart', async () => {
    const first = await kit().begin({ list: [blockedRow()] })
    expect(first.toasts).toEqual([TOAST])
    first.host.dispose()
    const next = await kit().begin({ list: [blockedRow()] })
    await kit().settle()
    expect(next.toasts).toEqual([])
  })

  it('toasts again for another blocked version', async () => {
    const h = await kit().begin({ list: [blockedRow()] })
    await sync(h, [blockedRow(ID, BLOCK_REASON, { version: '0.2.0', installed_at_ms: 1 }, { version: '0.2.0' })])
    expect(h.toasts).toEqual([TOAST, TOAST])
  })

  it('keeps the key another window wrote while this one held an older list (a Web Lock)', async () => {
    let kit_: Harness | null = null
    const locks = {
      request: async <T,>(_name: string, fn: () => Promise<T>): Promise<T> => {
        // The other window's apply landed while this one waited for the lock.
        if (kit_ !== null) kit_.list = [blockedRow()]
        return fn()
      },
    }
    const h = await kit().begin({ list: [freeRow()] }, { locks })
    // The other window announces the block and records it.
    localStorage.setItem(ANNOUNCED, JSON.stringify([`${ID}@0.1.0`]))
    kit_ = h
    await sync(h, [freeRow()])
    await sync(h, [blockedRow()])
    expect(localStorage.getItem(ANNOUNCED)).toContain(`${ID}@0.1.0`)
    expect(h.toasts).toEqual([])
  })

  it('marks a block announced only once the window says it was shown', async () => {
    const shown: (() => void)[] = []
    const h = await kit().begin({ list: [blockedRow()] }, { toast: () => (mark: () => void) => void shown.push(mark) })
    await sync(h, [blockedRow()])
    await sync(h, [blockedRow()])
    expect(shown).toHaveLength(1)
    expect(localStorage.getItem(ANNOUNCED) ?? '').not.toContain(`${ID}@0.1.0`)
    shown[0]()
    expect(localStorage.getItem(ANNOUNCED)).toContain(`${ID}@0.1.0`)
  })

  it('forgets a record that loses its block, so a new block is announced', async () => {
    const h = await kit().begin({ list: [blockedRow()] })
    await sync(h, [freeRow()])
    expect(localStorage.getItem(ANNOUNCED) ?? '').not.toContain(`${ID}@0.1.0`)
    await sync(h, [blockedRow()])
    expect(h.toasts).toEqual([TOAST, TOAST])
  })
})

describe("a blocked plugin's surfaces show the list's reason (I46)", () => {
  const kit = useUiKit()
  beforeEach(() => localStorage.clear())
  afterEach(() => {
    cleanup()
    vi.restoreAllMocks()
  })

  const APP = { platform: 'web' as const, selectionMirror: '[]', sessionStack: [], inContext: [], activeTool: 'Select', documentSaved: true }

  const menuRow = (reason = BLOCK_REASON) =>
    blockedRow(ID, reason, {}, {
      contributes: {
        commands: [{ id: 'greet', class: 'read_only', summary: 'Greets.' }],
        actions: [{ id: 'go', label: 'Go', command: 'greet' }],
        menus: { plugin: ['go'], context: ['go'] },
        toolbars: [{ id: 'bar', label: 'Bar', items: ['go'] }],
      },
    })

  it('menus, the dock and toolbars: the item is off and titled with the blocked line, which follows the record', async () => {
    const contributions = createContributionStore()
    const h = await kit().begin({ contributions, list: [menuRow()] })
    await kit().settle()
    const ui = createPluginUi({ store: contributions, host: h.host })
    const items = () => {
      const view = ui.view({ app: APP, locale: 'en', theme: 'light' })
      return [view.pluginMenus[0]?.items[0], view.dockVerbs[0], view.toolbars[0]?.items[0]]
    }
    for (const item of items()) expect(item).toMatchObject({ enabled: false, title: BLOCKED_LINE })
    h.list = [menuRow('It was withdrawn.')]
    await h.host.sync()
    await kit().settle()
    for (const item of items()) expect(item).toMatchObject({ title: 'The Hew plugin list blocked this plugin: It was withdrawn.' })
  })

  it("a Shop sheet's menu row is off and titled with the blocked line", async () => {
    const contributions = createContributionStore()
    const h = await kit().begin({
      platform: 'shop',
      contributions,
      list: [blockedRow(ID, BLOCK_REASON, {}, { contributes: { commands: [{ id: 'rows', class: 'read_only', summary: 'Rows.' }], sheets: [{ id: 'list', title: 'Label list', rows: 'rows' }] } })],
    })
    await kit().settle()
    const store = createHostSheetStore({
      contributions,
      callCommand: (plugin, command, params) => h.host.callCommand(plugin, command, params),
      hostConsole: () => {},
      scene: () => h.scene,
      hasDocument: () => true,
      onUnitsChange: () => () => {},
      onLocaleChange: () => () => {},
      hewLocale: () => 'en',
    })
    expect(store.menuRows()).toEqual([expect.objectContaining({ disabled: true, title: BLOCKED_LINE })])
    store.dispose()
  })

  it('a print page row is off and says the blocked line', async () => {
    const contributions = createContributionStore()
    const h = await kit().begin({
      contributions,
      list: [blockedRow(ID, BLOCK_REASON, {}, { contributes: { commands: [{ id: 'pages', class: 'read_only', summary: 'Pages.' }], printPages: [{ id: 'parts', label: 'Parts', area: 'paper', count: 'pages', page: 'pages' }] } })],
    })
    await kit().settle()
    const facade = createPrintHostFacade({
      contributions,
      callCommand: (plugin, command, params) => h.host.callCommand(plugin, command, params),
      hostConsole: () => {},
      onUnitsChange: () => () => {},
      onLocaleChange: () => () => {},
      hewLocale: () => 'en',
    })
    const store = createPluginPrintStore(facade)
    expect(store.snapshot().rows).toEqual([expect.objectContaining({ disabled: true, title: BLOCKED_LINE, status: BLOCKED_LINE })])
    facade.dispose()
  })

  it('an open plugin window says the blocked line over the frame', async () => {
    vi.spyOn(HTMLElement.prototype, 'clientWidth', 'get').mockReturnValue(1000)
    vi.spyOn(HTMLElement.prototype, 'clientHeight', 'get').mockReturnValue(700)
    const contributions = createContributionStore()
    const h = await kit().begin({ contributions, list: [freeRow()] })
    await kit().openReady()
    await sync2(h, [blockedRow()])
    expect(kit().rows()).toEqual([expect.objectContaining({ state: 'blocked', blocked: 'blocked' })])
    const store = createWindowStore({
      contributions,
      readFile: async () => new ArrayBuffer(0),
      closeWindow: () => {},
      restartPlugin: async () => {},
      createFrame: async () => ({}) as SurfaceChannel,
      log: () => {},
    })
    store.layer.show(kit().rows() as never)
    render(createElement(PluginWindowLayer, store.windows.snapshot()))
    expect(document.querySelector('[data-plugin-window-overlay]')?.textContent).toBe(BLOCKED_LINE)
    store.dispose()
  })

  async function sync2(h: Harness, list: Listed[]): Promise<void> {
    h.list = list
    await h.host.sync()
    await kit().settle()
  }
})

// Lost actions D6/D7: the busy store carries the plugin's display name for
// the notice and the reason text, never its id.
describe('the busy store names the plugin of a forward the host owns', () => {
  let h: Harness
  beforeEach((ctx) => {
    requiresPreview(ctx, 'plugins')
    setBusy(null)
  })
  afterEach(() => h?.host.dispose())

  async function busyDuringTag(over: Partial<Record<string, unknown>>, files: Record<string, string> = {}) {
    // The handler holds the document until the test has looked at the store.
    let release: () => void = () => {}
    const gate = new Promise<void>((r) => (release = r))
    h = harness({
      list: [{ kind: 'installed', installed: installed(), manifest: manifest(over), previous_version: null }],
      main: (hew) =>
        hew.commands.handle('tag', async () => {
          await gate
          return { done: true }
        }),
      readFile: async (id, path) => {
        if (!path.startsWith('locales/')) return new TextEncoder().encode(id).buffer as ArrayBuffer
        const text = files[path.slice('locales/'.length)]
        if (text === undefined) throw new PluginError('io', `no such file: ${path}`)
        return new TextEncoder().encode(text).buffer as ArrayBuffer
      },
    })
    await h.host.sync()
    await new Promise((r) => setTimeout(r, 5))
    await flush(60)
    const reply = call(h, `${ID}.tag`)
    await vi.waitFor(() => expect(getBusy()).not.toBeNull())
    const busy = getBusy()
    release()
    await reply
    expect(getBusy()).toBeNull()
    return busy
  }

  it("holds the manifest's name", async () => {
    const busy = await busyDuringTag({})
    expect(busy).toMatchObject({ plugin: ID, pluginName: 'Hello' })
  })

  it('holds a { $t } name as the catalog spells it', async () => {
    const busy = await busyDuringTag(
      { name: { $t: 'name' }, locales: { default: 'en', catalogs: 'locales' } },
      { 'en.json': JSON.stringify({ name: 'Part Labels' }) },
    )
    expect(busy?.pluginName).toBe('Part Labels')
  })

  it('holds null, not the id, when the plugin has no name to show', async () => {
    const busy = await busyDuringTag({ name: { $t: 'name' }, locales: { default: 'en', catalogs: 'locales' } })
    expect(busy).not.toBeNull()
    expect(busy?.pluginName).toBeNull()
  })
})

// Known defect, not yet fixed: an update tears the old record down at once, so
// calls that meet it are answered `plugin_unavailable`. `it.fails` keeps the
// suite green while that is so; the fix turns them into `it`. The plain `it`s
// are what a replacement must still end at once (D29).
describe('the plugin host, a command that arrives as an update lands', () => {
  let h: Harness
  beforeEach((ctx) => {
    requiresPreview(ctx, 'plugins')
    setBusy(null)
  })
  afterEach(() => {
    h?.host.dispose()
  })

  it('answers a call that was starting the old version with the new one, not plugin_unavailable', async () => {
    const reading = gate()
    const release = gate()
    let held = true
    h = harness({
      list: listed(),
      readFile: async (id) => {
        if (held) {
          reading.open()
          await release.promise
        }
        return new TextEncoder().encode(id).buffer as ArrayBuffer
      },
    })
    await h.host.sync()
    const reply = call(h, `${ID}.greet`)
    await reading.promise
    held = false
    h.list = listed({ version: '0.2.0', installed_at_ms: 999 })
    await h.host.sync()
    release.open()
    expect((await reply).error).toBeUndefined()
  })

  const UPDATE = { version: '0.2.0', installed_at_ms: 999 }

  /** `greet` running in the old version, held until `release`. */
  async function running(opts: Partial<HarnessOpts> = {}) {
    const release = gate()
    let runs = 0
    h = harness({
      list: listed(),
      main: (hew) =>
        hew.commands.handle('greet', async () => {
          runs++
          await release.promise
          return 'done'
        }),
      ...opts,
    })
    await h.host.sync()
    const reply = call(h, `${ID}.greet`)
    await vi.waitFor(() => expect(runs).toBe(1))
    return { reply, release: () => release.open(), runs: () => runs }
  }

  // What does not drain. These hold today and must keep holding.
  const atOnce: [string, () => Promise<unknown>, Partial<HarnessOpts>?][] = [
    ['an update takes a permission back', () => ((h.list = listed({ ...UPDATE, optional_granted: [] })), h.host.sync())],
    ['the person asks for a reload', () => h.host.reload(ID)],
    [
      'a developer folder is refreshed',
      () => ((h.list = folderListed('1.1.0')), h.host.sync()),
      { list: folderListed('1.0.0'), devMode: async () => true },
    ],
  ]
  for (const [what, act, opts] of atOnce) {
    it(`ends a running call at once, without a drain, when ${what}`, async () => {
      const c = await running(opts)
      await act()
      expect((await c.reply).error?.data?.refusal).toBe('plugin_unavailable')
      expect(h.realms[0].channel.remove).toHaveBeenCalled()
    })
  }

  for (const [what, list] of [
    ['turned off', () => listed({ ...UPDATE, enabled: false })],
    ['uninstalled', (): Listed[] => []],
    ['blocked', () => listed({ ...UPDATE, blocked: { reason: 'unsafe' } })],
  ] as const) {
    it(`tears down at once when the plugin is ${what} during a drain`, async () => {
      const c = await running()
      h.list = listed(UPDATE)
      const updated = h.host.sync()
      await flush(60)
      // The drain is under way.
      expect(h.realms[0].channel.remove).not.toHaveBeenCalled()
      h.list = list()
      // The drain must not hold up the next look at the store.
      await h.host.sync()
      expect((await c.reply).error?.data?.refusal).toBe('plugin_unavailable')
      expect(h.realms[0].channel.remove).toHaveBeenCalled()
      await updated
    })
  }

  for (const [what, act] of [
    ['an update that takes a permission back', () => ((h.list = listed({ ...UPDATE, optional_granted: [] })), h.host.sync())],
    ['a reload the person asked for', () => h.host.reload(ID)],
  ] as const) {
    it(`serves a call still starting the plugin from the new record across ${what}`, async () => {
      const reading = gate()
      const release = gate()
      let held = true
      h = harness({
        list: listed(),
        readFile: async (id) => {
          if (held) {
            reading.open()
            await release.promise
          }
          return new TextEncoder().encode(id).buffer as ArrayBuffer
        },
      })
      await h.host.sync()
      const reply = call(h, `${ID}.greet`)
      await reading.promise
      held = false
      await act()
      release.open()
      expect((await reply).error).toBeUndefined()
      // Judged by the grants of the record that served it.
      const grant = JSON.parse(h.grantCalls.at(-1)![2]) as string[]
      expect(grant.includes('model.write')).toBe(what.startsWith('a reload'))
    })
  }

  const TWO_COMMANDS = {
    contributes: {
      commands: [
        { id: 'greet', class: 'read_only', summary: 'Greets.' },
        { id: 'peek', class: 'read_only', summary: 'Peeks.' },
      ],
    },
  }

  it("keeps a running handler's call to its own plugin with the old version, and a new call waits for the new one", async () => {
    const release = gate()
    let realms = 0
    let runs = 0
    let nested: number | undefined
    const servedBy: number[] = []
    h = harness({
      list: listed({}, TWO_COMMANDS),
      main: (hew) => {
        const realm = realms++
        hew.commands.handle('greet', async () => {
          runs++
          await release.promise
          await hew.transact([{ method: `${ID}.peek`, params: {} }])
          nested = servedBy.at(-1)
          return 'done'
        })
        hew.commands.handle('peek', () => {
          servedBy.push(realm)
          return { realm }
        })
      },
    })
    await h.host.sync()
    const reply = call(h, `${ID}.greet`)
    await vi.waitFor(() => expect(runs).toBe(1))
    h.list = listed(UPDATE, TWO_COMMANDS)
    const updated = h.host.sync()
    await flush(60)
    let outside: Reply | undefined
    void call(h, `${ID}.peek`).then((r) => (outside = r))
    await flush(60)
    expect(outside).toBeUndefined()
    expect(servedBy).toEqual([])
    release.open()
    expect((await reply).result).toBe('done')
    expect(nested).toBe(0)
    await updated
    await vi.waitFor(() => expect(outside?.result).toEqual({ realm: 1 }))
  })

  /** `greet` with a 2 s limit, never answering in the old version. */
  const SLOW = {
    contributes: {
      commands: [{ id: 'greet', class: 'read_only', summary: 'Greets.', timeout_ms: 2_000 }],
      actions: [{ id: 'say', label: 'Say', command: 'greet' }],
    },
  }
  const hangsOnce = () => {
    let realms = 0
    return (hew: Hew) => {
      const realm = realms++
      hew.commands.handle('greet', () => (realm === 0 ? new Promise(() => {}) : 'new'))
    }
  }
  const notStopped = () => {
    expect(h.host.states()[ID]).not.toBe('crashed')
    expect(h.scene.states.some(([, s]) => s === 'crashed')).toBe(false)
    expect(h.scene.registered.has(ID)).toBe(true)
  }

  it('answers a call that times out during a drain as a timeout, then replaces the plugin with no crash and no toast', async () => {
    vi.useFakeTimers()
    try {
      h = harness({ list: listed({}, SLOW), main: hangsOnce() })
      await h.host.sync()
      const reply = call(h, `${ID}.greet`)
      await vi.advanceTimersByTimeAsync(10)
      h.list = listed(UPDATE, SLOW)
      void h.host.sync()
      await vi.advanceTimersByTimeAsync(100)
      expect(h.realms[0].channel.remove).not.toHaveBeenCalled()
      await vi.advanceTimersByTimeAsync(2_000)
      expect((await reply).error).toMatchObject({ code: -32003, data: { reason: 'timeout', plugin: ID } })
      await vi.advanceTimersByTimeAsync(100)
      expect(h.realms[0].channel.remove).toHaveBeenCalled()
      notStopped()
      expect(h.toasts).toEqual([])
      const next = call(h, `${ID}.greet`)
      await vi.advanceTimersByTimeAsync(100)
      expect((await next).result).toBe('new')
    } finally {
      vi.useRealTimers()
    }
  })

  it("tells the person when the click they made timed out during a drain", async () => {
    vi.useFakeTimers()
    try {
      const row = (inst: Partial<Installed> = {}): Listed[] => [actionRow(ID, inst, SLOW)]
      h = harness({ list: row(), main: hangsOnce() })
      await h.host.sync()
      const outcome = h.host.runAction(ID, 'say', whenAt())
      await vi.advanceTimersByTimeAsync(10)
      h.list = row(UPDATE)
      void h.host.sync()
      await vi.advanceTimersByTimeAsync(100)
      expect(h.realms[0].channel.remove).not.toHaveBeenCalled()
      await vi.advanceTimersByTimeAsync(2_100)
      expect(await outcome).toBe('failed')
      notStopped()
      expect(h.toasts).toEqual(['Hello was updated before this finished. Try it again.'])
    } finally {
      vi.useRealTimers()
    }
  })

  it('lets a call running in the old version finish before it is torn down, and runs it once', async () => {
    const release = gate()
    let runs = 0
    h = harness({
      list: listed(),
      main: (hew) =>
        hew.commands.handle('greet', async () => {
          runs++
          await release.promise
          return 'done'
        }),
    })
    await h.host.sync()
    const reply = call(h, `${ID}.greet`)
    await vi.waitFor(() => expect(runs).toBe(1))
    h.list = listed({ version: '0.2.0', installed_at_ms: 999 })
    // Not awaited yet: the update may wait for the call.
    const updated = h.host.sync()
    await flush(60)
    release.open()
    const answer = await reply
    expect(answer.error).toBeUndefined()
    expect(answer.result).toBe('done')
    await updated
    await vi.waitFor(() => expect(h.realms[0].channel.remove).toHaveBeenCalled())
    await flush(60)
    expect(runs).toBe(1)
  })

  // A call waiting for a drain holds nothing: it takes the document only when
  // it is handed to the new record. The live bridge takes its own hold before
  // `serve`; this is the host's own path.
  it("lets the old command keep reaching the document while a mutating call waits for the new version", async () => {
    const release = gate()
    let realms = 0
    let runs = 0
    h = harness({
      list: listed(),
      main: (hew) => {
        const realm = realms++
        hew.commands.handle('greet', async () => {
          runs++
          await release.promise
          await hew.api.query.scene({})
          return 'done'
        })
        hew.commands.handle('tag', () => ({ realm }))
      },
    })
    await h.host.sync()
    let old: Reply | undefined
    void call(h, `${ID}.greet`).then((r) => (old = r))
    await vi.waitFor(() => expect(runs).toBe(1))
    h.list = listed(UPDATE)
    void h.host.sync()
    await flush(60)
    let waiting: Reply | undefined
    void call(h, `${ID}.tag`).then((r) => (waiting = r))
    await flush(60)
    expect(waiting).toBeUndefined()
    expect(h.scene.compounds).toEqual([])
    expect(getBusy()).toBeNull()
    release.open()
    // Well inside either command's limit: nothing here may run out of time.
    await vi.waitFor(() => expect(old?.result).toBe('done'))
    await vi.waitFor(() => expect(waiting?.result).toEqual({ realm: 1 }))
    expect(h.scene.compound_begin).toHaveBeenCalledTimes(1)
    expect(h.scene.compound_end).toHaveBeenCalledTimes(1)
    expect(getBusy()).toBeNull()
  })

  /** `greet` running in the old version, and `peek` called while it drains:
   *  `was` and `now` are what each version declares of `peek`. */
  async function waitingForNew(was: Record<string, unknown>, now: Record<string, unknown>, params: unknown = {}) {
    const release = gate()
    let realms = 0
    let runs = 0
    const newRuns: unknown[] = []
    const decls = (peek: Record<string, unknown>) => ({
      contributes: {
        commands: [
          { id: 'greet', class: 'read_only', summary: 'Greets.' },
          { id: 'peek', class: 'read_only', summary: 'Peeks.', ...peek },
        ],
      },
    })
    h = harness({
      list: listed({}, decls(was)),
      main: (hew) => {
        const realm = realms++
        hew.commands.handle('greet', async () => {
          runs++
          await release.promise
          return 'done'
        })
        hew.commands.handle('peek', (p) => {
          if (realm > 0) newRuns.push(p)
          return { realm }
        })
      },
    })
    await h.host.sync()
    void call(h, `${ID}.greet`)
    await vi.waitFor(() => expect(runs).toBe(1))
    h.list = listed(UPDATE, decls(now))
    void h.host.sync()
    await flush(60)
    let reply: Reply | undefined
    void call(h, `${ID}.peek`, params).then((r) => (reply = r))
    await flush(60)
    expect(reply).toBeUndefined()
    release.open()
    await vi.waitFor(() => expect(reply).toBeDefined())
    return { reply: reply!, newRuns }
  }

  const refusedUnrun = (c: { reply: Reply; newRuns: unknown[] }) => {
    expect(c.reply.error?.data?.refusal).toBe('plugin_unavailable')
    expect(c.newRuns).toEqual([])
    expect(h.scene.compounds).toEqual([])
  }

  for (const [was, now] of [
    ['read_only', 'mutating'],
    ['mutating', 'read_only'],
  ] as const) {
    it(`does not hand a waiting call to a command that was ${was} and is now ${now}`, async () => {
      refusedUnrun(await waitingForNew({ class: was }, { class: now }))
    })
  }

  const NEEDS_N = { params: { type: 'object', properties: { n: { type: 'integer' } }, required: ['n'], additionalProperties: false } }

  for (const [what, params] of [
    ['lack a property the new schema requires', {}],
    ['have a type the new schema does not take', { n: 'one' }],
  ] as const) {
    it(`does not hand a waiting call to the new version when its params ${what}`, async () => {
      refusedUnrun(await waitingForNew({}, NEEDS_N, params))
    })
  }

  it('hands a waiting call to the new version when its params pass the new schema', async () => {
    const c = await waitingForNew({}, NEEDS_N, { n: 1 })
    expect(c.reply.result).toEqual({ realm: 1 })
    expect(c.newRuns).toEqual([{ n: 1 }])
  })

  for (const [was, now, answersAfter] of [
    [30_000, 2_000, null],
    [2_000, 10_000, 5_000],
  ] as const) {
    it(`gives a waiting call the new version's limit of ${now} ms, not the ${was} ms it was made under`, async () => {
      vi.useFakeTimers()
      try {
        const release = gate()
        let realms = 0
        const decls = (limit: number) => ({
          contributes: {
            commands: [
              { id: 'greet', class: 'read_only', summary: 'Greets.' },
              { id: 'peek', class: 'read_only', summary: 'Peeks.', timeout_ms: limit },
            ],
          },
        })
        h = harness({
          list: listed({}, decls(was)),
          main: (hew) => {
            const realm = realms++
            hew.commands.handle('greet', async () => {
              await release.promise
              return 'done'
            })
            hew.commands.handle('peek', () => new Promise((resolve) => {
              if (realm > 0 && answersAfter !== null) setTimeout(() => resolve('new'), answersAfter)
            }))
          },
        })
        await h.host.sync()
        void call(h, `${ID}.greet`)
        await vi.advanceTimersByTimeAsync(10)
        h.list = listed(UPDATE, decls(now))
        void h.host.sync()
        await vi.advanceTimersByTimeAsync(100)
        let reply: Reply | undefined
        void call(h, `${ID}.peek`).then((r) => (reply = r))
        await vi.advanceTimersByTimeAsync(10)
        release.open()
        await vi.advanceTimersByTimeAsync(100)
        expect(reply).toBeUndefined()
        await vi.advanceTimersByTimeAsync(answersAfter ?? now)
        if (answersAfter === null) expect(reply?.error?.data?.reason).toBe('timeout')
        else expect(reply?.result).toBe('new')
      } finally {
        vi.useRealTimers()
      }
    })
  }

  // One toast for a timed-out drain while anything the person clicked is open.
  const UPDATED_TOAST = 'Hello was updated before this finished. Try it again.'
  const clickRows = (limit: number, inst: Partial<Installed> = {}): Listed[] => [
    actionRow(ID, inst, {
      contributes: {
        commands: [
          { id: 'greet', class: 'read_only', summary: 'Greets.', timeout_ms: 2_000 },
          { id: 'peek', class: 'read_only', summary: 'Peeks.', timeout_ms: limit },
          { id: 'nod', class: 'read_only', summary: 'Nods.', timeout_ms: limit },
        ],
        actions: [
          { id: 'look', label: 'Look', command: 'peek' },
          { id: 'nod', label: 'Nod', command: 'nod' },
        ],
      },
    }),
  ]
  const neverAnswers = (hew: Hew) => {
    for (const command of ['greet', 'peek', 'nod']) hew.commands.handle(command, () => new Promise(() => {}))
  }

  /** `look` and `nod` clicked and running, with `limit` to answer in. */
  async function clicked(limit: number, inst: Partial<Installed> = {}, opts: Partial<HarnessOpts> = {}) {
    h = harness({ list: clickRows(limit, inst), main: neverAnswers, ...opts })
    await h.host.sync()
    const outcomes = [h.host.runAction(ID, 'look', whenAt())]
    await vi.advanceTimersByTimeAsync(10)
    outcomes.push(h.host.runAction(ID, 'nod', whenAt()))
    await vi.advanceTimersByTimeAsync(10)
    expect(sent(h, 0, 'forward')).toHaveLength(2)
    return outcomes
  }

  async function timedOutDrain(limit: number) {
    const outcomes = await clicked(limit)
    const socket = call(h, `${ID}.greet`)
    await vi.advanceTimersByTimeAsync(10)
    h.list = clickRows(limit, UPDATE)
    void h.host.sync()
    await vi.advanceTimersByTimeAsync(100)
    expect(h.realms[0].channel.remove).not.toHaveBeenCalled()
    await vi.advanceTimersByTimeAsync(2_100)
    expect(h.realms[0].channel.remove).toHaveBeenCalled()
    await socket
    await Promise.all(outcomes)
  }

  it('tells the person once when a drain times out on a call they did not click, with clicked actions still open', async () => {
    vi.useFakeTimers()
    try {
      await timedOutDrain(30_000)
      expect(h.toasts).toEqual([UPDATED_TOAST])
    } finally {
      vi.useRealTimers()
    }
  })

  it('tells the person once, not once for each, when several clicked actions run out of a drain together', async () => {
    vi.useFakeTimers()
    try {
      await timedOutDrain(2_000)
      expect(h.toasts).toEqual([UPDATED_TOAST])
    } finally {
      vi.useRealTimers()
    }
  })

  for (const [what, inst, opts, act] of [
    ['the person asks for a reload', {}, {}, () => h.host.reload(ID)],
    [
      'the person asks for a reload during a drain',
      {},
      {},
      async () => {
        h.list = clickRows(30_000, UPDATE)
        void h.host.sync()
        await vi.advanceTimersByTimeAsync(100)
        await h.host.reload(ID)
      },
    ],
    [
      'a developer folder is refreshed',
      { source: { kind: 'dir', path: '/dev/hello' } as never },
      { devMode: async () => true },
      () => ((h.list = clickRows(30_000, { ...UPDATE, source: { kind: 'dir', path: '/dev/hello' } as never })), h.host.sync()),
    ],
  ] as const) {
    it(`says nothing about clicked actions that end when ${what}`, async () => {
      vi.useFakeTimers()
      try {
        const outcomes = await clicked(30_000, inst, opts)
        void act()
        await vi.advanceTimersByTimeAsync(200)
        expect(h.realms[0].channel.remove).toHaveBeenCalled()
        await Promise.all(outcomes)
        expect(h.toasts).toEqual([])
      } finally {
        vi.useRealTimers()
      }
    })
  }

  // A click made during a drain was handed to neither version when the new
  // one cannot take it: the person is told, not left with nothing.
  for (const cls of ['read_only', 'mutating'] as const) {
    it(`tells the person when the new version has no command for the ${cls} action they clicked during the drain`, async () => {
      const release = gate()
      let runs = 0
      const ran: string[] = []
      const rows = (inst: Partial<Installed>, withNod: boolean): Listed[] => [
        actionRow(ID, inst, {
          contributes: {
            commands: [
              { id: 'greet', class: 'read_only', summary: 'Greets.' },
              ...(withNod ? [{ id: 'nod', class: cls, summary: 'Nods.' }] : []),
            ],
            actions: withNod ? [{ id: 'nod', label: 'Nod', command: 'nod' }] : [],
          },
        }),
      ]
      h = harness({
        list: rows({}, true),
        main: (hew) => {
          hew.commands.handle('greet', async () => {
            runs++
            await release.promise
            return 'done'
          })
          hew.commands.handle('nod', () => void ran.push('nod'))
        },
      })
      await h.host.sync()
      void call(h, `${ID}.greet`)
      await vi.waitFor(() => expect(runs).toBe(1))
      h.list = rows(UPDATE, false)
      void h.host.sync()
      await flush(60)
      const outcome = h.host.runAction(ID, 'nod', whenAt())
      await flush(60)
      release.open()
      expect(await outcome).toBe('failed')
      expect(ran).toEqual([])
      await flush(60)
      expect(h.toasts).toHaveLength(1)
      expect(h.toasts[0]).toContain('Hello')
    })
  }

  // The live bridge takes the document before the host sees the call, so a
  // socket call that writes holds it through the drain: the old command then
  // waits out its time limit, and the call is served by the new version.
  it('serves a socket call that writes by the new version, once, after the old command it holds the document from runs out', async () => {
    vi.useFakeTimers()
    shell.on = true
    let uninstall = (): void => {}
    try {
      const release = gate()
      const rows = (inst: Partial<Installed> = {}): Listed[] => [
        actionRow(ID, inst, {
          contributes: {
            commands: [
              { id: 'greet', class: 'read_only', summary: 'Greets.', timeout_ms: 2_000 },
              { id: 'tag', class: 'mutating', summary: 'Adds a tag.' },
            ],
            actions: [{ id: 'look', label: 'Look', command: 'greet' }],
          },
        }),
      ]
      let realms = 0
      const tagged: number[] = []
      let read = false
      h = harness({
        list: rows(),
        main: (hew) => {
          const realm = realms++
          hew.commands.handle('greet', async () => {
            await release.promise
            await hew.api.query.scene({})
            read = true
            return 'done'
          })
          hew.commands.handle('tag', () => {
            tagged.push(realm)
            return { realm }
          })
        },
      })
      await h.host.sync()
      setForwardRouter(h.host)
      uninstall = installLiveBridge(h.bridge)
      await vi.waitFor(() => expect(shell.listeners.has('hew://api-frame')).toBe(true))
      const old = h.host.runAction(ID, 'look', whenAt())
      await vi.advanceTimersByTimeAsync(10)
      h.list = rows(UPDATE)
      void h.host.sync()
      await vi.advanceTimersByTimeAsync(100)
      shell.listeners.get('hew://api-connection-open')!({ payload: { connId: 1 } })
      shell.listeners.get('hew://api-frame')!({ payload: { connId: 1, frame: JSON.stringify({ jsonrpc: '2.0', id: 5, method: `${ID}.tag`, params: {} }) } })
      await vi.advanceTimersByTimeAsync(10)
      const replies = (): Reply[] => shell.emitted.filter(([e]) => e === 'hew://api-reply').map(([, p]) => JSON.parse((p as { frame: string }).frame) as Reply)
      // Held, with the notice that offers Cancel, while the old command runs.
      expect(h.scene.compounds).toHaveLength(1)
      expect(getBusy()?.plugin).toBe(ID)
      expect(getBusy()?.cancel).toBeTypeOf('function')
      release.open()
      await vi.advanceTimersByTimeAsync(500)
      expect(read).toBe(false)
      expect(replies()).toEqual([])
      await vi.advanceTimersByTimeAsync(2_000)
      await old
      await vi.advanceTimersByTimeAsync(100)
      expect(h.toasts).toEqual([UPDATED_TOAST])
      expect(h.scene.states.map(([, state]) => state)).not.toContain('crashed')
      expect(replies()).toEqual([expect.objectContaining({ result: { realm: 1 } })])
      expect(tagged).toEqual([1])
      expect(h.scene.compound_begin).toHaveBeenCalledTimes(1)
      expect(h.scene.compound_end).toHaveBeenCalledTimes(1)
      expect(h.scene.compound_abort).not.toHaveBeenCalled()
      expect(getBusy()).toBeNull()
      // And nothing runs again later.
      await vi.advanceTimersByTimeAsync(60_000)
      expect(tagged).toEqual([1])
      expect(replies()).toHaveLength(1)
    } finally {
      uninstall()
      setForwardRouter(null)
      shell.on = false
      vi.useRealTimers()
    }
  })
})
