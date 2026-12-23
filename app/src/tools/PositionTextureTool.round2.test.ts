/**
 * Review round 2, D14: Position Texture's own commit must not end its own
 * session. The app's commit hook re-tessellates and calls the tool's
 * onDocumentChanged synchronously, while the tool's own undoable write has
 * already moved the history generation. Own writes are not foreign writes.
 */
import { describe, it, expect, vi } from 'vitest'
import * as THREE from 'three'
import { PositionTextureTool } from './PositionTextureTool'
import type { Snap, Tool } from './types'
import type { Scene as WasmScene } from '../wasm/loader'
import type { Ray } from '../viewport/math'
import type { UvFrameComponents } from './uvFrameMath'

const MATERIAL_SENTINEL = BigInt('18446744073709551615')
const snap = (): Snap => ({ x: 0, y: 0, z: 0, kind: 'on-face' })
const rayAt = (x: number, y: number): Ray => ({ origin: [x, y, 5], direction: [0, 0, -1] })
const keyEvent = (key: string) => ({ key, preventDefault: () => { /* no-op */ } }) as unknown as KeyboardEvent
const ENDED_HINT = 'Position Texture ended because the model changed. Click the face to start again.'

function setup() {
  let gen = 0n
  const scene = {
    pick_face: vi.fn(() => ({ object: () => 3n, face: () => 4n, depth: () => 1, instance: () => undefined, free: vi.fn() })),
    face_material: vi.fn(() => ({ face: () => 9n, depth: () => 1, object_default: () => MATERIAL_SENTINEL, free: vi.fn() })),
    material_info: vi.fn(() => ({ has_texture: () => true, world_w: () => 1, world_h: () => 1, free: vi.fn() })),
    face_plane: vi.fn(() => new Float64Array([0, 0, 0, 0, 0, 1])),
    face_uv_frame: vi.fn(() => new Float64Array([])),
    face_default_uv_frame: vi.fn(() => new Float64Array([1, 0, 0, 0, 1, 0, 0, 0])),
    // The tool's own undoable write: it moves the history generation, as the kernel does.
    set_face_uv_frame: vi.fn(() => { gen += 1n }),
    face_boundary: vi.fn(() => new Float32Array([])),
    history_generation: vi.fn(() => gen),
    instance_pose: vi.fn(() => undefined),
    instance_expanded_members: vi.fn(() => BigUint64Array.from([])),
    instance_expanded_inherited: vi.fn(() => BigUint64Array.from([])),
  } as unknown as WasmScene
  const previewFaceUv = vi.fn()
  const onToast = vi.fn()
  const holder: { tool: PositionTextureTool | null } = { tool: null }
  // The app: onCommit re-tessellates and tells the active tool the document changed, synchronously.
  const onCommit = vi.fn(() => { (holder.tool as Tool).onDocumentChanged!() })
  const tool = new PositionTextureTool(scene, new THREE.Group(), previewFaceUv, onCommit, onToast, vi.fn())
  holder.tool = tool
  return { tool, scene, previewFaceUv, onCommit, onToast }
}

const drag = (tool: PositionTextureTool) => {
  tool.onPointerDown(snap(), rayAt(0, 0))
  tool.onPointerMove(snap(), rayAt(2, 0))
  tool.onPointerUp(snap(), rayAt(2, 0))
}
const lastFrame = (p: ReturnType<typeof vi.fn>) => p.mock.calls.at(-1)![2] as UvFrameComponents

describe('PositionTextureTool own commit (review D14)', () => {
  it('Enter: the committed preview stays in place and no ended hint shows', () => {
    const s = setup()
    drag(s.tool)
    const dragged = lastFrame(s.previewFaceUv)
    s.tool.onKey(keyEvent('Enter'))
    expect(s.scene.set_face_uv_frame).toHaveBeenCalledTimes(1)
    expect(s.onCommit).toHaveBeenCalledTimes(1)
    // No revert to the original frame after the commit.
    expect(lastFrame(s.previewFaceUv).u0).toBeCloseTo(dragged.u0)
    expect(lastFrame(s.previewFaceUv).v0).toBeCloseTo(dragged.v0)
    expect((s.tool as Tool).hoverHint!()).toBeNull()
    expect(s.onToast).not.toHaveBeenCalled()
  })

  it('a click away: the committed preview stays in place and no ended hint shows', () => {
    const s = setup()
    drag(s.tool)
    const dragged = lastFrame(s.previewFaceUv)
    ;(s.scene.pick_face as ReturnType<typeof vi.fn>).mockReturnValueOnce(undefined)
    s.tool.onPointerDown(snap(), rayAt(50, 50))
    expect(s.scene.set_face_uv_frame).toHaveBeenCalledTimes(1)
    expect(lastFrame(s.previewFaceUv).u0).toBeCloseTo(dragged.u0)
    expect(lastFrame(s.previewFaceUv).v0).toBeCloseTo(dragged.v0)
    expect((s.tool as Tool).hoverHint!()).toBeNull()
  })

  it('a foreign write after the commit still ends the next session (the guard is not dropped)', () => {
    const s = setup()
    drag(s.tool)
    s.tool.onKey(keyEvent('Enter'))
    // New session, then someone else writes.
    drag(s.tool)
    ;(s.scene.history_generation as ReturnType<typeof vi.fn>).mockReturnValue(999n)
    ;(s.tool as Tool).onDocumentChanged!()
    expect((s.tool as Tool).hoverHint!()).toBe(ENDED_HINT)
  })
})
