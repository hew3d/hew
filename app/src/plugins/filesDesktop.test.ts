/**
 * The page's half of a plugin's files and clipboard on the desktop: which
 * shell commands it calls, with what, and how it reads their answers. A
 * picked path stays in the shell (R21): the page holds a pick id.
 */

import { readFileSync } from 'node:fs'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { requiresPreview } from '../test/requiresPreview'
import { desktopPluginClipboard, desktopPluginFiles } from './filesDesktop'
import { toPluginError } from './pluginError'

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), '../../..')
const ID = 'com.example.cutlist'
const SHELL_COMMANDS = ['plugin_pick_save', 'plugin_write_picked', 'plugin_pick_open', 'plugin_clipboard_read', 'plugin_clipboard_write', 'plugin_view_pdf']

const SAVE = { plugin: ID, suggestedName: 'parts.csv', formats: [{ id: 'csv', label: 'CSV', extension: 'csv' }] }
const OPEN = { plugin: ID, formats: [{ id: 'csv', label: 'CSV', extensions: ['csv'] }], multiple: false }

const signal = (): AbortSignal => new AbortController().signal

/** `plugin_pick_open`'s reply: a little-endian u32, that many bytes of
 *  JSON, then each file's bytes in order. */
function framed(header: unknown, bodies: string[] = []): ArrayBuffer {
  const enc = new TextEncoder()
  const head = enc.encode(JSON.stringify(header))
  const parts = bodies.map((b) => enc.encode(b))
  const out = new Uint8Array(4 + head.length + parts.reduce((n, p) => n + p.length, 0))
  new DataView(out.buffer).setUint32(0, head.length, true)
  out.set(head, 4)
  let at = 4 + head.length
  for (const p of parts) {
    out.set(p, at)
    at += p.length
  }
  return out.buffer
}

describe("a plugin's files on the desktop", () => {
  beforeEach((ctx) => requiresPreview(ctx, 'plugins'))

  it('asks the shell for a pick, and is given an id and a name', async () => {
    const invoke = vi.fn(async () => ({ pickId: 'pick-1', format: 'csv', name: 'mine.csv' }))
    const got = await desktopPluginFiles(invoke).saveTarget(SAVE, signal())
    expect(invoke).toHaveBeenCalledWith('plugin_pick_save', {
      id: ID,
      kind: 'save',
      suggestedName: 'parts.csv',
      formats: SAVE.formats,
    })
    expect(got).toMatchObject({ cancelled: false, name: 'mine.csv', formatId: 'csv' })
  })

  it('answers cancelled for no pick', async () => {
    expect(await desktopPluginFiles(async () => null).saveTarget(SAVE, signal())).toEqual({ cancelled: true })
  })

  it('writes with the pick id and the bytes, never a path', async () => {
    const invoke = vi.fn(async (cmd: string, _args?: unknown, _options?: unknown) =>
      cmd === 'plugin_pick_save' ? { pickId: 'pick-7', format: 'csv', name: 'mine.csv' } : null,
    )
    const files = desktopPluginFiles(invoke)
    const chosen = (await files.saveTarget(SAVE, signal())) as { target: unknown }
    await files.write(chosen.target, new TextEncoder().encode('a,b').buffer as ArrayBuffer)
    const [cmd, body, options] = invoke.mock.calls[1]
    expect(cmd).toBe('plugin_write_picked')
    expect(new TextDecoder().decode(body as Uint8Array)).toBe('a,b')
    expect(options).toEqual({ headers: { 'x-hew-pick': 'pick-7' } })
  })

  it("reads the open reply's names and bytes", async () => {
    const invoke = vi.fn(async () =>
      framed({ cancelled: false, files: [{ name: 'a.csv', len: 3 }, { name: 'ü.csv', len: 0 }, { name: 'c.csv', len: 2 }] }, ['one', '', 'tw']),
    )
    const got = (await desktopPluginFiles(invoke).open(OPEN, signal())) as { cancelled: false; files: { name: string; bytes: ArrayBuffer }[] }
    expect(invoke).toHaveBeenCalledWith('plugin_pick_open', { id: ID, kind: 'open', formats: OPEN.formats })
    expect(got.files.map((f) => [f.name, new TextDecoder().decode(f.bytes)])).toEqual([
      ['a.csv', 'one'],
      ['ü.csv', ''],
      ['c.csv', 'tw'],
    ])
    // Each file has a buffer of its own: it is transferred on its own.
    expect(new Set(got.files.map((f) => f.bytes)).size).toBe(3)
    expect(got.files.map((f) => f.bytes.byteLength)).toEqual([3, 0, 2])
  })

  it('names the panel it wants by kind, never by words', async () => {
    const invoke = vi.fn(async () => framed({ cancelled: true }))
    await desktopPluginFiles(invoke).open({ ...OPEN, multiple: true }, signal())
    expect(invoke).toHaveBeenCalledWith('plugin_pick_open', { id: ID, kind: 'open_many', formats: OPEN.formats })
  })

  it('reads a cancelled open reply, and refuses a reply that is cut short', async () => {
    expect(await desktopPluginFiles(async () => framed({ cancelled: true })).open(OPEN, signal())).toEqual({ cancelled: true })
    const short = framed({ cancelled: false, files: [{ name: 'a.csv', len: 10 }] }, ['abc'])
    await expect(desktopPluginFiles(async () => short).open(OPEN, signal())).rejects.toThrow()
  })

  it("keeps the shell's refusal name", async () => {
    const files = desktopPluginFiles(async () => {
      throw 'files_too_large: A file is too large.'
    })
    const failed = await files.open(OPEN, signal()).catch((e: unknown) => e)
    expect(toPluginError(failed).refusal).toBe('files_too_large')
  })

  it('reads and writes the clipboard through its own two commands', async () => {
    const invoke = vi.fn(async (cmd: string) => (cmd === 'plugin_clipboard_read' ? 'held' : null))
    const clipboard = desktopPluginClipboard(invoke)
    expect(await clipboard.readText(ID)).toBe('held')
    await clipboard.writeText(ID, 'a')
    expect(invoke.mock.calls).toEqual([
      ['plugin_clipboard_read', { id: ID }],
      ['plugin_clipboard_write', { id: ID, text: 'a' }],
    ])
  })

  it('is walled: every command it calls is a preview shell command', () => {
    const registry = JSON.parse(readFileSync(join(ROOT, 'preview-features.json'), 'utf8')) as {
      features: { id: string; loader?: { shellCommands: string[] } }[]
    }
    const listed = registry.features.find((f) => f.id === 'plugins')?.loader?.shellCommands ?? []
    for (const cmd of SHELL_COMMANDS) expect(listed, cmd).toContain(cmd)
  })

  it("leaves the webview's capabilities as they are (P3-6)", () => {
    const capabilities = readFileSync(join(ROOT, 'shells/tauri/src-tauri/capabilities/default.json'), 'utf8')
    expect(capabilities).not.toContain('clipboard-manager:allow-write-text')
  })
})

