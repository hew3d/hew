/** The current paint material across a document replacement (web). */
import { readFile } from 'node:fs/promises'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'
import init, { Scene, version } from './wasm/pkg/wasm_api.js'
import { setShowWelcome } from './settings/welcomeScreen'

const probe = vi.hoisted(() => ({
  material: undefined as bigint | undefined,
  sample: undefined as ((id: bigint) => void) | undefined,
}))

vi.mock('./wasm/loader', () => ({
  loadKernel: async () => ({ version, demo_mesh: vi.fn(), newScene: () => new Scene() }),
}))
vi.mock('./viewport/Viewport', async (importOriginal) => ({
  ...(await importOriginal<typeof import('./viewport/Viewport')>()),
  default: (p: { currentMaterialId?: bigint; onSampleMaterial?: (id: bigint) => void }) => {
    probe.material = p.currentMaterialId
    probe.sample = p.onSampleMaterial
    return null
  },
}))

import App from './App'

beforeAll(async () => {
  const here = dirname(fileURLToPath(import.meta.url))
  await init({ module_or_path: await readFile(resolve(here, './wasm/pkg/wasm_api_bg.wasm')) })
  vi.stubGlobal(
    'ResizeObserver',
    class {
      observe() {}
      unobserve() {}
      disconnect() {}
    },
  )
  Element.prototype.scrollIntoView = () => {}
})

beforeEach(() => {
  localStorage.clear()
  setShowWelcome(false)
})

describe('the current paint material after New', () => {
  // Finding D-09:
  it('is the default again, not a key from the previous document', async () => {
    render(<App />)
    await waitFor(() => expect(probe.sample).toBeDefined(), { timeout: 15_000 })
    const initial = probe.material
    // The person samples a material of the first document.
    act(() => probe.sample!(4294967297n))
    expect(probe.material).toBe(4294967297n)
    const menubar = within(screen.getByTestId('menu-bar'))
    fireEvent.click(screen.getByRole('button', { name: /^file$/i }))
    fireEvent.mouseDown(menubar.getByText('New'))
    await act(() => new Promise<void>((r) => setTimeout(r, 300)))
    expect(probe.material).toBe(initial)
  })
})
