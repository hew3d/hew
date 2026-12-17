// @vitest-environment jsdom
//
// This suite needs a real `window`/`document` (hidden <input> creation,
// `window.matchMedia`) — `vitest.config.ts` only routes `.test.tsx` files to
// jsdom by default, so this `.test.ts` file opts in explicitly (the existing
// precedent is api/liveBridge.test.ts and text/fontSources.test.ts).

/**
 * webFileHost.test.ts — covers the fallback `<input type=file>`'s `accept`
 * attribute (docs/design/shop-mode.md §1: iOS Files greys out any file whose
 * extension has no registered UTI, `.hew` among them, so the fallback must
 * drop `accept` entirely on coarse-pointer devices or users can see but
 * never select their own files).
 *
 * jsdom has no File System Access API (no `window.showSaveFilePicker`), so
 * `hasFSAA()` is false here and every open path below exercises the hidden
 * `<input>` fallback without further mocking. jsdom also has no
 * `window.matchMedia` at all by default (verified: calling it throws
 * "not a function"), which is exactly the "matchMedia absent" environment
 * `isCoarsePointer()` treats as fine-pointer — so the "no mock" tests below
 * double as that guard's regression test.
 *
 * These tests never resolve `open()`/`openForImport()`/`openAny()` — no
 * file is ever picked — they only inspect the `<input>` synchronously
 * appended to `document.body` by the Promise executor before it awaits the
 * 'change' event.
 */

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { WebFileHost, anchorDownload } from './webFileHost'
import { FileReadError, UnsupportedFileError, type FileRef } from './fileHost'

// Stub the Blob URL APIs so anchorDownload's tests below run without a real
// browser. Always stub, even where jsdom has them: jsdom 30.1.3 implements
// createObjectURL but rejects the Node Blob these tests build.
URL.createObjectURL = () => 'blob:mock'
URL.revokeObjectURL = () => { /* no-op */ }

/** Mock `window.matchMedia` to report `(pointer: coarse)` as matching (or not). */
function mockPointer(coarse: boolean): void {
  window.matchMedia = ((query: string) => ({
    matches: coarse && query === '(pointer: coarse)',
  })) as typeof window.matchMedia
}

afterEach(() => {
  // Each test appends a hidden <input> to document.body and never resolves
  // its promise (no file is picked) — clear it so inputs don't accumulate
  // across tests in this file.
  document.body.innerHTML = ''
  // @ts-expect-error — restore jsdom's default (unimplemented) matchMedia.
  delete window.matchMedia
})

describe('WebFileHost fallback <input> accept attribute', () => {
  it('open(): omits accept on a coarse pointer', () => {
    mockPointer(true)
    void new WebFileHost().open()
    const input = document.querySelector('input[type=file]') as HTMLInputElement
    expect(input.accept).toBe('')
  })

  it('open(): keeps the .hew filter on a fine pointer', () => {
    mockPointer(false)
    void new WebFileHost().open()
    const input = document.querySelector('input[type=file]') as HTMLInputElement
    expect(input.accept).toBe('.hew')
  })

  it('open(): keeps the .hew filter when matchMedia is absent (jsdom default)', () => {
    void new WebFileHost().open()
    const input = document.querySelector('input[type=file]') as HTMLInputElement
    expect(input.accept).toBe('.hew')
  })

  it('openForImport(): omits accept on a coarse pointer', () => {
    mockPointer(true)
    void new WebFileHost().openForImport()
    const input = document.querySelector('input[type=file]') as HTMLInputElement
    expect(input.accept).toBe('')
  })

  it('openForImport(): keeps the import-format filter on a fine pointer', () => {
    mockPointer(false)
    void new WebFileHost().openForImport()
    const input = document.querySelector('input[type=file]') as HTMLInputElement
    expect(input.accept).toBe('.dae,.skp,.glb,.gltf,.stl')
  })

  it('openAny(): omits accept on a coarse pointer', () => {
    mockPointer(true)
    void new WebFileHost().openAny()
    const input = document.querySelector('input[type=file]') as HTMLInputElement
    expect(input.accept).toBe('')
  })

  it('openAny(): keeps the combined .hew + import filter on a fine pointer', () => {
    mockPointer(false)
    void new WebFileHost().openAny()
    const input = document.querySelector('input[type=file]') as HTMLInputElement
    expect(input.accept).toBe('.hew,.dae,.skp,.glb,.gltf,.stl')
  })
})

