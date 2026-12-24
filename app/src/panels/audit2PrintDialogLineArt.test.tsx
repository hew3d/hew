/**
 * Scaled Line art in the print dialog (audit ids HLR-5, HLR-8). Harness as
 * in PrintDialog.test.tsx.
 */
import { render, screen, fireEvent, waitFor, within } from '@testing-library/react'
import { beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'
import { PrintDialog } from './PrintDialog'
import type { ViewportApi } from '../viewport/Viewport'
import type { Scene as WasmScene } from '../wasm/loader'
import type { SceneSource } from '../print/printJob'
import { setPrintPrefs, DEFAULT_PRINT_PREFS } from '../settings/print'
import { buildPrintPdf } from '../print/pdf'

vi.mock('../print/pdf', () => ({ buildPrintPdf: vi.fn().mockResolvedValue(new Uint8Array([1])) }))

const square = () => ({
  coords: () => new Float64Array([-0.05, -0.05, 0.05, -0.05, 0.05, -0.05, 0.05, 0.05]),
  kinds: () => new Uint8Array([0, 0]),
  sids: () => new BigUint64Array([1n, 1n]),
  bounds: () => [-0.05, -0.05, 0.05, 0.05],
  free: () => {},
})
const scene = { line_drawing: vi.fn(square) }

function fakeApi() {
  return {
    getPrintView: () => ({ dir: [0, 0, -1], up: [0, 1, 0], target: [0, 0, 0], projection: 'parallel', orthoSize: { w: 1, h: 1 }, aspect: 4 / 3 }),
    computePrintExtent: vi.fn((_dir: unknown, _up: unknown, o: { hiddenOverride?: { objects: bigint[] } | null }) => {
      const empty = o.hiddenOverride?.objects.includes(99n) === true
      const w = empty ? 0 : 0.1
      return { center: [0, 0, 0], rect: { x: -w / 2, y: -w / 2, w, h: w }, depth: { min: -0.05, max: 0.05 }, empty }
    }),
    getSelectedIds: () => ({ objects: [], instances: [] }),
    getHiddenIds: () => ({ objects: [], instances: [] }),
    getSectionState: () => null,
    getRenderMode: () => 'shaded',
    collectAnnotationDrawing: () => ({ segments: [], labels: [], arrows: [] }),
    // One visible guide, under the name the renderer's collector has.
    collectGuideSegments: () => ({ lines: new Float32Array([-0.04, 0, 0, 0.04, 0, 0]), markers: new Float32Array(0), solid: new Float32Array(0) }),
    renderPrintPages: vi.fn(async (pages: unknown[], opts: { format: string; includeGuides?: boolean }) => pages.map(() => new Blob([new Uint8Array(4)], { type: opts.format }))),
  }
}

function renderDialog(api: ReturnType<typeof fakeApi>, scenes: SceneSource[] = []) {
  render(
    <PrintDialog
      getViewportApi={() => api as unknown as ViewportApi}
      getScene={() => scene as unknown as WasmScene}
      getScenes={() => scenes}
      documentName="bridge.hew"
      sceneName={null}
      printHost={{ print: vi.fn().mockResolvedValue(undefined) }}
      savePdf={vi.fn().mockResolvedValue(true)}
      onClose={() => {}}
      onPagesReady={() => {}}
    />,
  )
  fireEvent.click(within(screen.getByTestId('print-mode')).getByRole('button', { name: 'Scaled' }))
}

const note = () => screen.queryByTestId('print-warnings')?.textContent ?? ''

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

describe('PrintDialog scaled line art', () => {
  it('keeps the other Scenes vector, or says why not, when one Scene is empty', async () => {
    const scenes: SceneSource[] = [
      { sid: 1, name: 'Front', camera: null, hidden: { objects: [], instances: [] }, section: undefined },
      { sid: 2, name: 'Nothing', camera: null, hidden: { objects: [99n], instances: [] }, section: undefined },
    ]
    renderDialog(fakeApi(), scenes)
    fireEvent.change(document.getElementById('print-pages-select') as HTMLSelectElement, { target: { value: 'each_scene' } })
    fireEvent.click(screen.getByTestId('print-save-pdf'))
    await waitFor(() => expect(buildPrintPdf).toHaveBeenCalled())
    const pages = vi.mocked(buildPrintPdf).mock.calls[0][0].pages
    expect(pages.length).toBeGreaterThan(1)
    expect(pages[0].vector !== null || note() !== '').toBe(true)
  })

  it('shows the guides, or says it cannot, when Guides is ticked', async () => {
    const api = fakeApi()
    renderDialog(api)
    const preview = () => Array.from(document.querySelectorAll('[data-testid=print-preview-page]'), (p) => p.innerHTML).join('')
    await waitFor(() => expect(preview()).toContain('<svg'))
    const without = preview()
    fireEvent.click(screen.getByRole('checkbox', { name: 'Guides' }))
    await waitFor(
      () => {
        const drawnInVector = preview() !== without
        const drawnInBitmap = api.renderPrintPages.mock.calls.some(([, o]) => o.includeGuides === true)
        expect(drawnInVector || drawnInBitmap || /guide/i.test(note())).toBe(true)
      },
      { timeout: 1500 },
    )
  })
})
