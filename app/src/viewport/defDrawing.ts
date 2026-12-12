/**
 * defDrawing — drawing inside component definitions, built once per
 * definition-owned sketch and drawn once per placement.
 *
 * A component that holds drawings can be placed a very large number of times,
 * so nothing here transforms points per placement. A `DefDrawBatch` holds one
 * sketch's segments and region fills, in the sketch's own coordinates, plus
 * one row (a 3×4 matrix) per placement:
 *
 *  - lines are one draw: an instanced fat-line quad, `segments × rows`
 *    instances, whose vertex shader (a patched `LineMaterial`) reads the
 *    segment, the placement matrix and the placed instance's visible and dim
 *    state from float textures;
 *  - region fills are a lit and a dimmed `THREE.InstancedMesh` per region; a
 *    row is written into one of them and degenerate in the other, or
 *    degenerate in both when hidden.
 *
 * The batch objects' own geometry says nothing about where they draw, so they
 * report empty bounds and `makeDrawingBounds` stands in for all of them.
 */
/* oxlint-disable lingui/no-unlocalized-strings -- GLSL source and object names */
import * as THREE from 'three'
import { LineSegmentsGeometry } from 'three/examples/jsm/lines/LineSegmentsGeometry.js'
import type { LineMaterial } from 'three/examples/jsm/lines/LineMaterial.js'

/** The texture side every WebGL2 implementation supports. */
export const DEFAULT_MAX_TEXTURE_SIZE = 2048

/** Texels per segment (start, end) and per placement row (three matrix rows
 *  and the instance slot). */
const SEGMENT_TEXELS = 2
const ROW_TEXELS = 4
/** Keeps `segments × rows` of one draw inside a signed 32-bit count. */
const MAX_INSTANCES_PER_DRAW = 2 ** 30
/** Just after everything at three's default order, and before the axes. */
const FILL_RENDER_ORDER = 0.001

/**
 * The substrings of three's line shaders that the placement patch replaces,
 * with what replaces them. A three upgrade that rewords one fails the test
 * that checks them against `ShaderLib.line`, not the picture.
 */
export const LINE_VERTEX_PATCHES: ReadonlyArray<readonly [string, string]> = [
  [
    'attribute vec3 instanceStart;',
    /* glsl */ `
    uniform highp sampler2D hewSegments;
    uniform highp sampler2D hewPlacements;
    uniform highp sampler2D hewStates;
    uniform int hewSegmentCount;
    varying float vHewDim;
    vec4 hewTexel( highp sampler2D map, const in int i ) {
      int w = textureSize( map, 0 ).x;
      return texelFetch( map, ivec2( i % w, i / w ), 0 );
    }`,
  ],
  ['attribute vec3 instanceEnd;', ''],
  [
    'vec4 start = modelViewMatrix * vec4( instanceStart, 1.0 );',
    /* glsl */ `
    int hewSegment = gl_InstanceID % hewSegmentCount;
    int hewRow = ( gl_InstanceID / hewSegmentCount ) * 4;
    int hewSlot = int( hewTexel( hewPlacements, hewRow + 3 ).x + 0.5 );
    vec4 hewState = hewTexel( hewStates, hewSlot );
    if ( hewState.x < 0.5 ) { gl_Position = vec4( 2.0, 2.0, 2.0, 1.0 ); return; }
    vHewDim = hewState.y;
    vec4 hewM0 = hewTexel( hewPlacements, hewRow );
    vec4 hewM1 = hewTexel( hewPlacements, hewRow + 1 );
    vec4 hewM2 = hewTexel( hewPlacements, hewRow + 2 );
    vec4 hewA = vec4( hewTexel( hewSegments, hewSegment * 2 ).xyz, 1.0 );
    vec4 hewB = vec4( hewTexel( hewSegments, hewSegment * 2 + 1 ).xyz, 1.0 );
    vec4 start = modelViewMatrix * vec4( dot( hewM0, hewA ), dot( hewM1, hewA ), dot( hewM2, hewA ), 1.0 );`,
  ],
  [
    'vec4 end = modelViewMatrix * vec4( instanceEnd, 1.0 );',
    'vec4 end = modelViewMatrix * vec4( dot( hewM0, hewB ), dot( hewM1, hewB ), dot( hewM2, hewB ), 1.0 );',
  ],
]

