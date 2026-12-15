/* oxlint-disable lingui/no-unlocalized-strings -- test data */
/**
 * Executable spec for the Print dialog with extra page rows (work package
 * W4-tests; M5-PLAN D14, D15, D24, D25, D29): `usePrintController` takes the
 * store as the optional prop `pluginPrint` (null or absent in a production
 * build), and `PrintDialog` draws `ExtraPageRows` from it. Harness copied
 * from PrintDialog.test.tsx; the store is a hand-driven fake
 * (`test/printExtrasFake.ts`).
 *
 * Contract pinned here beyond the design:
 * - the reason under the buttons ("Waiting for ... from ..." or "Nothing to
 *   print") is the text of `data-testid="print-blocked"`;
 * - the controller calls `store.configure({ open: true, paper, drawing,
 *   titleBlock })` with the paper as oriented (mm), the plan-0 drawing
 *   rectangle and the title-block option, again on every change of them, and
 *   `configure({ open: false, ... })` on unmount;
 * - a plugin page of area "drawing" gets a title block with "Page N of M"
 *   when the title block is on; one of area "paper" gets only its own items;
 * - the summary text is what it is without the store (D25).
 */
import { act, render, screen, within, fireEvent, waitFor } from '@testing-library/react'
import { beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'
import { PrintDialog, type PrintDialogProps } from './PrintDialog'
import type { ViewportApi } from '../viewport/Viewport'
import type { Scene as WasmScene } from '../wasm/loader'
import type { PrintHost } from '../print/printHost'
import { getPrintPrefs, setPrintPrefs, DEFAULT_PRINT_PREFS } from '../settings/print'
import { buildPrintPdf } from '../print/pdf'
import type { AnnotationDrawing } from '../viewport/SceneRenderer'
import { emptyView, extraPage, extraRow, fakeExtras, type FakeExtras } from '../plugins/printExtrasFake'

vi.mock('../print/pdf', () => ({
  buildPrintPdf: vi.fn().mockResolvedValue(new Uint8Array([0x25, 0x50, 0x44, 0x46])),
}))

const mockCutListRows = vi.hoisted(() => vi.fn(() => [] as { label: string; qty: number; l: string; w: string; h: string }[]))
vi.mock('../print/cutList', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../print/cutList')>()
  return { ...actual, cutListRows: mockCutListRows }
})

function createFakeApi() {
  return {
    getPrintView: vi.fn(() => ({ dir: [0, 0, -1] as [number, number, number], up: [0, 1, 0] as [number, number, number], target: [0, 0, 0] as [number, number, number], projection: 'perspective' as const, orthoSize: { w: 1, h: 1 }, aspect: 4 / 3 })),
    computePrintExtent: vi.fn(() => ({ center: [0, 0, 0] as [number, number, number], rect: { x: -0.05, y: -0.05, w: 0.1, h: 0.1 }, depth: { min: -0.05, max: 0.05 }, empty: false })),
    getSelectedIds: vi.fn(() => ({ objects: [] as bigint[], instances: [] as bigint[] })),
    getHiddenIds: vi.fn(() => ({ objects: [] as bigint[], instances: [] as bigint[] })),
    getSectionState: vi.fn(() => null as { origin: [number, number, number]; normal: [number, number, number]; active: boolean } | null),
    collectAnnotationDrawing: vi.fn((): AnnotationDrawing => ({ segments: [], labels: [], arrows: [] })),
    renderPrintPages: vi.fn(async (pages: { widthPx: number; heightPx: number }[], opts: { format: string }) => pages.map(() => new Blob([new Uint8Array(4)], { type: opts.format }))),
  }
}
type FakeApi = ReturnType<typeof createFakeApi>

function renderDialog(extras: FakeExtras | null | undefined, overrides: Partial<PrintDialogProps> = {}, api: FakeApi = createFakeApi()) {
  const onClose = vi.fn()
  const printPrint = vi.fn().mockResolvedValue(undefined)
  const printHost: PrintHost = { print: printPrint }
  const savePdf = vi.fn().mockResolvedValue(true)
  const onPagesReady = vi.fn()
  const props: PrintDialogProps = {
    getViewportApi: () => api as unknown as ViewportApi,
    getScene: () => null,
    getScenes: () => [],
    documentName: 'bridge.hew',
    sceneName: null,
    printHost,
    savePdf,
    onClose,
    onPagesReady,
    ...(extras === undefined ? {} : { pluginPrint: extras === null ? null : extras.store }),
    ...overrides,
  }
  const utils = render(<PrintDialog {...props} />)
  return { ...utils, api, onClose, printPrint, savePdf, onPagesReady }
}

const dialogRoot = () => screen.getByRole('dialog', { name: 'Print Layout' })
const summaryAttr = () => dialogRoot().getAttribute('data-summary') ?? ''
const previewPages = () => screen.getAllByTestId('print-preview-page')
const pageLines = () => Array.from(document.querySelectorAll('[data-testid=print-preview-page] text[data-role=title-page]')).map((t) => t.textContent ?? '')
const tagsOf = (el: Element) => Array.from(el.querySelectorAll('[data-role=plugin]')).map((n) => n.textContent)
const blocked = () => screen.queryByTestId('print-blocked')

function clickChip(testId: string, label: string) {
  fireEvent.click(within(screen.getByTestId(testId)).getByRole('button', { name: label }))
}

beforeAll(() => {
  URL.createObjectURL = vi.fn(() => 'blob:x')
  URL.revokeObjectURL = vi.fn()
  Object.defineProperty(HTMLImageElement.prototype, 'decode', { configurable: true, value: () => Promise.resolve() })
  Object.defineProperty(window.navigator, 'language', { value: 'en-US', configurable: true })
})

