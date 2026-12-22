/**
 * A plugin's files and clipboard in a browser: the File System Access
 * pickers where there are some, else a download and a file input, and
 * `navigator.clipboard`.
 *
 * Choosing a save target opens nothing for writing: the file's writable is
 * created when there are bytes for it, and aborted if the write fails. That
 * does not keep an existing file's contents: Chromium empties a file as soon
 * as the person picks it in the save picker. Only the desktop leaves the
 * original in place when a write fails.
 */

import { i18n } from '@lingui/core'
import { msg } from '@lingui/core/macro'
import { MAX_OPEN_FILE_BYTES, MAX_OPEN_FILES, MAX_OPEN_PICK_BYTES, type OpenFilesRequest, type PluginClipboard, type PluginFiles, type SaveTargetRequest, type ViewPdfRequest } from './fileTypes'
import { formatForName } from './fileRules'
import { PluginError } from './pluginError'

interface Writable {
  write(data: ArrayBuffer): Promise<void>
  close(): Promise<void>
  abort(): Promise<void>
}

interface SaveHandle {
  name: string
  createWritable(): Promise<Writable>
}

interface OpenHandle {
  getFile(): Promise<PickedFile>
}

interface PickedFile {
  name: string
  size: number
  arrayBuffer(): Promise<ArrayBuffer>
}

interface PickerType {
  description: string
  accept: Record<string, string[]>
}

interface Pickers {
  showSaveFilePicker?(options: { suggestedName: string; types: PickerType[]; excludeAcceptAllOption: boolean }): Promise<SaveHandle>
  showOpenFilePicker?(options: { multiple: boolean; types: PickerType[]; excludeAcceptAllOption: boolean }): Promise<OpenHandle[]>
}

type Target = { kind: 'handle'; handle: SaveHandle } | { kind: 'download'; name: string }

/** How long a download's object URL is kept for the browser to take. */
const REVOKE_AFTER_MS = 60_000

const pickerType = (label: string, extensions: readonly string[]): PickerType => ({
  description: label,
  accept: { 'application/octet-stream': extensions.map((e) => `.${e}`) },
})

const closedByPerson = (e: unknown): boolean => (e as { name?: unknown } | null)?.name === 'AbortError'

/** What the browser says when a picker comes too long after the click: its
 *  own activation has run out, though Hew's has not. */
// oxlint-disable-next-line lingui/no-unlocalized-strings -- browser error names, not text
const STALE_CLICK = new Set(['SecurityError', 'NotAllowedError'])

const staleClick = (): PluginError =>
  // oxlint-disable-next-line lingui/no-unlocalized-strings -- refusal a plugin's code reads
  new PluginError('no_user_activation', 'The browser shows a file dialog only right after a click, and that click was too long ago. Ask again after the person acts in the plugin.')

/** The error a picker threw, as the plugin is to hear it. */
const pickerError = (e: unknown): unknown => (STALE_CLICK.has(String((e as { name?: unknown } | null)?.name)) ? staleClick() : e)

// oxlint-disable-next-line lingui/no-unlocalized-strings -- refusal a plugin's code reads
const tooLarge = (): PluginError => new PluginError('files_too_large', 'A file the person picked is too large.')

/** Reads `files`, after holding their sizes to the limits: nothing is read
 *  of a pick that is too much. */
async function readFiles(files: readonly PickedFile[]): Promise<{ name: string; bytes: ArrayBuffer }[]> {
  // oxlint-disable-next-line lingui/no-unlocalized-strings -- refusal a plugin's code reads
  if (files.length > MAX_OPEN_FILES) throw new PluginError('files_too_many', 'Too many files were picked.')
  let total = 0
  for (const file of files) {
    total += file.size
    if (file.size > MAX_OPEN_FILE_BYTES || total > MAX_OPEN_PICK_BYTES) throw tooLarge()
  }
  const out: { name: string; bytes: ArrayBuffer }[] = []
  for (const file of files) out.push({ name: file.name, bytes: await file.arrayBuffer() })
  return out
}

/** The files of a plain file input, for a browser with no open picker. */
function inputFiles(request: OpenFilesRequest, signal: AbortSignal): Promise<File[] | null> {
  // A click the browser would ignore never answers.
  if ((navigator as { userActivation?: { isActive: boolean } }).userActivation?.isActive === false) {
    return Promise.reject(staleClick())
  }
  return new Promise((resolve) => {
    const input = document.createElement('input')
    input.type = 'file'
    input.multiple = request.multiple
    input.accept = request.formats.flatMap((f) => f.extensions.map((e) => `.${e}`)).join(',')
    const done = (files: File[] | null): void => {
      signal.removeEventListener('abort', cancel)
      resolve(files)
    }
    const cancel = (): void => done(null)
    signal.addEventListener('abort', cancel)
    input.addEventListener('change', () => done(input.files === null || input.files.length === 0 ? null : Array.from(input.files)))
    input.addEventListener('cancel', cancel)
    input.click()
  })
}

