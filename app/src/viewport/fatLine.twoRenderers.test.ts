// @vitest-environment jsdom
/**
 * Two canvases alive at once. Fat lines need their canvas's pixel size, and a
 * print pass scales their widths; both must stay with the canvas that owns the
 * lines. A fat-line context holds that state: the default one serves the main
 * viewport (the free functions the tools call), and a renderer given its own
 * context creates every line in it.
 */
import { readFileSync } from 'node:fs'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { beforeEach, describe, expect, it } from 'vitest'
import * as THREE from 'three'
import { LineSegments2 } from 'three/examples/jsm/lines/LineSegments2.js'
import type { LineMaterial } from 'three/examples/jsm/lines/LineMaterial.js'
import type { Scene as WasmScene } from '../wasm/loader'
import {
  createFatLineContext,
  defaultFatLineContext,
  disposeFatSegments,
  getFatLineResolution,
  makeFatSegments,
  setFatLineWidthScale,
  updateFatLineResolutions,
} from './fatLine'
import { SceneRenderer } from './SceneRenderer'

const SEGMENT = [0, 0, 0, 1, 0, 0]
const STYLE = { color: 0xff0000, widthPx: 2 }

const material = (line: LineSegments2): LineMaterial => line.material as LineMaterial
const resolutionOf = (line: LineSegments2): number[] => material(line).resolution.toArray()

beforeEach(() => {
  updateFatLineResolutions(1000, 800)
  setFatLineWidthScale(1)
})

describe('SPEC(D16): fat-line contexts', () => {
  it('each context keeps its own resolution, and new lines are born at it', () => {
    const viewer = createFatLineContext()
    const main = makeFatSegments(SEGMENT, STYLE)
    viewer.updateResolutions(300, 200)
    const early = viewer.makeSegments(SEGMENT, STYLE)

    expect(resolutionOf(main)).toEqual([1000, 800])
    expect(resolutionOf(early)).toEqual([300, 200])
    expect(viewer.getResolution()).toEqual({ width: 300, height: 200 })
    expect(getFatLineResolution()).toEqual({ width: 1000, height: 800 })

    updateFatLineResolutions(1600, 900)
    expect(resolutionOf(main)).toEqual([1600, 900])
    expect(resolutionOf(early)).toEqual([300, 200])
    expect(resolutionOf(viewer.makeSegments(SEGMENT, STYLE))).toEqual([300, 200])

    viewer.updateResolutions(320, 240)
    expect(resolutionOf(early)).toEqual([320, 240])
    expect(resolutionOf(main)).toEqual([1600, 900])
    expect(resolutionOf(makeFatSegments(SEGMENT, STYLE))).toEqual([1600, 900])
    disposeFatSegments(main)
  })

  it("a print pass's width scale stays in its own context", () => {
    const viewer = createFatLineContext()
    const main = makeFatSegments(SEGMENT, STYLE)
    const other = viewer.makeSegments(SEGMENT, STYLE)

    setFatLineWidthScale(4)
    expect(material(main).linewidth).toBe(8)
    expect(material(other).linewidth).toBe(2)
    setFatLineWidthScale(1)
    expect(material(main).linewidth).toBe(2)

    viewer.setWidthScale(3)
    viewer.setWidthScale(3)
    expect(material(other).linewidth).toBe(6)
    expect(material(main).linewidth).toBe(2)
    viewer.setWidthScale(1)
    expect(material(other).linewidth).toBe(2)
    disposeFatSegments(main)
  })

  it('a width already in device pixels is left alone in any context', () => {
    const viewer = createFatLineContext()
    const line = viewer.makeSegments(SEGMENT, { ...STYLE, absoluteWidth: true })
    viewer.setWidthScale(5)
    expect(material(line).linewidth).toBe(2)
  })

  it('the free functions are the default context', () => {
    const line = makeFatSegments(SEGMENT, STYLE)
    defaultFatLineContext.updateResolutions(640, 480)
    expect(resolutionOf(line)).toEqual([640, 480])
    expect(getFatLineResolution()).toEqual({ width: 640, height: 480 })
    defaultFatLineContext.setWidthScale(2)
    expect(material(line).linewidth).toBe(4)
    defaultFatLineContext.setWidthScale(1)
    defaultFatLineContext.disposeSegments(line)
    updateFatLineResolutions(1, 2)
    expect(resolutionOf(line)).toEqual([640, 480])
  })

  it('a disposed line leaves its registry', () => {
    const viewer = createFatLineContext()
    viewer.updateResolutions(300, 200)
    const line = viewer.makeSegments(SEGMENT, STYLE)
    viewer.disposeSegments(line)
    viewer.updateResolutions(10, 20)
    viewer.setWidthScale(7)
    expect(resolutionOf(line)).toEqual([300, 200])
    expect(material(line).linewidth).toBe(2)
  })
})

