/**
 * Starts the plugin host for one document window. Reached only through
 * `preview/loaderRoots.ts` (`loadPluginHost`), which a production build
 * compiles to `null`, and started by `App.tsx` only while the Plugins
 * Preview switch is on.
 *
 * It fills the forward router (so the live bridge, where the registry turns
 * that on, asks this host for a plugin's answer), and, when the test
 * harness exists, adds `__hew_test.plugins`. A plugin's request for more
 * permissions is put to the person through the store's `setGrant` (on the
 * desktop, the shell's native confirmation). On the desktop it also shows
 * the live API's request to load a plugin from a folder
 * (`DevRequestNotice`) in a corner of this window, and tells the shell
 * that this window runs a host (`plugin_host_present`) from start to stop,
 * so the live API refuses `plugins_off` while no window does.
 *
 * A plugin's windows are drawn by the window's own layer (`PluginWindowLayer`,
 * mounted by `App.tsx` from what `windowStore.ts` publishes), and each frame
 * goes in the element that layer gives. Shop Mode has no layer and no
 * windows. The form and web page sheets are drawn in both (`sheetLayer.tsx`).
 */

import { i18n } from '@lingui/core'
import { createElement } from 'react'
import { createRoot } from 'react-dom/client'
import { setForwardRouter } from '../api/forwardRouter'
import type { ActionOutcome, ContributionsView, PluginSheetStore, PluginToastLook, PluginUi, ToastShown, PluginWindows, SurfaceEdit, WhenAppState } from '../preview/pluginUiTypes'
import type { LiveBridgeDeps } from '../api/liveBridge'
import type { ExtraPagesStore, ExtraPagesView } from '../print/extraRows'
import { isTauri } from '../io/fileHost'
import * as LogStore from '../log/LogStore'
import { dispatchForwardedKey } from '../keymap/forwarded'
import { isMac, isWindows } from '../platform'
import { readAppliedTheme } from '../theme/applyTheme'
import * as kernelModule from '../wasm/pkg/wasm_api.js'
import { createContributionStore } from './contributionStore'
import { MAX_ICON_BYTES } from './contributionView'
import { DevRequestNotice } from './DevRequestNotice'
import { onHewLocaleChange as onLocaleChange } from './langEnv'
import { desktopPluginClipboard, desktopPluginFiles, type ShellInvoke } from './filesDesktop'
import { webPluginClipboard, webPluginFiles } from './filesWeb'
import {
  createPluginHost,
  type BlockReason,
  type ConsoleLine,
  type PluginHost,
  type RealmChannel,
  type RealmState,
  type ReportedState,
  type SurfaceChannel,
  type SurfaceInfo,
} from './hostCore'
import { noteConsole, noteFailures, noteHostState, resetHostState } from './hostState'
import { hostUnits } from './hostUnits'
import { errorForLog, toPluginError } from './pluginError'
import { pluginInstaller, startPluginListCheck } from './installer'
import { hostToast } from './pluginToast'
import { createPluginUi } from './pluginUi'
import { whenContextFrom } from './contributionView'
import { createPrintHostFacade } from './printHostFacade'
import { createPluginPrintStore } from './printStore'
import { createHostSheetStore } from './sheetHostFacade'
import type { PluginSheetStoreHandle } from './sheetStore'
import { sweepPluginUiState } from './pluginUiState'
import { createRealmFrame, createSurfaceFrame } from './realm/frame'
import { createPluginSheets } from './sheetLayer'
import { getCheckSources } from '../settings/checkSources'
import { readThemeTokens } from './themeTokens'
import { desktopStorage, webStorage } from './storageBackend'
import { webGrantDecider } from './grantSheet'
import { invokeShell, storeAccessForWindow, storeGrantDecider } from './storeAccess'
import { watchPluginUpdates } from './updateMark'
import { createWindowStore } from './windowStore'
import { allowPluginWindowsForSession, checkLinuxPreconnect, onPluginWindowsGate, windowGateFor, windowTier } from './windowsGate'

