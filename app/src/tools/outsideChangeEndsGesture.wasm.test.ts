/**
 * A write from outside a live gesture (the live API, an agent) that moves or
 * changes its target ends it, so no click commits from the old points. A write elsewhere, or one taken back, leaves it going.
 */

import { beforeAll, describe, expect, it, vi } from 'vitest'
import * as THREE from 'three'
import { Scene } from '../wasm/pkg/wasm_api.js'
import type { Scene as WasmScene } from '../wasm/loader'
import { DimensionTool } from './DimensionTool'
import { MoveTool } from './MoveTool'
import { ProjectTool } from './ProjectTool'
import { ProtractorTool } from './ProtractorTool'
import { TapeMeasureTool } from './TapeMeasureTool'
import { RotateTool } from './RotateTool'
import { ScaleTool } from './ScaleTool'
import { affineToFloat64, rotateAboutPivotAxis, translationAffine } from './transformMath'
import { initKernel, makeBox } from './endOnRed.kit'
import type { Ray } from '../viewport/math'
import type { Snap } from './types'
import type { NodeRef } from '../panels/treeModel'
import { targetStamp } from './targetStamp'

beforeAll(initKernel)

function setup() {
  const scene = new Scene()
  const slab = makeBox(scene, -2, 2, 12, 5, 0.5)
  const box = makeBox(scene, 0, 0, 2, 1, 1)
  return { scene, slab, box }
}

function at(scene: Scene, x: number, y: number): { snap: Snap; ray: Ray } {
  const hit = scene.pick_face(x, y, 10, 0, 0, -1)
  if (hit === undefined) throw new Error(`the click at ${x}, ${y} misses`)
  const snap: Snap = {
    x, y, z: 10 - hit.depth(), kind: 'face', object: hit.object(), element: hit.face(), elementKind: 'face',
  }
  hit.free()
  return { snap, ray: { origin: [x, y, 10], direction: [0, 0, -1] } }
}

interface Clickable {
  onPointerMove(snap: Snap | null, ray: Ray): void
  onPointerDown(snap: Snap | null, ray: Ray): void
}

function click(scene: Scene, tool: Clickable, x: number, y: number): void {
  const { snap, ray } = at(scene, x, y)
  tool.onPointerMove(snap, ray)
  tool.onPointerDown(snap, ray)
}

const shift = (x: number, y: number) => affineToFloat64(translationAffine(x, y, 0))
/** Half a turn about the box's own middle: its bounds stay the same. */
const halfTurn = affineToFloat64(rotateAboutPivotAxis(1, 0.5, 0, 0, 0, 1, Math.PI))

/** A write from outside the tool, then the app's change notice. */
function write(tool: object, run: () => void): void {
  run()
  ;(tool as { onDocumentChanged?(): void }).onDocumentChanged?.()
}

const nodes = (id: bigint): NodeRef[] => [{ kind: 'object', id }]
const moveTool = (scene: Scene, sel: NodeRef[]) =>
  new MoveTool(scene as never, new THREE.Group(), null, sel, () => {}, () => {})
const rotateTool = (scene: Scene, sel: NodeRef[]) =>
  new RotateTool(scene as never, new THREE.Group(), null, sel, () => {}, () => {})
const dimensionTool = (scene: Scene) =>
  new DimensionTool(scene as unknown as WasmScene, new THREE.Group(), vi.fn(), vi.fn(), vi.fn())

describe('Move and a write from outside', () => {
  it('ends when the write moves the target', () => {
    const { scene, box } = setup()
    const tool = moveTool(scene, nodes(box))
    click(scene, tool, 0.5, 0.5)
    write(tool, () => scene.transform_object(box, shift(3, 0)))
    expect(tool.gestureInFlight()).toBe(false)
    scene.free()
  })

  it('ends when the write turns the target inside its own bounds', () => {
    const scene = new Scene()
    // An L-shaped pair in one group: a half turn keeps the group's bounds.
    const a = makeBox(scene, 0, 0, 2, 0.25, 1)
    const b = makeBox(scene, 0, 0.5, 0.25, 1, 1)
    const group = scene.group_nodes(new Uint8Array([0, 0]), new BigUint64Array([a, b]))
    const tool = moveTool(scene, [{ kind: 'group', id: group }])
    click(scene, tool, 1, 0.1)
    write(tool, () => scene.transform_group(group, halfTurn))
    expect(tool.gestureInFlight()).toBe(false)
    scene.free()
  })

  it('goes on after a write elsewhere, and after a write taken back', () => {
    const { scene, box, slab } = setup()
    const tool = moveTool(scene, nodes(box))
    click(scene, tool, 0.5, 0.5)
    write(tool, () => scene.transform_object(slab, shift(0, 1)))
    expect(tool.gestureInFlight()).toBe(true)
    write(tool, () => {
      scene.transform_object(box, shift(3, 0))
      scene.scene_undo().free()
    })
    expect(tool.gestureInFlight()).toBe(true)
    scene.free()
  })
})