describe('WebFileHost.openImage fallback', () => {
  /** Picks `file` in the hidden <input> openImage() appended. */
  function pick(file: unknown): void {
    const input = document.querySelector('input[type=file]') as HTMLInputElement
    Object.defineProperty(input, 'files', { value: [file] })
    input.dispatchEvent(new Event('change'))
  }

  it('a picked picture whose bytes cannot be read rejects with FileReadError, not a cancel', async () => {
    const opened = new WebFileHost().openImage()
    pick({ name: 'wall.png', arrayBuffer: () => Promise.reject(new DOMException('gone', 'NotReadableError')) })
    const err = await opened.then(() => null, (e: unknown) => e)
    expect(err).toBeInstanceOf(FileReadError)
    expect((err as FileReadError).fileName).toBe('wall.png')
  })

  it('a readable pick resolves with its name and bytes', async () => {
    const opened = new WebFileHost().openImage()
    pick({ name: 'wall.png', arrayBuffer: () => Promise.resolve(new Uint8Array([1, 2, 3]).buffer) })
    expect(await opened).toEqual({ name: 'wall.png', bytes: new Uint8Array([1, 2, 3]) })
  })
})

// anchorDownload — exported for Shop Mode's "Save a copy (.hew)" overflow-
// menu entry (docs/design/shop-mode.md §4), which wants a plain download
// unconditionally, never the FSAA save-picker `saveAs` would reach for.
describe('anchorDownload', () => {
  /** Captures the <a> anchorDownload creates by spying on its `.click()` —
   *  the anchor is never actually attached to the DOM (module code builds
   *  it, clicks it, and lets it be garbage-collected), so this patches
   *  `HTMLAnchorElement.prototype.click` rather than querying the document. */
  function captureAnchorClick(): { href: string; download: string }[] {
    const captured: { href: string; download: string }[] = []
    const original = HTMLAnchorElement.prototype.click
    HTMLAnchorElement.prototype.click = function (this: HTMLAnchorElement) {
      captured.push({ href: this.href, download: this.download })
    }
    return captured
  }

  afterEach(() => {
    // Restore the prototype patch between tests — captureAnchorClick reruns
    // it fresh each time it's called.
    delete (HTMLAnchorElement.prototype as { click?: unknown }).click
  })

  it('appends .hew when the name lacks it', () => {
    const captured = captureAnchorClick()
    anchorDownload(new Uint8Array([1, 2, 3]), 'Bench')
    expect(captured).toHaveLength(1)
    expect(captured[0].download).toBe('Bench.hew')
  })

  it('does not double the suffix when the name already ends in .hew', () => {
    const captured = captureAnchorClick()
    anchorDownload(new Uint8Array([1, 2, 3]), 'Bench.hew')
    expect(captured[0].download).toBe('Bench.hew')
  })

  it('builds the anchor from a blob: URL', () => {
    const captured = captureAnchorClick()
    anchorDownload(new Uint8Array([1, 2, 3]), 'Bench')
    expect(captured[0].href).toMatch(/^blob:/)
  })

  it('revokes the object URL after clicking (no leaked blob: URLs)', () => {
    captureAnchorClick()
    const revoke = vi.spyOn(URL, 'revokeObjectURL')
    anchorDownload(new Uint8Array([1, 2, 3]), 'Bench')
    expect(revoke).toHaveBeenCalledOnce()
    revoke.mockRestore()
  })
})

