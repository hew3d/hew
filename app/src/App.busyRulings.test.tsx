/**
 * Fable's rulings on lost actions, batch 1, Q2 (web file drops).
 *
 * A file dragged into the window while a plugin command holds the document
 * keeps the not-allowed cue (`dropEffect = 'none'`) AND pulses the busy
 * notice once, when the drag enters. Dragover repeats do not pulse again.
 * The guard and pulse in the `drop` handler stay as the floor (covered by
 * `App.busyFloor.test.tsx`). The desktop shell pulses at the drop and is
 * unchanged (`App.busyFloorTauri.test.tsx`).
 *
 * Known non-defect: on the web the pulse comes when the drag enters, not at
 * the release.
 */
import { readFile } from 'node:fs/promises'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { act, fireEvent, render, waitFor } from '@testing-library/react'
import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'
import init, { Scene, version } from './wasm/pkg/wasm_api.js'
import { getBusyPulse } from './api/busyState'
import { setShowWelcome } from './settings/welcomeScreen'
import { hold, release } from './test/busyKit'

vi.mock('./wasm/loader', () => ({
  loadKernel: async () => ({ version, demo_mesh: vi.fn(), newScene: () => new Scene() }),
}))

vi.mock('three', async (importOriginal) => {
  const actual = await importOriginal<typeof import('three')>()
  class StubRenderer {
    constructor() {
      const own: Record<string | symbol, unknown> = {
        domElement: document.createElement('canvas'),
        shadowMap: {},
        info: { render: {}, memory: {} },
        capabilities: { getMaxAnisotropy: () => 1, maxTextureSize: 4096 },
        getSize: (v: { set(x: number, y: number): unknown }) => v.set(800, 600),
        getDrawingBufferSize: (v: { set(x: number, y: number): unknown }) => v.set(800, 600),
        getPixelRatio: () => 1,
        getContext: () => null,
        getClearColor: (c: unknown) => c,
        getClearAlpha: () => 1,
        getRenderTarget: () => null,
      }
      return new Proxy(own, {
        get: (t, key) => {
          if (!(key in t) && key !== 'then') t[key] = () => {}
          return t[key]
        },
      })
    }
  }
  return { ...actual, WebGLRenderer: StubRenderer }
})

vi.mock('./viewport/Viewport', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./viewport/Viewport')>()
  const { createElement } = await import('react')
  return {
    ...actual,
    default: (p: any) =>
      createElement(
        'div',
        { 'data-testid': 'vp-host', style: { display: 'contents' } },
        createElement(actual.default, p),
      ),
  }
})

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

afterEach(() => {
  release()
})

afterAll(() => {
  vi.unstubAllGlobals()
})

const settle = (ms = 50) => act(() => new Promise<void>((r) => setTimeout(r, ms)))
const dropSurface = () => document.querySelector('[data-testid="vp-host"]')!.parentElement!

async function app(): Promise<void> {
  render(<App />)
  await waitFor(() => expect(window.__hew_test?.isReady()).toBe(true), { timeout: 15_000 })
  await settle()
}

function dragOf(name: string, types: string[] = ['Files']) {
  const file = new File([new Uint8Array([1, 2, 3]) as BlobPart], name)
  return {
    files: [file],
    items: [{ kind: 'file', type: '', getAsFile: () => file }],
    types,
    dropEffect: 'copy',
  }
}

const pulsesFrom = (run: () => void): number => {
  const before = getBusyPulse()
  run()
  return getBusyPulse() - before
}

describe('Q2: a file dragged into the window while busy (web)', () => {
  it('pulses once when the drag enters, and the cue is already up', async () => {
    await app()
    hold()
    const dataTransfer = dragOf('model.hew')
    const pulses = pulsesFrom(() => fireEvent.dragEnter(dropSurface(), { dataTransfer }))
    expect(pulses).toBe(1)
    expect(dataTransfer.dropEffect).toBe('none')
    expect(dropSurface().getAttribute('data-drop-cue')).toBe('not-allowed')
  })

  it('does not pulse again on every dragover', async () => {
    await app()
    hold()
    const dataTransfer = dragOf('model.hew')
    const pulses = pulsesFrom(() => {
      fireEvent.dragEnter(dropSurface(), { dataTransfer })
      for (let i = 0; i < 5; i++) fireEvent.dragOver(dropSurface(), { dataTransfer })
    })
    expect(pulses).toBe(1)
    // The cursor effect is kept on every dragover.
    expect(dataTransfer.dropEffect).toBe('none')
  })

  it('a dragover with no earlier enter (the first event the surface sees) still pulses once', async () => {
    await app()
    hold()
    const dataTransfer = dragOf('photo.png')
    const pulses = pulsesFrom(() => {
      fireEvent.dragOver(dropSurface(), { dataTransfer })
      fireEvent.dragOver(dropSurface(), { dataTransfer })
    })
    expect(pulses).toBe(1)
  })

  it('a second drag, after the first left, pulses once more', async () => {
    await app()
    hold()
    const dataTransfer = dragOf('part.stl')
    fireEvent.dragEnter(dropSurface(), { dataTransfer })
    fireEvent.dragLeave(dropSurface(), { dataTransfer })
    const pulses = pulsesFrom(() => {
      fireEvent.dragEnter(dropSurface(), { dataTransfer })
      fireEvent.dragOver(dropSurface(), { dataTransfer })
    })
    expect(pulses).toBe(1)
  })

  it('a drag that is not a file (selected text, a link) does not pulse', async () => {
    await app()
    hold()
    const dataTransfer = dragOf('x', ['text/plain'])
    expect(pulsesFrom(() => fireEvent.dragEnter(dropSurface(), { dataTransfer }))).toBe(0)
  })

  it('a free window does not pulse when a file enters, and the effect stays copy', async () => {
    await app()
    const dataTransfer = dragOf('model.hew')
    expect(pulsesFrom(() => fireEvent.dragEnter(dropSurface(), { dataTransfer }))).toBe(0)
    expect(dataTransfer.dropEffect).toBe('copy')
  })

  it('busy beginning mid-drag: the next dragover pulses once', async () => {
    await app()
    const dataTransfer = dragOf('model.hew')
    fireEvent.dragEnter(dropSurface(), { dataTransfer })
    hold()
    expect(pulsesFrom(() => fireEvent.dragOver(dropSurface(), { dataTransfer }))).toBe(1)
    release()
  })

  it('the drop handler keeps its own guard and pulse as the floor', async () => {
    await app()
    hold()
    const dataTransfer = dragOf('model.hew')
    // A synthetic drop with no earlier enter (the E2E row 12 shape).
    expect(pulsesFrom(() => fireEvent.drop(dropSurface(), { dataTransfer }))).toBeGreaterThanOrEqual(1)
  })
})
