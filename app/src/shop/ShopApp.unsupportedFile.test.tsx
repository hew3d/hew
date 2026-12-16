/**
 * Round 3, W3 (Shop Mode): the Open picker's unsupported-kind toast is the
 * ledger refusal unsupported_file_type, so Shop passes its code too: the
 * toast text stays "Hew cannot open this kind of file." and the log line
 * reads "[UnsupportedFileType] Hew cannot open this kind of file.".
 *
 * Specs written ahead of the implementation; the log assertion fails on
 * 47e1477d. The mock scaffolding is copied from ShopApp.test.tsx.
 */
import { render, screen, fireEvent, waitFor, act, within } from '@testing-library/react'
import { describe, expect, it, vi, beforeEach, afterEach } from 'vitest'
import { objectBoundsFromMesh, partFrameFromMesh } from '../test/meshBounds'

/** Sets `window.innerWidth`/`innerHeight` (jsdom's own are read-only own
 *  properties, not plain assignable fields) — matches `orientation.test.ts`'s
 *  own stubbing helper. Callers that need `useShopOrientation` to react to a
 *  size change AFTER mount (not just at it) still need to dispatch a
 *  `resize` event themselves; this alone only affects what a FRESH mount
 *  reads. */
function stubWindowSize(widthPx: number, heightPx: number): void {
  Object.defineProperty(window, 'innerWidth', { configurable: true, value: widthPx })
  Object.defineProperty(window, 'innerHeight', { configurable: true, value: heightPx })
}

/** Mutable per-test document content (top-level objects + their meshes) —
 *  plain object rather than vi.fn() mocks, since PartsSheet.tsx recomputes
 *  its sections on every render and a `mockReturnValueOnce` would only
 *  satisfy the first of several calls. Reset in `beforeEach`, so a test
 *  that wants a populated document just assigns into it directly. */
let fixture: {
  objects: bigint[]
  objectMesh: Record<string, Float32Array>
  objectName: Record<string, string>
  /** `{id: [tagPath, ...]}` — read by `node_tags` below. Empty by default
   *  (`beforeEach`); a test that wants a tagged section assigns into it. */
  nodeTags: Record<string, string[]>
}

/** A minimal fake of the wasm-bound `CameraState` getter object
 *  `Scene.camera_state()` returns — `applyOpenedBytes`'s saved-camera branch
 *  reads every one of these getters, then calls `.free()`. Only task 4b's
 *  own recents-thumbnail test (`mockScene.camera_state.mockReturnValueOnce`)
 *  ever needs a real one; every other test leaves the default `undefined`
 *  ("no saved camera") alone. */
function makeFakeCameraState() {
  return {
    projection: () => 'perspective' as const,
    fov_deg: () => 35,
    parallel_height: () => 4,
    eye_x: () => 1, eye_y: () => 2, eye_z: () => 3,
    target_x: () => 0, target_y: () => 0, target_z: () => 0,
    up_x: () => 0, up_y: () => 0, up_z: () => 1,
    free: vi.fn(),
  }
}

/** A minimal fake of the wasm-bound `ResolvedSceneJs` `Scene.resolve_scene()`
 *  returns (docs/design/scenes.md §3.1) — every getter defaults to "not
 *  captured" (mirrors a Scene with nothing checked), so a bare
 *  `resolve_scene` call is a no-op until a test overrides specific fields.
 *  `free()` is a spy so tests can assert it's always released. */
function makeFakeResolvedScene(overrides: {
  cameraJson?: string
  hiddenObjectIds?: bigint[]
  hiddenInstanceIds?: bigint[]
  hiddenTagPaths?: string[]
  hiddenNodeKinds?: number[]
  hiddenNodeIds?: bigint[]
  hasHiddenTags?: boolean
  hasHiddenNodes?: boolean
  sectionJson?: string
  hasSection?: boolean
} = {}) {
  const hasHidden = (overrides.hasHiddenTags ?? false) || (overrides.hasHiddenNodes ?? false)
  return {
    camera_json: () => overrides.cameraJson,
    display_json: () => undefined as string | undefined,
    has_hidden: () => hasHidden,
    has_hidden_nodes: () => overrides.hasHiddenNodes ?? false,
    has_hidden_tags: () => overrides.hasHiddenTags ?? false,
    has_section: () => overrides.hasSection ?? false,
    hidden_instance_ids: () => new BigUint64Array(overrides.hiddenInstanceIds ?? []),
    hidden_node_ids: () => new BigUint64Array(overrides.hiddenNodeIds ?? []),
    hidden_node_kinds: () => new Uint8Array(overrides.hiddenNodeKinds ?? []),
    hidden_object_ids: () => new BigUint64Array(overrides.hiddenObjectIds ?? []),
    hidden_tag_paths: () => overrides.hiddenTagPaths ?? [],
    section_json: () => overrides.sectionJson,
    free: vi.fn(),
  }
}