beforeEach(() => {
  localStorage.clear()
  setPrintPrefs(structuredClone(DEFAULT_PRINT_PREFS))
  mockCutListRows.mockReset()
  mockCutListRows.mockReturnValue([])
  vi.mocked(buildPrintPdf).mockClear()
})

describe('production build: no store', () => {
  it.each([[undefined], [null]])('with the store %s the dialog shows no rows, no box and no reason', (store) => {
    renderDialog(store)
    expect(screen.queryByTestId('extra-page-rows')).not.toBeInTheDocument()
    expect(screen.queryByRole('checkbox', { name: 'Drawing pages' })).not.toBeInTheDocument()
    expect(blocked()).not.toBeInTheDocument()
    expect(previewPages()).toHaveLength(1)
    expect(screen.getByTestId('print-confirm')).toBeEnabled()
  })

  it('the preferences field is ignored: a saved plugin entry changes nothing', () => {
    setPrintPrefs({ ...getPrintPrefs(), plugins: { 'a.b/x': { on: true, values: {} } } })
    renderDialog(null)
    expect(previewPages()).toHaveLength(1)
    expect(summaryAttr()).toContain('1 page')
  })
})

describe('rows and the "Drawing pages" box', () => {
  it('draws the rows from the store; clicking one hands the key and state to the store', () => {
    const extras = fakeExtras({ rows: [extraRow({ checked: false, status: '' })] })
    renderDialog(extras)
    expect(screen.getByTestId('extra-page-rows')).toBeInTheDocument()
    const box = screen.getByRole('checkbox', { name: 'Labels (Part Labels)' })
    expect(box).not.toBeChecked()
    fireEvent.click(box)
    expect(extras.setChecked).toHaveBeenCalledWith('com.example.labels/sheet', true)
  })

  it('draws an option field and hands a committed value to the store', () => {
    const extras = fakeExtras({ rows: [extraRow({ fields: [{ id: 'cols', kind: 'number', label: 'Columns', value: 3, min: 1, max: 9 }] })] })
    renderDialog(extras)
    const cols = screen.getByRole('spinbutton', { name: 'Columns' })
    fireEvent.change(cols, { target: { value: '5' } })
    fireEvent.blur(cols)
    expect(extras.setOption).toHaveBeenCalledWith('com.example.labels/sheet', 'cols', 5)
  })

  it('a row change in the store redraws', () => {
    const extras = fakeExtras({ rows: [extraRow({ status: 'Getting pages…', spinner: true })] })
    renderDialog(extras)
    expect(screen.getByTestId('extra-spinner')).toBeInTheDocument()
    extras.set({ rows: [extraRow({ status: '2 pages' })] })
    expect(screen.queryByTestId('extra-spinner')).not.toBeInTheDocument()
    expect(screen.getByText('2 pages')).toBeInTheDocument()
  })

  it('shows "Drawing pages" only when the store says so, and a click hands the new state to the store', () => {
    const extras = fakeExtras({ rows: [extraRow()], drawingPagesBox: 'hidden' })
    renderDialog(extras)
    expect(screen.queryByRole('checkbox', { name: 'Drawing pages' })).not.toBeInTheDocument()
    extras.set({ drawingPagesBox: 'on' })
    const box = screen.getByRole('checkbox', { name: 'Drawing pages' })
    expect(box).toBeChecked()
    fireEvent.click(box)
    expect(extras.setDrawingPages).toHaveBeenCalledWith(false)
    extras.set({ drawingPagesBox: 'off' })
    expect(screen.getByRole('checkbox', { name: 'Drawing pages' })).not.toBeChecked()
  })

  it('the rows are disabled while Print or Save PDF is working', async () => {
    const extras = fakeExtras({ rows: [extraRow()], drawingPagesBox: 'on' })
    const api = createFakeApi()
    const releases: (() => void)[] = []
    api.renderPrintPages.mockImplementation(
      (pages: { widthPx: number; heightPx: number }[], opts: { format: string }) =>
        new Promise((resolve) => {
          releases.push(() => resolve(pages.map(() => new Blob([new Uint8Array(4)], { type: opts.format }))))
        }),
    )
    renderDialog(extras, {}, api)
    fireEvent.click(screen.getByTestId('print-save-pdf'))
    await waitFor(() => expect(screen.getByRole('checkbox', { name: 'Labels (Part Labels)' })).toBeDisabled())
    expect(screen.getByRole('checkbox', { name: 'Drawing pages' })).toBeDisabled()
    for (const r of releases) r()
    await waitFor(() => expect(screen.getByRole('checkbox', { name: 'Labels (Part Labels)' })).toBeEnabled())
  })
})

describe('D15 the waiting reason', () => {
  it('a pending set disables Print and Save PDF and says what it waits for under the buttons; Hew\'s own pages still preview', () => {
    const extras = fakeExtras({ rows: [extraRow({ status: 'Getting pages…', spinner: true })], blocking: 'Waiting for Labels from Part Labels', drawingPagesBox: 'on' })
    renderDialog(extras)
    expect(blocked()).toHaveTextContent('Waiting for Labels from Part Labels')
    expect(screen.getByTestId('print-confirm')).toBeDisabled()
    expect(screen.getByTestId('print-save-pdf')).toBeDisabled()
    expect(previewPages()).toHaveLength(1)
  })

  it('settling lifts it', () => {
    const extras = fakeExtras({ rows: [extraRow()], blocking: 'Waiting for Labels from Part Labels' })
    renderDialog(extras)
    extras.set({ blocking: null, pages: [extraPage('P1')] })
    expect(blocked()).not.toBeInTheDocument()
    expect(screen.getByTestId('print-confirm')).toBeEnabled()
    expect(screen.getByTestId('print-save-pdf')).toBeEnabled()
  })

  it('an unavailable or empty set does not block', () => {
    const extras = fakeExtras({ rows: [extraRow({ status: 'Part Labels could not make these pages' })], blocking: null })
    renderDialog(extras)
    expect(blocked()).not.toBeInTheDocument()
    expect(screen.getByTestId('print-confirm')).toBeEnabled()
  })
})

