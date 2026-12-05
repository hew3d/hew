/**
 * The envelopes the three callers of the after-mutation refresh are held to
 * (`liveBridge.ts` `dispatchFrameNow` and `handleFrame`, and
 * `hostCore.ts`): a `hew.doc.transact` made only of commands the registry
 * declares pure reads refreshes nothing; any other command in it refreshes
 * as before. Shared so the three cannot be held to different lists.
 */

import type { Mock } from 'vitest'

export interface EnvelopeCase {
  name: string
  methods: string[]
}

/** Every command in each of these is declared a pure read. */
export const ALL_PURE_READ: EnvelopeCase[] = [
  { name: 'one query', methods: ['hew.query.scene'] },
  {
    name: 'reads from several namespaces',
    methods: [
      'hew.query.entity',
      'hew.compute.measure',
      'hew.selection.get',
      'hew.view.hidden',
      'hew.attr.get',
      'hew.doc.health',
      'hew.scenes.list',
      'hew.geo.get',
      'hew.library.list',
      'hew.sketch.units',
      'hew.solid.imprints',
    ],
  },
]

/** Commands that do not write the model, or not through undo history, and
 * still change something the window shows or owns. */
const EFFECTS = [
  'hew.selection.set',
  'hew.selection.clear',
  'hew.view.hide',
  'hew.view.show',
  'hew.view.show_all',
  'hew.view.isolate',
  'hew.view.clear_isolation',
  'hew.view.zoom_to',
  'hew.library.save',
  'hew.library.remove',
  'hew.library.update_meta',
  'hew.event.subscribe',
  'hew.event.unsubscribe',
]

/** Each of these holds at least one command that is not a pure read. */
export const NOT_ALL_PURE_READ: EnvelopeCase[] = [
  ...EFFECTS.map((m) => ({ name: `a read then ${m}`, methods: ['hew.query.scene', m] })),
  { name: 'hew.selection.set then a read', methods: ['hew.selection.set', 'hew.query.scene'] },
  { name: 'hew.view.hide between reads', methods: ['hew.query.scene', 'hew.view.hide', 'hew.attr.get'] },
  { name: 'a read then a model write', methods: ['hew.query.scene', 'hew.solid.extrude'] },
  // Purity is declared per command, never read off a name.
  { name: 'a command nothing declares, under a read-like name', methods: ['hew.query.scene', 'hew.query.not_declared'] },
]

export function transactFrame(methods: string[], dryRun: boolean, id = 4): string {
  return JSON.stringify({
    jsonrpc: '2.0',
    id,
    method: 'hew.doc.transact',
    params: { commands: methods.map((method) => ({ method, params: {} })), ...(dryRun ? { dry_run: true } : {}) },
  })
}

/** What `Scene.api_dispatch` answers for a successful envelope, a dry run
 * tagged as one. */
export function transactAnswer(methods: string[], dryRun: boolean, id: unknown = 4): string {
  const reply = JSON.stringify({
    jsonrpc: '2.0',
    id,
    result: { label: 'x', results: methods.map(() => ({})), ...(dryRun ? { dry_run: true } : {}) },
  })
  return JSON.stringify(dryRun ? { reply, dry_run: true } : { reply })
}

/** How many times each part of the after-mutation refresh ran. */
export function refreshCounts(spies: Record<string, Mock<() => void>>): Record<string, number> {
  return Object.fromEntries(Object.entries(spies).map(([name, spy]) => [name, spy.mock.calls.length]))
}
