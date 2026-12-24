/**
 * Draws a large model's world objects in a few merged buffers instead of
 * one mesh and one line set each.
 *
 * `SceneRenderer` keeps a group per world object (faces, edges, tangent
 * edges, each with materials of its own) and every feature works on those:
 * selection colors an object's edges, isolation dims its faces, a section
 * clips all of them, print hides them. That stays exactly as it is. What a
 * graphics driver cannot do is draw 36,000 such pieces per frame, so above
 * `WORLD_BATCH_MINIMUM` objects this module decides what is DRAWN:
 *
 * - An object that looks like its neighbors rests in a chunk, a buffer of
 *   up to `CHUNK_VERTICES` vertices holding the objects around it that
 *   share a material's look. Its own group is not drawn.
 * - An object that looks different (selected, dimmed, masked by a preview,
 *   just edited) or that has a part no chunk can hold (glass, which is
 *   sorted by distance; a cage; drawing on its faces) is drawn by its own
 *   group, and its range in the chunk's index is emptied.
 * - A hidden object is drawn by neither.
 *
 * A chunk has no material of its own: it draws with the live material of
 * one of the objects resting in it (its `lead`). A change every object gets
 * (theme, X-ray, wireframe, section planes, tangent edges) therefore
 * reaches the chunk with no code here; what a change makes different from
 * its chunk leaves it in the next `sync`. `SceneRenderer` says which
 * objects it changed (`touch`, `touchAll`) and calls `sync` before a render.
 *
 * One thing looks different, slightly: see-through faces (X-ray, the dimmed
 * rest of a model while a part of it is open) are blended chunk by chunk
 * and not object by object from the farthest, so a line behind such a face
 * can be a little stronger.
 *
 * The scene draws `root` in place of the renderer's `objectsGroup`. The
 * latter keeps every object's group, so tools that look an object up there
 * by name find it whether it rests or not. Below the minimum nothing of
 * this is in the scene.
 */
import * as THREE from 'three'

/** World objects from which on they are drawn in chunks. */
export const WORLD_BATCH_MINIMUM = 2000
/** The vertices a chunk holds, about: enough that a plant takes some dozens
 *  of draw calls, few enough that chunks off screen are skipped. */
const CHUNK_VERTICES = 200_000
/** So many objects (or a quarter of the model, if that is less) may be drawn
 *  on their own because they were edited or added before they are gathered
 *  into chunks. */
const LOOSE_MAXIMUM = 256

/** What `SceneRenderer` keeps per world object, as far as this reads it. */
export interface BatchableObject {
  group: THREE.Group
  facesMesh: THREE.Mesh
  edgesLines: THREE.LineSegments
  tangentLines: THREE.LineSegments | null
  cageLines?: THREE.LineSegments | null
  imprints: THREE.Object3D | null
}

/** One stretch of a chunk's index: one part of one object. */
interface Slot {
  entry: Entry
  /** The object's drawable this part comes from, and which of its
   *  materials the part uses. */
  part: THREE.Mesh | THREE.LineSegments
  materialIndex: number
  /** The part's vertices start here in the chunk. */
  base: number
  /** Its indices, `count` of them from `from` on, relative to `base`; null
   *  for lines, whose vertices are drawn in order. */
  source: ArrayLike<number> | null
  from: number
  count: number
  /** Where they stand in the chunk's index. */
  at: number
  drawn: boolean
}

interface Chunk {
  drawable: THREE.Mesh | THREE.LineSegments
  index: THREE.BufferAttribute
  slots: Set<Slot>
  /** Slots when built, to tell when most of the chunk is dead. */
  built: number
  lead: Slot | null
}

/** An object that has a place in chunks. */
interface Entry {
  id: bigint
  object: BatchableObject
  slots: { chunk: Chunk; slot: Slot }[]
  /** What was put in the chunks: a preview that swaps the index or writes
   *  other texture coordinates makes the object differ from it. */
  index: THREE.BufferAttribute | null
  uvVersion: number
  state: 'resting' | 'single' | 'hidden'
}

function materialOf(part: THREE.Mesh | THREE.LineSegments, index: number): THREE.Material {
  const m = part.material
  return Array.isArray(m) ? m[index] : m
}

