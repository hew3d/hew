// @vitest-environment jsdom
/**
 * The web half of a plugin's files and clipboard: the browser's pickers,
 * the download fallback, and `navigator.clipboard`.
 */

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { requiresPreview } from '../test/requiresPreview'
import { webPluginClipboard, webPluginFiles } from './filesWeb'

const SAVE = {
  plugin: 'com.example.cutlist',
  title: 'Cut list: save a file',
  suggestedName: 'parts.csv',
  formats: [
    { id: 'csv', label: 'CSV', extension: 'csv' },
    { id: 'tsv-csv', label: 'Tabbed', extension: 'csv' },
    { id: 'json', label: 'JSON', extension: 'json' },
  ],
}
const OPEN = {
  plugin: 'com.example.cutlist',
  title: 'Cut list: open a file',
  formats: [{ id: 'csv', label: 'CSV', extensions: ['csv', 'txt'] }],
  multiple: true,
}

const signal = (): AbortSignal => new AbortController().signal
const bytes = (text: string): ArrayBuffer => new TextEncoder().encode(text).buffer as ArrayBuffer
const text = (value: unknown): string => new TextDecoder().decode(value as ArrayBuffer)

type Global = Record<string, unknown>

function writable(fail = false) {
  const w = {
    written: [] as string[],
    write: vi.fn(async (data: BufferSource) => {
      if (fail) throw new DOMException('the disk is full', 'QuotaExceededError')
      w.written.push(new TextDecoder().decode(data))
    }),
    close: vi.fn(async () => {}),
    abort: vi.fn(async () => {}),
  }
  return w
}

const savePicker = (name: string, w = writable()) => {
  const handle = { name, createWritable: vi.fn(async () => w) }
  const picker = vi.fn(async (_options?: { suggestedName?: string }) => handle)
  ;(window as unknown as Global).showSaveFilePicker = picker
  return { picker, handle, w }
}

