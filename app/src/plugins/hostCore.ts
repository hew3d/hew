/* oxlint-disable lingui/no-unlocalized-strings -- protocol words, log lines and replies a plugin reads; what the person is told is worded in hostCoreCopy.ts. */
/**
 * The plugin host of one document window: it registers each enabled
 * plugin's commands, starts a plugin's realm when the plugin is first
 * needed (a forward to one of its commands, or Hew starting when the user
 * allowed that), serves forwards and the realm's own bus calls, keeps its
 * storage, and stops it when it misbehaves.
 *
 * Who owns a forward: the side that received the call owns its compound,
 * busy state and completion. A socket caller's forward is the live
 * bridge's, which asks `serve` (through the forward router) for the
 * plugin's answer. A call that comes from a realm, or from this window
 * itself (the test harness), is the host's own: `dispatch` opens and
 * closes the compound, sets the busy notice, completes the forward and
 * runs the dispatch tail.
 *
 * Every message from a realm passes `checkRealmMessage` and the realm's
 * `RateMeter`; a failure of either, a forward that runs out of time, two
 * unanswered pings, an uncaught error, or a frame that navigates stops the
 * realm (`crash`). Nothing a realm sends can throw into the host: every
 * handler is wrapped and turns an exception into a crash.
 *
 * A plugin the store says may not run now is `blocked`, never crashed: a
 * folder plugin while developer mode is off, a record waiting for the
 * person to review a change, or a folder whose code cannot be read when the
 * plugin starts. A blocked plugin keeps its commands registered, so a
 * caller hears `unavailable` rather than that the command does not exist;
 * it gets no crash record and no toast, and it runs again as soon as the
 * store says it may, without being turned off and on. A folder plugin's
 * files changing reloads it (`plugins-dev-changed`).
 *
 * A realm that has nothing open and has exchanged no message with the host
 * for `idleMs` is unloaded (`idle`) and starts again on its next command;
 * one that starts with Hew is never unloaded that way. A plugin whose
 * manifest lists events (`contributes.events`, with `on_event`) is started
 * by the first of them: while it does not run, the host keeps a listener
 * connection for it, subscribed to those events. A grant that only adds
 * optional permissions is applied to a running realm in place. Any other
 * change of grant stops it, and when a permission was taken back it starts
 * again at once under the new grant, whatever it was installed from. A
 * change of grant never starts a plugin that has crashed or is not running;
 * a crashed one stays crashed until it is turned off and on, updated or
 * reloaded (a folder plugin: until its folder is saved). A restart opens
 * the plugin's windows again; a plugin the change leaves stopped keeps its
 * windows under Hew's notice. A plugin asks for an optional permission with
 * `hew.permissions.request`, which this host answers.
 *
 * A person's click on a plugin's menu item, toolbar button or palette entry
 * comes in through `runAction`, which calls the action's command on one
 * connection of the host's own. A forward from that connection is marked
 * for the realm (`origin: 'user'`) and counts as the person acting in the
 * plugin for as long as it is open. What a window draws of the plugins is
 * published to the contributions store.
 *
 * `hew.ui.*` (toasts, a plugin's windows, the form and web page sheets),
 * `hew.files.*` and `hew.clipboard.*` are this host's to perform for a
 * realm's own calls: each goes to the kernel first, on the realm's
 * connection, and only a `host_capability_missing` answer, which says the
 * params hold and the kernel cannot do it, is replaced by the effect
 * (`uiEffect`, `ioEffect`, `bytesEffect`). A file the person picks is known
 * to the plugin only by a token the realm's own table holds.
 */

import type { ForwardRequestJson } from '../api/dispatchResult'
import { parseDispatch } from '../api/dispatchResult'
import { announceBusy, getBusy, setBusy, subscribeBusy } from '../api/busyState'
import { pumpDocumentId, pumpEvents, registerBroadcastSink, registerEventSink } from '../api/eventPump'
import type { ForwardReplyJson, ForwardRouter } from '../api/forwardRouter'
import {
  abortCompound,
  beginCompound,
  endCompound,
  innermostForward,
  isForwardOpen,
  subscribeCompounds,
  type OpenCompound,
} from '../api/hostCompounds'
import {
  afterAbort,
  afterDispatch,
  afterEnterDispatch,
  watchUnrecordedWrites,
  isEnterFrame,
  beforeDispatch,
  enterRefusedReply,
  frameMethod,
  openingHolds,
  openingSaveReply,
  refreshesAfter,
  refusedFrame,
  completeForwardWith,
  type LiveBridgeDeps,
} from '../api/liveBridge'
import type { Scene } from '../wasm/loader'
import type {
  ActivationReason,
  HostToRealm,
  HostToSurface,
  LocaleMessage,
  RealmToHost,
  SurfaceCloseReason,
  SurfaceToHost,
  ThemeMessage,
  UnitsMessage,
  UnloadReason,
} from '../../../sdk/plugin/src/protocol'
import type { ActionOutcome, PluginToastOptions, ToastShown } from '../preview/pluginUiTypes'
import type { ContributionStore } from './contributionStore'
import { formatForName, isExecutableName, sanitizeSuggestedName, withPdfExtension } from './fileRules'
import { paramsFit } from './paramsFit'
import { MAX_OPEN_FILE_BYTES, MAX_OPEN_FILES, MAX_OPEN_PICK_BYTES, type OpenFilesAnswer, type PluginClipboard, type PluginFiles, type SaveTargetAnswer, type ViewPdfAnswer } from './fileTypes'
import { findAction, hiddenInShop, iconDataUrl, isToolCommand, isWindowCommand, localText, MAX_ICON_BYTES, NO_LANG, pluginName, whenHolds, type PluginLang } from './contributionView'
import { actionFailureText, namedToast } from './errorCopy'
import { cannotRunText, didNotStartText, noWindowInShopText, pdfUnopenedText, reloadLabel, stoppedWorkingText, turnedOffText, updatedBeforeFinishedText } from './hostCoreCopy'
import { errorForLog, toPluginError } from './pluginError'
import { loadPluginLang } from './pluginLangLoad'
import { isLocaleTag, MAX_CATALOG_BYTES, type LocalesDecl, type Messages } from './pluginLocale'
import { blockedLine, cleanText, compareCodePoints, displayName, FOCUS_THEFT_REASON, MAX_BLOCK_REASON_CHARS } from './pluginText'
import { blockKey, blocksChanged, blockShown, newBlocks } from './blockAnnounce'
import { checkBootMessage, checkRealmMessage, checkSurfaceMessage, LIMITS, RateMeter, SURFACE_LIMITS, wellFormed } from './realm/validate'
import type { PluginStorageBackend } from './storageBackend'
import type { GrantDecider, PluginStoreAccess } from './storeAccess'
import { blockOf, needsConsent, type Installed, type Listed, type LocalizableString, type PluginManifest, type WindowContribution, type ActionContribution } from './types'
import type { WhenContext } from './when'
import type { ForwardedKey } from '../keymap/forwarded'

export type { ActionOutcome }

/** Where a plugin stands in this window. */
export type RealmState = 'enabled' | 'activating' | 'activated' | 'crashed' | 'blocked'

/** Why a plugin is `blocked`. The first three come from the store and last
 *  until it says otherwise (`blocked`: the plugin list blocked it); the last
 *  two come from a start that could not read the plugin's code, and the next
 *  start tries again. */
export type BlockReason = 'blocked' | 'needs_developer_mode' | 'needs_review' | 'folder_missing' | 'main_missing'

const STORE_BLOCKS: ReadonlySet<BlockReason> = new Set(['blocked', 'needs_developer_mode', 'needs_review'])

/** What the store says keeps a plugin from running now, or null. */
export function storeBlock(installed: Installed, devMode: boolean): BlockReason | null {
  if (blockOf(installed) !== null) return 'blocked'
  if (installed.source.kind === 'dir' && !devMode) return 'needs_developer_mode'
  if (needsConsent(installed)) return 'needs_review'
  return null
}

/** What a refused read of a plugin's main script means, or null when the
 *  refusal is not one that says the plugin may not run now. Only the
 *  shell's refusal names count, never text a plugin wrote. */
function readBlock(installed: Installed, e: unknown): BlockReason | null {
  const name = toPluginError(e).refusal
  if (name === 'developer_mode_off') return 'needs_developer_mode'
  if (name === 'dev_consent_pending') return 'needs_review'
  if (installed.source.kind !== 'dir') return null
  if (name === 'folder_missing') return 'folder_missing'
  if (name === 'package_path_invalid') return 'main_missing'
  return null
}

/** Either end of a `MessagePort`, as the host uses it. */
export interface PortLike {
  postMessage(message: unknown, transfer?: Transferable[]): void
  onmessage: ((ev: MessageEvent) => void) | null
  /** A message that arrived but could not be read. */
  onmessageerror?: ((ev: MessageEvent) => void) | null
  close(): void
}

/** Console lines a realm may put in the log per second; the rest are
 *  dropped, so a chatty plugin cannot push everything else out of it. */
const CONSOLE_LINES_PER_SECOND = 20

/** Console lines a realm may put in the log in one run of sustained output.
 *  Past it one notice is logged and the plugin's console is not shown again
 *  until it has been quiet for `CONSOLE_QUIET_MS`. Well under the log's 500
 *  lines, so other entries (another plugin's stop, say) survive a flood. */
const CONSOLE_LINES_PER_RUN = 200
const CONSOLE_QUIET_MS = 10_000

/** Bus calls a realm may have waiting in the host: queued and not yet
 *  dispatched, or dispatched and waiting for the document or a nested
 *  command. More is a violation. At least the per-second message limit, so
 *  a burst is stopped by that limit, which names it, first. */
export const MAX_PENDING_BUS = 1_000

/** How the host takes turns with the rest of the page: `now` is a
 *  millisecond clock and `later` runs a function in a later task. */
export interface HostScheduler {
  now(): number
  later(fn: () => void): void
}

/** `later` on a message channel (a task, so input and frames run between
 *  two), falling back to a timer. */
function defaultScheduler(): HostScheduler {
  const now = (): number => performance.now()
  if (typeof MessageChannel === 'undefined') return { now, later: (fn) => void setTimeout(fn, 0) }
  const channel = new MessageChannel()
  const queue: (() => void)[] = []
  channel.port1.onmessage = () => {
    const fn = queue.shift()
    fn?.()
  }
  return {
    now,
    later(fn) {
      queue.push(fn)
      channel.port2.postMessage(null)
    },
  }
}

/** A started realm frame: the control port to its boot script and the realm
 *  port to its Worker. */
export interface RealmChannel {
  control: PortLike
  port: PortLike
  /** Removes the frame, which ends its Worker. */
  remove(): void
}

export type { GrantDecider } from './storeAccess'

/** A plugin window's frame after its handshake: the host's end of the
 *  frame's one port (to its boot script), and the way to remove it. */
export interface SurfaceChannel {
  port: PortLike
  /** Whether the frame is the page's focused element now (false once it
   *  is removed). */
  focused(): boolean
  /** Takes the focus from the frame and gives it back to the page. */
  blur(): void
  /** Removes the frame. Safe to call twice. With `refocus` (R50: the
   *  plugin was stopped for taking the keyboard from the person's typing),
   *  a frame with the focus gives it back to what had it before. */
  remove(refocus?: boolean): void
  /** Calls `fn` each time the keyboard focus enters the frame from Hew's
   *  page, with what the page saw move it (R40, `FocusEntry`). Not called
   *  while the focus stays in the frame. */
  onFocusEnter?(fn: (why: FocusEntry) => void): void
  /** Puts the keyboard focus back on what had it before it entered the
   *  frame, or on Hew's page when that is gone (R40). */
  restoreFocus?(): void
}

/**
 * R40: what Hew's page saw move the keyboard focus into a plugin window.
 * The whole list of reasons a window may keep a focus that came in is:
 *
 *  - `'tab'`: the person's own Tab or Shift+Tab in Hew's page, whose move
 *    went into the frame (not a Tab that moved between Hew's controls, or
 *    one Hew prevented);
 *  - `'host'`: Hew's own code moved it there, in answer to the person (a
 *    sheet closing gives the focus back to the window it was in);
 *  - a pointer press in that window, which the boot script reports up to
 *    `FOCUS_POINTER_MS` before or within `FOCUS_GRACE_MS` after (the host
 *    judges this one: an entry the page saw no reason for is `'page'`);
 *  - the focus was already in that frame, so there is no entry at all.
 *
 * Every other entry is the page's own doing and is undone. `'inert'` is
 * one the frame has undone already: the focus came into it while it was
 * inert (R48), which no act of the person's can do. `'typing'` is such an
 * entry made while a Hew text field or dialog had the keyboard (R50): the
 * host counts those, and the `FOCUS_THEFTS_TO_STOP`th in one run stops the
 * plugin.
 */
export type FocusEntry = 'tab' | 'host' | 'page' | 'inert' | 'typing'

/** R50: a window's focus entries past the input gate, while a Hew text field
 *  or dialog held the keyboard, that stop its plugin, counted in one run. */
export const FOCUS_THEFTS_TO_STOP = 3

export { FOCUS_THEFT_REASON }

/** What a plugin window's frame is made for: whose, which window, and its
 *  title (the manifest's, cleaned), which names the frame. */
export interface SurfaceInfo {
  plugin: string
  window: string
  title: string
}

/** Who closed a plugin window: the person (its close button), the plugin
 *  (`hew.ui.close`), or Hew. */
export type WindowCloseReason = SurfaceCloseReason

/** A plugin window's page, at most (UTF-8 bytes). */
export const MAX_WINDOW_HTML = 4 << 20

/** A plugin window's params, at most, as JSON text. */
export const MAX_WINDOW_PARAMS = 65_536

/** A state the host reports for a plugin: its `RealmState`, or `idle`
 *  (an idle unload) and `unloaded` (any other stop that leaves it on). */
export type ReportedState = RealmState | 'idle' | 'unloaded'

/** One console line as the host hands it on. */
export interface ConsoleLine {
  level: 'log' | 'info' | 'warn' | 'error'
  text: string
  /** Milliseconds since the Unix epoch, when the host took it. */
  at: number
}

/** Why `PluginHost.callCommand` could not give a result. */
export type CallFailure =
  | 'unavailable' // crashed, blocked, not installed, or not enabled
  | 'busy' // the document is held
  | 'not_read_only' // the command's class is not read_only
  | 'failed' // the command threw, timed out, was refused, or returned a bad result

/** What `PluginHost.callCommand` answers. */
export type CallResult<T> = { ok: true; value: T } | { ok: false; why: CallFailure }

/** The least time between two host console lines for one plugin, command
 *  and reason. */
const HOST_CONSOLE_GAP_MS = 10_000
/** The most `hostConsoleAt` keys kept per plugin; the oldest go first. */
const HOST_CONSOLE_KEYS = 500

/** Console lines handed on in one call, at most. */
export const CONSOLE_LINES_PER_CALL = 64

/** The most a plugin keeps in its storage for an unsaved document, held by
 *  the host until the first save: the same 5 MiB as a saved document's. */
export const SESSION_STORAGE_BYTES = 5 << 20

/** What comes beside a toast's text. */
export type ToastOptions = PluginToastOptions

/** One field of a form (`hew.ui.ask`): the kernel checked it, and its
 *  label and placeholder are cleaned. */
export interface AskField {
  id: string
  kind: 'check' | 'text' | 'number' | 'length' | 'select'
  label: string
  default?: unknown
  options?: string[]
  min?: number
  max?: number
  step?: number
  placeholder?: string
}

/** A form for the person, shown under the plugin's name. */
export interface AskRequest {
  plugin: string
  pluginName: string
  title: string
  fields: AskField[]
  /** `[accept, cancel]`, or null for Hew's own. */
  buttons: [string, string] | null
}

export type AskAnswer = { values: Record<string, unknown> } | { cancelled: true }

/** A web page a plugin asks to have opened: `url` is the whole, normalized
 *  address, both the one to show and the one to open. */
export interface OpenUrlRequest {
  plugin: string
  pluginName: string
  url: string
}

/** Hew's two sheets for plugins. An aborted signal closes the sheet; what
 *  it answers afterwards is ignored. Cancel is each sheet's default. */
export interface PluginSheets {
  ask(request: AskRequest, signal: AbortSignal): Promise<AskAnswer>
  /** Resolves true when the person chose to open the page: the sheet itself
   *  opened it, inside that click. */
  openUrl(request: OpenUrlRequest, signal: AbortSignal): Promise<boolean>
}

/** One open plugin window as the window layer draws it. `starting`: no page
 *  yet; `stopped`: the plugin (or this frame) stopped, with Reload;
 *  `blocked`: the plugin may not run now, with why. */
export interface PluginWindowRow {
  plugin: string
  window: string
  pluginName: string
  title: string
  state: 'starting' | 'running' | 'stopped' | 'blocked'
  blocked: BlockReason | null
  /** What a window of a plugin the list blocked says. */
  blockedLine?: string
  /** Why a stopped window's plugin stopped, where its notice says so
   *  (R50); absent otherwise. */
  notice?: string
}

/** What `hew.ui.window.set` asks of a window. `size` and `position` are as
 *  the plugin sent them; the title is cleaned. */
export interface WindowChange {
  size?: 'default' | [number, number]
  position?: 'center' | [number, number]
  title?: string
}

/** What draws the plugins' windows around their frames. */
export interface PluginWindowLayer {
  /** Every open window of every plugin, in the order they opened, after
   *  each change. A window is listed before its frame is asked for. */
  show(windows: PluginWindowRow[]): void
  /** Brings an open window forward. */
  focus(plugin: string, window: string): void
  /** Resizes, moves or retitles an open window. */
  set(plugin: string, window: string, change: WindowChange): void
}

/** Where the host runs: a desktop document window, a web one, or Shop Mode
 *  (a viewer: every grant is cut to reading the model and the view, by the
 *  kernel, and a plugin cannot ask for more). */
export type HostPlatform = 'desktop' | 'web' | 'shop'

export interface HostEnv {
  scene(): Scene | null
  /** The live bridge's deps: the viewport and the app's handlers the
   *  dispatch tail reaches. */
  bridge: LiveBridgeDeps
  platform: HostPlatform
  store: PluginStoreAccess
  storage: PluginStorageBackend
  /** `plugin_grant_json` from the kernel module. `viewer` cuts the grant
   *  to what a viewer may do; the host passes it on Shop. */
  grantJson(id: string, document: string, namesJson: string, viewer: boolean): string
  /** Asks the person whether plugin `id` may have the optional permissions
   *  `add` (`hew.permissions.request`). Absent where nobody can be asked:
   *  every request is then refused `request_declined`. */
  grants?: GrantDecider
  /** Creates a realm frame and starts its Worker on `main`. Rejects when
   *  the frame never answers. */
  openRealm(main: ArrayBuffer, onNavigate: () => void): Promise<RealmChannel>
  /** Creates a plugin window's frame, shown where the person can use it,
   *  and completes its handshake. `onLoadAgain` is called if the frame
   *  loads a second document. Rejects when the frame never answers.
   *  Absent where plugin windows cannot be shown: every window then fails
   *  to start. */
  openSurface?(info: SurfaceInfo, onLoadAgain: () => void): Promise<SurfaceChannel>
  /** The length format, precision and `Intl` locale a plugin window is
   *  told; metres and the locale when absent. */
  units?(): Omit<UnitsMessage, 't'>
  /** The public theme tokens (`--hew-*`) with their values now. */
  themeTokens?(): Record<string, string>
  /** The page runs on a Mac (`surfaceKeyPlatform`); not when absent. */
  isMac?: boolean
  /** Hands a key pressed in a plugin window that has the focus to the
   *  keymap (`dispatchForwardedKey`), with whether Undo, Redo and the
   *  Scene writes may run: the plugin's grant holds `model.write`, read at
   *  this key. Absent where there is no keymap: such keys are dropped. */
  forwardKey?(key: ForwardedKey, options: { allowHistory: boolean; nothingFocused?: boolean }): void
  /** Told each time it changes whether a text field of a plugin window has
   *  the keyboard: the frame has the focus and its page reports an editable
   *  element. False again however that ends, the window's removal too. */
  onSurfaceFieldFocus?(focused: boolean): void
  /** The same, for a control of a plugin window that is not a text field (a
   *  button, a list, a checkbox): the native menu's Delete and Cut are
   *  disabled while one has the keyboard (R55). */
  onSurfaceControlFocus?(focused: boolean): void
  toast(message: string, options?: ToastOptions): void | ToastShown
  /** Web Locks across this origin's windows; absent: the browser's own, if
   *  it has them. */
  locks?: { request<T>(name: string, fn: () => Promise<T>): Promise<T> } | null
  /** Resolves when the plugins may first be read. Absent: at once. */
  ready?: Promise<unknown>
  /** A plugin called `hew.ui.sheet.refresh` for one of the sheets its
   *  manifest declares (`sheet` is the manifest's own id): Shop Mode's list
   *  store asks that list's rows again. Absent where nothing draws lists
   *  (the editor): the call still answers `{}`. */
  onSheetRefresh?(plugin: string, sheet: string): void
  /** The form and web page sheets. Absent where there are none: `hew.ui.ask`
   *  and `hew.ui.open_url` then keep the kernel's refusal. */
  sheets?: PluginSheets
  windowLayer?: PluginWindowLayer
  /** The tier's gate (CB-RULINGS R43, R45): whether plugin windows may
   *  open here now (`windowsGate.ts`), and the words a plugin is told when
   *  they may not. While they may not, `hew.ui.open` is refused
   *  `host_capability_missing` and `ui.open:` actions are hidden, as in
   *  Shop Mode. Absent, windows are never refused for the tier. */
  windowGate?: { pluginWindows(): boolean; refusal: string }
  /** The file panels, reads and writes behind `hew.files.*`. Absent where
   *  there are none: the calls then keep the kernel's refusal. */
  files?: PluginFiles
  /** The clipboard behind `hew.clipboard.*`; absent, the same. */
  clipboard?: PluginClipboard
  /** Calls `listener` each time what `units` answers may have changed (the
   *  Units setting, the language); returns the way to stop. */
  onUnitsChange?(listener: () => void): () => void
  /** The same for `theme` and `themeTokens`. */
  onThemeChange?(listener: () => void): () => void
  log(level: 'info' | 'warn' | 'error', message: string): void
  /** A plugin's state changed in this window (`enabled`, `activating`,
   *  `activated`, `crashed`, `blocked`, `idle`, `unloaded`), with why.
   *  Fire and forget: the host never waits for it, and what it throws is
   *  swallowed. A promise it returns that rejects (the shell refused the
   *  report) means the state was not taken: the host sends it again with
   *  its next report of that state, and tries a stop (`crashed`,
   *  `blocked`) once more by itself after `reportRetryMs`. */
  report?(id: string, state: ReportedState, reason: string | null): unknown
  /** A plugin's console lines since the last call, at most one call a
   *  second per plugin and 64 lines a call. Fire and forget, as `report`. */
  console?(id: string, lines: ConsoleLine[]): void
  /** A command of plugin `id` failed (it threw, rejected, or answered with
   *  what cannot be sent): `count` is how many have since this host was
   *  made. Fire and forget, as `report`. */
  failures?(id: string, count: number): void
  /** Hew's language: the app's active locale. */
  locale(): string
  /** The `when` context of this window now, for checking an action that
   *  waited for its plugin to start. Absent: the context of its click. */
  whenContext?(): WhenContext
  /** Calls `listener` each time `locale` answers something else; returns
   *  the way to stop. */
  onLocaleChange?(listener: () => void): () => void
  theme(): 'light' | 'dark'
  /** Where the host publishes what a window draws of the plugins: on each
   *  sync, state change and icon read, and empty when it is disposed. */
  contributions?: ContributionStore
  /** Drops what Hew keeps about the UI of plugins that are not in
   *  `present`: every id of a listing that was read, disabled and
   *  unreadable ones included. */
  sweepUiState?(present: ReadonlySet<string>): void
}

/** What a plugin window is told of the keys of the platform it runs on
 *  (R12): whether command chords go through a native menu, which only the
 *  macOS desktop editor has, and which modifier is the command key. */
export function surfaceKeyPlatform(platform: HostPlatform, isMac: boolean): { native_menu_chords: boolean; command_key: 'meta' | 'ctrl' } {
  return { native_menu_chords: isMac && platform === 'desktop', command_key: isMac ? 'meta' : 'ctrl' }
}

/** Keys a plugin's windows may hand to the keymap in any rolling second,
 *  all its windows together; the rest are dropped. */
export const FORWARDED_KEYS_PER_SECOND = 30

/** R40: a window keeps the keyboard focus it was given by the person's
 *  pointer press in it, reported up to this long before the focus came in
 *  or within the grace period after; otherwise (and without a Tab in Hew's
 *  page) the focus goes back once the grace period is over. */
export const FOCUS_POINTER_MS = 1_000
export const FOCUS_GRACE_MS = 150

/** Toasts a plugin may show in any `TOAST_WINDOW_MS`; a text it already
 *  had shown in that time is not shown again. */
export const TOASTS_PER_WINDOW = 5
export const TOAST_WINDOW_MS = 10_000

/** The longest address `hew.ui.open_url` takes, in characters. */
export const MAX_URL_CHARS = 2_048

/** The caps of the kernel's `hew.ui.*` texts, which cleaning keeps. */
const MAX_TOAST_CHARS = 200
const MAX_LABEL_CHARS = 64
const MAX_BUTTON_CHARS = 32
const MAX_WINDOW_TITLE_CHARS = 128

/** The calls this host performs for a realm. */
const UI_METHODS: ReadonlySet<string> = new Set([
  'hew.ui.toast',
  'hew.ui.open',
  'hew.ui.close',
  'hew.ui.window.set',
  'hew.ui.window.focus',
  'hew.ui.ask',
  'hew.ui.open_url',
  // A host call that is not a `hew.ui` one, answered the same way (D40).
  'hew.i18n.set_locale',
  // Shop Mode's lists (D48): answered here, in every window.
  'hew.ui.sheet.refresh',
])

const UI_NOT_IN_SHOP: Readonly<Record<string, string>> = {
  'hew.ui.open': 'Plugin windows cannot open in Shop Mode.',
  'hew.ui.close': 'Shop Mode has no plugin windows.',
  'hew.ui.window.set': 'Shop Mode has no plugin windows.',
  'hew.ui.window.focus': 'Shop Mode has no plugin windows.',
  'hew.ui.open_url': 'Plugins cannot open web pages in Shop Mode.',
}

/** A reply frame's id when the kernel refused it for want of a host, else
 *  null. */
function wantsHost(reply: string): { id: unknown } | null {
  try {
    const parsed = JSON.parse(reply) as { id?: unknown; error?: { data?: { refusal?: unknown } } }
    return parsed.error?.data?.refusal === 'host_capability_missing' ? { id: parsed.id } : null
  } catch {
    return null
  }
}

/** Whether `text` is at most `max` characters, counted as the kernel counts
 *  them: code points, not UTF-16 units. */
function withinChars(text: string, max: number): boolean {
  if (text.length <= max) return true
  if (text.length > 2 * max) return false
  let count = 0
  for (const _ of text) count++
  return count <= max
}

/** Any control character or whitespace: the URL parser would drop or
 *  encode it, so the text the plugin gave is not the address opened. */
const URL_HIDDEN = /[\p{Cc}\s]/u

/**
 * The address to open, as the URL parser writes it, or why it is refused
 * (CB-RULINGS R39). In order: text that does not parse, holds a control
 * character or whitespace, or names a scheme other than http and https;
 * then a user name or password, which can make an address read as another
 * host's (`https://www.paypal.com@evil.example/`), all refused as a bad
 * scheme; then the length. Loopback and private hosts are taken.
 */
function webAddress(text: string): { url: string } | { refusal: 'url_scheme_refused' | 'url_too_long' } {
  let url: URL
  try {
    url = new URL(text)
  } catch {
    return { refusal: 'url_scheme_refused' }
  }
  if (URL_HIDDEN.test(text) || (url.protocol !== 'http:' && url.protocol !== 'https:')) return { refusal: 'url_scheme_refused' }
  if (url.username !== '' || url.password !== '') return { refusal: 'url_scheme_refused' }
  if (text.length > MAX_URL_CHARS || url.href.length > MAX_URL_CHARS) return { refusal: 'url_too_long' }
  return { url: url.href }
}

const URL_REFUSALS = {
  url_scheme_refused: 'Only http and https addresses with no user name, password, spaces or control characters can be opened.',
  url_too_long: `The address is longer than ${MAX_URL_CHARS} characters.`,
} as const

/** The calls of `hew.files.*` and `hew.clipboard.*` that arrive as plain
 *  bus frames. The other two carry bytes (`BYTES_COMMANDS`). */
const IO_METHODS: ReadonlySet<string> = new Set(['hew.files.save_target', 'hew.files.open', 'hew.clipboard.read_text'])

/** What a PDF starts with. */
const PDF_MAGIC: readonly number[] = [0x25, 0x50, 0x44, 0x46, 0x2d]

/** How long a save token is good for. */
export const SAVE_TOKEN_MS = 5 * 60_000

/** The longest format label a panel is given. */
const MAX_FORMAT_LABEL_CHARS = 64

const IO_REFUSALS: Readonly<Record<string, string>> = {
  files_format_unknown: "Name formats that the plugin's manifest declares for this.",
  files_extension_refused: 'That kind of file is not one of the named formats, or is one the system may run.',
  files_too_many: `A plugin may open at most ${MAX_OPEN_FILES} files at once.`,
  files_too_large: 'A plugin may open files of at most 64 MiB each and 128 MiB together.',
  files_quota_exceeded: 'The plugin has too much data waiting to be handled. Try again when its earlier calls are done.',
  files_read_failed: 'A picked file could not be read.',
  files_token_invalid: 'This save token is unknown, used or too old. Ask where to save again.',
  save_failed: 'The file could not be saved.',
  request_pending: 'This plugin already has a file dialog open.',
  clipboard_too_large: 'The clipboard text is over 1 MiB.',
  clipboard_unavailable: 'The clipboard could not be used.',
}

/** A save token's random part. */
function newToken(): string {
  return Array.from(crypto.getRandomValues(new Uint8Array(16)), (b) => b.toString(16).padStart(2, '0')).join('')
}

/** The last part of a path, whatever the separator. */
const baseName = (path: string): string => path.split(/[/\\]/).pop() ?? ''

const NO_ACTIVATION_FILES = 'A plugin can open a file dialog only right after you act in it, for example by choosing one of its menu items.'
/** `hew.files.view_pdf` on the desktop when the file was saved but no
 *  program could open it. */
const PDF_UNOPENED = 'The PDF was saved, but no program could open it.'
const NO_ACTIVATION_BROWSER = 'The browser shows a file dialog only right after a click, and that click was too long ago. Ask again after the person acts in the plugin.'
const NO_ACTIVATION_CLIPBOARD = 'A plugin can read the clipboard only right after you act in it, for example by choosing one of its menu items.'

const NO_ACTIVATION_URL = 'A plugin can open a web page only right after you act in it, for example by choosing one of its menu items.'

