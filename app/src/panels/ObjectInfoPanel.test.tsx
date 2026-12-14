/**
 * ObjectInfoPanel — draft-ref (the drawing on a plane — planeUnits.ts)
 * selection: one kind word (Shape / Line / Region, or the Outliner's Circle /
 * Arc / Polygon for a single drawn curve) with a subtitle for where it is
 * drawn (on an object, on the ground, or just "drawing"), a Points row, and — for a selection made only of facets of ONE circle — an editable
 * Segments field that re-facets the circle through a draft. It is checked
 * BEFORE the whole-sketch branch it would otherwise fall into (a draft ref
 * carries no sketch handle).
 *
 * A plain JS object stands in for the wasm Scene (the panel imports the type
 * only, erased at runtime — the same convention ComponentsPanel.test.tsx /
 * scenePanels.test.tsx use), so no wasm/loader mock is required.
 */
import { kernelErrorMessage } from '../kernelErrors'
import { render, screen, fireEvent, within, act } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { ObjectInfoPanel } from './ObjectInfoPanel'
import type { Scene as WasmScene } from '../wasm/loader'
import type { NodeRef } from './treeModel'
import { setLengthUnit, formatLength } from '../settings/units'
import { setBusy } from '../api/busyState'

// eslint-disable-next-line @typescript-eslint/no-explicit-any
function makeScene(overrides: Record<string, any> = {}): WasmScene {
  return {
    top_level_nodes: () => [],
    group_members: () => [],
    object_name: () => undefined,
    object_drawing_planes: () => new Float64Array(0),
    ...overrides,
  } as unknown as WasmScene
}

const baseProps = {
  docRev: 0,
  onNameChanged: vi.fn(),
  onGeometryChanged: vi.fn(),
  onTagsChanged: vi.fn(),
  onSelectMany: vi.fn(),
}


// ---------------------------------------------------------------------------
// A plane-listing double. Every plane is described by its canonical context
// string; `plane_units_json` lists the units on it, and `pick_plane_unit`
// answers the kernel's curve key for a circle facet from its midpoint.
// ---------------------------------------------------------------------------

type Pt = [number, number, number]
const hex = (n: number): string => n.toString(16).padStart(16, '0')
interface PEdge { key: number; a: Pt; b: Pt; store: object; circle?: boolean; polygon?: boolean }
interface PUnit { key: number; edges: PEdge[]; /** Circle radius listed as null (a stretched instance). */ ellipse?: boolean }
interface PRegion { key: number; outer: Pt[] }
interface PState { units: PUnit[]; regions?: PRegion[] }

const CURVE = 0xc1
const RUN = 0xd1
const GROUND = '{"plane":[0,0,0,0,0,1]}'
const FACE = '{"plane":[0,0,0.5,0,0,1]}'
const topo = (object: number) => ({ kind: 'topology', object })
const free = (sketch: number) => ({ kind: 'free', sketch })

/** A closed square of four plain lines, keys base..base+3. */
function square(base: number, z: number, store: object): PEdge[] {
  const c: Pt[] = [[0, 0, z], [1, 0, z], [1, 1, z], [0, 1, z]]
  return c.map((p, i) => ({ key: base + i, a: p, b: c[(i + 1) % 4], store }))
}
/** A circle of `n` facet edges, keys base..base+n-1. */
function circleFacets(n: number, base: number, z: number, store: object): PEdge[] {
  return Array.from({ length: n }, (_v, i) => {
    const t0 = (2 * Math.PI * i) / n
    const t1 = (2 * Math.PI * (i + 1)) / n
    return {
      key: base + i,
      a: [Math.cos(t0), Math.sin(t0), z] as Pt,
      b: [Math.cos(t1), Math.sin(t1), z] as Pt,
      store,
      circle: true,
    }
  })
}

/** The curve RUNS of a unit: its circle facets form one run (curve key CURVE),
 *  its polygon sides another (curve key CURVE + 1). */
function curvesOf(u: PUnit): object[] {
  const out: object[] = []
  const circ = u.edges.filter((e) => e.circle)
  const poly = u.edges.filter((e) => e.polygon)
  if (circ.length > 0) {
    out.push({ key: hex(RUN), curve_key: hex(CURVE), kind: 'circle', center: [0, 0, circ[0].a[2]], radius: u.ellipse === true ? null : 1, edges: circ.map((e) => hex(e.key)) })
  }
  if (poly.length > 0) {
    out.push({ key: hex(RUN + 1), curve_key: hex(CURVE + 1), kind: 'polygon', center: [0, 0, poly[0].a[2]], radius: 1, edges: poly.map((e) => hex(e.key)) })
  }
  return out
}

function planeFake(byCtx: Record<string, PState>) {
  const json = (st: PState): string =>
    JSON.stringify({
      units: st.units.map((u) => ({
        key: hex(u.key),
        edges: u.edges.map((e) => ({
          key: hex(e.key),
          a: e.a,
          b: e.b,
          store: e.store,
          curve: e.circle ? { center: [0, 0, e.a[2]], radius: u.ellipse === true ? null : 1 } : null,
        })),
        curves: curvesOf(u),
      })),
      regions: (st.regions ?? []).map((r) => ({ key: hex(r.key), outer: r.outer, holes: [], over: null, extrude: null })),
    })
  return {
    plane_units_json: (ctx: string) => {
      const st = byCtx[ctx]
      if (st === undefined) throw new Error('StalePlane')
      return json(st)
    },
    pick_plane_unit: (ctx: string, ray: Float64Array) => {
      const st = byCtx[ctx]
      if (st === undefined) return 'null'
      for (const u of st.units) for (const e of u.edges) {
        const mx = (e.a[0] + e.b[0]) / 2
        const my = (e.a[1] + e.b[1]) / 2
        if (Math.abs(mx - ray[0]) < 1e-9 && Math.abs(my - ray[1]) < 1e-9) {
          return JSON.stringify({ edge: hex(e.key), unit: hex(u.key), curve: e.circle ? hex(CURVE) : null })
        }
      }
      return 'null'
    },
  }
}

const draftRef = (kind: NodeRef['kind'], ctx: string, key: number): NodeRef => ({ kind, id: BigInt(key), ctx, key: hex(key) })

const panelScene = (byCtx: Record<string, PState>, extra: Record<string, unknown> = {}) =>
  makeScene({
    top_level_nodes: () => [{ kind: 'object', id: 1n }],
    object_name: (id: bigint) => (id === 1n ? 'Panel' : undefined),
    ...planeFake(byCtx),
    ...extra,
  })

