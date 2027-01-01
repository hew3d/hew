// @vitest-environment jsdom
//
// `isTauri` is resolved once from `window`, so this file forces it true
// before `liveBridge` loads, as liveBridge.test.ts does.

/**
 * A `hew.doc.transact` whose commands are all declared pure reads skips the
 * after-mutation refresh, with or without `dry_run`
 * (docs/agents/HEW_API.md §6), through both of the live bridge's dispatch
 * paths. The plugin host's path is held to the same envelopes in
 * `plugins/hostCore.test.ts`.
 */

import { beforeEach, describe, expect, it, vi, type Mock } from 'vitest'

vi.hoisted(() => {
  Object.defineProperty(window, '__TAURI_INTERNALS__', { value: {}, configurable: true })
})

type Handler = (event: { payload: unknown }) => void
const listeners = new Map<string, Handler>()
const listenMock = vi.fn((event: string, cb: Handler) => {
  listeners.set(event, cb)
  return Promise.resolve(vi.fn())
})
vi.mock('@tauri-apps/api/webviewWindow', () => ({
  getCurrentWebviewWindow: () => ({ listen: listenMock }),
}))
const emitMock = vi.fn(() => Promise.resolve())
vi.mock('@tauri-apps/api/event', () => ({ emit: emitMock }))

import { dispatchFrameNow, installLiveBridge, type LiveBridgeDeps } from './liveBridge'
import { setBusy } from './busyState'
import type { Scene } from '../wasm/loader'
import type { ViewportApi } from '../viewport/Viewport'
import { ALL_PURE_READ, NOT_ALL_PURE_READ, refreshCounts, transactAnswer, transactFrame } from '../test/pureReadCases'

function world(answer: string) {
  const scene = {
    api_connection_open: vi.fn(() => 7),
    api_connection_close: vi.fn(),
    api_dispatch: vi.fn(() => answer),
    api_complete_forward: vi.fn(),
    set_display_units: vi.fn(),
    set_ui_gesture_armed: vi.fn(),
    set_host_document_id: vi.fn(),
    // The registry's own answer: an envelope may mutate.
    api_method_mutates: vi.fn((m: string) => m === 'hew.doc.transact'),
    tag_meta_paths: vi.fn((): string[] => []),
    tag_meta_hidden: vi.fn(() => new Uint8Array()),
    user_hidden_kinds: vi.fn(() => new Uint8Array()),
    user_hidden_ids: vi.fn(() => new BigUint64Array()),
    take_pending_view_directives: vi.fn(() => '[]'),
    drain_events: vi.fn(() => '[]'),
    busy: vi.fn(() => false),
  }
  const spies = {
    refreshScene: vi.fn<() => void>(),
    reconcile: vi.fn<() => void>(),
    reconcileVisibility: vi.fn<() => void>(),
  }
  const viewport = { refreshScene: spies.refreshScene, hasArmedGesture: () => false }
  const deps: LiveBridgeDeps = {
    getScene: () => scene as unknown as Scene,
    getViewportApi: () => viewport as unknown as ViewportApi,
    reconcile: spies.reconcile,
    reconcileVisibility: spies.reconcileVisibility,
  }
  return { scene, deps, spies }
}

const NONE = { refreshScene: 0, reconcile: 0, reconcileVisibility: 0 }
const ONCE = { refreshScene: 1, reconcile: 0, reconcileVisibility: 1 }

type Run = (methods: string[], dryRun: boolean) => Promise<Record<string, Mock<() => void>>>

const viaDispatchFrameNow: Run = async (methods, dryRun) => {
  const w = world(transactAnswer(methods, dryRun))
  const reply = dispatchFrameNow(w.deps, w.scene as unknown as Scene, 7, transactFrame(methods, dryRun))
  expect(w.scene.api_dispatch).toHaveBeenCalledTimes(1)
  expect(reply).toContain('"results"')
  return w.spies
}

const viaHandleFrame: Run = async (methods, dryRun) => {
  const w = world(transactAnswer(methods, dryRun))
  listeners.clear()
  listenMock.mockClear()
  emitMock.mockClear()
  const uninstall = installLiveBridge(w.deps)
  await vi.waitFor(() => expect(listenMock.mock.calls.length).toBeGreaterThanOrEqual(3))
  listeners.get('hew://api-connection-open')!({ payload: { connId: 3 } })
  listeners.get('hew://api-frame')!({ payload: { connId: 3, frame: transactFrame(methods, dryRun) } })
  // The refresh runs in the same task as the reply, after it.
  await vi.waitFor(() => expect(emitMock).toHaveBeenCalledWith('hew://api-reply', expect.anything()))
  expect(w.scene.api_dispatch).toHaveBeenCalledTimes(1)
  uninstall()
  return w.spies
}

describe.each([
  ['dispatchFrameNow', viaDispatchFrameNow],
  ['handleFrame', viaHandleFrame],
])('the after-mutation refresh through %s', (_name, run) => {
  beforeEach(() => setBusy(null))

  describe.each([false, true])('dry_run %s', (dryRun) => {
    it.each(ALL_PURE_READ)('is skipped for an envelope of pure reads: $name', async ({ methods }) => {
      expect(refreshCounts(await run(methods, dryRun))).toEqual(NONE)
    })
  })

  it.each(NOT_ALL_PURE_READ)('runs for $name', async ({ methods }) => {
    expect(refreshCounts(await run(methods, false))).toEqual(ONCE)
  })

  // A rehearsal changes nothing whatever it holds.
  it.each(NOT_ALL_PURE_READ)('is skipped for a dry run of $name', async ({ methods }) => {
    expect(refreshCounts(await run(methods, true))).toEqual(NONE)
  })
})
