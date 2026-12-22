/**
 * What a window and the plugin host say to each other about contributed
 * menus and toolbars, and what the layer of plugin windows is drawn from.
 * Types only, so that every-build code can name them
 * without importing anything under `plugins/`; the implementation is the
 * host's, reached through `loaderRoots.ts`.
 */

import type { PointerEvent as ReactPointerEvent } from 'react'
import type { PlaceRequest } from '../panels/FloatingWindow'
import type { NodeRef } from '../panels/nodeModel'

/** One open plugin window as it is drawn: plain data from the host. */
export interface PluginWindowView {
  /** The plugin's id. */
  plugin: string
  /** The window's id in the manifest. */
  window: string
  /** Texts a plugin wrote; they are cleaned and capped where drawn. */
  pluginName: string
  title: string
  /** A `data:` URL; anything else draws the generic icon. */
  iconUrl: string | null
  state:
    | { kind: 'starting' | 'running' }
    /** `reloading` is true while a reload is in progress. */
    | { kind: 'stopped'; reloading: boolean; notice?: string }
    /** `line` is what a plugin the list blocked says, with its reason. */
    | { kind: 'blocked'; reason: 'blocked' | 'needs_developer_mode' | 'needs_review' | 'folder_missing' | 'main_missing'; line?: string }
  /** `[width, height]` from the manifest. */
  min: [number, number] | null
  defaultSize: [number, number] | null
  /** A change raises the window and gives it focus. */
  focusNonce: number
  /** A change raises the window and leaves focus where it is. */
  raiseNonce: number
  placeRequest: PlaceRequest | null
  /** Requests made before `placeRequest` that the window has not applied,
   *  oldest first. */
  earlierPlaces?: readonly PlaceRequest[]
  /** Which opening this is: a window closed and opened again has another,
   *  and is drawn anew. */
  born?: number
  /** Whether the window takes the focus when it first appears; it does
   *  when absent. False for a window the person did not ask for. */
  focusOnOpen?: boolean
}

export interface PluginWindowLayerProps {
  windows: readonly PluginWindowView[]
  /** The person pressed the window's close button. */
  onClose(plugin: string, window: string): void
  /** The person pressed Reload on a stopped plugin's window. */
  onReload(plugin: string): void
  /** The window applied its move and resize requests, up to `nonce`. */
  onPlaced?(plugin: string, window: string, nonce: number): void
  /** The element the host puts the window's frame in: given once when the
   *  window appears, and `null` once when it goes. */
  onFrameMount(plugin: string, window: string, node: HTMLElement | null): void
}

/** How a click on a contributed item ended. `disabled`: nothing may run;
 *  `in_flight`, `busy` and `starting`: the click was dropped; `unsupported`:
 *  this version cannot do what the item asks. */
export type ActionOutcome = 'ran' | 'failed' | 'cancelled' | 'disabled' | 'in_flight' | 'busy' | 'starting' | 'unsupported'

/** What comes beside a toast's text: the plugin it is from, shown by the
 *  window as a name; how grave it is; and its one button. */
export interface PluginToastOptions {
  from?: string
  kind?: 'info' | 'warning' | 'error'
  action?: { label: string; run(): void }
  /** Said once and never repeated, so it has to be seen: see `ToastShown`. */
  announcement?: boolean
}

/** How a toast the plugin host asks for looks, beyond its words. */
export interface PluginToastLook {
  isError: boolean
  actions?: { label: string; run(): void }[]
  announcement?: boolean
  /** Shown above a modal sheet, so that its action can be pressed. */
  aboveSheets?: boolean
}

/** What a window answers for an announcement it cannot put up at once: it is
 *  handed `shown`, and calls it when the words are on screen. A window that
 *  answers nothing has already shown them. */
export type ToastShown = (shown: () => void) => void

/** The open plugin windows, for the window to draw its layer from. */
export interface PluginWindows {
  subscribe(fn: () => void): () => void
  /** The same object until something it holds changes. */
  snapshot(): PluginWindowLayerProps
}

/** The window state a `when` clause is read from. Lists run outermost
 *  first. */
export interface WhenAppState {
  platform: 'desktop' | 'web' | 'shop'
  /** The selection mirror's text, as the app gives it to the kernel. */
  selectionMirror: string
  sessionStack: readonly { kind: string; id: string }[]
  inContext: readonly { kind: string; id: string }[]
  activeTool: string
  documentSaved: boolean
}

/** One contributed item as it is drawn. Every text is cleaned and capped. */
export interface ItemView {
  kind: 'item'
  id: string
  plugin: string
  /** Null for a reference to a tool. */
  action: string | null
  pluginName: string
  label: string
  /** Empty when there is none. */
  description: string
  /** A `data:` URL for an `<img>`; null means the generic icon. */
  icon: string | null
  enabled: boolean
  title: string | null
  /** Why no item can run while a plugin command holds the document; shown
   *  in place of `title`. Absent when the document is free. */
  blockedReason?: string
}

export type MenuNodeView = ItemView | { kind: 'separator' } | { kind: 'submenu'; label: string; items: MenuNodeView[] }

export interface ToolbarView {
  /** `<plugin id>/<toolbar id>`. */
  key: string
  plugin: string
  id: string
  pluginName: string
  label: string
  shown: boolean
  items: ItemView[]
}

export interface PluginMenuView {
  plugin: string
  name: string
  items: MenuNodeView[]
}