describe('ObjectInfoPanel — drawn-thing selection', () => {
  const onFace: Record<string, PState> = {
    [FACE]: {
      units: [{ key: 10, edges: square(1, 0.5, topo(1)) }],
      regions: [{ key: 30, outer: [[0, 0, 0.5], [1, 0, 0.5], [1, 1, 0.5], [0, 1, 0.5]] }],
    },
  }

  it('a Shape on an object: Type "Shape", store "on Panel", Name "Shape on Panel", a Points row', () => {
    const scene = panelScene(onFace)
    render(<ObjectInfoPanel {...baseProps} scene={scene} selectedIds={[draftRef('draft-island', FACE, 10)]} />)
    expect(screen.getByText('Shape')).toBeInTheDocument()
    expect(screen.getByTestId('object-info-store')).toHaveTextContent('on Panel')
    expect(screen.getByText('Shape on Panel')).toBeInTheDocument()
    expect(screen.getByText('Points')).toBeInTheDocument()
    expect(screen.getByText('4')).toBeInTheDocument() // the square's 4 vertices
  })

  it('a Line on an object: Type "Line", Name "Line on Panel", 2 points', () => {
    const scene = panelScene(onFace)
    render(<ObjectInfoPanel {...baseProps} scene={scene} selectedIds={[draftRef('draft-edge', FACE, 2)]} />)
    expect(screen.getByText('Line')).toBeInTheDocument()
    expect(screen.getByText('Line on Panel')).toBeInTheDocument()
    expect(screen.getByText('2')).toBeInTheDocument() // the edge's 2 vertices
  })

  it('a Line shows a Length row in the display units; a 0.0106 m line reads 10.6 mm like the measurement box', () => {
    setLengthUnit('mm')
    try {
      const scene = panelScene({
        [FACE]: { units: [{ key: 10, edges: [{ key: 2, a: [0, 0, 0.5], b: [0.0106, 0, 0.5], store: topo(1) }] }] },
      })
      render(<ObjectInfoPanel {...baseProps} scene={scene} selectedIds={[draftRef('draft-edge', FACE, 2)]} />)
      expect(screen.getByText('Length')).toBeInTheDocument()
      expect(screen.getByTestId('object-info-length')).toHaveTextContent(formatLength(0.0106))
      expect(screen.getByTestId('object-info-length').textContent).toBe('10.6 mm')
    } finally {
      setLengthUnit('m')
    }
  })

  it('a curve shows Length as the sum of its edges; a Shape and a Region show none', () => {
    const edges = circleFacets(24, 100, 0.5, topo(1))
    const scene = panelScene({
      [FACE]: {
        units: [{ key: 10, edges }, { key: 11, edges: square(1, 0.5, topo(1)) }],
        regions: [{ key: 30, outer: [[0, 0, 0.5], [1, 0, 0.5], [1, 1, 0.5], [0, 1, 0.5]] }],
      },
    })
    const sum = edges.reduce((n, e) => n + Math.hypot(e.b[0] - e.a[0], e.b[1] - e.a[1], e.b[2] - e.a[2]), 0)
    const view = render(<ObjectInfoPanel {...baseProps} scene={scene} selectedIds={[draftRef('draft-curve', FACE, CURVE)]} />)
    expect(screen.getByTestId('object-info-length')).toHaveTextContent(formatLength(sum))
    view.rerender(<ObjectInfoPanel {...baseProps} scene={scene} selectedIds={[draftRef('draft-island', FACE, 11)]} />)
    expect(screen.queryByText('Length')).not.toBeInTheDocument()
    view.rerender(<ObjectInfoPanel {...baseProps} scene={scene} selectedIds={[draftRef('draft-region', FACE, 30)]} />)
    expect(screen.queryByText('Length')).not.toBeInTheDocument()
  })

  it('a Region on an object: Type "Region", Name "Region on Panel"', () => {
    const scene = panelScene(onFace)
    render(<ObjectInfoPanel {...baseProps} scene={scene} selectedIds={[draftRef('draft-region', FACE, 30)]} />)
    expect(screen.getByText('Region')).toBeInTheDocument()
    expect(screen.getByText('Region on Panel')).toBeInTheDocument()
  })

  it('a circle on an object takes the Outliner\'s name: Type "Circle", Name "Circle on Panel"', () => {
    const scene = panelScene({ [FACE]: { units: [{ key: 10, edges: circleFacets(24, 100, 0.5, topo(1)) }] } })
    const view = render(<ObjectInfoPanel {...baseProps} scene={scene} selectedIds={[draftRef('draft-curve', FACE, CURVE)]} />)
    expect(screen.getByText('Circle')).toBeInTheDocument()
    expect(screen.getByText('Circle on Panel')).toBeInTheDocument()
    expect(screen.getByTestId('object-info-store')).toHaveTextContent('on Panel')
    // The same circle picked by its Outliner row (the whole shape).
    view.rerender(<ObjectInfoPanel {...baseProps} scene={scene} selectedIds={[draftRef('draft-island', FACE, 10)]} />)
    expect(screen.getByText('Circle')).toBeInTheDocument()
    expect(screen.getByText('Circle on Panel')).toBeInTheDocument()
  })

  it('a polygon on an object reads "Polygon", whether its curve or its Outliner row is selected', () => {
    const edges: PEdge[] = square(1, 0.5, topo(1)).map((e) => ({ ...e, polygon: true }))
    const scene = panelScene({ [FACE]: { units: [{ key: 10, edges }] } })
    const view = render(<ObjectInfoPanel {...baseProps} scene={scene} selectedIds={[draftRef('draft-curve', FACE, CURVE + 1)]} />)
    expect(screen.getByText('Polygon')).toBeInTheDocument()
    expect(screen.getByText('Polygon on Panel')).toBeInTheDocument()
    view.rerender(<ObjectInfoPanel {...baseProps} scene={scene} selectedIds={[draftRef('draft-island', FACE, 10)]} />)
    expect(screen.getByText('Polygon')).toBeInTheDocument()
    expect(screen.getByText('Polygon on Panel')).toBeInTheDocument()
  })

  it('an open run of a circle reads "Arc"', () => {
    const scene = panelScene({ [FACE]: { units: [{ key: 10, edges: circleFacets(24, 100, 0.5, topo(1)).slice(0, 6) }] } })
    render(<ObjectInfoPanel {...baseProps} scene={scene} selectedIds={[draftRef('draft-curve', FACE, CURVE)]} />)
    expect(screen.getByText('Arc')).toBeInTheDocument()
    expect(screen.getByText('Arc on Panel')).toBeInTheDocument()
  })

  it('a circle that is part of a larger shape still reads "Circle" when only the circle is selected', () => {
    const edges = [...circleFacets(24, 100, 0.5, topo(1)), ...square(1, 0.5, topo(1))]
    const scene = panelScene({ [FACE]: { units: [{ key: 10, edges }] } })
    render(<ObjectInfoPanel {...baseProps} scene={scene} selectedIds={[draftRef('draft-curve', FACE, CURVE)]} />)
    expect(screen.getByText('Circle')).toBeInTheDocument()
    expect(screen.getByText('Circle on Panel')).toBeInTheDocument()
  })

  it('a drawing on the ground reads "on the ground"; any other free drawing reads "drawing"', () => {
    const OTHER = '{"plane":[0,0,2,0,0,1]}'
    const scene = panelScene({
      [GROUND]: { units: [{ key: 10, edges: square(1, 0, free(5)) }] },
      [OTHER]: { units: [{ key: 11, edges: square(1, 2, free(6)) }] },
    })
    const view = render(<ObjectInfoPanel {...baseProps} scene={scene} selectedIds={[draftRef('draft-island', GROUND, 10)]} />)
    expect(screen.getByTestId('object-info-store')).toHaveTextContent('on the ground')
    expect(screen.getByText('Shape on the ground')).toBeInTheDocument()
    view.rerender(<ObjectInfoPanel {...baseProps} scene={scene} selectedIds={[draftRef('draft-island', OTHER, 11)]} />)
    expect(screen.getByTestId('object-info-store')).toHaveTextContent('drawing')
    expect(screen.getByText('Shape drawing')).toBeInTheDocument()
  })

  it('a mixed shape (topology + free edges) is labelled by its object', () => {
    const edges = square(1, 0, topo(1))
    edges[2].store = free(5)
    edges[3].store = free(5)
    const scene = panelScene({ [GROUND]: { units: [{ key: 10, edges }] } })
    render(<ObjectInfoPanel {...baseProps} scene={scene} selectedIds={[draftRef('draft-island', GROUND, 10)]} />)
    expect(screen.getByTestId('object-info-store')).toHaveTextContent('on Panel')
  })

  it('renders only the kind label — no Points row, no store — for a stale ref', () => {
    const scene = panelScene({ [FACE]: { units: [] } }) // the shape is gone (pushed, dissolved, re-cut)
    render(<ObjectInfoPanel {...baseProps} scene={scene} selectedIds={[draftRef('draft-island', FACE, 999)]} />)
    expect(screen.getAllByText('Shape').length).toBeGreaterThan(0)
    expect(screen.queryByText('Points')).not.toBeInTheDocument()
    expect(screen.queryByTestId('object-info-store')).not.toBeInTheDocument()
  })

  it('renders nothing editable for a drawn shape — no Tags section, no Segments', () => {
    const scene = panelScene(onFace)
    render(<ObjectInfoPanel {...baseProps} scene={scene} selectedIds={[draftRef('draft-island', FACE, 10)]} />)
    expect(screen.queryByText('Tags')).not.toBeInTheDocument()
    expect(screen.queryByLabelText('Add tag')).not.toBeInTheDocument()
    expect(screen.queryByLabelText('Segments')).not.toBeInTheDocument()
  })
})