describe('D14 plugin pages in the job', () => {
  it('come after the drawing pages; "Page N of M" counts them on every page', () => {
    const extras = fakeExtras({ rows: [extraRow()], pages: [extraPage('P1', 'drawing'), extraPage('P2', 'drawing')] })
    renderDialog(extras)
    const pages = previewPages()
    expect(pages).toHaveLength(3)
    expect(pageLines()).toEqual(['Page 1 of 3', 'Page 2 of 3', 'Page 3 of 3'])
    expect(tagsOf(pages[0])).toEqual([])
    expect(tagsOf(pages[1])).toEqual(['P1'])
    expect(tagsOf(pages[2])).toEqual(['P2'])
  })

  it('a pending set adds nothing to the preview or the total', () => {
    const extras = fakeExtras({ rows: [extraRow({ status: 'Getting pages…', spinner: true })], blocking: 'Waiting for Labels from Part Labels', pages: [] })
    renderDialog(extras)
    expect(pageLines()).toEqual(['Page 1 of 1'])
  })

  it('order is drawing, cut list, plugin', () => {
    mockCutListRows.mockReturnValue([{ label: 'Leg', qty: 1, l: '1 m', w: '2 m', h: '3 m' }])
    const extras = fakeExtras({ rows: [extraRow()], pages: [extraPage('P1')] })
    renderDialog(extras, { getScene: () => ({} as unknown as WasmScene) })
    fireEvent.click(screen.getByRole('checkbox', { name: /Cut list page/ }))
    const pages = previewPages()
    expect(pages).toHaveLength(3)
    expect(pageLines()).toEqual(['Page 1 of 3', 'Page 2 of 3', 'Page 3 of 3'])
    expect(pages[1].textContent).toContain('Leg')
    expect(tagsOf(pages[2])).toEqual(['P1'])
  })

  it('a page of area "drawing" gets the title block; one of area "paper" gets only its own items', () => {
    const extras = fakeExtras({ rows: [extraRow()], pages: [extraPage('D', 'drawing'), extraPage('Q', 'paper')] })
    renderDialog(extras)
    const [, d, p] = previewPages()
    expect(d.querySelectorAll('[data-role=title-page]')).toHaveLength(1)
    expect(p.querySelectorAll('[data-role=title-page]')).toHaveLength(0)
    expect(Array.from(p.querySelectorAll('svg text, svg line, svg rect, svg path')).every((n) => n.getAttribute('data-role') === 'plugin')).toBe(true)
    expect(pageLines()).toEqual(['Page 1 of 3', 'Page 2 of 3'])
  })

  it('with the title block off, no page has a page line', () => {
    const extras = fakeExtras({ rows: [extraRow()], pages: [extraPage('D', 'drawing')] })
    renderDialog(extras)
    fireEvent.click(screen.getByRole('checkbox', { name: /Title block/ }))
    expect(pageLines()).toEqual([])
    expect(tagsOf(previewPages()[1])).toEqual(['D'])
  })

  it('the preview shows the images a page carries (blob URLs from the store)', () => {
    const page = extraPage('I', 'paper', ['blob:img-0'])
    page.items = [{ kind: 'image', x: 10, y: 10, w: 20, h: 20, image: 0, role: 'plugin' }]
    renderDialog(fakeExtras({ rows: [extraRow()], pages: [page] }))
    expect(previewPages()[1].querySelector('image')?.getAttribute('href')).toBe('blob:img-0')
  })

  it('data-pages counts every page the dialog will print', () => {
    renderDialog(fakeExtras({ rows: [extraRow()], pages: [extraPage('P1'), extraPage('P2')] }))
    expect(dialogRoot()).toHaveAttribute('data-pages', '3')
  })

  it('the summary line is exactly the one without the store (D25): plugin pages are in "Page N of M" and the rows, not named or counted there', () => {
    const base = renderDialog(null)
    const without = summaryAttr()
    base.unmount()
    renderDialog(fakeExtras({ rows: [extraRow()], pages: [extraPage('P1'), extraPage('P2')] }))
    expect(summaryAttr()).toBe(without)
    expect(summaryAttr()).not.toMatch(/Labels|Part Labels|plugin/i)
    expect(pageLines()).toEqual(['Page 1 of 3', 'Page 2 of 3', 'Page 3 of 3'])
  })

  it('tells the store the paper as oriented, the drawing rectangle and the title block, and again when they change', () => {
    const extras = fakeExtras({ rows: [extraRow()] })
    renderDialog(extras)
    clickChip('print-orientation', 'Portrait')
    const first = extras.configure.mock.calls.at(-1)![0]
    expect(first).toMatchObject({ open: true, titleBlock: true })
    expect(first.paper.w).toBeLessThan(first.paper.h)
    expect(first.drawing).toMatchObject({ x: expect.any(Number), y: expect.any(Number), w: expect.any(Number), h: expect.any(Number) })
    clickChip('print-orientation', 'Landscape')
    const landscape = extras.configure.mock.calls.at(-1)![0]
    expect(landscape.paper.w).toBeGreaterThan(landscape.paper.h)
    expect(landscape.paper.w).toBeCloseTo(first.paper.h)
    fireEvent.click(screen.getByRole('checkbox', { name: /Title block/ }))
    expect(extras.configure.mock.calls.at(-1)![0].titleBlock).toBe(false)
  })

  it('closes the store when the dialog unmounts', () => {
    const extras = fakeExtras({ rows: [extraRow()] })
    const { unmount } = renderDialog(extras)
    unmount()
    expect(extras.configure.mock.calls.at(-1)![0].open).toBe(false)
  })
})