describe('a plugin saving a file on the web', () => {
  beforeEach((ctx) => requiresPreview(ctx, 'plugins'))
  afterEach(() => {
    delete (window as unknown as Global).showSaveFilePicker
    vi.restoreAllMocks()
  })

  it('shows the browser picker at the suggested name and writes through the handle it gives', async () => {
    const { picker, w, handle } = savePicker('mine.json')
    const files = webPluginFiles()
    const chosen = await files.saveTarget(SAVE, signal())
    expect(picker).toHaveBeenCalledTimes(1)
    expect(picker.mock.calls[0][0]?.suggestedName).toBe('parts.csv')
    expect(chosen).toMatchObject({ cancelled: false, name: 'mine.json', formatId: 'json' })
    // Nothing is opened for writing until there is something to write.
    expect(handle.createWritable).not.toHaveBeenCalled()
    await files.write((chosen as { target: unknown }).target, bytes('{}'))
    expect(w.written).toEqual(['{}'])
    expect(w.close).toHaveBeenCalled()
    expect(w.abort).not.toHaveBeenCalled()
  })

  it('takes the first format of those that share an extension', async () => {
    savePicker('mine.csv')
    expect(await webPluginFiles().saveTarget(SAVE, signal())).toMatchObject({ formatId: 'csv' })
    savePicker('mine.CSV')
    expect(await webPluginFiles().saveTarget({ ...SAVE, formats: [SAVE.formats[1], SAVE.formats[0]] }, signal())).toMatchObject({ formatId: 'tsv-csv' })
  })

  it('answers cancelled when the person closes the picker', async () => {
    ;(window as unknown as Global).showSaveFilePicker = async () => {
      throw new DOMException('closed', 'AbortError')
    }
    expect(await webPluginFiles().saveTarget(SAVE, signal())).toEqual({ cancelled: true })
  })

  it("says the click is too old when the browser refuses the picker for that, not that the save failed", async () => {
    ;(window as unknown as Global).showSaveFilePicker = async () => {
      throw new DOMException('Must be handling a user gesture to show a file picker.', 'SecurityError')
    }
    await expect(webPluginFiles().saveTarget(SAVE, signal())).rejects.toMatchObject({ refusal: 'no_user_activation' })
  })

  it('shows a dialog wherever there is a picker', () => {
    savePicker('mine.csv')
    expect(webPluginFiles().savesWithoutDialog?.()).toBe(false)
  })

  it('aborts the writable when a write fails, so the file is left as it was, and rejects', async () => {
    const { w } = savePicker('mine.csv', writable(true))
    const files = webPluginFiles()
    const chosen = (await files.saveTarget(SAVE, signal())) as { target: unknown }
    await expect(files.write(chosen.target, bytes('a'))).rejects.toThrow()
    expect(w.abort).toHaveBeenCalled()
    expect(w.close).not.toHaveBeenCalled()
  })

  describe('where there is no picker', () => {
    function downloads() {
      const clicked: string[] = []
      vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(function (this: HTMLAnchorElement) {
        clicked.push(this.download)
      })
      URL.createObjectURL = vi.fn(() => 'blob:x')
      URL.revokeObjectURL = vi.fn()
      return clicked
    }

    it('shows no dialog (R44)', () => {
      expect(webPluginFiles().savesWithoutDialog?.()).toBe(true)
    })

    it('takes the suggested name and the first format, and downloads on write', async () => {
      const clicked = downloads()
      const files = webPluginFiles()
      const chosen = await files.saveTarget(SAVE, signal())
      expect(chosen).toMatchObject({ cancelled: false, name: 'parts.csv', formatId: 'csv' })
      expect(clicked).toEqual([])
      await files.write((chosen as { target: unknown }).target, bytes('a,b'))
      expect(clicked).toEqual(['parts.csv'])
    })

    it("ends the name in the format's extension, never in the one suggested", async () => {
      downloads()
      for (const [suggestedName, name] of [
        ['parts', 'parts.csv'],
        ['run.exe', 'run.exe.csv'],
        ['parts.CSV', 'parts.CSV'],
      ]) {
        expect(await webPluginFiles().saveTarget({ ...SAVE, suggestedName }, signal()), suggestedName).toMatchObject({ name })
      }
    })
  })
})

describe('a plugin opening files on the web', () => {
  beforeEach((ctx) => requiresPreview(ctx, 'plugins'))
  afterEach(() => {
    delete (window as unknown as Global).showOpenFilePicker
  })

  const file = (name: string, content: string) => ({
    name,
    getFile: async () => ({ name, size: content.length, arrayBuffer: async () => bytes(content) }),
  })

  it('answers each picked file with its name and bytes', async () => {
    const picker = vi.fn(async (_options?: { multiple?: boolean }) => [file('a.csv', 'one'), file('b.txt', 'two')])
    ;(window as unknown as Global).showOpenFilePicker = picker
    const got = (await webPluginFiles().open(OPEN, signal())) as { cancelled: false; files: { name: string; bytes: ArrayBuffer }[] }
    expect(picker.mock.calls[0][0]?.multiple).toBe(true)
    expect(got.cancelled).toBe(false)
    expect(got.files.map((f) => [f.name, text(f.bytes)])).toEqual([
      ['a.csv', 'one'],
      ['b.txt', 'two'],
    ])
  })

  it('answers cancelled when the person closes the picker', async () => {
    ;(window as unknown as Global).showOpenFilePicker = async () => {
      throw new DOMException('closed', 'AbortError')
    }
    expect(await webPluginFiles().open(OPEN, signal())).toEqual({ cancelled: true })
  })

  it('says the click is too old when the browser refuses the picker for that, not that a file could not be read (F5)', async () => {
    for (const name of ['SecurityError', 'NotAllowedError']) {
      ;(window as unknown as Global).showOpenFilePicker = async () => {
        throw new DOMException('Must be handling a user gesture to show a file picker.', name)
      }
      await expect(webPluginFiles().open(OPEN, signal()), name).rejects.toMatchObject({ refusal: 'no_user_activation' })
    }
  })

  it('without a picker, says the same when the browser no longer counts the click', async () => {
    const nav = navigator as unknown as Global
    const before = Object.getOwnPropertyDescriptor(nav, 'userActivation')
    Object.defineProperty(nav, 'userActivation', { value: { isActive: false }, configurable: true })
    try {
      await expect(webPluginFiles().open(OPEN, signal())).rejects.toMatchObject({ refusal: 'no_user_activation' })
    } finally {
      if (before === undefined) delete nav.userActivation
      else Object.defineProperty(nav, 'userActivation', before)
    }
  })

  it('does not read a file too large to hand over', async () => {
    const read = vi.fn()
    ;(window as unknown as Global).showOpenFilePicker = async () => [
      { name: 'big.csv', getFile: async () => ({ name: 'big.csv', size: (64 << 20) + 1, arrayBuffer: read }) },
    ]
    await expect(webPluginFiles().open(OPEN, signal())).rejects.toMatchObject({ refusal: 'files_too_large' })
    expect(read).not.toHaveBeenCalled()
  })
})

