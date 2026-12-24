/**
 * The shapes the install store passes between the shell (or the web store),
 * the consent sheet and the Plugins side. They mirror the JSON `plugin-host`
 * writes and reads; a field the app does not know is carried along, never
 * dropped.
 */

/** Where an installed plugin came from. Only files and folders install today.
 *  On the web, a folder copied in is a file whose `origin` is `'folder'`. */
export type InstallSource =
  | { kind: 'file'; name: string; origin?: 'folder' }
  | { kind: 'dir'; path: string }
  | { kind: 'index'; id: string; url: string }
  | { kind: 'git'; url: string; reference: string }
  | { kind: 'url'; url: string }

/** A developer folder (I43): one read in place on the desktop, and on the web
 *  a folder copied in, which is the author's own work. The list never blocks
 *  one and offers nothing over it. */
export function isDeveloperFolder(source: InstallSource): boolean {
  return source.kind === 'dir' || (source.kind === 'file' && source.origin === 'folder')
}

/** `installed.json`. */
export interface Installed {
  schema: number
  id: string
  version: string
  source: InstallSource
  installed_at_ms: number
  /** Permissions the user accepted at install time. */
  grant: string[]
  /** Optional permissions granted later. */
  optional_granted: string[]
  enabled: boolean
  /** False until the user first turns the plugin on by hand. */
  startup_allowed: boolean
  data_version: number
  signer?: string | null
  /** A block from the plugin list; read it with `blockOf`. */
  blocked?: unknown
  /** SHA-256 of the package this was installed from. */
  package_sha256?: string
  /** The commit the plugin list pinned. */
  index_commit?: string
  /** Set by the desktop shell when a folder plugin's manifest changed in a
   *  way the person must review; anything but absent or `false` means it
   *  is waiting. While it waits nothing is read from the folder. */
  needs_consent?: unknown
  /** Why it waits: `permissions_changed`, `startup_added`,
   *  `manifest_unreadable`, `package_refused`, `id_changed`, `requirements_unmet`,
   *  `consent_text_changed`, `authority_changed` or `command_name_taken`. */
  needs_consent_reason?: unknown
  [unknown: string]: unknown
}

/** Whether a record waits for the person to review a change to its
 *  folder's manifest: anything in `needs_consent` but absent or `false`. */
export function needsConsent(installed: Installed): boolean {
  return installed.needs_consent !== undefined && installed.needs_consent !== false
}

/** A string a manifest can write in one language, several, or as a catalog key. */
export type LocalizableString = string | Record<string, string> | { $t: string }

/** The contribution points of a manifest the kernel has checked. A text
 *  under it may be a `{ $t }` key, resolved in the plugin's own catalogs.
 *  Absent keys read as empty. */
export interface PluginContributes {
  actions?: ActionContribution[]
  toolbars?: ToolbarContribution[]
  /** By menu root name. */
  menus?: Record<string, MenuEntry[]>
  windows?: WindowContribution[]
  exportFormats?: ExportFormat[]
  importFormats?: ImportFormat[]
  printPages?: PrintPageContribution[]
  sheets?: SheetContribution[]
  [unknown: string]: unknown
}

export interface ActionContribution {
  id: string
  label: LocalizableString
  description?: LocalizableString | null
  /** SVG package paths. */
  icon?: string | { light: string; dark: string } | null
  /** A local command id, or `ui.open:`, `tool.activate:` or `tool.toggle:`
   *  and a target. */
  command: string
  args?: Record<string, unknown>
  when?: string | null
}

export interface ToolbarContribution {
  id: string
  label: LocalizableString
  /** Action ids and `tool:<tool id>` references. */
  items: string[]
}

/** An action id, a `tool:` reference, `'-'` for a separator, or a submenu. */
export type MenuEntry = string | { submenu: LocalizableString; items: string[] }

export interface WindowContribution {
  id: string
  title: LocalizableString
  html: string
  /** `[width, height]`. */
  min?: [number, number] | null
  default?: [number, number] | null
}

export interface ExportFormat {
  id: string
  label: LocalizableString
  extension: string
  command?: string | null
}

export interface ImportFormat {
  id: string
  label: LocalizableString
  extensions: string[]
  command?: string | null
}

/** A page a plugin adds to a print set (`contributes.printPages`). */
export interface PrintPageContribution {
  id: string
  label: LocalizableString
  /** A local command id: how many pages the set has. */
  count: string
  /** A local command id: draws one page. */
  page: string
  /** Default `drawing`. */
  area?: 'drawing' | 'paper'
  /** Only with `area: 'paper'`: while the set is checked, the job prints this way. */
  orientation?: 'portrait' | 'landscape' | null
  /** At most 8. */
  options?: OptionField[]
}

