/**
 * The window roots of code-loading Preview features (`loader.roots` in
 * `preview-features.json`), as lazy components, or `null` in a production
 * build.
 *
 * This is the second file that reads the build literal itself, and the
 * reason is the bundler: a dynamic `import()` behind a constant imported
 * from another module (`previewBuild`) still gets its chunk emitted, so the
 * code would ship in a production build even though nothing could reach it.
 * Behind the literal in the same module, the import is removed before
 * chunks are made, and `scripts/check-production-artifacts.mjs` fails the
 * gate if it ever is not. Every dynamic import of preview-only code goes
 * here, each on its own `__HEW_PREVIEW__ ?` line.
 *
 * Whether a root may RENDER is still the wall's answer (`rootAllowed`),
 * asked in `main.tsx`.
 */

import { lazy, type ComponentType, type LazyExoticComponent } from 'react'
import { i18n } from '@lingui/core'
import { msg } from '@lingui/core/macro'
import type { LiveBridgeDeps } from '../api/liveBridge'
import type { ExtraPagesStore } from '../print/extraRows'
import { StoredUpdateDot, useStoredUpdateCount } from '../settings/pluginUpdateMark'
import type { NativeMenuPush, NativeMenuPushStart, PluginSheetStore, PluginsSideProps, PluginToastLook, PluginUi, PluginWindowLayerProps, ToastShown, PluginWindows, ShopPluginManagerProps, SurfaceEdit, WhenAppState } from './pluginUiTypes'

export type { ExtraPagesStore }
export type {
  ActionOutcome,
  ContributionsView,
  ItemView,
  MenuNodeView,
  MenuRootName,
  PluginMenuView,
  PluginToastLook,
  PluginToastOptions,
  PluginsSideProps,
  ToastShown,
  PluginSheetStore,
  OpenSheet,
  PluginUi,
  SurfaceEdit,
  PluginWindowLayerProps,
  PluginWindows,
  PluginWindowView,
  ShopPluginManagerProps,
  ToolbarView,
  WhenAppState,
} from './pluginUiTypes'

type Root = LazyExoticComponent<ComponentType> | null

export const ProbeRoot: Root = __HEW_PREVIEW__
  ? lazy(() => import('../plugins/probe/ProbeRoot.tsx').then((m) => ({ default: m.ProbeRoot })))
  : null

/** Settings > Plugins. `onManage` is given where Settings is drawn inside a
 *  document window. */
export const PluginsSettings: LazyExoticComponent<ComponentType<{ onManage?: () => void; checkSwitch?: boolean }>> | null = __HEW_PREVIEW__
  ? lazy(() => import('../plugins/PluginsSettings.tsx').then((m) => ({ default: m.PluginsSettings })))
  : null

/** The Plugins side of the Library window: the switch segment's text, the
 *  search box's text while that side shows, and everything below the switch. */
export const pluginsSide: {
  label: string
  searchPlaceholder: string
  Side: LazyExoticComponent<ComponentType<PluginsSideProps>>
} | null = __HEW_PREVIEW__
  ? {
      // Read when asked, so the words follow Hew's language at display time.
      get label() {
        return i18n._(msg`Plugins`)
      },
      get searchPlaceholder() {
        return i18n._(msg`Search plugins…`)
      },
      Side: lazy(() => import('../plugins/PluginsSide.tsx').then((m) => ({ default: m.PluginsSide }))),
    }
  : null

/** How many installed plugins have an update; 0 in a production build. */
export const useUpdateCount: () => number = __HEW_PREVIEW__ ? useStoredUpdateCount : () => 0

/** The dot that says an update waits. */
export const UpdateDot: typeof StoredUpdateDot | null = __HEW_PREVIEW__ ? StoredUpdateDot : null

/** Shop Mode's Plugins row and sheet: the row's label, the component behind
 *  it, and the update mark that the Shop menu button and the row carry. */
export const shopPluginManager: {
  label: string
  Manager: LazyExoticComponent<ComponentType<ShopPluginManagerProps>>
  useUpdateCount: () => number
  UpdateDot: typeof StoredUpdateDot
} | null = __HEW_PREVIEW__
  ? {
      get label() {
        return i18n._(msg`Plugins`)
      },
      Manager: lazy(() => import('../plugins/ShopPluginManager.tsx').then((m) => ({ default: m.ShopPluginManager }))),
      useUpdateCount: useStoredUpdateCount,
      UpdateDot: StoredUpdateDot,
    }
  : null

/** The plugin windows over the viewport. */
export const PluginWindowLayer: LazyExoticComponent<ComponentType<PluginWindowLayerProps>> | null = __HEW_PREVIEW__
  ? lazy(() => import('../plugins/PluginWindowLayer.tsx').then((m) => ({ default: m.PluginWindowLayer })))
  : null

/** What `App.tsx` gives the plugin host. */
export interface PluginHostStart {
  bridge: LiveBridgeDeps
  /** A toast for a plugin; the message already carries its name. */
  toast(message: string, look?: PluginToastLook): void | ToastShown
  /** Given the plugin windows to draw when the host starts, and null when
   *  it stops. Absent where there is no window layer (Shop Mode). */
  onPluginWindows?(windows: PluginWindows | null): void
  /** Which kind of window the host is for; absent in the editor window.
   *  Shop Mode passes `'shop'`. */
  platform?: 'shop'
  /** Where the host attaches its test hooks (`plugins`) when the window's
   *  own harness object is not `__hew_test` (Shop Mode's is
   *  `__hew_shop_test`). Read when the host starts. */
  harness?: Record<string, unknown> | null
  /** Given the window's way to plugin menus and toolbars when the host
   *  starts, and null when it stops. */
  onPluginUi?(ui: PluginUi | null): void
  /** Given the store of plugin print pages when the host starts, and null
   *  when it stops (M5 D29). */
  onPluginPrint?(store: ExtraPagesStore | null): void
  /** Given the store of plugin lists when the host starts, and null when it
   *  stops (M5 D44). Shop Mode only. */
  onPluginSheets?(store: PluginSheetStore | null): void
  /** Whether a document is open, for the lists' menu rows. */
  hasDocument?(): boolean
  /** The window's state now, for a `when` clause read after a click. */
  appState?(): WhenAppState
  /** Given what a native Edit menu command must ask first when the host
   *  starts, and null when it stops. */
  onSurfaceEdit?(edit: SurfaceEdit | null): void
  /** Told each time it changes whether a plugin window's text field has the
   *  keyboard. */
  onSurfaceFieldFocus?(focused: boolean): void
  /** The same for one of its other controls (R55). */
  onSurfaceControlFocus?(focused: boolean): void
}

/** Loads the push of plugin contributions to the native macOS menu; its
 *  export starts one for this window (inert anywhere but macOS desktop). */
export const loadNativeMenuPush: (() => Promise<(opts: NativeMenuPushStart) => NativeMenuPush>) | null = __HEW_PREVIEW__
  ? () => import('../plugins/nativeMenuPush.ts').then((m) => m.startNativeMenuPush)
  : null

/** Loads the plugin host; its export starts one for this window and returns
 *  the function that stops it. Started only while `loaderEnabled('plugins')`. */
export const loadPluginHost: (() => Promise<(opts: PluginHostStart) => () => void>) | null = __HEW_PREVIEW__
  ? () => import('../plugins/host.ts').then((m) => m.startPluginHost)
  : null
