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
const SHELL_COMMANDS = ['plugin_pick_save', 'plugin_write_picked', 'plugin_pick_open', 'plugin_clipboard_read', 'plugin_clipboard_write']

const SAVE = { plugin: ID, title: 'Cut list: save a file', suggestedName: 'parts.csv', formats: [{ id: 'csv', label: 'CSV', extension: 'csv' }] }
const OPEN = { plugin: ID, title: 'Cut list: open a file', formats: [{ id: 'csv', label: 'CSV', extensions: ['csv'] }], multiple: false }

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
      title: SAVE.title,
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
    expect(invoke).toHaveBeenCalledWith('plugin_pick_open', { id: ID, title: OPEN.title, formats: OPEN.formats, multiple: false })
    expect(got.files.map((f) => [f.name, new TextDecoder().decode(f.bytes)])).toEqual([
      ['a.csv', 'one'],
      ['ü.csv', ''],
      ['c.csv', 'tw'],
    ])
    // Each file has a buffer of its own: it is transferred on its own.
    expect(new Set(got.files.map((f) => f.bytes)).size).toBe(3)
    expect(got.files.map((f) => f.bytes.byteLength)).toEqual([3, 0, 2])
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