describe('ObjectInfoPanel — Segments of a circle drawn on a face', () => {
  const circleState = (n = 24): Record<string, PState> => ({
    [FACE]: { units: [{ key: 10, edges: circleFacets(n, 100, 0.5, topo(1)) }] },
  })
  /** A scene whose `draft_refacet_curve` rebuilds the circle at n facets under
   *  a NEW unit key, the way the kernel replaces them. */
  function refacetScene(state: Record<string, PState>, refacet?: () => void) {
    const draftBegin = vi.fn(() => 7n)
    const draftRefacet = vi.fn((_d: bigint, _curve: bigint, n: number) => {
      if (refacet) return refacet()
      state[FACE] = { units: [{ key: 99, edges: circleFacets(n, 500, 0.5, topo(1)) }] }
    })
    const draftEnd = vi.fn(() => '{"objects":[1],"sketches":[],"kept_as_sketch":[]}')
    const draftCancel = vi.fn()
    const scene = panelScene(state, {
      draft_begin_ctx: draftBegin,
      draft_refacet_curve: draftRefacet,
      draft_end: draftEnd,
      draft_cancel: draftCancel,
    })
    return { scene, draftBegin, draftRefacet, draftEnd, draftCancel }
  }
  const CURVE_SEL = [draftRef('draft-curve', FACE, CURVE)]

  it('shows the circle\'s current facet count in the Segments field, for a curve, a shape, or one facet of it', () => {
    const scene = panelScene(circleState(24))
    const view = render(<ObjectInfoPanel {...baseProps} scene={scene} selectedIds={CURVE_SEL} />)
    expect((screen.getByLabelText('Segments') as HTMLInputElement).value).toBe('24')
    view.rerender(<ObjectInfoPanel {...baseProps} scene={scene} selectedIds={[draftRef('draft-island', FACE, 10)]} />)
    expect((screen.getByLabelText('Segments') as HTMLInputElement).value).toBe('24')
    view.rerender(<ObjectInfoPanel {...baseProps} scene={scene} selectedIds={[draftRef('draft-edge', FACE, 105)]} />)
    expect((screen.getByLabelText('Segments') as HTMLInputElement).value).toBe('24')
  })

  it('shows no Segments field for edges with no circle (a plain line or polygon side)', () => {
    const scene = panelScene({ [FACE]: { units: [{ key: 10, edges: square(1, 0.5, topo(1)) }] } })
    render(<ObjectInfoPanel {...baseProps} scene={scene} selectedIds={[draftRef('draft-island', FACE, 10)]} />)
    expect(screen.queryByLabelText('Segments')).not.toBeInTheDocument()
  })

  it('shows no Segments field for a null-radius circle (an ellipse in a stretched instance)', () => {
    const scene = panelScene({ [FACE]: { units: [{ key: 10, edges: circleFacets(24, 100, 0.5, topo(1)), ellipse: true }] } })
    render(<ObjectInfoPanel {...baseProps} scene={scene} selectedIds={CURVE_SEL} />)
    expect(screen.queryByLabelText('Segments')).not.toBeInTheDocument()
  })

  it('shows no Segments field for a regular polygon (a polygon run has no facet count)', () => {
    const edges: PEdge[] = square(1, 0.5, topo(1)).map((e) => ({ ...e, polygon: true }))
    const scene = panelScene({ [FACE]: { units: [{ key: 10, edges }] } })
    render(<ObjectInfoPanel {...baseProps} scene={scene} selectedIds={[draftRef('draft-island', FACE, 10)]} />)
    expect(screen.queryByLabelText('Segments')).not.toBeInTheDocument()
  })

  it('shows no Segments field for a shape that mixes circle facets with plain lines', () => {
    const edges = [...circleFacets(24, 100, 0.5, topo(1)), ...square(1, 0.5, topo(1))]
    const scene = panelScene({ [FACE]: { units: [{ key: 10, edges }] } })
    render(<ObjectInfoPanel {...baseProps} scene={scene} selectedIds={[draftRef('draft-island', FACE, 10)]} />)
    expect(screen.queryByLabelText('Segments')).not.toBeInTheDocument()
  })

  it('re-facets through ONE draft on the circle\'s plane and re-points a curve selection at the same key', () => {
    const { scene, draftBegin, draftRefacet, draftEnd } = refacetScene(circleState(24))
    const onSelectMany = vi.fn()
    const onGeometryChanged = vi.fn()
    const onNameChanged = vi.fn()
    render(
      <ObjectInfoPanel {...baseProps} onSelectMany={onSelectMany} onGeometryChanged={onGeometryChanged} onNameChanged={onNameChanged} scene={scene} selectedIds={CURVE_SEL} />,
    )
    const input = screen.getByLabelText('Segments')
    fireEvent.change(input, { target: { value: '48' } })
    fireEvent.blur(input)

    expect(draftBegin).toHaveBeenCalledWith(FACE, 'Segments')
    expect(draftRefacet).toHaveBeenCalledWith(7n, BigInt(CURVE), 48)
    expect(draftEnd).toHaveBeenCalledWith(7n)
    // A curve keeps its key through the rebuild (centre and radius unchanged).
    expect(onSelectMany).toHaveBeenCalledWith([draftRef('draft-curve', FACE, CURVE)])
    expect(onGeometryChanged).toHaveBeenCalledTimes(1)
    expect(onNameChanged).not.toHaveBeenCalled()
  })

  it('a selected shape is re-pointed at the island holding the circle in the FRESH listing', () => {
    const { scene } = refacetScene(circleState(24))
    const onSelectMany = vi.fn()
    render(<ObjectInfoPanel {...baseProps} onSelectMany={onSelectMany} scene={scene} selectedIds={[draftRef('draft-island', FACE, 10)]} />)
    const input = screen.getByLabelText('Segments')
    fireEvent.change(input, { target: { value: '36' } })
    fireEvent.blur(input)
    // The old unit (key 10) is gone; the rebuilt circle lives in unit 99.
    expect(onSelectMany).toHaveBeenCalledWith([draftRef('draft-island', FACE, 99)])
  })

  it('Escape reverts the field to the current count without committing', () => {
    const { scene, draftBegin } = refacetScene(circleState(24))
    render(<ObjectInfoPanel {...baseProps} scene={scene} selectedIds={CURVE_SEL} />)
    const input = screen.getByLabelText('Segments') as HTMLInputElement
    fireEvent.change(input, { target: { value: '48' } })
    fireEvent.keyDown(input, { key: 'Escape' })
    expect(input.value).toBe('24')
    expect(draftBegin).not.toHaveBeenCalled()
  })

  it('refuses a count below the floor visibly, without touching the kernel', () => {
    const { scene, draftBegin, draftRefacet } = refacetScene(circleState(24))
    const onToast = vi.fn()
    render(<ObjectInfoPanel {...baseProps} onToast={onToast} scene={scene} selectedIds={CURVE_SEL} />)
    const input = screen.getByLabelText('Segments') as HTMLInputElement
    fireEvent.change(input, { target: { value: '3' } })
    fireEvent.blur(input)
    expect(draftBegin).not.toHaveBeenCalled()
    expect(draftRefacet).not.toHaveBeenCalled()
    expect(onToast).toHaveBeenCalledTimes(1)
    expect(onToast.mock.calls[0][1]).toBe('SegmentsBelowFloor')
    expect(input.value).toBe('24')
  })

  it('surfaces a kernel refusal as a toast, cancels the draft, and restores the field', () => {
    const { scene, draftCancel } = refacetScene(circleState(24), () => {
      throw new Error('CurveNotRefacetable: only a whole circle')
    })
    const onToast = vi.fn()
    const onSelectMany = vi.fn()
    render(<ObjectInfoPanel {...baseProps} onToast={onToast} onSelectMany={onSelectMany} scene={scene} selectedIds={CURVE_SEL} />)
    const input = screen.getByLabelText('Segments') as HTMLInputElement
    fireEvent.change(input, { target: { value: '96' } })
    fireEvent.blur(input)
    expect(onToast).toHaveBeenCalledTimes(1)
    expect(onToast.mock.calls[0][1]).toBe('CurveNotRefacetable')
    expect(draftCancel).toHaveBeenCalledWith(7n)
    expect(onSelectMany).not.toHaveBeenCalled()
    expect(input.value).toBe('24')
  })
})