const mockScene = {
  object_ids: () => new BigUint64Array(fixture.objects),
  group_ids: () => new BigUint64Array(),
  instance_ids: () => new BigUint64Array(),
  sketch_ids: () => new BigUint64Array(),
  top_level_nodes: (): { kind: string; id: bigint }[] => fixture.objects.map((id) => ({ kind: 'object', id })),
  group_members: (): { kind: string; id: bigint }[] => [],
  object_name: (id: bigint) => fixture.objectName[String(id)],
  group_name: () => undefined as string | undefined,
  instance_name: () => undefined as string | undefined,
  instance_def: () => undefined as bigint | undefined,
  component_name: () => undefined as string | undefined,
  node_tags: (_kind: number, id: bigint) => fixture.nodeTags[String(id)] ?? [],
  object_mesh: (id: bigint) => ({
    positions: () => fixture.objectMesh[String(id)] ?? new Float32Array([0, 0, 0, 1, 1, 1]),
    free: () => {},
  }),
  object_bounds: objectBoundsFromMesh((id: bigint) => ({
    positions: () => fixture.objectMesh[String(id)] ?? new Float32Array([0, 0, 0, 1, 1, 1]),
    free: () => {},
  })),
  part_frame_json: partFrameFromMesh((id: bigint) => ({
    positions: () => fixture.objectMesh[String(id)] ?? new Float32Array([0, 0, 0, 1, 1, 1]),
    free: () => {},
  })),
  instance_pose: () => undefined as Float64Array | undefined,
  instance_expanded_members: () => new BigUint64Array(),
  instance_expanded_local_poses: () => new Float64Array(),
  instance_expanded_shown: () => new Uint8Array(),
  load: vi.fn(),
  // vi.fn() (not a plain closure) — task 4b's own saved-camera recents-
  // thumbnail test overrides this via `mockReturnValueOnce`; every other
  // test leaves it at the default `undefined` ("no saved camera", the
  // common case every other open-a-document test exercises).
  camera_state: vi.fn((): ReturnType<typeof makeFakeCameraState> | undefined => undefined),
  set_hidden: vi.fn(),
  // Round-3 playtest finding 2's root-cause fix (`applyOpenedBytes` — every
  // open re-issues this, since `Scene.load` itself resets the kernel's
  // inference state, silently re-enabling axis snapping otherwise).
  set_axes_snappable: vi.fn(),
  // The bus mirror of the in-context entries (`ShopApp`).
  set_ui_context: vi.fn(),
  // Registry accessors the seed fix (documentLoad.ts's
  // seedHiddenKeysFromRegistry/seedHiddenTagPathsFromRegistry) reads on
  // every open — vi.fn() (not plain closures) so individual tests can
  // override the return value for one open via mockReturnValueOnce;
  // default is an empty document, nothing seeded as hidden.
  user_hidden_kinds: vi.fn(() => new Uint8Array()),
  user_hidden_ids: vi.fn(() => new BigUint64Array()),
  tag_meta_paths: vi.fn(() => [] as string[]),
  tag_meta_hidden: vi.fn(() => new Uint8Array()),
  // Scenes (docs/design/scenes.md §6) — read-only in Shop Mode. Defaults to
  // "no Scenes, no persisted section plane" so every EXISTING test (none of
  // which know about Scenes) is unaffected; the dedicated "Scenes" describe
  // block below overrides these per test via mockReturnValueOnce/mockReturnValue.
  scenes_json: vi.fn(() => '[]'),
  section_plane_json: vi.fn((): string | undefined => undefined),
  resolve_scene: vi.fn((_sid: bigint) => makeFakeResolvedScene()),
  scene_drift: vi.fn(() => '{}'),
  // The lifecycle note a running plugin host is told after an open.
  note_document_event: vi.fn(),
}

/** What the plugin-host tests steer: the loader root `ShopApp` reaches the
 *  host through, and whether the Plugins switch is on. */
const pluginHostControl = vi.hoisted(() => ({
  load: null as (() => Promise<(opts: unknown) => () => void>) | null,
  enabled: false,
  gateOff: false,
}))
vi.mock('../preview/loaderRoots', () => ({
  get loadPluginHost() {
    return pluginHostControl.load
  },
  ProbeRoot: null,
  shopPluginManager: null,
}))
vi.mock('../preview', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../preview')>()
  return {
    ...actual,
    loaderEnabled: () => pluginHostControl.enabled,
    // Asked when Shop takes the contributions, not once at import.
    behaviorEnabled: (id: string) =>
      id === 'plugin-contributions' ? pluginHostControl.enabled && !pluginHostControl.gateOff : actual.behaviorEnabled(id),
  }
})
vi.mock('../api/eventPump', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../api/eventPump')>()),
  pumpEvents: vi.fn(),
}))

