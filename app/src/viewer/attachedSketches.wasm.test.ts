/**
 * The read-only viewer draws no sketch that is attached to an Object's face
 * (`sketch_owner_object` set): neither its lines nor its region fills, in
 * shaded or x-ray, at the top level or under a placed component. Free
 * drawing (a loose line, a sketch on a plane) still draws. The app's
 * renderer (`appSceneEnv`) still draws the attached sketch.
 *
 * Built on the REAL compiled wasm kernel (`wasm_api`), the same kernel the
 * app uses: a box, an open line drawn across its top face the way the Line
 * tool commits it (`draft_begin_face`), and a loose line on the ground.
 */

import { readFile } from 'node:fs/promises'
import { resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import * as THREE from 'three'
import { beforeAll, describe, expect, it } from 'vitest'
import init, { Scene } from '../wasm/pkg/wasm_api.js'
import viewerInit, { Scene as ViewerScene } from '../wasm/pkg-viewer/wasm_viewer.js'
import type { ViewerKernelScene } from './kernel'
import { SceneRenderer, type SceneRendererEnv } from '../viewport/SceneRenderer'
import { appSceneEnv } from '../viewport/appSceneEnv'
import type { DrawKind } from '../viewport/drawKind'

const dir = fileURLToPath(new URL('.', import.meta.url))

beforeAll(async () => {
  const wasmBytes = await readFile(resolve(dir, '../wasm/pkg/wasm_api_bg.wasm'))
  await init({ module_or_path: wasmBytes })
  const viewerBytes = await readFile(resolve(dir, '../wasm/pkg-viewer/wasm_viewer_bg.wasm'))
  await viewerInit({ module_or_path: viewerBytes })
})

/** The environment the read-only viewer hands its renderer (ModelViewer.show). */
const VIEWER_ENV: SceneRendererEnv = {
  theme: () => 'light',
  reducedMotion: () => false,
  imprintOverlay: false,
  attachedSketches: false,
}

/** A [0,1]^3 box on the ground. Its top face is at z = 1. */
function makeBox(scene: Scene): bigint {
  const sketch = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
  const c: Array<[number, number]> = [[0, 0], [1, 0], [1, 1], [0, 1]]
  for (let i = 0; i < 4; i++) {
    const a = c[i]
    const b = c[(i + 1) % 4]
    scene.sketch_add_segment(sketch, a[0], a[1], 0, b[0], b[1], 0)
  }
  const regions = Array.from(scene.sketch_regions(sketch))
  return scene.extrude_region(sketch, regions[0], 1)
}

/** The box's top face handle. */
function topFace(scene: Scene): bigint {
  const hit = scene.pick_face(0.5, 0.5, 10, 0, 0, -1)!
  const face = hit.face()
  hit.free()
  return face
}

/** An open line across the top face, committed the way the Line tool does:
 *  one draft on the face, one segment. The line stays owned by the box. */
function drawOpenLineOnTop(scene: Scene, box: bigint): void {
  const face = topFace(scene)
  const d = scene.draft_begin_face(box, face, 'Line')
  scene.draft_add_segment(d, 0.2, 0.2, 1, 0.8, 0.8, 1).free()
  scene.draft_end(d)
}

/** A loose line on the ground, away from the box: a free sketch. */
function drawLooseLine(scene: Scene): void {
  const d = scene.draft_begin_plane(0, 0, 0, 0, 0, 1, 'Line')
  scene.draft_add_segment(d, 3, 0, 0, 4, 0, 0).free()
  scene.draft_end(d)
}

/** Kinds of every drawn sketch material under a renderer's sketch group, once
 *  per line or fill, top level and under placed components alike. */
function drawnKinds(renderer: SceneRenderer): DrawKind[] {
  const kinds: DrawKind[] = []
  renderer.sketchGroup.traverse((obj) => {
    const mat = (obj as THREE.Mesh | THREE.LineSegments).material as THREE.Material | undefined
    const kind = mat?.userData?.drawKind as DrawKind | undefined
    if (kind !== undefined) kinds.push(kind)
  })
  return kinds
}

/** Object edges: the plain (not fat) line segments the renderer draws for each
 *  object's own outline, as opposed to sketch lines, which are fat. */
function objectEdgeCount(root: THREE.Object3D): number {
  let count = 0
  root.traverse((obj) => {
    if (obj instanceof THREE.LineSegments && obj.geometry.getAttribute('position') !== undefined) count += 1
  })
  return count
}

function render(scene: Scene | ViewerScene, env: SceneRendererEnv, mode: 'shaded' | 'xray' = 'shaded'): SceneRenderer {
  const renderer = new SceneRenderer(new THREE.Scene(), scene as unknown as ViewerKernelScene, env)
  if (mode !== 'shaded') renderer.setRenderMode(mode)
  renderer.refreshAllSketches()
  return renderer
}

describe('viewer draws no sketch attached to an object face (real kernel)', () => {
  it('the owner-attached open line is drawn by the app, not by the viewer', () => {
    const scene = new Scene()
    const box = makeBox(scene)
    drawOpenLineOnTop(scene, box)
    const owned = Array.from(scene.sketch_ids()).filter((s) => scene.sketch_owner_object(s) !== undefined)
    expect(owned).toHaveLength(1)

    expect(drawnKinds(render(scene, appSceneEnv()))).toContain('attached')
    expect(drawnKinds(render(scene, VIEWER_ENV))).not.toContain('attached')
  })

  it('x-ray does not bring the attached sketch back in the viewer', () => {
    const scene = new Scene()
    const box = makeBox(scene)
    drawOpenLineOnTop(scene, box)
    expect(drawnKinds(render(scene, VIEWER_ENV, 'xray'))).not.toContain('attached')
    expect(drawnKinds(render(scene, appSceneEnv(), 'xray'))).toContain('attached')
  })

  it('a loose (unowned) sketch still draws in the viewer', () => {
    const scene = new Scene()
    const box = makeBox(scene)
    drawOpenLineOnTop(scene, box)
    drawLooseLine(scene)
    const kinds = drawnKinds(render(scene, VIEWER_ENV))
    expect(kinds).toContain('free')
    expect(kinds).not.toContain('attached')
    expect(scene.sketch_ids().length).toBeGreaterThan(0)
    void box
  })

  it('the attached sketch under a placed component is not drawn in the viewer, and the app still draws it', () => {
    const scene = new Scene()
    const box = makeBox(scene)
    drawOpenLineOnTop(scene, box)
    drawLooseLine(scene)
    // Group the box alone into a component and place it: the open line is
    // now a definition-owned sketch, drawn under the instance.
    const instance = scene.make_component(Uint8Array.of(0), BigUint64Array.of(box))
    expect(scene.component_rendered_sketches(scene.instance_def(instance)!).length).toBeGreaterThan(0)

    expect(drawnKinds(render(scene, appSceneEnv()))).toContain('attached')
    const viewer = drawnKinds(render(scene, VIEWER_ENV))
    expect(viewer).not.toContain('attached')
    expect(viewer).toContain('free')
  })

  it('a document saved by the app and loaded into the viewer kernel draws no attached sketch, and keeps the object edges', () => {
    const scene = new Scene()
    const box = makeBox(scene)
    drawOpenLineOnTop(scene, box)
    const viewerScene = new ViewerScene()
    viewerScene.load(scene.save())
    expect(viewerScene.sketch_ids().filter((s) => viewerScene.sketch_owner_object(s) !== undefined)).toHaveLength(1)

    const root = new THREE.Scene()
    const renderer = new SceneRenderer(root, viewerScene as unknown as ViewerKernelScene, VIEWER_ENV)
    renderer.refresh()
    renderer.refreshAllSketches()
    expect(drawnKinds(renderer)).not.toContain('attached')
    expect(drawnKinds(renderer)).toHaveLength(0)
    expect(objectEdgeCount(root)).toBeGreaterThan(0)
  })
})