describe('ObjectInfoPanel — annotation selection', () => {
  it('shows a selected leader text with its type and tag, read-only', () => {
    const scene = makeScene({
      annotation_kind: () => 'leader',
      annotation_text: () => 'Check clearance',
      annotation_tags: () => ['Notes/Review'],
    })
    render(<ObjectInfoPanel {...baseProps} scene={scene} selectedIds={[]} selectedAnnotations={[7n]} />)
    expect(screen.getByText('Check clearance')).toBeTruthy()
    expect(screen.getByText('Text')).toBeTruthy()
    expect(screen.getByText('Notes / Review')).toBeTruthy()
    expect(screen.queryByLabelText('Add tag')).toBeNull()
  })
})

describe('ObjectInfoPanel — guide selection', () => {
  it('shows a selected guide point read-only', () => {
    const scene = makeScene({ guide_kind: () => 'point', guide_tags: () => [] })
    render(<ObjectInfoPanel {...baseProps} scene={scene} selectedIds={[]} selectedGuides={[7n]} />)
    expect(screen.getByText('Guide point')).toBeTruthy()
    expect(screen.getByText('Guide')).toBeTruthy()
    expect(screen.queryByLabelText('Add tag')).toBeNull()
    // Same as annotations: an untagged guide shows no Tags row at all.
    expect(screen.queryByText('Tags')).toBeNull()
  })

  it('names a selected guide line', () => {
    const scene = makeScene({ guide_kind: () => 'line', guide_tags: () => [] })
    render(<ObjectInfoPanel {...baseProps} scene={scene} selectedIds={[]} selectedGuides={[7n]} />)
    expect(screen.getByText('Guide line')).toBeTruthy()
  })

  it('counts several guides and annotations per kind instead of showing one', () => {
    const scene = makeScene({ guide_kind: () => 'point', guide_tags: () => [], annotation_kind: () => 'linear' })
    render(<ObjectInfoPanel {...baseProps} scene={scene} selectedIds={[]} selectedGuides={[7n, 8n]} selectedAnnotations={[9n]} />)
    expect(screen.getByText('2 guides · 1 annotation')).toBeTruthy()
    expect(screen.queryByText('Guide point')).toBeNull()
  })

  it('switches to the per-kind count when a guide joins a one-object selection, and back', () => {
    const scene = makeScene({
      guide_kind: () => 'point',
      guide_tags: () => [],
      node_tags: () => [],
      node_parent: () => undefined,
      object_materials: () => [],
      object_solid: () => true,
      object_name: () => 'Door',
    })
    // The same selectedIds array across renders: only the guide changes.
    const ids = [{ kind: 'object' as const, id: 10n }]
    const view = render(<ObjectInfoPanel {...baseProps} scene={scene} selectedIds={ids} />)
    expect(screen.queryByText('1 object · 1 guide')).toBeNull()
    view.rerender(<ObjectInfoPanel {...baseProps} scene={scene} selectedIds={ids} selectedGuides={[7n]} />)
    expect(screen.getByText('1 object · 1 guide')).toBeTruthy()
    view.rerender(<ObjectInfoPanel {...baseProps} scene={scene} selectedIds={ids} />)
    expect(screen.queryByText('1 object · 1 guide')).toBeNull()
  })

  it('shows the tags of a tagged guide read-only', () => {
    const scene = makeScene({ guide_kind: () => 'line', guide_tags: () => ['Rig', 'Cameras/Wide'] })
    render(<ObjectInfoPanel {...baseProps} scene={scene} selectedIds={[]} selectedGuides={[7n]} />)
    expect(screen.getByText('Tags')).toBeTruthy()
    expect(screen.getByText('Rig')).toBeTruthy()
    expect(screen.getByText('Cameras / Wide')).toBeTruthy()
    expect(screen.queryByLabelText('Add tag')).toBeNull()
  })
})

describe('ObjectInfoPanel — selection path line', () => {
  // Kitchen(g1) > Base(g2) > Door(o10); Floor(o12) is top level.
  const parents = new Map<string, bigint>([['1:2', 1n], ['0:10', 2n]])
  const names: Record<string, string> = { '1': 'Kitchen', '2': 'Base Cabinets' }
  function pathScene() {
    return makeScene({
      top_level_nodes: () => [{ kind: 'group', id: 1n }, { kind: 'object', id: 12n }],
      group_members: (id: bigint) =>
        id === 1n ? [{ kind: 'group', id: 2n }] : id === 2n ? [{ kind: 'object', id: 10n }] : [],
      node_parent: (kind: number, id: bigint) => parents.get(`${kind}:${id}`),
      group_name: (id: bigint) => names[String(id)],
      node_tags: () => [],
      object_materials: () => [],
      object_solid: () => true,
      object_name: (id: bigint) => (id === 10n ? 'Door' : id === 12n ? 'Floor' : undefined),
    })
  }

  it('shows "in A › B" under Type for a nested object, each segment selecting that node', () => {
    const onSelectMany = vi.fn()
    render(
      <ObjectInfoPanel {...baseProps} onSelectMany={onSelectMany} scene={pathScene()} selectedIds={[{ kind: 'object', id: 10n }]} />,
    )
    const line = screen.getByTestId('object-info-path')
    expect(line.textContent).toBe('in Kitchen › Base Cabinets')
    fireEvent.click(screen.getByRole('button', { name: 'Kitchen' }))
    expect(onSelectMany).toHaveBeenCalledWith([{ kind: 'group', id: 1n }])
    fireEvent.click(screen.getByRole('button', { name: 'Base Cabinets' }))
    expect(onSelectMany).toHaveBeenLastCalledWith([{ kind: 'group', id: 2n }])
  })

  it('shows the line for a nested group too', () => {
    render(<ObjectInfoPanel {...baseProps} scene={pathScene()} selectedIds={[{ kind: 'group', id: 2n }]} />)
    expect(screen.getByTestId('object-info-path').textContent).toBe('in Kitchen')
  })

  it('shows no line for a top-level object', () => {
    render(<ObjectInfoPanel {...baseProps} scene={pathScene()} selectedIds={[{ kind: 'object', id: 12n }]} />)
    expect(screen.queryByTestId('object-info-path')).toBeNull()
  })

  it('names the open frames above a selection whose parent links the session erased, without making them buttons', () => {
    const erased = pathScene()
    ;(erased as unknown as { node_parent: () => undefined }).node_parent = () => undefined
    render(
      <ObjectInfoPanel
        {...baseProps}
        scene={erased}
        selectedIds={[{ kind: 'object', id: 10n }]}
        sessionStack={[{ node: { kind: 'group', id: 1n }, label: 'Kitchen' }]}
        sessionMembers={[{ kind: 'object', id: 10n }]}
      />,
    )
    expect(screen.getByTestId('object-info-path').textContent).toBe('in Kitchen')
    expect(screen.queryByRole('button', { name: 'Kitchen' })).toBeNull()
  })
})

describe('ObjectInfoPanel — whole sketch labels', () => {
  const sketchScene = (listed: bigint[]) =>
    makeScene({
      sketch_ids: () => listed,
      all_sketch_ids: () => listed,
      sketch_island_ids: (sid: bigint) => [sid * 10n],
    })
  it('numbers a listed sketch by its position', () => {
    render(<ObjectInfoPanel {...baseProps} scene={sketchScene([4n, 7n])} selectedIds={[{ kind: 'sketch', id: 7n }]} />)
    expect(screen.getByText('Sketch 2')).toBeInTheDocument()
  })
  it('an unplaced sketch reads "Sketch", never "Sketch 1"', () => {
    render(<ObjectInfoPanel {...baseProps} scene={sketchScene([4n])} selectedIds={[{ kind: 'sketch', id: 99n }]} />)
    // The Type row and the Name row both read the bare word.
    expect(screen.getAllByText('Sketch')).toHaveLength(2)
    expect(screen.queryByText('Sketch 1')).not.toBeInTheDocument()
  })
})

// ---------------------------------------------------------------------------
// Tag chips select the tag; the Materials row lists the union of paint.
// ---------------------------------------------------------------------------

