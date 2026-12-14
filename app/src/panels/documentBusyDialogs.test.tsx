/**
 * Dialogs while a plugin command holds the document (lost-actions D5, D10,
 * D17): the control that writes the model is disabled with the reason,
 * whether the dialog opened before or during the run; closing, cancelling and
 * browsing still work.
 */
import { act, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { setBusy } from '../api/busyState'
import { expectOff, flushTimers, hold, release } from '../test/busyKit'
import { taggedDispatch } from '../test/taggedDispatch'
import type { FontFaceEntry, FontProviderSet } from '../text/fontSources'
import type { Scene as WasmScene } from '../wasm/loader'
import { MakeSolidWizard, resetWizardWidth } from './MakeSolidWizard'
import { MakeSolidSketches } from './MakeSolidSketches'
import { TextDialog } from './TextDialog'
import { RescaleConfirmDialog } from './RescaleConfirmDialog'
import { LeftoverDialog } from './LeftoverDialog'
import { ThickenDialog } from './ThickenDialog'
import { UnsavedChangesDialog } from './UnsavedChangesDialog'

const fonts = vi.hoisted(() => ({
  entry: { id: 'a', family: 'Alpha', style: 'Regular', source: 'bundled', locator: {} },
}))
vi.mock('../text/fontSources', async () => {
  const actual = await vi.importActual<typeof import('../text/fontSources')>('../text/fontSources')
  return {
    LocalFontPermissionDeniedError: actual.LocalFontPermissionDeniedError,
    resolveFontProviders: async (): Promise<FontProviderSet> => {
      const provider = (kind: 'bundled' | 'user', list: FontFaceEntry[]) => ({
        kind,
        available: async () => true,
        list: async () => list,
        bytes: async () => new ArrayBuffer(0),
      })
      return { bundled: provider('bundled', [fonts.entry as FontFaceEntry]), system: null, user: provider('user', []) }
    },
    loadUserFontFile: async () => {
      throw new Error('unused')
    },
  }
})
vi.mock('../text/fonts', async () => {
  const actual = await vi.importActual<typeof import('../text/fonts')>('../text/fonts')
  return {
    ...actual,
    loadFontEntry: async () => ({ id: 'a', label: 'Alpha', source: 'bundled', font: {} }),
    lastSelectedFont: () => null,
    rememberSelectedFont: () => {},
  }
})
vi.mock('../text/outlineValidation', () => ({ validateGlyphOutlines: () => [] }))
vi.stubGlobal(
  'FontFace',
  class {
    async load() {
      return this
    }
  },
)
if (!('fonts' in document)) {
  Object.defineProperty(document, 'fonts', { value: { add: () => {} }, configurable: true })
}

beforeEach(() => resetWizardWidth())
afterEach(() => act(() => setBusy(null)))

const btn = (name: string) => screen.getByRole('button', { name })

// --------------------------------------------------------------------------
// Make Solid (objects)
// --------------------------------------------------------------------------

describe('document_busy: Make Solid wizard', () => {
  const RIM = { role: 'outer', planar: true, closed: true, cappable: true, sheet_edge: false, shared: false, perimeter: 4, extent: 1, edges: 4 }
  const ROWS = [
    {
      object: '1', name: 'Wall', definition: null, definition_name: null, placements: 1, instances: [], accepted: false,
      family: null, verdict: { kind: 'cappable' }, rims: [RIM], branching_vertices: 0, islands: 1,
    },
  ]
  const COUNTS = { objects: 1, solids: 0, flat_sheets: 0, bent_sheets: 0, cappable: 1, holes: 0, mixed: 0, non_manifold: 0, seam_families: 0 }

  function setup() {
    const scene = {
      health_report_json: vi.fn(() => JSON.stringify({ rows: ROWS, families: [], counts: COUNTS })),
      last_import_object_ids: vi.fn(() => new BigUint64Array()),
      api_connection_open: vi.fn(() => 3),
      api_connection_close: vi.fn(),
      object_public_ids: vi.fn((ids: BigUint64Array) => Array.from(ids, (id) => `obj_${id}`)),
      api_dispatch: vi.fn(taggedDispatch((_c: number, raw: string) => {
        const req = JSON.parse(raw) as { id: number }
        return JSON.stringify({ jsonrpc: '2.0', id: req.id, result: {} })
      })),
    }
    const props = {
      scene: scene as unknown as WasmScene,
      scope: 'selection' as const,
      objectIds: [1n],
      onClose: vi.fn(),
      onIsolate: vi.fn(),
      onClearIsolation: vi.fn(),
      onHealthOverlay: vi.fn(),
      onGeometryChanged: vi.fn(),
      onToast: vi.fn(),
    }
    render(<MakeSolidWizard {...props} />)
    return { scene, props }
  }

  async function expectConfirmOff(name: string, scene: ReturnType<typeof setup>['scene']) {
    const confirm = btn(name)
    expectOff(confirm)
    fireEvent.click(confirm)
    await flushTimers()
    expect(scene.api_dispatch).not.toHaveBeenCalled()
  }

  it('overview: "Use recommended choices" is disabled; stepping and closing are not', async () => {
    const { scene, props } = setup()
    hold()
    await expectConfirmOff('Use recommended choices', scene)
    expect(btn('Go step by step')).not.toBeDisabled()
    fireEvent.click(btn('Close'))
    expect(props.onClose).toHaveBeenCalled()
  })

  it('ready page, busy beginning there: "Make Solid" is disabled, and works again afterwards', async () => {
    const { scene } = setup()
    fireEvent.click(btn('Go step by step'))
    fireEvent.click(btn('Accept'))
    hold()
    await expectConfirmOff('Make Solid', scene)
    expect(btn('Back')).not.toBeDisabled()
    release()
    fireEvent.click(btn('Make Solid'))
    await waitFor(() => expect(scene.api_dispatch).toHaveBeenCalled())
  })

  it('a run clicked just before busy began never reaches the kernel', async () => {
    const { scene } = setup()
    fireEvent.click(btn('Use recommended choices'))
    hold()
    await flushTimers()
    expect(scene.api_dispatch).not.toHaveBeenCalled()
  })
})

// --------------------------------------------------------------------------
// Make Solid (sketches)
// --------------------------------------------------------------------------

describe('document_busy: Make Solid from sketches', () => {
  it('"Make Solid" is disabled with the reason; closing is not', () => {
    const scene = {
      make_solid_from_sketches: vi.fn(() => JSON.stringify({ cells: [] })),
      faces_open_edge_segments: vi.fn(() => new Float32Array([0, 0])),
    }
    const onClose = vi.fn()
    render(
      <MakeSolidSketches scene={scene as unknown as WasmScene} sketchIds={[3n]} docRev={0} onClose={onClose}
        onHealthOverlay={vi.fn()} onGeometryChanged={vi.fn()} onSelectObject={vi.fn()} onToast={vi.fn()} />,
    )
    const run = btn('Make Solid')
    hold()
    expectOff(run)
    fireEvent.click(run)
    expect(scene.make_solid_from_sketches).not.toHaveBeenCalled()
    fireEvent.keyDown(document, { key: 'Escape' })
    expect(onClose).toHaveBeenCalled()
  })

  it('opened while busy, it is disabled from the first render', () => {
    hold()
    render(
      <MakeSolidSketches scene={{} as unknown as WasmScene} sketchIds={[3n]} docRev={0} onClose={vi.fn()}
        onHealthOverlay={vi.fn()} onGeometryChanged={vi.fn()} onSelectObject={vi.fn()} onToast={vi.fn()} />,
    )
    expectOff(btn('Make Solid'))
  })
})

// --------------------------------------------------------------------------
// 3D Text
// --------------------------------------------------------------------------

describe('document_busy: 3D Text dialog', () => {
  it('OK is disabled with the reason, the typed text is kept, and it places after', async () => {
    const onPlace = vi.fn()
    const onCancel = vi.fn()
    render(<TextDialog onPlace={onPlace} onCancel={onCancel} />)
    const text = screen.getByRole('textbox', { name: 'Text' }) as HTMLTextAreaElement
    fireEvent.change(text, { target: { value: 'Shed' } })
    await waitFor(() => expect(btn('OK')).not.toBeDisabled())
    hold()
    expectOff(btn('OK'))
    fireEvent.click(btn('OK'))
    expect(onPlace).not.toHaveBeenCalled()
    expect(text.value).toBe('Shed')
    expect(btn('Cancel')).not.toBeDisabled()
    release()
    fireEvent.click(btn('OK'))
    expect(onPlace).toHaveBeenCalledWith(expect.objectContaining({ text: 'Shed' }))
  })
})

// --------------------------------------------------------------------------
// Rescale, leftover data, thickness
// --------------------------------------------------------------------------

describe('document_busy: confirmations', () => {
  it('Rescale: Resize is disabled with the reason; Cancel works', () => {
    const onConfirm = vi.fn()
    const onCancel = vi.fn()
    render(
      <RescaleConfirmDialog currentDistance={1} typedDistance={2} factor={2} scope={null} onConfirm={onConfirm}
        onCancel={onCancel} />,
    )
    const resize = btn('Resize')
    hold()
    expectOff(resize)
    fireEvent.click(resize)
    expect(onConfirm).not.toHaveBeenCalled()
    fireEvent.click(btn('Cancel'))
    expect(onCancel).toHaveBeenCalled()
  })

  it('Leftover data: Clean up is disabled with the reason; Keep and Escape work', () => {
    const onKeep = vi.fn()
    const onCleanUp = vi.fn()
    render(<LeftoverDialog leftovers={[]} onKeep={onKeep} onCleanUp={onCleanUp} />)
    const clean = btn('Clean up')
    hold()
    expectOff(clean)
    fireEvent.click(clean)
    expect(onCleanUp).not.toHaveBeenCalled()
    fireEvent.click(btn('Keep'))
    fireEvent.keyDown(document, { key: 'Escape' })
    expect(onKeep).toHaveBeenCalledTimes(2)
  })

  it('Add thickness: the busyReason it is given disables the confirm button', () => {
    const onConfirm = vi.fn()
    render(<ThickenDialog count={1} onConfirm={onConfirm} onCancel={vi.fn()} busyReason="Waiting for Cut list to finish" />)
    expectOff(btn('Add thickness'))
    fireEvent.click(btn('Add thickness'))
    expect(onConfirm).not.toHaveBeenCalled()
  })
})

// --------------------------------------------------------------------------
// Unsaved changes
// --------------------------------------------------------------------------

describe('document_busy: Unsaved changes dialog', () => {
  const scene = { history_entries_json: () => JSON.stringify({ undo: [], redo: [], savedDepth: 0 }) } as unknown as WasmScene

  it("Save is disabled with the reason; Don't Save, Cancel and Escape work", () => {
    const onSave = vi.fn(async () => true)
    const onDontSave = vi.fn()
    const onCancel = vi.fn()
    render(<UnsavedChangesDialog scene={scene} reasons={new Set()} onSave={onSave} onDontSave={onDontSave} onCancel={onCancel} />)
    const save = btn('Save')
    hold()
    expectOff(save)
    fireEvent.click(save)
    expect(onSave).not.toHaveBeenCalled()
    expect(btn('Don’t Save')).not.toBeDisabled()
    fireEvent.click(btn('Don’t Save'))
    expect(onDontSave).toHaveBeenCalled()
    fireEvent.click(btn('Cancel'))
    fireEvent.keyDown(document, { key: 'Escape' })
    expect(onCancel).toHaveBeenCalledTimes(2)
  })

  it('opened while busy, Save comes back when the command ends', async () => {
    hold()
    const onSave = vi.fn(async () => true)
    render(<UnsavedChangesDialog scene={scene} reasons={new Set()} onSave={onSave} onDontSave={vi.fn()} onCancel={vi.fn()} />)
    expectOff(btn('Save'))
    release()
    await act(async () => {
      fireEvent.click(btn('Save'))
    })
    expect(onSave).toHaveBeenCalledOnce()
  })
})