describe("a plugin's clipboard on the web", () => {
  beforeEach((ctx) => requiresPreview(ctx, 'plugins'))
  afterEach(() => vi.unstubAllGlobals())

  it("reads and writes the browser's clipboard as text", async () => {
    const writeText = vi.fn(async () => {})
    vi.stubGlobal('navigator', { clipboard: { writeText, readText: async () => 'held' } })
    const clipboard = webPluginClipboard()
    expect(await clipboard.readText('com.example.cutlist')).toBe('held')
    await clipboard.writeText('com.example.cutlist', 'a\tb')
    expect(writeText).toHaveBeenCalledWith('a\tb')
  })

  it('rejects when the browser refuses, and when there is no clipboard', async () => {
    const denied = async () => {
      throw new DOMException('no', 'NotAllowedError')
    }
    vi.stubGlobal('navigator', { clipboard: { writeText: denied, readText: denied } })
    await expect(webPluginClipboard().readText('a.b')).rejects.toThrow()
    await expect(webPluginClipboard().writeText('a.b', 'x')).rejects.toThrow()
    vi.stubGlobal('navigator', {})
    await expect(webPluginClipboard().readText('a.b')).rejects.toThrow()
    await expect(webPluginClipboard().writeText('a.b', 'x')).rejects.toThrow()
  })
})