describe('ObjectInfoPanel — tag chips', () => {
  function tagScene(tagsOf: (id: bigint) => string[]) {
    return makeScene({
      top_level_nodes: () => [{ kind: 'object', id: 1n }, { kind: 'object', id: 2n }],
      node_tags: (_k: number, id: bigint) => tagsOf(id),
      node_parent: () => undefined,
      object_solid: () => true,
      object_name: (id: bigint) => `Obj${id}`,
      object_materials: () => [],
    })
  }

  it('clicking a chip name selects that tag; the × removes without selecting', () => {
    const onSelectTag = vi.fn()
    const remove = vi.fn()
    const scene = tagScene(() => ['Structure/Roof'])
    render(
      <ObjectInfoPanel
        {...baseProps}
        onTagsChanged={baseProps.onTagsChanged}
        onSelectTag={onSelectTag}
        scene={{ ...scene, remove_node_tag: remove } as unknown as WasmScene}
        selectedIds={[{ kind: 'object', id: 1n }]}
      />,
    )
    fireEvent.click(screen.getByText('Structure / Roof'))
    expect(onSelectTag).toHaveBeenCalledWith(['Structure', 'Roof'])
    fireEvent.click(screen.getByLabelText('Remove tag Structure / Roof'))
    expect(remove).toHaveBeenCalledTimes(1)
    expect(onSelectTag).toHaveBeenCalledTimes(1)
  })

  it('chips in a multi-selection select the tag too', () => {
    const onSelectTag = vi.fn()
    render(
      <ObjectInfoPanel
        {...baseProps}
        onSelectTag={onSelectTag}
        scene={tagScene(() => ['Walls'])}
        selectedIds={[{ kind: 'object', id: 1n }, { kind: 'object', id: 2n }]}
      />,
    )
    fireEvent.click(screen.getByText('Walls'))
    expect(onSelectTag).toHaveBeenCalledWith(['Walls'])
  })
})

describe('ObjectInfoPanel — Materials row', () => {
  const MAT: Record<string, { name: string; rgb: [number, number, number] }> = {
    '10': { name: 'Red', rgb: [255, 0, 0] },
    '11': { name: 'Blue', rgb: [0, 0, 255] },
    '12': { name: 'Oak', rgb: [200, 150, 100] },
  }
  // o1: base Red + a Blue face. o2: Oak. o3: Oak + Red. o4: nothing.
  // g1 = {o2, g2{o3}}; component def 7 = {o1, o4}, instance 5 places it.
  const objectMats: Record<string, bigint[]> = { '1': [10n, 11n], '2': [12n], '3': [12n, 10n], '4': [] }
  function matScene(extra: Record<string, unknown> = {}) {
    return makeScene({
      top_level_nodes: () => [{ kind: 'object', id: 1n }, { kind: 'group', id: 1n }, { kind: 'instance', id: 5n }, { kind: 'object', id: 4n }],
      group_members: (id: bigint) =>
        id === 1n ? [{ kind: 'object', id: 2n }, { kind: 'group', id: 2n }] : id === 2n ? [{ kind: 'object', id: 3n }] : [],
      node_tags: () => [],
      node_parent: () => undefined,
      object_solid: () => true,
      object_name: (id: bigint) => `Obj${id}`,
      group_name: () => 'Grp',
      instance_name: () => undefined,
      instance_def: () => 7n,
      is_linked: () => false,
      component_name: () => 'Def',
      instances_of: () => [5n],
      instance_expanded_members: () => [1n, 4n],
      instance_expanded_inherited: () => [0xffff_ffff_ffff_ffffn, 0xffff_ffff_ffff_ffffn],
      instance_pose: () => undefined,
      object_materials: (id: bigint) => objectMats[String(id)] ?? [],
      material_info: (id: bigint) => {
        const m = MAT[String(id)]
        return m === undefined ? undefined : { name: () => m.name, r: () => m.rgb[0], g: () => m.rgb[1], b: () => m.rgb[2] }
      },
      ...extra,
    })
  }
  const names = () => screen.queryAllByTestId('material-entry').map((e) => e.textContent)

  it('lists an object\'s base material and per-face paint, each once', () => {
    render(<ObjectInfoPanel {...baseProps} scene={matScene()} selectedIds={[{ kind: 'object', id: 1n }]} />)
    expect(names()).toEqual(['Red', 'Blue'])
  })

  it('unions a group\'s painted objects recursively', () => {
    render(<ObjectInfoPanel {...baseProps} scene={matScene()} selectedIds={[{ kind: 'group', id: 1n }]} />)
    expect(names()).toEqual(['Oak', 'Red'])
  })

  it('unions a component instance\'s definition contents', () => {
    render(<ObjectInfoPanel {...baseProps} scene={matScene()} selectedIds={[{ kind: 'instance', id: 5n }]} />)
    expect(names()).toEqual(['Red', 'Blue'])
  })

  it('unions a multi-selection', () => {
    render(
      <ObjectInfoPanel {...baseProps} scene={matScene()} selectedIds={[{ kind: 'object', id: 1n }, { kind: 'group', id: 1n }]} />,
    )
    expect(names()).toEqual(['Red', 'Blue', 'Oak'])
  })

  it('shows "None" when nothing is painted', () => {
    render(<ObjectInfoPanel {...baseProps} scene={matScene()} selectedIds={[{ kind: 'object', id: 4n }]} />)
    expect(names()).toEqual([])
    expect(within(screen.getByTestId('object-info-materials')).getByText('None')).toBeTruthy()
  })

  it('clicking an entry selects that material; there is no remove control', () => {
    const onSelectMaterial = vi.fn()
    render(
      <ObjectInfoPanel {...baseProps} onSelectMaterial={onSelectMaterial} scene={matScene()} selectedIds={[{ kind: 'object', id: 1n }]} />,
    )
    fireEvent.click(screen.getByText('Blue'))
    expect(onSelectMaterial).toHaveBeenCalledWith(11n)
    expect(within(screen.getByTestId('object-info-materials')).queryByRole('button', { name: /remove|×/i })).toBeNull()
  })

  it('folds past 12 swatches into "+N more", which expands', () => {
    const many = Array.from({ length: 15 }, (_v, i) => BigInt(100 + i))
    const scene = matScene({
      object_materials: () => many,
      material_info: (id: bigint) => ({ name: () => `M${id}`, r: () => 1, g: () => 2, b: () => 3 }),
    })
    render(<ObjectInfoPanel {...baseProps} scene={scene} selectedIds={[{ kind: 'object', id: 1n }]} />)
    expect(names()).toHaveLength(12)
    fireEvent.click(screen.getByText('+3 more'))
    expect(names()).toHaveLength(15)
    expect(screen.queryByText(/more$/)).toBeNull()
  })

  it('folds again when the selection changes (the expanded state does not carry over)', () => {
    const many = Array.from({ length: 15 }, (_v, i) => BigInt(100 + i))
    const scene = matScene({
      object_materials: () => many,
      material_info: (id: bigint) => ({ name: () => `M${id}`, r: () => 1, g: () => 2, b: () => 3 }),
    })
    const { rerender } = render(<ObjectInfoPanel {...baseProps} scene={scene} selectedIds={[{ kind: 'object', id: 1n }]} />)
    fireEvent.click(screen.getByText('+3 more'))
    expect(names()).toHaveLength(15)
    rerender(<ObjectInfoPanel {...baseProps} scene={scene} selectedIds={[{ kind: 'object', id: 2n }]} />)
    expect(names()).toHaveLength(12)
    expect(screen.getByText('+3 more')).toBeTruthy()
  })
})