export interface PluginHostOptions {
  bridge: LiveBridgeDeps
  /** A toast for a plugin; the message already carries its name. */
  toast(message: string, look?: PluginToastLook): void | ToastShown
  /** Given the plugin windows to draw when the host starts, and null when
   *  it stops. Absent where there is no window layer. */
  onPluginWindows?(windows: PluginWindows | null): void
  /** `'shop'` for Shop Mode: viewer grants, no permission requests, no
   *  desktop request notice. Absent in a document window. */
  platform?: 'shop'
  /** Where the test hooks (`plugins`) go: the window's harness object
   *  (Shop's `__hew_shop_test`). Absent: `window.__hew_test`. */
  harness?: Record<string, unknown> | null
  /** Given the window's way to plugin menus and toolbars when the host
   *  starts, and null when it stops. */
  onPluginUi?(ui: PluginUi | null): void
  /** Given the store of plugin print pages when the host starts, and null
   *  when it stops (M5 D29). Absent where the window has no print dialog or
   *  the `plugin-contributions` behavior is off. */
  onPluginPrint?(store: ExtraPagesStore | null): void
  /** Given the store of plugin lists when the host starts, and null when it
   *  stops (M5 D44). Shop Mode only: the editor draws no lists. */
  onPluginSheets?(store: PluginSheetStore | null): void
  /** Whether a document is open, for the lists' menu rows; a window that
   *  does not say has one. */
  hasDocument?(): boolean
  /** The window's state now, which a `when` clause is read from: what an
   *  action that waited for its plugin to start is checked against. */
  appState?(): WhenAppState
  /** Given the host's `surfaceEdit` when it starts, and null when it
   *  stops: what a native Edit menu command asks first. */
  onSurfaceEdit?(edit: SurfaceEdit | null): void
  /** Told each time it changes whether a plugin window's text field has the
   *  keyboard (`HostEnv.onSurfaceFieldFocus`). */
  onSurfaceFieldFocus?(focused: boolean): void
  /** The same for a control of one (`HostEnv.onSurfaceControlFocus`). */
  onSurfaceControlFocus?(focused: boolean): void
}

/** What the test harness can do with the host. */
export interface PluginTestHooks {
  /** Dispatches a frame on a first-party connection of this window, as a
   *  socket client would, with forwards served by the host. */
  call(frame: string): Promise<string>
  states(): Record<string, RealmState>
  /** Why each `blocked` plugin is (`states()` says `blocked`). */
  reasons(): Record<string, BlockReason>
  /** Stands in for a person's act in plugin `id`'s own UI: for a few
   *  seconds the plugin may ask for an optional permission, once. A click
   *  on one of its actions does the same (`PluginUi.run`). */
  activate(id: string): void
  /** The plugins a listener connection is open for. */
  listening(): string[]
  /** What the print dialog draws from now (rows, pages, the waiting reason,
   *  the "Drawing pages" box); null where this window has no print store. */
  printView(): ExtraPagesView | null
  /** Opens plugin `id`'s window `window`, as `hew.ui.open` does. */
  openWindow(id: string, window: string, params?: unknown): Promise<void>
  /** The ids of plugin `id`'s open windows. */
  openWindows(id: string): string[]
  /** A native Edit menu command `command` arriving now, as the desktop's
   *  menu would send it, with the clipboard holding `clipboardText`:
   *  whether a plugin window took it (`PluginHost.surfaceEdit`). */
  surfaceEdit(command: string, clipboardText: string | null): boolean
  /** The view of contributed menus and toolbars this window last asked its
   *  UI for, or null before it asked. */
  contributions(): ContributionsView | null
  /** Runs an item as a click on it would, with the window state of that
   *  view; `disabled` before there is one. */
  runItem(id: string): Promise<ActionOutcome>
  /** Turns plugin windows on for this session on every tier, whatever
   *  the tier's constant says (`windowsGate.ts`). Present only in a
   *  test-hook build (`VITE_HEW_TEST=1`, or the dev server). */
  allowPluginWindows?(): void
  /** The same call under the name the Windows gate run of R43 uses. */
  allowWindowsOnWindows?(): void
}