// P13 changed when the box starts off; what an off box does is still D24's,
// which the fake store's `drawingPagesBox` pins here.
describe('D24 Drawing pages off', () => {
  const off = (over: Partial<Parameters<typeof fakeExtras>[0]> = {}) => fakeExtras({ rows: [extraRow()], drawingPagesBox: 'off', pages: [extraPage('P1'), extraPage('P2', 'paper')], ...over })

  it('leaves the drawing pages out of the preview and numbers the rest from 1', () => {
    renderDialog(off())
    const pages = previewPages()
    expect(pages).toHaveLength(2)
    expect(tagsOf(pages[0])).toEqual(['P1'])
    expect(tagsOf(pages[1])).toEqual(['P2'])
    expect(pageLines()).toEqual(['Page 1 of 2'])
    expect(dialogRoot()).toHaveAttribute('data-pages', '2')
  })

  it('renders no drawing bitmaps', async () => {
    const { api } = renderDialog(off())
    await new Promise((r) => setTimeout(r, 400))
    expect(api.renderPrintPages).not.toHaveBeenCalled()
  })

  it('keeps cut-list pages when "Cut list page" is on, numbered from 1', () => {
    mockCutListRows.mockReturnValue([{ label: 'Leg', qty: 1, l: '1 m', w: '2 m', h: '3 m' }])
    const extras = off({ cutListBox: 'off' })
    extras.setCutListPage.mockImplementation((on: boolean) => extras.set({ cutListBox: on ? 'on' : 'off' }))
    renderDialog(extras, { getScene: () => ({} as unknown as WasmScene) })
    fireEvent.click(screen.getByRole('checkbox', { name: /Cut list page/ }))
    const pages = previewPages()
    expect(pages).toHaveLength(3)
    expect(pages[0].textContent).toContain('Leg')
    expect(pageLines()).toEqual(['Page 1 of 3', 'Page 2 of 3'])
  })

  it('an empty model no longer blocks Print and Save PDF', () => {
    const api = createFakeApi()
    api.computePrintExtent.mockReturnValue({ center: [0, 0, 0], rect: { x: 0, y: 0, w: 0, h: 0 }, depth: { min: 0, max: 0 }, empty: true })
    renderDialog(off(), {}, api)
    clickChip('print-mode', 'Scaled')
    expect(previewPages()).toHaveLength(2)
    expect(screen.getByTestId('print-confirm')).toBeEnabled()
    expect(screen.getByTestId('print-save-pdf')).toBeEnabled()
    expect(screen.queryByText('Nothing visible to print.')).not.toBeInTheDocument()
  })

  it('with the box on, an empty model still says "Nothing visible to print." and blocks', () => {
    const api = createFakeApi()
    api.computePrintExtent.mockReturnValue({ center: [0, 0, 0], rect: { x: 0, y: 0, w: 0, h: 0 }, depth: { min: 0, max: 0 }, empty: true })
    renderDialog(off({ drawingPagesBox: 'on' }), {}, api)
    clickChip('print-mode', 'Scaled')
    expect(screen.getByText('Nothing visible to print.')).toBeInTheDocument()
    expect(screen.getByTestId('print-confirm')).toBeDisabled()
  })

  // P9: this is the ungoverned case; a governing set is tested below.
  it('with no set governing, an orientation of auto is portrait, not the model\'s shape', () => {
    const api = createFakeApi()
    // Without the store, auto follows the fake viewport / model.
    const plain = renderDialog(null, {}, api)
    const natural = dialogRoot().getAttribute('data-orientation')
    plain.unmount()
    // Box on: the store is told the same orientation the plain dialog has.
    const onExtras = fakeExtras({ rows: [extraRow()], drawingPagesBox: 'on', pages: [extraPage('P1')] })
    const withOn = renderDialog(onExtras, {}, api)
    const p = onExtras.configure.mock.calls.at(-1)![0]
    expect(p.paper.w > p.paper.h ? 'landscape' : 'portrait').toBe(natural)
    withOn.unmount()
    // Box off: portrait, whatever the model's shape.
    const offExtras = off()
    renderDialog(offExtras, {}, api)
    const q = offExtras.configure.mock.calls.at(-1)![0]
    expect(q.paper.w).toBeLessThan(q.paper.h)
    expect(dialogRoot()).toHaveAttribute('data-orientation', 'portrait')
  })

  it('no page remains and no set pending: "Nothing to print", both buttons disabled', () => {
    renderDialog(off({ pages: [] }))
    expect(blocked()).toHaveTextContent('Nothing to print')
    expect(screen.getByTestId('print-confirm')).toBeDisabled()
    expect(screen.getByTestId('print-save-pdf')).toBeDisabled()
  })

  it('no page remains and a set is pending: the waiting reason, not "Nothing to print"', () => {
    renderDialog(off({ pages: [], blocking: 'Waiting for Labels from Part Labels' }))
    expect(blocked()).toHaveTextContent('Waiting for Labels from Part Labels')
    expect(screen.queryByText('Nothing to print')).not.toBeInTheDocument()
    expect(screen.getByTestId('print-confirm')).toBeDisabled()
  })

  it('the box disappearing brings the drawing pages back', () => {
    const extras = off()
    renderDialog(extras)
    expect(previewPages()).toHaveLength(2)
    extras.set({ drawingPagesBox: 'hidden', rows: [extraRow({ checked: false }) ], pages: [] })
    expect(previewPages()).toHaveLength(1)
    expect(pageLines()).toEqual(['Page 1 of 1'])
    expect(blocked()).not.toBeInTheDocument()
  })

  it('the first draw after the box turns off keeps the plugin pages but asks for no bitmaps', async () => {
    const extras = off({ drawingPagesBox: 'on' })
    const { api } = renderDialog(extras)
    await waitFor(() => expect(api.renderPrintPages).toHaveBeenCalled())
    api.renderPrintPages.mockClear()
    extras.set({ drawingPagesBox: 'off' })
    await new Promise((r) => setTimeout(r, 400))
    expect(api.renderPrintPages).not.toHaveBeenCalled()
  })
})