vi.mock('../wasm/loader', () => ({
  loadKernel: vi.fn(() =>
    Promise.resolve({
      version: () => '0.1.0-test',
      newScene: () => mockScene,
    }),
  ),
}))

vi.mock('../viewport/Viewport', () => ({
  default: vi.fn(() => null),
}))

// isArQuickLookCandidate's real UA/touch-point detection is arQuickLook.test.ts's
// job (it needs a real jsdom navigator to matrix-test) — here it's a plain
// vi.fn() so each "View in AR" test controls whether the button exists
// without faking a whole User-Agent string. launchArQuickLook is mocked too,
// so these tests assert ShopApp calls it correctly rather than exercising its
// real Blob/anchor mechanics (also arQuickLook.test.ts's job).
vi.mock('./arQuickLook', () => ({
  isArQuickLookCandidate: vi.fn(() => false),
  launchArQuickLook: vi.fn(),
}))

import { ShopApp, LONG_PRESS_MS, RECENT_THUMB_SIZE_PX } from './ShopApp'
import Viewport from '../viewport/Viewport'
import { makeFileHost, UnsupportedFileError } from '../io/fileHost'
import * as LogStore from '../log/LogStore'
import { listRecents, recordRecent } from '../io/recents'
import { isArQuickLookCandidate, launchArQuickLook } from './arQuickLook'
import { setLengthUnit } from '../settings/units'
import { setThemeSetting } from '../settings/theme'
import { getSceneTransitions, SCENE_TRANSITION_MS } from '../settings/sceneTransitions'
import { HINT_STORAGE_KEYS } from './hints'
import { loadKernel } from '../wasm/loader'
import { pumpEvents } from '../api/eventPump'
import { createContributionStore, type ContributionStore } from '../plugins/contributionStore'
import { hostToast } from '../plugins/pluginToast'
import { createPluginUi } from '../plugins/pluginUi'
import type { NodeRef } from '../panels/treeModel'
import type { Snap } from '../tools/types'

vi.mock('../io/fileHost', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../io/fileHost')>()
  return { ...actual, makeFileHost: vi.fn(actual.makeFileHost) }
})

// jsdom has no real indexedDB, so io/recents.ts's own guards would silently
// no-op every call anyway — mocked explicitly instead so tests can assert
// ShopApp actually calls recordRecent/listRecents at the right seams (real
// IndexedDB round-tripping is io/recents.test.ts's job, not this file's).
vi.mock('../io/recents', () => ({
  listRecents: vi.fn(async () => []),
  recordRecent: vi.fn(async () => undefined),
}))

/** The imperative surface ShopApp calls on the (real) Viewport's `apiRef` —
 *  a plain object of spies, the same "populate apiRef.current manually"
 *  pattern App.test.tsx uses against its own mocked Viewport. */
function makeViewportApiStub() {
  return {
    setHidden: vi.fn(),
    notifyLoaded: vi.fn(),
    zoomExtents: vi.fn(),
    zoomToWorldBounds: vi.fn(),
    applyCameraState: vi.fn(),
    cancelPendingRescale: vi.fn(),
    // Finding 5 (snap hysteresis) — called once per tap release
    // (`handleWrapperPointerUp`); every test that fires a pointerup on the
    // viewport wrapper exercises this, so it needs a real stub or those
    // tests throw on the un-mocked call.
    clearSnapHold: vi.fn(),
    exportUsdz: vi.fn(async (): Promise<Uint8Array | null> => new Uint8Array([1, 2, 3])),
    // Gesture hint (a)'s dot re-projection (`ShopApp.tsx`'s `hintDotScreen`
    // memo) — a fixed, off-screen-free stub so tests that open a document
    // with a target part don't crash rendering `HintOverlay`; hints.ts's own
    // tests cover the engine's state machine and HintOverlay.test.tsx
    // covers what each hint variant renders — this file only needs
    // rendering not to crash.
    worldToScreen: vi.fn(() => ({ x: 100, y: 100, behind: false })),
    // Playtest finding 4's thumbnail capture (applyOpenedBytes) — a 0×0
    // frame so `buildRecentThumbnail` returns null (no thumbnail recorded)
    // rather than every existing test needing to know about this at all;
    // the dedicated "recents thumbnails" describe block below overrides it.
    captureFrame: vi.fn(() => ({ width: 0, height: 0, pixels: new Uint8Array(0) })),
    // Playtest finding 12 (Views sheet).
    setStandardView: vi.fn(),
    toggleProjection: vi.fn(),
    getProjection: vi.fn(() => 'perspective' as const),
    // Scenes (docs/design/scenes.md §6) — activation's own renderer/camera
    // calls. `tweenCameraState` invokes its `onDone` synchronously (no real
    // animation frame in jsdom) so `refreshSceneDrift` runs deterministically
    // within the same test tick.
    setSectionPlane: vi.fn(),
    getCameraState: vi.fn(() => ({
      projection: 'perspective' as const, fovDeg: 45, eye: [1, 2, 3] as [number, number, number],
      target: [0, 0, 0] as [number, number, number], up: [0, 0, 1] as [number, number, number],
    })),
    tweenCameraState: vi.fn((_cam: unknown, _ms: number, onDone?: () => void) => onDone?.()),
    cancelCameraTween: vi.fn(),
  }
}

