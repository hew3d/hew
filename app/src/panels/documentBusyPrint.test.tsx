/**
 * Fable's rulings on lost actions, batch 1, Q4d (D17, D23): a Print dialog
 * that was already open when a plugin command took the document has Save
 * PDF and Print disabled with the busy reason; Cancel and close stay live;
 * both come back when the command ends. Covers the desktop dialog
 * (`PrintDialog`) and Shop Mode's `PrintSheet`.
 *
 * The harness mirrors `PrintDialog.test.tsx` and `shop/PrintSheet.test.tsx`.
 */
import { act, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'
import { PrintDialog } from './PrintDialog'
import { PrintSheet } from '../shop/PrintSheet'
import type { ViewportApi } from '../viewport/Viewport'
import type { PrintHost } from '../print/printHost'
import { setPrintPrefs, DEFAULT_PRINT_PREFS } from '../settings/print'
import { buildPrintPdf } from '../print/pdf'
import type { AnnotationDrawing } from '../viewport/SceneRenderer'
import { expectOff, hold, release } from '../test/busyKit'

vi.mock('../print/pdf', () => ({
  buildPrintPdf: vi.fn().mockResolvedValue(new Uint8Array([0x25, 0x50, 0x44, 0x46])),
}))
vi.mock('../print/cutList', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../print/cutList')>()
  return { ...actual, cutListRows: vi.fn(() => []) }
})

function createFakeApi() {
  return {
    getPrintView: vi.fn(() => ({
      dir: [0, 0, -1] as [number, number, number],
      up: [0, 1, 0] as [number, number, number],
      target: [0, 0, 0] as [number, number, number],
      projection: 'perspective' as const,
      orthoSize: { w: 1, h: 1 },
      aspect: 4 / 3,
    })),
    computePrintExtent: vi.fn(() => ({
      center: [0, 0, 0] as [number, number, number],
      rect: { x: -0.05, y: -0.05, w: 0.1, h: 0.1 },
      depth: { min: -0.05, max: 0.05 },
      empty: false,
    })),
    getSelectedIds: vi.fn(() => ({ objects: [] as bigint[], instances: [] as bigint[] })),
    getHiddenIds: vi.fn(() => ({ objects: [] as bigint[], instances: [] as bigint[] })),
    getSectionState: vi.fn(() => null),
    collectAnnotationDrawing: vi.fn((): AnnotationDrawing => ({ segments: [], labels: [], arrows: [] })),
    renderPrintPages: vi.fn(async (pages: { widthPx: number; heightPx: number }[], opts: { format: string }) =>
      pages.map(() => new Blob([new Uint8Array(4)], { type: opts.format })),
    ),
  }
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
  vi.mocked(buildPrintPdf).mockClear()
})

afterEach(() => {
  release()
})

function mountDialog() {
  const api = createFakeApi()
  const onClose = vi.fn()
  const printPrint = vi.fn().mockResolvedValue(undefined)
  const printHost: PrintHost = { print: printPrint }
  const savePdf = vi.fn().mockResolvedValue(true)
  render(
    <PrintDialog
      getViewportApi={() => api as unknown as ViewportApi}
      getScene={() => null}
      getScenes={() => []}
      documentName="bridge.hew"
      sceneName={null}
      printHost={printHost}
      savePdf={savePdf}
      onClose={onClose}
      onPagesReady={vi.fn()}
    />,
  )
  return {
    onClose,
    printPrint,
    savePdf,
    saveBtn: () => screen.getByTestId('print-save-pdf'),
    printBtn: () => screen.getByTestId('print-confirm'),
    cancelBtn: () => screen.getByRole('button', { name: /^(cancel|done)$/i }),
  }
}

function mountSheet() {
  const api = createFakeApi()
  const onClose = vi.fn()
  const printPrint = vi.fn().mockResolvedValue(undefined)
  const printHost: PrintHost = { print: printPrint }
  const savePdf = vi.fn().mockResolvedValue(true)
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
      savePdf={savePdf}
      onClose={onClose}
    />,
  )
  return {
    onClose,
    printPrint,
    savePdf,
    saveBtn: () => screen.getByRole('button', { name: 'Save PDF…' }),
    printBtn: () => screen.getByRole('button', { name: 'Print…' }),
  }
}

describe('Q4d: the File > Print dialog already open when busy begins', () => {
  it('Save PDF and Print are disabled with the reason; Cancel is live; all come back after', async () => {
    const d = mountDialog()
    await waitFor(() => expect(d.saveBtn()).not.toBeDisabled())
    hold()
    expectOff(d.saveBtn())
    expectOff(d.printBtn())
    expect(d.cancelBtn()).not.toBeDisabled()
    fireEvent.click(d.saveBtn())
    fireEvent.click(d.printBtn())
    await act(async () => { await new Promise((r) => setTimeout(r, 30)) })
    expect(d.savePdf).not.toHaveBeenCalled()
    expect(d.printPrint).not.toHaveBeenCalled()
    expect(buildPrintPdf).not.toHaveBeenCalled()
    fireEvent.click(d.cancelBtn())
    expect(d.onClose).toHaveBeenCalledTimes(1)
    release()
    expect(d.saveBtn()).not.toBeDisabled()
    expect(d.printBtn()).not.toBeDisabled()
  })

  it('Enter, which prints from the dialog, does nothing while busy; Escape still closes', async () => {
    const d = mountDialog()
    await waitFor(() => expect(d.printBtn()).not.toBeDisabled())
    hold()
    fireEvent.keyDown(window, { key: 'Enter' })
    await act(async () => { await new Promise((r) => setTimeout(r, 30)) })
    expect(d.printPrint).not.toHaveBeenCalled()
    fireEvent.keyDown(window, { key: 'Escape' })
    expect(d.onClose).toHaveBeenCalledTimes(1)
  })

  it('a dialog opened while busy is disabled from the first paint', async () => {
    hold()
    const d = mountDialog()
    expectOff(d.saveBtn())
    expectOff(d.printBtn())
  })
})

describe('Q4d: the Shop Mode Print sheet already open when busy begins', () => {
  it('Save PDF and Print are disabled with the reason; closing is live; all come back after', async () => {
    const s = mountSheet()
    await waitFor(() => expect(s.saveBtn()).not.toBeDisabled())
    hold()
    expectOff(s.saveBtn())
    expectOff(s.printBtn())
    fireEvent.click(s.saveBtn())
    fireEvent.click(s.printBtn())
    await act(async () => { await new Promise((r) => setTimeout(r, 30)) })
    expect(s.savePdf).not.toHaveBeenCalled()
    expect(s.printPrint).not.toHaveBeenCalled()
    fireEvent.click(screen.getByTestId('shop-print-scrim'))
    expect(s.onClose).toHaveBeenCalledTimes(1)
    release()
    expect(s.saveBtn()).not.toBeDisabled()
    expect(s.printBtn()).not.toBeDisabled()
  })
})