/** One option of a print page. `min`, `max` and `step` are for `number`
 *  and `length` (meters); `choices` is for `select`. */
export interface OptionField {
  id: string
  kind: 'check' | 'text' | 'number' | 'length' | 'select'
  label: LocalizableString
  default?: boolean | string | number | null
  min?: number | null
  max?: number | null
  step?: number | null
  choices?: OptionChoice[]
}

export interface OptionChoice {
  /** The saved value; 1 to 64 characters. */
  value: string
  label: LocalizableString
  /** While this choice is selected, narrows the range of other number or
   *  length options of the same set, keyed by their id. */
  limits?: Record<string, OptionLimit>
}
export interface OptionLimit {
  min?: number | null
  max?: number | null
}

/** A list a plugin adds to Shop Mode (`contributes.sheets`). */
export interface SheetContribution {
  id: string
  title: LocalizableString
  /** A local command id: the rows. */
  rows: string
  /** A local command id: a tap on a row. */
  onRow?: string | null
}

/** The parts of a manifest the app reads. */
export interface PluginManifest {
  id: string
  name: LocalizableString
  version: string
  description?: LocalizableString | null
  icon?: string | null
  permissions?: string[]
  optionalPermissions?: string[]
  requires?: { id: string; range: string }[]
  contributes?: PluginContributes
  locales?: { default: string; catalogs: string }
  [unknown: string]: unknown
}

export interface PermissionLine {
  name: string
  text: string
}

export interface UpdateDiff {
  added: PermissionLine[]
  new_optional: PermissionLine[]
  /** What the installed version asked for that this one no longer does
   *  (absent from a kernel that does not say). */
  removed?: PermissionLine[]
  removed_optional?: PermissionLine[]
  startup_newly: boolean
  /** The installed version had no window and this one has one. */
  windows_newly: boolean
  from_version: string
}

/** Everything the consent sheet shows. Text from the plugin (`name`,
 *  `activation_reason`, the source text) is already cleaned. */
export interface ConsentPayload {
  id: string
  name: string
  version: string
  permissions: PermissionLine[]
  optional: PermissionLine[]
  warnings: string[]
  on_startup: boolean
  /** The manifest declares a window (absent from a kernel that does not
   *  say). */
  shows_windows?: boolean
  activation_reason: string | null
  signer: string | null
  unsigned: boolean
  source: InstallSource
  /** For an index install, the source reference the package is published
   *  at, cleaned. */
  listed?: string | null
  replaces: { name: string; version: string } | null
  update: UpdateDiff | null
  /** A review of a folder plugin whose manifest changed (desktop). */
  review?: boolean
  /** For a review: why, in Hew's words, set by the host that staged it. */
  review_line?: { code: string; args: Record<string, string> } | null
}

export interface PendingView {
  token: string
  consent: ConsentPayload
}

export type Listed =
  | {
      kind: 'installed'
      installed: Installed
      manifest: PluginManifest
      previous_version: string | null
      /** The kept version, when it is above the installed one: what "Update
       *  to" brings back where the plugin list offers nothing. At most one of
       *  this and `previous_version` is set. */
      kept_newer_version?: string | null
      /** Why the switch cannot turn this turned-off plugin on, or null. */
      enable_block?: EnableBlock | null
      /** Why Roll back, or "Update to" from the kept copy, would fail, or
       *  null. */
      rollback_block?: RollbackBlock | null
      /** Desktop, a folder plugin waiting for review: `null` when its change
       *  can be accepted. */
      review_block?: ReviewBlock | null
      /** Desktop, folder plugins: the problem the watcher has with the
       *  folder now (`folder_missing`, `package_path_invalid`,
       *  `package_too_large`), or null. Absent elsewhere. */
      dev_problem?: string | null
      /** Desktop: what the open windows' hosts reported about it (the
       *  shell's sum): in how many it runs (activating or activated), is
       *  stopped (crashed), is blocked, or was unloaded for sitting idle,
       *  and the newest stop still standing. Absent on the web, where the
       *  pane reads the host in the page. */
      running_in?: number
      stopped_in?: number
      blocked_in?: number
      idle_in?: number
      last_stop?: { reason: string | null; at: number } | null
    }
  | { kind: 'unreadable'; id: string; reason: string }

/** Required plugins' ids: `names` not installed or off, `wrong_version` on
 *  at a version the range refuses. */
export interface EnableBlock {
  reason: 'needs_plugin'
  names: string[]
  wrong_version: string[]
}

export type RollbackBlock =
  | { reason: 'needs_hew' }
  | { reason: 'needs_plugin'; names: string[] }
  | { reason: 'command_name_taken'; name: string }
  | { reason: 'dependency_cycle' }
  | { reason: 'blocked' }

