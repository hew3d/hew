/* oxlint-disable lingui/no-unlocalized-strings -- shell command names and protocol words. */
/**
 * The page's half of a plugin's files and clipboard on the desktop, over
 * the shell's own commands (`preview_only/plugin_files.rs`). A path the
 * person picks stays in the shell: the page holds the id of the pick.
 */

import type { PluginClipboard, PluginFiles } from './fileTypes'

export type ShellInvoke = (command: string, args?: Record<string, unknown> | Uint8Array, options?: { headers: Record<string, string> }) => Promise<unknown>

const cutShort = (): Error => new Error("the shell's answer to an open is cut short")

/** `plugin_pick_open`'s reply: a little-endian u32, that many bytes of
 *  JSON, then each file's bytes in order. */
function readOpenReply(reply: unknown): { cancelled: true } | { cancelled: false; files: { name: string; bytes: ArrayBuffer }[] } {
  const whole = new Uint8Array(reply as ArrayBuffer)
  if (whole.length < 4) throw cutShort()
  const headLength = new DataView(whole.buffer, whole.byteOffset, 4).getUint32(0, true)
  let at = 4 + headLength
  if (at > whole.length) throw cutShort()
  const head = JSON.parse(new TextDecoder().decode(whole.subarray(4, at))) as { cancelled?: unknown; files?: { name: string; len: number }[] }
  if (head.cancelled === true) return { cancelled: true }
  const files = (head.files ?? []).map(({ name, len }) => {
    if (!Number.isInteger(len) || len < 0 || at + len > whole.length) throw cutShort()
    // A buffer of its own: it is transferred on its own.
    const bytes = new ArrayBuffer(len)
    new Uint8Array(bytes).set(whole.subarray(at, at + len))
    at += len
    return { name, bytes }
  })
  return { cancelled: false, files }
}

export function desktopPluginFiles(invoke: ShellInvoke): PluginFiles {
  return {
    async saveTarget({ plugin, suggestedName, formats }) {
      const picked = (await invoke('plugin_pick_save', { id: plugin, kind: 'save', suggestedName, formats })) as { pickId: string; format: string; name: string } | null
      return picked === null ? { cancelled: true } : { cancelled: false, name: picked.name, formatId: picked.format, target: picked.pickId }
    },
    async write(target, bytes) {
      await invoke('plugin_write_picked', new Uint8Array(bytes), { headers: { 'x-hew-pick': String(target) } })
    },
    async viewPdf({ name, bytes }) {
      // The shell makes the file and opens it. It answers a path only when
      // no program could open the file, for the person to be told where it is.
      const unopened = await invoke('plugin_view_pdf', new Uint8Array(bytes), { headers: { 'x-hew-name': encodeURIComponent(name) } })
      return typeof unopened === 'string' && unopened !== '' ? { cancelled: false, unopened } : { cancelled: false }
    },
    async open({ plugin, formats, multiple }) {
      // The shell words the panel's title from its kind and the plugin's
      // record, so the page cannot name another plugin there.
      return readOpenReply(await invoke('plugin_pick_open', { id: plugin, kind: multiple ? 'open_many' : 'open', formats }))
    },
  }
}

export function desktopPluginClipboard(invoke: ShellInvoke): PluginClipboard {
  return {
    readText: async (plugin) => String(await invoke('plugin_clipboard_read', { id: plugin })),
    writeText: async (plugin, text) => {
      await invoke('plugin_clipboard_write', { id: plugin, text })
    },
  }
}