describe('Rotate and a write from outside', () => {
  it('ends when the write moves the target, pivot down or reference down', () => {
    for (const clicks of [1, 2]) {
      const { scene, box } = setup()
      const tool = rotateTool(scene, nodes(box))
      click(scene, tool, 0.5, 0.5)
      if (clicks === 2) click(scene, tool, 1.5, 0.5)
      write(tool, () => scene.transform_object(box, shift(3, 0)))
      expect(tool.gestureInFlight()).toBe(false)
      scene.free()
    }
  })

  it('goes on after a write elsewhere', () => {
    const { scene, box, slab } = setup()
    const tool = rotateTool(scene, nodes(box))
    click(scene, tool, 0.5, 0.5)
    write(tool, () => scene.transform_object(slab, shift(0, 1)))
    expect(tool.gestureInFlight()).toBe(true)
    scene.free()
  })
})

describe('Dimension and a write from outside', () => {
  it('ends when the write moves what a point is on, one point or two down', () => {
    for (const clicks of [1, 2]) {
      const { scene, box } = setup()
      const tool = dimensionTool(scene)
      click(scene, tool, 0.1, 0.5)
      if (clicks === 2) click(scene, tool, 1.9, 0.5)
      write(tool, () => scene.transform_object(box, shift(3, 0)))
      expect(tool.capturingInput()).toBe(false)
      scene.free()
    }
  })

  it('goes on after a write elsewhere', () => {
    const { scene, slab } = setup()
    const tool = dimensionTool(scene)
    click(scene, tool, 0.1, 0.5)
    write(tool, () => scene.transform_object(slab, shift(0, 1)))
    expect(tool.capturingInput()).toBe(true)
    scene.free()
  })
})

describe('Protractor and a history step', () => {
  for (const clicks of [1, 2]) {
    it(`Undo with ${clicks} point(s) down drops them`, () => {
      const { scene, box } = setup()
      scene.transform_object(box, shift(3, 0))
      const tool = new ProtractorTool(scene as never, new THREE.Group(), () => {}, () => {})
      click(scene, tool, 3.5, 0.5)
      if (clicks === 2) click(scene, tool, 4.5, 0.5)
      scene.scene_undo().free()
      tool.onHistoryChanged()
      expect(tool.capturingInput()).toBe(false)
      click(scene, tool, 0.5, 0.5)
      click(scene, tool, 1.5, 0.5)
      expect(Array.from(scene.guide_ids())).toEqual([])
      scene.free()
    })
  }
})

