// @vitest-environment jsdom
/**
 * io/fileHost.ts — makeFileHost() under the desktop shell returns a hand-written
 * shim that defers to TauriFileHost. Its exportBinary must forward the optional
 * fourth argument (`start`, M5-FOLLOWUP P26), so Save PDF from the Print dialog
 * opens in the document's folder on desktop.
 *
 * isTauri is read when the module loads, so the Tauri marker is set first.
 */
import { beforeEach, describe, expect, it, vi } from 'vitest'

vi.hoisted(() => {
  ;(window as unknown as { __TAURI_INTERNALS__: unknown }).__TAURI_INTERNALS__ = {}
})

const mockInvoke = vi.hoisted(() => vi.fn())
vi.mock('@tauri-apps/api/core', () => ({ invoke: mockInvoke }))

import { makeFileHost } from './fileHost'

const pdf = { description: 'PDF', ext: 'pdf', mime: 'application/pdf' }
const filters = [{ name: 'PDF', extensions: ['pdf'] }]

beforeEach(() => {
  mockInvoke.mockReset()
  mockInvoke.mockResolvedValueOnce('/Users/k/Docs/plan.pdf') // pick_save_path
  mockInvoke.mockResolvedValueOnce(undefined) // write_file_bytes
})

describe('makeFileHost() on the desktop shell, exportBinary', () => {
  it('forwards the start argument so the dialog opens in the document folder', async () => {
    await makeFileHost().exportBinary(new Uint8Array([1]), 'plan.pdf', pdf, {
      near: { name: 'plan.hew', format: 'hew', handle: '/Users/k/Docs/plan.hew' },
    })
    const pick = mockInvoke.mock.calls.find(([cmd]) => cmd === 'pick_save_path')
    expect(pick?.[1]).toStrictEqual({ defaultName: 'plan.pdf', filters, directory: '/Users/k/Docs' })
  })

  it('sends today\'s arguments when no start is passed', async () => {
    await makeFileHost().exportBinary(new Uint8Array([1]), 'plan.pdf', pdf)
    const pick = mockInvoke.mock.calls.find(([cmd]) => cmd === 'pick_save_path')
    expect(pick?.[1]).toStrictEqual({ defaultName: 'plan.pdf', filters })
  })
})