export const LINE_FRAGMENT_PATCHES: ReadonlyArray<readonly [string, string]> = [
  ['uniform float opacity;', 'uniform float opacity;\n    varying float vHewDim;'],
  ['float alpha = opacity;', 'float alpha = opacity * vHewDim;'],
]

function patchShader(source: string, patches: ReadonlyArray<readonly [string, string]>): string {
  return patches.reduce((out, [from, to]) => out.replace(from, () => to), source)
}

function floatTexture(texels: number, maxTextureSize: number): THREE.DataTexture {
  const width = textureWidth(maxTextureSize)
  const height = Math.max(1, Math.ceil(texels / width))
  const texture = new THREE.DataTexture(new Float32Array(width * height * 4), width, height, THREE.RGBAFormat, THREE.FloatType)
  texture.needsUpdate = true
  return texture
}

/** The largest power of two no larger than `maxTextureSize` (and than the
 *  default, which keeps a short texture from being needlessly wide). */
function textureWidth(maxTextureSize: number): number {
  return 2 ** Math.floor(Math.log2(Math.min(maxTextureSize, DEFAULT_MAX_TEXTURE_SIZE)))
}

/**
 * One texel per placed instance that draws anything: R is 1 when it is
 * visible, G the factor its lines' opacity takes. Shared by every batch.
 */
export class DefInstanceStates {
  readonly texture: THREE.DataTexture
  private readonly data: Float32Array

  constructor(count: number, maxTextureSize: number) {
    this.texture = floatTexture(count, maxTextureSize)
    this.data = this.texture.image.data as Float32Array
    for (let slot = 0; slot < count; slot++) this.set(slot, true, 1)
  }

  set(slot: number, visible: boolean, dim: number): void {
    const v = visible ? 1 : 0
    if (this.data[slot * 4] === v && this.data[slot * 4 + 1] === Math.fround(dim)) return
    this.data[slot * 4] = v
    this.data[slot * 4 + 1] = dim
    this.texture.needsUpdate = true
  }

  visible(slot: number): boolean {
    return this.data[slot * 4] === 1
  }

  dim(slot: number): number {
    return this.data[slot * 4 + 1]
  }

  dispose(): void {
    this.texture.dispose()
  }
}

/** One draw of a batch's lines: a run of segments over a run of rows. */
export interface DefLinePart {
  mesh: THREE.Mesh<THREE.InstancedBufferGeometry, LineMaterial>
  firstSegment: number
  segmentCount: number
  firstRow: number
  rowCount: number
  segments: THREE.DataTexture
  placements: THREE.DataTexture
}

/** One region of the sketch, placed once per row. */
export interface DefFill {
  region: bigint
  lit: THREE.InstancedMesh<THREE.BufferGeometry, THREE.MeshBasicMaterial>
  dim: THREE.InstancedMesh<THREE.BufferGeometry, THREE.MeshBasicMaterial>
}

export interface DefDrawBatchInit {
  /** Segment endpoints, six numbers a segment, in the sketch's coordinates. */
  segments: Float32Array
  /** Triangle positions per region, in the sketch's coordinates. */
  fills: { region: bigint; positions: Float32Array }[]
  /** Row-major 3×4 placement matrices, twelve numbers a row (double
   *  precision: they are rebased before they reach single precision). */
  matrices: number[]
  /** The instance slot of each row. */
  slots: number[]
  states: DefInstanceStates
  makeLineMaterial: () => LineMaterial
  makeFillMaterial: () => THREE.MeshBasicMaterial
  maxTextureSize: number
}

const _resolution = new THREE.Vector4()
const _matrix = new THREE.Matrix4()
const noRaycast = (): void => {}

/** An object whose geometry does not say where it draws reports no bounds;
 *  `makeDrawingBounds` answers for it. */
function reportNoBounds(object: THREE.Object3D): void {
  const bounded = object as THREE.Object3D & { boundingBox: THREE.Box3 | null; computeBoundingBox: () => void }
  const empty = new THREE.Box3()
  bounded.boundingBox = empty
  bounded.computeBoundingBox = () => {
    bounded.boundingBox = empty
  }
  object.frustumCulled = false
  object.raycast = noRaycast
}