/** Why a folder plugin's waiting change cannot be accepted. */
export type ReviewBlock =
  | { reason: 'id_changed' }
  | { reason: 'needs_hew' }
  | { reason: 'needs_plugin'; names: string[] }
  | { reason: 'command_name_taken'; name: string }
  | { reason: 'refused'; refusal: string; detail: string }

/** The live API's waiting request to load a folder: its id, and its path,
 *  cleaned, for display only. */
export interface DevRequest {
  id: string
  path: string
  /** When the shell drops it (epoch milliseconds). */
  expires_at_ms?: number
}

/** `plugins-dev-changed`, checked: a folder plugin's folder changed. A hint
 *  only; what is true is what the store lists. */
export interface DevChange {
  id: string
  /** True: the record is now marked and waits for a review. */
  manifest_changed: boolean
  reason: string | null
  /** The folder cannot be watched right now (`folder_missing`,
   *  `package_path_invalid`, `package_too_large`). */
  problem: string | null
}

/** A block the plugin list put on an installed plugin, as its record keeps
 *  it under `blocked`. `version` is absent when the whole id is blocked. */
export interface Blocked {
  reason: string
  link?: string
  version?: string
}

/** The record's block, or null. Anything under `blocked` counts as one, as
 *  `check_not_blocked` in `plugin-host` reads it. */
export function blockOf(installed: Installed): Blocked | null {
  const block = installed.blocked
  if (block === undefined) return null
  const o = (typeof block === 'object' && block !== null ? block : {}) as { reason?: unknown; link?: unknown; version?: unknown }
  return {
    reason: typeof o.reason === 'string' ? o.reason : '',
    ...(typeof o.link === 'string' ? { link: o.link } : {}),
    ...(typeof o.version === 'string' ? { version: o.version } : {}),
  }
}

export type IndexOfferKind =
  | 'install'
  | 'update'
  | 'replace'
  | 'current'
  | 'needsHew'
  | 'needsPlugin'
  | 'blocked'
  | 'unlisted'
  | 'unreadable'
  | 'folder'

/** What the plugin list offers for one plugin. Absent members are omitted,
 *  never null. */
export interface IndexOffer {
  kind: IndexOfferKind
  /** `install`, `update`, `replace`, `needsPlugin`. */
  version?: string
  /** `needsHew`, when a range excludes this Hew. */
  needsHew?: string
  needsPlugins: { id: string; name: string; range: string }[]
  /** `current`: the highest listed version this Hew cannot run. */
  newer?: string
  /** `blocked`, `replace`. */
  reason?: string
  link?: string
}

/** One plugin of the list that has a row. */
export interface IndexPlugin {
  id: string
  name: string
  description: string
  author: { name: string; url?: string }
  homepage?: string
  license: string
  shop: boolean
  iconSha256?: string
  version: string
  requires: string[]
  offer: IndexOffer
  permissions: PermissionLine[]
  optional: PermissionLine[]
  warnings: string[]
}

/** One installed plugin that is not a developer folder. */
export interface IndexInstalled {
  id: string
  offer: IndexOffer
  /** A block names the version a roll back would bring. */
  previousBlocked: boolean
}

/** What the desktop shell and the web page both hand the UI. */
export interface IndexView {
  /** Milliseconds; omitted when there is no cached list. */
  fetchedAt?: number
  /** The last fetch failed. */
  stale: boolean
  state: 'ready' | 'none' | 'off'
  plugins: IndexPlugin[]
  installed: IndexInstalled[]
  /** Installed plugins whose offer is `update` or `replace`. */
  updates: number
}