describe('ObjectInfoPanel — Volume, Surface area, and Size rows', () => {
  const measureJson = (volume: number | null, area: number, ext: [number, number, number]) =>
    JSON.stringify({ volume, area, bbox: { min: [0, 0, 0], max: ext }, extents: ext, leaf_count: 1, open_leaves: volume === null ? 1 : 0 })

  function measureScene(opts: {
    volume: number | null
    frame?: { extents: number[]; source: string }
    received?: Array<[number, bigint]>
  }) {
    return makeScene({
      node_tags: () => [],
      object_materials: () => [],
      node_parent: () => undefined,
      // The dash comes from the measure alone; the Model Health row is separate.
      object_solid: () => true,
      object_name: () => 'Board',
      group_name: () => 'Board',
      group_members: () => [],
      history_generation: () => 1,
      document_epoch: () => 0,
      measure_json: (kind: number, id: bigint) => {
        opts.received?.push([kind, id])
        return measureJson(opts.volume, 1.6, [1, 0.5, 0.2])
      },
      part_frame_json: () => {
        if (opts.frame === undefined) throw new Error('NoPartFrame')
        return JSON.stringify(opts.frame)
      },
    })
  }
  const sel = [{ kind: 'object', id: 1n } as NodeRef]

  it('shows_volume_area_and_size_for_a_solid', () => {
    setLengthUnit('m')
    render(<ObjectInfoPanel {...baseProps} scene={measureScene({ volume: 0.1 })} selectedIds={sel} />)
    expect(screen.getByTestId('measure-volume')).toHaveTextContent('100000 cm³')
    expect(screen.getByTestId('measure-area')).toHaveTextContent('1.6 m²')
    expect(screen.getByTestId('measure-size')).toHaveTextContent('1 m × 0.5 m × 0.2 m')
  })

  it('measures_the_selected_node_by_kind_and_id', () => {
    setLengthUnit('m')
    const received: Array<[number, bigint]> = []
    render(
      <ObjectInfoPanel
        {...baseProps}
        scene={measureScene({ volume: 0.1, received })}
        selectedIds={[{ kind: 'group', id: 7n } as NodeRef]}
      />,
    )
    expect(received).toContainEqual([1, 7n])
    expect(received.every(([k, i]) => k === 1 && i === 7n)).toBe(true)
  })

  it('size_uses_the_part_frame_when_it_answers', () => {
    setLengthUnit('m')
    const scene = measureScene({ volume: 0.1, frame: { extents: [1, 0.5, 0.2], source: 'attribute' } })
    render(<ObjectInfoPanel {...baseProps} scene={scene} selectedIds={sel} />)
    expect(screen.getByTestId('measure-size')).toHaveAttribute('title', 'Size along the part axes (set on this part)')
  })

  it('size_falls_back_to_the_world_box', () => {
    setLengthUnit('m')
    render(<ObjectInfoPanel {...baseProps} scene={measureScene({ volume: 0.1 })} selectedIds={sel} />)
    expect(screen.getByTestId('measure-size')).toHaveAttribute('title', 'Size along the world axes')
  })

  it('open_objects_show_a_dash_and_not_closed', () => {
    setLengthUnit('m')
    render(<ObjectInfoPanel {...baseProps} scene={measureScene({ volume: null })} selectedIds={sel} />)
    expect(screen.getByTestId('measure-volume')).toHaveTextContent('— Not closed')
    expect(screen.getByTestId('measure-area')).toHaveTextContent('1.6 m²')
  })

  it('rows_follow_the_unit_setting', () => {
    setLengthUnit('m')
    render(<ObjectInfoPanel {...baseProps} scene={measureScene({ volume: 0.1 })} selectedIds={sel} />)
    expect(screen.getByTestId('measure-volume')).toHaveTextContent('100000 cm³')
    act(() => setLengthUnit('dec_in'))
    try {
      expect(screen.getByTestId('measure-volume')).toHaveTextContent('3.531 ft³')
      expect(screen.getByTestId('measure-area')).toHaveTextContent('17.222 ft²')
    } finally {
      setLengthUnit('m')
    }
  })

  it('a multi-selection shows summed rows', () => {
    setLengthUnit('m')
    const scene = measureScene({ volume: 0.1 })
    render(
      <ObjectInfoPanel
        {...baseProps}
        scene={scene}
        selectedIds={[{ kind: 'object', id: 1n }, { kind: 'object', id: 2n }]}
      />,
    )
    expect(screen.getByTestId('measure-area')).toHaveTextContent('3.2 m²')
    expect(screen.getByTestId('measure-volume')).toHaveTextContent('200000 cm³')
  })
})