// M5-CUTLIST-PLAN C5, C7: the box reads the store's view while a whole-paper
// set is live, and the saved setting otherwise.
describe('"Cut list page" with a whole-paper set (C5, C7)', () => {
  const LEG = [{ label: 'Leg', qty: 1, l: '1 m', w: '2 m', h: '3 m' }]
  const cutBox = () => screen.getByRole('checkbox', { name: /Cut list page/ })
  const live = (over: Partial<Parameters<typeof fakeExtras>[0]> = {}) => {
    const extras = fakeExtras({ rows: [extraRow()], drawingPagesBox: 'off', cutListBox: 'off', pages: [extraPage('P1', 'paper')], ...over })
    extras.setCutListPage.mockImplementation((on: boolean) => extras.set({ cutListBox: on ? 'on' : 'off' }))
    return extras
  }
  const scene = { getScene: () => ({} as unknown as WasmScene) }

  it('is unticked when the view says off, though the saved setting is on, and adds no page', () => {
    setPrintPrefs({ ...getPrintPrefs(), cutList: true })
    mockCutListRows.mockReturnValue(LEG)
    renderDialog(live(), scene)
    expect(cutBox()).not.toBeChecked()
    expect(previewPages()).toHaveLength(1)
    expect(summaryAttr()).not.toContain('cut list')
  })

  it('is ticked when the view says on, though the saved setting is off', () => {
    mockCutListRows.mockReturnValue(LEG)
    renderDialog(live({ cutListBox: 'on' }), scene)
    expect(getPrintPrefs().cutList).toBe(false)
    expect(cutBox()).toBeChecked()
    expect(previewPages()).toHaveLength(2)
  })

  it('a click calls the store and does not touch the saved settings', () => {
    mockCutListRows.mockReturnValue(LEG)
    const extras = live()
    renderDialog(extras, scene)
    const before = JSON.stringify(getPrintPrefs())
    fireEvent.click(cutBox())
    expect(extras.setCutListPage).toHaveBeenCalledTimes(1)
    expect(extras.setCutListPage).toHaveBeenCalledWith(true)
    expect(JSON.stringify(getPrintPrefs())).toBe(before)
    expect(getPrintPrefs().cutList).toBe(false)
    expect(cutBox()).toBeChecked()
    expect(previewPages()).toHaveLength(2)
    fireEvent.click(cutBox())
    expect(extras.setCutListPage).toHaveBeenLastCalledWith(false)
    expect(cutBox()).not.toBeChecked()
    expect(getPrintPrefs().cutList).toBe(false)
  })

  it('the saved setting stays on after another option changes (C6)', () => {
    setPrintPrefs({ ...getPrintPrefs(), cutList: true })
    mockCutListRows.mockReturnValue(LEG)
    renderDialog(live(), scene)
    clickChip('print-mode', 'Scaled')
    clickChip('print-mode', 'Standard')
    fireEvent.click(screen.getByRole('button', { name: 'Portrait' }))
    expect(getPrintPrefs().cutList).toBe(true)
    expect(cutBox()).not.toBeChecked()
  })

  it('the saved setting stays off after another option changes with the box ticked (C6)', () => {
    mockCutListRows.mockReturnValue(LEG)
    renderDialog(live({ cutListBox: 'on' }), scene)
    clickChip('print-mode', 'Scaled')
    clickChip('print-mode', 'Standard')
    expect(getPrintPrefs().cutList).toBe(false)
    expect(cutBox()).toBeChecked()
  })

  it('with the view saved, a click writes the saved setting as today and never calls the store', () => {
    mockCutListRows.mockReturnValue(LEG)
    const extras = fakeExtras({ rows: [extraRow()], cutListBox: 'saved' })
    renderDialog(extras, scene)
    expect(cutBox()).not.toBeChecked()
    fireEvent.click(cutBox())
    expect(extras.setCutListPage).not.toHaveBeenCalled()
    expect(getPrintPrefs().cutList).toBe(true)
    expect(cutBox()).toBeChecked()
    expect(summaryAttr()).toContain('cut list')
  })

  it('with the view saved and the setting on, the box starts ticked', () => {
    setPrintPrefs({ ...getPrintPrefs(), cutList: true })
    mockCutListRows.mockReturnValue(LEG)
    renderDialog(fakeExtras({ rows: [extraRow()], cutListBox: 'saved' }), scene)
    expect(cutBox()).toBeChecked()
  })

  it('a click while a render is running does nothing, for the store and for the saved setting', async () => {
    mockCutListRows.mockReturnValue(LEG)
    const api = createFakeApi()
    api.renderPrintPages.mockImplementation(() => new Promise(() => {}))
    const extras = live({ drawingPagesBox: 'on' })
    renderDialog(extras, scene, api)
    fireEvent.click(screen.getByTestId('print-save-pdf'))
    await waitFor(() => expect(screen.getByRole('checkbox', { name: 'Labels (Part Labels)' })).toBeDisabled())
    fireEvent.click(cutBox())
    expect(extras.setCutListPage).not.toHaveBeenCalled()
    expect(cutBox()).not.toBeChecked()
    expect(getPrintPrefs().cutList).toBe(false)
  })

  it('a click during a render does nothing with the view saved as well', async () => {
    mockCutListRows.mockReturnValue(LEG)
    const api = createFakeApi()
    api.renderPrintPages.mockImplementation(() => new Promise(() => {}))
    const extras = fakeExtras({ rows: [extraRow()], cutListBox: 'saved' })
    renderDialog(extras, scene, api)
    fireEvent.click(screen.getByTestId('print-save-pdf'))
    await waitFor(() => expect(screen.getByRole('checkbox', { name: 'Labels (Part Labels)' })).toBeDisabled())
    fireEvent.click(cutBox())
    expect(extras.setCutListPage).not.toHaveBeenCalled()
    expect(getPrintPrefs().cutList).toBe(false)
  })
})