/** The pane's only door to the install store. */
export interface PluginInstaller {
  /** Desktop installs from a file or (in developer mode) an unpacked folder
   *  through native pickers; the web build installs from a file the page
   *  already holds, or a copy of a folder the browser's picker gave it. */
  readonly tier: 'desktop' | 'web'
  list(): Promise<Listed[]>
  /** Desktop: open the native picker and stage what was picked, or null when
   *  it was cancelled. Web: not available (use `stageFile`). `useRequest`,
   *  the id of the live API request the window shows, opens the folder
   *  picker near that request's folder (refused `request_gone` when it is no
   *  longer the one waiting); no path ever goes from the page to the shell. */
  pickAndStage(kind: 'file' | 'dir', opts?: { useRequest?: string }): Promise<PendingView | null>
  /** Web: stage a package the person chose in a file input. */
  stageFile(file: File): Promise<PendingView>
  /** Web, where the browser has a folder picker: stage a copy of a folder,
   *  packed in the page and read by the same package reader. */
  stageFolder?(dir: FileSystemDirectoryHandle): Promise<PendingView>
  /** Desktop: whether developer mode is on, as the shell says (display
   *  only; the shell enforces it). */
  devMode?(): Promise<boolean>
  /** Desktop: turns developer mode on (the shell asks natively) or off;
   *  answers what it is now. */
  setDevMode?(on: boolean): Promise<boolean>
  /** Desktop: stages the review of a folder plugin whose manifest changed. */
  review?(id: string): Promise<PendingView>
  /** Desktop: the waiting live API request to load a folder, its id and its
   *  path cleaned for display, or null. Looking does not take it. */
  devRequest?(): Promise<DevRequest | null>
  /** Desktop: the person dismissed request `id`; every window forgets it. */
  dismissDevRequest?(id: string): Promise<void>
  /** Desktop: calls `fn` with each checked `plugins-dev-request` (null:
   *  the request was taken, dismissed or dropped). */
  onDevRequest?(fn: (request: DevRequest | null) => void): () => void
  /** Desktop: calls `fn` with each checked `plugins-dev-changed`. */
  onDevChanged?(fn: (change: DevChange) => void): () => void
  commit(token: string, accept: boolean): Promise<Installed | null>
  /** The consent sheet for `token` is open. True when the install can still
   *  be made: it is then held and does not expire. */
  holdPending(token: string): Promise<boolean>
  /** Returns the ids of the other plugins that were also turned off. On the
   *  web, `shown` fingerprints the record the person was shown when turning
   *  a plugin on (`recordFingerprint`), and a different one is refused
   *  `plugin_changed`; the desktop shell compares what it showed itself. */
  setEnabled(id: string, enabled: boolean, shown?: string): Promise<string[]>
  /** `shown`, on the web, is the dependents the person was told would be
   *  turned off; one more than those is refused `plugin_changed`. */
  uninstall(id: string, shown?: readonly string[]): Promise<void>
  /** `shown`, on the web, fingerprints the two records the person was shown
   *  (`rollbackFingerprint`); a different pair is refused `plugin_changed`. */
  rollback(id: string, shown?: string): Promise<Installed>
  /** The version `rollback` would restore, to show before going back. Web
   *  only: the desktop shell confirms natively instead. */
  previous?(id: string): Promise<{ installed: Installed; manifest: PluginManifest }>
  /** One package file's bytes, by package path. Rejects when it cannot be
   *  read. With `maxBytes`, a larger file is refused `package_too_large`
   *  without being read whole. */
  readFile?(id: string, rel: string, maxBytes?: number): Promise<ArrayBuffer>
  /** A blob URL for an icon, for an `<img>` and nothing else; null when the
   *  plugin has none or it cannot be read. The caller revokes it. */
  iconUrl(id: string, rel: string): Promise<string | null>
  /** Calls `fn` when the store changed, here or in another window. */
  onChanged(fn: () => void): () => void
  /** The view of the cached plugin list; makes no request. */
  indexView(): Promise<IndexView>
  /** Fetches the list, caches it, applies its blocks and answers the view.
   *  Rejects with a `PluginError` when the fetch or the list fails, and the
   *  cached list stays. After a list that could not be reached, `indexView`
   *  says `stale`; after one that does not read (`plugin_list_invalid`) it
   *  does not. */
  indexRefresh(): Promise<IndexView>
  /** A blob URL for a listed plugin's icon, for an `<img>` and nothing
   *  else; null when it has none or it cannot be had. The caller revokes
   *  it. */
  indexIcon(id: string, mayFetch: boolean): Promise<string | null>
  /** Stages listed plugin `id` for the consent sheet, to be finished with
   *  `commit`. `version` is what the row showed; the offer's version is
   *  what gets staged. */
  stageIndex(id: string, version: string): Promise<PendingView>
  /** The plugin host's start check, before its first `list()`: resolves once
   *  the cached list's blocks are applied; the request, if one is due, runs
   *  behind it and arrives as an `onChanged`. Never rejects. Both installers
   *  have it; call it through `startPluginListCheck`. */
  indexStartCheck?(allowed: boolean): Promise<void>
  /** Replaces `id`'s grant (`grant` from the manifest's permissions,
   *  `optional` from its optional ones). Desktop: a widening is put to the
   *  person in the shell's native confirmation, and a no leaves the record
   *  as it was. Web: it only writes; the caller has asked. Resolves with
   *  the record as stored afterwards. */
  setGrant?(id: string, grant: string[], optional: string[]): Promise<Installed>
  /** Web: the kernel's lines for what a grant change would add. */
  grantLines?(id: string, grant: string[], optional: string[]): Promise<{ added: PermissionLine[]; warnings: string[] }>
}
