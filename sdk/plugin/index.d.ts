/**
 * Types for a Hew plugin's background script. The runtime defines `hew` and
 * `HewRefusal` before the plugin's `main` runs; `main` is one classic script
 * (bundle to a plain script or an IIFE: `import` and `export` at the top
 * level are not allowed in it).
 */

/** Why the realm was started: one of its commands was called, Hew started
 *  (the person allowed it), an event its manifest lists came, or one of its
 *  windows was opened. */
export type ActivationReason = 'command' | 'startup' | 'event' | 'surface'

export interface HandlerContext {
  /** Who called the command. */
  caller: { identity: string; plugin: string | null; app: string | null; forward: number | null }
  /** `user` when the person's click on one of the plugin's actions (a menu
   *  item, a toolbar button, a palette entry) started this command; null
   *  otherwise. Hew says so, not the caller. */
  origin: 'user' | null
  /** Aborts when the caller cancels, the call times out, or the plugin stops. */
  signal: AbortSignal
  /** Reports how far along the command is (0 to 1, or null when unknown). */
  progress(fraction: number | null, label?: string): void
  document: string
  activation: ActivationReason | null
}

export type CommandHandler = (params: any, ctx: HandlerContext) => unknown

export interface PluginInfo {
  id: string
  version: string
  grant: unknown
  api: 1
  document: string
  features: string[]
}

export interface UnitsState {
  format: 'm' | 'cm' | 'mm' | 'arch' | 'frac_in' | 'dec_in'
  precision: 'exact' | 'foot' | number
  locale: string
}

export interface UnitsFormatOptions {
  /** What the value is: meters (the default), square or cubic meters. */
  kind?: 'length' | 'area' | 'volume'
  /** Instead of the person's; ignored when their format does not offer it. */
  precision?: UnitsState['precision']
  /** For exports: a point for the decimal separator and no `~`. */
  plain?: boolean
}

/** The person's units, the same in the background and in a window's page. */
export interface HewUnits {
  /** `meters` as Hew would show it: in the person's format, precision and
   *  locale, with `~` when that rounds. With `kind`, the value is square or
   *  cubic meters. */
  format(meters: number, options?: UnitsFormatOptions): string
  /** The length `text` says, in meters, or null. A bare number is in the
   *  person's format; a written unit (`12 mm`, `5' 6"`) is read in any
   *  format. The locale's decimal separator and `.` are both read, and a
   *  leading `~` is ignored. */
  parse(text: string): number | null
  state(): UnitsState
  /** Calls `fn` after the format, precision or locale changes; returns the
   *  way to stop. */
  onChange(fn: () => void): () => void
}

/** What `hew` is in a plugin window's page. The page also has the
 *  `<hew-button>`, `<hew-field>` and `<hew-length-field>` elements and the
 *  `--hew-*` theme tokens. */
/** The plugin's own languages: the tags of its catalogs that speak, and the
 *  messages of them. */
export interface HewI18n {
  /** The first tag of the chain, or null while it is empty. */
  readonly locale: string | null
  readonly chain: string[]
  /** The message under `key`, with ICU MessageFormat applied to `vars`; the
   *  key itself when no catalog has it or the message does not format.
   *  Never throws. */
  t(key: string, vars?: Record<string, string | number>): string
  /** Keeps `tag` as this plugin's language, first in its chain; `null`
   *  clears it. Rejects for a tag that is not well formed. */
  setLocale(tag: string | null): Promise<void>
  /** Calls `fn` after the chain or the messages change. */
  onChange(fn: () => void): () => void
}

export interface PageHew {
  readonly plugin: { id: string; version: string }
  readonly window: { id: string; readonly params: unknown; onParams(fn: (params: unknown) => void): () => void }
  readonly background: {
    /** Calls a handler the background registered; rejects with a `HewRefusal`. */
    call(name: string, params?: unknown, opts?: { timeout_ms?: number; transfer?: ArrayBuffer[] }): Promise<unknown>
    on(event: string, fn: (data: any) => void): () => void
  }
  readonly units: HewUnits
  readonly i18n: HewI18n
  /** The same function as `i18n.t`. */
  readonly t: HewI18n['t']
  readonly theme: 'light' | 'dark'
  onThemeChange(fn: (theme: 'light' | 'dark') => void): () => void
}

