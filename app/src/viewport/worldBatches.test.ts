import { describe, expect, it } from 'vitest'
import * as THREE from 'three'
import { sameLook, WorldBatches, type BatchableObject } from './worldBatches'

/** A one-triangle object at `x` with `paints` materials, each with a
 *  triangle of its own, and two edge segments. */
function object(x: number, paints = 1, opacity = 1): BatchableObject {
  const geometry = new THREE.BufferGeometry()
  const positions: number[] = []
  for (let p = 0; p < paints; p++) positions.push(x, p, 0, x + 1, p, 0, x, p + 1, 0)
  geometry.setAttribute('position', new THREE.BufferAttribute(new Float32Array(positions), 3))
  geometry.setAttribute('normal', new THREE.BufferAttribute(new Float32Array(positions.length), 3))
  geometry.setAttribute('color', new THREE.BufferAttribute(new Float32Array(positions.length).fill(0.5), 3))
  geometry.setAttribute('uv', new THREE.BufferAttribute(new Float32Array(paints * 6), 2))
  geometry.setIndex(new THREE.BufferAttribute(Uint32Array.from({ length: paints * 3 }, (_, i) => i), 1))
  const materials = Array.from({ length: paints }, (_, p) => {
    geometry.addGroup(p * 3, 3, p)
    const m = new THREE.MeshPhongMaterial({ color: p === 0 ? 0xffffff : 0x0000ff, opacity, transparent: opacity < 1 })
    m.userData.baseOpacity = opacity
    return m
  })
  const lines = new THREE.BufferGeometry()
  lines.setAttribute('position', new THREE.BufferAttribute(new Float32Array([x, 0, 0, x + 1, 0, 0, x, 0, 0, x, 1, 0]), 3))
  const facesMesh = new THREE.Mesh(geometry, materials)
  const edgesLines = new THREE.LineSegments(lines, new THREE.LineBasicMaterial({ color: 0x111111 }))
  const group = new THREE.Group()
  group.add(facesMesh, edgesLines)
  return { group, facesMesh, edgesLines, tangentLines: null, cageLines: null, imprints: null }
}

function world(objects: BatchableObject[], minimum = 1) {
  const scene = new THREE.Scene()
  const before = new THREE.Group()
  const objectsGroup = new THREE.Group()
  const after = new THREE.Group()
  scene.add(before, objectsGroup, after)
  const map = new Map<bigint, BatchableObject>()
  const batches = new WorldBatches(scene, objectsGroup, map, minimum)
  const add = (o: BatchableObject): bigint => {
    const id = BigInt(map.size + 1)
    objectsGroup.add(o.group)
    map.set(id, o)
    batches.added(id)
    return id
  }
  objects.forEach(add)
  return { scene, objectsGroup, map, batches, add, before, after }
}

/** The x of every vertex the scene's drawn faces, or lines, use, once per
 *  use; collapsed primitives draw nothing. */
function drawnXs(scene: THREE.Scene, kind: 'faces' | 'lines'): number[] {
  const out: number[] = []
  const visit = (o: THREE.Object3D): void => {
    if (!o.visible) return
    const lines = o instanceof THREE.LineSegments
    if ((kind === 'lines' ? lines : o instanceof THREE.Mesh)) {
      const g = (o as THREE.Mesh).geometry
      const step = lines ? 2 : 3
      const position = g.getAttribute('position')
      const index = g.getIndex()
      const count = index?.count ?? position.count
      for (let i = 0; i < count; i += step) {
        const corners = Array.from({ length: step }, (_, k) => index?.getX(i + k) ?? i + k)
        if (new Set(corners).size === step) out.push(...corners.map((c) => position.getX(c)))
      }
    }
    o.children.forEach(visit)
  }
  visit(scene)
  return out.sort((a, b) => a - b)
}
const faceXs = (at: number[], paints = 1) => at.flatMap((x) => Array.from({ length: paints }, () => [x, x, x + 1]).flat()).sort((a, b) => a - b)

