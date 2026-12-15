/* oxlint-disable lingui/no-unlocalized-strings -- test data */
/**
 * Executable spec for the phone Print sheet with extra page rows (work
 * package W4-tests; M5-PLAN D27): the same rows, option fields and "Drawing
 * pages" box as the dialog, from the same controller, under the sheet's
 * existing options; no cut-list checkbox. Harness copied from
 * PrintSheet.test.tsx; see PrintDialog.extras.test.tsx for the contract
 * (`pluginPrint` prop, `print-blocked` reason). The dialog's page-building
 * cases are not repeated: they are the controller's.
 */
import { act, render, screen, fireEvent, waitFor } from '@testing-library/react'
import { beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'
import type { Scene as WasmScene } from '../wasm/loader'
import { PrintSheet, type PrintSheetProps } from './PrintSheet'
import type { ViewportApi } from '../viewport/Viewport'
import type { PrintHost } from '../print/printHost'
import { getPrintPrefs, setPrintPrefs, DEFAULT_PRINT_PREFS } from '../settings/print'
import { buildPrintPdf } from '../print/pdf'
import type { AnnotationDrawing } from '../viewport/SceneRenderer'
import { extraPage, extraRow, fakeExtras, type FakeExtras } from '../plugins/printExtrasFake'

vi.mock('../print/pdf', () => ({
  buildPrintPdf: vi.fn().mockResolvedValue(new Uint8Array([0x25, 0x50, 0x44, 0x46])),
}))
const mockCutListRows = vi.hoisted(() => vi.fn(() => [] as { label: string; section: string; size: string; depth: number }[]))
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

function renderSheet(extras: FakeExtras | null | undefined, api = createFakeApi(), getScene: PrintSheetProps['getScene'] = () => null) {
  const printHost: PrintHost = { print: vi.fn().mockResolvedValue(undefined) }
  const savePdf = vi.fn().mockResolvedValue(true)
  const props: PrintSheetProps = {
    open: true,
    orientation: 'portrait',
    getViewportApi: () => api as unknown as ViewportApi,
    getScene,
    getScenes: () => [],
    documentName: 'bridge.hew',
    sceneName: null,
    printHost,
    savePdf,
    onClose: vi.fn(),
    ...(extras === undefined ? {} : { pluginPrint: extras === null ? null : extras.store }),
  }
  return { ...render(<PrintSheet {...props} />), api, savePdf }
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

describe('PrintSheet with extra page rows', () => {
  it.each([[undefined], [null]])('production build (store %s): no rows, no box, no reason', (store) => {
    renderSheet(store)
    expect(screen.queryByTestId('extra-page-rows')).not.toBeInTheDocument()
    expect(screen.queryByRole('checkbox', { name: 'Drawing pages' })).not.toBeInTheDocument()
    expect(screen.queryByTestId('print-blocked')).not.toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Print…' })).toBeEnabled()
  })

  it('draws the same rows and fields; a click reaches the store', () => {
    const extras = fakeExtras({ rows: [extraRow({ checked: false, status: '', fields: [] }), extraRow({ key: 'c.d/y', text: 'Tags (Tagger)', checked: true, fields: [{ id: 'f', kind: 'check', label: 'Frame', value: true }] })] })
    renderSheet(extras)
    fireEvent.click(screen.getByRole('checkbox', { name: 'Labels (Part Labels)' }))
    expect(extras.setChecked).toHaveBeenCalledWith('com.example.labels/sheet', true)
    fireEvent.click(screen.getByRole('checkbox', { name: 'Frame' }))
    expect(extras.setOption).toHaveBeenCalledWith('c.d/y', 'f', false)
  })

  it('has no cut-list checkbox, as before', () => {
    renderSheet(fakeExtras({ rows: [extraRow()] }))
    expect(screen.queryByRole('checkbox', { name: /Cut list/ })).not.toBeInTheDocument()
  })

  it('a paper-live view with the saved cut list on gives no cut list page, and the saved setting stays on (C10)', async () => {
    setPrintPrefs({ ...getPrintPrefs(), cutList: true })
    mockCutListRows.mockReturnValue([{ label: 'Leg', section: '', size: '1 x 2 x 3', depth: 0 }])
    const { savePdf } = renderSheet(
      fakeExtras({ rows: [extraRow()], drawingPagesBox: 'off', cutListBox: 'off', pages: [extraPage('P1', 'paper')] }),
      createFakeApi(),
      () => ({} as unknown as WasmScene),
    )
    fireEvent.click(screen.getByRole('button', { name: 'Save PDF…' }))
    await waitFor(() => expect(savePdf).toHaveBeenCalledTimes(1))
    expect(vi.mocked(buildPrintPdf).mock.calls[0][0].pages).toHaveLength(1)
    expect(getPrintPrefs().cutList).toBe(true)
  })

  it('with the view saved and the setting on, the cut list page still prints from the sheet (today)', async () => {
    setPrintPrefs({ ...getPrintPrefs(), cutList: true })
    mockCutListRows.mockReturnValue([{ label: 'Leg', section: '', size: '1 x 2 x 3', depth: 0 }])
    const { savePdf } = renderSheet(
      fakeExtras({ rows: [extraRow({ checked: false })], drawingPagesBox: 'hidden', cutListBox: 'saved' }),
      createFakeApi(),
      () => ({} as unknown as WasmScene),
    )
    fireEvent.click(screen.getByRole('button', { name: 'Save PDF…' }))
    await waitFor(() => expect(savePdf).toHaveBeenCalledTimes(1))
    expect(vi.mocked(buildPrintPdf).mock.calls[0][0].pages).toHaveLength(2)
  })

  it('shows the "Drawing pages" box when the store says so', () => {
    const extras = fakeExtras({ rows: [extraRow()], drawingPagesBox: 'on' })
    renderSheet(extras)
    fireEvent.click(screen.getByRole('checkbox', { name: 'Drawing pages' }))
    expect(extras.setDrawingPages).toHaveBeenCalledWith(false)
  })

  it('a pending set disables both buttons and says why; settling lifts it', () => {
    const extras = fakeExtras({ rows: [extraRow({ status: 'Getting pages…', spinner: true })], blocking: 'Waiting for Labels from Part Labels' })
    renderSheet(extras)
    expect(screen.getByTestId('print-blocked')).toHaveTextContent('Waiting for Labels from Part Labels')
    expect(screen.getByRole('button', { name: 'Print…' })).toBeDisabled()
    expect(screen.getByRole('button', { name: 'Save PDF…' })).toBeDisabled()
    extras.set({ blocking: null })
    expect(screen.queryByTestId('print-blocked')).not.toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Print…' })).toBeEnabled()
  })

  it('Drawing pages off with nothing else: "Nothing to print", buttons disabled', () => {
    renderSheet(fakeExtras({ rows: [extraRow()], drawingPagesBox: 'off', pages: [] }))
    expect(screen.getByTestId('print-blocked')).toHaveTextContent('Nothing to print')
    expect(screen.getByRole('button', { name: 'Save PDF…' })).toBeDisabled()
  })

  it('labels only, Drawing pages off: the status line names no page count while the PDF builds', async () => {
    let finish: (b: Uint8Array) => void = () => {}
    vi.mocked(buildPrintPdf).mockImplementationOnce(() => new Promise<Uint8Array>((r) => { finish = r }))
    renderSheet(fakeExtras({ rows: [extraRow()], drawingPagesBox: 'off', pages: [extraPage('P1', 'paper')] }))
    fireEvent.click(screen.getByRole('button', { name: 'Scaled' }))
    fireEvent.click(screen.getByRole('button', { name: 'Save PDF…' }))
    await waitFor(() => expect(buildPrintPdf).toHaveBeenCalled())
    expect(screen.queryByText(/Rendering page/)).not.toBeInTheDocument()
    expect(screen.queryByText(/of 0/)).not.toBeInTheDocument()
    act(() => finish(new Uint8Array([0x25])))
  })

  it('Drawing pages off with an empty model still saves the plugin pages, and only them', async () => {
    const api = createFakeApi()
    api.computePrintExtent.mockReturnValue({ center: [0, 0, 0], rect: { x: 0, y: 0, w: 0, h: 0 }, depth: { min: 0, max: 0 }, empty: true })
    const { savePdf } = renderSheet(fakeExtras({ rows: [extraRow()], drawingPagesBox: 'off', pages: [extraPage('P1', 'paper')] }), api)
    fireEvent.click(screen.getByRole('button', { name: 'Scaled' }))
    expect(screen.queryByText('Nothing visible to print.')).not.toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: 'Save PDF…' }))
    await waitFor(() => expect(savePdf).toHaveBeenCalledTimes(1))
    const pages = vi.mocked(buildPrintPdf).mock.calls[0][0].pages
    expect(pages).toHaveLength(1)
    expect(pages[0]).toMatchObject({ blank: true })
    expect(api.renderPrintPages).not.toHaveBeenCalled()
  })

  it('tells the store it is open, and closed again on unmount', () => {
    const extras = fakeExtras({ rows: [extraRow()] })
    const { unmount } = renderSheet(extras)
    expect(extras.configure.mock.calls.at(-1)![0]).toMatchObject({ open: true })
    unmount()
    expect(extras.configure.mock.calls.at(-1)![0].open).toBe(false)
  })
})