/** Whether two materials draw the same: everything `SceneRenderer` ever sets
 *  on the material of an object's faces or edges. */
export function sameLook(a: THREE.Material, b: THREE.Material): boolean {
  if (a === b) return true
  if (
    a.type !== b.type || a.opacity !== b.opacity || a.transparent !== b.transparent ||
    a.side !== b.side || a.depthWrite !== b.depthWrite || a.depthTest !== b.depthTest ||
    a.colorWrite !== b.colorWrite || a.visible !== b.visible || a.vertexColors !== b.vertexColors ||
    a.polygonOffset !== b.polygonOffset || a.polygonOffsetFactor !== b.polygonOffsetFactor ||
    a.polygonOffsetUnits !== b.polygonOffsetUnits || a.blending !== b.blending || a.alphaTest !== b.alphaTest
  ) return false
  const ca = a.clippingPlanes ?? null
  const cb = b.clippingPlanes ?? null
  if (ca !== cb) {
    if ((ca?.length ?? 0) !== (cb?.length ?? 0)) return false
    if (ca !== null && cb !== null && ca.some((p, i) => p !== cb[i])) return false
  }
  const pa = a as THREE.MeshPhongMaterial
  const pb = b as THREE.MeshPhongMaterial
  if (!pa.color.equals(pb.color)) return false
  if (a instanceof THREE.MeshStandardMaterial) {
    const sb = b as THREE.MeshStandardMaterial
    return (
      a.map === sb.map && a.normalMap === sb.normalMap && a.metalness === sb.metalness &&
      a.roughness === sb.roughness && a.envMap === sb.envMap && a.envMapIntensity === sb.envMapIntensity &&
      a.premultipliedAlpha === sb.premultipliedAlpha && a.flatShading === sb.flatShading &&
      a.wireframe === sb.wireframe && (a.userData.viewFade ?? 1) === (sb.userData.viewFade ?? 1)
    )
  }
  if (!(a instanceof THREE.MeshPhongMaterial)) return true
  return (
    pa.map === pb.map && pa.normalMap === pb.normalMap && pa.shininess === pb.shininess &&
    pa.specular.equals(pb.specular) && pa.flatShading === pb.flatShading && pa.wireframe === pb.wireframe
  )
}

/** Materials that may share a look have the same key (see `sameLook`). */
function lookKey(m: THREE.Material): string {
  const p = m as THREE.MeshPhongMaterial
  return `${m.type}|${m.side}|${m.opacity}|${m.polygonOffsetFactor}|${p.color.getHex()}|${p.map?.id ?? ''}`
}

/** Whether a face material's own paint lets nothing through. Glass is drawn
 *  object by object, the farthest first. (A dimmed or X-ray face is
 *  another matter: every face is, and the palette's alpha says nothing.) */
function opaque(m: THREE.Material): boolean {
  return ((m.userData.baseOpacity as number | undefined) ?? 1) >= 1
}

/** Whether every part of the object can stand in a chunk. */
function canRest(o: BatchableObject): boolean {
  if (o.imprints !== null || o.cageLines != null) return false
  const geometry = o.facesMesh.geometry
  if (geometry.getIndex() === null || geometry.getAttribute('position') === undefined) return false
  const m = o.facesMesh.material
  return (Array.isArray(m) ? m : [m]).every(opaque)
}

/** Spreads the low ten bits of `v` over every third bit (Morton order). */
function spread(v: number): number {
  let x = v & 0x3ff
  x = (x | (x << 16)) & 0x030000ff
  x = (x | (x << 8)) & 0x0300f00f
  x = (x | (x << 4)) & 0x030c30c3
  return (x | (x << 2)) & 0x09249249
}

/** A part on its way into a chunk. */
interface Piece {
  entry: Entry
  part: THREE.Mesh | THREE.LineSegments
  materialIndex: number
  source: ArrayLike<number> | null
  from: number
  count: number
  /** The part's vertices in its geometry, or null for all of them. */
  vertices: Uint32Array | null
  vertexCount: number
}

export class WorldBatches {
  /** What the scene draws in place of the renderer's `objectsGroup`. */
  readonly root: THREE.Group
  private readonly chunks = new Set<Chunk>()
  private readonly entries = new Map<bigint, Entry>()
  /** Objects with no place in a chunk that could have one. */
  private readonly loose = new Set<bigint>()
  private readonly touched = new Set<bigint>()
  private allTouched = false
  private childrenStale = false
  private active = false
  private facesLayers = new Map<number, boolean>()