/** Clipboard text a native Paste hands a plugin window's text field, at
 *  most (UTF-8 bytes); longer text hands over nothing. */
export const MAX_EDIT_PASTE_BYTES = 1 << 20

/** The native Edit menu commands a focused plugin window's text field
 *  takes (R11), by command id, with what its boot script is told. */
const SURFACE_EDITS: ReadonlyMap<string, 'cut' | 'copy' | 'paste' | 'select_all' | 'delete' | 'undo' | 'redo'> = new Map([
  ['edit-cut', 'cut'],
  ['edit-copy', 'copy'],
  ['edit-paste', 'paste'],
  ['edit-paste-in-place', 'paste'],
  ['edit-select-all', 'select_all'],
  ['edit-delete', 'delete'],
  ['undo', 'undo'],
  ['redo', 'redo'],
] as const)

/** Select None, a pinned native accelerator (⇧⌘A, `keymap/nativeMenu.ts`)
 *  with nothing to do in a text field: dropped while a plugin window has
 *  the focus, field or not, as Select All is. */
const SURFACE_SELECT_NONE = 'edit-select-none'

/** Native Edit commands with no text-field analog that Hew's own text
 *  fields drop (`App.tsx`): dropped while a plugin window's text field has
 *  the focus. They carry whatever chord the person gives them. */
const SURFACE_FIELD_DROPS: ReadonlySet<string> = new Set(['edit-invert-selection', 'edit-paste-independent', 'edit-paste-linked'])

/** Timings, shortened by tests. */
export interface HostTimings {
  pingMs: number
  /** The start timeout, used twice: for what comes before the realm frame
   *  (the document id on the desktop, and the moment the document lets the
   *  plugin's connection say hello), and from hello to the realm's
   *  acknowledgement. */
  startMs: number
  /** How long a write waits for others to join it. */
  storageDebounceMs: number
  /** The most main-thread time one turn at a realm's messages takes before
   *  the host yields to the page. */
  sliceMs: number
  /** A realm with nothing open and no message either way (pongs aside) for
   *  this long is unloaded. Checked on each ping. */
  idleMs: number
  /** How long an idle unload waits for the realm's storage writes and its
   *  `unloaded`. */
  drainMs: number
  /** How long a person's act in a plugin's own UI lets it ask for a
   *  permission (once). */
  activationMs: number
  /** How long a plugin is refused `request_declined` after a no. */
  declineMs: number
  /** The longest a permission request, a sheet or a file panel waits for
   *  the person. Also all the time one forward's clock may stand stopped
   *  for such waits, added together. */
  decisionMs: number
  /** The least time between two starts of one plugin by an event, and the
   *  most it grows to after starts that failed (it doubles each time). */
  eventStartMs: number
  eventStartMaxMs: number
  /** How long after a refused report of a stop (`crashed`, `blocked`) the
   *  host tries it once more. */
  reportRetryMs: number
}

export const DEFAULT_TIMINGS: HostTimings = {
  pingMs: 2_000,
  startMs: 10_000,
  storageDebounceMs: 250,
  sliceMs: 8,
  idleMs: 10 * 60_000,
  drainMs: 2_000,
  activationMs: 5_000,
  declineMs: 60_000,
  decisionMs: 5 * 60_000,
  eventStartMs: 10_000,
  eventStartMaxMs: 5 * 60_000,
  reportRetryMs: 10_000,
}

/** Event frames kept for a plugin while it starts (the oldest go first). */
export const MAX_HELD_EVENTS = 64

/** The document id the kernel gives a document when the shell names none:
 *  always on the web. */
const KERNEL_DEFAULT_DOCUMENT = 'doc_1'

/**
 * How long, and how many of, the forwards that ended are remembered, with
 * how each ended: answered by the realm, or given up by the host
 * (cancelled, or ended under a nested command). A reply to a forward
 * remembered as answered is a second answer, a violation. Every other
 * reply to a forward the realm was issued and that is no longer open is
 * late and dropped quietly: one remembered as given up, and one no longer
 * remembered at all, since a forgotten one could have been either and a
 * late answer must never stop a healthy plugin. Only a second answer that
 * comes within the memory is caught, and the memory is bounded: entries go
 * after five minutes (the SDK never answers twice, and a late answer is one
 * already on its way when the host gave up, seconds at worst), and past
 * 4,096 entries the oldest goes first, which needs more than 13 forwards
 * ending every second for five minutes.
 */
const ENDED_MS = 5 * 60_000
const ENDED_MAX = 4_096

/** Package bytes one file request may carry, and one realm may have read
 *  for it in any rolling second. A package entry is at most 32 MiB, so one
 *  request always fits the largest file. Requests are served one at a time
 *  per realm, its windows' requests in the same line and counted in the
 *  same second, so the page never holds more than one request's bytes for
 *  a plugin, plus the file being read. */
export const FILES_BYTES_PER_REQUEST = 64 << 20
export const FILES_BYTES_PER_SECOND = 128 << 20


/** The refusal a bus call gets when the forward it names has ended. */
export const FORWARD_ENDED = 'forward_ended'

/** The commands a realm sends with bytes beside them (`bus_bytes`), and
 *  the most each may carry: a write's content, clipboard text as UTF-8. */
export const BYTES_COMMANDS: Readonly<Record<string, { maxBytes: number; refusal: string; explanation: string }>> = {
  'hew.files.write': { maxBytes: 64 << 20, refusal: 'files_too_large', explanation: 'A plugin may write at most 64 MiB to a file at once.' },
  'hew.files.view_pdf': { maxBytes: 64 << 20, refusal: 'files_too_large', explanation: 'A plugin may hand over a PDF of at most 64 MiB.' },
  'hew.clipboard.write_text': { maxBytes: 1 << 20, refusal: 'clipboard_too_large', explanation: 'A plugin may put at most 1 MiB of text on the clipboard.' },
}

/** The bytes a plugin's realm may have in calls not yet answered. */
export const OUTSTANDING_BYTES = 256 << 20

/** What is wrong with the frame of a `bus_bytes` message, for the log, or
 *  null when it is a request (with an id) for one of `BYTES_COMMANDS`.
 *  Parses the frame, which the validator holds to 64 KiB. */
export function bytesFrameFault(frame: string): string | null {
  let request: unknown
  try {
    request = JSON.parse(frame)
  } catch {
    return 'a byte frame that is not JSON'
  }
  if (typeof request !== 'object' || request === null || Array.isArray(request)) return 'a byte frame that is not a request'
  const { id, method } = request as { id?: unknown; method?: unknown }
  if (typeof method !== 'string' || !Object.prototype.hasOwnProperty.call(BYTES_COMMANDS, method)) {
    return `bytes for ${typeof method === 'string' ? method.slice(0, 64) : 'no method'}, which takes none`
  }
  if (typeof id !== 'string' && typeof id !== 'number') return 'bytes with a notification, which has no answer'
  return null
}

/** The preview kernel's `Scene.note_plugin_state` (`kernelExports` in
 *  preview-features.json): absent from a production kernel's `Scene`, so
 *  reached through this shape, never through the production type. */
interface PluginStateScene {
  note_plugin_state?: (id: string, state: string, detail?: string) => void
  api_connection_set_grant?: (conn: number, grant: string) => void
  api_connection_begin_read_scope?: (conn: number) => void
  api_connection_end_read_scope?: (conn: number) => void
}

/** The preview kernel's `Scene.note_ui_event`: a plugin window's event,
 *  for that plugin alone. */
interface UiEventScene {
  note_ui_event?: (plugin: string, event: string, window: string, reason?: string) => void
}

/** Reports a plugin's state to the kernel (`plugin_state` events); a kernel
 *  without the method has nobody to report it to. */
function notePluginState(scene: Scene, id: string, state: 'loaded' | 'crashed' | 'unloaded' | 'grant_changed', detail?: string): void {
  const note = (scene as unknown as PluginStateScene).note_plugin_state
  if (typeof note === 'function') note.call(scene, id, state, detail)
}

/** The preview kernel's `Scene.api_connection_set_grant`: replaces a
 *  plugin connection's grant in place. Throws when the kernel has none. */
function setConnectionGrant(scene: Scene, conn: number, grant: string): void {
  const set = (scene as unknown as PluginStateScene).api_connection_set_grant
  if (typeof set !== 'function') throw new Error('this kernel cannot change a grant in place')
  set.call(scene, conn, grant)
}

/** The preview kernel's `Scene.api_connection_begin_read_scope` or
 *  `api_connection_end_read_scope`: opens or closes a read scope on a
 *  plugin connection. Throws when the kernel has none. */
function setReadScope(scene: Scene, conn: number, open: boolean): void {
  const s = scene as unknown as PluginStateScene
  const method = open ? s.api_connection_begin_read_scope : s.api_connection_end_read_scope
  if (typeof method !== 'function') throw new Error('this kernel has no read scope')
  method.call(scene, conn)
}

/** A start that could not go on for a reason that is not the plugin's: it
 *  is answered `unavailable` and the plugin stays enabled. `why`: the
 *  document was replaced meanwhile, another command held it past the start
 *  timeout, or anything else. */
class NotStarted extends Error {
  constructor(
    message: string,
    readonly why: 'document' | 'held' | 'other' = 'other',
  ) {
    super(message)
  }
}

/** An action clicked while its plugin was starting. */
interface QueuedClick {
  action: string
  when: WhenContext
}

/** The click that began a plugin's start, until it ends. `quiet`: the person
 *  was told of the failed start already, or has nothing to be told. */
interface StartingClick {
  done: Promise<void>
  quiet: boolean
}

/** A start overtaken by a teardown. */
class Stale extends Error {}

/** A start the store does not allow now: the plugin is blocked, not
 *  stopped. */
class Blocked extends Error {
  constructor(readonly reason: BlockReason) {
    super(reason)
  }
}

/** The longest a plugin command may run: the kernel's
 *  `MAX_PLUGIN_TIMEOUT_MS` (crates/api/src/registry.rs), which clamps a
 *  declared `timeout_ms` to it and gives it to a command that declares
 *  none. A test reads the Rust constant and fails when the two drift. */
export const MAX_FORWARD_TIMEOUT_MS = 50_000

/** A forward's time limit: the command's own, clamped to 1 s ..
 *  `MAX_FORWARD_TIMEOUT_MS`; that ceiling when it gives none that makes
 *  sense (the kernel always fills one in). */
export function forwardTimeoutMs(declared: unknown): number {
  if (typeof declared !== 'number' || !Number.isFinite(declared) || declared <= 0) return MAX_FORWARD_TIMEOUT_MS
  return Math.min(MAX_FORWARD_TIMEOUT_MS, Math.max(1_000, Math.round(declared)))
}

/** A command as a manifest declares it, as far as handing a call on goes. */
interface DeclaredCommand {
  id?: unknown
  class?: unknown
  timeout_ms?: number
  params?: unknown
}

/** A manifest's defaults for a command that names no params or limit. */
const NO_PARAMS = { type: 'object', properties: {}, additionalProperties: false }
const DEFAULT_COMMAND_MS = 50_000

const REFUSAL_NAME = /^[a-z][a-z0-9_]{0,63}$/
const REALM_FAILURES = new Set(['crashed', 'no_handler'])

/** A realm's `forward_reply` text as a reply, or null when it is not one. */
export function readForwardReply(text: string): ForwardReplyJson | null {
  let parsed: unknown
  try {
    parsed = JSON.parse(text)
  } catch {
    return null
  }
  if (typeof parsed !== 'object' || parsed === null || Array.isArray(parsed)) return null
  const keys = Object.keys(parsed)
  if (keys.length !== 1) return null
  const r = parsed as Record<string, unknown>
  if (keys[0] === 'ok') return { ok: r.ok }
  if (keys[0] === 'failed') return typeof r.failed === 'string' && REALM_FAILURES.has(r.failed) ? ({ failed: r.failed } as ForwardReplyJson) : null
  if (keys[0] !== 'refusal') return null
  const refusal = r.refusal
  if (typeof refusal !== 'object' || refusal === null || Array.isArray(refusal)) return null
  const f = refusal as Record<string, unknown>
  if (Object.keys(f).some((k) => k !== 'name' && k !== 'explanation' && k !== 'detail')) return null
  if (typeof f.name !== 'string' || !REFUSAL_NAME.test(f.name)) return null
  if (typeof f.explanation !== 'string' || f.explanation.length > 2_000) return null
  return { refusal: { name: f.name, explanation: f.explanation, detail: f.detail ?? null } }
}

/** A path inside a plugin package, or null: relative, forward slashes, no
 *  `..`, no empty or dot segments. The store checks again. */
export function packagePath(path: string): string | null {
  if (path.length === 0 || path.length > LIMITS.pathChars) return null
  if (/[\\:\u0000-\u001f]/.test(path) || path.startsWith('/')) return null
  const segments = path.split('/')
  if (segments.some((s) => s === '' || s === '.' || s === '..')) return null
  return path
}

const replySucceeded = (reply: string): boolean => {
  try {
    return (JSON.parse(reply) as { error?: unknown }).error === undefined
  } catch {
    return false
  }
}

const refusedBusy = (reply: string): boolean => {
  try {
    const data = (JSON.parse(reply) as { error?: { data?: { refusal?: unknown } } }).error?.data
    return data?.refusal === 'document_busy'
  } catch {
    return false
  }
}

/**
 * The answer to a bus call that names a forward that has ended (answered,
 * cancelled, out of time, or ended under a nested command): `-32000`
 * `forward_ended`, nothing run. Undefined for a notification.
 */
export function forwardEndedReply(frame: string): string | undefined {
  const method = frameMethod(frame)?.slice(0, 256) ?? ''
  return refusedFrame(
    frame,
    method,
    FORWARD_ENDED,
    'The command this call was made for has already ended, so the call was not run.',
    {},
  )
}

interface OpenForward {
  fwd: ForwardRequestJson
  settle(reply: ForwardReplyJson): void
  /** Stops and restarts the forward's clock while the person is asked
   *  something. Nested pauses count, and all of a forward's pauses draw on
   *  one budget of `decisionMs`: once it is spent the clock runs, whatever
   *  is still on the screen. */
  pause(): void
  resume(): void
  /** What to close when the host gives the forward up (cancelled, or out
   *  of time): the questions asked in it. */
  givingUp: Set<() => void>
  /** A person's click started it (`runAction`): the plugin counts as acted
   *  in while it is open. */
  activated: boolean
  /** The realms whose open forwards led to this one. */
  chain: ReadonlySet<LiveRealm>
  /** What its activation was already used for, of what it allows once
   *  (`takeActivationOnce`). */
  spent: Set<OncePerAct>
}

/** What one act of the person allows once, not for as long as the command
 *  it started runs: a clipboard read (CB-RULINGS R42), and a save target
 *  where no dialog is shown (R44). */
type OncePerAct = 'clipboard' | 'download'

interface LiveRealm {
  channel: RealmChannel
  conn: number
  /** The document its grant is bound to, and the grant: the JSON the
   *  kernel built and the names it was built from, as `grantNames` keys
   *  them. */
  document: string
  grant: string
  names: string
  /** When a message last went either way (pongs and pings aside). */
  lastActivity: number
  /** Set while an idle unload waits for the realm: resolved by the
   *  teardown that ends it. */
  unloading: { done: Promise<void>; resolve(): void } | null
  /** Permission requests waiting for the person. */
  requests: number
  meter: RateMeter
  /** The buffers it sent (`bus_bytes`), over any rolling second. */
  bytesMeter: RateMeter
  /** The bytes of its `bus_bytes` calls not yet answered, at most
   *  `OUTSTANDING_BYTES`. A new realm starts with none. */
  outstanding: number
  /** The save tokens given to this realm and not yet used, by token. They
   *  go with the realm. */
  saveTokens: Map<string, SaveToken>
  /** The realm acknowledged hello. */
  ready: boolean
  nextForward: number
  forwards: Map<number, OpenForward>
  /** Open forwards by class, and whether the read scope is held on
   *  `conn`: held while a read-only forward is open and no mutating one
   *  is (`syncReadScope`). */
  openReadOnly: number
  openMutating: number
  scopeHeld: boolean
  /** Forwards that ended, with when and how, oldest first, bounded by
   *  `ENDED_MS` and `ENDED_MAX`. */
  ended: Map<number, { at: number; answered: boolean }>
  storageIds: Set<number>
  fileIds: Set<number>
  /** File requests are served one at a time, in order. */
  files: Promise<void>
  /** Package bytes read for file requests, with when, oldest first. */
  fileReads: { at: number; bytes: number }[]
  /** Messages checked and counted on arrival, handled in order by
   *  `drain` in slices. */
  inbox: RealmToHost[]
  inboxHead: number
  /** Bus calls in the inbox (`bus` and `bus_bytes`). */
  queuedBus: number
  draining: boolean
  /** Bus calls dispatched and not yet answered (waiting for the document
   *  or a nested command). */
  waiting: number
  pingN: number
  unanswered: number
  timers: ReturnType<typeof setInterval>[]
  consoleWindow: number
  consoleLines: number
  /** Lines logged in the current run of output, when the last line came,
   *  and whether the run went over its budget. */
  consoleRun: number
  consoleLast: number
  consoleMuted: boolean
  /** Set while starting: called on hello_ack, and when the realm goes. */
  onReady?: () => void
  onGone?: () => void
}

/** Where a save token writes. `epoch` is the count of document changes
 *  when it was asked for: a token does not outlive the document. */
interface SaveToken {
  target: unknown
  epoch: number
  expires: number
}

/** The line file requests wait in, and what was read for them: a realm's,
 *  which its windows share. */
interface FileServing {
  /** Requests are served one at a time, in order. */
  files: Promise<void>
  /** Package bytes read for file requests, with when, oldest first. */
  fileReads: { at: number; bytes: number }[]
}

/** A plugin window's started frame. */
interface LiveSurface {
  /** Its file requests open, by its own ids; they are served in its
   *  realm's line (`FileServing`). */
  fileIds: Set<number>
  /** The host's number for it, never reused. */
  number: number
  channel: SurfaceChannel
  /** The realm and teardown count it was started under. */
  realm: LiveRealm
  gen: number
  meter: RateMeter
  /** It said `ready`, or `start_failed`. */
  ready: boolean
  failed: boolean
  /** Removed (closed), or left under the notice of a plugin that stopped. */
  closed: boolean
  stopped: boolean
  /** Its last report of focus. */
  editable: boolean
  /** A control of its page has the focus, a checkbox or a `select` too. */
  control: boolean
  /** When its last pointer press was reported (R40). */
  lastPointer: number
  /** The check of a focus that came in with no reason yet (R40). */
  focusCheck: ReturnType<typeof setTimeout> | null
  /** When the last R48 line about this window was written: a page that
   *  keeps trying gets one a second. */
  inertWarnedAt: number
  pingN: number
  unanswered: number
  timers: ReturnType<typeof setTimeout>[]
}

/** One of a plugin's open windows (one per window id). It outlives the
 *  plugin's realm: a reload gives it a new frame with the params it kept. */
interface OpenWindow {
  id: string
  /** JSON text. */
  params: string
  surface: LiveSurface | null
  /** Set while a frame is being started for it; a start whose token is no
   *  longer here has been overtaken (the window closed, or the frame was
   *  replaced) and stops. */
  starting: object | null
  /** It has no frame and none is coming: its plugin stopped. */
  halted: boolean
  /** The title the plugin set (cleaned), or null for the manifest's. */
  title: string | null
  /** Its place among all open windows, in the order they opened. */
  order: number
}

interface Tracked {
  id: string
  version: string
  name: string
  installed: Installed
  manifest: PluginManifest
  /** Version and grant, to tell a change from a repeat notice. */
  key: string
  /** It was running when its folder changed under it: when the folder's
   *  version changed (the store says so first, the reload comes after), or
   *  when a review mark stopped it (the person may undo the change, which
   *  clears the mark). The reload, or the mark clearing, starts it again.
   *  Any other stop forgets it. */
  resume: boolean
  state: RealmState
  /** Why it is `blocked`; null in every other state. */
  blocked: BlockReason | null
  realm: LiveRealm | null
  activation: Promise<LiveRealm | null> | null
  /** The stamps of the forwards waiting for the activation: a compound
   *  one of them holds lets the plugin's connection say hello inside it. */
  joiners: Set<number>
  /** Bumped by every teardown: a stale async step checks it and stops. */
  gen: number
  /** Set while the package that replaces this record waits for the calls
   *  running in its realm: new calls wait for `done`, resolved once the
   *  record is replaced, removed or kept after all. */
  retiring: { realm: LiveRealm; done: Promise<void>; resolve(): void } | null
  /** A call outlived its limit while the realm was retiring. */
  drainExpired: boolean
  /** Event frames for the plugin that came while it was not ready for
   *  them (from its listener, or on its own connection while it started),
   *  oldest first, at most `MAX_HELD_EVENTS`; delivered when it is. */
  held: string[]
  /** Frames dropped from `held` for room, logged once per start. */
  heldDropped: number
  /** The listener connection kept while the plugin does not run, when its
   *  manifest lists events. */
  listener: Listener | null
  /** Set while a listener is being opened (before `listener` is, while the
   *  desktop document has no id yet): one opening at a time. Cleared, which
   *  stops that opening, by `closeListener` and so by every teardown but
   *  the end of an idle unload, which keeps it. */
  listenerOpening: object | null
  /** The connection of a realm unloaded for idleness, kept open (and so
   *  subscribed) after the realm went because nothing had taken its events
   *  over yet: the listener was still opening (the document was held). It
   *  closes in the step the listener subscribes, or a new realm's
   *  connection does, or at any other teardown. */
  bridge: number | null
  /** Starts by an event: when the next may come, and how far apart. */
  eventStarts: { nextAt: number; gapMs: number; timer: ReturnType<typeof setTimeout> | null }
  /** Storage writes not yet handed to the store, by scope, document id
   *  and key (`slotOf`); `null` deletes. */
  writes: Map<string, PendingWrite>
  writeTimer: ReturnType<typeof setTimeout> | null
  /** Every batch handed to the store, in order: the next one starts after
   *  it, and a read that must see them waits for it. Never rejects. */
  flushed: Promise<void>
  /** Document storage carried from an unsaved document to the id its
   *  first save gave it, whose write failed: by document id, then key.
   *  Reads see it; the plugin's next write tries it again. */
  unmigrated: Map<string, Map<string, string>>
  /** The state last reported, with its reason; null when none was, or
   *  the last one was refused. */
  reported: string | null
  /** Which report call `reported` came from: a refusal of an earlier
   *  call of the same state and reason leaves a later one's mark. */
  reportedBy: number
  /** The one later try of a refused report of a stop. */
  reportRetry: ReturnType<typeof setTimeout> | null
  /** Ends the permission request this plugin has open, when it has one:
   *  called when its realm goes, so the next realm is not refused
   *  `request_pending` for a question nobody can answer it. */
  closeRequest?: () => void
  /** Its actions' icons read so far, as `data:` URLs by package path. */
  icons: ReadonlyMap<string, string>
  /** Which read of the icons is the newest: an older one stops. */
  iconRead: number
  /** Console lines not yet handed on, and the timer that hands them on. */
  consoleOut: ConsoleLine[]
  consoleTimer: ReturnType<typeof setTimeout> | null
  /** When the host last wrote a line about a command call, by command and
   *  reason: one line each per `HOST_CONSOLE_GAP_MS`. */
  hostConsoleAt: Map<string, number>
}

/** A write not yet handed to the store. `doc` is the document id for
 *  document scope (null for plugin scope); `carried` marks data carried
 *  over from an unsaved document at its first save. */
interface PendingWrite {
  scope: 'plugin' | 'document'
  doc: string | null
  key: string
  value: string | null
  waiters: ((error: string | null) => void)[]
  carried: boolean
}

const slotOf = (scope: 'plugin' | 'document', doc: string | null, key: string): string => JSON.stringify([scope, doc, key])

/** A document id as the `.hew` manifest writes it: a lowercase UUID. */
const DOCUMENT_ID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/

/** The UTF-8 length of `text`. */
const utf8Length = (text: string): number => new TextEncoder().encode(text).length

/** A connection that listens, for a plugin that does not run, for the
 *  events its manifest lists. `names` are the ones its grant receives,
 *  known once `ready`. */
interface Listener {
  conn: number
  /** The document its grant is bound to. */
  document: string
  /** The permission names its connection's grant was built from, as
   *  `grantNames` keys them. */
  grant: string
  names: string[]
  ready: boolean
}

export interface PluginHost extends ForwardRouter {
  /** Dispatches `frame` on `conn` as this window's own call: queued while
   *  the document is held, and a forward it causes is served and completed
   *  here. Resolves with the reply frame, or undefined for a notification. */
  dispatch(conn: number, frame: string, stamp?: number): Promise<string | undefined>
  /** Re-reads the store: registers new plugins, drops removed ones,
   *  restarts changed ones. */
  sync(): Promise<void>
  /** Re-reads the store and reloads plugin `id` whatever changed: its realm
   *  is stopped (`reload`), its commands registered again from the stored
   *  manifest, and it starts again if it was running or starts with Hew.
   *  Its storage writes still on their way are kept. What a folder plugin's
   *  `plugins-dev-changed` does. */
  reload(id: string): Promise<void>
  states(): Record<string, RealmState>
  /** How many commands of plugin `id` have failed since this host was made. */
  failedReplies(id: string): number
  /** Why each `blocked` plugin is. */
  reasons(): Record<string, BlockReason>
  /** The person just acted in plugin `id`'s own UI: for `activationMs`
   *  the plugin may ask for an optional permission, once. */
  noteUserActivation(id: string): void
  /** The person asked to Reload plugin `id`, which stopped: it is started
   *  again as turning it off and on would, and its open windows get new
   *  frames with the params they had. Does nothing for a plugin that is
   *  blocked, unknown or not stopped, and while a Reload of it is under
   *  way. */
  restartPlugin(id: string): Promise<void>
  /** The person clicked action `action` of plugin `plugin`, seen with
   *  `when`. Runs it unless it may not run now, and says how a failure
   *  went in a toast. Never rejects. */
  runAction(plugin: string, action: string, when: WhenContext): Promise<ActionOutcome>
  /** Runs plugin `plugin`'s read-only command `command` (a local id) with
   *  `params` for the host's own use and answers its parsed result. Never
   *  rejects, shows no toast, and does not start a plugin that stopped.
   *  A plugin that is idle, unloaded or starting is started or waited for. */
  callCommand(plugin: string, command: string, params: unknown): Promise<CallResult<unknown>>
  /** Writes one line the host itself has to say to plugin `plugin`'s console
   *  (cleaned, and limited to one line per `key` every few seconds). Does
   *  nothing for a plugin the host does not track. */
  hostConsole(plugin: string, text: string, key?: string): void
  /** The plugins a listener connection listens for (open and
   *  subscribed), sorted. */
  listening(): string[]
  /**
   * Opens plugin `id`'s window `window` (one its manifest declares) with
   * `params` (JSON-able, at most `MAX_WINDOW_PARAMS` characters as JSON),
   * starting the plugin for it when it is not running. A window already
   * open keeps its frame and is given the new params. Rejects, opening
   * nothing, for an unknown plugin or window, bad params, a stopped
   * plugin, or Shop Mode. Resolves once the window's page has been sent to
   * its frame, or the window has failed to start (which is logged and
   * closes it). The one way a window opens: `hew.ui.open`, a `ui.open:`
   * action and a reopen all come here.
   */
  openWindow(id: string, window: string, params?: unknown): Promise<void>
  /** Closes plugin `id`'s window `window`, if it is open: its background
   *  hears `surface_gone` first, then the frame goes. */
  closeWindow(id: string, window: string, reason: WindowCloseReason): void
  /** The ids of plugin `id`'s open windows, in the order they opened. */
  openWindows(id: string): string[]
  /**
   * A native Edit menu command `command` arrived (R11): whether a plugin
   * window that has the focus took it, in which case it must not run on
   * the model. With the focus in the window's text field, Cut, Copy,
   * Paste, Paste in Place, Select All, Delete, Undo and Redo go to the
   * field (a paste reads the clipboard with `readClipboard` first); with
   * it elsewhere in the window, all but Undo and Redo are dropped. Every
   * other command, and any command while no window has the focus, is not
   * taken.
   */
  surfaceEdit(command: string, readClipboard: () => Promise<string | null>): boolean
  dispose(): void
}

type Manifest = PluginManifest & {
  main?: unknown
  activation?: unknown
  contributes?: { commands?: unknown; events?: unknown }
}

/** The permission names a record grants, as the kernel takes them. */
const grantNames = (installed: Installed): string => JSON.stringify([...installed.grant, ...installed.optional_granted])

const sameSet = (a: readonly string[], b: readonly string[]): boolean => {
  const x = new Set(a)
  const y = new Set(b)
  return x.size === y.size && [...x].every((n) => y.has(n))
}

/** Whether `next` differs from `prev` only by optional permissions added:
 *  the same version and required grant, every optional one kept, at least
 *  one more. Such a change is applied to a running realm in place. */
export function onlyAddsOptional(prev: Installed, next: Installed): boolean {
  if (prev.version !== next.version || !sameSet(prev.grant, next.grant)) return false
  const before = new Set(prev.optional_granted)
  const after = new Set(next.optional_granted)
  return [...before].every((n) => after.has(n)) && [...after].some((n) => !before.has(n))
}

/** Whether a permission `prev` granted is no longer granted by `next`. */
function takesBack(prev: Installed, next: Installed): boolean {
  const after = new Set([...next.grant, ...next.optional_granted])
  return [...prev.grant, ...prev.optional_granted].some((n) => !after.has(n))
}

/** The events a plugin's manifest asks to be started by: its
 *  `contributes.events` when `activation` includes `on_event` (or names
 *  nothing, which means every kind), else none. */
export function startingEvents(manifest: PluginManifest): string[] {
  const m = manifest as Manifest
  const activation = m.activation
  if (activation !== undefined && !(Array.isArray(activation) && activation.includes('on_event'))) return []
  const events = m.contributes?.events
  if (!Array.isArray(events)) return []
  const names = events.filter((e): e is string => typeof e === 'string' && /^[a-z][a-z_]{0,63}$/.test(e))
  return [...new Set(names)].slice(0, 32)
}

const PERMISSION_REQUEST = 'hew.permissions.request'

/** `hew.permissions.request`'s permission names, or null when the params
 *  are not `{permissions: 1 to 64 names, reason?: at most 200 characters}`. */
export function requestedNames(params: unknown): string[] | null {
  if (typeof params !== 'object' || params === null || Array.isArray(params)) return null
  const p = params as Record<string, unknown>
  if (Object.keys(p).some((k) => k !== 'permissions' && k !== 'reason')) return null
  if ('reason' in p && (typeof p.reason !== 'string' || [...p.reason].length > 200)) return null
  const list = p.permissions
  if (!Array.isArray(list) || list.length === 0 || list.length > 64) return null
  if (!list.every((n): n is string => typeof n === 'string' && n.length > 0 && n.length <= 256)) return null
  return [...new Set(list)]
}