function download(name: string, bytes: ArrayBuffer): void {
  const url = URL.createObjectURL(new Blob([bytes], { type: 'application/octet-stream' }))
  const anchor = document.createElement('a')
  anchor.href = url
  anchor.download = name
  anchor.click()
  setTimeout(() => URL.revokeObjectURL(url), REVOKE_AFTER_MS)
}

/** The name a download takes: the suggested one, ending in the format's
 *  extension. */
function downloadName(request: SaveTargetRequest): string {
  const { suggestedName } = request
  const extension = request.formats[0].extension
  return suggestedName.toLowerCase().endsWith(`.${extension.toLowerCase()}`) ? suggestedName : `${suggestedName}.${extension}`
}

/** Writes a plugin's PDF where the person chooses in a save panel, in one
 *  fixed "PDF" format, or as a download where the browser has no such panel.
 *  Never a tab: a plugin-made PDF opened on Hew's own origin is a risk
 *  nobody has measured. */
async function savePdf(pickers: Pickers, request: ViewPdfRequest): Promise<{ cancelled: boolean }> {
  if (pickers.showSaveFilePicker === undefined) {
    download(request.name, request.bytes)
    return { cancelled: false }
  }
  let handle: SaveHandle
  try {
    handle = await pickers.showSaveFilePicker({
      suggestedName: request.name,
      types: [pickerType(i18n._(msg`PDF`), ['pdf'])],
      excludeAcceptAllOption: true,
    })
  } catch (e) {
    if (closedByPerson(e)) return { cancelled: true }
    throw pickerError(e)
  }
  const writable = await handle.createWritable()
  try {
    await writable.write(request.bytes)
    await writable.close()
  } catch (e) {
    await writable.abort().catch(() => undefined)
    throw e
  }
  return { cancelled: false }
}

export function webPluginFiles(): PluginFiles {
  const pickers = (): Pickers => window as unknown as Pickers
  return {
    savesWithoutDialog: () => pickers().showSaveFilePicker === undefined,
    async saveTarget(request) {
      const first = request.formats[0]
      if (pickers().showSaveFilePicker === undefined) {
        const name = downloadName(request)
        return { cancelled: false, name, formatId: first.id, target: { kind: 'download', name } satisfies Target }
      }
      let handle: SaveHandle
      try {
        handle = await pickers().showSaveFilePicker!({
          suggestedName: request.suggestedName,
          types: request.formats.map((f) => pickerType(f.label, [f.extension])),
          excludeAcceptAllOption: true,
        })
      } catch (e) {
        if (closedByPerson(e)) return { cancelled: true }
        throw pickerError(e)
      }
      // Formats that share an extension resolve to the first (P3-4). A name
      // of no format goes back as it is, for the host to refuse.
      const format = formatForName(handle.name, request.formats.map((f) => ({ id: f.id, extensions: [f.extension] })))
      return { cancelled: false, name: handle.name, formatId: format?.id ?? first.id, target: { kind: 'handle', handle } satisfies Target }
    },
    async write(target, bytes) {
      const t = target as Target
      if (t.kind === 'download') return download(t.name, bytes)
      const writable = await t.handle.createWritable()
      try {
        await writable.write(bytes)
        await writable.close()
      } catch (e) {
        await writable.abort().catch(() => undefined)
        throw e
      }
    },
    viewPdf: (request) => savePdf(pickers(), request),
    async open(request, signal) {
      if (pickers().showOpenFilePicker === undefined) {
        const files = await inputFiles(request, signal)
        return files === null ? { cancelled: true } : { cancelled: false, files: await readFiles(files) }
      }
      let handles: OpenHandle[]
      try {
        handles = await pickers().showOpenFilePicker!({
          multiple: request.multiple,
          // One entry that takes every named extension, so the person need
          // not find the right filter.
          types: [pickerType(request.formats.map((f) => f.label).join(', '), [...new Set(request.formats.flatMap((f) => f.extensions))])],
          excludeAcceptAllOption: true,
        })
      } catch (e) {
        if (closedByPerson(e)) return { cancelled: true }
        throw pickerError(e)
      }
      // oxlint-disable-next-line lingui/no-unlocalized-strings -- refusal a plugin's code reads
      if (handles.length > MAX_OPEN_FILES) throw new PluginError('files_too_many', 'Too many files were picked.')
      const files: PickedFile[] = []
      for (const handle of handles) files.push(await handle.getFile())
      return { cancelled: false, files: await readFiles(files) }
    },
  }
}

export function webPluginClipboard(): PluginClipboard {
  const clipboard = (): Clipboard => {
    const found = navigator.clipboard as Clipboard | undefined
    if (found === undefined) throw new Error('this browser has no clipboard here')
    return found
  }
  return {
    readText: async () => clipboard().readText(),
    writeText: async (_plugin, text) => clipboard().writeText(text),
  }
}