function grantJson(id: string, document: string, namesJson: string, viewer: boolean): string {
  const fn = (kernelModule as unknown as Record<string, unknown>).plugin_grant_json
  if (typeof fn !== 'function') throw new Error('this kernel cannot grant plugins')
  return (fn as (a: string, b: string, c: string, d: boolean) => string)(id, document, namesJson, viewer)
}

/** `invoke` with what a raw body takes beside its arguments. */
const invokeRaw: ShellInvoke = async (command, args, options) => {
  const { invoke } = await import('@tauri-apps/api/core')
  return invoke(command, args, options)
}

function mountPoint(): HTMLElement {
  const mount = document.createElement('div')
  mount.setAttribute('aria-hidden', 'true')
  // oxlint-disable-next-line lingui/no-unlocalized-strings -- CSS
  mount.style.cssText = 'position:fixed;width:0;height:0;overflow:hidden;pointer-events:none;left:-1px;top:-1px'
  document.body.appendChild(mount)
  return mount
}

async function openSurface(node: HTMLElement, info: SurfaceInfo, onLoadAgain: () => void): Promise<SurfaceChannel> {
  const frame = await createSurfaceFrame(node, { handshakeMs: 5_000, title: info.title, onLoadAgain })
  return {
    port: frame.port,
    focused: () => frame.focused(),
    blur: () => frame.blur(),
    onFocusEnter: (fn) => frame.onFocusEnter(fn),
    restoreFocus: () => frame.restoreFocus(),
    remove: (refocus) => frame.remove(refocus),
  }
}

async function openRealm(mount: HTMLElement, main: ArrayBuffer, onNavigate: () => void): Promise<RealmChannel> {
  const frame = await createRealmFrame(mount, { handshakeMs: 5_000, onNavigate })
  const channel = new MessageChannel()
  frame.control.postMessage({ t: 'boot', code: main }, [main, channel.port2])
  return {
    control: frame.control,
    port: channel.port1,
    remove: () => frame.remove(),
  }
}

/** Calls `listener` when the theme applied to the page changes (the app
 *  root's `data-theme`, which also follows the system under Auto), and when
 *  the language does (the font tokens follow it). */
export function onThemeChange(listener: () => void, root: HTMLElement = document.documentElement): () => void {
  const observer = new MutationObserver(() => listener())
  // `lang` is set after the language's own notice (`i18n/activate.ts`).
  observer.observe(root, { attributes: true, attributeFilter: ['data-theme', 'lang'] })
  const stopLocale = i18n.on('change', () => listener())
  return () => {
    observer.disconnect()
    stopLocale()
  }
}

/** How long a count of failed commands waits for more before it is sent. */
const FAILURE_REPORT_MS = 1_000

/**
 * The shell's record of a plugin's states and console (desktop). A refusal
 * (`report_too_often`, `console_rate_limited`, a plugin just uninstalled)
 * is logged once per plugin and kind, as an info line, and never reaches
 * the plugin. A refused state report also rejects the promise `report`
 * returns, so the host knows the state was not taken.
 *
 * Each state report carries `seq`, strictly increasing within this page:
 * `max(now in ms, last + 1)`, so it also increases across a reload of the
 * page (a new recorder starts from the clock). The shell keeps, per
 * window, the report with the highest `seq` and ignores an older one that
 * arrives after it (the calls run on their own threads and can land out
 * of order).
 */
