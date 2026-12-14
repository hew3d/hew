// @vitest-environment jsdom
/**
 * The harness's held command writes the busy store (docs lost-actions D6,
 * D7): the name it is given is what the notice shows, never the harness's
 * plugin id.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { getBusy, setBusy } from '../api/busyState'
import { installTestHarness, type HarnessDeps, type HewTestHarness } from './harness'

function fakeScene() {
  let next = 1
  const held: bigint[] = []
  return {
    busy: () => held.length > 0,
    unregister_plugin_commands: vi.fn(),
    register_plugin_commands: vi.fn(),
    api_plugin_connection_open: () => 1,
    api_dispatch: (_conn: number, frame: string) =>
      frame.includes('.hold') ? JSON.stringify({ pending: { token: next++ } }) : '{}',
    api_dispatch_in_forward: () => JSON.stringify({ pending: { token: next++ } }),
    api_complete_forward: vi.fn(),
    compound_begin: () => {
      const token = BigInt(100 + next++)
      held.push(token)
      return token
    },
    compound_end: () => void held.pop(),
    compound_abort: () => void held.pop(),
    take_pending_view_directives: () => '[]',
  }
}

describe('__hew_test.beginCompound and the busy store', () => {
  let uninstall: () => void
  let harness: HewTestHarness
  /** `name` is the optional second argument (D7). */
  const begin = (label: string, name?: string): number =>
    (harness.beginCompound as (label: string, name?: string) => number)(label, name)

  beforeEach(() => {
    setBusy(null)
    const scene = fakeScene()
    uninstall = installTestHarness({
      getScene: () => scene,
      getViewportApi: () => null,
      reconcile: () => {},
    } as unknown as HarnessDeps)
    harness = window.__hew_test!
  })
  afterEach(() => {
    uninstall()
    setBusy(null)
  })

  it('holds the label, and a null plugin name when none is given', () => {
    const token = begin('Cut list')
    expect(getBusy()).toMatchObject({ label: 'Cut list' })
    expect(getBusy()?.pluginName).toBeNull()
    harness.endCompound(token)
    expect(getBusy()).toBeNull()
  })

  it('holds the plugin name it is given', () => {
    const token = begin('Cut list', 'Parts Lists')
    expect(getBusy()).toMatchObject({ label: 'Cut list', pluginName: 'Parts Lists' })
    harness.abortCompound(token)
    expect(getBusy()).toBeNull()
  })

  it('never returns with the store empty: it sets it again, or fails', () => {
    begin('Outer')
    setBusy(null)
    try {
      begin('Inner')
    } catch {
      return // the assertion after the begin
    }
    expect(getBusy()).not.toBeNull()
  })
})