  constructor(
    private readonly scene: THREE.Object3D,
    /** The group that holds every object's group. */
    private readonly objectsGroup: THREE.Group,
    private readonly objects: ReadonlyMap<bigint, BatchableObject>,
    private readonly minimum: number = WORLD_BATCH_MINIMUM,
  ) {
    this.root = new THREE.Group()
    this.root.name = 'DrawnObjects'
  }

  /** An object's look, visibility or buffers may have changed. */
  touch(id: bigint): void {
    this.touched.add(id)
  }

  /** Any object's may have. */
  touchAll(): void {
    this.allTouched = true
  }

  /** An object's group is new (built, or built again). */
  added(id: bigint): void {
    this.forget(id)
    this.loose.add(id)
    this.childrenStale = true
  }

  /** An object's group is gone, or about to be. */
  forget(id: bigint): void {
    this.loose.delete(id)
    this.touched.delete(id)
    this.childrenStale = true
    const entry = this.entries.get(id)
    if (entry !== undefined) this.release(entry)
  }

  /** Follow `SceneRenderer.setFacesLayer`: the chunks of faces are faces. */
  setFacesLayer(layer: number, on: boolean): void {
    this.facesLayers.set(layer, on)
    for (const c of this.chunks) if (c.drawable instanceof THREE.Mesh) this.applyLayers(c.drawable)
  }

  /** Bring what is drawn up to date. Before every render. */
  sync(): void {
    if (!this.active) {
      if (this.objects.size < this.minimum) {
        this.touched.clear()
        return
      }
      this.enter()
    } else if (this.objects.size < this.minimum / 2) {
      this.leave()
      return
    }
    if (this.allTouched || this.touched.size > this.entries.size / 4) this.reviewAll()
    else if (this.touched.size > 0) this.reviewTouched()
    this.allTouched = false
    this.touched.clear()
    if (this.loose.size > Math.min(LOOSE_MAXIMUM, this.objects.size / 4)) this.gather()
    if (this.childrenStale) this.listChildren()
  }

  dispose(): void {
    if (this.active) this.leave()
  }

  /** Whether the model is drawn this way. */
  isActive(): boolean {
    return this.active
  }

  /** For tests and diagnostics. */
  stats(): { active: boolean; chunks: number; resting: number; single: number; hidden: number } {
    let resting = 0
    let hidden = 0
    for (const e of this.entries.values()) {
      if (e.state === 'resting') resting++
      else if (e.state === 'hidden') hidden++
    }
    return {
      active: this.active,
      chunks: this.chunks.size,
      resting,
      single: this.objects.size - resting - hidden,
      hidden,
    }
  }

  /** The ids of resting objects that do not look like the chunks they rest
   *  in: a change `SceneRenderer` made without a `touch`. Always empty;
   *  tests ask. */
  strays(): bigint[] {
    const out: bigint[] = []
    for (const e of this.entries.values()) {
      if (this.stateOf(e) !== e.state) out.push(e.id)
    }
    return out
  }

  // ---------------------------------------------------------------- scene

  private enter(): void {
    this.active = true
    const at = this.scene.children.indexOf(this.objectsGroup)
    if (at >= 0) {
      this.scene.children[at] = this.root
      this.root.parent = this.scene
      this.objectsGroup.parent = null
    }
    for (const id of this.objects.keys()) if (!this.entries.has(id)) this.loose.add(id)
    this.gather()
    this.childrenStale = true
  }

  private leave(): void {
    this.active = false
    for (const e of [...this.entries.values()]) this.release(e)
    this.loose.clear()
    this.touched.clear()
    this.root.children = []
    const at = this.scene.children.indexOf(this.root)
    if (at >= 0) {
      this.scene.children[at] = this.objectsGroup
      this.objectsGroup.parent = this.scene
      this.root.parent = null
    }
  }