// M5 D50: `PluginFiles.viewPdf(request, signal)`. The request is
// { plugin, title, name, bytes }, with `name` already cleaned and ending
// in .pdf by the host; the answer is { cancelled: boolean }. On the web it
// shows the save panel with one fixed "PDF" format and the name filled in,
// writes the file, and opens no tab (a plugin's PDF on Hew's own origin is
// a risk nobody has measured).
describe('a plugin handing a PDF to the person on the web', () => {
  beforeEach((ctx) => requiresPreview(ctx, 'plugins'))
  afterEach(() => {
    delete (window as unknown as Global).showSaveFilePicker
    vi.restoreAllMocks()
  })

  const VIEW = { plugin: 'com.example.cutlist', title: 'Cut list: save a PDF', name: 'plan.pdf', bytes: bytes('%PDF-1.7\nbody') }
  type Viewer = { viewPdf(request: typeof VIEW, signal: AbortSignal): Promise<{ cancelled: boolean }> }
  const viewer = (): Viewer => webPluginFiles() as unknown as Viewer

  /** What would open a tab or window: nothing may. */
  function noTab() {
    const open = vi.fn(() => null)
    vi.stubGlobal('open', open)
    return open
  }

  it('shows the save panel with the name filled in and one fixed PDF format, and writes the bytes', async () => {
    const open = noTab()
    const { picker, w, handle } = savePicker('plan.pdf')
    expect(await viewer().viewPdf(VIEW, signal())).toEqual({ cancelled: false })
    expect(picker).toHaveBeenCalledTimes(1)
    const options = picker.mock.calls[0][0] as unknown as { suggestedName: string; types: { description: string; accept: Record<string, string[]> }[]; excludeAcceptAllOption: boolean }
    expect(options.suggestedName).toBe('plan.pdf')
    expect(options.types).toHaveLength(1)
    expect(options.types[0].description).toBe('PDF')
    expect(Object.values(options.types[0].accept).flat()).toEqual(['.pdf'])
    expect(options.excludeAcceptAllOption).toBe(true)
    expect(handle.createWritable).toHaveBeenCalledTimes(1)
    expect(w.written).toEqual(['%PDF-1.7\nbody'])
    expect(w.close).toHaveBeenCalled()
    expect(w.abort).not.toHaveBeenCalled()
    expect(open).not.toHaveBeenCalled()
  })

  it('writes under the name the person chose, whatever it is, and still opens nothing', async () => {
    const open = noTab()
    const { w } = savePicker('mine.pdf')
    expect(await viewer().viewPdf(VIEW, signal())).toEqual({ cancelled: false })
    expect(w.written).toHaveLength(1)
    expect(open).not.toHaveBeenCalled()
  })

  it('answers cancelled when the person closes the panel, and writes nothing', async () => {
    const open = noTab()
    const { handle } = savePicker('x.pdf')
    ;(window as unknown as Global).showSaveFilePicker = async () => {
      throw new DOMException('closed', 'AbortError')
    }
    expect(await viewer().viewPdf(VIEW, signal())).toEqual({ cancelled: true })
    expect(handle.createWritable).not.toHaveBeenCalled()
    expect(open).not.toHaveBeenCalled()
  })

  it('says the click is too old when the browser refuses the panel for that', async () => {
    ;(window as unknown as Global).showSaveFilePicker = async () => {
      throw new DOMException('Must be handling a user gesture to show a file picker.', 'SecurityError')
    }
    await expect(viewer().viewPdf(VIEW, signal())).rejects.toMatchObject({ refusal: 'no_user_activation' })
  })

  it('aborts the writable when the write fails, and rejects', async () => {
    const { w } = savePicker('plan.pdf', writable(true))
    await expect(viewer().viewPdf(VIEW, signal())).rejects.toThrow()
    expect(w.abort).toHaveBeenCalled()
    expect(w.close).not.toHaveBeenCalled()
  })

  describe('where there is no picker', () => {
    it('downloads under the name, opens no tab, and is not a cancel', async () => {
      const open = noTab()
      const clicked: string[] = []
      vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(function (this: HTMLAnchorElement) {
        clicked.push(`${this.download}|${this.target}`)
      })
      URL.createObjectURL = vi.fn(() => 'blob:x')
      URL.revokeObjectURL = vi.fn()
      expect(await viewer().viewPdf(VIEW, signal())).toEqual({ cancelled: false })
      // A download, never `target=_blank`.
      expect(clicked).toEqual(['plan.pdf|'])
      expect(open).not.toHaveBeenCalled()
    })

    it('hands the browser a PDF type that cannot be rendered on Hew\'s own origin', async () => {
      const blobs: Blob[] = []
      vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => {})
      URL.createObjectURL = vi.fn((b: Blob) => {
        blobs.push(b)
        return 'blob:x'
      })
      URL.revokeObjectURL = vi.fn()
      await viewer().viewPdf(VIEW, signal())
      expect(blobs).toHaveLength(1)
      // A document type the browser would render in a tab on this origin is
      // the risk; a download type is not.
      expect(blobs[0].type).not.toMatch(/pdf|html|svg|xml/i)
    })
  })
})