export function shellRecorder(invoke: typeof invokeShell = invokeShell): {
  report(id: string, state: ReportedState, reason: string | null): Promise<void>
  console(id: string, lines: ConsoleLine[]): void
  failures(id: string, count: number): void
} {
  const told = new Set<string>()
  // The newest count of each plugin waiting to be sent.
  const failed = new Map<string, number>()
  let lastSeq = 0
  const swallow = (id: string, what: string) => (e: unknown) => {
    const key = `${id} ${what} ${toPluginError(e).refusal}`
    if (told.has(key)) return
    told.add(key)
    LogStore.log.info('plugins', `the shell did not take ${what} for ${id}: ${errorForLog(e)}`)
  }
  return {
    report(id, state, reason) {
      const seq = Math.max(Date.now(), lastSeq + 1)
      lastSeq = seq
      // oxlint-disable-next-line lingui/no-unlocalized-strings -- log line wording
      const logRefusal = swallow(id, 'a state')
      return invoke('plugin_report_state', reason === null ? { id, state, seq } : { id, state, reason, seq }).then(
        () => undefined,
        (e: unknown) => {
          logRefusal(e)
          throw e
        },
      )
    },
    console(id, lines) {
      // oxlint-disable-next-line lingui/no-unlocalized-strings -- log line wording
      void invoke('plugin_console_append', { id, lines }).catch(swallow(id, 'console lines'))
    },
    failures(id, count) {
      const waiting = failed.has(id)
      failed.set(id, count)
      if (waiting) return
      // At most one call a second per plugin, with the count as it is then.
      setTimeout(() => {
        const latest = failed.get(id)
        failed.delete(id)
        // oxlint-disable-next-line lingui/no-unlocalized-strings -- log line wording
        void invoke('plugin_report_failures', { id, count: latest }).catch(swallow(id, 'a failure count'))
      }, FAILURE_REPORT_MS)
    },
  }
}