describe('WebFileHost exportBinary start folder (Save PDF)', () => {
  const pdf = { description: 'PDF', ext: 'pdf', mime: 'application/pdf' }
  const types = [{ description: 'PDF', accept: { 'application/pdf': ['.pdf'] } }]

  /** A stand-in that passes both the `instanceof` and the duck-typed checks. */
  class FakeFileHandle {
    readonly name: string
    constructor(name: string) {
      this.name = name
    }
    async createWritable() {
      return { write: async () => {}, close: async () => {} }
    }
    async getFile() {
      return new File([], this.name)
    }
  }

  let saved: FakeFileHandle
  let picker: ReturnType<typeof vi.fn>

  beforeEach(() => {
    saved = new FakeFileHandle('plan.hew')
    picker = vi.fn(async () => new FakeFileHandle('plan.pdf'))
    ;(window as unknown as { showSaveFilePicker: unknown }).showSaveFilePicker = picker
    vi.stubGlobal('FileSystemFileHandle', FakeFileHandle)
  })

  afterEach(() => {
    delete (window as { showSaveFilePicker?: unknown }).showSaveFilePicker
    vi.unstubAllGlobals()
  })

  /** Runs one Save PDF pick and returns the options the picker was opened with. */
  async function pickOptions(...start: [{ near: FileRef | null }?]): Promise<Record<string, unknown>> {
    await new WebFileHost().exportBinary(new Uint8Array([9]), 'plan.pdf', pdf, ...start)
    return picker.mock.calls[0]?.[0] as Record<string, unknown>
  }

  const near = (handle: unknown): FileRef => ({ name: 'plan.hew', format: 'hew', handle })

  it('opens the picker with exactly today\'s options when no start is passed', async () => {
    const opts = await pickOptions()
    expect(Object.keys(opts).sort()).toStrictEqual(['excludeAcceptAllOption', 'suggestedName', 'types'])
    expect(opts).toMatchObject({ suggestedName: 'plan.pdf', types, excludeAcceptAllOption: false })
  })

  it('adds only the id when the document was never saved (near null)', async () => {
    const opts = await pickOptions({ near: null })
    expect(opts.id).toBe('hew-pdf')
    expect(Object.keys(opts)).not.toContain('startIn')
  })

  it('starts in the saved file\'s folder when near is a FileSystemFileHandle', async () => {
    const opts = await pickOptions({ near: near(saved) })
    expect(opts.id).toBe('hew-pdf')
    expect(opts.startIn).toBe(saved)
  })

  it.each([
    ['a POSIX path', '/Users/k/Docs/plan.hew'],
    ['a Windows path', 'C:\\Users\\k\\Docs\\plan.hew'],
    ['a file at the root', '/plan.hew'],
    ['an empty handle', ''],
    ['a plain object that is not a file handle', { name: 'plan.hew' }],
  ])('never passes startIn for %s', async (_label, handle) => {
    const opts = await pickOptions({ near: near(handle) })
    expect(opts.id).toBe('hew-pdf')
    expect(Object.keys(opts)).not.toContain('startIn')
  })

  it('still resolves with the name the picker gave', async () => {
    await expect(new WebFileHost().exportBinary(new Uint8Array([9]), 'plan.pdf', pdf, { near: null })).resolves.toBe(
      'plan.pdf',
    )
  })
})

describe('WebFileHost saveAs with the File System Access API', () => {
  afterEach(() => {
    delete (window as { showSaveFilePicker?: unknown }).showSaveFilePicker
  })

  function pickerReturning(name: string, move?: (n: string) => Promise<void>) {
    const written: Uint8Array[] = []
    const handle = {
      name,
      move,
      createWritable: async () => ({
        write: async (b: Uint8Array) => { written.push(b) },
        close: async () => {},
      }),
    }
    ;(window as unknown as { showSaveFilePicker: unknown }).showSaveFilePicker = async () => handle
    return { handle, written }
  }

  it('refuses a name the picker left without the format extension, writing nothing', async () => {
    const { written } = pickerReturning('Model.hew')
    await expect(new WebFileHost().saveAs(new Uint8Array([1]), 'Model', 'skp2017')).rejects.toThrow()
    expect(written).toEqual([])
  })

  it('asks the picker handle to rename it when it can', async () => {
    const renamed: string[] = []
    const { written } = pickerReturning('Model.hew', async (n) => { renamed.push(n) })
    await new WebFileHost().saveAs(new Uint8Array([1]), 'Model', 'skp2017')
    expect(renamed).toEqual(['Model.skp'])
    expect(written.length).toBe(1)
  })

  it('leaves a correctly named file alone', async () => {
    const { written } = pickerReturning('Model.skp')
    const ref = await new WebFileHost().saveAs(new Uint8Array([1]), 'Model', 'skp2026')
    expect(ref?.name).toBe('Model.skp')
    expect(written.length).toBe(1)
  })
})