export class DefDrawBatch {
  readonly rowCount: number
  readonly lines: DefLinePart[] = []
  readonly fills: DefFill[] = []
  /** The batch's local origin: row translations are stored relative to it, so
   *  that a model far from the world origin cancels in double precision (in
   *  `modelViewMatrix`) rather than in the shader. */
  private readonly anchor: THREE.Vector3
  /** Twelve numbers a row, relative to `anchor`. */
  private readonly rows: Float64Array

  constructor(init: DefDrawBatchInit) {
    this.rowCount = init.slots.length
    this.anchor = new THREE.Vector3(init.matrices[3] ?? 0, init.matrices[7] ?? 0, init.matrices[11] ?? 0)
    this.rows = Float64Array.from(init.matrices)
    for (let r = 0; r < this.rowCount; r++) {
      this.rows[r * 12 + 3] -= this.anchor.x
      this.rows[r * 12 + 7] -= this.anchor.y
      this.rows[r * 12 + 11] -= this.anchor.z
    }
    for (const fill of init.fills) this.fills.push(this._makeFill(fill, init))
    this._makeLines(init)
  }

  private _makeFill(fill: { region: bigint; positions: Float32Array }, init: DefDrawBatchInit): DefFill {
    const geometry = new THREE.BufferGeometry()
    geometry.setAttribute('position', new THREE.BufferAttribute(fill.positions, 3))
    const mesh = (): DefFill['lit'] => {
      const m = new THREE.InstancedMesh(geometry, init.makeFillMaterial(), this.rowCount)
      m.position.copy(this.anchor)
      m.updateMatrixWorld()
      reportNoBounds(m)
      // A fill is composited over its lines, dimmed or not: lines that are
      // not dimmed are opaque and drawn first anyway, and this keeps the
      // blended ones (an editing context is open) in the same order.
      m.renderOrder = FILL_RENDER_ORDER
      return m
    }
    const out = { region: fill.region, lit: mesh(), dim: mesh() }
    for (let r = 0; r < this.rowCount; r++) {
      this._writeFillRow(out.lit, r, true)
      this._writeFillRow(out.dim, r, false)
    }
    return out
  }

  private _makeLines(init: DefDrawBatchInit): void {
    const segmentTotal = init.segments.length / 6
    if (segmentTotal === 0 || this.rowCount === 0) return
    const width = textureWidth(init.maxTextureSize)
    const height = init.maxTextureSize
    const segmentCapacity = Math.floor((width * height) / SEGMENT_TEXELS)
    const quad = new LineSegmentsGeometry()
    for (let firstSegment = 0; firstSegment < segmentTotal; firstSegment += segmentCapacity) {
      const segmentCount = Math.min(segmentCapacity, segmentTotal - firstSegment)
      const rowCapacity = Math.max(1, Math.min(Math.floor((width * height) / ROW_TEXELS), Math.floor(MAX_INSTANCES_PER_DRAW / segmentCount)))
      for (let firstRow = 0; firstRow < this.rowCount; firstRow += rowCapacity) {
        const rowCount = Math.min(rowCapacity, this.rowCount - firstRow)
        this.lines.push(this._makeLinePart(init, quad, firstSegment, segmentCount, firstRow, rowCount))
      }
    }
    quad.dispose()
  }

