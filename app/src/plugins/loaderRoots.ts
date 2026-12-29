/**
 * The lazy roots of the plugin code: what every-build code (the app window,
 * Settings, the Library, Shop Mode) mounts or starts, each behind a dynamic
 * `import()` so it stays in its own chunk. Their types are in
 * `./pluginUiTypes.ts`.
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

/** Settings > Plugins. `onManage` is given where Settings is drawn inside a
 *  document window. */
export const PluginsSettings: LazyExoticComponent<ComponentType<{ onManage?: () => void; checkSwitch?: boolean }>> | null = lazy(() => import('./PluginsSettings.tsx').then((m) => ({ default: m.PluginsSettings })))

/** The Plugins side of the Library window: the switch segment's text, the
 *  search box's text while that side shows, and everything below the switch. */
export const pluginsSide: {
  label: string
  searchPlaceholder: string
  Side: LazyExoticComponent<ComponentType<PluginsSideProps>>
} | null = {
  // Read when asked, so the words follow Hew's language at display time.
  get label() {
    return i18n._(msg`Plugins`)
  },
  get searchPlaceholder() {
    return i18n._(msg`Search plugins…`)
  },
  Side: lazy(() => import('./PluginsSide.tsx').then((m) => ({ default: m.PluginsSide }))),
}

/** How many installed plugins have an update. */
export const useUpdateCount: () => number = useStoredUpdateCount

/** The dot that says an update waits. */
export const UpdateDot: typeof StoredUpdateDot | null = StoredUpdateDot

/** Shop Mode's Plugins row and sheet: the row's label, the component behind
 *  it, and the update mark that the Shop menu button and the row carry. */
export const shopPluginManager: {
  label: string
  Manager: LazyExoticComponent<ComponentType<ShopPluginManagerProps>>
  useUpdateCount: () => number
  UpdateDot: typeof StoredUpdateDot
} | null = {
  get label() {
    return i18n._(msg`Plugins`)
  },
  Manager: lazy(() => import('./ShopPluginManager.tsx').then((m) => ({ default: m.ShopPluginManager }))),
  useUpdateCount: useStoredUpdateCount,
  UpdateDot: StoredUpdateDot,
}

/** The plugin windows over the viewport. */
export const PluginWindowLayer: LazyExoticComponent<ComponentType<PluginWindowLayerProps>> | null = lazy(() => import('./PluginWindowLayer.tsx').then((m) => ({ default: m.PluginWindowLayer })))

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
export const loadNativeMenuPush: (() => Promise<(opts: NativeMenuPushStart) => NativeMenuPush>) | null = () => import('./nativeMenuPush.ts').then((m) => m.startNativeMenuPush)

/** Loads the plugin host; its export starts one for this window and returns
 *  the function that stops it. */
export const loadPluginHost: (() => Promise<(opts: PluginHostStart) => () => void>) | null = () => import('./host.ts').then((m) => m.startPluginHost)