describe('WorldBatches', () => {
  it('stays out of the scene below its minimum', () => {
    const { scene, objectsGroup, batches, before, after } = world([object(0), object(10)], 3)
    batches.sync()
    expect(scene.children).toEqual([before, objectsGroup, after])
    expect(batches.stats().active).toBe(false)
  })

  it('draws resting objects once, in chunks, in the place of their group', () => {
    const { scene, objectsGroup, batches, before, after } = world([object(0), object(10, 2), object(20)])
    batches.sync()
    expect(scene.children).toEqual([before, batches.root, after])
    // Faces of the two looks, and edges.
    expect(batches.stats()).toEqual({ active: true, chunks: 3, resting: 3, single: 0, hidden: 0 })
    expect(batches.root.children).toHaveLength(3)
    expect(drawnXs(scene, 'faces')).toEqual([...faceXs([0, 20]), ...faceXs([10], 2)].sort((a, b) => a - b))
    // A tool still finds every object's group.
    expect(objectsGroup.children).toHaveLength(3)
  })

  it('an object that looks different is drawn on its own until it looks the same again', () => {
    const { scene, map, batches } = world([object(0), object(10), object(20)])
    batches.sync()
    const ink = map.get(1n)!.edgesLines.material as THREE.LineBasicMaterial
    ink.color.setHex(0xff8800)
    batches.touch(1n)
    batches.sync()
    expect(batches.stats()).toMatchObject({ resting: 2, single: 1 })
    expect(batches.root.children).toContain(map.get(1n)!.group)
    expect(drawnXs(scene, 'faces')).toEqual(faceXs([0, 10, 20]))
    // Its edges in the changed ink are the only ones in it.
    for (const c of batches.root.children) {
      if (c instanceof THREE.LineSegments) expect((c.material as THREE.LineBasicMaterial).color.getHex()).toBe(0x111111)
    }
    ink.color.setHex(0x111111)
    batches.touch(1n)
    batches.sync()
    expect(batches.stats()).toMatchObject({ resting: 3, single: 0 })
    expect(drawnXs(scene, 'faces')).toEqual(faceXs([0, 10, 20]))
    expect(batches.strays()).toEqual([])
  })

  it('follows a change every object gets, and most of them get', () => {
    const { map, batches } = world([object(0), object(10), object(20), object(30)])
    batches.sync()
    const dim = (id: bigint, to: number): void => {
      const m = (map.get(id)!.facesMesh.material as THREE.Material[])[0]
      m.opacity = to
      m.transparent = to < 1
    }
    for (const id of map.keys()) dim(id, 0.3)
    batches.touchAll()
    batches.sync()
    expect(batches.stats()).toMatchObject({ resting: 4, single: 0 })
    const chunk = batches.root.children.find((c) => c instanceof THREE.Mesh) as THREE.Mesh
    expect((chunk.material as THREE.Material).opacity).toBe(0.3)
    // The one entered is lit: it stands apart, the dimmed rest stay.
    dim(1n, 1)
    batches.touchAll()
    batches.sync()
    expect(batches.stats()).toMatchObject({ resting: 3, single: 1 })
    expect(batches.strays()).toEqual([])
  })

  it('draws neither chunk nor group of a hidden object', () => {
    const { scene, map, batches } = world([object(0), object(10)])
    batches.sync()
    map.get(2n)!.group.visible = false
    batches.touch(2n)
    batches.sync()
    expect(drawnXs(scene, 'faces')).toEqual(faceXs([0]))
    expect(batches.stats()).toMatchObject({ resting: 1, single: 0, hidden: 1 })
    for (const o of map.values()) o.group.visible = false
    batches.touchAll()
    batches.sync()
    expect(drawnXs(scene, 'faces')).toEqual([])
    for (const o of map.values()) o.group.visible = true
    batches.touchAll()
    batches.sync()
    expect(drawnXs(scene, 'faces')).toEqual(faceXs([0, 10]))
  })

  it('draws again an object shown by itself in a chunk that was all hidden', () => {
    const objects = Array.from({ length: 8 }, (_, i) => object(i * 2))
    // Two of another look, so hiding them hides one whole chunk.
    const green = [object(100), object(102)]
    for (const o of green) {
      for (const m of o.facesMesh.material as THREE.MeshPhongMaterial[]) m.color.set(0x00ff00)
    }
    const { scene, batches, map } = world([...objects, ...green])
    batches.sync()
    expect(batches.stats().resting).toBe(10)
    for (const o of green) o.group.visible = false
    batches.touchAll()
    batches.sync()
    expect(drawnXs(scene, 'faces')).toEqual(faceXs(objects.map((_, i) => i * 2)))

    // Shown again with only that object named, as a fade does.
    green[0].group.visible = true
    batches.touch([...map.keys()][objects.length])
    batches.sync()
    expect(drawnXs(scene, 'faces')).toEqual(faceXs([...objects.map((_, i) => i * 2), 100]))
  })

  it('hides a kind of part for all of them', () => {
    const { scene, map, batches } = world([object(0), object(10)])
    batches.sync()
    for (const o of map.values()) o.edgesLines.visible = false
    batches.touchAll()
    batches.sync()
    expect(drawnXs(scene, 'lines')).toEqual([])
    expect(drawnXs(scene, 'faces')).toEqual(faceXs([0, 10]))
  })

  it('drops an object that goes, and draws a rebuilt one as it is now', () => {
    const { scene, map, batches, objectsGroup } = world([0, 10, 20, 30, 40, 60].map((x) => object(x)))
    batches.sync()
    batches.forget(1n)
    objectsGroup.remove(map.get(1n)!.group)
    map.delete(1n)
    batches.forget(2n)
    const moved = object(50)
    objectsGroup.add(moved.group)
    map.set(2n, moved)
    batches.added(2n)
    batches.sync()
    expect(drawnXs(scene, 'faces')).toEqual(faceXs([20, 30, 40, 50, 60]))
    expect(batches.root.children).toContain(moved.group)
  })

  it('gathers edited objects into chunks again when there are many', () => {
    const { scene, batches, add } = world(Array.from({ length: 10 }, (_, i) => object(i * 10)))
    batches.sync()
    for (let i = 10; i < 400; i++) add(object(i * 10))
    batches.sync()
    expect(batches.stats()).toMatchObject({ resting: 400, single: 0 })
    expect(drawnXs(scene, 'faces')).toHaveLength(1200)
  })

  it('leaves glass, a cage and face drawing on their own', () => {
    const cage = object(20)
    cage.cageLines = new THREE.LineSegments()
    const drawn = object(30)
    drawn.imprints = new THREE.Group()
    const { map, batches } = world([object(0), object(10, 1, 0.4), cage, drawn])
    batches.sync()
    expect(batches.stats()).toMatchObject({ resting: 1, single: 3 })
    expect(batches.root.children).toContain(map.get(2n)!.group)
  })

  it('an object whose buffers a preview changed is drawn from them', () => {
    const { map, batches } = world([object(0), object(10)])
    batches.sync()
    const geometry = map.get(1n)!.facesMesh.geometry
    const index = geometry.getIndex()
    geometry.setIndex([0, 1, 1])
    batches.touch(1n)
    batches.sync()
    expect(batches.stats()).toMatchObject({ resting: 1, single: 1 })
    geometry.setIndex(index)
    batches.touch(1n)
    batches.sync()
    expect(batches.stats()).toMatchObject({ resting: 2, single: 0 })
    ;(geometry.getAttribute('uv') as THREE.BufferAttribute).needsUpdate = true
    batches.touch(1n)
    batches.sync()
    expect(batches.stats()).toMatchObject({ resting: 1, single: 1 })
  })

  it('gives the scene back when most objects are gone', () => {
    const { scene, objectsGroup, map, batches, before, after } = world(Array.from({ length: 6 }, (_, i) => object(i * 10)), 6)
    batches.sync()
    expect(scene.children[1]).toBe(batches.root)
    for (const id of [1n, 2n, 3n, 4n]) {
      batches.forget(id)
      objectsGroup.remove(map.get(id)!.group)
      map.delete(id)
    }
    batches.sync()
    expect(scene.children).toEqual([before, objectsGroup, after])
    expect(objectsGroup.parent).toBe(scene)
  })
})