describe('Protractor and a history step that leaves what it held', () => {
  const protractor = (scene: Scene) => new ProtractorTool(scene as never, new THREE.Group(), () => {}, () => {})

  for (const clicks of [1, 2]) {
    it(`Undo and Redo of another solid keep ${clicks} point(s), and the guide still lands`, () => {
      const { scene, slab } = setup()
      scene.transform_object(slab, shift(0, 1))
      const tool = protractor(scene)
      click(scene, tool, 0.5, 0.5)
      if (clicks === 2) click(scene, tool, 1.5, 0.5)
      scene.scene_undo().free()
      tool.onHistoryChanged()
      expect(tool.capturingInput()).toBe(true)
      scene.scene_redo().free()
      tool.onHistoryChanged()
      expect(tool.capturingInput()).toBe(true)
      if (clicks === 1) click(scene, tool, 1.5, 0.5)
      click(scene, tool, 0.5, 0.9)
      expect(Array.from(scene.guide_ids()).length).toBe(1)
      scene.free()
    })
  }

  it('Undo that moves what only the baseline point is on ends the gesture', () => {
    const { scene, box } = setup()
    const other = makeBox(scene, 0, 0, 2, 1, 1)
    scene.transform_object(other, shift(3, 0))
    const tool = protractor(scene)
    click(scene, tool, 0.5, 0.5)
    click(scene, tool, 3.5, 0.5)
    expect(box).not.toBe(other)
    scene.scene_undo().free()
    tool.onHistoryChanged()
    expect(tool.capturingInput()).toBe(false)
    scene.free()
  })

  it('points on empty ground hold nothing, so no step ends the gesture', () => {
    const { scene, box } = setup()
    scene.transform_object(box, shift(0, 1))
    const tool = protractor(scene)
    const ray: Ray = { origin: [8, 0, 10], direction: [0, 0, -1] }
    tool.onPointerDown({ x: 8, y: 0, z: 0, kind: 'ground' }, ray)
    scene.scene_undo().free()
    tool.onHistoryChanged()
    expect(tool.capturingInput()).toBe(true)
    scene.free()
  })

  it('Undo that removes the guide the apex is on ends the gesture', () => {
    const { scene } = setup()
    scene.add_guide_line(8, 0, 0, 1, 0, 0)
    const tool = protractor(scene)
    tool.onPointerDown({ x: 8, y: 0, z: 0, kind: 'on-guide' }, { origin: [8, 0, 10], direction: [0, 0, -1] })
    scene.scene_undo().free()
    tool.onHistoryChanged()
    expect(tool.capturingInput()).toBe(false)
    scene.free()
  })

  it('a corner of a drawing is held by that drawing alone', () => {
    const { scene, box } = setup()
    const sketch = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
    scene.sketch_add_segment(sketch, 8, 0, 0, 9, 0, 0).free()
    scene.transform_sketch(sketch, shift(0, 1))
    scene.transform_object(box, shift(0, 1))
    const tool = protractor(scene)
    tool.onPointerDown({ x: 8, y: 1, z: 0, kind: 'endpoint' }, { origin: [8, 1, 10], direction: [0, 0, -1] })
    scene.scene_undo().free() // the box move
    tool.onHistoryChanged()
    expect(tool.capturingInput()).toBe(true)
    scene.scene_undo().free() // the move of the drawing the apex is on
    tool.onHistoryChanged()
    expect(tool.capturingInput()).toBe(false)
    scene.free()
  })
})

describe('Protractor and Tape Measure on a guide point or a guide crossing', () => {
  const protractor = (scene: Scene) => new ProtractorTool(scene as never, new THREE.Group(), () => {}, () => {})
  const tape = (scene: Scene) => new TapeMeasureTool(scene as never, new THREE.Group(), () => {}, () => {})
  const down: Ray = { origin: [8, 0, 10], direction: [0, 0, -1] }
  const point: Snap = { x: 8, y: 0, z: 0, kind: 'endpoint' }
  const crossing: Snap = { x: 8, y: 0, z: 0, kind: 'intersection' }

  const cases: [string, (scene: Scene) => void, Snap][] = [
    ['a guide point', (s) => { s.add_guide_point(8, 0, 0) }, point],
    ['a crossing of two guides', (s) => { s.add_guide_line(8, 0, 0, 0, 1, 0); s.add_guide_line(8, 0, 0, 1, 0, 0) }, crossing],
  ]

  for (const [name, make, snap] of cases) {
    for (const [tool, start] of [['Protractor', protractor], ['Tape Measure', tape]] as const) {
      it(`${tool}: Undo that removes ${name} ends the gesture`, () => {
        const { scene } = setup()
        make(scene)
        const t = start(scene)
        t.onPointerDown(snap, down)
        expect(t.capturingInput()).toBe(true)
        scene.scene_undo().free()
        t.onHistoryChanged()
        expect(t.capturingInput()).toBe(false)
        scene.free()
      })

      it(`${tool}: a write elsewhere leaves a gesture from ${name} going`, () => {
        const { scene, slab } = setup()
        make(scene)
        const t = start(scene)
        t.onPointerDown(snap, down)
        write(t, () => scene.add_guide_point(0, 9, 0))
        if (tool === 'Tape Measure' || name === 'a crossing of two guides') {
          write(t, () => scene.transform_object(slab, shift(0, 1)))
        }
        expect(t.capturingInput()).toBe(true)
        scene.free()
      })
    }
  }
})