  /** The chunks, then the groups of the objects drawn on their own. Those
   *  stay children of `objectsGroup`: this list only says what is drawn. */
  private listChildren(): void {
    this.childrenStale = false
    const children: THREE.Object3D[] = []
    for (const c of this.chunks) children.push(c.drawable)
    for (const [id, o] of this.objects) {
      const e = this.entries.get(id)
      if (e === undefined || e.state === 'single') children.push(o.group)
    }
    this.root.children = children
  }

  // --------------------------------------------------------------- review

  private stateOf(e: Entry): Entry['state'] {
    const o = e.object
    if (!o.group.visible) return 'hidden'
    const geometry = o.facesMesh.geometry
    if (geometry.getIndex() !== e.index) return 'single'
    if (((geometry.getAttribute('uv') as THREE.BufferAttribute | undefined)?.version ?? 0) !== e.uvVersion) return 'single'
    for (const { chunk, slot } of e.slots) {
      const lead = chunk.lead
      if (slot.source !== null && !opaque(materialOf(slot.part, slot.materialIndex))) return 'single'
      if (lead === null || lead === slot) continue
      if (
        slot.part.visible !== lead.part.visible ||
        !sameLook(materialOf(slot.part, slot.materialIndex), materialOf(lead.part, lead.materialIndex))
      ) return 'single'
    }
    return 'resting'
  }

  private setState(e: Entry, state: Entry['state']): void {
    if (e.state === state) return
    e.state = state
    this.childrenStale = true
    for (const { chunk, slot } of e.slots) this.write(chunk, slot, state === 'resting')
  }

  private reviewAll(): void {
    for (const c of this.chunks) this.setLead(c, this.vote(c, () => true))
    for (const e of this.entries.values()) this.setState(e, this.stateOf(e))
  }

  private reviewTouched(): void {
    const changed: Entry[] = []
    const leaderless = new Set<Chunk>()
    for (const id of this.touched) {
      const e = this.entries.get(id)
      if (e === undefined) continue
      changed.push(e)
      // A chunk with no lead was all hidden and is not drawn at all.
      for (const { chunk, slot } of e.slots) if (chunk.lead === slot || chunk.lead === null) leaderless.add(chunk)
    }
    for (const c of leaderless) {
      // Whoever rests here untouched still has the chunk's look.
      let lead: Slot | null = null
      for (const s of c.slots) {
        if (s.entry.state === 'resting' && !this.touched.has(s.entry.id)) {
          lead = s
          break
        }
      }
      if (lead !== null) {
        this.setLead(c, lead)
        continue
      }
      // Nobody: the chunk takes the look most of its objects have now, and
      // all of them are asked again.
      this.setLead(c, this.vote(c, () => true))
      for (const s of c.slots) changed.push(s.entry)
    }
    for (const e of changed) this.setState(e, this.stateOf(e))
  }

  /** A slot that looks like most of the chunk's shown ones, when any look
   *  has the majority (Boyer and Moore's vote); some shown slot otherwise. */
  private vote(c: Chunk, counts: (s: Slot) => boolean): Slot | null {
    let best: Slot | null = null
    let votes = 0
    for (const s of c.slots) {
      if (!s.entry.object.group.visible || !counts(s)) continue
      if (votes === 0) {
        best = s
        votes = 1
      } else if (
        best !== null && best.part.visible === s.part.visible &&
        sameLook(materialOf(best.part, best.materialIndex), materialOf(s.part, s.materialIndex))
      ) votes++
      else votes--
    }
    return best
  }

  private setLead(c: Chunk, lead: Slot | null): void {
    c.lead = lead
    c.drawable.visible = lead !== null && lead.part.visible
    if (lead !== null) c.drawable.material = materialOf(lead.part, lead.materialIndex)
  }

  // --------------------------------------------------------------- chunks

  private write(c: Chunk, s: Slot, drawn: boolean): void {
    if (s.drawn === drawn) return
    s.drawn = drawn
    const out = c.index.array as Uint32Array
    if (!drawn) out.fill(0, s.at, s.at + s.count)
    else if (s.source === null) for (let i = 0; i < s.count; i++) out[s.at + i] = s.base + i
    else for (let i = 0; i < s.count; i++) out[s.at + i] = s.base + s.source[s.from + i]
    c.index.addUpdateRange(s.at, s.count)
    c.index.needsUpdate = true
  }

