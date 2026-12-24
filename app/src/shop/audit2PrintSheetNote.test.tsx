/**
 * The phone print sheet must say when a Line-art job prints as a bitmap
 * (audit id HLR-14). Harness as in PrintSheet.test.tsx.
 */
import { render, screen, fireEvent, waitFor } from '@testing-library/react'
import { beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'
import { PrintSheet } from './PrintSheet'
import type { ViewportApi } from '../viewport/Viewport'
import type { Scene as WasmScene } from '../wasm/loader'
import { setPrintPrefs, DEFAULT_PRINT_PREFS } from '../settings/print'

vi.mock('../print/pdf', () => ({ buildPrintPdf: vi.fn().mockResolvedValue(new Uint8Array([1])) }))

const api = {
  getPrintView: () => ({ dir: [0, 0, -1], up: [0, 1, 0], target: [0, 0, 0], projection: 'parallel', orthoSize: { w: 1, h: 1 }, aspect: 4 / 3 }),
  computePrintExtent: () => ({ center: [0, 0, 0], rect: { x: -0.05, y: -0.05, w: 0.1, h: 0.1 }, depth: { min: -0.05, max: 0.05 }, empty: false }),
  getSelectedIds: () => ({ objects: [], instances: [] }),
  getHiddenIds: () => ({ objects: [], instances: [] }),
  getSectionState: () => null,
  getRenderMode: () => 'shaded',
  collectAnnotationDrawing: () => ({ segments: [], labels: [], arrows: [] }),
  renderPrintPages: async (pages: unknown[], opts: { format: string }) => pages.map(() => new Blob([new Uint8Array(4)], { type: opts.format })),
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
})

describe('PrintSheet line art', () => {
  it('says the model is too complex for line work and prints as a bitmap', async () => {
    const scene = {
      line_drawing: vi.fn(() => {
        throw new Error('TooComplex: 1 pairs, budget 0')
      }),
    }
    render(
      <PrintSheet
        open
        orientation="portrait"
        getViewportApi={() => api as unknown as ViewportApi}
        getScene={() => scene as unknown as WasmScene}
        getScenes={() => []}
        documentName="bridge.hew"
        sceneName={null}
        printHost={{ print: vi.fn() }}
        savePdf={vi.fn().mockResolvedValue(true)}
        onClose={() => {}}
      />,
    )
    fireEvent.click(screen.getByRole('button', { name: 'Scaled' }))
    await waitFor(() => expect(scene.line_drawing).toHaveBeenCalled())
    await waitFor(() => expect(screen.getByRole('dialog').textContent).toMatch(/too complex for vector line work/), { timeout: 2000 })
  })
})