/** The props ShopApp most recently passed to the mocked Viewport. */
function latestViewportProps(): {
  activeTool?: string
  selectedIds?: NodeRef[]
  onSelect?: (node: NodeRef | null, additive: boolean) => void
  onSelectSnap?: (snap: Snap | null) => void
  onIsolateRequest?: (node: NodeRef) => void
  onInternalToolChange?: (name: string) => void
  onEnterContext?: (node: NodeRef) => void
  onExitContext?: () => void
  onTapeMeasurePoints?: (points: readonly [number, number, number][]) => void
  onProjectionChange?: (projection: 'perspective' | 'parallel') => void
  onCameraSettled?: () => void
  apiRef?: { current: ReturnType<typeof makeViewportApiStub> | null }
  background?: string
  showGrid?: boolean
  showAxes?: boolean
  readOnly?: boolean
} {
  const calls = vi.mocked(Viewport).mock.calls
  return calls[calls.length - 1][0] as never
}

async function renderAndLoad() {
  render(<ShopApp />)
  await waitFor(() => screen.getByRole('button', { name: /^open a model…$/i }))
}

const ORIGINAL_WINDOW_WIDTH = window.innerWidth
const ORIGINAL_WINDOW_HEIGHT = window.innerHeight

beforeEach(() => {
  vi.clearAllMocks()
  localStorage.clear()
  fixture = { objects: [], objectMesh: {}, objectName: {}, nodeTags: {} }
  // clearAllMocks() only resets calls/results, not a mockReturnValue an
  // earlier test set — pin this explicitly every test so "View in AR"
  // visibility never bleeds across tests regardless of run order.
  vi.mocked(isArQuickLookCandidate).mockReturnValue(false)
  // Portrait by default (module doc) — the "landscape orientation" describe
  // block re-stubs this for its own tests, each of which renders its own
  // fresh ShopApp AFTER doing so.
  stubWindowSize(390, 844)
})

afterEach(() => {
  stubWindowSize(ORIGINAL_WINDOW_WIDTH, ORIGINAL_WINDOW_HEIGHT)
})


describe('ShopApp: unsupported file kind', () => {
  it('Open of an unsupported kind toasts and logs UnsupportedFileType', async () => {
    LogStore.clear()
    const host = { openAny: vi.fn(async () => { throw new UnsupportedFileError('x.txt') }) }
    vi.mocked(makeFileHost).mockReturnValue(host as never)
    await renderAndLoad()
    fireEvent.click(screen.getByRole('button', { name: /^open a model…$/i }))
    expect(await screen.findByText('Hew cannot open this kind of file.')).toBeInTheDocument()
    expect(LogStore.getEntries().map((e) => e.message)).toContain('[UnsupportedFileType] Hew cannot open this kind of file.')
    expect(mockScene.load).not.toHaveBeenCalled()
  })

  it.each([
    ['portrait', 390, 844],
    ['landscape', 844, 390],
  ])('wraps a failure toast inside the screen (%s)', async (_, width, height) => {
    stubWindowSize(width, height)
    const host = { openAny: vi.fn(async () => { throw new UnsupportedFileError('x.txt') }) }
    vi.mocked(makeFileHost).mockReturnValue(host as never)
    await renderAndLoad()
    fireEvent.click(screen.getByRole('button', { name: /^open a model…$/i }))
    const toast = await screen.findByText('Hew cannot open this kind of file.')
    expect(toast.style.whiteSpace).toBe('normal')
    expect(toast.style.overflowWrap).toBe('anywhere')
    expect(toast.style.width).toBe('max-content')
    expect(toast.style.boxSizing).toBe('border-box')
  })
})