/** One world sketch and one linear dimension: enough to make the renderer
 * draw sketch lines, a sketch highlight, a draft highlight, a hover overlay
 * and dimension lines. */
function lineScene(): WasmScene {
  return {
    sketch_ids: () => BigUint64Array.from([1n]),
    sketch_lines: () => new Float32Array(SEGMENT),
    sketch_regions: () => new BigUint64Array(),
    instance_ids: () => new BigUint64Array(),
    component_ids: () => new BigUint64Array(),
    component_rendered_sketches: () => new BigUint64Array(),
    annotation_ids: () => BigUint64Array.from([1n]),
    annotation_kind: () => 'linear',
    annotation_detached: () => false,
    annotation_anchor_point: (_: bigint, which: number) => Float64Array.from(which === 0 ? [0, 0, 0] : [10, 0, 0]),
    annotation_offset: () => Float64Array.from([0, 5, 0]),
    annotation_plane: () => Float64Array.from([0, 0, 0, 0, 0, 1]),
    annotation_text_override: () => undefined,
    annotation_text: () => undefined,
  } as unknown as WasmScene
}

function drawEverything(renderer: SceneRenderer): void {
  renderer.refreshAllSketches()
  renderer.refreshAnnotations()
  renderer.setSelectedSketches([1n])
  renderer.setSelectedDraft(new Float32Array(SEGMENT))
  renderer.setHoverHighlight({
    objects: [],
    instances: [],
    member: null,
    sketches: [1n],
    sketchInstance: null,
    draftSegments: new Float32Array(SEGMENT),
    guide: null,
  })
}

function fatLines(root: THREE.Object3D): LineSegments2[] {
  const out: LineSegments2[] = []
  root.traverse((o) => {
    if (o instanceof LineSegments2) out.push(o)
  })
  return out
}

describe('SPEC(D16): two renderers alive at once', () => {
  it("each renderer's lines follow only the context it was given", () => {
    const context = createFatLineContext()
    context.updateResolutions(300, 200)
    const mainRoot = new THREE.Scene()
    const viewerRoot = new THREE.Scene()
    const main = new SceneRenderer(mainRoot, lineScene())
    const viewer = new SceneRenderer(viewerRoot, lineScene(), { fatLines: context })
    drawEverything(main)
    drawEverything(viewer)

    const mainLines = fatLines(mainRoot)
    const viewerLines = fatLines(viewerRoot)
    // Sketch, sketch highlight, draft highlight, two hover overlays, dimension.
    expect(viewerLines.length).toBeGreaterThanOrEqual(6)
    expect(mainLines.length).toBe(viewerLines.length)
    for (const line of mainLines) expect(resolutionOf(line)).toEqual([1000, 800])
    for (const line of viewerLines) expect(resolutionOf(line)).toEqual([300, 200])
    const widths = viewerLines.map((l) => material(l).linewidth)

    updateFatLineResolutions(2000, 1500)
    setFatLineWidthScale(3)
    expect(viewerLines.map((l) => material(l).linewidth)).toEqual(widths)
    for (const line of viewerLines) expect(resolutionOf(line)).toEqual([300, 200])
    for (const line of mainLines) expect(resolutionOf(line)).toEqual([2000, 1500])
    setFatLineWidthScale(1)

    context.updateResolutions(310, 210)
    for (const line of viewerLines) expect(resolutionOf(line)).toEqual([310, 210])
    for (const line of mainLines) expect(resolutionOf(line)).toEqual([2000, 1500])

    // Lines a rebuild makes later stay in the renderer's own context.
    drawEverything(viewer)
    drawEverything(main)
    for (const line of fatLines(viewerRoot)) expect(resolutionOf(line)).toEqual([310, 210])
    for (const line of fatLines(mainRoot)) expect(resolutionOf(line)).toEqual([2000, 1500])

    main.dispose()
    viewer.dispose()
  })

  it('SceneRenderer makes and disposes lines only through its context', () => {
    // Covers the paths the scene above does not reach (section cuts, the
    // imprint overlay, guides' neighbors): none may use the default context's
    // free functions, or call a method of the default context, which is only
    // the fallback for a host that passes none.
    const source = readFileSync(resolve(dirname(fileURLToPath(import.meta.url)), 'SceneRenderer.ts'), 'utf8')
    expect(source).not.toMatch(/\b(makeFatSegments|disposeFatSegments)\s*\(/)
    expect(source).not.toMatch(/\bdefaultFatLineContext\s*(\??\.|\[)/)
  })
})