/** Starts the host; returns the function that stops it. */
export function startPluginHost(opts: PluginHostOptions): () => void {
  const mount = mountPoint()
  const store = storeAccessForWindow()
  const shell = isTauri ? shellRecorder() : null
  const platform = opts.platform ?? (isTauri ? 'desktop' : 'web')
  // Each tier reads its own gate (CB-RULINGS R43, R45); Shop refuses every
  // window anyway.
  const tier = platform === 'shop' ? null : windowTier(platform, { isMac, isWindows })
  const windowGate = tier === null ? undefined : windowGateFor(tier)
  // On the Linux desktop the plugin-window warning shows until the shell says
  // link preconnect is off in this webview.
  if (tier === 'linux-desktop' && isTauri) void checkLinuxPreconnect((command) => invokeShell(command))
  // Who puts a plugin's request to the person: the shell's own
  // confirmation on the desktop, the page's sheet on the web, nobody on
  // Shop (which refuses every request first).
  const grants = platform === 'desktop' ? storeGrantDecider(store) : platform === 'web' ? webGrantDecider : undefined
  const contributions = createContributionStore()
  const sheetLayer = createPluginSheets()
  // Shop refuses every window, so it has nothing to draw one with.
  const windowStore =
    platform === 'shop'
      ? null
      : createWindowStore({
          contributions,
          // Only the plugin's title icon is read through this.
          readFile: (id, path) => store.readFile(id, path, MAX_ICON_BYTES),
          closeWindow: (id, window) => host.closeWindow(id, window, 'user'),
          restartPlugin: (id) => host.restartPlugin(id),
          createFrame: openSurface,
          log: (message) => LogStore.log.warn('plugins', message),
        })
  // The lists of Shop Mode: made only for a window that asked for them. The
  // host tells the store of a plugin's `hew.ui.sheet.refresh`; where there is
  // none (the editor) the call answers `{}` and nothing else happens.
  let sheetStore: PluginSheetStoreHandle | null = null
  const wantsSheets = platform === 'shop' && opts.onPluginSheets !== undefined
  const host: PluginHost = createPluginHost({
    // The plugin list's cached blocks are applied before the plugins are
    // read (INDEX-PLAN I41).
    ready: startPluginListCheck(getCheckSources()),
    scene: () => opts.bridge.getScene(),
    ...(wantsSheets ? { onSheetRefresh: (plugin: string, sheet: string) => sheetStore?.refresh(plugin, sheet) } : {}),
    bridge: opts.bridge,
    ...(opts.appState === undefined ? {} : { whenContext: () => whenContextFrom(opts.appState!()) }),
    platform,
    store,
    ...(grants === undefined ? {} : { grants }),
    storage: isTauri ? desktopStorage(invokeShell) : webStorage(),
    contributions,
    sweepUiState: sweepPluginUiState,
    grantJson,
    openRealm: (main, onNavigate) => openRealm(mount, main, onNavigate),
    ...(windowStore === null ? {} : { openSurface: windowStore.openSurface, windowLayer: windowStore.layer }),
    ...(windowGate === undefined ? {} : { windowGate }),
    sheets: sheetLayer.sheets,
    // Shop's grant refuses every file and clipboard call before these.
    files: isTauri ? desktopPluginFiles(invokeRaw) : webPluginFiles(),
    clipboard: isTauri ? desktopPluginClipboard(invokeRaw) : webPluginClipboard(),
    ...hostUnits(),
    themeTokens: () => readThemeTokens(),
    onThemeChange,
    isMac,
    forwardKey: (key, options) => void dispatchForwardedKey(key, options),
    onSurfaceFieldFocus: (focused) => opts.onSurfaceFieldFocus?.(focused),
    onSurfaceControlFocus: (focused) => opts.onSurfaceControlFocus?.(focused),
    toast: (message, options) => opts.toast(...hostToast(message, options)),
    report(id, state, reason) {
      noteHostState(id, state, reason)
      return shell?.report(id, state, reason)
    },
    console(id, lines) {
      noteConsole(id, lines)
      shell?.console(id, lines)
    },
    failures(id, count) {
      noteFailures(id, count)
      // Zero is a removed plugin: the shell forgot its count with it.
      if (count > 0) shell?.failures(id, count)
    },
    log: (level, message) => LogStore.log[level]('plugins', message),
    locale: () => i18n.locale || 'en',
    onLocaleChange,
    theme: () => readAppliedTheme(),
  })
  setForwardRouter(host)
  if (windowStore !== null) opts.onPluginWindows?.(windowStore.windows)
  void host.sync()
  // The update mark and its notice, from the cached list (INDEX-PLAN I54).
  const stopUpdates = watchPluginUpdates(
    pluginInstaller(),
    (message) => opts.toast(message, { isError: false, announcement: true }),
    opts.platform,
  )
  const plainUi = createPluginUi({
    store: contributions,
    host,
    ...(windowGate === undefined ? {} : { noWindows: { now: () => !windowGate.pluginWindows(), subscribe: onPluginWindowsGate } }),
  })
  // A click on a plugin's item is the person's own: a window it opens or
  // brings forward takes the keyboard.
  const ui: PluginUi = {
    ...plainUi,
    run: (itemId, app) => (windowStore === null ? plainUi.run(itemId, app) : windowStore.byUser(() => plainUi.run(itemId, app))),
  }
  // What the window was last given, for the test hooks.
  let drawn: { app: WhenAppState; view: ContributionsView } | null = null
  opts.onPluginUi?.({
    ...ui,
    view(input) {
      const view = ui.view(input)
      drawn = { app: input.app, view }
      return view
    },
  })
  opts.onSurfaceEdit?.((command, readClipboard) => host.surfaceEdit(command, readClipboard))
  // The print pages: the store is made only for a window that asked for it.
  const printFacade =
    opts.onPluginPrint === undefined
      ? null
      : createPrintHostFacade({
          contributions,
          callCommand: (plugin, command, params) => host.callCommand(plugin, command, params),
          hostConsole: (plugin, text, key) => host.hostConsole(plugin, text, key),
          onUnitsChange: hostUnits().onUnitsChange,
          onLocaleChange,
          hewLocale: () => i18n.locale || 'en',
        })
  const printStore = printFacade === null ? null : createPluginPrintStore(printFacade)
  opts.onPluginPrint?.(printStore)
  if (wantsSheets) {
    sheetStore = createHostSheetStore({
      contributions,
      callCommand: (plugin, command, params) => host.callCommand(plugin, command, params),
      hostConsole: (plugin, text, key) => host.hostConsole(plugin, text, key),
      scene: () => opts.bridge.getScene(),
      hasDocument: () => opts.hasDocument?.() ?? true,
      onUnitsChange: hostUnits().onUnitsChange,
      onLocaleChange,
      hewLocale: () => i18n.locale || 'en',
    })
    opts.onPluginSheets?.(sheetStore)
  }

  const harness = opts.harness !== undefined ? opts.harness : (window as { __hew_test?: Record<string, unknown> }).__hew_test
  let testConn: number | null = null
  if (typeof harness === 'object' && harness !== null) {
    const hooks: PluginTestHooks = {
      async call(frame) {
        const scene = opts.bridge.getScene()
        if (scene === null) throw new Error('__hew_test.plugins.call: no document')
        if (testConn === null) {
          const conn = scene.api_connection_open()
          // oxlint-disable-next-line lingui/no-unlocalized-strings -- test hook protocol frame
          await host.dispatch(conn, '{"jsonrpc":"2.0","id":"test-hello","method":"hew.meta.hello","params":{"protocol":1}}')
          // oxlint-disable-next-line lingui/no-unlocalized-strings -- test hook protocol frame
          await host.dispatch(conn, '{"jsonrpc":"2.0","id":"test-attach","method":"hew.doc.attach","params":{}}')
          testConn = conn
        }
        const reply = await host.dispatch(testConn, frame)
        if (reply === undefined) throw new Error('__hew_test.plugins.call: the frame answered nothing')
        return reply
      },
      states: () => host.states(),
      reasons: () => host.reasons(),
      activate: (id) => host.noteUserActivation(id),
      listening: () => host.listening(),
      printView: () => printStore?.snapshot() ?? null,
      openWindow: (id, window, params) => host.openWindow(id, window, params),
      openWindows: (id) => host.openWindows(id),
      surfaceEdit: (command, clipboardText) => host.surfaceEdit(command, async () => clipboardText),
      contributions: () => drawn?.view ?? null,
      runItem: async (id) => (drawn === null ? 'disabled' : ui.run(id, drawn.app)),
    }
    // The Windows gate run needs plugin windows before they are on
    // (CB-RULINGS R43): a test-hook build alone can turn them on for the
    // session. An ordinary build has neither the harness nor this.
    if (import.meta.env.DEV || import.meta.env.VITE_HEW_TEST === '1') {
      hooks.allowPluginWindows = allowPluginWindowsForSession
      hooks.allowWindowsOnWindows = allowPluginWindowsForSession
    }
    harness.plugins = hooks
  }

  let stopNotice: (() => void) | null = null
  if (isTauri && platform === 'desktop') {
    void invokeShell('plugin_host_present', { present: true }).catch(() => undefined)
    const box = document.createElement('div')
    document.body.appendChild(box)
    const root = createRoot(box)
    root.render(createElement(DevRequestNotice, { installer: pluginInstaller(), placement: 'window' }))
    stopNotice = () => {
      root.unmount()
      box.remove()
      void invokeShell('plugin_host_present', { present: false }).catch(() => undefined)
    }
  }

  return () => {
    opts.onPluginUi?.(null)
    opts.onPluginPrint?.(null)
    printFacade?.dispose()
    if (wantsSheets) opts.onPluginSheets?.(null)
    sheetStore?.dispose()
    sheetStore = null
    opts.onSurfaceEdit?.(null)
    stopNotice?.()
    stopUpdates()
    opts.onPluginWindows?.(null)
    host.dispose()
    windowStore?.dispose()
    sheetLayer.dispose()
    setForwardRouter(null)
    if (typeof harness === 'object' && harness !== null) delete harness.plugins
    if (testConn !== null) opts.bridge.getScene()?.api_connection_close(testConn)
    mount.remove()
    resetHostState()
  }
}