describe('a set holds the job to an orientation (P9, P10)', () => {
  const BY = 'Labels (Part Labels)'
  const TEXT = `Set by ${BY}`
  const chips = () => within(screen.getByTestId('print-orientation')).getAllByRole('button')
  const chip = (name: string) => within(screen.getByTestId('print-orientation')).getByRole('button', { name })
  const note = () => screen.queryByTestId('print-orientation-note')
  const asked = (extras: FakeExtras) => extras.configure.mock.calls.at(-1)![0].paper as { w: number; h: number }
  const held = (value: 'portrait' | 'landscape', over: Partial<Parameters<typeof fakeExtras>[0]> = {}) => fakeExtras({ rows: [extraRow()], orientation: { value, by: BY }, ...over })

  it('nothing governs: the control is the person\'s, and there is no note', () => {
    renderDialog(fakeExtras({ rows: [extraRow()] }))
    expect(note()).not.toBeInTheDocument()
    for (const c of chips()) {
      expect(c).toBeEnabled()
      expect(c).not.toHaveAttribute('title')
    }
    expect(chip('Auto')).toHaveAttribute('aria-pressed', 'true')
  })

  it.each([
    ['portrait', 'Portrait', 'landscape'],
    ['landscape', 'Landscape', 'portrait'],
  ] as const)('%s: shows it pressed, disables every option with the set\'s name, and plans with it', (value, label, preference) => {
    setPrintPrefs({ ...getPrintPrefs(), orientation: preference })
    const extras = held(value)
    renderDialog(extras)
    for (const c of chips()) {
      expect(c).toBeDisabled()
      expect(c).toHaveAttribute('title', TEXT)
      expect(c).toHaveAttribute('aria-pressed', String(c.textContent === label))
    }
    expect(note()).toHaveTextContent(TEXT)
    expect(dialogRoot()).toHaveAttribute('data-orientation', value)
    expect(summaryAttr()).toContain(value)
    expect(asked(extras).w > asked(extras).h).toBe(value === 'landscape')
    // The saved preference is not rewritten.
    expect(getPrintPrefs().orientation).toBe(preference)
  })

  it('the preference returns the moment nothing governs', () => {
    setPrintPrefs({ ...getPrintPrefs(), orientation: 'landscape' })
    const extras = held('portrait')
    renderDialog(extras)
    expect(dialogRoot()).toHaveAttribute('data-orientation', 'portrait')
    extras.set({ orientation: null })
    expect(dialogRoot()).toHaveAttribute('data-orientation', 'landscape')
    expect(chip('Landscape')).toHaveAttribute('aria-pressed', 'true')
    expect(chip('Landscape')).toBeEnabled()
    expect(note()).not.toBeInTheDocument()
    expect(getPrintPrefs().orientation).toBe('landscape')
  })

  it('a change of the governing value re-plans', () => {
    const extras = held('portrait')
    renderDialog(extras)
    extras.set({ orientation: { value: 'landscape', by: 'Wide labels (Part Labels)' } })
    expect(dialogRoot()).toHaveAttribute('data-orientation', 'landscape')
    expect(asked(extras).w).toBeGreaterThan(asked(extras).h)
    expect(note()).toHaveTextContent('Set by Wide labels (Part Labels)')
  })

  it('wins over "Drawing pages" off, whose automatic orientation would be portrait', () => {
    const extras = held('landscape', { drawingPagesBox: 'off', pages: [extraPage('P1', 'paper')] })
    renderDialog(extras)
    expect(dialogRoot()).toHaveAttribute('data-orientation', 'landscape')
    expect(asked(extras).w).toBeGreaterThan(asked(extras).h)
  })

  it('holds in Scaled mode and with the cut list page', () => {
    mockCutListRows.mockReturnValue([{ label: 'Leg', qty: 1, l: '1 m', w: '2 m', h: '3 m' }])
    const extras = held('portrait', { cutListBox: 'off' })
    extras.setCutListPage.mockImplementation((on: boolean) => extras.set({ cutListBox: on ? 'on' : 'off' }))
    renderDialog(extras, { getScene: () => ({} as unknown as WasmScene) })
    clickChip('print-mode', 'Scaled')
    expect(dialogRoot()).toHaveAttribute('data-orientation', 'portrait')
    clickChip('print-mode', 'Standard')
    fireEvent.click(screen.getByRole('checkbox', { name: /Cut list page/ }))
    expect(dialogRoot()).toHaveAttribute('data-orientation', 'portrait')
    expect(asked(extras).w).toBeLessThan(asked(extras).h)
  })

  it('stays locked while the dialog is busy', async () => {
    const api = createFakeApi()
    api.renderPrintPages.mockImplementation(() => new Promise(() => {}))
    renderDialog(held('portrait'), {}, api)
    fireEvent.click(screen.getByTestId('print-save-pdf'))
    await waitFor(() => expect(screen.getByRole('checkbox', { name: 'Labels (Part Labels)' })).toBeDisabled())
    for (const c of chips()) expect(c).toBeDisabled()
    expect(note()).toHaveTextContent(TEXT)
  })

  it('draws a row note from the store', () => {
    renderDialog(held('portrait', { rows: [extraRow({ note: `Prints in portrait, set by ${BY}` })] }))
    expect(screen.getByText(`Prints in portrait, set by ${BY}`)).toBeInTheDocument()
  })

  it('a long select takes the row\'s width inline, with no 160 px cap, and the block spans both columns (P24 amendment)', () => {
    const extras = fakeExtras({ rows: [extraRow({ fields: [{ id: 's', kind: 'select', label: 'Sheet', value: 'a', choices: [{ value: 'a', label: 'A4, 3 across and 8 down' }] }] })] })
    const { container } = renderDialog(extras)
    const select = screen.getByRole('combobox', { name: 'Sheet' })
    expect(select.style.maxWidth).toBe('100%')
    expect(select.style.flex).toBe('1 1 auto')
    expect(select.title).toBe('A4, 3 across and 8 down')
    expect(select.closest('label')!.style.flexWrap).toBe('wrap')
    expect(container.querySelector('style')?.textContent).toMatch(/\.hwprint__solo\.hwprint__extras\s*\{[^}]*grid-column:\s*1 \/ -1/)
  })
})