describe('Protractor and a write from outside', () => {
  const protractor = (scene: Scene) => new ProtractorTool(scene as never, new THREE.Group(), () => {}, () => {})

  it('ends when the write moves what a point is on, one point or two down', () => {
    for (const clicks of [1, 2]) {
      const { scene, box } = setup()
      const tool = protractor(scene)
      click(scene, tool, 0.5, 0.5)
      if (clicks === 2) click(scene, tool, 1.5, 0.5)
      write(tool, () => scene.transform_object(box, shift(3, 0)))
      expect(tool.capturingInput()).toBe(false)
      scene.free()
    }
  })

  it('goes on after a write elsewhere, and its own guide lands', () => {
    const { scene, slab } = setup()
    const tool: ProtractorTool = new ProtractorTool(scene as never, new THREE.Group(), () => tool.onDocumentChanged(), () => {})
    click(scene, tool, 0.5, 0.5)
    write(tool, () => scene.transform_object(slab, shift(0, 1)))
    expect(tool.capturingInput()).toBe(true)
    click(scene, tool, 1.5, 0.5)
    click(scene, tool, 0.5, 0.9)
    expect(Array.from(scene.guide_ids()).length).toBe(1)
    scene.free()
  })
})

describe('Tape Measure and a history step during a parallel guide', () => {
  it('Undo that moves the source edge ends the gesture', () => {
    const { scene, box } = setup()
    scene.transform_object(box, shift(3, 0))
    const tool = new TapeMeasureTool(scene as never, new THREE.Group(), () => {}, () => {})
    const edge: Snap = { x: 4, y: 0, z: 1, kind: 'on-guide', direction: [1, 0, 0] }
    scene.add_guide_line(4, 0, 1, 1, 0, 0)
    tool.onPointerDown(edge, { origin: [4, 0, 10], direction: [0, 0, -1] })
    expect(tool.capturingInput()).toBe(true)
    scene.scene_undo().free()
    tool.onHistoryChanged()
    expect(tool.capturingInput()).toBe(false)
    scene.free()
  })
})

describe('Scale and a write from outside', () => {
  // The box spans x 0..2, y 0..1, z 0..1; the click is on its top grip.
  function drag() {
    const rig = setup()
    const commits = vi.fn()
    // The box's rendered mesh, which the gizmo is measured on.
    const mesh = new THREE.Mesh(new THREE.BoxGeometry(2, 1, 1))
    mesh.name = `Object_${rig.box}`
    mesh.position.set(1, 0.5, 0.5)
    mesh.updateMatrixWorld(true)
    const objects = new THREE.Group().add(mesh)
    const tool = new ScaleTool(rig.scene as never, new THREE.Group(), objects, nodes(rig.box), commits, () => {})
    tool.activate()
    click(rig.scene, tool, 1, 0.5)
    expect(tool.capturingInput()).toBe(true)
    return { ...rig, tool, commits }
  }

  it('ends a drag when the write moves the target, so Enter and a click commit nothing', () => {
    const { scene, box, tool, commits } = drag()
    write(tool, () => scene.transform_object(box, shift(3, 0)))
    expect(tool.capturingInput()).toBe(false)
    tool.onKey({ key: '2' } as KeyboardEvent)
    tool.onKey({ key: 'Enter' } as KeyboardEvent)
    expect(commits).not.toHaveBeenCalled()
    scene.free()
  })

  it('keeps the drag after a write elsewhere', () => {
    const { scene, slab, tool } = drag()
    write(tool, () => scene.transform_object(slab, shift(0, 1)))
    expect(tool.capturingInput()).toBe(true)
    scene.free()
  })
})

const press = (tool: { onKey(ev: KeyboardEvent): void }, text: string) => {
  for (const key of [...text, 'Enter']) tool.onKey({ key } as KeyboardEvent)
}