describe('WebFileHost save/saveAs without the File System Access API (format-aware fallback)', () => {
  const captured: Array<{ download: string }> = []

  afterEach(() => {
    delete (HTMLAnchorElement.prototype as { click?: unknown }).click
    captured.length = 0
  })

  function captureClicks(): void {
    ;(HTMLAnchorElement.prototype as { click?: unknown }).click = function (this: HTMLAnchorElement) {
      captured.push({ download: this.download })
    }
  }

  it('saveAs downloads a SketchUp file as .skp, never .hew', async () => {
    captureClicks()
    const ref = await new WebFileHost().saveAs(new Uint8Array([1]), 'Model', 'skp2026')
    expect(captured.map((c) => c.download)).toEqual(['Model.skp'])
    expect(ref).toEqual({ name: 'Model.skp', format: 'skp2026', handle: null })
  })

  it.each(['skp', 'skp2023', 'skp2027', 'skp8'] as const)('saveAs downloads %s as .skp and keeps the format on the ref', async (format) => {
    captureClicks()
    const ref = await new WebFileHost().saveAs(new Uint8Array([1]), 'Model', format)
    expect(captured.map((c) => c.download)).toEqual(['Model.skp'])
    expect(ref).toEqual({ name: 'Model.skp', format, handle: null })
  })

  it('saveAs swaps a known extension rather than stacking it', async () => {
    captureClicks()
    const ref = await new WebFileHost().saveAs(new Uint8Array([1]), 'Model.skp', 'hew')
    expect(captured.map((c) => c.download)).toEqual(['Model.hew'])
    expect(ref?.format).toBe('hew')
  })

  it('save of a .skp ref without a handle downloads .skp and keeps the ref', async () => {
    captureClicks()
    const ref = { name: 'Model.skp', format: 'skp2017' as const, handle: null }
    const out = await new WebFileHost().save(new Uint8Array([1]), ref)
    expect(captured.map((c) => c.download)).toEqual(['Model.skp'])
    expect(out).toBe(ref)
  })
})

/** Drive `openForImport()` or `openAny()` through the fallback <input>, picking `name`. */
async function pickThrough(method: 'openForImport' | 'openAny', name: string): Promise<unknown> {
  const opened = new WebFileHost()[method]()
  const input = document.querySelector('input[type=file]') as HTMLInputElement
  const bytes = new Uint8Array([1, 2, 3])
  Object.defineProperty(input, 'files', {
    value: [{ name, arrayBuffer: () => Promise.resolve(bytes.buffer) }],
  })
  input.dispatchEvent(new Event('change'))
  return opened
}

describe('WebFileHost unrecognized extensions', () => {
  for (const method of ['openForImport', 'openAny'] as const) {
    for (const name of ['notes.txt', 'tool.hewplugin', 'README', 'archive.dae.zip']) {
      it(`${method}(): refuses ${name} as an unsupported kind`, async () => {
        const err = await pickThrough(method, name).catch((e: unknown) => e)
        expect(err).toBeInstanceOf(UnsupportedFileError)
        expect((err as UnsupportedFileError).fileName).toBe(name)
      })
    }

    it(`${method}(): offers the texture directory picker for a .dae and never for an unrecognized file`, async () => {
      // With the File System Access API present the COLLADA branch asks for
      // a texture folder; the control pick below proves that branch is live.
      const w = window as unknown as Record<string, unknown>
      const picker = vi.fn(() => Promise.reject(new DOMException('cancelled', 'AbortError')))
      const pickFile = (name: string) => () =>
        Promise.resolve([{ name, getFile: () => Promise.resolve({ name, arrayBuffer: () => Promise.resolve(new Uint8Array([1]).buffer) }) }])
      w.showSaveFilePicker = vi.fn()
      w.showDirectoryPicker = picker
      try {
        w.showOpenFilePicker = pickFile('notes.txt')
        await expect(new WebFileHost()[method]()).rejects.toBeInstanceOf(UnsupportedFileError)
        expect(picker).not.toHaveBeenCalled()
        w.showOpenFilePicker = pickFile('model.dae')
        expect(await new WebFileHost()[method]()).toMatchObject({ kind: 'dae' })
        expect(picker).toHaveBeenCalledTimes(1)
      } finally {
        delete w.showSaveFilePicker
        delete w.showDirectoryPicker
        delete w.showOpenFilePicker
      }
    })

    it(`${method}(): an upper-case .DAE is still COLLADA`, async () => {
      expect(await pickThrough(method, 'MODEL.DAE')).toMatchObject({ kind: 'dae', name: 'MODEL.DAE' })
    })
  }
})