describe('ObjectInfoPanel — Locked checkbox and read-only fields (OW-1)', () => {
  /** Objects 1 (free) and 2 (locked), and 3 inside a locked group 9. */
  function lockScene(set: ReturnType<typeof vi.fn>) {
    const locked = new Set<string>(['0:2', '1:9'])
    const frozenBy = (kind: number, id: bigint) => {
      if (locked.has(`${kind}:${id}`)) return { kind: kind === 1 ? 'group' : 'object', id }
      if (kind === 0 && id === 3n) return { kind: 'group', id: 9n }
      return undefined
    }
    return makeScene({
      top_level_nodes: () => [{ kind: 'object', id: 1n }, { kind: 'object', id: 2n }, { kind: 'group', id: 9n }],
      group_members: (id: bigint) => (id === 9n ? [{ kind: 'object', id: 3n }] : []),
      node_tags: (_k: number, id: bigint) => (id === 2n || id === 3n ? ['Walls'] : []),
      node_parent: (_k: number, id: bigint) => (id === 3n ? 9n : undefined),
      object_solid: () => true,
      object_name: (id: bigint) => `Obj${id}`,
      group_name: () => undefined,
      object_materials: () => [],
      node_locked: (kind: number, id: bigint) => locked.has(`${kind}:${id}`),
      node_frozen: frozenBy,
      set_nodes_locked: set,
    })
  }
  const obj = (id: bigint): NodeRef => ({ kind: 'object', id })

  it('a free object shows an unchecked Locked box; ticking it locks the selection and tells the app', () => {
    const set = vi.fn()
    const onLockChanged = vi.fn()
    render(<ObjectInfoPanel {...baseProps} onLockChanged={onLockChanged} scene={lockScene(set)} selectedIds={[obj(1n)]} />)
    const box = within(screen.getByTestId('object-info-locked')).getByRole('checkbox') as HTMLInputElement
    expect(box.checked).toBe(false)
    fireEvent.click(box)
    expect(set).toHaveBeenCalledTimes(1)
    const [kinds, ids, locked] = set.mock.calls[0]
    expect(Array.from(kinds)).toEqual([0])
    expect(Array.from(ids)).toEqual([1n])
    expect(locked).toBe(true)
    expect(onLockChanged).toHaveBeenCalledTimes(1)
  })

  it('a locked object shows the box ticked, with its name and tags read-only', () => {
    const set = vi.fn()
    render(<ObjectInfoPanel {...baseProps} scene={lockScene(set)} selectedIds={[obj(2n)]} />)
    const box = within(screen.getByTestId('object-info-locked')).getByRole('checkbox') as HTMLInputElement
    expect(box.checked).toBe(true)
    expect((screen.getAllByRole('textbox')[0] as HTMLInputElement).readOnly).toBe(true)
    // The tag chip stays, with no × and no +.
    expect(screen.getByText('Walls')).toBeTruthy()
    expect(screen.queryByLabelText(/Remove tag/)).toBeNull()
    expect(screen.queryByLabelText('Add tag')).toBeNull()
    fireEvent.click(box)
    expect(set.mock.calls[0][2]).toBe(false)
  })

  it('a rename attempt on a locked object never reaches the kernel', () => {
    const rename = vi.fn()
    const scene = { ...lockScene(vi.fn()), set_node_name: rename } as unknown as WasmScene
    render(<ObjectInfoPanel {...baseProps} scene={scene} selectedIds={[obj(2n)]} />)
    const input = screen.getAllByRole('textbox')[0]
    fireEvent.blur(input)
    expect(rename).not.toHaveBeenCalled()
  })

  it('an object inside a locked group is read-only too, and says why', () => {
    render(<ObjectInfoPanel {...baseProps} scene={lockScene(vi.fn())} selectedIds={[obj(3n)]} />)
    const row = screen.getByTestId('object-info-locked')
    expect((within(row).getByRole('checkbox') as HTMLInputElement).checked).toBe(false)
    expect(within(row).getByText('Part of something that is locked.')).toBeTruthy()
    expect(screen.queryByLabelText('Add tag')).toBeNull()
  })

  it('a free object keeps its fields editable', () => {
    render(<ObjectInfoPanel {...baseProps} scene={lockScene(vi.fn())} selectedIds={[obj(1n)]} />)
    expect((screen.getAllByRole('textbox')[0] as HTMLInputElement).readOnly).toBe(false)
    expect(screen.getByLabelText('Add tag')).toBeTruthy()
  })

  it('a mixed multi-selection shows the box mixed; ticking locks everything', () => {
    const set = vi.fn()
    render(<ObjectInfoPanel {...baseProps} scene={lockScene(set)} selectedIds={[obj(1n), obj(2n)]} />)
    const box = within(screen.getByTestId('object-info-locked')).getByRole('checkbox') as HTMLInputElement
    expect(box.indeterminate).toBe(true)
    fireEvent.click(box)
    const [kinds, ids, locked] = set.mock.calls[0]
    expect(Array.from(kinds)).toEqual([0, 0])
    expect(Array.from(ids)).toEqual([1n, 2n])
    expect(locked).toBe(true)
  })

  it('a kernel refusal of the lock is toasted, not swallowed', () => {
    const onToast = vi.fn()
    const set = vi.fn(() => {
      throw new Error('ExplodeSessionScope: close the component first')
    })
    render(<ObjectInfoPanel {...baseProps} onToast={onToast} scene={lockScene(set)} selectedIds={[obj(1n)]} />)
    fireEvent.click(within(screen.getByTestId('object-info-locked')).getByRole('checkbox'))
    expect(onToast).toHaveBeenCalledTimes(1)
    expect(onToast.mock.calls[0][1]).toBe('ExplodeSessionScope')
  })

  it('tagging a multi-selection leaves the locked item behind and says so once', () => {
    const add = vi.fn()
    const onToast = vi.fn()
    const scene = { ...lockScene(vi.fn()), add_node_tag_many: add } as unknown as WasmScene
    render(<ObjectInfoPanel {...baseProps} onToast={onToast} scene={scene} selectedIds={[obj(1n), obj(2n)]} />)
    fireEvent.click(screen.getByLabelText('Add tag to all selected'))
    const input = screen.getByLabelText('New tag for all selected')
    fireEvent.change(input, { target: { value: 'Roof' } })
    fireEvent.keyDown(input, { key: 'Enter' })
    expect(add).toHaveBeenCalledTimes(1)
    expect(Array.from(add.mock.calls[0][1])).toEqual([1n])
    expect(onToast).toHaveBeenCalledWith('1 locked item was left alone.')
  })

  /** Instance 5 (free, shape 7) and instance 6 of the same shape inside locked group 9. */
  function sharedScene(rename: ReturnType<typeof vi.fn>, usedInLockedGroup: boolean) {
    return makeScene({
      top_level_nodes: () => [{ kind: 'instance', id: 5n }, { kind: 'group', id: 9n }],
      group_members: (id: bigint) => (id === 9n && usedInLockedGroup ? [{ kind: 'instance', id: 6n }] : []),
      node_tags: () => [],
      node_parent: (_k: number, id: bigint) => (id === 6n ? 9n : undefined),
      group_name: () => undefined,
      instance_name: () => undefined,
      instance_def: () => 7n,
      is_linked: () => false,
      component_name: () => 'Window',
      instances_of: () => (usedInLockedGroup ? [5n, 6n] : [5n]),
      instance_expanded_members: () => [],
      instance_expanded_inherited: () => [],
      instance_pose: () => undefined,
      object_materials: () => [],
      node_locked: (kind: number, id: bigint) => kind === 1 && id === 9n,
      node_frozen: (kind: number, id: bigint) =>
        kind === 1 && id === 9n ? { kind: 'group', id: 9n } : kind === 2 && id === 6n && usedInLockedGroup ? { kind: 'group', id: 9n } : undefined,
      set_component_name: rename,
    })
  }
  const defNameInput = () => screen.getByLabelText('Definition Name') as HTMLInputElement

  it('the Definition Name of an outside copy is read-only when its shape is used inside a locked group', () => {
    const rename = vi.fn()
    const onToast = vi.fn()
    render(<ObjectInfoPanel {...baseProps} onToast={onToast} scene={sharedScene(rename, true)} selectedIds={[{ kind: 'instance', id: 5n }]} />)
    expect(defNameInput().readOnly).toBe(true)
    fireEvent.blur(defNameInput())
    expect(rename).not.toHaveBeenCalled()
  })

  it('the Definition Name stays editable when the shape is used nowhere locked', () => {
    const rename = vi.fn()
    render(<ObjectInfoPanel {...baseProps} scene={sharedScene(rename, false)} selectedIds={[{ kind: 'instance', id: 5n }]} />)
    expect(defNameInput().readOnly).toBe(false)
  })

  it("a kernel lock refusal from a rename is toasted with its code, not thrown", () => {
    const rename = vi.fn(() => {
      throw new Error('LockedNodeViaSharedShape: the shape is used inside a locked group')
    })
    const onToast = vi.fn()
    render(<ObjectInfoPanel {...baseProps} onToast={onToast} scene={sharedScene(rename, false)} selectedIds={[{ kind: 'instance', id: 5n }]} />)
    fireEvent.change(defNameInput(), { target: { value: 'Door' } })
    expect(() => fireEvent.blur(defNameInput())).not.toThrow()
    expect(onToast).toHaveBeenCalledTimes(1)
    expect(onToast.mock.calls[0][0]).toBe(kernelErrorMessage('LockedNodeViaSharedShape', ''))
    expect(onToast.mock.calls[0][1]).toBe('LockedNodeViaSharedShape')
  })
})

describe('ObjectInfoPanel — a linked Object reads as a plain Object', () => {
  /** Instance 5 places definition 7 (one Object, 1); `placements` share it. */
  function linkedScene(placements: bigint[], over: Record<string, unknown> = {}) {
    return makeScene({
      top_level_nodes: () => [{ kind: 'object', id: 2n }, ...placements.map((id) => ({ kind: 'instance', id }))],
      node_tags: () => [],
      node_parent: () => undefined,
      object_solid: () => true,
      object_name: () => undefined,
      group_name: () => undefined,
      instance_name: () => undefined,
      instance_def: () => 7n,
      is_linked: (id: bigint) => placements.includes(id),
      component_name: () => undefined,
      component_member_objects: () => [1n],
      component_has_nested_members: () => false,
      owner_definition: () => undefined,
      instances_of: () => placements,
      definition_usage: () => placements.length,
      instance_expanded_members: () => [],
      instance_expanded_inherited: () => [],
      instance_pose: () => undefined,
      object_materials: () => [],
      smooth_level: () => 0,
      node_locked: () => false,
      node_frozen: () => undefined,
      ...over,
    })
  }
  const sel5: NodeRef[] = [{ kind: 'instance', id: 5n }]

  it('Type reads Object with a clickable (N linked) that selects every copy', () => {
    const onSelectMany = vi.fn()
    render(<ObjectInfoPanel {...baseProps} onSelectMany={onSelectMany} scene={linkedScene([5n, 6n, 8n])} selectedIds={sel5} />)
    expect(screen.queryByText(/Linked cop/i)).toBeNull()
    expect(screen.queryByText('Copies')).toBeNull()
    const count = screen.getByTestId('object-info-linked-count')
    expect(count.textContent).toBe('(3 linked)')
    fireEvent.click(count)
    expect(onSelectMany).toHaveBeenCalledWith([
      { kind: 'instance', id: 5n },
      { kind: 'instance', id: 6n },
      { kind: 'instance', id: 8n },
    ])
  })

  it('the count includes a copy nested in a component, but the click selects only the top-level ones', () => {
    const onSelectMany = vi.fn()
    const scene = linkedScene([5n, 6n, 8n], { owner_definition: (_k: number, id: bigint) => (id === 8n ? 99n : undefined) })
    render(<ObjectInfoPanel {...baseProps} onSelectMany={onSelectMany} scene={scene} selectedIds={sel5} />)
    const count = screen.getByTestId('object-info-linked-count')
    expect(count.textContent).toBe('(3 linked)')
    fireEvent.click(count)
    expect(onSelectMany).toHaveBeenCalledWith([
      { kind: 'instance', id: 5n },
      { kind: 'instance', id: 6n },
    ])
  })

  it('a set that is down to one shows nothing extra', () => {
    render(<ObjectInfoPanel {...baseProps} scene={linkedScene([5n])} selectedIds={sel5} />)
    expect(screen.queryByTestId('object-info-linked-count')).toBeNull()
    expect(screen.queryByText(/linked/i)).toBeNull()
  })

  it('a linked set of Groups reads Group', () => {
    const scene = linkedScene([5n, 6n], { component_has_nested_members: () => true, component_member_objects: () => [] })
    render(<ObjectInfoPanel {...baseProps} scene={scene} selectedIds={sel5} />)
    expect(screen.getByText('Group')).toBeTruthy()
    expect(screen.getByTestId('object-info-linked-count').textContent).toBe('(2 linked)')
  })

  it('has no Unlink or Make component button, no Copies row, and one Name field', () => {
    render(<ObjectInfoPanel {...baseProps} scene={linkedScene([5n, 6n])} selectedIds={sel5} />)
    expect(screen.queryByRole('button', { name: 'Unlink' })).toBeNull()
    expect(screen.queryByRole('button', { name: /Make component/i })).toBeNull()
    expect(screen.queryByTestId('object-info-copies')).toBeNull()
    expect(screen.queryByLabelText('Definition Name')).toBeNull()
    expect(screen.queryByLabelText('Name (all copies)')).toBeNull()
  })

  it('offers every row a plain Object gets: Type, Locked, Tags, Materials, Geometry, and Smooth/Soften as the plain Object does', () => {
    const plain = render(<ObjectInfoPanel {...baseProps} scene={linkedScene([5n, 6n])} selectedIds={[{ kind: 'object', id: 1n }]} />)
    const rows = (c: HTMLElement) => ({
      locked: c.querySelector('[data-testid="object-info-locked"]') !== null,
      materials: c.querySelector('[data-testid="object-info-materials"]') !== null,
      geometry: c.textContent!.includes('Solid'),
      smooth: c.querySelector('[data-smooth-section]') !== null,
      soften: c.querySelector('[data-soften-section]') !== null,
      tags: c.textContent!.includes('Tags'),
    })
    const plainRows = rows(plain.container)
    plain.unmount()
    const linked = render(<ObjectInfoPanel {...baseProps} scene={linkedScene([5n, 6n])} selectedIds={sel5} />)
    expect(rows(linked.container)).toEqual(plainRows)
    expect(plainRows.locked && plainRows.materials && plainRows.geometry && plainRows.tags).toBe(true)
  })
})