export interface Hew {
  /** Resolves once the host has introduced itself and told the units and
   *  theme; `plugin`, `locale` and `theme` are null before it says hello. */
  readonly ready: Promise<void>
  readonly plugin: PluginInfo | null
  /** Hew's own language. The plugin's languages are `i18n`. */
  readonly locale: string | null
  readonly i18n: HewI18n
  /** The same function as `i18n.t`. */
  readonly t: HewI18n['t']
  readonly theme: 'light' | 'dark' | null
  onThemeChange(fn: (theme: 'light' | 'dark') => void): () => void
  readonly units: HewUnits
  /** The plugin's open windows. */
  readonly surfaces: {
    /** Answers a window's `hew.background.call(name)`. */
    handle(name: string, fn: (params: any, ctx: { window: string; surface: number; signal: AbortSignal }) => unknown): void
    /** Sends an event to a window's page; false when it is not open. */
    post(window: string, event: string, data?: unknown, transfer?: ArrayBuffer[]): boolean
    /** Marks a handler's return value so `buffers` are moved, not copied. */
    transfer<T>(value: T, buffers: ArrayBuffer[]): T
    list(): { window: string; surface: number }[]
  }
  /** The generated API client (`hew.api.query.scene({})`, ...). */
  readonly api: any
  /** One `hew.doc.transact` envelope; `expect` defaults to the generation of the last read. */
  transact(commands: { method: string; params?: object; as?: string }[], opts?: { label?: string; expect?: number; coalesce?: string }): Promise<unknown>
  /** Reads the scene, builds commands from it, transacts them; one retry when the document moved meanwhile. */
  commit(fn: (doc: any) => { method: string; params?: object }[] | Promise<{ method: string; params?: object }[]>, opts?: { label?: string }): Promise<unknown>
  readonly commands: {
    /** Answers the plugin's command `local` (declared in `contributes.commands`). */
    handle(local: string, handler: CommandHandler): void
  }
  readonly events: {
    on(name: string, fn: (params: any) => void): void
    off(name: string, fn: (params: any) => void): void
  }
  /** Plugin-wide storage: JSON values by string key, 5 MiB in all. */
  readonly storage: {
    get(key: string): Promise<unknown>
    set(key: string, value: unknown): Promise<void>
    delete(key: string): Promise<void>
    list(): Promise<string[]>
    onChange(fn: (keys: string[]) => void): () => void
  }
  /** The plugin's own packaged files. */
  readonly assets: {
    bytes(path: string): Promise<ArrayBuffer>
    url(path: string): Promise<string>
  }
  /** Files the person chooses (`files` permission). A plugin never sees a
   *  path. `saveTarget` and `open` work only right after the person acts in
   *  the plugin; a refusal rejects with a `HewRefusal`. */
  readonly files: {
    /** Asks where to save, in formats from the manifest's
     *  `contributes.exportFormats` (1 to 8 ids). The token writes once,
     *  within 5 minutes, while the same document is open. */
    saveTarget(opts: {
      suggested_name: string
      formats: string[]
    }): Promise<{ cancelled: true } | { cancelled: false; token: string; format_id: string }>
    /** Writes the file, at most 64 MiB. An `ArrayBuffer` is moved to Hew
     *  (it is empty after the call); a view's bytes are copied; text is
     *  written as UTF-8. */
    write(token: string, data: ArrayBuffer | ArrayBufferView | string): Promise<{ saved: true }>
    /** Asks for files in formats from `contributes.importFormats`: at most
     *  16, 64 MiB each and 128 MiB together. */
    open(opts: {
      formats: string[]
      multiple?: boolean
    }): Promise<{ cancelled: true } | { cancelled: false; files: { name: string; format_id: string; bytes: ArrayBuffer }[] }>
    /** Hands a PDF to the person, at most 64 MiB, only right after they act
     *  in the plugin. The bytes must start with `%PDF-`; the name is
     *  cleaned and given the .pdf extension. On the desktop it opens in
     *  their PDF viewer and answers `{}`; on the web a save panel appears,
     *  and a cancel answers `{ cancelled: true }`. An `ArrayBuffer` is
     *  moved to Hew; a view's bytes are copied. */
    viewPdf(opts: { bytes: ArrayBuffer | ArrayBufferView; name: string }): Promise<{} | { cancelled: true }>
  }
  /** The clipboard's text (`clipboard` permission), at most 1 MiB.
   *  `readText` works only right after the person acts in the plugin. */
  readonly clipboard: {
    readText(): Promise<string>
    writeText(text: string): Promise<void>
  }
  readonly lifecycle: { on(event: 'unload', fn: (reason: string) => void): void }
  supports(name: string): boolean
}

/** A refusal a handler answers with; `name` is snake_case. */
export declare class HewRefusal extends Error {
  readonly explanation: string
  readonly detail: unknown
  constructor(name: string, explanation: string, detail?: unknown)
}

export declare const hew: Hew