export function createPluginHost(
  env: HostEnv,
  timingsGiven: Partial<HostTimings> = {},
  sched: HostScheduler = defaultScheduler(),
): PluginHost {
  const timings: HostTimings = { ...DEFAULT_TIMINGS, ...timingsGiven }
  const viewer = env.platform === 'shop'
  /** Plugin windows cannot open on this tier now (R43, R45). */
  const windowsRefused = (): boolean => env.windowGate !== undefined && !env.windowGate.pluginWindows()
  const windowsRefusal = (): string => env.windowGate?.refusal ?? ''
  const plugins = new Map<string, Tracked>()
  // Failed commands by plugin id, kept while this host lives.
  const failedCounts = new Map<string, number>()
  const byConn = new Map<number, Tracked>()
  /** A starting plugin's connection, before its realm exists. */
  const starting = new Map<number, Tracked>()
  /** Listener connections, by connection. */
  const byListener = new Map<number, Tracked>()
  /** Bridge connections (`Tracked.bridge`), by connection. */
  const byBridge = new Map<number, Tracked>()
  /** When the person last acted in each plugin's own UI. */
  const activations = new Map<string, number>()
  /** Plugins with a permission request waiting for the person, and until
   *  when a plugin that was told no is refused. Per id, so a reload does
   *  not reset them. */
  const requestOpen = new Set<string>()
  const declinedUntil = new Map<string, number>()
  /** Each plugin's open windows, by window id, in the order they opened.
   *  Per id, so a reload keeps them. */
  const windows = new Map<string, Map<string, OpenWindow>>()
  /** When each plugin's windows last handed keys on, within the last
   *  second, oldest first. */
  const keyTimes = new Map<string, number[]>()
  /** The last surface number given out. */
  let surfaceCount = 0
  /** The last window's place given out. */
  let windowCount = 0
  /** Each plugin's toasts shown within `TOAST_WINDOW_MS`, oldest first.
   *  Per id, so a reload does not start the count again. */
  const toastsShown = new Map<string, { at: number; text: string }[]>()
  /** The sheets open now, by `<plugin id> <kind>`: one of each per plugin.
   *  Aborting one closes it. */
  const openSheets = new Map<string, () => void>()
  /** Plugins with a file panel up, until the panel itself answers. */
  const openPanels = new Set<string>()
  /** Stops waiting for a plugin's panel. */
  const panelWaits = new Map<string, () => void>()
  let disposed = false

  const log = (level: 'info' | 'warn' | 'error', message: string): void => {
    try {
      env.log(level, message)
    } catch {
      /* a log that throws must not stop the host */
    }
  }

  // ------------------------------------------------------------ queueing
  // Calls this window makes wait, in order, while a plugin command holds the
  // document (the kernel refuses them `document_busy` otherwise).
  const waiting: (() => void)[] = []
  const release = (): void => {
    const scene = env.scene()
    if (scene === null || scene.busy() || env.bridge.isOpeningDocument?.() === true) return
    waiting.shift()?.()
  }
  const turn = (front: boolean): Promise<void> =>
    new Promise((resolve) => {
      if (front) waiting.unshift(resolve)
      else waiting.push(resolve)
    })

  // Something that may let a waiting start go on: the document held or
  // freed, a compound opened or closed, a forward joining an activation, a
  // teardown.
  const nudges = new Set<() => void>()
  const nudge = (): void => {
    for (const fn of [...nudges]) fn()
  }
  /** Resolves on the next nudge, or after `ms`. */
  const nextNudge = (ms: number): Promise<void> =>
    new Promise((resolve) => {
      const done = (): void => {
        nudges.delete(done)
        clearTimeout(timer)
        resolve()
      }
      const timer = setTimeout(done, Math.max(0, ms))
      nudges.add(done)
    })

  const unsubscribeBusy = subscribeBusy(() => {
    if (getBusy() === null) release()
    nudge()
  })
  const unsubscribeCompounds = subscribeCompounds(nudge)

  // -------------------------------------------------------------- events
  const unregisterSink = registerEventSink((conn, frame) => {
    const listening = byListener.get(conn)
    if (listening !== undefined) return guardedHost(() => onListenerFrame(listening, conn, frame))
    const opening = starting.get(conn)
    if (opening !== undefined) return hold(opening, frame)
    const bridged = byBridge.get(conn)
    if (bridged !== undefined) return guardedHost(() => onHandoverFrame(bridged, frame))
    const p = byConn.get(conn)
    const realm = p?.realm
    if (p === undefined || realm === null || realm === undefined || realm.conn !== conn) return
    // A realm told to unload is sent no event: what it would have been sent
    // is kept for the next start, until the listener takes over.
    if (realm.unloading !== null) return guardedHost(() => onHandoverFrame(p, frame))
    if (realm.ready) post(p, { t: 'bus', frame })
    else hold(p, frame)
  })

  /** Runs a host step that no realm message caused; what it throws is
   *  logged, never let out. */
  const guardedHost = (fn: () => void): void => {
    try {
      fn()
    } catch (e) {
      log('error', `the plugin host failed: ${e instanceof Error ? e.message : errorForLog(e)}`)
    }
  }

  /** Keeps an event frame for `p` until its realm is ready for it. */
  const hold = (p: Tracked, frame: string): void => {
    p.held.push(frame)
    if (p.held.length > MAX_HELD_EVENTS) {
      p.held.shift()
      p.heldDropped++
    }
  }

  // A notice of another window's (or this one's) storage change. Document
  // storage goes only to a realm whose document it is.
  const unlistenStorage = env.store.onStorageChanged((id, keys, scope, documentId) => {
    const p = plugins.get(id)
    if (p?.realm?.ready !== true) return
    if (scope === 'plugin') post(p, { t: 'storage_changed', scope: 'plugin', keys })
    else if (documentId !== null && documentId === session.id) post(p, { t: 'storage_changed', scope: 'document', keys })
  })

  // ------------------------------------------------------- what is reported
  /**
   * Reports `state` for `p` when it is not what was reported last. When
   * the report is refused (its promise rejects, or it throws) the state
   * does not count as reported, so the next report of it is sent; a stop
   * (`crashed`, `blocked`) is also tried once more after `reportRetryMs`
   * if nothing else was reported meanwhile and `p` is still in it. Once:
   * a retry that is refused too is not tried again.
   */
  /** Counts report calls, to tell one from another (`reportedBy`). */
  let reportCalls = 0
  const report = (p: Tracked, state: ReportedState, reason: string | null = null, retry = true): void => {
    const key = JSON.stringify([state, reason])
    if (p.reported === key) return
    p.reported = key
    const call = ++reportCalls
    p.reportedBy = call
    if (p.reportRetry !== null) {
      clearTimeout(p.reportRetry)
      p.reportRetry = null
    }
    const refused = (): void => {
      if (p.reportedBy !== call || p.reported !== key) return
      p.reported = null
      if (!retry || (state !== 'crashed' && state !== 'blocked') || disposed) return
      p.reportRetry = setTimeout(() => {
        p.reportRetry = null
        if (p.reported === null && plugins.get(p.id) === p && p.state === state) report(p, state, reason, false)
      }, timings.reportRetryMs)
    }
    let sent: unknown
    try {
      sent = env.report?.(p.id, state, reason)
    } catch (e) {
      log('warn', `the state of ${p.id} could not be reported: ${errorForLog(e)}`)
      refused()
      return
    }
    if (typeof sent === 'object' && sent !== null && typeof (sent as { then?: unknown }).then === 'function') (sent as Promise<unknown>).then(undefined, refused)
  }
  /** Moves `p` to `state`, reporting and publishing the change. */
  const setState = (p: Tracked, state: RealmState, reason: string | null = null): void => {
    p.state = state
    report(p, state, reason)
    publish()
  }

  // ------------------------------------------------------- contributions
  /** The name of every installed plugin in the last listing read. */
  let installedNames: ReadonlyMap<string, LocalizableString> = new Map()

  // ------------------------------------------------------------ languages
  /** What the host keeps of one installed plugin's languages (M5 D31 to
   *  D39): its override, the catalogs read so far by tag (null: none, or
   *  ignored), and the chain they make. */
  interface LangState {
    /** Which install and manifest `locales` this was read for. */
    key: string
    locales: LocalesDecl | undefined
    override: string | null
    catalogs: Map<string, Messages | null>
    chain: string[]
    messages: Messages
    /** The `en` catalog over the default one, whatever Hew's language and
     *  the override are: the labels of commands are resolved from it at
     *  registration (M5 D36). Not in `chain`. */
    english: Messages
    lang: PluginLang
  }
  const langs = new Map<string, LangState>()
  /** Console lines about catalogs, kept until the plugin is tracked. */
  const langNotes = new Map<string, string[]>()
  const LANG_KEY = 'hew.i18n.locale'

  const langOf = (id: string): PluginLang => langs.get(id)?.lang ?? NO_LANG

  const localesOf = (manifest: PluginManifest): LocalesDecl | undefined => {
    const l = manifest.locales
    return typeof l === 'object' && l !== null && typeof l.default === 'string' && typeof l.catalogs === 'string' ? l : undefined
  }

  /** Reads the catalogs `st` lacks for Hew's language `hew` and makes its
   *  chain and language from them (`loadPluginLang`). Answers whether the
   *  chain changed. */
  async function buildChain(id: string, st: LangState, hew: string): Promise<boolean> {
    const io = {
      readFile: (path: string) => env.store.readFile(id, path, MAX_CATALOG_BYTES),
      cache: st.catalogs,
      note: (line: string) => langNotes.set(id, [...(langNotes.get(id) ?? []), line]),
    }
    const loaded = await loadPluginLang({ locales: st.locales, override: st.override, hew, ...io, hewLocale: () => env.locale() })
    // The fixed chain for labels: `en`, then the default. Read through the
    // same cache, so no catalog is read twice; not the person's chain.
    const english = await loadPluginLang({ locales: st.locales, override: 'en', hew: 'en', ...io })
    const changed = loaded.chain.join('\0') !== st.chain.join('\0')
    st.chain = loaded.chain
    st.messages = loaded.messages
    st.english = english.messages
    st.lang = loaded.lang
    return changed
  }

  /** Reads `id`'s override and catalogs when it is new, or its install or
   *  `locales` changed, or a reload was asked for (D37). */
  async function loadLang(id: string, installed: Installed, manifest: PluginManifest, force: boolean): Promise<void> {
    const key = JSON.stringify([installed.version, installed.installed_at_ms, manifest.locales ?? null])
    const old = langs.get(id)
    if (old !== undefined && old.key === key && !force) return
    let override: string | null = null
    try {
      const stored = await env.storage.get(id, LANG_KEY)
      override = isLocaleTag(stored) ? stored : null
    } catch {
      /* no override */
    }
    const st: LangState = {
      key,
      locales: localesOf(manifest),
      override,
      catalogs: new Map(),
      chain: [],
      messages: Object.create(null) as Messages,
      english: Object.create(null) as Messages,
      lang: NO_LANG,
    }
    // Hew's language may change while the catalogs are read, and a plugin
    // not yet in `langs` hears no change: read again for the new language
    // before keeping the state (until the language holds still, a few
    // passes at most; a later change is heard as usual).
    let hew = env.locale()
    await buildChain(id, st, hew)
    for (let pass = 1; pass < 5 && !disposed && env.locale() !== hew; pass++) {
      hew = env.locale()
      await buildChain(id, st, hew)
    }
    if (!disposed) langs.set(id, st)
  }

  /** Writes the lines kept about catalogs to the console of each tracked
   *  plugin. */
  function flushLangNotes(): void {
    for (const [id, lines] of [...langNotes]) {
      const p = plugins.get(id)
      if (p === undefined) {
        langNotes.delete(id)
        continue
      }
      langNotes.delete(id)
      for (const line of lines) hostConsole(p, 'warn', line)
      // At once: a plugin's author is looking for this line as the plugin loads.
      flushConsole(p)
    }
  }

  /** What the plugin and its windows are told of its language. */
  const localeMessage = (id: string): LocaleMessage => {
    const st = langs.get(id)
    return { t: 'locale', chain: st === undefined ? [] : [...st.chain], messages: st === undefined ? ({} as Messages) : st.messages }
  }

  function tellLanguage(p: Tracked): void {
    if (p.realm !== null && p.realm.unloading === null) post(p, localeMessage(p.id))
    for (const entry of windows.get(p.id)?.values() ?? []) {
      const s = entry.surface
      if (s !== null && !s.closed && !s.stopped) postSurface(s, localeMessage(p.id))
    }
  }

  /** The chain of every plugin read again for Hew's language, then told and
   *  published: a plugin is told only when its chain changed. */
  let languageQueue: Promise<void> = Promise.resolve()
  const onLanguage = (): void => {
    languageQueue = languageQueue
      .then(async () => {
        if (disposed) return
        const hew = env.locale()
        const changed: string[] = []
        for (const [id, st] of [...langs]) if (await buildChain(id, st, hew)) changed.push(id)
        if (disposed) return
        flushLangNotes()
        for (const id of changed) {
          const p = plugins.get(id)
          if (p !== undefined) tellLanguage(p)
        }
        // Even with every chain as it was: a by-locale text follows Hew's
        // language, and the native menu is pushed from this.
        publish()
      })
      .catch((e: unknown) => log('warn', `a change of language could not be applied: ${errorForLog(e)}`))
  }
  const unlistenLocale = env.onLocaleChange?.(onLanguage) ?? (() => {})

  /** `hew.i18n.set_locale` (D40): `tag` is the plugin's override, or null
   *  to clear it. */
  async function setLanguage(p: Tracked, tag: string | null): Promise<void> {
    p.writes.delete(slotOf('plugin', null, LANG_KEY))
    await (tag === null ? env.storage.delete(p.id, LANG_KEY) : env.storage.set(p.id, LANG_KEY, tag))
    const st = langs.get(p.id)
    if (st === undefined || disposed) return
    st.override = tag
    const changed = await buildChain(p.id, st, env.locale())
    if (disposed) return
    flushLangNotes()
    if (changed) tellLanguage(p)
    publish()
  }

  const publish = (): void => {
    if (disposed) return
    showWindows()
    guardedHost(() =>
      env.contributions?.publish({
        plugins: [...plugins.values()].map((p) => {
          const { id, manifest, state, blocked, icons } = p
          const line = listBlockLine(p)
          return { id, manifest, state, blocked, icons, lang: langOf(id), ...(line === undefined ? {} : { blockedLine: line }) }
        }),
        names: installedNames,
        langs: new Map([...langs].map(([id, st]) => [id, st.lang])),
      }),
    )
  }

  /** Reads the icons `p`'s actions name, publishing each as it arrives.
   *  One that cannot be read, or is too large, is left out. Reads only
   *  package files, and no more of one than an icon may be: nothing
   *  starts, and nothing waits for it. With `again` (the manifest changed)
   *  every file is read anew, each old image standing until its new one is
   *  read, and icons no longer named are dropped. */
  async function readIcons(p: Tracked, again = false): Promise<void> {
    if (env.contributions === undefined) return
    const read = ++p.iconRead
    const stale = (): boolean => disposed || plugins.get(p.id) !== p || p.iconRead !== read
    const paths = new Set<string>()
    for (const action of p.manifest.contributes?.actions ?? []) {
      const icon = action.icon
      if (typeof icon === 'string') paths.add(icon)
      else if (icon !== undefined && icon !== null) paths.add(icon.light).add(icon.dark)
    }
    if (again) p.icons = new Map([...p.icons].filter(([path]) => paths.has(path)))
    for (const path of paths) {
      if (stale()) return
      if ((!again && p.icons.has(path)) || packagePath(path) === null) continue
      let url: string | null
      try {
        url = iconDataUrl(await env.store.readFile(p.id, path, MAX_ICON_BYTES))
      } catch {
        url = null
      }
      if (stale()) return
      if (url === null && !p.icons.has(path)) continue
      const icons = new Map(p.icons)
      if (url === null) icons.delete(path)
      else icons.set(path, url)
      p.icons = icons
      publish()
    }
  }

  /** Hands `p`'s console lines on, at most `CONSOLE_LINES_PER_CALL` a call. */
  const flushConsole = (p: Tracked): void => {
    if (p.consoleTimer !== null) {
      clearTimeout(p.consoleTimer)
      p.consoleTimer = null
    }
    if (p.consoleOut.length === 0) return
    const lines = p.consoleOut
    p.consoleOut = []
    for (let i = 0; i < lines.length; i += CONSOLE_LINES_PER_CALL) {
      try {
        env.console?.(p.id, lines.slice(i, i + CONSOLE_LINES_PER_CALL))
      } catch (e) {
        log('warn', `the console of ${p.id} could not be handed on: ${errorForLog(e)}`)
      }
    }
  }

  const post = (p: Tracked, message: HostToRealm, transfer: Transferable[] = []): void => {
    try {
      if (p.realm !== null && message.t !== 'ping') p.realm.lastActivity = sched.now()
      p.realm?.channel.port.postMessage(message, transfer)
    } catch (e) {
      log('warn', `could not reach the plugin ${p.id}: ${errorForLog(e)}`)
    }
  }

  // ------------------------------------------------- the window's own calls
  async function dispatch(conn: number, frame: string, stamp?: number, chain?: ReadonlySet<LiveRealm>): Promise<string | undefined> {
    let scene = env.scene()
    if (scene === null) return undefined
    if (stamp === undefined) {
      let front = false
      while (scene.busy() || (!front && waiting.length > 0) || openingHolds(env.bridge, scene, frame)) {
        await turn(front)
        front = true
        scene = env.scene()
        if (scene === null) return undefined
      }
    } else if (!isForwardOpen(scene, stamp)) {
      // The compound the call was made in has closed: running it now would
      // land outside it, as a write of its own.
      return forwardEndedReply(frame)
    }
    try {
      const result = dispatchNow(scene, conn, frame, stamp)
      if (result.kind === 'none') return undefined
      if (result.kind === 'reply') return result.frame
      return await serveOwned(scene, conn, result.token, result.forward, chain)
    } finally {
      queueMicrotask(release)
    }
  }

  /** Dispatches `frame` at once, as the live bridge does (the same before
   *  and after), and hands back a plugin command it causes, unserved. */
  function dispatchNow(scene: Scene, conn: number, frame: string, stamp: number | undefined): ReturnType<typeof parseDispatch> {
    // A plugin's save sees the user's camera only when its grant can save:
    // a refused one must leave the document byte-identical.
    const realmOf = byConn.get(conn)
    const mayPushCamera = realmOf === undefined || [...realmOf.installed.grant, ...realmOf.installed.optional_granted].includes('documents.save')
    const opening = openingSaveReply(env.bridge, frame)
    if (opening !== null) return opening.reply === undefined ? { kind: 'none' } : { kind: 'reply', frame: opening.reply }
    const method = frameMethod(frame)
    beforeDispatch(env.bridge, scene, method, mayPushCamera)
    const noteUnrecorded = watchUnrecordedWrites(scene, frame)
    const raw = stamp === undefined ? scene.api_dispatch(conn, frame) : scene.api_dispatch_in_forward(conn, BigInt(stamp), frame)
    const result = parseDispatch(raw)
    if (result.kind === 'reply') {
      const mutatedNow = (): boolean => result.dryRun !== true && refreshesAfter(scene, method, frame, result.frame)
      const declined =
        isEnterFrame(frame) && replySucceeded(result.frame)
          ? afterEnterDispatch(env.bridge, scene, result.frame, mutatedNow)
          : afterDispatch(env.bridge, scene, result.frame, mutatedNow())
      if (result.dryRun !== true) noteUnrecorded(env.bridge, result.frame)
      pumpEvents(scene)
      // A window that declined an entry the kernel accepted answers the refusal.
      if (declined !== undefined) return { ...result, frame: enterRefusedReply(frame, declined) ?? result.frame }
    }
    return result
  }

  /**
   * A forward a call of this window caused: the host owns its lifecycle.
   * It ends once, whichever comes first: the plugin's answer, Cancel, the
   * forward's timeout or its plugin stopping (all through `serve`), or an
   * outer compound closing over this one (`unwind`).
   */
  function serveOwned(scene: Scene, conn: number, token: number, fwd: ForwardRequestJson, chain?: ReadonlySet<LiveRealm>): Promise<string> {
    // A command that writes, whose plugin is being replaced, holds nothing
    // until it is: the commands still running may need the document.
    return fwd.mutating && replacing(fwd.plugin, chain) !== null
      ? serveOnceReplaced(scene, conn, token, fwd, chain)
      : serveNow(scene, conn, token, fwd, chain)
  }

  /** The wait a new call to `id` is in while the package that replaces it
   *  waits for its old realm, or null. A call made by a command still
   *  running in that realm is part of that run and waits for nothing. */
  const replacing = (id: string, chain?: ReadonlySet<LiveRealm>): Tracked['retiring'] => {
    const retiring = plugins.get(id)?.retiring ?? null
    return retiring === null || chain?.has(retiring.realm) === true ? null : retiring
  }

  async function serveOnceReplaced(scene: Scene, conn: number, token: number, fwd: ForwardRequestJson, chain?: ReadonlySet<LiveRealm>): Promise<string> {
    const made = plugins.get(fwd.plugin)
    for (let wait = replacing(fwd.plugin, chain); wait !== null; wait = replacing(fwd.plugin, chain)) await wait.done
    const outer = fwd.caller.forward
    // Then it waits for the document as any call does, unless it was made
    // inside the compound that holds it.
    if (typeof outer !== 'number') {
      let front = false
      while (env.scene() === scene && (scene.busy() || (!front && waiting.length > 0) || env.bridge.isOpeningDocument?.() === true)) {
        await turn(front)
        front = true
      }
    }
    const unrun = (failed: 'unavailable' | 'cancelled'): string => completeForwardWith(scene, conn, token, fwd.request_id, { failed })
    // What it was made in has gone: the document, or the outer command.
    if (env.scene() !== scene || (typeof outer === 'number' && !isForwardOpen(scene, outer))) return unrun('cancelled')
    const next = plugins.get(fwd.plugin)
    if (next === made) return serveNow(scene, conn, token, fwd, chain)
    const timeout_ms = next === undefined ? null : limitIn(next, fwd)
    if (timeout_ms !== null) return serveNow(scene, conn, token, { ...fwd, timeout_ms }, chain)
    if (clickedByPerson(fwd)) tellNotTaken(next)
    return unrun('unavailable')
  }

  /** Whether `fwd` is a click in this window. Only while the action
   *  connection belongs to the window's scene: a new scene counts its
   *  connections from the start again. */
  const clickedByPerson = (fwd: ForwardRequestJson): boolean =>
    actionConnection !== null && actionConnection.scene === env.scene() && fwd.caller.identity === actionIdentity

  /** A click that was handed to no version: `next`, which replaced the one
   *  clicked, cannot take it. Nothing else says so (`actionEnded` is quiet
   *  about a call a replacement ended). A plugin that was turned off or
   *  removed, or one that stopped, says nothing here. */
  function tellNotTaken(next: Tracked | undefined): void {
    if (disposed || next === undefined || next.state === 'crashed') return
    guardedHost(() => env.toast(cleanText(updatedBeforeFinishedText(shownName(next)), 400)))
  }

  function serveNow(scene: Scene, conn: number, token: number, fwd: ForwardRequestJson, chain?: ReadonlySet<LiveRealm>): Promise<string> {
    const controller = new AbortController()
    let compound: OpenCompound | null = null
    let ownBusy = false
    let ended = false
    let resolveFrame: (frame: string) => void = () => {}
    const answered = new Promise<string>((resolve) => (resolveFrame = resolve))

    const finish = (reply: ForwardReplyJson): void => {
      if (ended) return
      ended = true
      let answer = reply
      // Whether the compound committed: the document changed whatever the
      // caller's reply says.
      let committed = false
      if (compound !== null && 'ok' in answer) {
        try {
          endCompound(scene, compound)
          committed = true
        } catch (e) {
          log('error', `Scene.compound_end refused a compound the host opened: ${errorForLog(e)}`)
          answer = { failed: 'crashed' }
        }
      }
      let frame: string
      if ('ok' in answer) {
        frame = completeForwardWith(scene, conn, token, fwd.request_id, answer)
        // A forward answers a plugin command; `hew.view.enter` is host-served and solitary, so a declined entry never reaches this reply.
        afterDispatch(env.bridge, scene, frame, committed)
      } else if (compound !== null) {
        abortCompound(scene, compound)
        afterAbort(env.bridge, scene)
        frame = completeForwardWith(scene, conn, token, fwd.request_id, answer)
      } else {
        frame = completeForwardWith(scene, conn, token, fwd.request_id, answer)
        afterDispatch(env.bridge, scene, frame, false)
      }
      pumpEvents(scene)
      if (ownBusy && !scene.busy()) setBusy(null)
      resolveFrame(frame)
    }

    if (fwd.mutating) {
      // Read before the begin, which publishes a nameless state of its own.
      const wasFree = getBusy() === null
      try {
        compound = beginCompound(scene, conn, token, () => {
          controller.abort()
          finish({ failed: 'cancelled' })
        })
      } catch (e) {
        log('error', `Scene.compound_begin refused a forward the host was handed: ${errorForLog(e)}`)
        return Promise.resolve(completeForwardWith(scene, conn, token, fwd.request_id, { failed: 'unavailable' }))
      }
      if (wasFree) {
        ownBusy = true
        setBusy({ plugin: fwd.plugin, pluginName: nameToShow(fwd.plugin), label: fwd.label ?? null, startedAt: performance.now(), cancel: () => controller.abort() })
      }
    }
    void serve(fwd, controller.signal, chain).then((answer) => finish(controller.signal.aborted ? { failed: 'cancelled' } : answer))
    return answered
  }

  // ------------------------------------------------------------- serving
  function serve(fwd: ForwardRequestJson, signal: AbortSignal, chain: ReadonlySet<LiveRealm> = new Set()): Promise<ForwardReplyJson> {
    // The record that serves it: a later one when this is replaced before
    // the call was handed to a realm.
    const first = plugins.get(fwd.plugin)
    if (first === undefined || first.state === 'crashed' || disposed || storeBlocked(first)) return Promise.resolve({ failed: 'unavailable' })
    let p: Tracked = first
    if (signal.aborted) return Promise.resolve({ failed: 'cancelled' })
    let timeoutMs = forwardTimeoutMs(fwd.timeout_ms)
    const activated = clickedByPerson(fwd)
    // The realm's generation, taken again once the start is done: a start
    // may wait for an idle unload to end first.
    let gen = p.gen
    return new Promise<ForwardReplyJson>((resolve) => {
      let settled = false
      let realmId: number | null = null
      let timer: ReturnType<typeof setTimeout> | null = null
      /** The clock: what is left of the limit, since when it runs, and
       *  how many pauses hold it. */
      let left = timeoutMs
      let since = 0
      let pauses = 0
      /** What is left of the time the clock may stand stopped, and, while
       *  it does, since when and the timer that ends it. */
      let budget = timings.decisionMs
      let stopped: { since: number; spent: ReturnType<typeof setTimeout> } | null = null
      const givingUp = new Set<() => void>()
      /** The realm this forward is counted on, from when it was handed
       *  to it until it settles. */
      let counted: LiveRealm | null = null
      const settle = (reply: ForwardReplyJson): void => {
        if (settled) return
        settled = true
        if (timer !== null) clearTimeout(timer)
        if (stopped !== null) clearTimeout(stopped.spent)
        if (counted !== null) {
          if (fwd.mutating) counted.openMutating--
          else counted.openReadOnly--
          syncReadScope(p, counted)
          // The last call a retiring realm ran has ended.
          if (p.retiring !== null && p.realm === counted && counted.forwards.size === 0) finishDrain(p)
          counted = null
        }
        signal.removeEventListener('abort', onAbort)
        resolve(reply)
      }
      const giveUp = (): void => {
        const realm = p.realm
        if (realmId === null || realm === null || p.gen !== gen) return
        realm.forwards.delete(realmId)
        noteEnded(realm, realmId, false)
        post(p, { t: 'forward_cancel', id: realmId })
        for (const close of [...givingUp]) guardedHost(close)
      }
      const onAbort = (): void => {
        giveUp()
        settle({ failed: 'cancelled' })
      }
      signal.addEventListener('abort', onAbort, { once: true })
      const handOver = (): void => {
        // A call made by a command still running in a retiring realm is part
        // of that run, and waiting for the realm to end would never end.
        const own = p.retiring !== null && p.realm === p.retiring.realm && chain.has(p.retiring.realm) ? p.realm : null
        const started = own !== null ? Promise.resolve(own) : activate(p, 'command', stampFor(fwd))
        started.then(
          (realm) => {
            if (settled) return
            if (realm === null || p.realm !== realm || plugins.get(p.id) !== p) {
              // Replaced before anything was handed over, so nothing has run:
              // the new record serves it.
              const next = plugins.get(p.id)
              const limit = next !== undefined && next !== p && !disposed ? limitIn(next, fwd) : null
              if (next !== undefined && limit !== null) {
                timeoutMs = left = forwardTimeoutMs(limit)
                p = next
                gen = p.gen
                handOver()
                return
              }
              if (activated && next !== p) tellNotTaken(next)
              settle({ failed: p.state === 'crashed' ? 'crashed' : 'unavailable' })
              return
            }
            gen = p.gen
            realmId = ++realm.nextForward
            const run = (): void => {
              since = Date.now()
              timer = setTimeout(() => {
                giveUp()
                const detail = `the command ${cleanText(fwd.local, 64)} did not answer within ${Math.round(timeoutMs / 1000)} s`
                // A version being replaced is not reported as stopped.
                const retiring = p.retiring !== null && p.gen === gen
                if (retiring) p.drainExpired = true
                settle({ failed: 'timeout' })
                if (retiring) endRetiring(p, detail, activated)
                else crash(p, gen, 'timeout', detail)
              }, left)
            }
            realm.forwards.set(realmId, {
              fwd,
              settle,
              activated,
              chain,
              spent: new Set(),
              givingUp,
              pause() {
                if (pauses++ > 0 || settled || timer === null || budget <= 0) return
                clearTimeout(timer)
                timer = null
                left = Math.max(0, left - (Date.now() - since))
                stopped = {
                  since: Date.now(),
                  spent: setTimeout(() => {
                    stopped = null
                    budget = 0
                    run()
                  }, budget),
                }
              },
              resume() {
                if (pauses === 0 || --pauses > 0 || settled || stopped === null) return
                clearTimeout(stopped.spent)
                budget = Math.max(0, budget - (Date.now() - stopped.since))
                stopped = null
                run()
              },
            })
            counted = realm
            if (fwd.mutating) realm.openMutating++
            else realm.openReadOnly++
            syncReadScope(p, realm)
            // The clock runs from here: starting the realm has limits of its
            // own, and a plugin that is only slow to start is not stopped.
            run()
            post(p, {
              t: 'forward',
              id: realmId,
              local: fwd.local,
              params: JSON.stringify(fwd.params ?? {}),
              caller: JSON.stringify(fwd.caller),
              timeout_ms: timeoutMs,
              ...(activated ? { origin: 'user' as const } : {}),
            })
          },
          () => settle({ failed: 'crashed' }),
        )
      }
      handOver()
    })
  }

  /** The time limit `next` gives a call made of the version it replaces,
   *  or null when that call cannot be handed to it: it must declare the
   *  command with the same class, and take the params. */
  const limitIn = (next: Tracked, fwd: ForwardRequestJson): number | null => {
    if (next.state === 'crashed' || storeBlocked(next)) return null
    const commands = (next.manifest as Manifest).contributes?.commands as DeclaredCommand[] | undefined
    const declared = commands?.find((c) => c.id === fwd.local)
    if (declared === undefined || declared.class !== (fwd.mutating ? 'mutating' : 'read_only')) return null
    if (!paramsFit(declared.params ?? NO_PARAMS, fwd.params ?? {})) return null
    return declared.timeout_ms ?? DEFAULT_COMMAND_MS
  }

  // ------------------------------------------------------------ retiring
  /** Stops a retiring realm whose call ran out of time, as a reload does. */
  function endRetiring(p: Tracked, detail: string, clicked: boolean): void {
    log('warn', `Plugin ${p.id} ${p.version} was being replaced and ${detail}; it is stopped.`)
    // One notice for everything the person clicked that this ends.
    const told = clicked || [...(p.realm?.forwards.values() ?? [])].some((f) => f.activated)
    dropWindows(p.id, false)
    teardown(p, { kind: 'unload', reason: 'reload' })
    setState(p, 'enabled')
    if (told) guardedHost(() => env.toast(cleanText(updatedBeforeFinishedText(shownName(p)), 400)))
  }

  /** Looks at the store again so the replacement `p` waits for goes ahead,
   *  and keeps looking while the list cannot be read. */
  function finishDrain(p: Tracked): void {
    const retiring = p.retiring
    let tries = 0
    const again = (): void => {
      if (disposed || retiring === null || p.retiring !== retiring) return
      void sync().then((read) => {
        if (!read) setTimeout(again, LIST_RETRY_MS * Math.min(++tries, MAX_LIST_RETRIES))
      })
    }
    again()
  }

  /** Ends `p`'s retirement and hands back what releases the calls waiting
   *  for it, to run once `plugins` says what they should meet. */
  function stopRetiring(p: Tracked): () => void {
    const retiring = p.retiring
    p.retiring = null
    return () => retiring?.resolve()
  }


  /** Holds the read scope on a realm's connection exactly while a
   *  read-only forward is open on it and no mutating one is: a command
   *  declared read-only cannot change the document model, and while a
   *  mutating command of the same plugin runs its compound takes every
   *  write into one undo entry, so the scope is lifted. A realm that has
   *  gone took its connection, and the scope with it. */
  function syncReadScope(p: Tracked, realm: LiveRealm): void {
    const want = realm.openReadOnly > 0 && realm.openMutating === 0
    if (want === realm.scopeHeld) return
    if (p.realm !== realm) {
      realm.scopeHeld = false
      return
    }
    const scene = env.scene()
    if (scene === null) return
    try {
      setReadScope(scene, realm.conn, want)
      realm.scopeHeld = want
    } catch (e) {
      log('error', `Scene read scope refused on a plugin's connection: ${errorForLog(e)}`)
    }
  }

  /** The forward a call made while serving `fwd` must name to run inside
   *  the compound that holds the document: `fwd`'s own when it is
   *  mutating, else the one its caller was serving. */
  const stampFor = (fwd: ForwardRequestJson): number | undefined =>
    fwd.mutating ? fwd.token : typeof fwd.caller.forward === 'number' ? fwd.caller.forward : undefined

  /** Forgets ended forwards older than `ENDED_MS`. */
  const pruneEnded = (realm: LiveRealm): void => {
    const now = sched.now()
    for (const [id, e] of realm.ended) {
      if (now - e.at < ENDED_MS) break
      realm.ended.delete(id)
    }
  }
  const noteEnded = (realm: LiveRealm, id: number, answered: boolean): void => {
    pruneEnded(realm)
    realm.ended.delete(id)
    realm.ended.set(id, { at: sched.now(), answered })
    while (realm.ended.size > ENDED_MAX) realm.ended.delete(realm.ended.keys().next().value as number)
  }
  /** Whether forward `id` is remembered as answered by the realm. */
  const wasAnswered = (realm: LiveRealm, id: number): boolean => {
    pruneEnded(realm)
    return realm.ended.get(id)?.answered === true
  }
  /** Whether the host ever handed the realm forward `id`. */
  const issued = (realm: LiveRealm, id: number): boolean => id >= 1 && id <= realm.nextForward

  // ---------------------------------------------------------- activation
  /**
   * Starts `p`'s realm, or joins the start under way. Every caller shares
   * the one start; each forward that joins adds its stamp, so the plugin's
   * connection can say hello inside a compound that forward holds (and a
   * compound that waits for this plugin never waits for its hello too).
   */
  function activate(p: Tracked, reason: ActivationReason, stamp?: number): Promise<LiveRealm | null> {
    // A realm being replaced takes nothing new: the call waits for that.
    if (p.retiring !== null) return p.retiring.done.then(() => activate(p, reason, stamp))
    // A realm unloading for idleness takes nothing new: the call waits for
    // the unload to end and starts the plugin again (one start for every
    // call that waited).
    const unloading = p.realm?.unloading
    if (unloading !== null && unloading !== undefined) return unloading.done.then(() => activate(p, reason, stamp))
    if (p.state === 'activated' && p.realm !== null) return Promise.resolve(p.realm)
    if (p.state === 'crashed' || storeBlocked(p) || plugins.get(p.id) !== p) return Promise.resolve(null)
    if (stamp !== undefined && !p.joiners.has(stamp)) {
      p.joiners.add(stamp)
      nudge()
    }
    if (p.activation !== null) return p.activation
    // A plugin blocked by its last start (its folder or code could not be
    // read) tries again: the folder may be back.
    p.blocked = null
    setState(p, 'activating')
    const gen = p.gen
    const started = start(p, gen, reason).catch((e: unknown) => {
      if (e instanceof Blocked) {
        if (p.gen === gen && plugins.get(p.id) === p && p.state === 'activating') {
          p.blocked = e.reason
          setState(p, 'blocked', e.reason)
          activationFailed(p, { blocked: e.reason })
        }
        log('info', `Plugin ${p.id} ${p.version} cannot start now (${e.reason}).`)
        return null
      }
      if (e instanceof NotStarted) {
        if (p.gen === gen && p.state === 'activating') {
          setState(p, 'enabled')
          activationFailed(p, e.why)
        }
        log('warn', `Plugin ${p.id} ${p.version} did not start: ${e.message}. It starts again when one of its commands is called.`)
        return null
      }
      crash(p, gen, 'start', e instanceof Error ? e.message : errorForLog(e))
      return null
    })
    p.activation = started
    void started.finally(() => {
      if (p.gen === gen) {
        p.activation = null
        p.joiners.clear()
      }
      // A start that did not leave a realm running: what was held for it
      // is dropped, and the plugin listens for its events again.
      if (p.realm === null && p.activation === null) {
        noteHeldDropped(p)
        p.held = []
        ensureListener(p)
      }
    })
    return started
  }

  /** The id the shell gave the document. On the desktop it is waited for
   *  until `deadline`; never guessed. On the web it is the kernel's own. */
  async function documentId(p: Tracked, gen: number, deadline: number): Promise<string> {
    let id = pumpDocumentId()
    if (id !== null || env.platform !== 'desktop') return id ?? KERNEL_DEFAULT_DOCUMENT
    while (id === null && Date.now() < deadline) {
      await new Promise((r) => setTimeout(r, 50))
      if (p.gen !== gen) throw new Stale()
      id = pumpDocumentId()
    }
    if (id === null) throw new NotStarted('the document has no id yet')
    return id
  }

  /**
   * One of the opening calls on the plugin's fresh connection. Sent at once
   * while the document is free, or stamped with the innermost compound when
   * a forward waiting for this start holds it; otherwise it waits for that
   * to change, until `deadline`. Never in the window's queue: that queue
   * waits for the document, and the document may be held by a command that
   * waits for this plugin.
   */
  async function startCall(
    p: Tracked,
    gen: number,
    scene: Scene,
    conn: number,
    deadline: number,
    id: string,
    method: string,
    params: unknown,
    /** Runs right after the call succeeded, before any event is drained:
     *  the call goes to the kernel directly, without the dispatch tail. */
    then?: (reply: string) => void,
  ): Promise<void> {
    const frame = JSON.stringify({ jsonrpc: '2.0', id, method, params })
    for (;;) {
      if (p.gen !== gen) throw new Stale()
      if (env.scene() !== scene) throw new NotStarted('the document changed', 'document')
      let stamp: number | undefined | null = undefined
      if (scene.busy()) {
        const top = innermostForward(scene)
        stamp = top !== null && p.joiners.has(top) ? top : null
      }
      if (stamp !== null) {
        let reply: string | undefined
        if (then === undefined) {
          const result = dispatchNow(scene, conn, frame, stamp)
          reply = result.kind === 'reply' ? result.frame : undefined
        } else {
          const raw = stamp === undefined ? scene.api_dispatch(conn, frame) : scene.api_dispatch_in_forward(conn, BigInt(stamp), frame)
          const result = parseDispatch(raw)
          reply = result.kind === 'reply' ? result.frame : undefined
          if (reply !== undefined && replySucceeded(reply)) {
            then(reply)
            pumpEvents(scene)
            return
          }
        }
        if (reply !== undefined && replySucceeded(reply)) return
        // The kernel holds a compound this window did not open on top.
        if (reply === undefined || !refusedBusy(reply)) throw new Error(`${method} was refused`)
      }
      const left = deadline - Date.now()
      if (left <= 0) throw new NotStarted('another command held the document for longer than the start timeout', 'held')
      await nextNudge(left)
    }
  }

  async function start(p: Tracked, gen: number, reason: ActivationReason): Promise<LiveRealm | null> {
    const manifest = p.manifest as Manifest
    const main = typeof manifest.main === 'string' ? packagePath(manifest.main) : null
    if (main === null) {
      // A folder's manifest may lose its `main` while the person edits it.
      if (p.installed.source.kind === 'dir') throw new Blocked('main_missing')
      throw new Error('the manifest names no main script')
    }
    let code: ArrayBuffer
    try {
      code = await env.store.readFile(p.id, main)
    } catch (e) {
      if (p.gen !== gen) return null
      const block = readBlock(p.installed, e)
      if (block !== null) throw new Blocked(block)
      throw e
    }
    if (p.gen !== gen) return null
    if (code.byteLength > 32 << 20) throw new Error('the main script is larger than 32 MiB')
    // Waiting for the document (its id, and the moment it lets the plugin
    // say hello) is bounded by the start timeout.
    const deadline = Date.now() + timings.startMs
    let document: string
    try {
      document = await documentId(p, gen, deadline)
    } catch (e) {
      if (e instanceof Stale) return null
      throw e
    }
    if (p.gen !== gen) return null
    const scene = env.scene()
    if (scene === null) throw new NotStarted('the document is not ready')

    // The grant comes from the kernel, from the stored record's names.
    const names = grantNames(p.installed)
    const grant = env.grantJson(p.id, document, names, viewer)
    const conn = scene.api_plugin_connection_open(grant)
    const close = (): void => {
      starting.delete(conn)
      try {
        scene.api_connection_close(conn)
      } catch {
        /* the scene is gone */
      }
    }
    // Events owed to this connection before the realm is ready are held.
    starting.set(conn, p)
    try {
      await startCall(p, gen, scene, conn, deadline, 'host-hello', 'hew.meta.hello', { protocol: 1, client: { name: p.id, version: p.version } })
      await startCall(p, gen, scene, conn, deadline, 'host-attach', 'hew.doc.attach', {})
      // The handover from the listener: the realm's connection subscribes
      // to the events the listener had, and the listener closes, in one
      // step no event drain comes between. Every event drained before went
      // to the listener and is held; every one after comes on this
      // connection and is held until the realm is ready. None is lost and
      // none arrives twice. It asks for every starting event whatever the
      // listener has listed: the realm's grant is the current one, a
      // listener still opening may have subscribed already without having
      // read the reply, and one whose widened grant's subscribe is still
      // waiting has not listed the newly allowed ones yet (names its grant
      // refuses come back denied, nothing done). A listener still opening
      // finds itself replaced and stops; the realm is subscribed either way.
      // The connection an idle-unloaded realm left subscribed (`bridge`)
      // is handed over the same way.
      const listener = p.listener
      if (listener !== null || p.listenerOpening !== null || p.bridge !== null) {
        await startCall(p, gen, scene, conn, deadline, 'host-events', 'hew.event.subscribe', { events: startingEvents(p.manifest) }, () => {
          if (p.listener === listener) closeListener(p, true)
          closeBridge(p)
        })
      }
    } catch (e) {
      close()
      if (e instanceof Stale) return null
      throw e
    }
    if (p.gen !== gen) {
      close()
      return null
    }

    let channel: RealmChannel
    try {
      channel = await env.openRealm(code, () => crash(p, gen, 'navigated', 'the realm frame loaded another page'))
    } catch (e) {
      close()
      throw e
    }
    if (p.gen !== gen) {
      channel.remove()
      close()
      return null
    }
    starting.delete(conn)
    const realm: LiveRealm = {
      channel,
      conn,
      document,
      grant,
      names,
      lastActivity: sched.now(),
      unloading: null,
      requests: 0,
      meter: new RateMeter(() => sched.now()),
      bytesMeter: new RateMeter(() => sched.now(), Infinity, LIMITS.bytesPerSecond, 'bytes'),
      outstanding: 0,
      saveTokens: new Map(),
      ready: false,
      nextForward: 0,
      forwards: new Map(),
      openReadOnly: 0,
      openMutating: 0,
      scopeHeld: false,
      ended: new Map(),
      storageIds: new Set(),
      fileIds: new Set(),
      files: Promise.resolve(),
      fileReads: [],
      inbox: [],
      inboxHead: 0,
      queuedBus: 0,
      draining: false,
      waiting: 0,
      pingN: 0,
      unanswered: 0,
      timers: [],
      consoleWindow: 0,
      consoleLines: 0,
      consoleRun: 0,
      consoleLast: -Infinity,
      consoleMuted: false,
    }
    p.realm = realm
    byConn.set(conn, p)
    channel.control.onmessage = (ev) => guarded(p, gen, () => onControl(p, gen, ev))
    channel.port.onmessage = (ev) => guarded(p, gen, () => onRealm(p, gen, ev))
    const unreadable = (): void => violation(p, gen, 'a message that could not be read')
    channel.control.onmessageerror = unreadable
    channel.port.onmessageerror = unreadable

    return new Promise<LiveRealm | null>((resolve) => {
      const startTimer = setTimeout(() => {
        crash(p, gen, 'start', 'the plugin did not start in time')
        resolve(null)
      }, timings.startMs)
      realm.timers.push(startTimer)
      realm.onReady = () => {
        clearTimeout(startTimer)
        setState(p, 'activated')
        // What was held for the realm, in the order it came, before
        // anything else the host sends it.
        noteHeldDropped(p)
        const held = p.held
        p.held = []
        for (const frame of held) post(p, { t: 'bus', frame })
        try {
          notePluginState(scene, p.id, 'loaded')
        } catch {
          /* the kernel refuses an id it cannot read; nothing to report */
        }
        pumpEvents(scene)
        log('info', `Plugin ${p.id} ${p.version} started (${reason}).`)
        realm.timers.push(
          setInterval(() => {
            if (p.gen !== gen) return
            if (realm.unloading !== null) return
            if (realm.unanswered >= 2) {
              crash(p, gen, 'unresponsive', 'two pings went unanswered')
              return
            }
            realm.unanswered++
            post(p, { t: 'ping', n: ++realm.pingN })
            if (idle(p, realm)) unloadIdle(p, gen, realm)
          }, timings.pingMs),
        )
        // A grant widened while it started applies now.
        applyGrant(p)
        resolve(realm)
      }
      realm.onGone = () => resolve(null)
      post(p, {
        t: 'hello',
        plugin: p.id,
        version: p.version,
        realm: 'background',
        document,
        document_id: session.id,
        document_epoch: documentEpoch,
        locale: env.locale(),
        theme: env.theme(),
        grant,
        api: 1,
        activation: reason,
        features: [],
      })
      // In the same step, so nothing the realm is sent comes between: its
      // `hew.ready` waits for both.
      post(p, localeMessage(p.id))
      post(p, unitsMessage())
      post(p, themeMessage())
    })
  }

  // ------------------------------------------------------------ messages
  /** Runs a handler for a realm message; anything it throws stops the realm. */
  function guarded(p: Tracked, gen: number, fn: () => void): void {
    if (p.gen !== gen) return
    try {
      fn()
    } catch (e) {
      crash(p, gen, 'host', `the host could not handle a message: ${e instanceof Error ? e.message : errorForLog(e)}`)
    }
  }

  function violation(p: Tracked, gen: number, reason: string): void {
    crash(p, gen, 'violation', reason)
  }

  function onControl(p: Tracked, gen: number, ev: MessageEvent): void {
    const realm = p.realm
    if (realm === null) return
    if (ev.ports.length > 0) return violation(p, gen, 'the frame sent a port')
    const checked = checkBootMessage(ev.data)
    if (!checked.ok) return violation(p, gen, `the frame sent ${checked.reason}`)
    const over = realm.meter.add(checked.size)
    if (over !== null) return violation(p, gen, over)
    if (checked.msg.t === 'error') crash(p, gen, 'error', checked.msg.message)
  }

  /**
   * A message from the realm's Worker, as it arrives: checked, counted, and
   * queued. Only `pong` (the Worker's sign of life), `hello_ack` (before
   * which nothing else may come) and `error` (which stops the realm) are
   * acted on at once. Everything else waits in the realm's inbox and is
   * handled in arrival order by `drain`, a slice at a time, so a burst of
   * costly calls never holds the page for more than a slice, and the
   * per-second limits see every message when it arrives, not when the host
   * got round to it. One inbox per realm keeps a forward's reply behind the
   * calls the plugin made while serving it.
   */
  function onRealm(p: Tracked, gen: number, ev: MessageEvent): void {
    const realm = p.realm
    if (realm === null) return
    if (ev.ports.length > 0) return violation(p, gen, 'the plugin sent a port')
    const checked = checkRealmMessage(ev.data)
    if (!checked.ok) return violation(p, gen, `the plugin sent ${checked.reason}`)
    const m: RealmToHost = checked.msg
    if (m.t === 'bus_bytes') {
      // An idle unload's last moments take no calls: dropped, and counted
      // for nothing.
      if (realm.unloading !== null) return
      const fault = bytesFrameFault(m.frame)
      if (fault !== null) return violation(p, gen, `the plugin sent ${fault} (bus_bytes)`)
    }
    const over = realm.meter.add(checked.size)
    if (over !== null) return violation(p, gen, `the plugin sent ${over}`)
    if (m.t === 'bus_bytes') {
      const overBytes = realm.bytesMeter.add(m.bytes.byteLength)
      if (overBytes !== null) return violation(p, gen, `the plugin sent ${overBytes}`)
    }
    if (m.t === 'pong') {
      if (m.n === realm.pingN) realm.unanswered = 0
      return
    }
    realm.lastActivity = sched.now()
    if (realm.unloading !== null) {
      // An idle unload's last moments: the realm's storage writes and its
      // `unloaded` are taken, in order; anything else it sends is dropped.
      if (m.t !== 'storage' && m.t !== 'unloaded') return
      realm.inbox.push(m)
      if (!realm.draining) {
        realm.draining = true
        sched.later(() => guarded(p, gen, () => drain(p, gen, realm)))
      }
      return
    }
    if (!realm.ready) {
      if (m.t !== 'hello_ack') return violation(p, gen, `the plugin sent ${m.t} before it started`)
      realm.ready = true
      realm.onReady?.()
      return
    }
    if (m.t === 'error') return crash(p, gen, 'error', m.message)
    if (m.t === 'bus' || m.t === 'bus_bytes') {
      if (realm.queuedBus + realm.waiting >= MAX_PENDING_BUS) return violation(p, gen, 'the plugin queued too many calls')
      realm.queuedBus++
    }
    realm.inbox.push(m)
    if (!realm.draining) {
      realm.draining = true
      sched.later(() => guarded(p, gen, () => drain(p, gen, realm)))
    }
  }

  /** Handles the realm's queued messages in order for at most `sliceMs`,
   *  then yields to the page and carries on in a later task. */
  function drain(p: Tracked, gen: number, realm: LiveRealm): void {
    const start = sched.now()
    while (realm.inboxHead < realm.inbox.length) {
      const m = realm.inbox[realm.inboxHead]
      realm.inboxHead++
      if (m.t === 'bus' || m.t === 'bus_bytes') realm.queuedBus--
      handle(p, gen, realm, m)
      if (p.gen !== gen) return
      if (sched.now() - start >= timings.sliceMs) break
    }
    if (realm.inboxHead >= realm.inbox.length) {
      realm.inbox = []
      realm.inboxHead = 0
      realm.draining = false
      return
    }
    if (realm.inboxHead > 1024) {
      realm.inbox = realm.inbox.slice(realm.inboxHead)
      realm.inboxHead = 0
    }
    sched.later(() => guarded(p, gen, () => drain(p, gen, realm)))
  }

  /** One queued message from a realm that has started. */
  function handle(p: Tracked, gen: number, realm: LiveRealm, m: RealmToHost): void {
    switch (m.t) {
      case 'hello_ack':
        return violation(p, gen, 'the plugin started twice')
      case 'bus':
        return onBus(p, gen, realm, m.frame, m.forward)
      case 'bus_bytes':
        return onBusBytes(p, gen, realm, m)
      case 'forward_reply': {
        const open = realm.forwards.get(m.id)
        if (open === undefined) {
          if (!issued(realm, m.id)) return violation(p, gen, 'the plugin answered a forward it was not given')
          if (wasAnswered(realm, m.id)) return violation(p, gen, 'the plugin answered a forward twice')
          // A late answer to a forward the host gave up on (or one ended so
          // long ago it is no longer remembered): dropped.
          return
        }
        const reply = readForwardReply(m.reply)
        if (reply === null) return violation(p, gen, 'the plugin answered with something that is not a reply')
        realm.forwards.delete(m.id)
        noteEnded(realm, m.id, true)
        if ('failed' in reply && reply.failed === 'crashed') countFailure(p.id)
        open.settle(reply)
        return
      }
      case 'forward_progress':
        // A handler may report progress for as long as it runs, after its
        // forward was given up included.
        if (!issued(realm, m.id)) return violation(p, gen, 'the plugin reported progress on a forward it was not given')
        return
      case 'storage':
        onStorage(p, gen, realm, m)
        // While an idle unload waits, a write goes to the store at once.
        if (realm.unloading !== null && p.gen === gen) void flushWrites(p)
        return
      case 'files':
        return onFiles(p, gen, realm, m)
      case 'console':
        return onConsole(p, realm, m)
      case 'error':
        return crash(p, gen, 'error', m.message)
      case 'unloaded':
        if (realm.unloading !== null) finishIdle(p, gen)
        return
      case 'pong':
        return
    }
  }

  /** Counts a command the plugin answered as failed; the plugin runs on. */
  function countFailure(id: string): void {
    const count = (failedCounts.get(id) ?? 0) + 1
    failedCounts.set(id, count)
    guardedHost(() => env.failures?.(id, count))
  }

  /** A console line, into the log within two budgets: a few lines a second,
   *  and a few hundred in one run of output (after which the plugin's
   *  console is not shown until it has been quiet a while). */
  function onConsole(p: Tracked, realm: LiveRealm, m: Extract<RealmToHost, { t: 'console' }>): void {
    const now = sched.now()
    if (now - realm.consoleLast >= CONSOLE_QUIET_MS) {
      realm.consoleRun = 0
      realm.consoleMuted = false
    }
    realm.consoleLast = now
    if (realm.consoleMuted) return
    if (now - realm.consoleWindow >= 1000) {
      realm.consoleWindow = now
      realm.consoleLines = 0
    }
    if (++realm.consoleLines > CONSOLE_LINES_PER_SECOND) return
    if (++realm.consoleRun > CONSOLE_LINES_PER_RUN) {
      realm.consoleMuted = true
      log('warn', `[${p.id}] Further output from this plugin is not shown until it has been quiet for ${CONSOLE_QUIET_MS / 1000} s.`)
      return
    }
    const text = cleanText(m.args.map((a) => cleanText(a, 500)).join(' '), 2_000)
    log(m.level === 'log' ? 'info' : m.level, `[${p.id}] ${text}`)
    if (env.console !== undefined) {
      p.consoleOut.push({ level: m.level, text, at: Date.now() })
      p.consoleTimer ??= setTimeout(() => guardedHost(() => flushConsole(p)), 1_000)
    }
  }

  /**
   * The forward a bus call names, for the call to run in: none when it
   * names none. Null when the call is done with: it named a forward the
   * realm was never given (the plugin is stopped), or one that has ended
   * (answered `forward_ended`).
   */
  function namedForward(p: Tracked, gen: number, realm: LiveRealm, frame: string, forward: number | undefined): { stamp?: number; open?: OpenForward } | null {
    if (forward === undefined) return {}
    const open = realm.forwards.get(forward)
    if (open === undefined) {
      if (!issued(realm, forward)) {
        violation(p, gen, 'the plugin named a forward it was not given')
        return null
      }
      // The forward was answered, cancelled, or ended under a nested
      // command: the call is refused, never run as a write of its own.
      const reply = forwardEndedReply(frame)
      if (reply !== undefined) post(p, { t: 'bus', frame: reply })
      return null
    }
    return { stamp: stampFor(open.fwd), open }
  }

  function onBus(p: Tracked, gen: number, realm: LiveRealm, frame: string, forward: number | undefined): void {
    const named = namedForward(p, gen, realm, frame, forward)
    if (named === null) return
    const { stamp, open: openForward } = named
    // A plugin's own request for permissions is this host's to answer; it
    // never reaches the kernel, and touches no document.
    if (frameMethod(frame) === PERMISSION_REQUEST) return permissionRequest(p, gen, realm, frame, openForward)
    const method = frameMethod(frame)
    realm.waiting++
    const chain = openForward === undefined ? undefined : new Set([...openForward.chain, realm])
    dispatch(realm.conn, frame, stamp, chain).then(
      (reply) => {
        realm.waiting--
        if (p.gen !== gen || reply === undefined) return
        const performs = method !== undefined && (UI_METHODS.has(method) || IO_METHODS.has(method))
        const refused = performs && p.realm === realm ? wantsHost(reply) : null
        if (refused === null) return post(p, { t: 'bus', frame: reply })
        const call: HostCall = { method: method as string, frame, kernelReply: reply, id: refused.id, forward: openForward }
        guarded(p, gen, () => (IO_METHODS.has(call.method) ? ioEffect(p, gen, realm, call) : uiEffect(p, gen, realm, call)))
      },
      (e: unknown) => {
        realm.waiting--
        log('error', `a call from ${p.id} failed in the host: ${errorForLog(e)}`)
      },
    )
  }

  // ------------------------------------------------------------ hew.ui.*
  /** Whether `p` may do something only the person's act allows: while a
   *  command their click started is open on `realm`, or right after an act
   *  of theirs. Passing spends the stamp either way. */
  function takeActivation(p: Tracked, realm: LiveRealm): boolean {
    const clicked = [...realm.forwards.values()].some((f) => f.activated)
    const actedAt = activations.get(p.id)
    activations.delete(p.id)
    return clicked || (actedAt !== undefined && sched.now() - actedAt <= timings.activationMs)
  }

  /** `takeActivation` for what one act allows once (R42, R44). An open
   *  command a click started passes once for `what`: the one the call was
   *  made in, else any; after that only a fresh act passes. The stamp is
   *  spent either way. */
  function takeActivationOnce(p: Tracked, realm: LiveRealm, forward: OpenForward | undefined, what: OncePerAct): boolean {
    const actedAt = activations.get(p.id)
    activations.delete(p.id)
    const clicked = forward?.activated === true ? [forward] : [...realm.forwards.values()].filter((f) => f.activated)
    const unspent = clicked.find((f) => !f.spent.has(what))
    if (unspent !== undefined) {
      unspent.spent.add(what)
      return true
    }
    return actedAt !== undefined && sched.now() - actedAt <= timings.activationMs
  }

  const shownName = (p: Tracked): string => pluginName(p.id, p.manifest.name, langOf(p.id))

  /** `shownName`, or null where all it has to show is the plugin's id. */
  const nameToShow = (id: string): string | null => {
    const p = plugins.get(id)
    if (p === undefined || localText(p.manifest.name, langOf(id), '') === '') return null
    const name = shownName(p)
    return name === id ? null : name
  }

  /** Shows `text` for plugin `p` unless it showed it already, or showed
   *  `TOASTS_PER_WINDOW` toasts, in the last `TOAST_WINDOW_MS`. */
  function limitedToast(p: Tracked, text: string, options?: ToastOptions): void {
    const now = sched.now()
    const shown = (toastsShown.get(p.id) ?? []).filter((t) => now - t.at < TOAST_WINDOW_MS)
    toastsShown.set(p.id, shown)
    if (shown.length >= TOASTS_PER_WINDOW || shown.some((t) => t.text === text)) return
    shown.push({ at: now, text })
    guardedHost(() => env.toast(text, options))
  }

  /**
   * Shows one of Hew's sheets for `p`, the only one of its `kind` until it
   * closes. While it is open the realm is not unloaded for idleness and the
   * clock of the forward it was asked in is stopped. It closes when the
   * person answers, when the realm goes, and after `decisionMs`. `done` is
   * called once with the answer, or `fallback` when there is none; it is
   * the caller's to check that the realm is still there.
   */
  function showSheet<A>(
    p: Tracked,
    realm: LiveRealm,
    kind: 'ask' | 'url',
    forward: OpenForward | undefined,
    show: (signal: AbortSignal) => Promise<A>,
    fallback: A,
    done: (answer: A) => void,
  ): void {
    const key = `${p.id} ${kind}`
    const abort = new AbortController()
    let open = true
    const close = (answer: A, withdraw: boolean): void => {
      if (!open) return
      open = false
      clearTimeout(limit)
      openSheets.delete(key)
      forward?.givingUp.delete(abandon)
      if (withdraw) abort.abort()
      realm.requests--
      forward?.resume()
      done(answer)
    }
    const abandon = (): void => close(fallback, true)
    openSheets.set(key, abandon)
    forward?.givingUp.add(abandon)
    realm.requests++
    forward?.pause()
    const limit = setTimeout(() => guardedHost(() => close(fallback, true)), timings.decisionMs)
    let shown: Promise<A>
    try {
      shown = show(abort.signal)
    } catch (e) {
      shown = Promise.reject(e)
    }
    shown.then(
      (answer) => guardedHost(() => close(answer, false)),
      (e: unknown) =>
        guardedHost(() => {
          if (open) log('warn', `Plugin ${p.id}: a sheet could not be shown: ${errorForLog(e)}`)
          close(fallback, false)
        }),
    )
  }

  /** Closes plugin `id`'s sheets and stops waiting for its file panel: its
   *  realm is going. */
  function closeSheets(id: string): void {
    for (const kind of ['ask', 'url']) openSheets.get(`${id} ${kind}`)?.()
    panelWaits.get(id)?.()
  }

  /** One `hew.ui.*`, `hew.files.*` or `hew.clipboard.*` call of a realm
   *  that the kernel passed to its host. */
  interface HostCall {
    method: string
    frame: string
    /** The kernel's `host_capability_missing` reply, which stands where this
     *  window cannot perform the call. */
    kernelReply: string
    id: unknown
    forward: OpenForward | undefined
  }

  /** The ways to answer a call the host performs. Nothing is sent once the
   *  realm that made it has gone. */
  function answers(p: Tracked, gen: number, realm: LiveRealm, call: { method: string; frame: string; id: unknown }) {
    const live = (): boolean => p.gen === gen && p.realm === realm
    const send = (frame: string): void => {
      if (live()) post(p, { t: 'bus', frame })
    }
    return {
      live,
      send,
      ok: (result: unknown): void => send(JSON.stringify({ jsonrpc: '2.0', id: call.id, result })),
      refuse(name: string, explanation: string = IO_REFUSALS[name]): void {
        const reply = refusedFrame(call.frame, call.method, name, explanation, {})
        if (reply !== undefined) send(reply)
      },
    }
  }

  /** Performs a `hew.ui.*` call and answers it. The kernel has checked its
   *  params; what only the host knows is checked here. */
  function uiEffect(p: Tracked, gen: number, realm: LiveRealm, call: HostCall): void {
    const { method } = call
    const { send, ok, refuse } = answers(p, gen, realm, call)
    const invalid = (message: string): void => send(JSON.stringify({ jsonrpc: '2.0', id: call.id, error: { code: -32602, message } }))
    if (method === 'hew.i18n.set_locale') {
      const tag = ((JSON.parse(call.frame) as { params?: { locale?: unknown } }).params ?? {}).locale
      if (tag !== null && !isLocaleTag(tag)) return invalid('`locale` must be a language tag of at most 35 characters, or null')
      setLanguage(p, tag).then(
        () => ok({}),
        (e: unknown) => {
          log('warn', `Plugin ${p.id}: its language could not be saved: ${errorForLog(e)}`)
          send(JSON.stringify({ jsonrpc: '2.0', id: call.id, error: { code: -32603, message: 'The language could not be saved.' } }))
        },
      )
      return
    }
    if (method === 'hew.ui.sheet.refresh') {
      const sheet = ((JSON.parse(call.frame) as { params?: { sheet?: unknown } }).params ?? {}).sheet
      const declared = (p.manifest.contributes?.sheets ?? []).some((s) => s.id === sheet)
      if (!declared) return refuse('unknown_sheet', "The plugin's manifest declares no such sheet.")
      env.onSheetRefresh?.(p.id, sheet as string)
      return ok({})
    }
    const notInShop = UI_NOT_IN_SHOP[method]
    if (viewer && notInShop !== undefined) {
      if (method === 'hew.ui.open') limitedToast(p, noWindowInShopText(shownName(p)))
      return refuse('not_available_in_shop', notInShop)
    }
    if ((method === 'hew.ui.ask' || method === 'hew.ui.open_url') && env.sheets === undefined) return send(call.kernelReply)
    const sheets = env.sheets as PluginSheets
    // `close`, `window.set` and `window.focus` then find nothing open.
    if (method === 'hew.ui.open' && windowsRefused()) return refuse('host_capability_missing', windowsRefusal())
    const params = ((JSON.parse(call.frame) as { params?: unknown }).params ?? {}) as Record<string, unknown>

    switch (method) {
      case 'hew.ui.toast': {
        const text = cleanText(String(params.text), MAX_TOAST_CHARS)
        const kind = (params.kind ?? 'info') as ToastOptions['kind']
        if (text !== '') limitedToast(p, text, { from: shownName(p), kind })
        return ok({})
      }
      case 'hew.ui.ask': {
        if (openSheets.has(`${p.id} ask`)) return refuse('request_pending', 'This plugin already has a form open.')
        const request: AskRequest = {
          plugin: p.id,
          pluginName: shownName(p),
          title: cleanText(String(params.title), MAX_LABEL_CHARS),
          fields: (params.fields as AskField[]).map((field) => ({
            ...field,
            label: cleanText(field.label, MAX_LABEL_CHARS) || field.id,
            ...(typeof field.placeholder === 'string' ? { placeholder: cleanText(field.placeholder, MAX_LABEL_CHARS) } : {}),
          })),
          buttons: askButtons(params.buttons),
        }
        return showSheet<AskAnswer>(p, realm, 'ask', call.forward, (signal) => sheets.ask(request, signal), { cancelled: true }, (answer) =>
          ok('values' in answer ? { values: answer.values } : { cancelled: true }),
        )
      }
      case 'hew.ui.open_url': {
        const address = webAddress(String(params.url))
        if ('refusal' in address) return refuse(address.refusal, URL_REFUSALS[address.refusal])
        // Before the activation, which a call that cannot be shown keeps.
        if (openSheets.has(`${p.id} url`)) return refuse('request_pending', 'This plugin is already asking to open a web page.')
        if (!takeActivation(p, realm)) return refuse('no_user_activation', NO_ACTIVATION_URL)
        return showUrlSheet(p, realm, sheets, address.url, call.forward, (opened) => ok({ opened }))
      }
    }

    const window = String(params.window)
    if (declaredWindow(p.manifest, window) === null) return refuse('unknown_window', "The plugin's manifest declares no such window.")
    const entry = windows.get(p.id)?.get(window)
    if (method === 'hew.ui.open') {
      const text = windowParams(params.params)
      if (text === null) return invalid(`\`params\` must be at most ${MAX_WINDOW_PARAMS} characters of JSON`)
      void openEntry(p, window, text)
      return ok({})
    }
    if (method === 'hew.ui.close') {
      closeWindow(p.id, window, 'plugin')
      return ok({ closed: entry !== undefined })
    }
    if (entry === undefined) return refuse('window_not_open', 'The window is not open.')
    if (method === 'hew.ui.window.focus') {
      focusWindow(p.id, window)
      return ok({})
    }
    const change: WindowChange = {}
    if (params.size !== undefined) change.size = params.size as WindowChange['size']
    if (params.position !== undefined) change.position = params.position as WindowChange['position']
    if (typeof params.title === 'string') {
      const title = cleanText(params.title, MAX_LABEL_CHARS)
      if (title !== '') entry.title = change.title = title
    }
    showWindows()
    guardedHost(() => env.windowLayer?.set(p.id, window, change))
    ok({})
  }

  /** A form's `[accept, cancel]`, cleaned; null for Hew's own, which also
   *  stands for a pair with a label that cleans away. */
  function askButtons(given: unknown): [string, string] | null {
    if (!Array.isArray(given)) return null
    const [accept, cancel] = given.map((b) => cleanText(String(b), MAX_BUTTON_CHARS))
    return accept && cancel ? [accept, cancel] : null
  }

  function showUrlSheet(
    p: Tracked,
    realm: LiveRealm,
    sheets: PluginSheets,
    url: string,
    forward: OpenForward | undefined,
    done: (opened: boolean) => void,
  ): void {
    const request: OpenUrlRequest = { plugin: p.id, pluginName: shownName(p), url }
    showSheet<boolean>(p, realm, 'url', forward, (signal) => sheets.openUrl(request, signal), false, (opened) => done(opened === true))
  }

  /** A link followed in a window: `hew.ui.open_url`'s checks and sheet. The
   *  page hears nothing back; a refusal is one line in the plugin's log. */
  function surfaceLink(p: Tracked, entry: OpenWindow, s: LiveSurface, text: string): void {
    const refused = (why: string): void => log('warn', `Plugin ${p.id} ${p.version}: a link in its window ${entry.id} was not opened: ${why}`)
    const sheets = env.sheets
    if (sheets === undefined) return refused('Hew cannot open web pages here.')
    const address = webAddress(text)
    if ('refusal' in address) return refused(URL_REFUSALS[address.refusal])
    if (openSheets.has(`${p.id} url`)) return refused('Hew is already asking about a web page for this plugin.')
    if (!takeActivation(p, s.realm)) return refused(NO_ACTIVATION_URL)
    showUrlSheet(p, s.realm, sheets, address.url, undefined, () => {})
  }

  /**
   * A request with bytes beside it (CB-SURFACE-CONTRACT.md 8.2): the
   * forward it names, the most its command may carry, then the bytes the
   * realm has outstanding. The frame then goes to the kernel as a bus
   * frame would, and the kernel's answer goes back. Its bytes count as
   * outstanding until that answer is posted; a realm that goes takes its
   * count with it.
   */
  function onBusBytes(p: Tracked, gen: number, realm: LiveRealm, m: Extract<RealmToHost, { t: 'bus_bytes' }>): void {
    const named = namedForward(p, gen, realm, m.frame, m.forward)
    if (named === null) return
    // Checked on arrival: one of `BYTES_COMMANDS`, with an id.
    const method = frameMethod(m.frame) as string
    const command = BYTES_COMMANDS[method]
    const length = m.bytes.byteLength
    const refuse = (name: string, explanation: string, detail: Record<string, unknown>): void => {
      const reply = refusedFrame(m.frame, method, name, explanation, detail)
      if (reply !== undefined) post(p, { t: 'bus', frame: reply })
    }
    if (length > command.maxBytes) return refuse(command.refusal, command.explanation, { limit_bytes: command.maxBytes })
    if (realm.outstanding + length > OUTSTANDING_BYTES) {
      return refuse('files_quota_exceeded', 'The plugin has too much data waiting to be handled. Try again when its earlier calls are done.', {
        limit_bytes: OUTSTANDING_BYTES,
      })
    }
    realm.outstanding += length
    realm.waiting++
    const done = (): void => {
      realm.waiting--
      realm.outstanding -= length
    }
    dispatch(realm.conn, m.frame, named.stamp).then(
      (reply) => {
        const performs = method === 'hew.files.write' || method === 'hew.files.view_pdf' ? env.files !== undefined : env.clipboard !== undefined
        const wanted = performs && reply !== undefined && p.gen === gen && p.realm === realm ? wantsHost(reply) : null
        if (wanted === null) {
          done()
          if (p.gen === gen && reply !== undefined) post(p, { t: 'bus', frame: reply })
          return
        }
        // The bytes stay outstanding until the effect's answer is posted.
        void bytesEffect(p, gen, realm, { method, frame: m.frame, id: wanted.id, forward: named.open }, m.bytes).then(done, (e: unknown) => {
          done()
          log('error', `a call from ${p.id} failed in the host: ${errorForLog(e)}`)
        })
      },
      (e: unknown) => {
        done()
        log('error', `a call from ${p.id} failed in the host: ${errorForLog(e)}`)
      },
    )
  }

  // ------------------------------------------- hew.files and hew.clipboard
  /** The manifest's formats named by `ids`, in the order named, with their
   *  labels as shown; or why they cannot be offered. */
  function namedFormats(
    p: Tracked,
    kind: 'exportFormats' | 'importFormats',
    ids: unknown,
  ): { id: string; label: string; extensions: string[] }[] | 'files_format_unknown' | 'files_extension_refused' {
    if (!Array.isArray(ids) || ids.length === 0) return 'files_format_unknown'
    const declared: { id: string; label: LocalizableString; extension?: string; extensions?: string[] }[] = p.manifest.contributes?.[kind] ?? []
    const out: { id: string; label: string; extensions: string[] }[] = []
    for (const id of ids) {
      const format = declared.find((f) => f.id === id)
      if (format === undefined) return 'files_format_unknown'
      const extensions = kind === 'exportFormats' ? [format.extension ?? ''] : (format.extensions ?? [])
      // The manifest parser refuses these too.
      if (extensions.some((e) => isExecutableName(`x.${e}`))) return 'files_extension_refused'
      out.push({ id: format.id, label: cleanText(localText(format.label, langOf(p.id), format.id), MAX_FORMAT_LABEL_CHARS) || format.id, extensions })
    }
    return out
  }

  /** What became of a file panel: its answer, its failure, or nothing
   *  because the host stopped waiting. */
  type PanelOutcome<A> = { answer: A } | { error: unknown } | { gaveUp: true }

  /**
   * Shows a file panel for `p`, the only one of the plugin's until the
   * panel itself answers (a native panel cannot always be taken down). The
   * realm is not unloaded for idleness while the host waits, and the clock
   * of the forward it was asked in is stopped. The host stops waiting when
   * the realm goes, when the forward is given up, and after `decisionMs`;
   * `done` is called once.
   */
  function showPanel<A>(p: Tracked, realm: LiveRealm, forward: OpenForward | undefined, show: (signal: AbortSignal) => Promise<A>, done: (outcome: PanelOutcome<A>) => void): void {
    const abort = new AbortController()
    let waiting = true
    const close = (outcome: PanelOutcome<A>): void => {
      if (!waiting) return
      waiting = false
      clearTimeout(limit)
      panelWaits.delete(p.id)
      forward?.givingUp.delete(abandon)
      realm.requests--
      forward?.resume()
      done(outcome)
    }
    const abandon = (): void => {
      abort.abort()
      close({ gaveUp: true })
    }
    openPanels.add(p.id)
    panelWaits.set(p.id, abandon)
    forward?.givingUp.add(abandon)
    realm.requests++
    forward?.pause()
    const limit = setTimeout(() => guardedHost(abandon), timings.decisionMs)
    let shown: Promise<A>
    try {
      shown = show(abort.signal)
    } catch (e) {
      shown = Promise.reject(e)
    }
    shown.then(
      (answer) => {
        openPanels.delete(p.id)
        guardedHost(() => close({ answer }))
      },
      (error: unknown) => {
        openPanels.delete(p.id)
        guardedHost(() => {
          if (waiting) log('warn', `Plugin ${p.id}: a file dialog failed: ${errorForLog(error)}`)
          close({ error })
        })
      },
    )
  }

  /** `hew.files.save_target`, `hew.files.open` and
   *  `hew.clipboard.read_text`. Everything that refuses without showing
   *  anything comes before the activation, which such a call keeps. */
  function ioEffect(p: Tracked, gen: number, realm: LiveRealm, call: HostCall): void {
    const { method } = call
    const reply = answers(p, gen, realm, call)
    const params = ((JSON.parse(call.frame) as { params?: unknown }).params ?? {}) as Record<string, unknown>

    if (method === 'hew.clipboard.read_text') {
      const clipboard = env.clipboard
      if (clipboard === undefined) return reply.send(call.kernelReply)
      if (!takeActivationOnce(p, realm, call.forward, 'clipboard')) return reply.refuse('no_user_activation', NO_ACTIVATION_CLIPBOARD)
      realm.requests++
      void (async () => clipboard.readText(p.id))().then(
        (text) => {
          realm.requests--
          // The length first: no encoding of text far over the limit.
          const limit = BYTES_COMMANDS['hew.clipboard.write_text'].maxBytes
          if (text.length > limit || utf8Length(text) > limit) return reply.refuse('clipboard_too_large')
          reply.ok({ text })
        },
        () => {
          realm.requests--
          reply.refuse('clipboard_unavailable')
        },
      )
      return
    }

    const files = env.files
    if (files === undefined) return reply.send(call.kernelReply)
    const saving = method === 'hew.files.save_target'
    const formats = namedFormats(p, saving ? 'exportFormats' : 'importFormats', params.formats)
    if (typeof formats === 'string') return reply.refuse(formats)
    if (openPanels.has(p.id)) return reply.refuse('request_pending')
    // With no dialog to stand in front of the person, one act saves one
    // file (R44).
    const download = saving && files.savesWithoutDialog?.() === true
    const acted = download ? takeActivationOnce(p, realm, call.forward, 'download') : takeActivation(p, realm)
    if (!acted) return reply.refuse('no_user_activation', NO_ACTIVATION_FILES)

    if (saving) {
      const epoch = documentEpoch
      const request = {
        plugin: p.id,
        suggestedName: sanitizeSuggestedName(String(params.suggested_name)),
        formats: formats.map((f) => ({ id: f.id, label: f.label, extension: f.extensions[0] })),
      }
      return showPanel<SaveTargetAnswer>(p, realm, call.forward, (signal) => files.saveTarget(request, signal), (outcome) => {
        if ('gaveUp' in outcome) return reply.ok({ cancelled: true })
        if ('error' in outcome) {
          const name = toPluginError(outcome.error).refusal
          if (name === 'no_user_activation') return reply.refuse(name, NO_ACTIVATION_BROWSER)
          return reply.refuse(name === 'files_extension_refused' ? 'files_extension_refused' : 'save_failed')
        }
        const chosen = outcome.answer
        if (chosen.cancelled) return reply.ok({ cancelled: true })
        if (!reply.live()) return
        // The chosen name decides, among the formats it can be.
        const fitting = formats.filter((f) => formatForName(chosen.name, [f]) !== null)
        const format = fitting.find((f) => f.id === chosen.formatId) ?? fitting[0]
        if (format === undefined) return reply.refuse('files_extension_refused')
        const now = sched.now()
        for (const [token, held] of realm.saveTokens) if (now > held.expires) realm.saveTokens.delete(token)
        const token = newToken()
        realm.saveTokens.set(token, { target: chosen.target, epoch, expires: now + SAVE_TOKEN_MS })
        reply.ok({ cancelled: false, token, format_id: format.id })
      })
    }

    const multiple = params.multiple === true
    const request = { plugin: p.id, formats, multiple }
    showPanel<OpenFilesAnswer>(p, realm, call.forward, (signal) => files.open(request, signal), (outcome) => {
      if ('gaveUp' in outcome) return reply.ok({ cancelled: true })
      if ('error' in outcome) {
        const name = toPluginError(outcome.error).refusal
        if (name === 'no_user_activation') return reply.refuse(name, NO_ACTIVATION_BROWSER)
        return reply.refuse(name === 'files_too_large' || name === 'files_too_many' || name === 'files_extension_refused' ? name : 'files_read_failed')
      }
      if (outcome.answer.cancelled) return reply.ok({ cancelled: true })
      if (reply.live()) handOver(p, realm, call, formats, outcome.answer.files)
    })
  }

  /** Answers `hew.files.open` with what was read: all of it, or nothing and
   *  why. */
  function handOver(
    p: Tracked,
    realm: LiveRealm,
    call: HostCall,
    formats: { id: string; extensions: string[] }[],
    picked: { name: string; bytes: ArrayBuffer }[],
  ): void {
    const reply = answers(p, p.gen, realm, call)
    if (picked.length > MAX_OPEN_FILES) return reply.refuse('files_too_many')
    const files: { name: string; format_id: string; buffer: number }[] = []
    let total = 0
    for (const [index, file] of picked.entries()) {
      const name = baseName(file.name)
      const format = formatForName(name, formats)
      if (format === null) return reply.refuse('files_extension_refused')
      total += file.bytes.byteLength
      if (file.bytes.byteLength > MAX_OPEN_FILE_BYTES || total > MAX_OPEN_PICK_BYTES) return reply.refuse('files_too_large')
      files.push({ name, format_id: format.id, buffer: index })
    }
    // Outstanding until the reply is posted, which is at once.
    if (realm.outstanding + total > OUTSTANDING_BYTES) return reply.refuse('files_quota_exceeded')
    const buffers = picked.map((f) => f.bytes)
    post(p, { t: 'bus_bytes', frame: JSON.stringify({ jsonrpc: '2.0', id: call.id, result: { cancelled: false, files } }), buffers }, [...buffers])
  }

  /** `hew.files.write` and `hew.clipboard.write_text`, with their bytes.
   *  Resolves once the answer is posted. */
  async function bytesEffect(p: Tracked, gen: number, realm: LiveRealm, call: { method: string; frame: string; id: unknown; forward?: OpenForward }, bytes: ArrayBuffer): Promise<void> {
    const reply = answers(p, gen, realm, call)
    if (call.method === 'hew.files.view_pdf') return viewPdf(p, realm, call, bytes, reply)
    const invalid = (message: string): void => reply.send(JSON.stringify({ jsonrpc: '2.0', id: call.id, error: { code: -32602, message } }))
    if (call.method === 'hew.clipboard.write_text') {
      let text: string
      try {
        text = new TextDecoder('utf-8', { fatal: true, ignoreBOM: true }).decode(bytes)
      } catch {
        return invalid('the clipboard text must be UTF-8')
      }
      try {
        await env.clipboard!.writeText(p.id, text)
      } catch {
        return reply.refuse('clipboard_unavailable')
      }
      return reply.ok({})
    }
    const params = (JSON.parse(call.frame) as { params?: { token?: unknown } }).params
    const token = String(params?.token)
    const held = realm.saveTokens.get(token)
    // Spent before anything is awaited: a token writes once.
    realm.saveTokens.delete(token)
    if (held === undefined || held.epoch !== documentEpoch || sched.now() > held.expires) return reply.refuse('files_token_invalid')
    try {
      await env.files!.write(held.target, bytes)
    } catch (e) {
      // The plugin is told neither the path nor what the system said.
      log('warn', `Plugin ${p.id}: a file could not be written: ${errorForLog(e)}`)
      return reply.refuse('save_failed')
    }
    reply.ok({ saved: true })
  }

  /** `hew.files.view_pdf` (D50): the bytes are judged first, then the
   *  person's act, then the host shows the PDF. Answers once. */
  function viewPdf(
    p: Tracked,
    realm: LiveRealm,
    call: { frame: string; forward?: OpenForward },
    bytes: ArrayBuffer,
    reply: ReturnType<typeof answers>,
  ): void {
    const files = env.files as PluginFiles
    // "%PDF-", which a viewer wants at the very start.
    const head = new Uint8Array(bytes, 0, Math.min(bytes.byteLength, PDF_MAGIC.length))
    if (head.length < PDF_MAGIC.length || PDF_MAGIC.some((b, i) => head[i] !== b)) {
      return reply.refuse('not_a_pdf', 'The bytes are not a PDF: a PDF starts with %PDF-.')
    }
    if (openPanels.has(p.id)) return reply.refuse('request_pending')
    // One act shows one PDF, as one act saves one file with no dialog
    // (R44): the desktop opens a viewer with no dialog in front of it.
    if (!takeActivationOnce(p, realm, call.forward, 'download')) return reply.refuse('no_user_activation', NO_ACTIVATION_FILES)
    const params = (JSON.parse(call.frame) as { params?: { name?: unknown } }).params ?? {}
    const request = { plugin: p.id, name: withPdfExtension(String(params.name)), bytes }
    showPanel<ViewPdfAnswer>(p, realm, call.forward, (signal) => files.viewPdf(request, signal), (outcome) => {
      if ('gaveUp' in outcome) return reply.ok({ cancelled: true })
      if ('error' in outcome) {
        const name = toPluginError(outcome.error).refusal
        if (name === 'no_user_activation') return reply.refuse(name, NO_ACTIVATION_BROWSER)
        return reply.refuse('save_failed')
      }
      const unopened = outcome.answer.unopened
      if (unopened !== undefined) {
        // Saved, but no program could open it: the person is told where it
        // is; the plugin only that it was saved and not shown.
        guardedHost(() => env.toast(pdfUnopenedText(unopened), { from: shownName(p), kind: 'warning' }))
        return reply.refuse('save_failed', PDF_UNOPENED)
      }
      reply.ok(outcome.answer.cancelled ? { cancelled: true } : {})
    })
  }

  // ------------------------------------------------------------- storage
  const refusalName = (e: unknown): string => {
    const name = toPluginError(e).refusal
    return REFUSAL_NAME.test(name) ? name : 'storage_unavailable'
  }

  /** One pending write, handed to the store. */
  const writeOne = (p: Tracked, w: PendingWrite): Promise<void> => {
    if (w.scope === 'plugin') return w.value === null ? env.storage.delete(p.id, w.key) : env.storage.set(p.id, w.key, w.value)
    const doc = w.doc as string
    return w.value === null ? env.storage.docDelete(p.id, doc, w.key) : env.storage.docSet(p.id, doc, w.key, w.value)
  }

  /**
   * Hands the writes not yet made to the store, as one batch after every
   * earlier one, so writes to one plugin's storage land in the order the
   * plugin made them, each under the document it was made for. Resolves
   * once this batch and every earlier one is done. Each write's failure
   * goes to the requests that made it; a carried write that fails is kept
   * (`unmigrated`) for reads and tried again with the plugin's next write.
   */
  function flushWrites(p: Tracked): Promise<void> {
    if (p.writeTimer !== null) {
      clearTimeout(p.writeTimer)
      p.writeTimer = null
    }
    if (p.writes.size === 0) return p.flushed
    const batch = [...p.writes.values()]
    p.writes.clear()
    p.flushed = p.flushed
      .then(async () => {
        for (const w of batch) {
          let error: string | null = null
          try {
            await writeOne(p, w)
          } catch (e) {
            error = refusalName(e)
          }
          if (error !== null && w.carried && w.value !== null && !p.writes.has(slotOf(w.scope, w.doc, w.key))) {
            const kept = p.unmigrated.get(w.doc as string) ?? new Map<string, string>()
            kept.set(w.key, w.value)
            p.unmigrated.set(w.doc as string, kept)
            log('warn', `Plugin ${p.id}: data kept for an unsaved document could not be written under its new id yet (${error}); it is tried again with the next write.`)
          }
          for (const done of w.waiters) done(error)
        }
      })
      .catch((e: unknown) => log('error', `writing the storage of ${p.id} failed in the host: ${errorForLog(e)}`))
    return p.flushed
  }

  /** Queues a write; the store gets it with the others after the debounce. */
  function queueWrite(p: Tracked, w: Omit<PendingWrite, 'waiters'>, waiter?: (error: string | null) => void): void {
    // Carried data that could not be written yet goes first, so a later
    // write of the same key still wins.
    if (p.unmigrated.size > 0) {
      const retry = p.unmigrated
      p.unmigrated = new Map()
      for (const [doc, kept] of retry) {
        for (const [key, value] of kept) {
          const slot = slotOf('document', doc, key)
          if (!p.writes.has(slot)) p.writes.set(slot, { scope: 'document', doc, key, value, waiters: [], carried: true })
        }
      }
    }
    const slot = slotOf(w.scope, w.doc, w.key)
    const entry = p.writes.get(slot) ?? { ...w, waiters: [] }
    // Re-inserted, so the batch keeps the order of the latest writes.
    p.writes.delete(slot)
    entry.value = w.value
    entry.carried = w.carried && entry.waiters.length === 0
    if (waiter !== undefined) entry.waiters.push(waiter)
    p.writes.set(slot, entry)
    if (w.scope === 'document') p.unmigrated.get(w.doc as string)?.delete(w.key)
    p.writeTimer ??= setTimeout(() => void flushWrites(p), timings.storageDebounceMs)
  }

  // ------------------------------------------------------ the document
  /**
   * The document this window has now, as plugin storage knows it: its
   * persistent id (the `.hew` file's, made by its first save), or null
   * while it has none. A document without an id keeps each plugin's
   * document storage here, in memory, until its first save carries it
   * under the new id; a new or opened document starts a new session.
   */
  interface DocSession {
    id: string | null
    /** By plugin id: key to value, and the JSON size of the whole. */
    data: Map<string, { values: Map<string, string>; bytes: number }>
    /** The session a close leaves (see `documentClosed`): it belongs to no
     *  document, so no save carries its data anywhere. */
    throwaway?: true
  }
  const currentDocumentId = (): string | null => {
    try {
      const id = (env.scene() as unknown as { document_id?: () => string | undefined } | null)?.document_id?.()
      return typeof id === 'string' && DOCUMENT_ID.test(id) ? id : null
    } catch {
      return null
    }
  }
  let session: DocSession = { id: currentDocumentId(), data: new Map() }
  /**
   * The count of document changes (`DocumentEpoch`): bumped whenever
   * document storage starts to mean another document (one opened or made,
   * or a save that moves a saved document to another id). A realm stamps
   * each document storage call with the epoch it last heard (in `hello`
   * and each `document` message), and a call stamped with an older one is
   * refused `document_changed`, nothing done: it was made for a document
   * this window no longer has, and handling it now would put it in the
   * new one. The first save of a document does not bump it: the data the
   * session held moves to the id that save gives, so a call made before
   * the save is still for the right document.
   */
  let documentEpoch = 0

  /** A close's news still to be told (see `documentClosed`). */
  let closeUntold = false
  /** Tells every realm that has started which document it has now. */
  const tellDocument = (): void => {
    closeUntold = false
    for (const p of plugins.values()) if (p.realm !== null) post(p, { t: 'document', document_id: session.id, epoch: documentEpoch })
  }

  /**
   * The document closed, and no other has opened yet (a `.skp` import
   * closes the old document and announces the new one only when the
   * import ends). Writes on their way land under the closed document,
   * and document storage then means no document: calls made before are
   * refused `document_changed`, and calls made after go to a throwaway
   * session, with no id, that the next opened document replaces. The
   * realms are told after the current task, and only if no document was
   * opened in it meanwhile: an ordinary open (closed, then opened) tells
   * them once, of the new document.
   */
  function documentClosed(): void {
    for (const p of plugins.values()) void flushWrites(p)
    session = { id: null, data: new Map(), throwaway: true }
    documentEpoch++
    closeUntold = true
    queueMicrotask(() => {
      if (closeUntold && !disposed) tellDocument()
    })
  }

  /** A new or opened document: writes on their way still land under the
   *  document they were made for, the unsaved one's data is dropped, and
   *  every realm is told. */
  function documentOpened(id: string | null): void {
    for (const p of plugins.values()) void flushWrites(p)
    session = { id, data: new Map() }
    documentEpoch++
    tellDocument()
  }

  /**
   * A save. The first save of a document gives it its id: what the plugins
   * kept for it in memory is written under that id, key by key (a key
   * already stored there is overwritten), before any realm is told the id.
   * A write that fails is kept and tried again (see `flushWrites`). The
   * throwaway session a close leaves is never carried: a save that comes
   * while it is current starts a new session for the saved id, and what
   * the throwaway held is dropped.
   */
  async function documentSaved(id: string | null): Promise<void> {
    if (id === null || id === session.id) return
    const before = session
    session = { id, data: new Map() }
    const carry = before.id === null && before.throwaway !== true
    // A saved document that now has another id, or one saved after a
    // close, is another document for storage; the first save of an
    // unsaved one keeps its epoch (above).
    if (!carry) documentEpoch++
    if (carry) {
      const waits: Promise<void>[] = []
      for (const [pluginId, kept] of before.data) {
        const p = plugins.get(pluginId)
        if (p === undefined) continue
        for (const [key, value] of kept.values) queueWrite(p, { scope: 'document', doc: id, key, value, carried: true })
        waits.push(flushWrites(p))
      }
      await Promise.all(waits)
      // Another document came while the data was written: its realms were
      // told already.
      if (session.id !== id) return
    }
    tellDocument()
  }

  const unregisterLifecycle = registerBroadcastSink((frame) => {
    guardedHost(() => {
      const parsed = JSON.parse(frame) as { method?: unknown; params?: { document_id?: unknown } }
      const raw = parsed.params?.document_id
      const id = typeof raw === 'string' && DOCUMENT_ID.test(raw) ? raw : null
      if (parsed.method === 'hew.event.document_opened') documentOpened(id)
      else if (parsed.method === 'hew.event.document_closed') documentClosed()
      else if (parsed.method === 'hew.event.document_saved') void documentSaved(id)
    })
  })

  /** Document storage while the document has no id: in memory, here. */
  function sessionStorage(p: Tracked, m: Extract<RealmToHost, { t: 'storage' }>, reply: (msg: HostToRealm) => void): void {
    const kept = session.data.get(p.id) ?? { values: new Map<string, string>(), bytes: 2 }
    const entryBytes = (key: string, value: string): number => utf8Length(JSON.stringify(key)) + utf8Length(JSON.stringify(value)) + 2
    const key = m.key as string
    switch (m.op) {
      case 'get':
        return reply({ t: 'storage_reply', id: m.id, scope: 'document', ok: true, value: kept.values.get(key) ?? null })
      case 'list':
        return reply({ t: 'storage_reply', id: m.id, scope: 'document', ok: true, keys: [...kept.values.keys()].sort(compareCodePoints) })
      case 'set': {
        const value = m.value as string
        const old = kept.values.get(key)
        const bytes = kept.bytes - (old === undefined ? 0 : entryBytes(key, old)) + entryBytes(key, value)
        if (bytes > SESSION_STORAGE_BYTES) return reply({ t: 'storage_reply', id: m.id, scope: 'document', ok: false, error: 'storage_quota' })
        kept.values.set(key, value)
        kept.bytes = bytes
        session.data.set(p.id, kept)
        return reply({ t: 'storage_reply', id: m.id, scope: 'document', ok: true })
      }
      case 'delete': {
        const old = kept.values.get(key)
        if (old !== undefined) {
          kept.values.delete(key)
          kept.bytes -= entryBytes(key, old)
        }
        return reply({ t: 'storage_reply', id: m.id, scope: 'document', ok: true })
      }
    }
  }

  function onStorage(p: Tracked, gen: number, realm: LiveRealm, m: Extract<RealmToHost, { t: 'storage' }>): void {
    if (realm.storageIds.has(m.id)) return violation(p, gen, 'the plugin reused a storage request id')
    if (realm.storageIds.size >= 64) return violation(p, gen, 'the plugin has too many storage requests open')
    realm.storageIds.add(m.id)
    const scope = m.scope ?? 'plugin'
    const reply = (msg: HostToRealm): void => {
      realm.storageIds.delete(m.id)
      if (p.gen === gen) post(p, msg)
    }
    const fail = (e: unknown): void => reply({ t: 'storage_reply', id: m.id, scope, ok: false, error: refusalName(e) })
    // Made for a document this window no longer has: refused, nothing done.
    if (scope === 'document' && m.epoch !== documentEpoch) return reply({ t: 'storage_reply', id: m.id, scope, ok: false, error: 'document_changed' })
    // A value no store can keep (a lone surrogate: the SDK's JSON never
    // has one, only a raw message can): refused by name here, before
    // either store (or the unsaved document's session) sees it, so the
    // web and the desktop answer alike.
    if (m.op === 'set' && !wellFormed(m.value as string)) return reply({ t: 'storage_reply', id: m.id, scope, ok: false, error: 'storage_value_invalid' })
    // The document the request is for: the one the window has now, which
    // is the one it was made for (same epoch).
    const doc = scope === 'document' ? session.id : null
    if (scope === 'document' && doc === null) return sessionStorage(p, m, reply)
    switch (m.op) {
      case 'get': {
        const key = m.key as string
        const pending = p.writes.get(slotOf(scope, doc, key))
        if (pending !== undefined) {
          reply({ t: 'storage_reply', id: m.id, scope, ok: true, value: pending.value })
          return
        }
        const kept = doc === null ? undefined : p.unmigrated.get(doc)?.get(key)
        if (kept !== undefined) {
          reply({ t: 'storage_reply', id: m.id, scope, ok: true, value: kept })
          return
        }
        // After the batches already handed to the store, so the read sees
        // every earlier write (or, when one failed, what is really stored).
        p.flushed
          .then(() => (doc === null ? env.storage.get(p.id, key) : env.storage.docGet(p.id, doc, key)))
          .then((value) => reply({ t: 'storage_reply', id: m.id, scope, ok: true, value }), fail)
        return
      }
      case 'set':
      case 'delete': {
        queueWrite(p, { scope, doc, key: m.key as string, value: m.op === 'set' ? (m.value as string) : null, carried: false }, (error) =>
          reply(error === null ? { t: 'storage_reply', id: m.id, scope, ok: true } : { t: 'storage_reply', id: m.id, scope, ok: false, error }),
        )
        return
      }
      case 'list':
        flushWrites(p)
          .then(() => (doc === null ? env.storage.list(p.id) : env.storage.docList(p.id, doc)))
          .then((keys) => {
            const kept = doc === null ? undefined : p.unmigrated.get(doc)
            const all = kept === undefined || kept.size === 0 ? keys : [...new Set([...keys, ...kept.keys()])].sort(compareCodePoints)
            reply({ t: 'storage_reply', id: m.id, scope, ok: true, keys: all })
          }, fail)
        return
    }
  }

  // --------------------------------------------------------------- files
  /** Package bytes `realm` had read for it in the last second. */
  const filesReadLastSecond = (realm: FileServing): number => {
    const now = sched.now()
    while (realm.fileReads.length > 0 && now - realm.fileReads[0].at >= 1000) realm.fileReads.shift()
    let total = 0
    for (const r of realm.fileReads) total += r.bytes
    return total
  }

  /**
   * Package files for the realm. Requests are served one at a time; each
   * path is read once however often it is named, and is answered once,
   * among the entries or the missing; a request carries at most
   * `FILES_BYTES_PER_REQUEST`, and a realm has at most
   * `FILES_BYTES_PER_SECOND` read for it in any second. What is over a
   * bound is answered missing.
   */
  function onFiles(p: Tracked, gen: number, realm: LiveRealm, m: Extract<RealmToHost, { t: 'files' }>): void {
    serveFiles(p, gen, realm, realm, m, 'the plugin', (reply, transfer) => post(p, reply, transfer))
  }

  /** Serves a file request of a realm or a window (`asker`, whose ids;
   *  `who`, its name) in the realm's line (`realm`); `answer` is called
   *  with the reply while `p` has not been torn down. */
  function serveFiles(
    p: Tracked,
    gen: number,
    asker: { fileIds: Set<number> },
    realm: FileServing,
    m: { id: number; paths: string[] },
    who: string,
    answer: (reply: Extract<HostToRealm, { t: 'files' }>, transfer: Transferable[]) => void,
  ): void {
    if (asker.fileIds.has(m.id)) return violation(p, gen, `${who} reused a file request id`)
    if (asker.fileIds.size >= 16) return violation(p, gen, `${who} has too many file requests open`)
    asker.fileIds.add(m.id)
    realm.files = realm.files.then(async () => {
      const entries: { path: string; bytes: ArrayBuffer }[] = []
      const missing: string[] = []
      const seen = new Set<string>()
      let total = 0
      for (const path of m.paths) {
        if (seen.has(path)) continue
        seen.add(path)
        const rel = packagePath(path)
        if (rel === null || p.gen !== gen || filesReadLastSecond(realm) >= FILES_BYTES_PER_SECOND) {
          missing.push(path)
          continue
        }
        try {
          const bytes = await env.store.readFile(p.id, rel)
          realm.fileReads.push({ at: sched.now(), bytes: bytes.byteLength })
          if (bytes.byteLength > LIMITS.transferBytes || total + bytes.byteLength > FILES_BYTES_PER_REQUEST || filesReadLastSecond(realm) > FILES_BYTES_PER_SECOND) {
            missing.push(path)
            continue
          }
          total += bytes.byteLength
          entries.push({ path, bytes })
        } catch {
          missing.push(path)
        }
      }
      asker.fileIds.delete(m.id)
      if (p.gen === gen) answer({ t: 'files', id: m.id, entries, missing }, entries.map((e) => e.bytes))
    }).catch((e: unknown) => {
      asker.fileIds.delete(m.id)
      log('error', `a file request from ${p.id} failed in the host: ${errorForLog(e)}`)
      // The plugin's request is still answered: everything missing.
      if (p.gen === gen) answer({ t: 'files', id: m.id, entries: [], missing: [...new Set(m.paths)] }, [])
    })
  }

  // ------------------------------------------------------------- windows
  /** The window `id` that `p`'s manifest declares, or null. */
  function declaredWindow(manifest: PluginManifest, id: string): WindowContribution | null {
    const list = manifest.contributes?.windows
    if (!Array.isArray(list)) return null
    return list.find((w): w is WindowContribution => typeof w === 'object' && w !== null && w.id === id) ?? null
  }

  const unitsMessage = (): UnitsMessage => {
    const units = env.units?.() ?? { format: 'm' as const, precision: 3, locale: env.locale() }
    return { t: 'units', format: units.format, precision: units.precision, locale: units.locale }
  }

  const themeMessage = (): ThemeMessage => ({ t: 'theme', theme: env.theme(), tokens: env.themeTokens?.() ?? {} })

  /** Where an open window stands, as the window layer is told. */
  const rowState = (p: Tracked, entry: OpenWindow): PluginWindowRow['state'] => {
    if (p.state === 'blocked') return 'blocked'
    if (p.state === 'crashed' || entry.halted || entry.surface?.stopped === true) return 'stopped'
    return entry.surface?.ready === true ? 'running' : 'starting'
  }

  /** The window's title as shown: what the plugin set, else the manifest's,
   *  cleaned, else its id. */
  const windowTitle = (p: Tracked, entry: OpenWindow): string => {
    if (entry.title !== null) return entry.title
    const declared = declaredWindow(p.manifest, entry.id)
    return (declared === null ? '' : cleanText(localText(declared.title, langOf(p.id), entry.id), MAX_WINDOW_TITLE_CHARS)) || entry.id
  }

  /** The rows the layer was last told, as JSON. */
  let rowsShown = '[]'
  function showWindows(): void {
    const layer = env.windowLayer
    if (layer === undefined) return
    const rows: { order: number; row: PluginWindowRow }[] = []
    for (const [id, list] of windows) {
      const p = plugins.get(id)
      if (p === undefined) continue
      for (const entry of list.values()) {
        const state = rowState(p, entry)
        const line = listBlockLine(p)
        rows.push({
          order: entry.order,
          row: {
            plugin: id,
            window: entry.id,
            pluginName: shownName(p),
            title: windowTitle(p, entry),
            state,
            blocked: state === 'blocked' ? p.blocked : null,
            ...(line === undefined ? {} : { blockedLine: line }),
            ...(state === 'stopped' && p.state === 'crashed' && stopNotices.has(p) ? { notice: stopNotices.get(p) } : {}),
          },
        })
      }
    }
    const list = rows.sort((a, b) => a.order - b.order).map((r) => r.row)
    const text = JSON.stringify(list)
    if (text === rowsShown) return
    rowsShown = text
    guardedHost(() => layer.show(list))
  }

  const focusWindow = (id: string, window: string): void => guardedHost(() => env.windowLayer?.focus(id, window))

  const postSurface = (s: LiveSurface, message: HostToSurface, transfer: Transferable[] = []): void => {
    try {
      s.channel.port.postMessage(message, transfer)
    } catch (e) {
      log('warn', `could not reach a plugin window: ${errorForLog(e)}`)
    }
  }

  /** Removes a window's frame and stops everything it had running; with
   *  `refocus`, as `SurfaceChannel.remove` says. */
  const dropSurface = (s: LiveSurface, refocus = false): void => {
    s.closed = true
    for (const t of s.timers) clearTimeout(t)
    s.timers = []
    if (s.focusCheck !== null) clearTimeout(s.focusCheck)
    s.focusCheck = null
    s.channel.port.onmessage = null
    s.channel.port.onmessageerror = null
    try {
      if (refocus) s.channel.remove(true)
      else s.channel.remove()
    } catch {
      /* already gone */
    }
    // A window that goes away sends no focus report of its own.
    noteFieldFocus()
  }

  async function openWindow(id: string, window: string, params?: unknown): Promise<void> {
    if (disposed) throw new Error('the plugin host has stopped')
    if (viewer) throw new Error('plugin windows cannot open in Shop Mode')
    if (windowsRefused()) throw new Error(windowsRefusal())
    const p = plugins.get(id)
    if (p === undefined) throw new Error(`there is no plugin ${id} here`)
    if (declaredWindow(p.manifest, window) === null) throw new Error(`${id} declares no window ${window}`)
    const text = windowParams(params)
    if (text === null) throw new Error(`a window's params must be JSON of at most ${MAX_WINDOW_PARAMS} characters`)
    if (windows.get(id)?.has(window) !== true && (p.state === 'crashed' || storeBlocked(p))) throw new Error(`${id} is stopped`)
    await openEntry(p, window, text)
  }

  /** A window's params as the JSON text the host keeps, or null. */
  function windowParams(params: unknown): string | null {
    let text: string | undefined
    try {
      text = JSON.stringify(params === undefined ? {} : params)
    } catch {
      text = undefined
    }
    return typeof text !== 'string' || !withinChars(text, MAX_WINDOW_PARAMS) ? null : text
  }

  /**
   * Lists `p`'s declared window `window` with `params` and starts its frame,
   * before returning (the promise is the start's). One already open is
   * brought forward and given the params; one left without a running page
   * gets a new frame when the plugin may run again.
   */
  function openEntry(p: Tracked, window: string, params: string): Promise<void> {
    if (windowsRefused()) return Promise.resolve()
    let list = windows.get(p.id)
    if (list === undefined) {
      list = new Map()
      windows.set(p.id, list)
    }
    let entry = list.get(window)
    if (entry !== undefined) {
      entry.params = params
      focusWindow(p.id, window)
      const s = entry.surface
      if (entry.halted || s?.stopped === true) {
        if (p.state === 'crashed' || storeBlocked(p)) return Promise.resolve()
        if (s !== null) dropSurface(s)
        entry.surface = null
      } else {
        if (s !== null && !s.closed) postSurface(s, { t: 'params', params })
        return Promise.resolve()
      }
    } else {
      entry = { id: window, params, surface: null, starting: null, halted: false, title: null, order: ++windowCount }
      list.set(window, entry)
    }
    return startSurface(p, entry)
  }

  /**
   * Starts a frame for `entry`: the plugin's realm first (started for it
   * when it does not run), then the window's page read from the package,
   * the frame and its handshake, and in one step `surface_open` to the
   * background and `surface_start`, `units` and `theme` to the frame, the
   * two ends of a new channel between them. A failure closes the window
   * (reason `host`) with one line in the log; the plugin runs on.
   */
  async function startSurface(p: Tracked, entry: OpenWindow): Promise<void> {
    if (entry.starting !== null || entry.surface !== null) return
    const token = {}
    entry.starting = token
    entry.halted = false
    showWindows()
    const current = (): boolean => entry.starting === token && windows.get(p.id)?.get(entry.id) === entry
    const failed = (message: string): void => {
      if (!current()) return
      entry.starting = null
      log('warn', `Plugin ${p.id} ${p.version}: the window ${entry.id} could not start: ${cleanText(message, 2_000)}`)
      closeWindow(p.id, entry.id, 'host')
    }

    const realm = await activate(p, 'surface')
    if (!current()) return
    if (realm === null || p.realm !== realm) {
      // A plugin that stopped or was blocked leaves its window open, under
      // the notice that says so.
      if (p.state !== 'crashed' && p.state !== 'blocked') return failed('the plugin did not start')
      entry.starting = null
      entry.halted = true
      showWindows()
      return
    }
    const gen = p.gen
    const declared = declaredWindow(p.manifest, entry.id)
    if (declared === null) return failed('the plugin no longer declares it')
    const path = typeof declared.html === 'string' ? packagePath(declared.html) : null
    if (path === null) return failed('its page is not a path in the package')
    let html: ArrayBuffer
    try {
      html = await env.store.readFile(p.id, path)
      // A buffer of another global (a store that answers from one) is
      // copied into one of this page's, which is what is transferred.
      if (!(html instanceof ArrayBuffer)) html = new Uint8Array(html).slice().buffer
    } catch (e) {
      return failed(`${path} could not be read (${toPluginError(e).message})`)
    }
    if (!current()) return
    // The realm went while the page was read: start over with the plugin
    // as it is now (a stopped one fails).
    if (p.gen !== gen || p.realm !== realm) {
      entry.starting = null
      return startSurface(p, entry)
    }
    if (html.byteLength > MAX_WINDOW_HTML) return failed(`${path} is larger than ${MAX_WINDOW_HTML >> 20} MiB`)
    if (env.openSurface === undefined) return failed('this window cannot show plugin windows')

    let surface: LiveSurface | null = null
    let channel: SurfaceChannel
    try {
      const title = windowTitle(p, entry)
      channel = await env.openSurface({ plugin: p.id, window: entry.id, title }, () => {
        if (surface !== null) guardedHost(() => navigated(p, entry, surface as LiveSurface, 'load'))
      })
    } catch (e) {
      return failed(e instanceof Error ? e.message : errorForLog(e))
    }
    if (!current() || p.gen !== gen || p.realm !== realm) {
      try {
        channel.remove()
      } catch {
        /* already gone */
      }
      if (!current()) return
      entry.starting = null
      return startSurface(p, entry)
    }

    entry.starting = null
    const s: LiveSurface = {
      number: ++surfaceCount,
      channel,
      realm,
      gen,
      meter: new RateMeter(() => sched.now(), SURFACE_LIMITS.messagesPerSecond, SURFACE_LIMITS.charsPerSecond),
      ready: false,
      failed: false,
      closed: false,
      stopped: false,
      editable: false,
      control: false,
      lastPointer: -Infinity,
      focusCheck: null,
      inertWarnedAt: -Infinity,
      pingN: 0,
      unanswered: 0,
      timers: [],
      fileIds: new Set(),
    }
    surface = s
    entry.surface = s
    channel.port.onmessage = (ev) => guarded(p, gen, () => onSurface(p, gen, entry, s, ev))
    channel.port.onmessageerror = () => guarded(p, gen, () => violation(p, gen, `the window ${entry.id} sent a message that could not be read`))
    channel.onFocusEnter?.((why) =>
      guardedHost(() => {
        focusEntered(p, entry, s, why)
        // The page may not report again what it reported last.
        noteFieldFocus()
      }),
    )
    // One step: the background hears of the page before the page can say
    // anything to it.
    const direct = new MessageChannel()
    post(p, { t: 'surface_open', window: entry.id, surface: s.number, params: entry.params }, [direct.port1])
    postSurface(
      s,
      {
        t: 'surface_start',
        plugin: p.id,
        version: p.version,
        window: entry.id,
        surface: s.number,
        html,
        path,
        params: entry.params,
        ...surfaceKeyPlatform(env.platform, env.isMac ?? false),
      },
      [html, direct.port2],
    )
    postSurface(s, localeMessage(p.id))
    postSurface(s, unitsMessage())
    postSurface(s, themeMessage())
    s.timers.push(
      setTimeout(() => {
        if (!s.ready && !s.closed && !s.stopped && entry.surface === s) guardedHost(() => startFailed(p, entry, s, 'it did not start in time'))
      }, timings.startMs),
    )
  }

  /** A message from a window's boot script: checked and counted against the
   *  window's own limits; a failure of either stops the plugin. */
  function onSurface(p: Tracked, gen: number, entry: OpenWindow, s: LiveSurface, ev: MessageEvent): void {
    if (s.closed || s.stopped || entry.surface !== s) return
    const who = `the window ${entry.id}`
    if (ev.ports.length > 0) return violation(p, gen, `${who} sent a port`)
    const checked = checkSurfaceMessage(ev.data)
    if (!checked.ok) return violation(p, gen, `${who} sent ${checked.reason}`)
    const over = s.meter.add(checked.size)
    if (over !== null) return violation(p, gen, `${who} sent ${over}`)
    const m: SurfaceToHost = checked.msg
    switch (m.t) {
      case 'pong':
        if (m.n === s.pingN) s.unanswered = 0
        return
      case 'ready':
        if (s.ready || s.failed) return violation(p, gen, `${who} said it was ready twice`)
        s.ready = true
        showWindows()
        for (const t of s.timers) clearTimeout(t)
        s.timers = [
          setInterval(() => {
            if (s.closed || s.stopped) return
            if (s.unanswered >= 2) {
              guardedHost(() => navigated(p, entry, s, 'ping'))
              return
            }
            s.unanswered++
            postSurface(s, { t: 'ping', n: ++s.pingN })
          }, timings.pingMs),
        ]
        return
      case 'start_failed':
        if (s.ready || s.failed) return violation(p, gen, `${who} said it could not start after it had`)
        s.failed = true
        return startFailed(p, entry, s, m.message)
      case 'error':
        // Nothing stops: a window's page is the plugin's to fix.
        log('error', `Plugin ${p.id} ${p.version}, window ${entry.id}: ${cleanText(m.message, LIMITS.errorMessageChars)}`)
        return
      case 'user_activation':
        // In any state: an act in a window that wakes the plugin counts.
        activations.set(p.id, sched.now())
        if (m.kind === 'pointer') {
          s.lastPointer = sched.now()
          focusWindow(p.id, entry.id)
        }
        return
      case 'focus':
        s.editable = m.editable
        s.control = m.control === true
        noteFieldFocus()
        return
      case 'files':
        return serveFiles(p, gen, s, s.realm, m, who, (reply, transfer) => {
          if (!s.closed && !s.stopped && entry.surface === s) postSurface(s, reply, transfer)
        })
      case 'key_forward':
        return forwardKey(p, s, m)
      case 'escape':
        // Back to Hew; nothing is forwarded.
        if (s.channel.focused()) s.channel.blur()
        return
      case 'open_url':
        return surfaceLink(p, entry, s, m.url)
      case 'pagehide':
        return navigated(p, entry, s, 'pagehide')
      case 'forbidden':
        return trespassed(p, entry, s, m.name)
    }
  }

  /**
   * A key pressed in plugin `p`'s window `s` (6.3): dropped unless the
   * frame has the focus now, and beyond `FORWARDED_KEYS_PER_SECOND` for
   * all the plugin's windows; else handed to the keymap, which builds the
   * chord, applies its guards and its table, and runs the command. Undo,
   * Redo and the Scene writes may run when the plugin's grant, read now,
   * holds `model.write`.
   */
  function forwardKey(p: Tracked, s: LiveSurface, m: Extract<SurfaceToHost, { t: 'key_forward' }>): void {
    if (!s.channel.focused()) return
    const now = sched.now()
    let times = keyTimes.get(p.id)
    if (times === undefined) {
      times = []
      keyTimes.set(p.id, times)
    }
    while (times.length > 0 && now - times[0] >= 1_000) times.shift()
    if (times.length >= FORWARDED_KEYS_PER_SECOND) return
    times.push(now)
    if (env.forwardKey === undefined) return
    const granted = [...p.installed.grant, ...p.installed.optional_granted]
    const allowHistory = !viewer && granted.includes('model.write')
    const key: ForwardedKey = {
      key: m.key,
      code: m.code,
      keyCode: m.keyCode,
      alt: m.alt,
      ctrl: m.ctrl,
      meta: m.meta,
      shift: m.shift,
      repeat: m.repeat,
      isComposing: m.isComposing,
    }
    // R55: with nothing in the window focused, Delete and Cut are the model's.
    const nothingFocused = !viewer && !s.editable && !s.control
    guardedHost(() => env.forwardKey?.(key, { allowHistory, nothingFocused }))
  }

  /**
   * R40: the keyboard focus came into window `s` from Hew's page, for the
   * reason `why` (the list is `FocusEntry`'s). Each entry is judged on its
   * own: a check still waiting from an earlier one is dropped. A Tab or
   * Hew's own move keeps it; otherwise it stays for the person's pointer
   * press in the window, reported up to `FOCUS_POINTER_MS` before or within
   * `FOCUS_GRACE_MS` after, and else goes back where it was, with one warn
   * line: the page took it itself. Nothing stops; a page that keeps trying
   * keeps losing.
   */
  function focusEntered(p: Tracked, entry: OpenWindow, s: LiveSurface, why: FocusEntry): void {
    if (s.focusCheck !== null) clearTimeout(s.focusCheck)
    s.focusCheck = null
    if (s.closed || entry.surface !== s) return
    if (why === 'typing') {
      // R50: taken from the person's typing, past the gate: counted in this
      // run of the plugin, and the third stops it.
      const run = focusThefts.get(p)
      const n = run !== undefined && run.gen === p.gen ? run.n + 1 : 1
      focusThefts.set(p, { gen: p.gen, n })
      if (n >= FOCUS_THEFTS_TO_STOP) {
        stopForFocusTheft(p)
        return
      }
    }
    if (why === 'inert' || why === 'typing') {
      // R48: the frame was inert, and the frame has put it back already.
      // One line a second at most: a page can try fifty times in one.
      const now = sched.now()
      if (now - s.inertWarnedAt < 1_000) return
      s.inertWarnedAt = now
      log('warn', `Plugin ${p.id} ${p.version}: the window ${entry.id} took the keyboard focus while Hew held it, so Hew put it back`)
      return
    }
    if (why !== 'page') return
    const at = sched.now()
    if (at - s.lastPointer <= FOCUS_POINTER_MS) return
    s.focusCheck = setTimeout(() => {
      s.focusCheck = null
      guardedHost(() => {
        if (s.closed || entry.surface !== s || s.lastPointer >= at - FOCUS_POINTER_MS || !s.channel.focused()) return
        s.channel.restoreFocus?.()
        log('warn', `Plugin ${p.id} ${p.version}: the window ${entry.id} took the keyboard focus without a click or Tab in it, so Hew put it back`)
      })
    }, FOCUS_GRACE_MS)
  }

  /** The window that has the focus, with its list entry; null when none. A
   *  stopped plugin's page is dead under Hew's notice: its frame can keep the
   *  focus, and what it reported last no longer counts. */
  function focusedSurface(): { entry: OpenWindow; s: LiveSurface } | null {
    for (const list of windows.values()) {
      for (const entry of list.values()) {
        const s = entry.surface
        if (s !== null && !s.closed && !s.stopped && s.channel.focused()) return { entry, s }
      }
    }
    return null
  }

  /** Tells `onSurfaceFieldFocus` and `onSurfaceControlFocus` when their
   *  answers have changed. Only the window that has the focus counts,
   *  whatever another's page reports. */
  let fieldFocused = false
  let controlFocused = false
  function noteFieldFocus(): void {
    const found = disposed ? null : focusedSurface()
    const field = found?.s.editable === true
    const control = found?.s.control === true
    if (field !== fieldFocused) {
      fieldFocused = field
      guardedHost(() => env.onSurfaceFieldFocus?.(field))
    }
    if (control !== controlFocused) {
      controlFocused = control
      guardedHost(() => env.onSurfaceControlFocus?.(control))
    }
  }

  function surfaceEdit(command: string, readClipboard: () => Promise<string | null>): boolean {
    if (disposed) return false
    if (command === SURFACE_SELECT_NONE) return focusedSurface() !== null
    if (SURFACE_FIELD_DROPS.has(command)) return focusedSurface()?.s.editable === true
    const edit = SURFACE_EDITS.get(command)
    if (edit === undefined) return false
    const found = focusedSurface()
    if (found === null) return false
    const { entry, s } = found
    // R55: Delete and Cut are the model's when nothing in the window has the
    // focus, and nobody's while one of its controls does.
    if (edit === 'delete' || edit === 'cut') {
      if (s.control) return true
      if (!s.editable) return false
    }
    if (!s.editable) {
      // Copy changes nothing: the window gets it, so the model's selection is
      // not copied in its place (R54).
      if (edit === 'copy') {
        postSurface(s, { t: 'edit', command: edit })
        return true
      }
      return edit !== 'undo' && edit !== 'redo'
    }
    if (edit !== 'paste') {
      postSurface(s, { t: 'edit', command: edit })
      return true
    }
    void (async () => {
      let text: string | null
      try {
        text = await readClipboard()
      } catch {
        return
      }
      if (typeof text !== 'string' || new TextEncoder().encode(text).byteLength > MAX_EDIT_PASTE_BYTES) return
      // Only to the field that still has the focus.
      if (s.closed || s.stopped || entry.surface !== s || !s.editable || !s.channel.focused()) return
      postSurface(s, { t: 'edit', command: 'paste', text })
    })()
    return true
  }

  /** A window that could not build its page: closed, with why. */
  function startFailed(p: Tracked, entry: OpenWindow, s: LiveSurface, message: string): void {
    if (s.closed || entry.surface !== s) return
    log('warn', `Plugin ${p.id} ${p.version}: the window ${entry.id} could not start: ${cleanText(message, 2_000)}`)
    closeWindow(p.id, entry.id, 'host')
  }

  /** A window whose frame left its page (seen by `how`): closed by Hew,
   *  once, and the plugin runs on. */
  function navigated(p: Tracked, entry: OpenWindow, s: LiveSurface, how: 'load' | 'pagehide' | 'ping'): void {
    if (s.closed || s.stopped || entry.surface !== s) return
    log('warn', `Plugin ${p.id} ${p.version}: the window ${entry.id} closed: it left its page (${how})`)
    closeWindow(p.id, entry.id, 'host', true)
  }

  /** A window whose page got a link hint, a frame or a `<meta http-equiv>`
   *  into its document past the boot script's guard: closed by Hew, once,
   *  and the plugin runs on. */
  function trespassed(p: Tracked, entry: OpenWindow, s: LiveSurface, name: string): void {
    if (s.closed || s.stopped || entry.surface !== s) return
    const what = name === 'unknown' ? 'something' : name === 'meta' ? 'a <meta http-equiv>' : `a <${name}>`
    log('warn', `Plugin ${p.id} ${p.version}: the window ${entry.id} closed: its page held ${what} that a plugin window may not have`)
    closeWindow(p.id, entry.id, 'host')
  }

  /**
   * Closes plugin `id`'s window `window`, in one step: `surface_gone` to the
   * background while it runs, the frame removed and its pings stopped, the
   * window off the list, then the window events (`surface_closed` first
   * for a page that navigated) while the plugin can hear them.
   */
  function closeWindow(id: string, window: string, reason: WindowCloseReason, wasNavigated = false): void {
    const list = windows.get(id)
    const entry = list?.get(window)
    if (list === undefined || entry === undefined) return
    list.delete(window)
    if (list.size === 0) windows.delete(id)
    entry.starting = null
    const s = entry.surface
    entry.surface = null
    const p = plugins.get(id)
    const alive = p !== undefined && p.state === 'activated' && p.realm !== null && p.realm.unloading === null
    if (s !== null && alive && !s.stopped && s.realm === p.realm && s.gen === p.gen) {
      post(p, { t: 'surface_gone', window, surface: s.number, reason })
    }
    if (s !== null) dropSurface(s)
    showWindows()
    if (alive) noteWindowEvent(p, window, reason, wasNavigated)
  }

  /** Reports a window's close to the plugin through the kernel's events. */
  function noteWindowEvent(p: Tracked, window: string, reason: WindowCloseReason, wasNavigated: boolean): void {
    const scene = env.scene()
    const note = (scene as unknown as UiEventScene | null)?.note_ui_event
    if (scene === null || typeof note !== 'function') return
    try {
      if (wasNavigated) note.call(scene, p.id, 'surface_closed', window, undefined)
      note.call(scene, p.id, 'window_closed', window, reason)
      pumpEvents(scene)
    } catch (e) {
      log('warn', `Plugin ${p.id}: the close of its window ${window} could not be reported: ${errorForLog(e)}`)
    }
  }

  /** The plugin stopped: its windows stay, under Hew's notice, and each is
   *  told so; nothing they send is heard. */
  function stopWindows(id: string): void {
    for (const entry of windows.get(id)?.values() ?? []) {
      const s = entry.surface
      if (s === null && entry.starting === null) entry.halted = true
      if (s === null || s.closed || s.stopped) continue
      s.stopped = true
      for (const t of s.timers) clearTimeout(t)
      s.timers = []
      s.channel.port.onmessage = null
      s.channel.port.onmessageerror = null
      postSurface(s, { t: 'stopped' })
    }
    noteFieldFocus()
  }

  /** Removes plugin `id`'s frames with no message to anyone; with
   *  `forget`, the list of its windows goes too, and with `refocus`, as
   *  `SurfaceChannel.remove` says. Starts under way stop. */
  function dropWindows(id: string, forget: boolean, refocus = false): void {
    const list = windows.get(id)
    if (list === undefined) return
    for (const entry of list.values()) {
      entry.starting = null
      if (entry.surface !== null) dropSurface(entry.surface, refocus)
      entry.surface = null
    }
    if (forget) windows.delete(id)
  }

  /** Gives every window on `p`'s list a new frame, starting the plugin for
   *  them when it does not run. */
  function reopenWindows(p: Tracked): void {
    for (const entry of [...(windows.get(p.id)?.values() ?? [])]) void startSurface(p, entry)
  }

  // ------------------------------------------------------------ teardown
  type Ending = { kind: 'crash'; reason: string; detail: string } | { kind: 'unload'; reason: UnloadReason }

  function teardown(p: Tracked, ending: Ending): void {
    // The end of an idle unload hands the plugin's events over: the
    // listener opened when the unload began stays, and so do the events
    // kept for the next start.
    const handover = ending.kind === 'unload' && ending.reason === 'idle' && p.realm !== null && p.realm.unloading !== null
    p.gen++
    p.activation = null
    p.joiners.clear()
    if (!handover) {
      p.held = []
      p.heldDropped = 0
      closeListener(p)
    }
    for (const [conn, q] of [...starting]) {
      if (q !== p) continue
      starting.delete(conn)
      try {
        env.scene()?.api_connection_close(conn)
      } catch {
        /* the scene is gone */
      }
    }
    const realm = p.realm
    p.realm = null
    const scene = env.scene()
    if (realm !== null) {
      for (const t of realm.timers) clearTimeout(t)
      // What the realm sent and the host has not handled yet is dropped.
      realm.inbox = []
      realm.inboxHead = 0
      realm.queuedBus = 0
      const failed: ForwardReplyJson = { failed: ending.kind === 'crash' ? 'crashed' : 'unavailable' }
      for (const open of [...realm.forwards.values()]) open.settle(failed)
      realm.forwards.clear()
      // An idle unload told the realm already.
      if (ending.kind === 'unload' && realm.unloading === null) {
        try {
          realm.channel.port.postMessage({ t: 'unload', reason: ending.reason } satisfies HostToRealm)
        } catch {
          /* already gone */
        }
      }
      realm.channel.port.onmessage = null
      realm.channel.control.onmessage = null
      realm.channel.port.onmessageerror = null
      realm.channel.control.onmessageerror = null
      try {
        realm.channel.port.close()
      } catch {
        /* already closed */
      }
      realm.channel.remove()
      byConn.delete(realm.conn)
      realm.onGone?.()
      // Calls that waited for an idle unload to end go on (and start the
      // plugin again, if it may still run).
      realm.unloading?.resolve()
      // While the listener is not subscribed yet (it waits for the document
      // to be free), the realm's connection stays open and subscribed in
      // its place, so no event goes unheard in between.
      if (handover && p.listener?.ready !== true && !realm.scopeHeld && startingEvents(p.manifest).length > 0) {
        closeBridge(p)
        p.bridge = realm.conn
        byBridge.set(realm.conn, p)
      } else {
        try {
          scene?.api_connection_close(realm.conn)
        } catch {
          /* the scene is gone */
        }
      }
    }
    // Writes the plugin made before it stopped still land, and so do its
    // last console lines.
    if (p.writes.size > 0) void flushWrites(p)
    flushConsole(p)
    p.closeRequest?.()
    // With the realm gone, a closing sheet answers nobody.
    closeSheets(p.id)
    if (realm !== null && ending.kind === 'unload') report(p, ending.reason === 'idle' ? 'idle' : 'unloaded', ending.reason)
    // A start waiting for the document sees the teardown.
    nudge()
    if (scene !== null && realm !== null) {
      try {
        // The detail is the machine word only (the one the shell's report
        // carries): every subscriber gets this event, other plugins and
        // socket clients included, so what the plugin wrote never rides
        // along. Its own text stays in its console and the log.
        notePluginState(scene, p.id, ending.kind === 'crash' ? 'crashed' : 'unloaded', ending.reason)
        pumpEvents(scene)
      } catch {
        /* nothing to report it to */
      }
    }
    // A retiring realm that ended lets the replacement go ahead.
    if (realm !== null && p.retiring !== null) finishDrain(p)
  }

  /** R50: each plugin's focus entries counted in its current run. */
  const focusThefts = new WeakMap<Tracked, { gen: number; n: number }>()
  /** Why a plugin's windows show it stopped, where the notice says so. */
  const stopNotices = new WeakMap<Tracked, string>()

  /**
   * R50: a window took the keyboard from the person's typing too often.
   * The plugin stops as a violation, and its frames leave the document, so
   * a page that would keep trying cannot: the windows keep their strip,
   * their notice (with why) and Reload.
   */
  function stopForFocusTheft(p: Tracked): void {
    if (p.state === 'crashed' || plugins.get(p.id) !== p) return
    stopNotices.set(p, FOCUS_THEFT_REASON)
    crash(p, p.gen, 'violation', FOCUS_THEFT_REASON)
    // The focus goes back to the field it was taken from (F11: only here).
    dropWindows(p.id, false, true)
    for (const entry of windows.get(p.id)?.values() ?? []) entry.halted = true
    showWindows()
  }

  /** Stops a realm that misbehaved. Its commands are unregistered until the
   *  plugin is turned off and on again (or the window reloads). */
  function crash(p: Tracked, gen: number, reason: string, detail: string): void {
    if (p.gen !== gen || p.state === 'crashed' || plugins.get(p.id) !== p) return
    teardown(p, { kind: 'crash', reason, detail })
    stopWindows(p.id)
    setState(p, 'crashed', reason)
    try {
      env.scene()?.unregister_plugin_commands(p.id)
    } catch {
      /* the scene is gone */
    }
    log('error', `Plugin ${p.id} ${p.version} stopped (${reason}): ${cleanText(detail, 300)}`)
    try {
      // Shop has no Library > Plugins; a reload starts a new host there,
      // where the plugin is no longer stopped.
      const message = stoppedWorkingText(shownName(p), env.platform === 'shop')
      // With a window open, the toast offers the Reload its window does.
      if ((windows.get(p.id)?.size ?? 0) === 0) env.toast(message)
      else env.toast(message, { kind: 'error', action: { label: reloadLabel(), run: () => void restartPlugin(p.id) } })
    } catch {
      /* a toast that fails must not stop the host */
    }
  }

  // ---------------------------------------------------------- idle unload
  /** Whether `realm` may be unloaded for idleness now: it runs, nothing is
   *  open or queued either way, and nothing went either way for `idleMs`.
   *  A plugin that starts with Hew asked to run, and is never unloaded so. */
  function idle(p: Tracked, realm: LiveRealm): boolean {
    return (
      p.realm === realm &&
      p.state === 'activated' &&
      realm.ready &&
      realm.unloading === null &&
      !startsWithHew(p) &&
      realm.forwards.size === 0 &&
      realm.inboxHead >= realm.inbox.length &&
      !realm.draining &&
      realm.queuedBus === 0 &&
      realm.waiting === 0 &&
      realm.storageIds.size === 0 &&
      realm.fileIds.size === 0 &&
      realm.requests === 0 &&
      (windows.get(p.id)?.size ?? 0) === 0 &&
      p.joiners.size === 0 &&
      sched.now() - realm.lastActivity >= timings.idleMs
    )
  }

  /** Tells an idle realm to unload, and gives it `drainMs` for its storage
   *  writes and its `unloaded`; the ordinary teardown follows. */
  function unloadIdle(p: Tracked, gen: number, realm: LiveRealm): void {
    let resolve: () => void = () => {}
    const done = new Promise<void>((r) => (resolve = r))
    // From here the realm is sent no event (the event sink checks
    // `unloading`), and its listener opens: at once while the document is
    // free; while it is held, the realm's connection stays subscribed in
    // its place (`onHandoverFrame`, and `bridge` once the realm has gone).
    realm.unloading = { done, resolve }
    log('info', `Plugin ${p.id} ${p.version} unloads: it has been idle for ${Math.round(timings.idleMs / 1000)} s.`)
    try {
      realm.channel.port.postMessage({ t: 'unload', reason: 'idle' } satisfies HostToRealm)
    } catch {
      /* already gone: the timer below ends it */
    }
    ensureListener(p)
    // `drainMs` (2 s) is longer than the SDK's `unloadWaitMs` (1.5 s, the
    // most a realm waits for its unload listeners and their storage writes
    // before it says `unloaded`), so a realm that keeps to its limit is
    // heard out; the half second is for the messages on their way.
    realm.timers.push(setTimeout(() => guardedHost(() => finishIdle(p, gen)), timings.drainMs))
  }

  /** The end of an idle unload: the ordinary teardown (pending writes still
   *  land), the plugin back to `enabled` with its commands registered, and
   *  its listener open again when it has one. */
  function finishIdle(p: Tracked, gen: number): void {
    const realm = p.realm
    if (p.gen !== gen || plugins.get(p.id) !== p || realm === null || realm.unloading === null) return
    // The storage messages the realm sent in time and the host has not got
    // to yet (the drain yields between slices) are handled now, so its last
    // writes land: only what is already in the inbox, nothing waited for.
    // The rest of the inbox is `unloaded` (or nothing: only storage and
    // `unloaded` are taken while it unloads).
    while (realm.inboxHead < realm.inbox.length) {
      const m = realm.inbox[realm.inboxHead++]
      if (m.t === 'storage') onStorage(p, gen, realm, m)
      // A message that broke a rule stopped the plugin.
      if (p.gen !== gen) return
    }
    teardown(p, { kind: 'unload', reason: 'idle' })
    setState(p, 'enabled')
    ensureListener(p)
    // Events kept during the unload start the plugin again.
    if (p.held.length > 0) eventStart(p)
  }

  // --------------------------------------------------------------- grants
  /**
   * Applies the stored record's grant to `p`'s running realm when it
   * differs from the one the realm holds (a grant that only adds optional
   * permissions; any other change rebuilds the plugin instead): the kernel
   * builds the grant, the realm's connection takes it in place, the realm is
   * told (`grant`), and the change is reported (`grant_changed`). A realm
   * that is starting picks it up when it is ready. Nothing happens if the
   * kernel cannot do it; the plugin is reloaded instead.
   */
  function applyGrant(p: Tracked): void {
    const realm = p.realm
    if (realm === null || !realm.ready || realm.unloading !== null) return
    const names = grantNames(p.installed)
    if (names === realm.names) return
    const scene = env.scene()
    if (scene === null) return
    try {
      const grant = env.grantJson(p.id, realm.document, names, viewer)
      setConnectionGrant(scene, realm.conn, grant)
      realm.names = names
      realm.grant = grant
      post(p, { t: 'grant', grant })
      try {
        notePluginState(scene, p.id, 'grant_changed')
      } catch {
        /* nothing to report it to */
      }
      pumpEvents(scene)
      log('info', `Plugin ${p.id} ${p.version} was granted more while it runs.`)
    } catch (e) {
      log('warn', `Plugin ${p.id} ${p.version}: the new grant could not be applied while it runs (${errorForLog(e)}); it is reloaded.`)
      dropWindows(p.id, false)
      teardown(p, { kind: 'unload', reason: 'reload' })
      setState(p, 'enabled')
      ensureListener(p)
      reopenWindows(p)
    }
  }

  /** A listener takes a widened grant in place and asks again for the
   *  events its old grant refused. */
  function widenListener(p: Tracked): void {
    const listener = p.listener
    const scene = env.scene()
    if (listener === null || !listener.ready || scene === null) return
    const declared = startingEvents(p.manifest)
    const grant = grantNames(p.installed)
    try {
      setConnectionGrant(scene, listener.conn, env.grantJson(p.id, listener.document, grant, viewer))
      listener.grant = grant
    } catch (e) {
      log('warn', `Plugin ${p.id}: its listener could not take the new grant (${errorForLog(e)}).`)
      closeListener(p)
      ensureListener(p)
      return
    }
    if (declared.every((n) => listener.names.includes(n))) return
    void listenerCall(p, listener, scene, 'host-events', 'hew.event.subscribe', { events: declared }).then((reply) => {
      if (p.listener !== listener) return
      const subscribed = subscribedNames(reply)
      if (subscribed !== null) listener.names = declared.filter((n) => subscribed.includes(n))
      // Still nothing it can receive: no listener (the next sync opens
      // one again, with whatever grant the record holds then).
      if (listener.names.length === 0) closeListener(p)
      // Widened again while this asked: the newer grant applies too.
      else if (listener.grant !== grantNames(p.installed)) widenListener(p)
    })
  }

  /**
   * `hew.permissions.request` from `p`'s realm, on its own connection: the
   * only caller this host answers (any other gets the kernel's own
   * refusal). In order: Shop refuses it; the params must hold; every name
   * must be one of the stored manifest's optional permissions; one request
   * per plugin at a time; a minute of no after a no; names already held
   * are granted without asking; the person must have just acted in the
   * plugin's own UI, or a command their click started must be open (the
   * stamp is spent); then the person decides. While
   * they do, the clock of the forward the request was made in is stopped,
   * for at most `decisionMs`; past it, or once the realm goes, the question
   * is withdrawn through the decider's signal and a later answer to it is
   * ignored. A yes is applied to the running realm before the answer, which
   * lists the names asked for that are now held. Every request is answered
   * once, and never after its realm has gone.
   */
  function permissionRequest(p: Tracked, gen: number, realm: LiveRealm, frame: string, forward: OpenForward | undefined): void {
    let parsed: { id?: unknown; params?: unknown }
    try {
      parsed = JSON.parse(frame) as { id?: unknown; params?: unknown }
    } catch {
      return
    }
    if (typeof parsed !== 'object' || parsed === null || !('id' in parsed)) return
    const id = parsed.id
    let answered = false
    const answer = (body: Record<string, unknown>): void => {
      if (answered) return
      answered = true
      if (p.gen === gen && p.realm === realm) post(p, { t: 'bus', frame: JSON.stringify({ jsonrpc: '2.0', id, ...body }) })
    }
    const refuse = (name: string, explanation: string, detail: Record<string, unknown> = {}): void => {
      const reply = refusedFrame(frame, PERMISSION_REQUEST, name, explanation, detail)
      if (reply !== undefined) answer(JSON.parse(reply) as Record<string, unknown>)
    }
    if (env.platform === 'shop') return refuse('not_available_in_shop', 'Plugins cannot ask for permissions in Shop Mode. Turn them on in the editor.')
    const params = parsed.params
    const names = requestedNames(params)
    if (names === null) {
      return answer({ error: { code: -32602, message: 'hew.permissions.request takes {permissions: 1 to 64 permission names, reason?: text of at most 200 characters}' } })
    }
    const optional = Array.isArray(p.manifest.optionalPermissions) ? p.manifest.optionalPermissions : []
    const offenders = names.filter((n) => !optional.includes(n))
    if (offenders.length > 0) {
      return refuse('permission_not_requestable', "These are not among the optional permissions in this plugin's manifest.", { permissions: offenders.map((n) => cleanText(n, 128)) })
    }
    if (requestOpen.has(p.id)) return refuse('request_pending', 'This plugin is already waiting for an answer to a permission request.')
    const until = declinedUntil.get(p.id) ?? -Infinity
    if (Date.now() < until) return refuse('request_declined', 'The person said no to this plugin a moment ago. Ask again later.')
    const held = (): string[] => {
      const q = plugins.get(p.id)
      const have = q === undefined ? [] : [...q.installed.grant, ...q.installed.optional_granted]
      return names.filter((n) => have.includes(n))
    }
    const toAsk = names.filter((n) => !held().includes(n))
    if (toAsk.length === 0) return answer({ result: { granted: names } })
    if (!takeActivation(p, realm)) {
      return refuse('no_user_activation', 'A plugin can ask for a permission only right after you act in it, for example by choosing one of its menu items.')
    }
    const decider = env.grants
    if (decider === undefined) return refuse('request_declined', 'Hew cannot ask for permissions here.')

    requestOpen.add(p.id)
    realm.requests++
    forward?.pause()
    let open = true
    // Withdraws the question when it closes before the person answered:
    // at the timeout and when the realm goes (crash, reload, dispose).
    const withdraw = new AbortController()
    let settled = false
    const abandon = (): void => {
      close()
      refuse('request_declined', 'The command this was asked in has ended.')
    }
    const close = (): void => {
      if (!open) return
      open = false
      forward?.givingUp.delete(abandon)
      if (!settled) withdraw.abort()
      clearTimeout(limit)
      requestOpen.delete(p.id)
      realm.requests--
      forward?.resume()
      if (p.closeRequest === close) p.closeRequest = undefined
    }
    p.closeRequest = close
    forward?.givingUp.add(abandon)
    const limit = setTimeout(() => {
      close()
      refuse('request_declined', `Nobody answered within ${Math.round(timings.decisionMs / 60_000)} minutes.`)
    }, timings.decisionMs)
    let decided: Promise<'granted' | 'declined'>
    try {
      decided = decider.decide(p.id, toAsk, withdraw.signal)
    } catch (e) {
      decided = Promise.reject(e)
    }
    decided.then(
      async (outcome) => {
        settled = true
        if (outcome !== 'granted') {
          if (open) declinedUntil.set(p.id, Date.now() + timings.declineMs)
          close()
          return refuse('request_declined', 'The person did not grant these permissions.')
        }
        // The store changed: read it, which applies the grant to the
        // running realm, before the plugin hears yes. A list that could not
        // be read is read once more, so the answer is not from before the
        // grant; whatever happens, the request closes and is answered.
        try {
          if (!(await sync())) await sync()
        } catch (e) {
          log('warn', `Plugin ${p.id}: the plugin list could not be read after a grant: ${errorForLog(e)}`)
        } finally {
          close()
        }
        answer({ result: { granted: held() } })
      },
      (e: unknown) => {
        settled = true
        close()
        log('warn', `Plugin ${p.id}: its permission request could not be put to the person: ${errorForLog(e)}`)
        // Another question is on the screen: the plugin may ask again once
        // it is answered. Anything else (the plugin changed or went, a
        // name it does not declare, nowhere to ask) is a no for now, with
        // no minute of refusals after it, since the person said nothing.
        if (toPluginError(e).refusal === 'confirmation_open') {
          return refuse('request_pending', 'Hew is already asking the person something. Ask again once that is answered.')
        }
        refuse('request_declined', 'Hew could not ask for these permissions.')
      },
    )
  }

  // ------------------------------------------------------------ listeners
  /** Whether `p` should have a listener now: it may run, does not run or
   *  start (or its realm unloads for idleness), and its manifest lists
   *  events to start it. */
  function wantsListener(p: Tracked): boolean {
    const quiet = p.realm === null ? p.state === 'enabled' : p.realm.unloading !== null && p.state === 'activated'
    return !disposed && plugins.get(p.id) === p && quiet && p.activation === null && startingEvents(p.manifest).length > 0
  }

  /** The names a successful `hew.event.subscribe` reply lists, or null. */
  function subscribedNames(reply: string | null): string[] | null {
    if (reply === null) return null
    try {
      const subscribed = (JSON.parse(reply) as { result?: { subscribed?: unknown } }).result?.subscribed
      return Array.isArray(subscribed) ? subscribed.filter((n): n is string => typeof n === 'string') : null
    } catch {
      return null
    }
  }

  /**
   * One call on a listener connection, straight to the kernel: plain,
   * waiting while the document is held (a listener never acts inside a
   * command), until it succeeds, is refused, or the listener is no longer
   * `p`'s. Resolves with the reply, or null.
   */
  async function listenerCall(p: Tracked, listener: Listener, scene: Scene, id: string, method: string, params: unknown): Promise<string | null> {
    const frame = JSON.stringify({ jsonrpc: '2.0', id, method, params })
    for (;;) {
      if (p.listener !== listener || env.scene() !== scene) return null
      if (!scene.busy()) {
        const result = parseDispatch(scene.api_dispatch(listener.conn, frame))
        const reply = result.kind === 'reply' ? result.frame : null
        if (reply !== null && !refusedBusy(reply)) return replySucceeded(reply) ? reply : null
      }
      await nextNudge(timings.startMs)
    }
  }

  /** Opens `p`'s listener when it should have one, has none, and is not
   *  opening one already. */
  function ensureListener(p: Tracked): void {
    if (p.listener !== null || p.listenerOpening !== null || !wantsListener(p)) return
    const opening = {}
    p.listenerOpening = opening
    void openListener(p, opening)
      .catch((e: unknown) => {
        log('warn', `Plugin ${p.id}: its events could not be listened for: ${errorForLog(e)}`)
        closeListener(p)
      })
      .finally(() => {
        if (p.listenerOpening === opening) p.listenerOpening = null
      })
  }

  async function openListener(p: Tracked, opening: object): Promise<void> {
    // The document's id: on the desktop it comes from the shell, shortly.
    // One wait at a time per plugin; a teardown or a close ends it.
    while (env.platform === 'desktop' && pumpDocumentId() === null) {
      await new Promise((r) => setTimeout(r, 250))
      if (p.listenerOpening !== opening || !wantsListener(p) || p.listener !== null) return
    }
    const scene = env.scene()
    if (p.listenerOpening !== opening || scene === null || !wantsListener(p) || p.listener !== null) return
    const document = pumpDocumentId() ?? KERNEL_DEFAULT_DOCUMENT
    const declared = startingEvents(p.manifest)
    const grant = grantNames(p.installed)
    const conn = scene.api_plugin_connection_open(env.grantJson(p.id, document, grant, viewer))
    const listener: Listener = { conn, document, grant, names: [], ready: false }
    p.listener = listener
    byListener.set(conn, p)
    const ok =
      (await listenerCall(p, listener, scene, 'host-hello', 'hew.meta.hello', { protocol: 1, client: { name: p.id, version: p.version } })) !== null &&
      (await listenerCall(p, listener, scene, 'host-attach', 'hew.doc.attach', {})) !== null
    if (p.listener !== listener) return
    const subscribed = ok ? subscribedNames(await listenerCall(p, listener, scene, 'host-events', 'hew.event.subscribe', { events: declared })) : null
    if (p.listener !== listener) return
    if (subscribed === null) {
      log('warn', `Plugin ${p.id}: its events could not be listened for.`)
      closeListener(p)
      return
    }
    // Names the grant cannot receive come back denied; they are not
    // listened for.
    listener.names = declared.filter((n) => subscribed.includes(n))
    listener.ready = true
    // Subscribed: the connection an unloaded realm left open closes in the
    // same step (an event drained before this went to it and is kept; one
    // drained after comes here).
    closeBridge(p)
    // A grant widened while it opened (`widenListener` waits for `ready`)
    // applies now: the connection takes it and asks again for what the
    // old one refused, and closes only if the new one gets none either.
    if (listener.grant !== grantNames(p.installed)) return widenListener(p)
    if (listener.names.length === 0) closeListener(p)
  }

  /** Closes `p`'s listener, and stops one being opened. The events it held
   *  for a start that has not come are dropped (they would reach a later
   *  start stale), unless `keepHeld`: the start that closes it hands them
   *  on. */
  function closeListener(p: Tracked, keepHeld = false): void {
    p.listenerOpening = null
    if (p.eventStarts.timer !== null) {
      clearTimeout(p.eventStarts.timer)
      p.eventStarts.timer = null
    }
    if (!keepHeld && p.realm === null && p.activation === null) {
      p.held = []
      p.heldDropped = 0
    }
    closeBridge(p)
    const listener = p.listener
    if (listener === null) return
    p.listener = null
    byListener.delete(listener.conn)
    try {
      env.scene()?.api_connection_close(listener.conn)
    } catch {
      /* the scene is gone */
    }
  }

  /** Closes the connection an idle-unloaded realm left open, if any. */
  function closeBridge(p: Tracked): void {
    const conn = p.bridge
    if (conn === null) return
    p.bridge = null
    byBridge.delete(conn)
    try {
      env.scene()?.api_connection_close(conn)
    } catch {
      /* the scene is gone */
    }
  }

  /**
   * An event on the connection of a realm unloading for idleness, or on the
   * one it left open (`bridge`). It was subscribed with the plugin's own
   * `hew.events.on` too, so only the names its manifest starts it for are
   * kept; and once the listener is subscribed to a name the listener has
   * every such event (they go to whoever is subscribed when they are
   * drained), so this copy is dropped. What is kept starts the plugin
   * again, once its realm has gone.
   */
  function onHandoverFrame(p: Tracked, frame: string): void {
    const method = frameMethod(frame)
    if (method === undefined || !method.startsWith('hew.event.')) return
    const name = method.slice('hew.event.'.length)
    if (!startingEvents(p.manifest).includes(name)) return
    const listener = p.listener
    if (listener?.ready === true && listener.names.includes(name)) return
    hold(p, frame)
    eventStart(p)
  }

  /** An event the listener heard: kept, and the plugin started (now, or
   *  when the least time between two event starts has passed). */
  function onListenerFrame(p: Tracked, conn: number, frame: string): void {
    if (p.listener?.conn !== conn || !p.listener.ready) return
    hold(p, frame)
    eventStart(p)
  }

  function eventStart(p: Tracked): void {
    if (p.activation !== null || p.realm !== null || p.state !== 'enabled' || plugins.get(p.id) !== p) return
    const starts = p.eventStarts
    const now = Date.now()
    if (now < starts.nextAt) {
      starts.timer ??= setTimeout(() => {
        starts.timer = null
        guardedHost(() => eventStart(p))
      }, starts.nextAt - now)
      return
    }
    starts.nextAt = now + starts.gapMs
    void activate(p, 'event').then((realm) => {
      // After a start that worked the gap is the least again; after one
      // that did not, it doubles, counted from that start.
      if (realm !== null) starts.gapMs = timings.eventStartMs
      else {
        starts.gapMs = Math.min(starts.gapMs * 2, timings.eventStartMaxMs)
        starts.nextAt = Math.max(starts.nextAt, now + starts.gapMs)
      }
    })
  }

  /** Logs, once per start, how many held frames were dropped for room. */
  function noteHeldDropped(p: Tracked): void {
    if (p.heldDropped === 0) return
    log('warn', `Plugin ${p.id}: ${p.heldDropped} events that came while it started were dropped (it keeps the last ${MAX_HELD_EVENTS}).`)
    p.heldDropped = 0
  }

  // ------------------------------------------------------------- actions
  /** The one connection every plugin's actions are called on: this
   *  window's own, opened by the first click. Its identity in a forward's
   *  caller (`live:<conn>`, which no plugin and no other caller has) is how
   *  `serve` knows a forward a click started. */
  let actionConnection: { scene: Scene; opened: Promise<number> } | null = null
  let actionIdentity: string | null = null
  let actionConn: number | null = null
  let actionCalls = 0
  /** Actions running now, by `<plugin id> <action id>`. */
  const running = new Set<string>()
  /** The click that is starting a plugin, by plugin id. */
  const startingClicks = new Map<string, StartingClick>()
  /** Clicks waiting for a plugin to start, in click order, by plugin id. */
  const queues = new Map<string, QueuedClick[]>()

  const closeActionConnection = (): void => {
    const held = actionConnection
    actionConnection = null
    actionIdentity = null
    if (held === null || actionConn === null) return
    const conn = actionConn
    actionConn = null
    try {
      held.scene.api_connection_close(conn)
    } catch {
      /* the scene is gone */
    }
  }

  function openActionConnection(scene: Scene): Promise<number> {
    if (actionConnection?.scene === scene) return actionConnection.opened
    closeActionConnection()
    const conn = scene.api_connection_open()
    actionConn = conn
    actionIdentity = `live:${conn}`
    const hello = async (): Promise<number> => {
      for (const [method, params] of [
        ['hew.meta.hello', { protocol: 1 }],
        ['hew.doc.attach', {}],
      ] as const) {
        const reply = await dispatch(conn, JSON.stringify({ jsonrpc: '2.0', id: `host-${method}`, method, params }))
        if (reply === undefined || !replySucceeded(reply)) throw new Error(`${method} was refused`)
      }
      return conn
    }
    const opened = hello().catch((e: unknown) => {
      // The next click opens another.
      if (actionConn === conn) closeActionConnection()
      throw e
    })
    actionConnection = { scene, opened }
    return opened
  }

  /** The plugin and action a click names, when the action may run now. */
  function clickable(pluginId: string, actionId: string, when: WhenContext) {
    const p = plugins.get(pluginId)
    if (disposed || p === undefined || p.state === 'crashed' || p.state === 'blocked') return null
    const action = findAction(p.manifest, actionId)
    if (action === undefined || isToolCommand(action.command) || !whenHolds(action, when)) return null
    if (env.platform === 'shop' && hiddenInShop(p.manifest, action)) return null
    if (isWindowCommand(action.command) && windowsRefused()) return null
    return { p, action }
  }

  /** Whether a call of this window made now would wait for the document. */
  const documentHeld = (scene: Scene): boolean => scene.busy() || waiting.length > 0 || env.bridge.isOpeningDocument?.() === true

  const actionToast = (p: Tracked, text: string): void => {
    guardedHost(() => env.toast(cleanText(namedToast(shownName(p), text), 400)))
  }

  /** Reads an action's reply, and tells the person about a failure that
   *  nothing else tells them about. */
  function actionEnded(p: Tracked, method: string, reply: string, quiet = false): ActionOutcome {
    const error = (JSON.parse(reply) as { error?: { code?: unknown; message?: unknown; data?: Record<string, unknown> } }).error
    if (error === undefined) return 'ran'
    if (error.data?.refusal === 'plugin_command_cancelled') return 'cancelled'
    // The person turned it off or removed it while it ran, or a reload
    // replaced it, which ends what it was running: no failure to tell of.
    // A click that timed out in a retiring realm was told so already.
    const gone = (): boolean => {
      const now = plugins.get(p.id)
      if (disposed || now === undefined) return true
      if (p.drainExpired && error.data?.reason === 'timeout') return true
      return (now !== p || p.drainExpired) && error.data?.refusal === 'plugin_unavailable'
    }
    // A plugin that stopped has its own toast.
    const tell = (text: string): void => {
      if (!quiet && !gone() && plugins.get(p.id)?.state !== 'crashed') actionToast(p, text)
    }
    const text = actionFailureText(error, p.id)
    if (error.code === -32601 && error.data?.plugin === p.id) {
      log('warn', `Plugin ${p.id} registers no handler for ${cleanText(method, 200)}.`)
      tell(text)
    } else tell(text)
    return 'failed'
  }

  async function runAction(pluginId: string, actionId: string, when: WhenContext): Promise<ActionOutcome> {
    const found = clickable(pluginId, actionId, when)
    if (found === null) return 'disabled'
    const { p, action } = found
    if (isWindowCommand(action.command)) {
      const scene = env.scene()
      if (scene === null || documentHeld(scene)) return 'busy'
      const window = action.command.slice('ui.open:'.length)
      const params = windowParams(action.args)
      if (declaredWindow(p.manifest, window) === null || params === null) return 'failed'
      activations.set(p.id, sched.now())
      void openEntry(p, window, params).catch((e: unknown) => log('error', `an action of ${pluginId} failed in the host: ${errorForLog(e)}`))
      return 'ran'
    }
    // Neither an action id nor a plugin id holds a space.
    if (running.has(`${pluginId} ${actionId}`)) return 'in_flight'
    if (queues.get(pluginId)?.some((c) => c.action === actionId) === true) return 'starting'
    const scene = env.scene()
    // Dropped, as every menu action is: `dispatch` would queue it.
    if (scene === null || documentHeld(scene)) return 'busy'
    // A click on a plugin that is starting waits its turn (`drainClicks`).
    if (p.state === 'activating') {
      // The click is the person's act whatever state the plugin is in.
      activations.set(p.id, sched.now())
      queueClick(pluginId, { action: actionId, when })
      return 'starting'
    }
    return runCommand(p, actionId, action, when, scene)
  }

  async function runCommand(p: Tracked, actionId: string, action: ActionContribution, when: WhenContext, scene: Scene): Promise<ActionOutcome> {
    const key = `${p.id} ${actionId}`
    running.add(key)
    let started: StartingClick | undefined
    let finish = (): void => {}
    if (p.state !== 'activated' && !startingClicks.has(p.id)) {
      started = { quiet: false, done: new Promise<void>((r) => (finish = r)) }
      startingClicks.set(p.id, started)
    }
    try {
      const conn = await openActionConnection(scene)
      if (env.scene() !== scene || clickable(p.id, actionId, when)?.p !== p) return 'disabled'
      if (documentHeld(scene)) return 'busy'
      activations.set(p.id, sched.now())
      const method = `${p.id}.${action.command}`
      const reply = await dispatch(conn, JSON.stringify({ jsonrpc: '2.0', id: `host-action-${++actionCalls}`, method, params: action.args ?? {} }))
      return reply === undefined ? 'failed' : actionEnded(p, method, reply, started?.quiet)
    } catch (e) {
      log('error', `an action of ${p.id} failed in the host: ${errorForLog(e)}`)
      return 'failed'
    } finally {
      running.delete(key)
      if (started !== undefined && startingClicks.get(p.id) === started) startingClicks.delete(p.id)
      finish()
    }
  }

  function queueClick(pluginId: string, click: QueuedClick): void {
    const queue = queues.get(pluginId)
    if (queue !== undefined) {
      queue.push(click)
      return
    }
    const made = [click]
    queues.set(pluginId, made)
    void drainClicks(pluginId, made).catch((e: unknown) => log('error', `an action of ${pluginId} failed in the host: ${errorForLog(e)}`))
  }

  /** Runs a plugin's queued clicks, in click order and one at a time, once
   *  its start and the click that began it are over. Each is checked again
   *  as a click made now. The queue is dropped when it is no longer the
   *  plugin's: the plugin was turned off or removed, or its start failed
   *  (`activationFailed`). */
  async function drainClicks(pluginId: string, queue: QueuedClick[]): Promise<void> {
    /** When the wait for a held document ends. */
    let deadline: number | null = null
    try {
      while (queues.get(pluginId) === queue && queue.length > 0) {
        const p = plugins.get(pluginId)
        // A crashed plugin has its own toast.
        if (disposed || p === undefined || p.state === 'crashed') return
        if (p.state === 'blocked') {
          if (p.blocked !== null) blockedToast(p, p.blocked)
          return
        }
        if (p.retiring !== null) {
          await p.retiring.done
          continue
        }
        if (p.activation !== null) {
          await p.activation
          continue
        }
        const click = startingClicks.get(pluginId)
        const scene = env.scene()
        // The wait for a held document is bounded from here on, whether or
        // not the click that began the start has ended.
        if (scene === null || documentHeld(scene)) {
          deadline ??= Date.now() + timings.startMs
          const left = deadline - Date.now()
          if (left <= 0) {
            announceBusy()
            return
          }
          await Promise.race([nextNudge(left), ...(click === undefined ? [] : [click.done])])
          continue
        }
        deadline = null
        if (click !== undefined) {
          await Promise.race([click.done, nextNudge(timings.startMs)])
          continue
        }
        const next = queue.shift() as QueuedClick
        const found = clickable(pluginId, next.action, env.whenContext?.() ?? next.when)
        if (found === null || running.has(`${pluginId} ${next.action}`)) {
          log('info', `Plugin ${pluginId}: the queued action ${next.action} no longer applies, so it did not run.`)
          continue
        }
        const outcome = await runCommand(found.p, next.action, found.action, env.whenContext?.() ?? next.when, scene)
        if (outcome === 'busy') queue.unshift(next)
      }
    } finally {
      if (queues.get(pluginId) === queue) queues.delete(pluginId)
    }
  }

  const blockedToast = (p: Tracked, reason: BlockReason): void => {
    guardedHost(() => env.toast(cleanText(cannotRunText(shownName(p), reason), 400)))
  }

  /** `p`'s start failed. What waits behind it is dropped and the person told
   *  once, in place of the failure of the click that began the start. A
   *  document replaced meanwhile says nothing: the clicks were made on it. */
  function activationFailed(p: Tracked, why: NotStarted['why'] | { blocked: BlockReason }): void {
    const click = startingClicks.get(p.id)
    const queued = queues.get(p.id)
    if (why !== 'document' && (queued === undefined || queued.length === 0)) return
    if (click !== undefined) click.quiet = true
    queues.delete(p.id)
    if (why === 'held') announceBusy()
    else if (why === 'other') guardedHost(() => env.toast(cleanText(didNotStartText(shownName(p)), 400)))
    else if (why !== 'document') blockedToast(p, why.blocked)
  }

  /** Writes one line the host itself has to say to `p`'s console, which
   *  needs no realm. The limit is its own: one line per command and reason
   *  (the `key`) every `HOST_CONSOLE_GAP_MS`. */
  function hostConsole(p: Tracked, level: ConsoleLine['level'], text: string, key: string = text): void {
    const now = sched.now()
    const last = p.hostConsoleAt.get(key)
    if (last !== undefined && now - last < HOST_CONSOLE_GAP_MS) return
    // Kept in time order (oldest first): drop keys past the gap, and the
    // oldest past the cap, so the map stays bounded.
    p.hostConsoleAt.delete(key)
    p.hostConsoleAt.set(key, now)
    for (const [k, at] of p.hostConsoleAt) {
      if (now - at < HOST_CONSOLE_GAP_MS && p.hostConsoleAt.size <= HOST_CONSOLE_KEYS) break
      p.hostConsoleAt.delete(k)
    }
    const line = cleanText(text, 2_000)
    log(level === 'log' ? 'info' : level, `[${p.id}] ${line}`)
    if (env.console !== undefined) {
      p.consoleOut.push({ level, text: line, at: Date.now() })
      p.consoleTimer ??= setTimeout(() => guardedHost(() => flushConsole(p)), 1_000)
    }
  }

  let hostCalls = 0
  async function callCommand(pluginId: string, command: string, params: unknown): Promise<CallResult<unknown>> {
    const p = plugins.get(pluginId)
    const endCall = (why: CallFailure, detail = ''): CallResult<unknown> => {
      if (p !== undefined && !disposed) {
        const name = cleanText(command, 64)
        const text = `The host could not run the command ${name}: ${why.replace('_', ' ')}.${detail === '' ? '' : ` ${detail}`}`
        hostConsole(p, 'warn', cleanText(text, 600).replace(/[^\x20-\x7e]/g, '?'), `${name}\0${why}`)
      }
      return { ok: false, why }
    }
    try {
      if (disposed || p === undefined || p.state === 'crashed' || p.state === 'blocked') return endCall('unavailable')
      const declared = ((p.manifest as Manifest).contributes?.commands as { id?: unknown; class?: unknown }[] | undefined)?.find((c) => c.id === command)
      if (declared === undefined) return endCall('failed', 'The plugin does not declare it.')
      if (declared.class !== 'read_only') return endCall('not_read_only')
      const scene = env.scene()
      if (scene === null) return endCall('unavailable')
      if (documentHeld(scene)) return endCall('busy')
      const body = JSON.stringify({ jsonrpc: '2.0', id: `host-call-${++hostCalls}`, method: `${pluginId}.${command}`, params: params ?? {} })
      const conn = await openActionConnection(scene)
      if (env.scene() !== scene || plugins.get(pluginId) !== p) return endCall('unavailable')
      if (documentHeld(scene)) return endCall('busy')
      const reply = await dispatch(conn, body)
      if (reply === undefined) return endCall('failed')
      const parsed = JSON.parse(reply) as { result?: unknown; error?: { code?: unknown; message?: unknown; data?: { refusal?: unknown; why?: unknown } } }
      if (parsed.error === undefined) return { ok: true, value: parsed.result }
      const e = parsed.error
      if (plugins.get(pluginId) !== p || (p.state as RealmState) === 'crashed') return endCall('failed', 'The plugin stopped.')
      const why = e.data?.refusal === 'plugin_bad_result' && typeof e.data.why === 'string' ? e.data.why : e.code === -32602 ? String(e.message) : typeof e.message === 'string' ? e.message : ''
      return endCall('failed', cleanText(why, 400))
    } catch (e) {
      log('warn', `a call of ${pluginId}.${command} failed in the host: ${errorForLog(e)}`)
      return endCall('failed')
    }
  }

  // ---------------------------------------------------------------- sync
  /** A copy of `commands` whose `{ $t: key }` labels are the plain string of
   *  `english` (M5 D36): the registry keeps the label it is given, in the
   *  undo stack and in recordings, so it is resolved here, once. A key
   *  `english` lacks stays the `$t` object. The manifest is not changed. */
  const resolveLabels = (commands: unknown[], english: Messages): unknown[] =>
    commands.map((c) => {
      if (typeof c !== 'object' || c === null) return c
      const label = (c as { label?: unknown }).label
      if (typeof label !== 'object' || label === null) return c
      const key = (label as { $t?: unknown }).$t
      if (typeof key !== 'string' || !Object.prototype.hasOwnProperty.call(english, key) || typeof english[key] !== 'string') return c
      // Cleaned and capped like a manifest label; empty once cleaned stays
      // the `$t` object, so the registry falls back to the command's name.
      const text = cleanText(english[key], MAX_LABEL_CHARS)
      return text === '' ? c : { ...c, label: text }
    })

  const register = (p: Tracked): boolean => {
    const scene = env.scene()
    if (scene === null) return false
    const commands = (p.manifest as Manifest).contributes?.commands
    try {
      scene.unregister_plugin_commands(p.id)
      const list = Array.isArray(commands) ? commands : []
      scene.register_plugin_commands(p.id, JSON.stringify(resolveLabels(list, langs.get(p.id)?.english ?? {})))
      return true
    } catch (e) {
      log('error', `Plugin ${p.id} ${p.version}: its commands could not be registered: ${errorForLog(e)}`)
      return false
    }
  }

  // `installed_at_ms` is in it: an install of the same version over itself
  // replaces the code.
  const keyOf = (installed: Installed): string =>
    JSON.stringify([installed.version, installed.installed_at_ms, [...installed.grant].sort(), [...installed.optional_granted].sort()])

  /** Whether `p` is blocked by what the store says, which only the store
   *  lifts. */
  function storeBlocked(p: Tracked): boolean {
    return p.state === 'blocked' && p.blocked !== null && STORE_BLOCKS.has(p.blocked)
  }

  /** Whether `p` starts with Hew: it asks to and the person allowed it. */
  function startsWithHew(p: Tracked): boolean {
    const activation = (p.manifest as Manifest).activation
    return p.installed.startup_allowed && Array.isArray(activation) && activation.includes('on_startup')
  }

  /** Blocks `p` for `reason`, stopping a realm it has or is starting. Its
   *  commands stay registered and answer `unavailable`. */
  function block(p: Tracked, reason: BlockReason): void {
    if (p.state === 'crashed') return
    const running = p.realm !== null || p.activation !== null || p.state === 'activating' || p.state === 'activated'
    if (running) teardown(p, { kind: 'unload', reason: 'disable' })
    // Its windows stay under the notice that says why; they open again
    // only when asked.
    stopWindows(p.id)
    closeListener(p)
    // Stopped by a review mark or the plugin list, it starts again if that
    // lifts; any other block forgets that it ran.
    if (reason === 'needs_review' || reason === 'blocked') p.resume = p.resume || running
    else if (STORE_BLOCKS.has(reason)) p.resume = false
    if (p.state !== 'blocked' || p.blocked !== reason) log('info', `Plugin ${p.id} ${p.version} cannot run now (${reason}).`)
    p.blocked = reason
    setState(p, 'blocked', reason)
  }

  /** Developer mode, asked of the shell; off when it cannot say, so a
   *  folder plugin never runs on a guess. */
  async function devModeNow(): Promise<boolean> {
    if (env.store.devMode === undefined) return false
    try {
      return (await env.store.devMode()) === true
    } catch {
      return false
    }
  }

  // Nothing is read before the host may (`env.ready`).
  let syncing: Promise<boolean> = (env.ready ?? Promise.resolve()).then(
    () => true,
    () => true,
  )
  /** How often a reload is tried again after the list could not be read,
   *  and how long the first wait is (each wait is longer). */
  const MAX_LIST_RETRIES = 3
  const LIST_RETRY_MS = 200
  /** Plugins whose next sync reloads them whatever changed. */
  const forced = new Set<string>()
  /** Reads the store and applies it; resolves false when the list could
   *  not be read (or the host is gone), so nothing changed. */
  function sync(): Promise<boolean> {
    syncing = syncing.then(syncNow, syncNow)
    return syncing
  }
  async function reload(id: string): Promise<void> {
    if (!disposed) forced.add(id)
    await sync()
  }

  /** The plugins a Reload is under way for. */
  const restarting = new Set<string>()
  async function restartPlugin(id: string): Promise<void> {
    const p = plugins.get(id)
    if (disposed || p === undefined || restarting.has(id) || p.state === 'blocked') return
    const left = [...(windows.get(id)?.values() ?? [])].some((w) => w.halted || w.surface?.stopped === true)
    if (p.state !== 'crashed' && !left) return
    restarting.add(id)
    try {
      await reload(id)
      const next = plugins.get(id)
      if (next !== undefined) await activate(next, 'surface')
    } finally {
      restarting.delete(id)
    }
  }

  /** Failed list reads in a row while a reload waited. */
  let listRetries = 0
  async function syncNow(): Promise<boolean> {
    if (disposed) return false
    // Taken before the store is read, so the list is at least as new as
    // the change that asked for the reload; one asked for while this runs
    // waits for the next sync, which it queued.
    const force = new Set(forced)
    forced.clear()
    let listed: Listed[]
    try {
      listed = await env.store.list()
      listRetries = 0
    } catch (e) {
      log('warn', `The plugin list could not be read: ${errorForLog(e)}`)
      // A reload that was asked for is not lost: it waits for the next
      // sync, and a few more are asked for, each a little later.
      if (force.size > 0 && !disposed) {
        for (const id of force) forced.add(id)
        if (listRetries < MAX_LIST_RETRIES) {
          listRetries++
          setTimeout(() => void sync(), LIST_RETRY_MS * listRetries)
        }
      }
      return false
    }
    if (disposed) return false
    const present = new Set<string>()
    const names = new Map<string, LocalizableString>()
    for (const l of listed) {
      present.add(l.kind === 'installed' ? l.installed.id : l.id)
      if (l.kind === 'installed') names.set(l.installed.id, l.manifest.name)
    }
    // Before anything is published: the plugins' own languages (D37).
    await Promise.all(
      listed.flatMap((l) => (l.kind === 'installed' ? [loadLang(l.installed.id, l.installed, l.manifest, force.has(l.installed.id))] : [])),
    )
    if (disposed) return false
    for (const id of [...langs.keys()]) if (!names.has(id)) langs.delete(id)
    for (const id of [...langNotes.keys()]) if (!names.has(id)) langNotes.delete(id)
    installedNames = names
    // A removed plugin's failures do not count against a later install of it.
    for (const id of [...failedCounts.keys()]) {
      if (present.has(id)) continue
      failedCounts.delete(id)
      guardedHost(() => env.failures?.(id, 0))
    }
    guardedHost(() => env.sweepUiState?.(present))
    const devMode = await devModeNow()
    if (disposed) return false
    const enabled = new Map<string, { installed: Installed; manifest: PluginManifest }>()
    for (const l of listed) {
      if (l.kind === 'installed' && l.installed.enabled && l.manifest.id === l.installed.id) enabled.set(l.installed.id, l)
    }
    for (const [id, p] of [...plugins]) {
      if (enabled.has(id)) continue
      // Turned off or uninstalled: its windows go, with no message.
      dropWindows(id, true)
      const release = stopRetiring(p)
      teardown(p, { kind: 'unload', reason: 'disable' })
      plugins.delete(id)
      queues.delete(id)
      release()
      showWindows()
      // Turned off or uninstalled: an act before that counts for nothing.
      activations.delete(id)
      try {
        env.scene()?.unregister_plugin_commands(id)
      } catch {
        /* the scene is gone */
      }
    }
    for (const [id, { installed, manifest }] of enabled) {
      const key = keyOf(installed)
      const blockedBy = storeBlock(installed, devMode)
      let p = plugins.get(id)
      // Only the permissions changed: the same install, and no reload asked.
      const grantOnly =
        p !== undefined &&
        p.key !== key &&
        p.version === installed.version &&
        p.installed.installed_at_ms === installed.installed_at_ms &&
        !force.has(id)
      // A crashed plugin stays crashed: it takes the new record and nothing
      // else, so its commands stay unregistered.
      if (p !== undefined && grantOnly && p.state === 'crashed') {
        p.installed = installed
        p.manifest = manifest
        p.key = key
        continue
      }
      // So does one a failed start blocked, which a change of grant does not
      // try again. What the store says may still block it for its own reason.
      if (p !== undefined && grantOnly && p.state === 'blocked' && !storeBlocked(p) && !onlyAddsOptional(p.installed, installed)) {
        p.installed = installed
        p.manifest = manifest
        p.key = key
        if (blockedBy !== null) block(p, blockedBy)
        continue
      }
      // A change that only adds optional permissions keeps the plugin as it
      // is and applies the grant to it in place; anything else rebuilds it.
      const widened = p !== undefined && grantOnly && onlyAddsOptional(p.installed, installed)
      if (p !== undefined && (p.key === key || widened) && !force.has(id)) {
        stopRetiring(p)()
        // A folder's refreshed manifest keeps the version and the grant.
        const manifestChanged = JSON.stringify(p.manifest) !== JSON.stringify(manifest)
        p.installed = installed
        p.manifest = manifest
        p.key = key
        if (widened) {
          applyGrant(p)
          widenListener(p)
        }
        if (blockedBy !== null) block(p, blockedBy)
        else if (storeBlocked(p)) {
          // The store lets it run again: it starts if it starts with Hew,
          // or if a review mark or a block stopped it while it ran.
          const resume = p.resume
          p.resume = false
          p.blocked = null
          setState(p, 'enabled')
          void readIcons(p, manifestChanged)
          if (startsWithHew(p)) startUp(p)
          else if (resume) void activate(p, 'command')
          continue
        } else p.resume = false
        if (manifestChanged) void readIcons(p, true)
        continue
      }
      // Running, starting, or stopped by a start that could not read its
      // code (which the change may have fixed); or rebuilt from running by
      // an earlier sync that saw the record change (a folder's refresh
      // tells the store first and asks for the reload after).
      const wasRunning =
        p !== undefined &&
        (p.state === 'activating' || p.state === 'activated' || (p.state === 'blocked' && !storeBlocked(p)) || (p.resume && p.state === 'enabled'))
      // For a change of grant: not running (never started, or unloaded or
      // unloading for being idle) stays so, and a permission taken back from
      // one that runs or is starting restarts it.
      const unloading = p !== undefined && p.realm !== null && p.realm.unloading !== null
      const stopped = grantOnly && (p?.state === 'enabled' || unloading)
      const restart = p !== undefined && grantOnly && !unloading && (p.state === 'activating' || p.state === 'activated') && takesBack(p.installed, installed)
      // Opening a window again starts its plugin, so a change of grant does
      // not do it for one that is stopped or could not start.
      const windowsStayStopped = stopped || (grantOnly && p?.state === 'blocked')
      // A package that replaces another (an update, an install over it, a
      // roll back) lets the calls running in the old realm end first. A
      // developer folder, a reload asked for, a block and a permission taken
      // back stop it at once.
      const drains =
        p !== undefined &&
        p.realm !== null &&
        p.realm.forwards.size > 0 &&
        !force.has(id) &&
        blockedBy === null &&
        p.installed.source.kind !== 'dir' &&
        installed.source.kind !== 'dir' &&
        (p.version !== installed.version || p.installed.installed_at_ms !== installed.installed_at_ms) &&
        !takesBack(p.installed, installed)
      if (p !== undefined && drains) {
        if (p.retiring === null) {
          let resolve: () => void = () => {}
          const done = new Promise<void>((r) => (resolve = r))
          p.retiring = { realm: p.realm!, done, resolve }
          log('info', `Plugin ${p.id} ${p.version} is replaced once the commands it is running have ended.`)
        }
        continue
      }
      let release: () => void = () => {}
      if (p !== undefined) {
        release = stopRetiring(p)
        // A window the new manifest no longer declares closes while the
        // old realm can still hear it; the rest get new frames once the
        // new realm runs, and the old one is told nothing of them.
        for (const window of [...(windows.get(id)?.keys() ?? [])]) {
          if (declaredWindow(manifest, window) === null) closeWindow(id, window, 'host')
        }
        dropWindows(id, false)
        teardown(p, { kind: 'unload', reason: 'reload' })
      }
      p = {
        id,
        version: installed.version,
        name: displayName(manifest),
        installed,
        manifest,
        key,
        // Only a folder's new version is followed by the reload that starts
        // it again; a package's update is not.
        resume: wasRunning && !force.has(id) && installed.source.kind === 'dir' && p !== undefined && p.version !== installed.version,
        state: 'enabled',
        blocked: null,
        realm: null,
        activation: null,
        joiners: new Set(),
        gen: (p?.gen ?? 0) + 1,
        retiring: null,
        drainExpired: false,
        held: [],
        heldDropped: 0,
        listener: null,
        listenerOpening: null,
        bridge: null,
        eventStarts: { nextAt: p?.eventStarts.nextAt ?? 0, gapMs: p?.eventStarts.gapMs ?? timings.eventStartMs, timer: null },
        writes: p?.writes ?? new Map(),
        writeTimer: null,
        flushed: p?.flushed ?? Promise.resolve(),
        unmigrated: p?.unmigrated ?? new Map(),
        reported: null,
        reportedBy: 0,
        reportRetry: null,
        icons: new Map(),
        iconRead: 0,
        consoleOut: [],
        consoleTimer: null,
        hostConsoleAt: new Map(),
      }
      plugins.set(id, p)
      release()
      setState(p, 'enabled')
      void readIcons(p)
      if (!register(p)) {
        setState(p, 'crashed')
        continue
      }
      if (blockedBy !== null) {
        block(p, blockedBy)
        continue
      }
      if (windowsStayStopped) {
        stopWindows(id)
        showWindows()
      }
      if (stopped) continue
      if (startsWithHew(p)) startUp(p)
      else if (restart || (wasRunning && force.has(id))) void activate(p, 'command')
      if (!windowsStayStopped) reopenWindows(p)
    }
    // Every plugin that should listen for its events and does not yet.
    for (const p of plugins.values()) ensureListener(p)
    announceBlocks(listed)
    flushLangNotes()
    publish()
    return true
  }

  /** The blocks said and still waiting to be on screen. */
  const announcing = new Set<string>()

  const blockRows = (listed: readonly Listed[]) =>
    listed.flatMap((l) =>
      l.kind === 'installed' ? [{ id: l.installed.id, version: l.installed.version, blocked: blockOf(l.installed) !== null, installed: l.installed, manifest: l.manifest }] : [],
    )

  /** Tells the person of each block the plugin list has newly put on an
   *  installed plugin, turned on or not (INDEX-PLAN I47). Another window may
   *  have announced and recorded one since `listed` was read, so where there
   *  are Web Locks the records are read again under one: two windows then
   *  neither say a block twice nor forget each other's keys. */
  function announceBlocks(listed: readonly Listed[]): void {
    const locks = env.locks !== undefined ? env.locks : typeof navigator !== 'undefined' && navigator.locks ? (navigator.locks as unknown as NonNullable<HostEnv['locks']>) : null
    if (locks === null) {
      sayBlocks(listed)
      return
    }
    if (!blocksChanged(blockRows(listed))) return
    locks
      .request('hew-plugins-blocked', async () => {
        const now = await env.store.list()
        if (!disposed) sayBlocks(now)
      })
      .catch((e: unknown) => log('warn', `The blocked plugins could not be announced: ${errorForLog(e)}`))
  }

  function sayBlocks(listed: readonly Listed[]): void {
    for (const row of newBlocks(blockRows(listed))) {
      const key = blockKey(row)
      if (announcing.has(key)) continue
      announcing.add(key)
      const { id, installed, manifest } = row
      const reason = cleanText(blockOf(installed)?.reason ?? '', MAX_BLOCK_REASON_CHARS)
      const said = turnedOffText(pluginName(id, manifest.name, langOf(id)), reason)
      const mark = (): void => {
        announcing.delete(key)
        blockShown(key)
      }
      guardedHost(() => {
        const later = env.toast(said, { announcement: true })
        if (later) later(mark)
        else mark()
      })
    }
  }

  /** What the surfaces of a plugin the list blocked say, else undefined. */
  const listBlockLine = (p: Tracked): string | undefined =>
    p.state === 'blocked' && p.blocked === 'blocked' ? blockedLine(blockOf(p.installed)?.reason ?? '') : undefined

  function startUp(p: Tracked): void {
    // The start itself waits while a command holds the document.
    if (plugins.get(p.id) === p && p.state === 'enabled') void activate(p, 'startup')
  }

  /** Tells every realm and window that runs, or is starting, what the
   *  units or the theme are now. */
  function tellAll(message: () => UnitsMessage | ThemeMessage): void {
    guardedHost(() => {
      const now = message()
      for (const p of plugins.values()) {
        if (p.realm !== null && p.realm.unloading === null) post(p, now)
        for (const entry of windows.get(p.id)?.values() ?? []) {
          const s = entry.surface
          if (s !== null && !s.closed && !s.stopped) postSurface(s, now)
        }
      }
    })
  }
  const unlistenUnits = env.onUnitsChange?.(() => tellAll(unitsMessage)) ?? (() => {})
  const unlistenTheme = env.onThemeChange?.(() => tellAll(themeMessage)) ?? (() => {})

  const unlistenStore = env.store.onChanged(() => void sync())
  // A folder plugin's folder changed. The notice is a hint: the store is
  // read again either way. Files changed with the same permissions reload
  // the plugin; a change the person must review has already marked the
  // record, which the sync reads.
  const unlistenDev =
    env.store.onDevChanged?.((change) => {
      if (!change.manifest_changed && change.problem === null) void reload(change.id)
      else void sync()
    }) ?? (() => {})

  return {
    serve,
    displayName: nameToShow,
    dispatch,
    async sync() {
      await sync()
    },
    reload,
    failedReplies: (id) => failedCounts.get(id) ?? 0,
    states() {
      const out: Record<string, RealmState> = {}
      for (const [id, p] of plugins) out[id] = p.state
      return out
    },
    reasons() {
      const out: Record<string, BlockReason> = {}
      for (const [id, p] of plugins) if (p.state === 'blocked' && p.blocked !== null) out[id] = p.blocked
      return out
    },
    noteUserActivation(id) {
      // Whatever its state: a click that wakes a plugin counts.
      if (!disposed && plugins.has(id)) activations.set(id, sched.now())
    },
    runAction,
    callCommand,
    hostConsole(plugin, text, key) {
      const p = plugins.get(plugin)
      // Never keyed on the text, which may be the plugin's: a caller with no key shares one.
      if (p !== undefined && !disposed) hostConsole(p, 'warn', cleanText(text, 600).replace(/[^\x20-\x7e]/g, '?'), key ?? 'host')
    },
    restartPlugin,
    openWindow,
    closeWindow(id, window, reason) {
      guardedHost(() => closeWindow(id, window, reason))
    },
    openWindows(id) {
      return [...(windows.get(id)?.keys() ?? [])]
    },
    surfaceEdit,
    listening() {
      return [...plugins.values()]
        .filter((p) => p.listener?.ready === true)
        .map((p) => p.id)
        .sort()
    },
    dispose() {
      if (disposed) return
      disposed = true
      queues.clear()
      unlistenStore()
      unlistenUnits()
      unlistenTheme()
      unlistenLocale()
      unlistenDev()
      unlistenStorage()
      unregisterSink()
      unregisterLifecycle()
      unsubscribeBusy()
      unsubscribeCompounds()
      for (const p of plugins.values()) {
        if (p.reportRetry !== null) clearTimeout(p.reportRetry)
        p.reportRetry = null
        dropWindows(p.id, true)
        const release = stopRetiring(p)
        teardown(p, { kind: 'unload', reason: 'window_closed' })
        release()
        try {
          env.scene()?.unregister_plugin_commands(p.id)
        } catch {
          /* the scene is gone */
        }
      }
      plugins.clear()
      // No window is left.
      showWindows()
      closeActionConnection()
      guardedHost(() => env.contributions?.publish({ plugins: [], names: new Map() }))
      for (const w of waiting.splice(0)) w()
      nudge()
    },
  }
}