describe('Tape Measure and a write from outside', () => {
  const corner = (x: number, object: bigint): Snap => ({ x, y: 0, z: 1, kind: 'endpoint', object })
  const down = (x: number): Ray => ({ origin: [x, 0, 10], direction: [0, 0, -1] })

  /** Two corners of the box measured, `4m` typed: the dialog is armed. */
  function armed(recall: boolean) {
    const rig = setup()
    const asked = vi.fn()
    const dismissed = vi.fn()
    const tool = new TapeMeasureTool(
      rig.scene as never, new THREE.Group(), () => {}, () => {}, () => {}, asked, () => {}, false, () => {}, dismissed,
    )
    tool.onPointerDown(corner(0, rig.box), down(0))
    tool.onPointerMove(corner(2, rig.box), down(2))
    if (recall) tool.onPointerDown(corner(2, rig.box), down(2))
    press(tool, '4m')
    expect(asked).toHaveBeenCalledOnce()
    return { ...rig, tool, dismissed }
  }

  for (const recall of [false, true]) {
    it(`${recall ? 'recalled' : 'live'} rescale dialog: closes when the write moves what was measured`, () => {
      const { scene, box, tool, dismissed } = armed(recall)
      write(tool, () => scene.transform_object(box, shift(3, 0)))
      expect(dismissed).toHaveBeenCalledOnce()
      const before = Array.from(scene.object_bounds(box)!)
      tool.confirmRescale()
      expect(Array.from(scene.object_bounds(box)!)).toEqual(before)
      scene.free()
    })
  }

  it('rescale dialog: stays after a write elsewhere, and Confirm applies', () => {
    const { scene, box, slab, tool, dismissed } = armed(false)
    write(tool, () => scene.transform_object(slab, shift(0, 1)))
    expect(dismissed).not.toHaveBeenCalled()
    tool.confirmRescale()
    expect(Array.from(scene.object_bounds(box)!)[3]).toBeCloseTo(4)
    scene.free()
  })

  it('rescale dialog: its own resize does not dismiss it midway', () => {
    const rig = setup()
    const applied = vi.fn()
    const dismissed = vi.fn()
    const tool: TapeMeasureTool = new TapeMeasureTool(
      rig.scene as never, new THREE.Group(), () => {}, () => {}, () => {}, () => {},
      (...args) => { tool.onDocumentChanged(); applied(...args) }, false, () => {}, dismissed,
    )
    tool.onPointerDown(corner(0, rig.box), down(0))
    tool.onPointerMove(corner(2, rig.box), down(2))
    press(tool, '4m')
    tool.confirmRescale()
    expect(applied).toHaveBeenCalledOnce()
    expect(dismissed).toHaveBeenCalledOnce()
    rig.scene.free()
  })

  function parallel(onGuide: () => void = () => {}) {
    const rig = setup()
    const tool: TapeMeasureTool = new TapeMeasureTool(rig.scene as never, new THREE.Group(), () => { onGuide(); tool.onDocumentChanged() }, () => {})
    const edge: Snap = { x: 1, y: 0, z: 1, kind: 'on-edge', direction: [1, 0, 0], object: rig.box }
    tool.onPointerDown(edge, down(1))
    expect(tool.capturingInput()).toBe(true)
    return { ...rig, tool }
  }

  it('parallel guide: ends when the write moves the source edge', () => {
    const { scene, box, tool } = parallel()
    write(tool, () => scene.transform_object(box, shift(0, 3)))
    expect(tool.capturingInput()).toBe(false)
    expect(Array.from(scene.guide_ids())).toEqual([])
    scene.free()
  })

  it('parallel guide off a guide: another guide added elsewhere leaves it going', () => {
    const { scene } = setup()
    scene.add_guide_line(4, 0, 1, 1, 0, 0)
    const tool = new TapeMeasureTool(scene as never, new THREE.Group(), () => {}, () => {})
    tool.onPointerDown({ x: 4, y: 0, z: 1, kind: 'on-guide', direction: [1, 0, 0] }, down(4))
    write(tool, () => scene.add_guide_line(0, 9, 0, 1, 0, 0))
    expect(tool.capturingInput()).toBe(true)
    scene.free()
  })
})

