/** Audit: Object Info fields, against the real kernel. */
import { readFile } from 'node:fs/promises'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { act, fireEvent, render, screen } from '@testing-library/react'
import { beforeAll, describe, expect, it, vi } from 'vitest'
import init, { Scene } from '../wasm/pkg/wasm_api.js'
import type { Scene as WasmScene } from '../wasm/loader'
import { ctxGround, draftRef, invalidatePlaneUnits, readPlaneUnits } from '../tools/planeUnits'
import { ObjectInfoPanel } from './ObjectInfoPanel'
import { DocumentTree } from './DocumentTree'
import type { NodeRef } from './treeModel'

const here = dirname(fileURLToPath(import.meta.url))

beforeAll(async () => {
  Element.prototype.scrollIntoView = () => {}
  await init({ module_or_path: await readFile(resolve(here, '../wasm/pkg/wasm_api_bg.wasm')) })
})

const base = () => ({
  docRev: 0,
  onNameChanged: vi.fn(),
  onGeometryChanged: vi.fn(),
  onTagsChanged: vi.fn(),
  onSelectMany: vi.fn(),
  onToast: vi.fn(),
})

/** A 48-facet circle on the ground, and a selection of it. */
function circle(): { scene: Scene; w: WasmScene; selection: NodeRef[]; facets: () => number } {
  const scene = new Scene()
  const d = scene.draft_begin_ctx(ctxGround(), 'Circle')
  scene.draft_begin_curve_with(d, new Float64Array([0, 0, 0]), 1)
  const at = (i: number) => [Math.cos((2 * Math.PI * i) / 48), Math.sin((2 * Math.PI * i) / 48)]
  for (let i = 0; i < 48; i++) {
    const [a, b] = [at(i), at((i + 1) % 48)]
    scene.draft_add_segment(d, a[0], a[1], 0, b[0], b[1], 0).free()
  }
  scene.draft_end_curve(d)
  scene.draft_end(d)
  invalidatePlaneUnits()
  const w = scene as unknown as WasmScene
  const units = () => readPlaneUnits(w, ctxGround())!.units
  const selection = [draftRef('draft-curve', ctxGround(), units()[0].curves[0].curveKey)]
  return { scene, w, selection, facets: () => (invalidatePlaneUnits(), units()[0].edges.length) }
}

const box = (scene: Scene, x: number): bigint => {
  const sketch = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
  const c = [[x, 0], [x + 1, 0], [x + 1, 1], [x, 1]]
  for (let i = 0; i < 4; i++) {
    const [a, b] = [c[i], c[(i + 1) % 4]]
    scene.sketch_add_segment(sketch, a[0], a[1], 0, b[0], b[1], 0)
  }
  return scene.extrude_region(sketch, scene.sketch_regions(sketch)[0], 1)
}

describe('Segments', () => {
  // H2
  it('Escape leaves the circle as it was', () => {
    const { w, selection, facets } = circle()
    render(<ObjectInfoPanel {...base()} scene={w} selectedIds={selection} />)
    const input = screen.getByLabelText('Segments') as HTMLInputElement
    act(() => input.focus())
    fireEvent.change(input, { target: { value: '96' } })
    fireEvent.keyDown(input, { key: 'Escape' })
    expect(facets()).toBe(48)
  })

  // H10
  it('a huge count is not silently turned into a small one', () => {
    const { w, selection, facets } = circle()
    render(<ObjectInfoPanel {...base()} scene={w} selectedIds={selection} />)
    const input = screen.getByLabelText('Segments') as HTMLInputElement
    act(() => input.focus())
    fireEvent.change(input, { target: { value: '4294967320' } }) // 2^32 + 24
    act(() => input.blur())
    expect(facets()).not.toBe(24)
  })
})

describe('Outliner and Object Info together', () => {
  // H4
  it('clicking another row keeps the name that was typed', () => {
    const scene = new Scene()
    const [a, b] = [box(scene, 0), box(scene, 3)]
    scene.set_node_name(0, a, 'First')
    scene.set_node_name(0, b, 'Second')
    const w = scene as unknown as WasmScene
    let selection: NodeRef[] = [{ kind: 'object', id: a }]
    const info = base()
    const ui = () => (
      <>
        <DocumentTree
          scene={w} docRev={0} docGeneration={0} watertightMap={new Map()} selectedIds={selection} activeContext={[]}
          sessionStack={[]} sessionMembers={null} onEnterContext={vi.fn()} onExitContext={vi.fn()} onSetContextDepth={vi.fn()}
          hiddenKeys={new Set()} onToggleHidden={vi.fn()} onSetHiddenMany={vi.fn()} onReparent={vi.fn()}
          onSelect={(node) => { selection = node === null ? [] : [node as NodeRef]; view.rerender(ui()) }}
        />
        <ObjectInfoPanel {...info} scene={w} selectedIds={selection} />
      </>
    )
    const view = render(ui())
    const input = screen.getByDisplayValue('First') as HTMLInputElement
    act(() => input.focus())
    fireEvent.change(input, { target: { value: 'Renamed' } })
    const row = screen.getByText('Second')
    // A browser moves focus on a press only when the pointerdown was not cancelled.
    if (fireEvent.pointerDown(row, { button: 0 })) act(() => input.blur())
    fireEvent.pointerUp(row, { button: 0 })
    fireEvent.click(row)
    expect(scene.object_name(a)).toBe('Renamed')
    expect(scene.object_name(b)).toBe('Second')
  })
})

describe('Add thickness', () => {
  // H19
  it('the dialog closes when the selection moves to another panel', () => {
    const scene = new Scene()
    const tri = (x: number) =>
      [[[x, 0, 0], [x + 1, 0, 0], [x + 1, 1, 0]], [[x, 0, 0], [x + 1, 1, 0], [x, 1, 0]]]
        .map((v) => `facet normal 0 0 1\nouter loop\n${v.map((p) => `vertex ${p.join(' ')}`).join('\n')}\nendloop\nendfacet`)
        .join('\n')
    for (const x of [0, 5]) scene.import_stl(new TextEncoder().encode(`solid p\n${tri(x)}\nendsolid p\n`), 1)
    const [a, b] = [...scene.object_ids()]
    const w = scene as unknown as WasmScene
    const props = base()
    const view = render(<ObjectInfoPanel {...props} scene={w} selectedIds={[{ kind: 'object', id: a }]} />)
    fireEvent.click(screen.getByRole('button', { name: /thickness/i }))
    expect(screen.getByRole('dialog')).toBeInTheDocument()
    view.rerender(<ObjectInfoPanel {...props} scene={w} selectedIds={[{ kind: 'object', id: b }]} />)
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument()
  })
})