describe('PrintSheet: a set holds the job to an orientation (P10)', () => {
  const BY = 'Labels (Part Labels)'
  const note = () => screen.queryByTestId('print-orientation-note')

  it('nothing governs: no line', () => {
    renderSheet(fakeExtras({ rows: [extraRow()] }))
    expect(note()).not.toBeInTheDocument()
  })

  it.each([
    ['portrait', `Portrait, set by ${BY}`],
    ['landscape', `Landscape, set by ${BY}`],
  ] as const)('%s: one line above the rows, and the paper follows', (value, text) => {
    const extras = fakeExtras({ rows: [extraRow()], orientation: { value, by: BY } })
    renderSheet(extras)
    expect(note()).toHaveTextContent(text)
    expect(note()!.compareDocumentPosition(screen.getByTestId('extra-page-rows')) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()
    const paper = extras.configure.mock.calls.at(-1)![0].paper as { w: number; h: number }
    expect(paper.w > paper.h).toBe(value === 'landscape')
  })

  it('goes when nothing governs any more', () => {
    const extras = fakeExtras({ rows: [extraRow()], orientation: { value: 'portrait', by: BY } })
    renderSheet(extras)
    extras.set({ orientation: null })
    expect(note()).not.toBeInTheDocument()
  })

  it('the layout prop is not the print orientation: a landscape phone still says portrait', () => {
    const extras = fakeExtras({ rows: [extraRow()], orientation: { value: 'portrait', by: BY } })
    render(
      <PrintSheet
        open
        orientation="landscape"
        getViewportApi={() => createFakeApi() as unknown as ViewportApi}
        getScene={() => null}
        getScenes={() => []}
        documentName="bridge.hew"
        sceneName={null}
        printHost={{ print: vi.fn().mockResolvedValue(undefined) }}
        savePdf={vi.fn().mockResolvedValue(true)}
        onClose={vi.fn()}
        pluginPrint={extras.store}
      />,
    )
    expect(note()).toHaveTextContent(`Portrait, set by ${BY}`)
  })

  it('draws a row note, and gives a select the remaining width', () => {
    const select = { id: 's', kind: 'select' as const, label: 'Sheet', value: 'a', choices: [{ value: 'a', label: 'A4, 3 across and 8 down' }] }
    renderSheet(fakeExtras({ rows: [extraRow({ note: `Prints in portrait, set by ${BY}`, fields: [select] })] }))
    expect(screen.getByText(`Prints in portrait, set by ${BY}`)).toBeInTheDocument()
    const el = screen.getByRole('combobox', { name: 'Sheet' })
    expect(el.style.maxWidth).toBe('100%')
    expect(el.style.flex).toBe('1 1 auto')
    expect(el.title).toBe('A4, 3 across and 8 down')
    expect(el.closest('label')!.style.flexWrap).toBe('wrap')
  })
})

describe('PrintSheet: a click on Print while an option field is being edited (review M12)', () => {
  it('commits the field, waits for the set, then prints', async () => {
    const { default: userEvent } = await import('@testing-library/user-event')
    const user = userEvent.setup()
    const FIELD = { id: 'cols', kind: 'number' as const, label: 'Columns', value: 2 }
    const extras = fakeExtras({ rows: [extraRow({ fields: [FIELD] })], pages: [extraPage('P1')] })
    extras.setOption.mockImplementation(() => extras.set({ blocking: 'Waiting for Labels from Part Labels', pages: [], rows: [extraRow({ fields: [FIELD], spinner: true, status: 'Getting pages…' })] }))
    const printHost: PrintHost = { print: vi.fn().mockResolvedValue(undefined) }
    const api = createFakeApi()
    render(
      <PrintSheet
        open
        orientation="portrait"
        getViewportApi={() => api as unknown as ViewportApi}
        getScene={() => null}
        getScenes={() => []}
        documentName="bridge.hew"
        sceneName={null}
        printHost={printHost}
        savePdf={vi.fn().mockResolvedValue(true)}
        onClose={vi.fn()}
        pluginPrint={extras.store}
      />,
    )
    const input = screen.getByRole('spinbutton', { name: 'Columns' })
    await user.clear(input)
    await user.type(input, '3')
    await user.click(screen.getByRole('button', { name: 'Print…' }))
    expect(extras.setOption).toHaveBeenCalledWith('com.example.labels/sheet', 'cols', 3)
    expect(printHost.print).not.toHaveBeenCalled()
    act(() => extras.set({ blocking: null, pages: [extraPage('P1')], rows: [extraRow({ fields: [{ ...FIELD, value: 3 }] })] }))
    await waitFor(() => expect(printHost.print).toHaveBeenCalledTimes(1))
  })
})