describe('Project and a write from outside its depth stage', () => {
  /** A rectangle drawn above the box, projected onto its top. */
  function depthStage() {
    const rig = setup()
    const sketch = rig.scene.begin_sketch_on_plane(0, 0, 3, 0, 0, 1)
    const pts: [number, number][] = [[0.5, 0.25], [1.5, 0.25], [1.5, 0.75], [0.5, 0.75]]
    pts.forEach(([x, y], i) => {
      const [u, v] = pts[(i + 1) % 4]
      rig.scene.sketch_add_segment(sketch, x, y, 3, u, v, 3).free()
    })
    const commits = vi.fn()
    const toasts: string[] = []
    const measure = vi.fn()
    const tool: ProjectTool = new ProjectTool(
      rig.scene as never, new THREE.Group(), [{ kind: 'sketch', id: sketch }],
      (change) => { commits(change); tool.onDocumentChanged() }, (m) => toasts.push(m), measure,
    )
    tool.setFaceEligibility(() => true)
    tool.onPointerDown(null, { origin: [1, 0.5, 10], direction: [0, 0, -1] })
    expect(toasts).toEqual([])
    expect(tool.capturingInput()).toBe(true)
    return { ...rig, tool, commits, toasts }
  }

  const cases: [string, (scene: Scene, box: bigint) => void][] = [
    ['an undo of the imprint', (scene) => scene.scene_undo().free()],
    ['a move of the object', (scene, box) => scene.transform_object(box, shift(3, 0))],
    ['a delete of the object', (scene, box) => scene.delete_node(0, box)],
  ]
  for (const [name, run] of cases) {
    it(`ends after ${name}, so Enter commits nothing`, () => {
      const { scene, box, tool, commits, toasts } = depthStage()
      write(tool, () => run(scene, box))
      expect(tool.capturingInput()).toBe(false)
      press(tool, '-200mm')
      expect(commits).toHaveBeenCalledTimes(1)
      expect(toasts).toEqual([])
      scene.free()
    })
  }

  it('goes on after a write elsewhere, and its own depth commits once', () => {
    const { scene, slab, tool, commits, toasts } = depthStage()
    write(tool, () => scene.transform_object(slab, shift(0, 1)))
    expect(tool.capturingInput()).toBe(true)
    press(tool, '-200mm')
    expect(toasts).toEqual([])
    expect(commits).toHaveBeenCalledTimes(2)
    scene.free()
  })
})

describe('Tape Measure and a write from outside, second point hovered', () => {
  const corner = (x: number, y: number, z: number, object: bigint): Snap => ({ x, y, z, kind: 'endpoint', object })
  const down = (x: number, y: number): Ray => ({ origin: [x, y, 10], direction: [0, 0, -1] })

  /** First point on the slab, the second hovered on the box. */
  function hovering() {
    const rig = setup()
    const asked = vi.fn()
    const tool = new TapeMeasureTool(rig.scene as never, new THREE.Group(), () => {}, () => {}, () => {}, asked)
    tool.onPointerDown(corner(-2, 2, 0.5, rig.slab), down(-2, 2))
    tool.onPointerMove(corner(2, 0, 1, rig.box), down(2, 0))
    return { ...rig, tool, asked }
  }

  it('ends when the write moves what the second point is on', () => {
    const { scene, box, tool, asked } = hovering()
    write(tool, () => scene.transform_object(box, shift(3, 0)))
    expect(tool.capturingInput()).toBe(false)
    press(tool, '4m')
    expect(asked).not.toHaveBeenCalled()
    scene.free()
  })

  it('goes on after a write elsewhere, and a typed length asks to resize', () => {
    const { scene, tool, asked } = hovering()
    write(tool, () => { makeBox(scene, 8, 8, 9, 9, 1) })
    press(tool, '4m')
    expect(asked).toHaveBeenCalledOnce()
    scene.free()
  })
})

describe('the cost of a target stamp', () => {
  it('reads each shape of a component once, however many copies there are', () => {
    const scene = new Scene()
    const a = makeBox(scene, 0, 0, 1, 1, 1)
    const b = makeBox(scene, 2, 0, 3, 1, 1)
    scene.make_component(new Uint8Array([0, 0]), new BigUint64Array([a, b]))
    const first = scene.instance_ids()[0]
    scene.duplicate_selection_array(
      new Uint8Array([2]), new BigUint64Array([first]),
      new Float64Array([1, 0, 0, 0, 0, 1, 0, 5, 0, 0, 1, 0]), 20, true,
    )
    const copies = Array.from(scene.instance_ids(), (id): NodeRef => ({ kind: 'instance', id }))
    expect(copies.length).toBeGreaterThan(20)
    const bounds = vi.spyOn(scene, 'object_bounds')
    const was = targetStamp(scene as unknown as WasmScene, copies, [], null)
    // Two shapes, each read plain and under two skews.
    expect(bounds).toHaveBeenCalledTimes(6)
    scene.transform_instance(copies[3].id, shift(0, 0.5))
    expect(targetStamp(scene as unknown as WasmScene, copies, [], null)).not.toBe(was)
    scene.free()
  })
})
