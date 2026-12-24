/** The annotation editor committed while something else holds the document. */
import { readFile } from 'node:fs/promises'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { act, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeAll, describe, expect, it, vi } from 'vitest'
import init, { Scene, version } from './wasm/pkg/wasm_api.js'
import { getBusy } from './api/busyState'
import { setShowWelcome } from './settings/welcomeScreen'

/* eslint-disable @typescript-eslint/no-explicit-any */
const probe = vi.hoisted(() => ({ viewport: null as any }))

vi.mock('./wasm/loader', () => ({
  loadKernel: async () => ({
    version,
    demo_mesh: vi.fn(),
    newScene: () => {
      const scene = new Scene()
      return scene
    },
  }),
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
    default: (p: any) => {
      probe.viewport = p
      return createElement(actual.default, p)
    },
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

const open = (initialText: string) =>
  act(() => probe.viewport.onOpenAnnotationEditor({ id: null, screenX: 0, screenY: 0, initialText, placeholder: '' }))

describe('the annotation editor while the document is held', () => {
  it('keeps the typed text and commits it once the hold ends', async () => {
    localStorage.clear()
    setShowWelcome(false)
    render(<App />)
    await waitFor(() => expect(window.__hew_test?.isReady()).toBe(true), { timeout: 15_000 })
    await waitFor(() => expect(probe.viewport?.apiRef.current).not.toBeNull())
    const commit = vi.fn()
    probe.viewport.apiRef.current.commitAnnotationEditorText = commit

    open('')
    const input = () => screen.getByTestId('annotation-editor') as HTMLInputElement
    fireEvent.change(input(), { target: { value: 'typed' } })
    act(() => void window.__hew_test!.beginCompound('Hold'))
    fireEvent.keyDown(input(), { key: 'Enter' })
    expect(commit).not.toHaveBeenCalled()
    expect(input().value).toBe('typed')

    act(() => getBusy()!.cancel())
    await waitFor(() => expect(getBusy()).toBeNull())
    fireEvent.keyDown(input(), { key: 'Enter' })
    expect(commit).toHaveBeenCalledWith('typed')
    expect(screen.queryByTestId('annotation-editor')).toBeNull()
  })

  it('shows the new label\'s text when another editor is opened over it', async () => {
    render(<App />)
    await waitFor(() => expect(window.__hew_test?.isReady()).toBe(true), { timeout: 15_000 })
    await waitFor(() => expect(probe.viewport?.apiRef.current).not.toBeNull())
    open('first')
    open('second')
    expect((screen.getByTestId('annotation-editor') as HTMLInputElement).value).toBe('second')
  })
})