// M5 D50: `PluginFiles.viewPdf(request, signal)` on the desktop calls one
// preview-only shell command, `plugin_view_pdf`, with the bytes as the raw
// body and the cleaned name in the `x-hew-name` header (percent-encoded: a
// header holds no more than ASCII). The shell writes them to a file it
// creates itself in a per-user temporary folder and opens it. When a
// program opens the file the shell answers no path and the page holds
// none. When no program can, the file stays where it was written and the
// shell answers its path; the page returns that as `unopened`, for the
// toast that tells the person where the file is. The plugin is never
// given the path: in that case it is refused `save_failed`.
describe("a plugin's PDF on the desktop", () => {
  beforeEach((ctx) => requiresPreview(ctx, 'plugins'))

  const VIEW = { plugin: ID, name: 'plan.pdf', bytes: new TextEncoder().encode('%PDF-1.7\nbody').buffer as ArrayBuffer }
  type Viewer = { viewPdf(request: typeof VIEW, signal: AbortSignal): Promise<{ cancelled: boolean }> }
  const viewer = (invoke: Parameters<typeof desktopPluginFiles>[0]): Viewer => desktopPluginFiles(invoke) as unknown as Viewer

  it('sends the bytes raw and the name in a header, to its own shell command, and is not a cancel', async () => {
    const invoke = vi.fn(async (_cmd: string, _args?: unknown, _options?: unknown): Promise<unknown> => null)
    expect(await viewer(invoke).viewPdf(VIEW, signal())).toEqual({ cancelled: false })
    expect(invoke).toHaveBeenCalledTimes(1)
    const [cmd, body, options] = invoke.mock.calls[0]
    expect(cmd).toBe('plugin_view_pdf')
    expect(body).toBeInstanceOf(Uint8Array)
    expect(new TextDecoder().decode(body as Uint8Array)).toBe('%PDF-1.7\nbody')
    expect(options).toEqual({ headers: { 'x-hew-name': 'plan.pdf' } })
  })

  it('percent-encodes a name that is not plain ASCII', async () => {
    const invoke = vi.fn(async (_cmd: string, _args?: unknown, _options?: unknown): Promise<unknown> => null)
    await viewer(invoke).viewPdf({ ...VIEW, name: 'Küche Plan.pdf' }, signal())
    const headers = (invoke.mock.calls[0][2] as { headers: Record<string, string> }).headers
    expect(headers['x-hew-name']).toBe(encodeURIComponent('Küche Plan.pdf'))
    expect(headers['x-hew-name']).toMatch(/^[\x21-\x7e]*$/)
  })

  it('passes no path, id or title to the shell: only the bytes and the name', async () => {
    const invoke = vi.fn(async (_cmd: string, _args?: unknown, _options?: unknown): Promise<unknown> => null)
    await viewer(invoke).viewPdf(VIEW, signal())
    const [, , options] = invoke.mock.calls[0]
    expect(Object.keys((options as { headers: object }).headers)).toEqual(['x-hew-name'])
  })

  it('answers the saved path the shell gives when no program could open the PDF', async () => {
    const invoke = vi.fn(async (): Promise<unknown> => '/tmp/hew-plugin-pdf-someone/x-plan.pdf')
    expect(await viewer(invoke).viewPdf(VIEW, signal())).toEqual({ cancelled: false, unopened: '/tmp/hew-plugin-pdf-someone/x-plan.pdf' })
  })

  it("keeps the shell's refusal name, and nothing it says of the disk", async () => {
    for (const name of ['not_a_pdf', 'files_too_large', 'save_failed']) {
      const failed = await viewer(async () => {
        throw `${name}: Hew could not do that.`
      })
        .viewPdf(VIEW, signal())
        .catch((e: unknown) => e)
      expect(toPluginError(failed).refusal, name).toBe(name)
    }
  })

  it('answers no cancel of its own: the viewer opens, or the call fails', async () => {
    for (const answer of [null, undefined, '']) {
      expect(await viewer(async () => answer).viewPdf(VIEW, signal())).toEqual({ cancelled: false })
    }
  })

  it('leaves the webview\'s capabilities as they are: it opens the file from Rust (D50)', () => {
    const capabilities = readFileSync(join(ROOT, 'shells/tauri/src-tauri/capabilities/default.json'), 'utf8')
    expect(capabilities).not.toContain('opener:allow-open-path')
    expect(capabilities).not.toContain('opener:default')
  })
})