describe('ObjectInfoPanel — a node from a newer Hew (future-proof-files, section 5)', () => {
  const obj = (id: bigint): NodeRef => ({ kind: 'object', id })
  // Object 1: read-only by newer data. Object 2: read-only and user-locked.
  // Object 3: free but its row holds approximate newer data. Object 4: free.
  function newerScene(set: ReturnType<typeof vi.fn>) {
    const newer = new Set(['0:1', '0:2'])
    return makeScene({
      top_level_nodes: () => [obj(1n), obj(2n), obj(3n), obj(4n)],
      node_tags: () => [],
      node_parent: () => undefined,
      object_solid: () => true,
      object_name: (id: bigint) => `Obj${id}`,
      group_name: () => undefined,
      object_materials: () => [],
      node_locked: (kind: number, id: bigint) => kind === 0 && id === 2n,
      node_frozen: (kind: number, id: bigint) => (newer.has(`${kind}:${id}`) ? { kind: 'object', id } : undefined),
      node_frozen_reason: (kind: number, id: bigint) => (newer.has(`${kind}:${id}`) ? 'newer' : undefined),
      node_newer_json: (kind: number, id: bigint) => {
        if (newer.has(`${kind}:${id}`)) return JSON.stringify({ since: '9.9.0', readonly: true, approx: false })
        if (kind === 0 && id === 3n) return JSON.stringify({ since: '9.9.0', readonly: false, approx: true })
        return undefined
      },
      set_nodes_locked: set,
    })
  }

  it('a newer-only object: Locked unchecked and disabled, the line says where it is from, name read-only', () => {
    render(<ObjectInfoPanel {...baseProps} scene={newerScene(vi.fn())} selectedIds={[obj(1n)]} />)
    const box = within(screen.getByTestId('object-info-locked')).getByRole('checkbox') as HTMLInputElement
    expect(box.checked).toBe(false)
    expect(box.disabled).toBe(true)
    expect(screen.getByTestId('object-info-newer').textContent).toBe('From Hew 9.9. Read-only in this version.')
    expect((screen.getAllByRole('textbox')[0] as HTMLInputElement).readOnly).toBe(true)
    expect(screen.queryByText('Part of something that is locked.')).toBeNull()
  })

  it('newer and user-locked: Locked checked and enabled, same line', () => {
    const set = vi.fn()
    render(<ObjectInfoPanel {...baseProps} scene={newerScene(set)} selectedIds={[obj(2n)]} />)
    const box = within(screen.getByTestId('object-info-locked')).getByRole('checkbox') as HTMLInputElement
    expect(box.checked).toBe(true)
    expect(box.disabled).toBe(false)
    expect(screen.getByTestId('object-info-newer').textContent).toBe('From Hew 9.9. Read-only in this version.')
    fireEvent.click(box)
    expect(set.mock.calls[0][2]).toBe(false)
  })

  it('an approximate node that is still editable says "Shown approximately." and nothing else', () => {
    render(<ObjectInfoPanel {...baseProps} scene={newerScene(vi.fn())} selectedIds={[obj(3n)]} />)
    expect(screen.getByTestId('object-info-approx').textContent).toBe('Shown approximately.')
    expect(screen.queryByTestId('object-info-newer')).toBeNull()
    const box = within(screen.getByTestId('object-info-locked')).getByRole('checkbox') as HTMLInputElement
    expect(box.disabled).toBe(false)
  })

  it('a plain object carries neither line', () => {
    render(<ObjectInfoPanel {...baseProps} scene={newerScene(vi.fn())} selectedIds={[obj(4n)]} />)
    expect(screen.queryByTestId('object-info-newer')).toBeNull()
    expect(screen.queryByTestId('object-info-approx')).toBeNull()
  })

  it('a mixed selection locks only the plain nodes, never the read-only ones', () => {
    const set = vi.fn()
    render(<ObjectInfoPanel {...baseProps} scene={newerScene(set)} selectedIds={[obj(1n), obj(4n)]} />)
    const box = within(screen.getByTestId('object-info-locked')).getByRole('checkbox') as HTMLInputElement
    expect(box.disabled).toBe(false)
    fireEvent.click(box)
    expect(set).toHaveBeenCalledTimes(1)
    expect(Array.from(set.mock.calls[0][1] as BigUint64Array)).toEqual([4n])
    expect(set.mock.calls[0][2]).toBe(true)
  })

  it('a selection of newer-only objects disables the box too', () => {
    render(<ObjectInfoPanel {...baseProps} scene={newerScene(vi.fn())} selectedIds={[obj(1n), obj(1n)]} />)
    const box = within(screen.getByTestId('object-info-locked')).getByRole('checkbox') as HTMLInputElement
    expect(box.disabled).toBe(true)
  })
})

describe('ObjectInfoPanel - Segments while a plugin command holds the document (fix round 2, R21)', () => {
  it('R21: a count typed before busy began reverts to the document value when the blur commit is blocked', () => {
    const state: Record<string, PState> = { [FACE]: { units: [{ key: 10, edges: circleFacets(24, 100, 0.5, topo(1)) }] } }
    const draftBegin = vi.fn(() => 7n)
    const scene = panelScene(state, { draft_begin_ctx: draftBegin, draft_refacet_curve: vi.fn(), draft_end: vi.fn(), draft_cancel: vi.fn() })
    render(<ObjectInfoPanel {...baseProps} scene={scene} selectedIds={[draftRef('draft-curve', FACE, CURVE)]} />)
    const input = screen.getByLabelText('Segments') as HTMLInputElement
    fireEvent.change(input, { target: { value: '48' } })
    expect(input.value).toBe('48')
    act(() => setBusy({ plugin: 'com.example.parts', pluginName: null, label: 'Cut list', startedAt: 0, cancel: () => {} }))
    fireEvent.blur(input)
    expect(draftBegin).not.toHaveBeenCalled()
    expect((screen.getByLabelText('Segments') as HTMLInputElement).value).toBe('24')
    act(() => setBusy(null))
  })
})