  private _makeLinePart(
    init: DefDrawBatchInit,
    quad: LineSegmentsGeometry,
    firstSegment: number,
    segmentCount: number,
    firstRow: number,
    rowCount: number,
  ): DefLinePart {
    const segments = floatTexture(segmentCount * SEGMENT_TEXELS, init.maxTextureSize)
    const segmentData = segments.image.data as Float32Array
    for (let i = 0; i < segmentCount * 2; i++) {
      const at = (firstSegment * 2 + i) * 3
      segmentData[i * 4] = init.segments[at]
      segmentData[i * 4 + 1] = init.segments[at + 1]
      segmentData[i * 4 + 2] = init.segments[at + 2]
    }
    const placements = floatTexture(rowCount * ROW_TEXELS, init.maxTextureSize)
    const placementData = placements.image.data as Float32Array
    for (let r = 0; r < rowCount; r++) {
      const at = r * ROW_TEXELS * 4
      placementData.set(this.rows.subarray((firstRow + r) * 12, (firstRow + r) * 12 + 12), at)
      placementData[at + 12] = init.slots[firstRow + r]
    }

    const geometry = new THREE.InstancedBufferGeometry()
    geometry.setIndex(quad.index)
    geometry.setAttribute('position', quad.getAttribute('position'))
    geometry.setAttribute('uv', quad.getAttribute('uv'))
    geometry.instanceCount = segmentCount * rowCount

    const material = init.makeLineMaterial()
    material.vertexShader = patchShader(material.vertexShader, LINE_VERTEX_PATCHES)
    material.fragmentShader = patchShader(material.fragmentShader, LINE_FRAGMENT_PATCHES)
    material.uniforms.hewSegments = { value: segments }
    material.uniforms.hewPlacements = { value: placements }
    material.uniforms.hewStates = { value: init.states.texture }
    material.uniforms.hewSegmentCount = { value: segmentCount }

    const mesh = new THREE.Mesh(geometry, material)
    mesh.position.copy(this.anchor)
    mesh.updateMatrixWorld()
    reportNoBounds(mesh)
    // What `LineSegments2` does: the width is in pixels of whatever is being
    // rendered into, a print page included.
    mesh.onBeforeRender = (renderer) => {
      renderer.getViewport(_resolution)
      material.resolution.set(_resolution.z, _resolution.w)
    }
    return { mesh, firstSegment, segmentCount, firstRow, rowCount, segments, placements }
  }

  /** Write one row of a fill mesh: placed, or collapsed to a point. */
  private _writeFillRow(mesh: DefFill['lit'], row: number, drawn: boolean): void {
    const m = this.rows
    const o = row * 12
    const k = drawn ? 1 : 0
    _matrix.set(
      k * m[o], k * m[o + 1], k * m[o + 2], m[o + 3],
      k * m[o + 4], k * m[o + 5], k * m[o + 6], m[o + 7],
      k * m[o + 8], k * m[o + 9], k * m[o + 10], m[o + 11],
      0, 0, 0, 1,
    )
    mesh.setMatrixAt(row, _matrix)
    mesh.instanceMatrix.needsUpdate = true
  }

  /** Put rows `start..start+count` in the lit or the dimmed fill mesh, or in
   *  neither when hidden. */
  setFillRows(start: number, count: number, visible: boolean, dimmed: boolean): void {
    for (const fill of this.fills) {
      for (let r = start; r < start + count; r++) {
        this._writeFillRow(fill.lit, r, visible && !dimmed)
        this._writeFillRow(fill.dim, r, visible && dimmed)
      }
    }
  }

  objects(): THREE.Object3D[] {
    return [...this.fills.flatMap((f) => [f.lit, f.dim]), ...this.lines.map((l) => l.mesh)]
  }

  dispose(disposeLineMaterial: (material: LineMaterial) => void): void {
    for (const fill of this.fills) {
      fill.lit.geometry.dispose()
      fill.lit.material.dispose()
      fill.dim.material.dispose()
      fill.lit.dispose()
      fill.dim.dispose()
    }
    for (const part of this.lines) {
      part.mesh.geometry.dispose()
      disposeLineMaterial(part.mesh.material)
      part.segments.dispose()
      part.placements.dispose()
    }
  }
}

/**
 * The object that carries the placed drawing's extent for everything that
 * walks the scene graph (zoom extents, view framing, print layout): it draws
 * nothing, and its object-level bounding box is whatever `worldBox` answers.
 * Set `boundingBox` to null when that answer changes.
 */
export function makeDrawingBounds(worldBox: (target: THREE.Box3) => THREE.Box3): THREE.Mesh & { boundingBox: THREE.Box3 | null } {
  const material = new THREE.MeshBasicMaterial({ visible: false })
  const mesh = new THREE.Mesh(new THREE.BufferGeometry(), material) as unknown as THREE.Mesh & {
    boundingBox: THREE.Box3 | null
    computeBoundingBox: () => void
  }
  mesh.name = 'DefDrawingBounds'
  mesh.boundingBox = null
  mesh.computeBoundingBox = () => {
    mesh.boundingBox = worldBox(new THREE.Box3())
  }
  mesh.frustumCulled = false
  mesh.raycast = noRaycast
  return mesh
}