describe('the two ways out', () => {
  it('Save PDF sends the drawing page, then each plugin page blank, carrying its images', async () => {
    const png = new Uint8Array([1, 2, 3])
    const extras = fakeExtras({ rows: [extraRow()], pages: [extraPage('P1', 'drawing', ['blob:i'], [png]), extraPage('P2', 'paper')] })
    const { savePdf } = renderDialog(extras)
    fireEvent.click(screen.getByTestId('print-save-pdf'))
    await waitFor(() => expect(savePdf).toHaveBeenCalledTimes(1))
    const args = vi.mocked(buildPrintPdf).mock.calls[0][0]
    expect(args.pages).toHaveLength(3)
    expect(args.pages[0].blank).not.toBe(true)
    expect(args.pages[1]).toMatchObject({ blank: true, raster: null, vector: null, images: [png] })
    expect(args.pages[2]).toMatchObject({ blank: true, raster: null, vector: null })
    expect(args.pages[1].furniture.some((f) => f.role === 'plugin')).toBe(true)
    expect(args.pages[2].furniture.every((f) => f.role === 'plugin')).toBe(true)
  })

  it('Save PDF with Drawing pages off sends only the other pages, and renders no bitmaps', async () => {
    const extras = fakeExtras({ rows: [extraRow()], drawingPagesBox: 'off', pages: [extraPage('P1'), extraPage('P2')] })
    const { savePdf, api } = renderDialog(extras)
    fireEvent.click(screen.getByTestId('print-save-pdf'))
    await waitFor(() => expect(savePdf).toHaveBeenCalledTimes(1))
    const args = vi.mocked(buildPrintPdf).mock.calls[0][0]
    expect(args.pages).toHaveLength(2)
    expect(args.pages.every((p) => p.blank === true)).toBe(true)
    expect(api.renderPrintPages).not.toHaveBeenCalled()
  })

  it('Save PDF with an empty model and Drawing pages off still saves the other pages', async () => {
    const api = createFakeApi()
    api.computePrintExtent.mockReturnValue({ center: [0, 0, 0], rect: { x: 0, y: 0, w: 0, h: 0 }, depth: { min: 0, max: 0 }, empty: true })
    const extras = fakeExtras({ rows: [extraRow()], drawingPagesBox: 'off', pages: [extraPage('P1')] })
    const { savePdf } = renderDialog(extras, {}, api)
    clickChip('print-mode', 'Scaled')
    fireEvent.click(screen.getByTestId('print-save-pdf'))
    await waitFor(() => expect(savePdf).toHaveBeenCalledTimes(1))
    expect(vi.mocked(buildPrintPdf).mock.calls[0][0].pages).toHaveLength(1)
  })

  it('Print hands the drawing page and the plugin pages to the print root and the host', async () => {
    const extras = fakeExtras({ rows: [extraRow()], pages: [extraPage('P1', 'drawing', ['blob:i']), extraPage('P2', 'paper')] })
    const { printPrint, onPagesReady } = renderDialog(extras)
    fireEvent.click(screen.getByTestId('print-confirm'))
    await waitFor(() => expect(printPrint).toHaveBeenCalledTimes(1))
    const models = onPagesReady.mock.calls[0][0] as { blank?: boolean; images?: string[]; furniture: { role: string }[] }[]
    expect(models).toHaveLength(3)
    expect(models[1]).toMatchObject({ blank: true, images: ['blob:i'] })
    expect(models[2].furniture.every((f) => f.role === 'plugin')).toBe(true)
    expect(document.querySelectorAll('#hew-print-root .hew-print-page')).toHaveLength(3)
  })

  it('Print with Drawing pages off hands over only the other pages', async () => {
    const extras = fakeExtras({ rows: [extraRow()], drawingPagesBox: 'off', pages: [extraPage('P1'), extraPage('P2')] })
    const { printPrint, onPagesReady, api } = renderDialog(extras)
    fireEvent.click(screen.getByTestId('print-confirm'))
    await waitFor(() => expect(printPrint).toHaveBeenCalledTimes(1))
    expect((onPagesReady.mock.calls[0][0] as unknown[]).length).toBe(2)
    expect(document.querySelectorAll('#hew-print-root .hew-print-page')).toHaveLength(2)
    expect(api.renderPrintPages).not.toHaveBeenCalled()
  })

  it('the progress total counts the pages that are rendered, not the ones left out', async () => {
    const extras = fakeExtras({ rows: [extraRow()], drawingPagesBox: 'on', pages: [extraPage('P1')] })
    const api = createFakeApi()
    const seen: number[] = []
    api.renderPrintPages.mockImplementation(async (pages: { widthPx: number; heightPx: number }[], opts: { format: string }, onProgress?: (d: number) => void) => {
      onProgress?.(pages.length)
      seen.push(pages.length)
      await new Promise((r) => setTimeout(r, 10))
      return pages.map(() => new Blob([new Uint8Array(4)], { type: opts.format }))
    })
    renderDialog(extras, {}, api)
    fireEvent.click(screen.getByTestId('print-save-pdf'))
    await waitFor(() => expect(vi.mocked(buildPrintPdf)).toHaveBeenCalled())
    expect(seen.at(-1)).toBe(1)
  })

  it('labels only, Drawing pages off: the rendering line names no page count while the PDF builds', async () => {
    const extras = fakeExtras({ rows: [extraRow()], drawingPagesBox: 'off', pages: [extraPage('P1')] })
    let finish: (b: Uint8Array) => void = () => {}
    vi.mocked(buildPrintPdf).mockImplementationOnce(() => new Promise<Uint8Array>((r) => { finish = r }))
    renderDialog(extras)
    fireEvent.click(screen.getByTestId('print-save-pdf'))
    await waitFor(() => expect(vi.mocked(buildPrintPdf)).toHaveBeenCalled())
    expect(screen.queryByText(/Rendering page/)).not.toBeInTheDocument()
    expect(screen.queryByText(/of 0/)).not.toBeInTheDocument()
    act(() => finish(new Uint8Array([0x25])))
  })
})