export type MenuRootName =
  | 'file'
  | 'edit'
  | 'object'
  | 'view'
  | 'draw'
  | 'tools'
  | 'camera'
  | 'window'
  | 'help'
  | 'shop.document'
  | 'shop.settings'

export interface ContributionsView {
  roots: Record<MenuRootName, MenuNodeView[]>
  pluginMenus: PluginMenuView[]
  dockVerbs: ItemView[]
  toolbars: ToolbarView[]
  palette: ItemView[]
  /** Words the shared components need, given to them as props. */
  words: { toolbars: string; paletteGroup: string }
}

/** The one object a window reaches plugin menus through. */
export interface PluginUi {
  /** Calls `fn` after each change to what `view` would answer, other than
   *  a change in what it is given. */
  subscribe(fn: () => void): () => void
  /** A number that changes with each such change. */
  revision(): number
  /** `locale` is Hew's language: it keys the caller's cache and no text
   *  is picked by it (each plugin has its own language, D35). */
  view(input: { app: WhenAppState; locale?: string; theme: 'light' | 'dark'; busyReason?: string }): ContributionsView
  /** Runs the item the person clicked. Call it only for a real click. */
  run(itemId: string, app: WhenAppState): Promise<ActionOutcome>
  /** `key` is a `ToolbarView.key`. */
  setToolbarShown(key: string, shown: boolean): void
  /** The badge of a history entry made by a plugin, else null. */
  originBadge(connection: string, locale?: string): { text: string; title: string } | null
}

/** Asked first by a native Edit menu command (`command` is its id):
 *  whether a plugin window that has the focus took it, in which case the
 *  command does not run on the model. `readClipboard` reads the system
 *  clipboard's text, for a paste. */
export type SurfaceEdit = (command: string, readClipboard: () => Promise<string | null>) => boolean

/** What the push of contributions to the native macOS menu needs from the
 *  window. */
export interface NativeMenuPushStart {
  platform: { isTauri: boolean; isMac: boolean }
  ui: PluginUi
  /** The window state the view is made from, read at each push. */
  input(): { app: WhenAppState; locale?: string; theme: 'light' | 'dark'; busyReason?: string }
  /** Calls `fn` each time this window gains focus; returns how to stop. */
  onFocus(fn: () => void): () => void
  /** The shell's `invoke`. What `spec` holds is the push's own affair. */
  invoke(command: 'plugin_set_menus', args: { spec: object }): Promise<unknown>
}

export interface NativeMenuPush {
  /** Pushes again: the window state `when` reads changed. */
  refresh(): void
  /** Clears this window's plugin items and pushes nothing more. */
  stop(): void
}

/** One row of a plugin's list in Shop Mode, as it is drawn. `node` is the
 *  part the row's `entity` names, or null for a plain row. Texts are cleaned
 *  and capped by the store. */
export interface SheetRowView {
  id: string
  label: string
  /** Empty when there is none. */
  detail: string
  /** A quantity above 1 shows as "×n"; null when the plugin gave none. */
  qty: number | null
  node: NodeRef | null
}

export interface SheetSection {
  id: string
  title: string
  rows: SheetRowView[]
}

/** A plugin's list that is open in Shop Mode (M5 D42, D44). `message` is the
 *  one line shown in place of rows, or null when there are rows. */
export interface OpenSheet {
  /** `sheet:<plugin id>:<sheet id>`. */
  id: string
  title: string
  pluginName: string
  peek: string
  state: 'pending' | 'ready' | 'unavailable' | 'stopped'
  message: string | null
  sections: SheetSection[]
}

/** What Shop Mode draws plugin lists from (M5 D44). */
export interface PluginSheetStore {
  subscribe(fn: () => void): () => void
  /** One row per sheet of each enabled plugin, for the document menu. */
  menuRows(): { id: string; text: string; disabled: boolean; title: string | null }[]
  open(id: string): void
  close(): void
  current(): OpenSheet | null
  /** A tap on a plain row (an entity row is the window's own). */
  rowTapped(row: string): void
}

/** What Shop Mode gives its Plugins sheet. */
export interface ShopPluginManagerProps {
  orientation: import('../shop/orientation').ShopOrientation
  /** The viewport container the sheet floats over (`shop/Sheet.tsx`). */
  containerRef: import('react').RefObject<HTMLDivElement | null>
  onClose: () => void
}

/** What `LibraryDialog` gives the Plugins side of the Library window (the
 *  `pluginsSide` loader root). The dialog keeps the frame, the Library |
 *  Plugins switch, the one search input and the stored column widths; the
 *  root draws everything else on that side, both column dividers included. */
export interface PluginsSideProps {
  variant: 'window' | 'modal'
  colWidths: { sidebar: number; detail: number }
  /** Pointerdown on the divider after the sidebar. */
  onResizeSidebar(e: ReactPointerEvent): void
  /** Pointerdown on the divider before the detail pane. */
  onResizeDetail(e: ReactPointerEvent): void
  /** The plugins search text. */
  query: string
  /** Report `true` while a sheet or confirmation is open or a plugin action
   *  is in flight: the switch is inert until it is `false` again. */
  onLockChange(locked: boolean): void
  /** Where the sidebar rows go: an element inside the dialog's sidebar,
   *  below the switch and the search box. Null until it is in the page. */
  sidebarSlot: HTMLElement | null
  /** The dialog's footer line, empty on this side; fill it by portal. */
  footerSlot: HTMLElement | null
}