describe('sameLook', () => {
  it('tells apart what an object can be given', () => {
    const m = () => new THREE.MeshPhongMaterial({ color: 0xffffff })
    expect(sameLook(m(), m())).toBe(true)
    const plane = new THREE.Plane()
    const changes: ((x: THREE.MeshPhongMaterial) => void)[] = [
      (x) => x.color.setHex(0xff0000),
      (x) => { x.opacity = 0.5 },
      (x) => { x.side = THREE.DoubleSide },
      (x) => { x.colorWrite = false },
      (x) => { x.clippingPlanes = [plane] },
      (x) => { x.map = new THREE.Texture() },
      (x) => { x.shininess = 90 },
    ]
    for (const change of changes) {
      const x = m()
      change(x)
      expect(sameLook(x, m())).toBe(false)
    }
    const [a, b] = [m(), m()]
    a.clippingPlanes = [plane]
    b.clippingPlanes = [plane]
    expect(sameLook(a, b)).toBe(true)
  })
})

describe('sameLook, reflective materials', () => {
  const base = (): THREE.MeshStandardMaterial => new THREE.MeshStandardMaterial({ color: 0xff0000, metalness: 0, roughness: 0.6 })

  it('takes two materials set alike for the same', () => {
    expect(sameLook(base(), base())).toBe(true)
  })

  it('tells them apart by each thing the renderer sets on one', () => {
    const texture = new THREE.Texture()
    const changes: ((m: THREE.MeshStandardMaterial) => void)[] = [
      (m) => { m.metalness = 1 },
      (m) => { m.roughness = 0.05 },
      (m) => { m.envMap = texture },
      (m) => { m.envMapIntensity = 0.5 },
      (m) => { m.map = texture },
      (m) => { m.normalMap = texture },
      (m) => { m.flatShading = true },
      (m) => { m.wireframe = true },
      (m) => { m.premultipliedAlpha = true },
      (m) => { m.userData.viewFade = 0.2 },
    ]
    for (const change of changes) {
      const other = base()
      change(other)
      expect(sameLook(other, base()), String(change)).toBe(false)
      expect(sameLook(base(), other), String(change)).toBe(false)
    }
  })

  it('counts no view factor as a factor of one', () => {
    const faded = base()
    faded.userData.viewFade = 1
    expect(sameLook(faded, base())).toBe(true)
  })
})