describe('the store is released', () => {
  it('stops listening to the store when it unmounts', () => {
    const extras = fakeExtras({ rows: [extraRow()] })
    const spy = vi.spyOn(extras.store, 'subscribe')
    const { unmount } = renderDialog(extras)
    expect(spy).toHaveBeenCalled()
    unmount()
    expect(() => extras.set({ blocking: 'x' })).not.toThrow()
  })
})

describe('a click on Print or Save PDF while an option field is being edited (review M12)', () => {
  const FIELD = { id: 'cols', kind: 'number' as const, label: 'Columns', value: 2 }
  /** setOption makes the set pending, as the real store does, synchronously. */
  function editingExtras() {
    const extras = fakeExtras({ rows: [extraRow({ fields: [FIELD] })], pages: [extraPage('P1')] })
    extras.setOption.mockImplementation(() => extras.set({ blocking: 'Waiting for Labels from Part Labels', pages: [], rows: [extraRow({ fields: [FIELD], spinner: true, status: 'Getting pages…' })] }))
    return extras
  }

  it.each([
    ['print-confirm', 'Print'],
    ['print-save-pdf', 'Save PDF'],
  ])('%s: the click commits the field, waits for the set, then goes ahead', async (testId) => {
    const { default: userEvent } = await import('@testing-library/user-event')
    const user = userEvent.setup()
    const extras = editingExtras()
    const { printPrint, savePdf } = renderDialog(extras)
    const input = screen.getByRole('spinbutton', { name: 'Columns' })
    await user.clear(input)
    await user.type(input, '3')
    await user.click(screen.getByTestId(testId))
    expect(extras.setOption).toHaveBeenCalledWith('com.example.labels/sheet', 'cols', 3)
    // Still waiting: nothing has gone out yet.
    expect(printPrint).not.toHaveBeenCalled()
    expect(savePdf).not.toHaveBeenCalled()
    act(() => extras.set({ blocking: null, pages: [extraPage('P1')], rows: [extraRow({ fields: [{ ...FIELD, value: 3 }] })] }))
    if (testId === 'print-confirm') await waitFor(() => expect(printPrint).toHaveBeenCalledTimes(1))
    else await waitFor(() => expect(savePdf).toHaveBeenCalledTimes(1))
  })

  it('a waiting click is dropped when something else then blocks Print', async () => {
    const { default: userEvent } = await import('@testing-library/user-event')
    const user = userEvent.setup()
    const extras = editingExtras()
    const { printPrint } = renderDialog(extras)
    const input = screen.getByRole('spinbutton', { name: 'Columns' })
    await user.clear(input)
    await user.type(input, '3')
    await user.click(screen.getByTestId('print-confirm'))
    // The person unchecks the drawing pages and the last set: nothing is left to print.
    act(() => extras.set({ blocking: null, pages: [], drawingPagesBox: 'off', rows: [extraRow({ checked: false, fields: [] })] }))
    await new Promise((r) => setTimeout(r, 20))
    expect(printPrint).not.toHaveBeenCalled()
  })
})

describe('object URLs a Print is using (review M25)', () => {
  it('holds the store\'s URLs from the click until the print job is done', async () => {
    const extras = fakeExtras({ rows: [extraRow()], pages: [extraPage('P1', 'drawing', ['blob:i'])] })
    const release = vi.fn()
    const hold = vi.fn(() => release)
    ;(extras.store as { hold?: () => () => void }).hold = hold
    let finish!: () => void
    const { printPrint } = renderDialog(extras)
    printPrint.mockImplementation(() => new Promise<void>((r) => (finish = r)))
    fireEvent.click(screen.getByTestId('print-confirm'))
    await waitFor(() => expect(printPrint).toHaveBeenCalledTimes(1))
    expect(hold).toHaveBeenCalledTimes(1)
    expect(release).not.toHaveBeenCalled()
    finish()
    await waitFor(() => expect(release).toHaveBeenCalledTimes(1))
  })
})

describe('extra rows match the dialog\'s own row styling (D6)', () => {
  it('sits in the dialog\'s 12px extras wrapper and the sheet gives it a size and a shrinkable field', () => {
    const extras = fakeExtras({ rows: [extraRow({ fields: [{ id: 'h', kind: 'length', label: 'Height', value: 3, min: 0, max: 9 }] })] })
    const { container } = renderDialog(extras)
    const wrapper = screen.getByTestId('extra-page-rows').parentElement as HTMLElement
    expect(wrapper.className).toContain('hwprint__extras')
    const css = container.querySelector('style')?.textContent ?? ''
    expect(css).toMatch(/\.hwprint__extras\s*\{[^}]*font-size:\s*12px/)
    expect(css).toMatch(/\.hwprint__extras input[^{]*\{[^}]*min-width:\s*0/)
  })
})
