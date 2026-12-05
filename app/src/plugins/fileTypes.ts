/**
 * What the plugin host asks of the window for `hew.files.*` and
 * `hew.clipboard.*`, and what it is answered. The web half is
 * `filesWeb.ts`, the desktop half `filesDesktop.ts`. A target (a path
 * pick on the desktop, a file handle on the web) is the adapter's own: the
 * host keeps it under a token and never shows it to a plugin.
 */

/** One call may read at most this much of one file, and of one pick. */
export const MAX_OPEN_FILE_BYTES = 64 << 20
export const MAX_OPEN_PICK_BYTES = 128 << 20
/** The most files one open picks. */
export const MAX_OPEN_FILES = 16

export interface SaveTargetRequest {
  plugin: string
  /** The panel's title, which names the plugin. */
  title: string
  /** Cleaned (`fileRules.sanitizeSuggestedName`). */
  suggestedName: string
  formats: { id: string; label: string; extension: string }[]
}

export type SaveTargetAnswer = { cancelled: true } | { cancelled: false; name: string; formatId: string; target: unknown }

export interface OpenFilesRequest {
  plugin: string
  title: string
  formats: { id: string; label: string; extensions: string[] }[]
  multiple: boolean
}

export type OpenFilesAnswer = { cancelled: true } | { cancelled: false; files: { name: string; bytes: ArrayBuffer }[] }

export interface PluginFiles {
  /** Asks the person where to save. `signal` aborts when the host stops
   *  waiting for the answer. */
  saveTarget(request: SaveTargetRequest, signal: AbortSignal): Promise<SaveTargetAnswer>
  /** Whether `saveTarget` answers now without asking, the file then going
   *  to the browser as a download. Absent: it always shows a dialog. */
  savesWithoutDialog?(): boolean
  /** Writes `bytes` to a target `saveTarget` gave, once. */
  write(target: unknown, bytes: ArrayBuffer): Promise<void>
  /** Asks the person for files and reads them. Rejects with a `PluginError`
   *  named `files_too_many`, `files_too_large` or
   *  `files_extension_refused` for those. */
  open(request: OpenFilesRequest, signal: AbortSignal): Promise<OpenFilesAnswer>
}

export interface PluginClipboard {
  readText(plugin: string): Promise<string>
  writeText(plugin: string, text: string): Promise<void>
}