  /** Take the object out of its chunks. */
  private release(e: Entry): void {
    this.entries.delete(e.id)
    this.childrenStale = true
    for (const { chunk, slot } of e.slots) {
      this.write(chunk, slot, false)
      chunk.slots.delete(slot)
      if (chunk.slots.size === 0) {
        this.chunks.delete(chunk)
        chunk.drawable.geometry.dispose()
      } else if (chunk.lead === slot) {
        this.setLead(chunk, this.vote(chunk, (s) => s.entry.state === 'resting') ?? this.vote(chunk, () => true))
      }
    }
    e.slots = []
  }

  /** Give the loose objects places in chunks, along with what is left of
   *  chunks that are mostly dead. */
  private gather(): void {
    for (const c of [...this.chunks]) {
      if (c.slots.size > c.built / 2) continue
      for (const s of [...c.slots]) {
        if (s.entry.slots.length === 0) continue
        this.release(s.entry)
        this.loose.add(s.entry.id)
      }
    }
    const entries: Entry[] = []
    for (const id of this.loose) {
      const object = this.objects.get(id)
      if (object === undefined || !canRest(object)) continue
      const geometry = object.facesMesh.geometry
      entries.push({
        id,
        object,
        slots: [],
        index: geometry.getIndex(),
        uvVersion: (geometry.getAttribute('uv') as THREE.BufferAttribute | undefined)?.version ?? 0,
        state: 'resting',
      })
    }
    // (One that cannot rest is drawn on its own until it is built again.)
    this.loose.clear()
    this.childrenStale = true
    if (entries.length === 0) return

    // Parts by kind and look, objects near each other next to each other.
    const looks = new Map<string, { of: THREE.Material; visible: boolean; pieces: Piece[] }[]>()
    for (const e of this.inSpace(entries)) {
      for (const p of piecesOf(e)) {
        const m = materialOf(p.part, p.materialIndex)
        const kind = p.source !== null ? 'f' : p.part === e.object.edgesLines ? 'e' : 't'
        const key = `${kind}|${lookKey(m)}`
        const same = looks.get(key) ?? []
        if (same.length === 0) looks.set(key, same)
        const look = same.find((l) => l.visible === p.part.visible && sameLook(l.of, m))
        if (look !== undefined) look.pieces.push(p)
        else same.push({ of: m, visible: p.part.visible, pieces: [p] })
      }
    }
    for (const same of looks.values()) {
      for (const { pieces } of same) {
        let run: Piece[] = []
        let vertices = 0
        for (const p of pieces) {
          if (run.length > 0 && vertices + p.vertexCount > CHUNK_VERTICES) {
            this.build(run)
            run = []
            vertices = 0
          }
          run.push(p)
          vertices += p.vertexCount
        }
        if (run.length > 0) this.build(run)
      }
    }
    for (const e of entries) {
      this.entries.set(e.id, e)
      this.setState(e, this.stateOf(e))
    }
  }

  /** The entries along a space-filling curve through their middles. */
  private inSpace(entries: readonly Entry[]): Entry[] {
    const middles = entries.map((e) => {
      const g = e.object.facesMesh.geometry
      if (g.boundingBox === null) g.computeBoundingBox()
      return (g.boundingBox as THREE.Box3).getCenter(new THREE.Vector3())
    })
    const box = new THREE.Box3().setFromPoints(middles)
    const size = box.getSize(new THREE.Vector3())
    const cell = (v: number, lo: number, extent: number): number =>
      extent > 0 ? Math.min(1023, Math.floor(((v - lo) / extent) * 1024)) : 0
    const place = middles.map((m) =>
      spread(cell(m.x, box.min.x, size.x)) |
      (spread(cell(m.y, box.min.y, size.y)) << 1) |
      (spread(cell(m.z, box.min.z, size.z)) << 2),
    )
    return entries.map((_, i) => i).sort((a, b) => place[a] - place[b] || a - b).map((i) => entries[i])
  }

  private build(pieces: readonly Piece[]): void {
    let vertexCount = 0
    let indexCount = 0
    for (const p of pieces) {
      vertexCount += p.vertexCount
      indexCount += p.count
    }
    const faces = pieces[0].source !== null
    const first = materialOf(pieces[0].part, pieces[0].materialIndex) as THREE.MeshPhongMaterial
    // Texture coordinates only where a texture reads them.
    const names: [string, number][] = !faces
      ? [['position', 3]]
      : first.map != null || first.normalMap != null
        ? [['position', 3], ['normal', 3], ['color', 3], ['uv', 2]]
        : [['position', 3], ['normal', 3], ['color', 3]]
    const geometry = new THREE.BufferGeometry()
    for (const [name, size] of names) {
      const out = new Float32Array(vertexCount * size)
      let at = 0
      for (const p of pieces) {
        const from = (p.part.geometry.getAttribute(name) as THREE.BufferAttribute | undefined)?.array as Float32Array | undefined
        if (from !== undefined && from.length > 0) {
          if (p.vertices === null) out.set(from.subarray(0, p.vertexCount * size), at)
          else p.vertices.forEach((v, i) => { for (let k = 0; k < size; k++) out[at + i * size + k] = from[v * size + k] })
        }
        at += p.vertexCount * size
      }
      geometry.setAttribute(name, new THREE.BufferAttribute(out, size))
    }
    const index = new THREE.BufferAttribute(new Uint32Array(indexCount), 1)
    index.setUsage(THREE.DynamicDrawUsage)
    geometry.setIndex(index)
    const drawable = faces ? new THREE.Mesh(geometry, first) : new THREE.LineSegments(geometry, first)
    drawable.name = 'ObjectChunk'
    drawable.matrixAutoUpdate = false
    drawable.parent = this.root
    if (drawable instanceof THREE.Mesh) this.applyLayers(drawable)
    const chunk: Chunk = { drawable, index, slots: new Set(), built: pieces.length, lead: null }
    let base = 0
    let at = 0
    for (const p of pieces) {
      const slot: Slot = {
        entry: p.entry, part: p.part, materialIndex: p.materialIndex,
        base, source: p.source, from: p.from, count: p.count, at, drawn: false,
      }
      this.write(chunk, slot, true)
      chunk.slots.add(slot)
      p.entry.slots.push({ chunk, slot })
      base += p.vertexCount
      at += p.count
    }
    index.clearUpdateRanges()
    geometry.computeBoundingSphere()
    this.chunks.add(chunk)
    this.setLead(chunk, this.vote(chunk, () => true))
  }

  private applyLayers(mesh: THREE.Mesh): void {
    for (const [layer, on] of this.facesLayers) {
      if (on) mesh.layers.enable(layer)
      else mesh.layers.disable(layer)
    }
  }
}

/** The parts of an object: its faces by material, its edges, its tangent
 *  edges. */
function piecesOf(e: Entry): Piece[] {
  const { facesMesh, edgesLines, tangentLines } = e.object
  const out: Piece[] = []
  const geometry = facesMesh.geometry
  const index = (geometry.getIndex() as THREE.BufferAttribute).array
  const vertexCount = (geometry.getAttribute('position') as THREE.BufferAttribute).count
  const groups = Array.isArray(facesMesh.material) && geometry.groups.length > 0
    ? geometry.groups
    : [{ start: 0, count: index.length, materialIndex: 0 }]
  for (const g of groups) {
    const count = Math.min(g.count, index.length - g.start)
    if (count <= 0) continue
    const piece = { entry: e, part: facesMesh, materialIndex: g.materialIndex ?? 0 }
    if (groups.length === 1) {
      out.push({ ...piece, source: index, from: g.start, count, vertices: null, vertexCount })
      continue
    }
    // Only the vertices this material's faces use, numbered anew.
    const place = new Map<number, number>()
    const source = new Uint32Array(count)
    for (let i = 0; i < count; i++) {
      const v = index[g.start + i]
      let n = place.get(v)
      if (n === undefined) {
        n = place.size
        place.set(v, n)
      }
      source[i] = n
    }
    out.push({ ...piece, source, from: 0, count, vertices: Uint32Array.from(place.keys()), vertexCount: place.size })
  }
  for (const lines of [edgesLines, tangentLines]) {
    const count = (lines?.geometry.getAttribute('position') as THREE.BufferAttribute | undefined)?.count ?? 0
    if (lines === null || count === 0) continue
    out.push({ entry: e, part: lines, materialIndex: 0, source: null, from: 0, count, vertices: null, vertexCount: count })
  }
  return out
}
