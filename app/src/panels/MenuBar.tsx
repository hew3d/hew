/**
 * MenuBar — the in-app menu bar (File / Edit / Object / View / Camera /
 * Draw / Tools / Window / Help), used everywhere the OS menu bar isn't:
 * the web build and the Windows/Linux desktop shells. Menu structure
 * mirrors the native macOS menu built in shells/tauri/src-tauri/src/main.rs
 * — change them together.
 *
 * Shows the document name + "Edited/Saved <relative time>" save-state
 * indicator centered in the bar, when not hidden.
 * Keyboard shortcuts for File operations are handled in App.tsx via global
 * keydown listeners; the menu items here are the visual/click-driven path.
 *
 * Under Tauri (nativeMenuBar=true, macOS only since) the OS owns the
 * menus AND the document title lives in the native title bar (set via
 * Tauri's window.setTitle — see App.tsx), so this component renders nothing
 * in that case. On Windows/Linux, `hideTitle` is set instead (the custom
 * `TitleBar` above shows the name + indicator there); only the web build
 * reaches this component's own centered name/indicator.
 */

import { useState, useEffect, useLayoutEffect, useRef, useCallback, createContext, useContext } from 'react'
import { createPortal } from 'react-dom'
import { i18n, type MessageDescriptor } from '@lingui/core'
import { msg } from '@lingui/core/macro'
import { Trans, useLingui } from '@lingui/react/macro'
import { useBusyReason } from './busyReason'
import { busyBlocks } from '../busy/commandClass'
import { toolLabel, toolSpec, type ToolName } from '../tools/toolRegistry'
import { DRAW_MENU, TOOLS_MENU, type MenuEntry } from './toolsMenuModel'
import { isPreviewAction, isPreviewTool, previewBuild } from '../preview'
import { PreviewMark } from '../preview/PreviewMark'
import { PREVIEW_TAG } from '../preview/copy'
import { BAKE_SMOOTH_ACTION, SMOOTH_LEVEL_ACTIONS, SOFTEN_EDGES_ACTION, actionOffered } from '../curveActions'
import { shortcutLabel } from '../keymap/keymap'
import { useKeymap } from '../keymap/useKeymap'
import type { StandardView } from '../viewport/Viewport'
import { MENU } from '../health/healthCopy'
import { isComposingKey } from '../input/keyboard'
import { appVersionString, isBetaBuild } from '../buildInfo'
import { BEHIND_SETTINGS } from '../settingsEscape'
import type { ExtraMenuNode } from './extraItems'

export interface MenuBarProps {
  /** Bare document name (no dirty mark, no " — Hew" suffix — `documentSession.ts`'s
   * `documentName()`). Only rendered in the web (non-native) bar. */
  name: string
  /** "Edited <relative time>" / "Saved <relative time>" / "" — `documentSession.ts`'s
   * `saveStateLabel()`. Only rendered alongside `name` in the web bar. */
  saveState: string
  /**
   * When true the OS provides a native menu bar (Tauri desktop) AND the
   * native title bar shows the document title — so this component renders
   * nothing at all in that case.
   */
  nativeMenuBar?: boolean
  /** Hide the centered document title (a custom TitleBar above shows it). */
  hideTitle?: boolean
  onNew: () => void
  onOpen: () => void
  onSave: () => void
  onSaveAs: () => void
  /** File ▸ Revert to Saved — after one confirmation, re-reads the saved
   *  file and throws away every change since the last save. Omitted by a
   *  host with no saved file to return to. */
  onRevertToSaved?: () => void
  /** Disables Revert to Saved: no saved file, or no changes since it. */
  revertToSavedDisabled?: boolean
  /** Import a model file (COLLADA / SketchUp / glTF — chosen in the file dialog). */
  onImport: () => void
  /** Place a picture (PNG/JPEG) in the current document — Place Image.
   *  Optional so hosts without it (Shop Mode) leave the item out. */
  onImportImage?: () => void
  /** Open the unified Export dialog (format — glTF/GLB or STL — chosen there). */
  onExport: () => void
  /** File ▸ Print… — the Print dialog (paper or PDF, standard or to scale;
   *  docs/design/printing.md). ⌘P / Ctrl+P. */
  onPrint: () => void
  /** File ▸ Save to Library… — prompts for a name, then saves the whole
   *  document as a library item. Omitted/no-op-guarded the same way the
   *  other optional handlers are; `saveToLibraryDisabled` greys the item out
   *  on a platform with no library backend (the web build). */
  onSaveToLibrary?: () => void
  /** True on a platform with no library backend (web) — disables File ▸ Save
   *  to Library… rather than hiding it, matching Import…'s session-gating
   *  posture. */
  saveToLibraryDisabled?: boolean
  /** File ▸ Purge Unused… — deletes every unused palette material and
   *  component definition, previewed and confirmed in a modal (v1.1 assets
   *  lane). Always enabled: an idle purge is a documented no-op toast, not
   *  a disabled state to compute. */
  onPurgeUnused?: () => void
  /** File ▸ Open on Phone… (docs/design/shop-mode.md §4) — starts the LAN
   *  QR-handoff dialog. `undefined` — and the item hidden — outside Tauri
   *  (only the desktop shell can run the LAN server); same optional-prop-
   *  gates-visibility convention as `onCheckForUpdates`. */
  onOpenOnPhone?: () => void
  /** Greys out File ▸ Open on Phone… when the document has nothing worth
   *  sharing (an empty scene) — mirrors `saveToLibraryDisabled`'s
   *  disabled-not-hidden posture, since the item's mere presence (not its
   *  enabled state) is what `onOpenOnPhone`'s own undefined-gates-
   *  visibility already controls. */
  openOnPhoneDisabled?: boolean
  /** Close the current window (desktop shells only — omitted on web, where
   *  the browser owns the window). */
  onClose?: () => void
  /** Quit the application (desktop shells only). macOS routes Quit through the
   *  native app menu instead, so this is the Windows/Linux path. */
  onExit?: () => void
  /** Recent file paths (most-recent first), shown under File ▸ Open Recent. */
  recentFiles?: string[]
  /** Open a recent file by its path. */
  onOpenRecent?: (path: string) => void
  /** Clear the recent-files list. */
  onClearRecent?: () => void
  onUndo: () => void
  onRedo: () => void
  canUndo: boolean
  canRedo: boolean
  /** "Undo Push/Pull" / "Redo Move" — the top undo/redo entry's label
   * (Lane C, docs/design/v1.1-cycle.md). Defaults to the bare verb. */
  undoLabel?: string
  redoLabel?: string
  /** The currently active tool name. */
  activeTool?: string
  /** Called when the user picks a tool from the menu. */
  onSelectTool?: (name: string) => void
  /** Called when the user picks one of Deform's four modes (twist, bend,
   *  taper, bend-to-path) — all of them open the one Deform tool. */
  onSelectDeformMode?: (mode: string) => void
  /** The current Deform mode, for the check mark. */
  deformMode?: string
  /** Whether the Model info pane is visible. */
  showModelInfo?: boolean
  /** Whether the Materials pane is visible. */
  showMaterials?: boolean
  /** Whether the Components pane is visible. */
  showComponents?: boolean
  /** Whether the Tags pane is visible. */
  showTags?: boolean
  /** Whether the Scenes pane is visible (docs/design/scenes.md §5). */
  showScenes?: boolean
  /** Whether the Changes pane is visible (Lane C, docs/design/v1.1-cycle.md). */
  showChanges?: boolean
  /** Whether the Object Info pane is visible. */
  showObjectInfo?: boolean
  /** Whether the right-hand tray is shown (View ▸ Tray). */
  showTray?: boolean
  /** Show or hide the whole tray. */
  onToggleTray?: () => void
  /** Whether the tool rail is compacted to icons (View ▸ Compact Tool Rail). */
  compactRail?: boolean
  /** Compact the tool rail to icons, or bring its names back. */
  onToggleCompactRail?: () => void
  /** Whether the contextual dock is shown (View ▸ Contextual Dock). */
  showDock?: boolean
  /** Turn the contextual dock off or back on. */
  onToggleDock?: () => void
  /** Whether the Debug Log panel is visible. */
  showDebugLog?: boolean
  /** Whether the Library browser dialog is open. */
  showLibrary?: boolean
  /** Toggle the Model info pane. */
  onToggleModelInfo?: () => void
  /** Toggle the Materials pane. */
  onToggleMaterials?: () => void
  /** Toggle the Components pane. */
  onToggleComponents?: () => void
  /** Toggle the Tags pane. */
  onToggleTags?: () => void
  /** Toggle the Scenes pane. */
  onToggleScenes?: () => void
  /** Toggle the Changes pane. */
  onToggleChanges?: () => void
  /** Toggle the Object Info pane. */
  onToggleObjectInfo?: () => void
  /** Toggle the Debug Log panel. */
  onToggleDebugLog?: () => void
  /** Toggle the Library browser dialog (Window ▸ Library, ⇧⌘L). */
  onToggleLibrary?: () => void
  /** A Preview feature's item in the Window menu, under Library; absent in
   *  every build and window that offers none. */
  previewWindowItem?: { label: string; onSelect: () => void }
  /** Whether the world axes are shown (View ▸ Axes). */
  showAxes?: boolean
  /** Whether the ground grid is shown (View ▸ Grid). */
  showGrid?: boolean
  /** Whether construction guides are shown (View ▸ Guides). */
  showGuides?: boolean
  /** Whether X-ray is on (View ▸ X-ray). */
  xray?: boolean
  /** Whether Wireframe is on (View ▸ Wireframe). */
  wireframe?: boolean
  onToggleXray?: () => void
  onToggleWireframe?: () => void
  /** Whether tangent edges (fillet rails) are drawn (View ▸ Tangent Edges). */
  showTangentEdges?: boolean
  /** Toggle the world axes. */
  onToggleAxes?: () => void
  /** Whether part axes are drawn for the selected or edited component (View ▸ Part Axes). */
  showPartAxes?: boolean
  onTogglePartAxes?: () => void
  /** Whether everything outside the open context is hidden (View ▸ Hide Rest of Model). */
  hideRestOfModel?: boolean
  onToggleHideRestOfModel?: () => void
  /** Whether realistic materials are drawn (View ▸ Realistic Materials), the resolved value. */
  showRealisticMaterials?: boolean
  onToggleRealisticMaterials?: () => void
  /** Reset the movable drawing axes to world identity (View ▸ Reset Drawing Axes). */
  onResetAxes?: () => void
  /** Toggle the ground grid. */
  onToggleGrid?: () => void
  /** Toggle construction-guide visibility. */
  onToggleGuides?: () => void
  /** Toggle tangent-edge visibility. */
  onToggleTangentEdges?: () => void
  /** Delete every construction guide (Edit ▸ Delete Guide Lines). */
  onDeleteGuides?: () => void
  /** View ▸ Section Cut's check state: true only when a section is BOTH
   * placed and active — SketchUp's "Active Cut" — derived by the caller
   * from the section manager's own state (`getSectionState`), never a
   * locally-tracked shadow boolean. False (unchecked, and the item
   * disabled — see `sectionPlaneExists`) when no section is placed. */
  sectionPlaneChecked?: boolean
  /** Whether a section is placed at all, regardless of active/inactive —
   * gates the View ▸ Section Cut item's enabled state (nothing to toggle
   * with none placed). */
  sectionPlaneExists?: boolean
  /** Toggle the placed section plane's active (clipping) flag — View ▸
   * Section Plane, SketchUp's "Active Cut". Same `toggle-section-active`
   * dispatch this command has always used; only its menu location moved
   * (from Tools) in section-plane-polish. */
  onToggleSectionActive?: () => void
  /** Delete the current selection — whole Object/Group/Instance nodes only (Edit ▸ Delete). */
  onDelete?: () => void
  /** Run a menu command by action id — the Object menu's object commands
   *  (edit-group, edit-union, …; the `edit-` prefix is their historical wire
   *  id) plus Edit ▸ Select All — same dispatch ids the native macOS menu
   *  and the contextual dock use. */
  onEditAction?: (id: string) => void
  /** The "Copies are linked" preference. Off, Paste linked joins the Edit
   *  menu as the explicit linked form. Defaults to on. */
  copiesLinked?: boolean
  /** Selection-gated availability for the Object-menu commands. */
  editGates?: {
    canGroup: boolean
    canUngroup: boolean
    canMakeComponent: boolean
    canPlaceCopy: boolean
    canExplode: boolean
    canMakeUnique: boolean
    /** One placement of a linked set is selected (Unlink, Make component). */
    canUnlink?: boolean
    /** More than one placement shares the set (Unlink all, Select all copies). */
    canUnlinkAll?: boolean
    /** Two or more loose Objects are the same shape (Link identical copies). */
    canLinkSimilar?: boolean
    /** Make component can promote the selected linked copy. */
    canPromote?: boolean
    /** Something that can be mirrored is selected (Flip Along). */
    canFlip?: boolean
    /** Something unlocked is selected (Lock). */
    canLock?: boolean
    /** Something locked is selected (Unlock ▸ Selected). */
    canUnlock?: boolean
    /** Anything in the document is locked (Unlock ▸ All). */
    canUnlockAll?: boolean
    /** A selected object, group or component is not hidden yet (Hide). */
    canHide?: boolean
    /** Something the last hide action took is still hidden (Unhide Last). */
    canUnhideLast?: boolean
    /** Anything in the document carries its own hidden flag (Unhide All). */
    canUnhideAll?: boolean
    canBoolean: boolean
    /** One or more solids selected — Object ▸ Smooth ▸ … and Bake Smooth.
     *  Defaults to disabled when omitted. */
    canSmooth?: boolean
    /** A solid Object is selected directly (Soften Edges… needs Object Info's
     *  angle field, which groups and instances do not show). Defaults to
     *  disabled when omitted. */
    canSoften?: boolean
    /** The selection's shared Smooth level (0 = Off), or null when it mixes
     *  levels or nothing is selected — checks the matching Smooth entry. */
    smoothLevel?: number | null
    /** One object, group, or instance selected, with a library backend —
     *  Object ▸ Save Selection to Library… (also the dock's verb). Defaults
     *  to disabled when omitted. */
    canSaveSelectionToLibrary?: boolean
    /** False while an explode session is open (`ExplodeSessionScope`) —
     *  importing restructures the document, which a session can't fold
     *  back cleanly. Defaults to enabled (`true`) when omitted so callers
     *  that don't yet track session state see the pre-existing behavior. */
    canImport?: boolean
    /** False while an explode session is open, for the same reason as
     *  `canImport` — 3D Text placement is an instance placement. Defaults
     *  to enabled when omitted. */
    canDrawText?: boolean
    /** Cut/Copy (Lane D): at least one structural (object/group/instance)
     *  node is selected. */
    hasStructuralSelection?: boolean
    /** Paste/Paste In Place (Lane D): this window's clipboard has content. */
    clipboardHasContent?: boolean
    /** Paste linked: the copied originals can be linked right now. */
    canPasteLinked?: boolean
  }
  /** Zoom the camera to fit all scene geometry (View → Zoom Extents). */
  onZoomExtents?: () => void
  /** View ▸ Scenes ▸ Add Scene (docs/design/scenes.md §5). */
  onScenesAdd?: () => void
  /** View ▸ Scenes ▸ Update Scene — re-captures the active Scene's checked
   *  properties. Greyed out (`sceneUpdateEnabled`) with none active. */
  onScenesUpdate?: () => void
  sceneUpdateEnabled?: boolean
  /** View ▸ Scenes ▸ Next/Previous Scene (Page Down/Up's menu mirror). */
  onScenesNext?: () => void
  onScenesPrevious?: () => void
  /** Greys Next/Previous out when the document has no Scenes at all. */
  scenesNavEnabled?: boolean
  /** View ▸ Scenes ▸ Scene Transitions checkmark — a SPEC.md deviation: the
   *  design put this toggle in Settings; it lives here instead, at a fixed
   *  0.6s (`settings/sceneTransitions.ts`'s own doc comment on why). */
  sceneTransitionsChecked?: boolean
  onToggleSceneTransitions?: () => void
  /** Open the "3D Text…" dialog (Draw → 3D Text…, docs/design/3d-text.md). */
  onDrawText?: () => void
  /** Reposition the camera to a standard view (Camera → Standard Views). */
  onStandardView?: (view: StandardView) => void
  /** The Home view: tween to the default 3/4 view framing the whole model. */
  onHomeView?: () => void
  /** Camera ▸ Parallel Projection checkbox state (docs/design/camera.md §1). */
  parallelProjectionChecked?: boolean
  /** Toggle Camera ▸ Parallel Projection. */
  onToggleParallelProjection?: () => void
  /** Camera ▸ Fly check state — the LATCHED fly mode (docs/design/
   *  fly-navigation.md §10), for trackpads; a right-button hold flies
   *  under any tool without it. */
  flyChecked?: boolean
  /** Toggle Camera ▸ Fly. */
  onToggleFly?: () => void
  /** Open document windows (Tauri multi-window only), rendered as a tail of
   *  focus-this-window entries at the end of the Window menu — the current
   *  window's entry is checked. `undefined` on plain web (single window, no
   *  shell to list from) and on macOS Tauri (the native menu renders its own
   *  tail shell-side; this only feeds the in-app bar used on Windows/Linux). */
  windowList?: { label: string; title: string; focused: boolean }[]
  /** Focus (raise) an open document window by its shell-assigned label. */
  onFocusWindow?: (label: string) => void
  /** Open the platform's Settings surface (the gear on the bar's trailing
   *  edge): the Fluent in-app page on Windows, the
   *  separate settings window on Linux, the modal on web. macOS reaches
   *  Settings through its native app menu instead (this bar renders nothing
   *  there). */
  onOpenSettings?: () => void
  /** Assemble and write a "Report Bug" bundle (Help → Report Bug…). */
  onReportBug?: () => void
  /** Open Help → Sent Reports… (docs/design/follow-a-report.md §2.2). */
  onSentReports?: () => void
  /** Unread replies across followed reports, for the "(n new)" suffix. */
  sentReportsNew?: number
  /** Trigger a manual update check (Help → Check for Updates…). Omitted — and
   *  the item hidden — on the web build and in package-manager desktop builds
   *  that compile the updater out. */
  onCheckForUpdates?: () => void
  /** Switch to Shop Mode (View → Shop Mode): the fullscreen touch-first
   *  viewer/inspector shell (`shop/ShopApp.tsx`) — the mirror of ShopApp's
   *  own "Use full editor" entry. Omitted — and the item hidden — under
   *  Tauri (Shop Mode is web-only) and on any device that doesn't report a
   *  coarse pointer (`platform.isCoarsePointer()`): a touch-capable laptop
   *  with a mouse-shaped desktop session has no workbench use case for it.
   *  Same optional-prop-gates-visibility convention as `onCheckForUpdates`
   *  above. */
  onEnterShopMode?: () => void
  /** Open the online user guide (Help → Hew Help). */
  onOpenGuide?: () => void
  /** Open the command palette (View → Command Palette…) — the same surface
   *  `Cmd/Ctrl+/` opens; listed in the menu so it stays discoverable, matching
   *  the native macOS View menu. */
  onOpenPalette?: () => void
  /** Help → Search: hand the typed text to the command palette (the app's
   *  searchable index of every command). The native macOS Help menu gets the
   *  system search field instead (set_as_help_menu_for_nsapp, main.rs). */
  onHelpSearch?: (query: string) => void
  /** Extra items by menu, drawn after that menu's last item and a separator.
   *  The Window menu also appears for these alone. */
  extraItems?: Partial<Record<MenuName, ExtraMenuNode[]>>
  /** Extra top-level menus, drawn between Tools and Window in this order.
   *  `key` tells them apart; two may share a label. */
  extraMenus?: { key: string; label: string; items: ExtraMenuNode[] }[]
  /** A View submenu of check items under the given heading; absent while it
   *  has no items. */
  viewToolbars?: { label: string; items: { key: string; label: string; checked: boolean }[] }
  /** Runs an extra item the person chose, by its id. */
  onRunExtra?: (id: string) => void
  /** Toggles an item of `viewToolbars`, by its key. */
  onToggleViewToolbar?: (key: string) => void
}

type MenuName = 'file' | 'edit' | 'object' | 'view' | 'draw' | 'tools' | 'camera' | 'window' | 'help'

type MenuId = MenuName | `extra:${string}` | null

/* oxlint-disable lingui/no-unlocalized-strings -- tool IDs, never displayed: labels resolve through toolLabel() */
const T = {
  LookAround: 'Look Around' as ToolName,
  Orbit: 'Orbit' as ToolName,
  Pan: 'Pan' as ToolName,
  PositionCamera: 'Position Camera' as ToolName,
  Walk: 'Walk' as ToolName,
  Zoom: 'Zoom' as ToolName,
  ZoomWindow: 'Zoom Window' as ToolName,
}
/* oxlint-enable lingui/no-unlocalized-strings */

/** Object ▸ Smooth and Soften Edges… as this build offers them (the Preview
 *  wall). Fixed when the app loads. */
const smoothLevels = SMOOTH_LEVEL_ACTIONS.filter((a) => actionOffered(a.id))
const bakeOffered = actionOffered(BAKE_SMOOTH_ACTION)
const softenOffered = actionOffered(SOFTEN_EDGES_ACTION)

/** The shortcut a menu item shows: the first key of its command in the
 * keymap (keymap/), `undefined` when it has none. */
function sc(id: string): string | undefined {
  const s = shortcutLabel(id)
  return s === '' ? undefined : s
}

/** Shortcut display for a tool-registry entry, `undefined` when it has none. */
function keyFor(name: ToolName): string | undefined {
  return sc(toolSpec(name).actionId)
}

/** Filename portion of a path (handles / and \ separators). */
function baseName(path: string): string {
  return path.replace(/[/\\]+$/, '').split(/[/\\]/).pop() ?? path
}

/** Strip the constant " — Hew" app-name suffix a shell-pushed window title
 *  carries (`deriveTitle` in App.tsx/documentSession.ts) — the Window-menu
 *  list is already inside the Hew app, so repeating the app name on every
 *  entry is just noise. Purely cosmetic: if the title format ever changes
 *  this stops matching and the raw title shows instead (see the matching
 *  strip in the shell's own native Window-menu tail, main.rs). */
function windowMenuLabel(title: string): string {
  return title.replace(/ — Hew$/, '')
}

// `02_app_shell.md`'s Windows/Linux menu-bar spec: 33px height, surface/bar.
const BAR_STYLE: React.CSSProperties = {
  display: 'flex',
  alignItems: 'center',
  height: '33px',
  background: 'var(--surface-bar, #1e1e1e)',
  borderBottom: '1px solid var(--border-hairline, #3a3a3a)',
  flexShrink: 0,
  userSelect: 'none',
  gap: 0,
  position: 'relative',
}

const BETA_CHIP_STYLE: React.CSSProperties = {
  padding: '1px 6px',
  marginInlineEnd: '8px',
  fontSize: '10px',
  fontWeight: 600,
  letterSpacing: '0.08em',
  lineHeight: '14px',
  color: 'var(--text-tertiary, #ccc)',
  border: '1px solid var(--border-hairline, #3a3a3a)',
  borderRadius: '3px',
  cursor: 'default',
}

const MENU_TRIGGER_STYLE = (open: boolean, hovered: boolean): React.CSSProperties => ({
  padding: '0 12px',
  height: '100%',
  display: 'flex',
  alignItems: 'center',
  fontSize: 'var(--font-size-menu-item, 13px)',
  color: open ? 'var(--accent-text-on-tint, #fff)' : 'var(--text-tertiary, #ccc)',
  // Native menu bars highlight a trigger on plain hover, before any click.
  background: open || hovered ? 'var(--accent-tint-15, #3a5e9e)' : 'transparent',
  cursor: 'pointer',
  border: 'none',
  fontFamily: 'var(--font-family-ui)',
  whiteSpace: 'nowrap',
  borderRadius: 'var(--radius-control, 0)',
})

const DROPDOWN_STYLE: React.CSSProperties = {
  position: 'absolute',
  // Anchored to the trigger wrapper's bottom edge. The wrapper must be
  // height:100% (see the trigger divs below): the bar centers its flex items,
  // so an auto-height wrapper sits ~8px down and a pixel offset here would
  // open the menu detached from the bar (regression fixed).
  top: '100%',
  // Inline start of the trigger, so a dropdown opens toward the reading
  // direction: left-aligned under its trigger in English, right-aligned in
  // Arabic.
  insetInlineStart: 0,
  minWidth: '180px',
  background: 'var(--surface-overlay, #2a2a2a)',
  backdropFilter: 'blur(12px)',
  border: '1px solid var(--border-strong, #4a4a4a)',
  borderRadius: '0 0 var(--radius-control, 4px) var(--radius-control, 4px)',
  boxShadow: 'var(--shadow-dock, 0 4px 12px rgba(0,0,0,0.5))',
  zIndex: 1000,
  paddingTop: '4px',
  paddingBottom: '4px',
}

/** Space kept between a menu panel and the bottom edge of the window. */
const MENU_WINDOW_MARGIN = 8

/** What a measured panel needs once it does not fit: a bound on its height and, for a flyout, a shifted top. */
interface PanelFit {
  maxHeight: number
  top?: number
}

/** True while the enclosing DropdownPanel is measured as taller than its room, so its flyouts would be clipped. */
const PanelOverflowContext = createContext(false)

/**
 * A menu-bar dropdown panel: a top-level menu, an extra menu or a submenu
 * flyout. A panel that fits the window renders exactly as it always has. One
 * measured as taller than the space from its top edge to the bottom of the
 * window (less MENU_WINDOW_MARGIN) is bounded to that space and scrolls, and
 * its submenu flyouts are drawn outside it (SubMenu). Measured on every render
 * and on window resize; state changes only when the result does.
 * overscroll-behavior keeps a wheel at the end of the panel from scrolling the
 * viewport behind it.
 */
function DropdownPanel({
  style,
  flyout = false,
  children,
}: {
  style?: React.CSSProperties
  flyout?: boolean
  children: React.ReactNode
}) {
  const ref = useRef<HTMLDivElement>(null)
  const [fit, setFit] = useState<PanelFit | null>(null)
  const anchorTop = style?.top
  const measure = useCallback((): void => {
    const panel = ref.current
    if (panel === null) return
    const cs = getComputedStyle(panel)
    const px = (v: string): number => parseFloat(v) || 0
    const border = px(cs.borderTopWidth) + px(cs.borderBottomWidth)
    const chrome = border + px(cs.paddingTop) + px(cs.paddingBottom)
    // Natural outer height. An unbounded panel is as tall as its own rows, so
    // its box says so. Its scrollHeight would also count a submenu hanging below
    // it, and bounding the panel for that moves the submenu out, which unbounds
    // it again, without end. A bounded panel's submenus are drawn outside it, so
    // there scrollHeight is the rows alone.
    const natural = panel.style.maxHeight === '' ? panel.offsetHeight : panel.scrollHeight + border
    const room = window.innerHeight - MENU_WINDOW_MARGIN
    let next: PanelFit | null = null
    if (flyout && typeof anchorTop === 'number') {
      // A flyout opened from a row near the bottom shifts up (not above the
      // window's top margin) to keep the height it needs; it scrolls only when
      // it is taller than the window.
      const top = Math.max(MENU_WINDOW_MARGIN, Math.min(anchorTop, room - natural))
      if (top !== anchorTop || natural > room - top) {
        next = { maxHeight: Math.max(0, room - top - chrome), top }
      }
    } else {
      const avail = room - panel.getBoundingClientRect().top
      if (natural > avail) next = { maxHeight: Math.max(0, avail - chrome) }
    }
    setFit((prev) =>
      prev === next || (prev !== null && next !== null && prev.maxHeight === next.maxHeight && prev.top === next.top)
        ? prev
        : next,
    )
  }, [anchorTop, flyout])
  useLayoutEffect(measure)
  useEffect(() => {
    window.addEventListener('resize', measure)
    return () => window.removeEventListener('resize', measure)
  }, [measure])
  return (
    <div
      ref={ref}
      data-menu-flyout={flyout ? '' : undefined}
      // Drawn on the body, but part of the window the Settings page covers.
      {...(flyout ? { [BEHIND_SETTINGS]: '' } : {})}
      style={{
        ...DROPDOWN_STYLE,
        ...style,
        ...(fit?.top !== undefined ? { top: fit.top } : {}),
        ...(fit !== null
          ? { maxHeight: fit.maxHeight, overflowY: 'auto', overscrollBehavior: 'contain' }
          : {}),
      }}
    >
      <PanelOverflowContext.Provider value={fit !== null}>
        {children}
      </PanelOverflowContext.Provider>
    </div>
  )
}

const MENU_ITEM_STYLE = (disabled: boolean): React.CSSProperties => ({
  display: 'flex',
  justifyContent: 'space-between',
  alignItems: 'center',
  padding: '5px 16px',
  fontSize: 'var(--font-size-menu-item, 13px)',
  color: disabled ? 'var(--text-faint, #666)' : 'var(--text-secondary, #ddd)',
  cursor: disabled ? 'default' : 'pointer',
  fontFamily: 'var(--font-family-ui)',
  gap: '32px',
  // Native menus never wrap a row; the dropdown widens instead (its
  // absolutely-positioned box otherwise clamps to DROPDOWN_STYLE's minWidth
  // and long rows like "Command Palette…" fold onto two lines).
  whiteSpace: 'nowrap',
})

/** Deform's four modes as menu entries (they all open the one Deform tool). */
const DEFORM_MENU_ENTRIES: readonly { mode: string; label: MessageDescriptor }[] = [
  { mode: 'twist', label: msg`Twist` },
  { mode: 'bend', label: msg`Bend` },
  { mode: 'taper', label: msg`Taper` },
  { mode: 'bend-to-path', label: msg`Bend to Path` },
]

const SEPARATOR_STYLE: React.CSSProperties = {
  height: '1px',
  background: 'var(--border-hairline, #444)',
  margin: '4px 0',
}

const SHORTCUT_STYLE: React.CSSProperties = {
  fontFamily: 'var(--font-family-mono)',
  fontSize: 'var(--font-size-kbd, 11px)',
  color: 'var(--text-faint, #888)',
  whiteSpace: 'nowrap',
  // The keys are physical and are read in the order they are pressed, so the
  // hint stays left-to-right inside a mirrored menu — and isolated, so an
  // Arabic menu label beside it cannot drag the chord's punctuation across
  // the boundary (index.css `.hew-ltr` holds the same rules).
  direction: 'ltr',
  unicodeBidi: 'isolate',
}

/**
 * One top-level menu trigger, with native menu-bar semantics: plain hover
 * highlights the trigger; a click enters "menu mode" (drops the menu); while
 * any menu is open, hovering a different trigger switches the open menu to it
 * (no click needed); clicking the open trigger again — or anywhere outside
 * the bar (see the outside-mousedown effect), or Escape — leaves menu mode.
 */
function MenuTrigger({
  id,
  label,
  openMenu,
  onToggle,
  onActivate,
}: {
  id: MenuId
  label: string
  openMenu: MenuId
  onToggle: (id: MenuId) => void
  /** Hover-switch: make this the open menu, but only while one is open. */
  onActivate: (id: MenuId) => void
}) {
  const [hovered, setHovered] = useState(false)
  return (
    <button
      style={MENU_TRIGGER_STYLE(openMenu === id, hovered)}
      onClick={() => onToggle(id)}
      onMouseEnter={() => {
        setHovered(true)
        onActivate(id)
      }}
      onMouseLeave={() => setHovered(false)}
    >
      {label}
    </button>
  )
}

/** Gear button at the far right of the bar — opens the Settings surface
 *  (the Fluent settings page on Windows), per the modern convention of a
 *  settings gear on the menu bar's trailing edge. */
function GearButton({ onClick, shortcutHint }: { onClick: () => void; shortcutHint: string | undefined }) {
  const { t } = useLingui()
  const [hovered, setHovered] = useState(false)
  return (
    <button
      aria-label={t`Settings`}
      title={shortcutHint === undefined ? t`Settings` : t`Settings (${shortcutHint})`}
      onClick={onClick}
      onMouseEnter={() => setHovered(true)}
      onMouseLeave={() => setHovered(false)}
      style={{
        width: '36px',
        height: '100%',
        display: 'flex',
        alignItems: 'center',
        justifyContent: 'center',
        border: 'none',
        background: hovered ? 'var(--accent-tint-15, #3a5e9e)' : 'transparent',
        color: 'var(--text-tertiary, #ccc)',
        cursor: 'pointer',
        padding: 0,
        flexShrink: 0,
      }}
    >
      <svg
        width="15"
        height="15"
        viewBox="0 0 24 24"
        fill="none"
        stroke="currentColor"
        strokeWidth="1.8"
        strokeLinecap="round"
        strokeLinejoin="round"
        aria-hidden="true"
      >
        <circle cx="12" cy="12" r="3.2" />
        <path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 1 1-4 0v-.09a1.65 1.65 0 0 0-1-1.51 1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 1 1 0-4h.09a1.65 1.65 0 0 0 1.51-1 1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33h.08a1.65 1.65 0 0 0 1-1.51V3a2 2 0 1 1 4 0v.09a1.65 1.65 0 0 0 1 1.51h.08a1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82v.08a1.65 1.65 0 0 0 1.51 1H21a2 2 0 1 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z" />
      </svg>
    </button>
  )
}

/** The "Preview" tag on a Preview feature's menu item, drawn by CSS from this
 *  attribute (`index.css`) so the item's text stays its name. Preview builds only. */
function previewTagFor(preview: boolean): string | undefined {
  return previewBuild && preview ? PREVIEW_TAG : undefined
}

/** The busy reason that blocks command `command` right now, or `undefined`
 *  when it can run or names no command (lost-actions D11). Same table and
 *  reason text as `useBusyBlock`, which needs an id. */
function useRowBlock(command: string | undefined): string | undefined {
  const reason = useBusyReason()
  return command !== undefined && busyBlocks(command, reason !== undefined) ? reason : undefined
}

interface MenuItemProps {
  label: string
  shortcut?: string
  disabled?: boolean
  /** A Preview feature's item: carries the "Preview" tag (preview builds only). */
  preview?: boolean
  /** The row's tooltip. */
  title?: string
  /** The command id the row runs. Blocked while the document is held
   *  (D11): the row greys and its tooltip is the busy reason. */
  command?: string
  onClick: () => void
}

function MenuItem({ label, shortcut, disabled = false, preview = false, title, command, onClick }: MenuItemProps) {
  const [hovered, setHovered] = useState(false)
  const block = useRowBlock(command)
  const off = disabled || block !== undefined
  return (
    <div
      title={block ?? title}
      style={{
        ...MENU_ITEM_STYLE(off),
        background: hovered && !off ? 'var(--accent-tint-15, #3a5e9e)' : 'transparent',
      }}
      onMouseEnter={() => setHovered(true)}
      onMouseLeave={() => setHovered(false)}
      onMouseDown={(e) => {
        e.preventDefault() // don't steal focus
        if (!off) onClick()
      }}
    >
      {/* Empty check gutter, same width as CheckMenuItem's — every row is
          inset so labels align down the menu's left edge, whether or not
          the row can carry a checkmark. */}
      <span style={{ display: 'flex', alignItems: 'center', gap: '6px' }} data-preview-tag={previewTagFor(preview)}>
        <span style={{ width: '12px' }} aria-hidden="true" />
        {label}
      </span>
      {shortcut !== undefined && <span style={SHORTCUT_STYLE}>{shortcut}</span>}
    </div>
  )
}

/** Help ▸ Search input — macOS-style: the first COMMITTED keystroke hands
 * the text to the command palette (the app's searchable command index), so
 * this stays one search, not two. Local state + composition guard: during
 * IME composition nothing fires; the composed text hands off on
 * compositionend. */
function HelpSearchField({ onSearch }: { onSearch: (query: string) => void }) {
  const { t } = useLingui()
  const [text, setText] = useState('')
  const composing = useRef(false)
  const handOff = (q: string) => {
    if (q !== '') onSearch(q)
  }
  return (
    <div style={{ padding: '2px 12px 6px' }}>
      <input
        aria-label={t`Search commands and help`}
        placeholder={t`Search`}
        autoFocus
        value={text}
        onCompositionStart={() => {
          composing.current = true
        }}
        onCompositionEnd={(e) => {
          composing.current = false
          handOff((e.target as HTMLInputElement).value)
        }}
        onChange={(e) => {
          setText(e.target.value)
          if (!composing.current) handOff(e.target.value)
        }}
        style={{
          width: '100%',
          boxSizing: 'border-box',
          padding: '3px 8px',
          fontSize: 'var(--font-size-menu-item, 13px)',
          fontFamily: 'var(--font-family-ui)',
          color: 'var(--text-secondary, #ddd)',
          background: 'var(--surface-bar, #1e1e1e)',
          border: '1px solid var(--border-strong, #4a4a4a)',
          borderRadius: 'var(--radius-control, 4px)',
          outline: 'none',
        }}
      />
    </div>
  )
}

/** Where a submenu flyout sits: the top of its row and the edge it opens from. */
interface FlyoutPlace {
  top: number
  left?: number
  right?: number
}

/**
 * A menu row that opens a nested flyout to its right on hover. The flyout is
 * drawn in place unless the panel it belongs to scrolls (see DropdownPanel):
 * a flyout inside a scrolling panel would be clipped, so it is then drawn into
 * the document body, placed against its row and kept there on scroll and resize.
 */
function SubMenu({ label, children }: { label: string; children: React.ReactNode }) {
  const [hovered, setHovered] = useState(false)
  const rowRef = useRef<HTMLDivElement>(null)
  const [place, setPlace] = useState<FlyoutPlace | null>(null)
  // Only a panel that scrolls clips what is drawn inside it; a panel that fits
  // keeps its flyout in place, as it always has.
  const parentScrolls = useContext(PanelOverflowContext)
  const detached = hovered && parentScrolls
  useLayoutEffect(() => {
    if (!detached) return
    const measure = (): void => {
      const row = rowRef.current
      if (row === null) return
      const rect = row.getBoundingClientRect()
      const rtl = getComputedStyle(row).direction === 'rtl'
      setPlace(
        rtl
          ? { top: rect.top - 4, right: window.innerWidth - rect.left }
          : { top: rect.top - 4, left: rect.right },
      )
    }
    measure()
    window.addEventListener('resize', measure)
    window.addEventListener('scroll', measure, true)
    return () => {
      window.removeEventListener('resize', measure)
      window.removeEventListener('scroll', measure, true)
    }
  }, [detached])
  return (
    <div
      ref={rowRef}
      style={{ position: 'relative' }}
      onMouseEnter={() => setHovered(true)}
      onMouseLeave={() => setHovered(false)}
    >
      <div
        style={{
          ...MENU_ITEM_STYLE(false),
          background: hovered ? 'var(--accent-tint-15, #3a5e9e)' : 'transparent',
        }}
      >
        {/* Same empty check gutter as MenuItem — see its comment. */}
        <span style={{ display: 'flex', alignItems: 'center', gap: '6px' }}>
          <span style={{ width: '12px' }} aria-hidden="true" />
          {label}
        </span>
        {/* The flyout arrow points at the edge its submenu opens toward, so
            it mirrors with the menu (index.css `.hew-flip-icon`). */}
        <span className="hew-flip-icon" style={SHORTCUT_STYLE}>▸</span>
      </div>
      {hovered && !parentScrolls && (
        <DropdownPanel style={{ top: -4, insetInlineStart: '100%', borderRadius: '4px' }}>
          {children}
        </DropdownPanel>
      )}
      {detached && place !== null &&
        createPortal(
          <DropdownPanel
            flyout
            style={{
              position: 'fixed',
              top: place.top,
              left: place.left,
              right: place.right,
              insetInlineStart: undefined,
              borderRadius: '4px',
            }}
          >
            {children}
          </DropdownPanel>,
          document.body,
        )}
    </div>
  )
}

interface CheckMenuItemProps {
  label: string
  shortcut?: string
  checked: boolean
  /** Mirrors `MenuItem`'s `disabled` — greys the row out and swallows
   * clicks. Used by View ▸ Section Cut while no section is placed
   * (D3, section-plane-polish): toggling is a documented no-op then, so
   * disabling reads better than an always-clickable unchecked box. */
  disabled?: boolean
  /** A Preview feature's item: carries the "Preview" tag (preview builds only). */
  preview?: boolean
  /** The row's tooltip (`MenuItem`'s `title`). */
  title?: string
  /** The command id the row runs; blocked while the document is held (D11). */
  command?: string
  onClick: () => void
}

function CheckMenuItem({ label, shortcut, checked, disabled = false, preview = false, title, command, onClick }: CheckMenuItemProps) {
  const [hovered, setHovered] = useState(false)
  const block = useRowBlock(command)
  const off = disabled || block !== undefined
  return (
    <div
      title={block ?? title}
      style={{
        ...MENU_ITEM_STYLE(off),
        background: hovered && !off ? 'var(--accent-tint-15, #3a5e9e)' : 'transparent',
      }}
      onMouseEnter={() => setHovered(true)}
      onMouseLeave={() => setHovered(false)}
      onMouseDown={(e) => {
        e.preventDefault()
        if (!off) onClick()
      }}
    >
      <span style={{ display: 'flex', alignItems: 'center', gap: '6px' }} data-preview-tag={previewTagFor(preview)}>
        <span style={{ width: '12px', fontSize: '10px', color: 'var(--accent-base, #7aaaee)' }}>{checked ? '✓' : ''}</span>
        {label}
      </span>
      {shortcut !== undefined && <span style={SHORTCUT_STYLE}>{shortcut}</span>}
    </div>
  )
}

export function MenuBar({
  name,
  saveState,
  nativeMenuBar = false,
  hideTitle = false,
  onNew,
  onOpen,
  onSave,
  onSaveAs,
  onRevertToSaved,
  revertToSavedDisabled = false,
  onImport,
  onImportImage,
  onExport,
  onPrint,
  onSaveToLibrary,
  saveToLibraryDisabled = false,
  onPurgeUnused,
  onClose,
  onExit,
  recentFiles,
  onOpenRecent,
  onClearRecent,
  onUndo,
  onRedo,
  canUndo,
  canRedo,
  undoLabel,
  redoLabel,
  activeTool,
  onSelectTool,
  onSelectDeformMode,
  deformMode,
  showModelInfo = true,
  showMaterials = true,
  showComponents = false,
  showTags = false,
  showScenes = false,
  showChanges = false,
  showObjectInfo = false,
  showTray = true,
  onToggleTray,
  compactRail = false,
  onToggleCompactRail,
  showDock = true,
  onToggleDock,
  showDebugLog = false,
  showLibrary = false,
  onToggleModelInfo,
  onToggleMaterials,
  onToggleComponents,
  onToggleTags,
  onToggleScenes,
  onToggleChanges,
  onToggleObjectInfo,
  onToggleDebugLog,
  onToggleLibrary,
  previewWindowItem,
  showAxes = true,
  showGrid = true,
  showGuides = true,
  showTangentEdges = false,
  onToggleAxes,
  showPartAxes = false,
  onTogglePartAxes,
  hideRestOfModel = false,
  onToggleHideRestOfModel,
  showRealisticMaterials = false,
  onToggleRealisticMaterials,
  onResetAxes,
  onToggleGrid,
  xray = false,
  wireframe = false,
  onToggleXray,
  onToggleWireframe,
  onToggleGuides,
  onToggleTangentEdges,
  onDeleteGuides,
  sectionPlaneChecked = false,
  sectionPlaneExists = false,
  onToggleSectionActive,
  onDelete,
  onEditAction,
  editGates,
  copiesLinked = true,
  onZoomExtents,
  onDrawText,
  onScenesAdd,
  onScenesUpdate,
  sceneUpdateEnabled = false,
  onScenesNext,
  onScenesPrevious,
  scenesNavEnabled = false,
  sceneTransitionsChecked = true,
  onToggleSceneTransitions,
  onStandardView,
  onHomeView,
  parallelProjectionChecked = false,
  onToggleParallelProjection,
  flyChecked,
  onToggleFly,
  onOpenSettings,
  onReportBug,
  onSentReports,
  sentReportsNew = 0,
  onCheckForUpdates,
  onOpenOnPhone,
  openOnPhoneDisabled = false,
  onEnterShopMode,
  onOpenGuide,
  onOpenPalette,
  onHelpSearch,
  windowList,
  onFocusWindow,
  extraItems,
  extraMenus,
  viewToolbars,
  onRunExtra,
  onToggleViewToolbar,
}: MenuBarProps) {
  const { t } = useLingui()
  const busyReason = useBusyReason()
  const betaVersion = appVersionString()
  const [openMenu, setOpenMenu] = useState<MenuId>(null)
  const barRef = useRef<HTMLDivElement>(null)
  // Re-render on a keymap change so every shortcut shown stays true.
  useKeymap()

  const close = useCallback(() => setOpenMenu(null), [])

  const toggle = useCallback((id: MenuId) => {
    setOpenMenu((cur) => (cur === id ? null : id))
  }, [])

  // Native "menu mode" hover-switch: while some menu is open, pointing at a
  // different trigger opens that one — no click needed. With no menu open,
  // hover only highlights (MenuTrigger's local hover state).
  const activate = useCallback((id: MenuId) => {
    setOpenMenu((cur) => (cur === null ? null : id))
  }, [])

  // Leave menu mode on any click outside the menu bar, or on Escape.
  useEffect(() => {
    if (openMenu === null) return
    const onMouseDown = (e: MouseEvent) => {
      const inFlyout = e.target instanceof Element && e.target.closest('[data-menu-flyout]') !== null
      if (barRef.current && !barRef.current.contains(e.target as Node) && !inFlyout) {
        close()
      }
    }
    const onKeyDown = (e: KeyboardEvent) => {
      if (isComposingKey(e)) return
      if (e.key === 'Escape') {
        e.stopPropagation()
        close()
      }
    }
    document.addEventListener('mousedown', onMouseDown)
    document.addEventListener('keydown', onKeyDown)
    return () => {
      document.removeEventListener('mousedown', onMouseDown)
      document.removeEventListener('keydown', onKeyDown)
    }
  }, [openMenu, close])

  const withClose = (fn: () => void) => () => { close(); fn() }

  /** Render a declarative menu (`toolsMenuModel.ts`): check items for tools,
   *  submenus, separators. */
  const renderMenuEntries = (entries: readonly MenuEntry[]): React.ReactNode =>
    entries.map((entry, i) => {
      switch (entry.kind) {
        case 'separator':
          return <div key={i} style={SEPARATOR_STYLE} />
        case 'tool':
          return (
            <CheckMenuItem
              key={entry.tool}
              label={toolLabel(entry.tool)}
              shortcut={entry.showKey === false ? undefined : keyFor(entry.tool)}
              checked={activeTool === entry.tool}
              preview={isPreviewTool(entry.tool)}
              command={toolSpec(entry.tool).actionId}
              onClick={withClose(() => onSelectTool?.(entry.tool))}
            />
          )
        case 'alias':
          return (
            <MenuItem
              key={entry.actionId}
              label={i18n._(entry.label)}
              preview={isPreviewAction(entry.actionId)}
              command={entry.actionId}
              onClick={withClose(() => onSelectTool?.(entry.selectName))}
            />
          )
        case 'deformMode':
          return (
            <CheckMenuItem
              key={entry.actionId}
              label={i18n._(entry.label)}
              checked={activeTool === 'Deform' && deformMode === entry.mode}
              preview={isPreviewAction(entry.actionId)}
              command={entry.actionId}
              onClick={withClose(() => onSelectDeformMode?.(entry.mode))}
            />
          )
        case 'submenu':
          return (
            <SubMenu key={entry.id} label={i18n._(entry.label)}>
              {renderMenuEntries(entry.items)}
            </SubMenu>
          )
      }
    })

  /** Extra menu nodes: items run by id, with their note in the shortcut's
   *  slot; submenus and separators as given. */
  const renderExtraNodes = (nodes: readonly ExtraMenuNode[]): React.ReactNode =>
    nodes.map((node, i) => {
      switch (node.kind) {
        case 'separator':
          return <div key={i} style={SEPARATOR_STYLE} />
        case 'submenu':
          return (
            <SubMenu key={i} label={node.label}>
              {renderExtraNodes(node.items)}
            </SubMenu>
          )
        case 'item':
          return (
            <MenuItem
              key={`${i}:${node.id}`}
              label={node.label}
              shortcut={node.note === '' ? undefined : node.note}
              disabled={!node.enabled}
              title={node.title ?? undefined}
              onClick={withClose(() => onRunExtra?.(node.id))}
            />
          )
      }
    })

  /** A menu's extra items, set off by a separator when the menu has items of
   *  its own before them. */
  const renderExtraTail = (menu: MenuName, separated = true): React.ReactNode => {
    const nodes = extraItems?.[menu]
    if (nodes === undefined || nodes.length === 0) return null
    return (
      <>
        {separated && <div style={SEPARATOR_STYLE} />}
        {renderExtraNodes(nodes)}
      </>
    )
  }

  const hasWindowList = windowList !== undefined && windowList.length > 0
  const hasOwnWindowItems = onToggleLibrary !== undefined || previewWindowItem !== undefined || hasWindowList

  // Under Tauri the OS owns the menus AND the title bar shows the document
  // title (App.tsx calls the Tauri window setTitle) — so there is nothing
  // left for the in-app bar to render.
  if (nativeMenuBar) return null

  return (
    <div
      ref={barRef}
      style={BAR_STYLE}
      data-testid="menu-bar"
      // Clicking the EMPTY part of the bar leaves menu mode, like clicking
      // outside it (native menu bars treat their own dead space as outside).
      // Triggers/dropdowns/gear are children, so their clicks never have the
      // bar itself as target; only dead-space clicks do.
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) close()
      }}
    >
      {/* File menu */}
      <div style={{ position: 'relative', height: '100%' }}>
        <MenuTrigger id="file" label={t`File`} openMenu={openMenu} onToggle={toggle} onActivate={activate} />
        {openMenu === 'file' && (
          <DropdownPanel>
            <MenuItem label={t`New`} command="new" shortcut={sc('new')} onClick={withClose(onNew)} />
            <MenuItem label={t`Open…`} command="open" shortcut={sc('open')} onClick={withClose(onOpen)} />
            {recentFiles !== undefined && (
              <SubMenu label={t`Open Recent`}>
                {recentFiles.length === 0 ? (
                  <MenuItem label={t`No Recent Files`} disabled onClick={() => {}} />
                ) : (
                  <>
                    {recentFiles.map((p) => (
                      <MenuItem
                        key={p}
                        label={baseName(p)}
                        command="open"
                        onClick={withClose(() => onOpenRecent?.(p))}
                      />
                    ))}
                    <div style={SEPARATOR_STYLE} />
                    <MenuItem label={t`Clear Recent`} onClick={withClose(() => onClearRecent?.())} />
                  </>
                )}
              </SubMenu>
            )}
            <div style={SEPARATOR_STYLE} />
            {/* HIG File order (mirrors the native macOS menu): Close + the
                save block, then interchange (Import/Export), then sharing,
                then Print… and any extra items — with Exit still the
                absolute last item on Windows/Linux. */}
            {onClose !== undefined && (
              <MenuItem label={t`Close`} command="close" shortcut={sc('close')} onClick={withClose(onClose)} />
            )}
            <MenuItem label={t`Save`} command="save" shortcut={sc('save')} onClick={withClose(onSave)} />
            <MenuItem label={t`Save As…`} command="save-as" shortcut={sc('save-as')} onClick={withClose(onSaveAs)} />
            {onRevertToSaved !== undefined && (
              <MenuItem
                label={t`Revert to Saved`} command="revert-to-saved"
                shortcut={sc('revert-to-saved')}
                disabled={revertToSavedDisabled}
                onClick={withClose(onRevertToSaved)}
              />
            )}
            {onSaveToLibrary !== undefined && (
              <MenuItem
                label={t`Save to Library…`} command="save-to-library-doc"
                shortcut={sc('save-to-library-doc')}
                disabled={saveToLibraryDisabled}
                onClick={withClose(onSaveToLibrary)}
              />
            )}
            {onPurgeUnused !== undefined && (
              <>
                <div style={SEPARATOR_STYLE} />
                <MenuItem label={t`Purge Unused…`} command="purge-unused" shortcut={sc('purge-unused')} onClick={withClose(onPurgeUnused)} />
              </>
            )}
            <div style={SEPARATOR_STYLE} />
            <MenuItem
              label={t`Import…`} command="import"
              shortcut={sc('import')}
              disabled={editGates?.canImport === false}
              onClick={withClose(onImport)}
            />
            {onImportImage !== undefined && (
              <MenuItem
                label={t`Import Image…`} command="import-image"
                shortcut={sc('import-image')}
                disabled={editGates?.canImport === false}
                onClick={withClose(onImportImage)}
              />
            )}
            <MenuItem label={t`Export…`} command="export" shortcut={sc('export')} onClick={withClose(onExport)} />
            {onOpenOnPhone !== undefined && (
              <>
                <div style={SEPARATOR_STYLE} />
                <MenuItem
                  label={t`Open on Phone…`} command="open-on-phone"
                  shortcut={sc('open-on-phone')}
                  disabled={openOnPhoneDisabled}
                  onClick={withClose(onOpenOnPhone)}
                />
              </>
            )}
            <div style={SEPARATOR_STYLE} />
            <MenuItem label={t`Print…`} command="print" shortcut={sc('print')} onClick={withClose(onPrint)} />
            {renderExtraTail('file')}
            {onExit !== undefined && (
              <>
                <div style={SEPARATOR_STYLE} />
                <MenuItem label={t`Exit`} onClick={withClose(onExit)} />
              </>
            )}
          </DropdownPanel>
        )}
      </div>

      {/* Edit menu */}
      <div style={{ position: 'relative', height: '100%' }}>
        <MenuTrigger id="edit" label={t`Edit`} openMenu={openMenu} onToggle={toggle} onActivate={activate} />
        {openMenu === 'edit' && (
          <DropdownPanel>
            <MenuItem
              label={canUndo && undoLabel !== undefined ? undoLabel : t`Undo`}
              shortcut={sc('undo')}
              disabled={!canUndo}
              command="undo"
              onClick={withClose(onUndo)}
            />
            <MenuItem
              label={canRedo && redoLabel !== undefined ? redoLabel : t`Redo`}
              shortcut={sc('redo')}
              disabled={!canRedo}
              command="redo"
              onClick={withClose(onRedo)}
            />
            <div style={SEPARATOR_STYLE} />
            <MenuItem
              label={t`Cut`} command="edit-cut"
              shortcut={sc('edit-cut')}
              disabled={!(editGates?.hasStructuralSelection ?? false)}
              onClick={withClose(() => onEditAction?.('edit-cut'))}
            />
            <MenuItem
              label={t`Copy`} command="edit-copy"
              shortcut={sc('edit-copy')}
              disabled={!(editGates?.hasStructuralSelection ?? false)}
              onClick={withClose(() => onEditAction?.('edit-copy'))}
            />
            <MenuItem
              label={t`Paste`} command="edit-paste"
              shortcut={sc('edit-paste')}
              disabled={!(editGates?.clipboardHasContent ?? false)}
              onClick={withClose(() => onEditAction?.('edit-paste'))}
            />
            <MenuItem
              label={t`Paste In Place`} command="edit-paste-in-place"
              shortcut={sc('edit-paste-in-place')}
              disabled={!(editGates?.clipboardHasContent ?? false)}
              onClick={withClose(() => onEditAction?.('edit-paste-in-place'))}
            />
            <MenuItem
              label={t`Paste independent`} command="edit-paste-independent"
              disabled={!(editGates?.clipboardHasContent ?? false)}
              onClick={withClose(() => onEditAction?.('edit-paste-independent'))}
            />
            {copiesLinked === false && (
              <MenuItem
                label={t`Paste linked`} command="edit-paste-linked"
                disabled={!(editGates?.canPasteLinked ?? editGates?.clipboardHasContent ?? false)}
                onClick={withClose(() => onEditAction?.('edit-paste-linked'))}
              />
            )}
            <div style={SEPARATOR_STYLE} />
            <MenuItem
              label={t`Delete`} command="edit-delete"
              shortcut={sc('edit-delete')}
              onClick={withClose(() => onDelete?.())}
            />
            <MenuItem
              label={t`Select All`} command="edit-select-all"
              shortcut={sc('edit-select-all')}
              onClick={withClose(() => onEditAction?.('edit-select-all'))}
            />
            <MenuItem
              label={t`Select None`} command="edit-select-none"
              shortcut={sc('edit-select-none')}
              onClick={withClose(() => onEditAction?.('edit-select-none'))}
            />
            <MenuItem
              label={t`Invert Selection`} command="edit-invert-selection"
              shortcut={sc('edit-invert-selection')}
              onClick={withClose(() => onEditAction?.('edit-invert-selection'))}
            />
            <div style={SEPARATOR_STYLE} />
            <MenuItem
              label={t`Lock`} command="edit-lock"
              disabled={!(editGates?.canLock ?? false)}
              onClick={withClose(() => onEditAction?.('edit-lock'))}
            />
            <SubMenu label={t`Unlock`}>
              <MenuItem
                label={t`Selected`} command="edit-unlock-selected"
                disabled={!(editGates?.canUnlock ?? false)}
                onClick={withClose(() => onEditAction?.('edit-unlock-selected'))}
              />
              <MenuItem
                label={t`All`} command="edit-unlock-all"
                disabled={!(editGates?.canUnlockAll ?? false)}
                onClick={withClose(() => onEditAction?.('edit-unlock-all'))}
              />
            </SubMenu>
            <div style={SEPARATOR_STYLE} />
            <MenuItem
              label={t`Hide`} command="edit-hide"
              disabled={!(editGates?.canHide ?? false)}
              onClick={withClose(() => onEditAction?.('edit-hide'))}
            />
            <MenuItem
              label={t`Unhide Last`} command="edit-unhide-last"
              disabled={!(editGates?.canUnhideLast ?? false)}
              onClick={withClose(() => onEditAction?.('edit-unhide-last'))}
            />
            <MenuItem
              label={t`Unhide All`} command="edit-unhide-all"
              disabled={!(editGates?.canUnhideAll ?? false)}
              onClick={withClose(() => onEditAction?.('edit-unhide-all'))}
            />
            <div style={SEPARATOR_STYLE} />
            <MenuItem
              label={t`Delete Guide Lines`} command="edit-delete-guides"
              shortcut={sc('edit-delete-guides')}
              onClick={withClose(() => onDeleteGuides?.())}
            />
            {renderExtraTail('edit')}
          </DropdownPanel>
        )}
      </div>

      {/* Object menu — commands acting on the selected Objects/Groups/
          Components (containers, component lifecycle, booleans). Split out
          of Edit so the HIG-standard Edit menu stays small and future object
          commands have an obvious home; action ids keep their historical
          `edit-` prefix (wire ids, not user-visible text). Mirrors the
          native macOS Object menu. */}
      <div style={{ position: 'relative', height: '100%' }}>
        <MenuTrigger id="object" label={t`Object`} openMenu={openMenu} onToggle={toggle} onActivate={activate} />
        {openMenu === 'object' && (
          <DropdownPanel>
            <MenuItem
              label={t`Group`} command="edit-group"
              shortcut={sc('edit-group')}
              disabled={!(editGates?.canGroup ?? false)}
              onClick={withClose(() => onEditAction?.('edit-group'))}
            />
            <MenuItem
              label={t`Ungroup`} command="edit-ungroup"
              shortcut={sc('edit-ungroup')}
              disabled={!(editGates?.canUngroup ?? false)}
              onClick={withClose(() => onEditAction?.('edit-ungroup'))}
            />
            <div style={SEPARATOR_STYLE} />
            <MenuItem
              label={t`Make Component`} command="edit-make-component"
              shortcut={sc('edit-make-component')}
              disabled={!((editGates?.canMakeComponent ?? false) || (editGates?.canPromote ?? false))}
              onClick={withClose(() => onEditAction?.('edit-make-component'))}
            />
            <MenuItem
              label={t`Make Unique`} command="edit-make-unique"
              shortcut={sc('edit-make-unique')}
              disabled={!(editGates?.canMakeUnique ?? false)}
              onClick={withClose(() => onEditAction?.('edit-make-unique'))}
            />
            <MenuItem
              label={t`Unlink`} command="edit-unlink"
              disabled={!(editGates?.canUnlink ?? false)}
              onClick={withClose(() => onEditAction?.('edit-unlink'))}
            />
            <MenuItem
              label={t`Unlink all`} command="edit-unlink-all"
              disabled={!(editGates?.canUnlinkAll ?? false)}
              onClick={withClose(() => onEditAction?.('edit-unlink-all'))}
            />
            <MenuItem
              label={t`Link identical copies`} command="edit-link-identical-copies"
              disabled={!(editGates?.canLinkSimilar ?? false)}
              onClick={withClose(() => onEditAction?.('edit-link-identical-copies'))}
            />
            <MenuItem
              label={t`Select all copies`} command="edit-select-all-copies"
              disabled={!(editGates?.canUnlinkAll ?? false)}
              onClick={withClose(() => onEditAction?.('edit-select-all-copies'))}
            />
            <SubMenu label={t`Flip Along`}>
              <MenuItem
                label={t`Red`} command="edit-flip-red"
                disabled={!(editGates?.canFlip ?? false)}
                onClick={withClose(() => onEditAction?.('edit-flip-red'))}
              />
              <MenuItem
                label={t`Green`} command="edit-flip-green"
                disabled={!(editGates?.canFlip ?? false)}
                onClick={withClose(() => onEditAction?.('edit-flip-green'))}
              />
              <MenuItem
                label={t`Blue`} command="edit-flip-blue"
                disabled={!(editGates?.canFlip ?? false)}
                onClick={withClose(() => onEditAction?.('edit-flip-blue'))}
              />
            </SubMenu>
            <MenuItem
              label={t`Place Copy`} command="edit-place-copy"
              shortcut={sc('edit-place-copy')}
              disabled={!(editGates?.canPlaceCopy ?? false)}
              onClick={withClose(() => onEditAction?.('edit-place-copy'))}
            />
            <MenuItem
              label={t`Explode`} command="edit-explode"
              shortcut={sc('edit-explode')}
              disabled={!(editGates?.canExplode ?? false)}
              onClick={withClose(() => onEditAction?.('edit-explode'))}
            />
            <MenuItem
              label={t`Save Selection to Library…`} command="save-to-library"
              shortcut={sc('save-to-library')}
              disabled={!(editGates?.canSaveSelectionToLibrary ?? false)}
              onClick={withClose(() => onEditAction?.('save-to-library'))}
            />
            <div style={SEPARATOR_STYLE} />
            <MenuItem
              label={t`Union`} command="edit-union"
              shortcut={sc('edit-union')}
              disabled={!(editGates?.canBoolean ?? false)}
              onClick={withClose(() => onEditAction?.('edit-union'))}
            />
            <MenuItem
              label={t`Subtract`} command="edit-subtract"
              shortcut={sc('edit-subtract')}
              disabled={!(editGates?.canBoolean ?? false)}
              onClick={withClose(() => onEditAction?.('edit-subtract'))}
            />
            <MenuItem
              label={t`Intersect`} command="edit-intersect"
              shortcut={sc('edit-intersect')}
              disabled={!(editGates?.canBoolean ?? false)}
              onClick={withClose(() => onEditAction?.('edit-intersect'))}
            />
            <div style={SEPARATOR_STYLE} />
            {/* The Preview wall (src/preview): Smooth and Soften Edges are
                offered only while their features are. */}
            {smoothLevels.length > 0 || bakeOffered ? (
              <SubMenu label={t`Smooth`}>
                {smoothLevels.map(({ id, level }) => (
                  <CheckMenuItem
                    key={id}
                    label={level === 0 ? t`Off` : String(level)}
                    checked={editGates?.smoothLevel === level}
                    disabled={!(editGates?.canSmooth ?? false)}
                    preview={isPreviewAction(id)}
                    command={id}
                    onClick={withClose(() => onEditAction?.(id))}
                  />
                ))}
                {smoothLevels.length > 0 && bakeOffered ? <div style={SEPARATOR_STYLE} /> : null}
                {bakeOffered ? (
                  <MenuItem
                    label={t`Bake Smooth`}
                    command={BAKE_SMOOTH_ACTION}
                    disabled={!(editGates?.canSmooth ?? false)}
                    preview={isPreviewAction(BAKE_SMOOTH_ACTION)}
                    onClick={withClose(() => onEditAction?.(BAKE_SMOOTH_ACTION))}
                  />
                ) : null}
              </SubMenu>
            ) : null}
            {softenOffered ? (
              <MenuItem
                label={t`Soften Edges…`}
                command={SOFTEN_EDGES_ACTION}
                disabled={!(editGates?.canSoften ?? false)}
                preview={isPreviewAction(SOFTEN_EDGES_ACTION)}
                onClick={withClose(() => onEditAction?.(SOFTEN_EDGES_ACTION))}
              />
            ) : null}
            {smoothLevels.length > 0 || bakeOffered || softenOffered ? <div style={SEPARATOR_STYLE} /> : null}
            <MenuItem
              label={MENU.makeSolid} command="make-solid"
              shortcut={sc('make-solid')}
              onClick={withClose(() => onEditAction?.('make-solid'))}
            />
            <MenuItem
              label={MENU.modelHealthItem} command="model-health"
              shortcut={sc('model-health')}
              onClick={withClose(() => onEditAction?.('model-health'))}
            />
            {renderExtraTail('object')}
          </DropdownPanel>
        )}
      </div>

      {/* View menu */}
      <div style={{ position: 'relative', height: '100%' }}>
        <MenuTrigger id="view" label={t`View`} openMenu={openMenu} onToggle={toggle} onActivate={activate} />
        {openMenu === 'view' && (
          <DropdownPanel>
            <CheckMenuItem
              label={t`Axes`} command="toggle-axes"
              shortcut={sc('toggle-axes')}
              checked={showAxes}
              onClick={withClose(() => onToggleAxes?.())}
            />
            <CheckMenuItem
              label={t`Part Axes`} command="toggle-part-axes"
              checked={showPartAxes}
              onClick={withClose(() => onTogglePartAxes?.())}
            />
            <CheckMenuItem
              label={t`Hide Rest of Model`} command="toggle-hide-rest"
              checked={hideRestOfModel}
              onClick={withClose(() => onToggleHideRestOfModel?.())}
            />
            <CheckMenuItem
              label={t`Realistic Materials`} command="toggle-realistic-materials"
              checked={showRealisticMaterials}
              onClick={withClose(() => onToggleRealisticMaterials?.())}
            />
            <MenuItem
              label={t`Reset Drawing Axes`} command="reset-axes"
              shortcut={sc('reset-axes')}
              onClick={withClose(() => onResetAxes?.())}
            />
            <CheckMenuItem
              label={t`Grid`} command="toggle-grid"
              shortcut={sc('toggle-grid')}
              checked={showGrid}
              onClick={withClose(() => onToggleGrid?.())}
            />
            <CheckMenuItem
              label={t`Guides`} command="toggle-guides"
              shortcut={sc('toggle-guides')}
              checked={showGuides}
              onClick={withClose(() => onToggleGuides?.())}
            />
            <CheckMenuItem
              label={t`Tangent Edges`} command="toggle-tangent-edges"
              checked={showTangentEdges}
              onClick={withClose(() => onToggleTangentEdges?.())}
            />
            {/* "Section Cut", not "Section Plane": the TOOL that places the
                plane keeps that name under Tools; this toggle clips/unclips
                the placed cut — SketchUp's own View ▸ Section Cuts vs
                Tools ▸ Section Plane naming split. */}
            <CheckMenuItem
              label={t`Section Cut`} command="toggle-section-active"
              shortcut={sc('toggle-section-active')}
              checked={sectionPlaneChecked}
              disabled={!sectionPlaneExists}
              onClick={withClose(() => onToggleSectionActive?.())}
            />
            <CheckMenuItem
              label={t`X-ray`} command="toggle-xray"
              shortcut={sc('toggle-xray')}
              checked={xray}
              onClick={withClose(() => onToggleXray?.())}
            />
            <CheckMenuItem
              label={t`Wireframe`} command="toggle-wireframe"
              shortcut={sc('toggle-wireframe')}
              checked={wireframe}
              onClick={withClose(() => onToggleWireframe?.())}
            />
            <div style={SEPARATOR_STYLE} />
            {/* Panel toggles — HIG puts show/hide of interface panels in the
                View menu (Window holds actual windows). The Scenes panel
                lives inside the Scenes submenu below, keeping that whole
                feature in one place. The window's chrome comes first — the
                tool rail, the tray that frames the sections below, and the
                contextual dock. None takes an accelerator: they're
                set-and-forget layout choices, and SketchUp reserves no key
                for its trays either. */}
            <CheckMenuItem
              label={t`Compact Tool Rail`} command="toggle-compact-rail"
              shortcut={sc('toggle-compact-rail')}
              checked={compactRail}
              onClick={withClose(() => onToggleCompactRail?.())}
            />
            <CheckMenuItem
              label={t`Tray`} command="toggle-tray"
              shortcut={sc('toggle-tray')}
              checked={showTray}
              onClick={withClose(() => onToggleTray?.())}
            />
            <CheckMenuItem
              label={t`Contextual Dock`} command="toggle-dock"
              shortcut={sc('toggle-dock')}
              checked={showDock}
              onClick={withClose(() => onToggleDock?.())}
            />
            {viewToolbars !== undefined && viewToolbars.items.length > 0 && (
              <SubMenu label={viewToolbars.label}>
                {viewToolbars.items.map((item) => (
                  <CheckMenuItem
                    key={item.key}
                    label={item.label}
                    checked={item.checked}
                    onClick={withClose(() => onToggleViewToolbar?.(item.key))}
                  />
                ))}
              </SubMenu>
            )}
            <div style={SEPARATOR_STYLE} />
            <CheckMenuItem
              label={t`Model Info`} command="toggle-model-info"
              shortcut={sc('toggle-model-info')}
              checked={showModelInfo}
              onClick={withClose(() => onToggleModelInfo?.())}
            />
            <CheckMenuItem
              label={t`Object Info`} command="toggle-object-info"
              shortcut={sc('toggle-object-info')}
              checked={showObjectInfo}
              onClick={withClose(() => onToggleObjectInfo?.())}
            />
            <CheckMenuItem
              label={t`Materials`} command="toggle-materials"
              shortcut={sc('toggle-materials')}
              checked={showMaterials}
              onClick={withClose(() => onToggleMaterials?.())}
            />
            <CheckMenuItem
              label={t`Components`} command="toggle-components"
              shortcut={sc('toggle-components')}
              checked={showComponents}
              onClick={withClose(() => onToggleComponents?.())}
            />
            <CheckMenuItem
              label={t`Tags`} command="toggle-tags"
              shortcut={sc('toggle-tags')}
              checked={showTags}
              onClick={withClose(() => onToggleTags?.())}
            />
            <div style={SEPARATOR_STYLE} />
            <SubMenu label={t`Scenes`}>
              <CheckMenuItem
                label={t`Scenes Panel`} command="toggle-scenes"
                shortcut={sc('toggle-scenes')}
                checked={showScenes}
                onClick={withClose(() => onToggleScenes?.())}
              />
              <div style={SEPARATOR_STYLE} />
              <MenuItem label={t`Add Scene`} command="scenes-add" shortcut={sc('scenes-add')} onClick={withClose(() => onScenesAdd?.())} />
              <MenuItem
                label={t`Update Scene`} command="scenes-update"
                shortcut={sc('scenes-update')}
                disabled={!sceneUpdateEnabled}
                onClick={withClose(() => onScenesUpdate?.())}
              />
              <div style={SEPARATOR_STYLE} />
              <MenuItem
                label={t`Next Scene`} command="scenes-next"
                shortcut={sc('scenes-next')}
                disabled={!scenesNavEnabled}
                onClick={withClose(() => onScenesNext?.())}
              />
              <MenuItem
                label={t`Previous Scene`} command="scenes-previous"
                shortcut={sc('scenes-previous')}
                disabled={!scenesNavEnabled}
                onClick={withClose(() => onScenesPrevious?.())}
              />
              <div style={SEPARATOR_STYLE} />
              <CheckMenuItem
                label={t`Scene Transitions`} command="scenes-transitions"
                shortcut={sc('scenes-transitions')}
                checked={sceneTransitionsChecked}
                onClick={withClose(() => onToggleSceneTransitions?.())}
              />
            </SubMenu>
            <CheckMenuItem
              label={t`Changes`} command="toggle-changes"
              shortcut={sc('toggle-changes')}
              checked={showChanges}
              onClick={withClose(() => onToggleChanges?.())}
            />
            {(onOpenPalette !== undefined || onEnterShopMode !== undefined) && (
              <div style={SEPARATOR_STYLE} />
            )}
            {onOpenPalette !== undefined && (
              <MenuItem
                label={t`Command Palette…`} command="open-palette"
                shortcut={sc('open-palette')}
                onClick={withClose(onOpenPalette)}
              />
            )}
            {onEnterShopMode !== undefined && (
              // Shop Mode reloads the window, which would drop the held document.
              <MenuItem
                label={t`Shop Mode`}
                disabled={busyReason !== undefined}
                title={busyReason}
                onClick={withClose(() => onEnterShopMode())}
              />
            )}
            {renderExtraTail('view')}
          </DropdownPanel>
        )}
      </div>

      {/* Camera menu */}
      <div style={{ position: 'relative', height: '100%' }}>
        <MenuTrigger id="camera" label={t`Camera`} openMenu={openMenu} onToggle={toggle} onActivate={activate} />
        {openMenu === 'camera' && (
          <DropdownPanel>
            <CheckMenuItem
              label={toolLabel(T.Orbit)} command="tool-orbit"
              shortcut={keyFor(T.Orbit)}
              checked={activeTool === T.Orbit}
              onClick={withClose(() => onSelectTool?.(T.Orbit))}
            />
            <CheckMenuItem
              label={toolLabel(T.Pan)} command="tool-pan"
              shortcut={keyFor(T.Pan)}
              checked={activeTool === T.Pan}
              onClick={withClose(() => onSelectTool?.(T.Pan))}
            />
            <CheckMenuItem
              label={toolLabel(T.Zoom)} command="tool-zoom"
              shortcut={keyFor(T.Zoom)}
              checked={activeTool === T.Zoom}
              onClick={withClose(() => onSelectTool?.(T.Zoom))}
            />
            <div style={SEPARATOR_STYLE} />
            {/* Position Camera / Walk / Look Around (docs/design/camera.md
                §4): the first REAL camera tools — Orbit/Pan/Zoom above are
                just OrbitControls mouse-button remaps. No default
                bare-letter shortcut in v1 (SketchUp ships none for these
                either), same as Zoom Window below. */}
            <CheckMenuItem
              label={toolLabel(T.PositionCamera)} command="tool-position-camera"
              shortcut={keyFor(T.PositionCamera)}
              checked={activeTool === T.PositionCamera}
              onClick={withClose(() => onSelectTool?.(T.PositionCamera))}
            />
            <CheckMenuItem
              label={toolLabel(T.Walk)} command="tool-walk"
              shortcut={keyFor(T.Walk)}
              checked={activeTool === T.Walk}
              onClick={withClose(() => onSelectTool?.(T.Walk))}
            />
            <CheckMenuItem
              label={toolLabel(T.LookAround)} command="tool-look-around"
              shortcut={keyFor(T.LookAround)}
              checked={activeTool === T.LookAround}
              onClick={withClose(() => onSelectTool?.(T.LookAround))}
            />
            {/* Fly (docs/design/fly-navigation.md): hold the right mouse
                button to fly under any tool; this entry LATCHES the same
                flight on for trackpads (§10) — a check, not a tool. */}
            <CheckMenuItem
              label={t`Fly`} command="toggle-fly"
              shortcut={sc('toggle-fly')}
              checked={flyChecked ?? false}
              onClick={withClose(() => onToggleFly?.())}
            />
            <div style={SEPARATOR_STYLE} />
            {/* No standalone Field of View entry (camera-playtest2.md §2 —
                Kurt's playtest call): fov is reachable only through Zoom
                (typed-degree/mm entry, or Shift-drag/wheel — camera.md §2,
                camera-playtest2.md §3), never a separate menu item. */}
            <MenuItem
              label={toolLabel(T.ZoomWindow)} command="tool-zoom-window"
              shortcut={keyFor(T.ZoomWindow)}
              onClick={withClose(() => onSelectTool?.(T.ZoomWindow))}
            />
            <MenuItem
              label={t`Zoom Extents`} command="zoom-extents"
              shortcut={sc('zoom-extents')}
              onClick={withClose(() => onZoomExtents?.())}
            />
            <div style={SEPARATOR_STYLE} />
            <CheckMenuItem
              label={t`Parallel Projection`} command="toggle-parallel-projection"
              shortcut={sc('toggle-parallel-projection')}
              checked={parallelProjectionChecked}
              onClick={withClose(() => onToggleParallelProjection?.())}
            />
            <div style={SEPARATOR_STYLE} />
            <SubMenu label={t`Standard Views`}>
              <MenuItem label={t`Top`} command="view-top" shortcut={sc('view-top')} onClick={withClose(() => onStandardView?.('top'))} />
              <MenuItem label={t`Bottom`} command="view-bottom" shortcut={sc('view-bottom')} onClick={withClose(() => onStandardView?.('bottom'))} />
              <MenuItem label={t`Front`} command="view-front" shortcut={sc('view-front')} onClick={withClose(() => onStandardView?.('front'))} />
              <MenuItem label={t({ context: 'view', message: 'Back' })} command="view-back" shortcut={sc('view-back')} onClick={withClose(() => onStandardView?.('back'))} />
              <MenuItem label={t`Left`} command="view-left" shortcut={sc('view-left')} onClick={withClose(() => onStandardView?.('left'))} />
              <MenuItem label={t`Right`} command="view-right" shortcut={sc('view-right')} onClick={withClose(() => onStandardView?.('right'))} />
              <div style={SEPARATOR_STYLE} />
              <MenuItem label={t`Iso`} command="view-iso" shortcut={sc('view-iso')} onClick={withClose(() => onStandardView?.('iso'))} />
              <MenuItem label={t`Home`} command="view-home" shortcut={sc('view-home')} onClick={withClose(() => onHomeView?.())} />
            </SubMenu>
            {renderExtraTail('camera')}
          </DropdownPanel>
        )}
      </div>

      {/* Draw menu */}
      <div style={{ position: 'relative', height: '100%' }}>
        <MenuTrigger id="draw" label={t`Draw`} openMenu={openMenu} onToggle={toggle} onActivate={activate} />
        {openMenu === 'draw' && (
          <DropdownPanel>
            {/* The tool entries are `DRAW_MENU` (toolsMenuModel.ts): stroke
                tools (open paths), then closed shapes. */}
            {renderMenuEntries(DRAW_MENU)}
            <div style={SEPARATOR_STYLE} />
            <MenuItem
              label={t`3D Text…`} command="draw-3d-text"
              shortcut={sc('draw-3d-text')}
              disabled={editGates?.canDrawText === false}
              onClick={withClose(() => onDrawText?.())}
            />
            {renderExtraTail('draw')}
          </DropdownPanel>
        )}
      </div>

      {/* Tools menu */}
      <div style={{ position: 'relative', height: '100%' }}>
        <MenuTrigger id="tools" label={t`Tools`} openMenu={openMenu} onToggle={toggle} onActivate={activate} />
        {openMenu === 'tools' && (
          <DropdownPanel>
            {/* `TOOLS_MENU` (toolsMenuModel.ts) mirrors the native menu: select and
                eraser, transform, the everyday shaping tools, the Shape and
                Deform submenus, then measure & annotate and utilities. */}
            {renderMenuEntries(TOOLS_MENU)}
            {renderExtraTail('tools')}
          </DropdownPanel>
        )}
      </div>

      {extraMenus?.map((menu) => {
        const id: MenuId = `extra:${menu.key}`
        return (
          <div key={menu.key} style={{ position: 'relative', height: '100%' }}>
            <MenuTrigger id={id} label={menu.label} openMenu={openMenu} onToggle={toggle} onActivate={activate} />
            {openMenu === id && <DropdownPanel>{renderExtraNodes(menu.items)}</DropdownPanel>}
          </div>
        )
      })}

      {/* Window menu — actual windows (HIG): the Library (visually and
          behaviorally a window, not a tray pane — a real second window on
          desktop) and the open-windows list pushed by the desktop shell.
          The pane toggles that used to live here are in View now; with
          neither a Library, a windowList nor extra items the menu vanishes
          entirely. */}
      {(hasOwnWindowItems || (extraItems?.window?.length ?? 0) > 0) && (
        <div style={{ position: 'relative', height: '100%' }}>
          <MenuTrigger id="window" label={t`Window`} openMenu={openMenu} onToggle={toggle} onActivate={activate} />
          {openMenu === 'window' && (
            <DropdownPanel>
              {onToggleLibrary !== undefined && (
                <CheckMenuItem
                  label={t`Library`} command="toggle-library"
                  shortcut={sc('open-library')}
                  checked={showLibrary}
                  onClick={withClose(() => onToggleLibrary())}
                />
              )}
              {previewWindowItem !== undefined && (
                <MenuItem label={previewWindowItem.label} onClick={withClose(() => previewWindowItem.onSelect())} />
              )}
              {windowList !== undefined && windowList.length > 0 && (
                <>
                  {(onToggleLibrary !== undefined || previewWindowItem !== undefined) && <div style={SEPARATOR_STYLE} />}
                  {windowList.map((w) => (
                    <CheckMenuItem
                      key={w.label}
                      label={windowMenuLabel(w.title) || t`Untitled`}
                      checked={w.focused}
                      onClick={withClose(() => onFocusWindow?.(w.label))}
                    />
                  ))}
                </>
              )}
              {renderExtraTail('window', hasOwnWindowItems)}
            </DropdownPanel>
          )}
        </div>
      )}

      {/* Help menu */}
      <div style={{ position: 'relative', height: '100%' }}>
        <MenuTrigger id="help" label={t`Help`} openMenu={openMenu} onToggle={toggle} onActivate={activate} />
        {openMenu === 'help' && (
          <DropdownPanel>
            {onHelpSearch !== undefined && (
              <>
                <HelpSearchField
                  onSearch={(q) => {
                    close()
                    onHelpSearch(q)
                  }}
                />
                <div style={SEPARATOR_STYLE} />
              </>
            )}
            {onOpenGuide !== undefined && (
              <>
                <MenuItem label={t`Hew Help`} command="open-guide" shortcut={sc('open-guide')} onClick={withClose(onOpenGuide)} />
                <div style={SEPARATOR_STYLE} />
              </>
            )}
            <MenuItem
              label={t`Report Bug…`} command="report-bug"
              shortcut={sc('report-bug')}
              onClick={withClose(() => onReportBug?.())}
            />
            <MenuItem
              label={sentReportsNew > 0 ? t`Sent Reports (${sentReportsNew} new)…` : t`Sent Reports…`}
              command="sent-reports"
              shortcut={sc('sent-reports')}
              onClick={withClose(() => onSentReports?.())}
            />
            <CheckMenuItem
              label={t`Debug Log`} command="toggle-debug-log"
              shortcut={sc('toggle-debug-log')}
              checked={showDebugLog}
              onClick={withClose(() => onToggleDebugLog?.())}
            />
            {onCheckForUpdates !== undefined && (
              <>
                <div style={SEPARATOR_STYLE} />
                <MenuItem
                  label={t`Check for Updates…`}
                  onClick={withClose(() => onCheckForUpdates())}
                />
              </>
            )}
            {renderExtraTail('help')}
          </DropdownPanel>
        )}
      </div>

      {/* Document name + save-state indicator — centered in bar (hidden when
          a custom TitleBar above already shows it, e.g. the Linux/Windows
          borderless shells). Web build only reaches here; it follows the
          same Windows/Linux name+indicator split, `02_app_shell.md`. */}
      {!hideTitle && (
        <div
          style={{
            position: 'absolute',
            left: '50%',
            transform: 'translateX(-50%)',
            display: 'flex',
            alignItems: 'baseline',
            gap: 'var(--space-2, 6px)',
            fontFamily: 'var(--font-family-ui)',
            pointerEvents: 'none',
            whiteSpace: 'nowrap',
            overflow: 'hidden',
            maxWidth: '50%',
          }}
        >
          <span
            style={{
              fontSize: 'var(--font-size-titlebar-filename, 13px)',
              fontWeight: 600,
              color: 'var(--text-primary, #eee)',
              overflow: 'hidden',
              textOverflow: 'ellipsis',
            }}
          >
            {name}
          </span>
          {saveState !== '' && (
            <span
              style={{
                fontSize: 'var(--font-size-titlebar-meta, 11px)',
                color: 'var(--text-section, #888)',
                flexShrink: 0,
              }}
            >
              {saveState}
            </span>
          )}
        </div>
      )}

      {/* Spacer — dead space, so clicking it also leaves menu mode (it has
          zero height today, letting clicks fall through to the bar's own
          handler, but a future height would swallow them). (The resting
          command-palette field lived here on Windows/Linux/Web until moved
          to the top of the tool rail on every platform — see ToolRail.tsx.) */}
      <div style={{ flex: 1 }} onMouseDown={close} />

      {/* Beta build cue (beta web app only): a passive label, not a control —
          no handler, not focusable. The tooltip carries the full version. */}
      {isBetaBuild() && (
        <span className="hew-ltr" style={BETA_CHIP_STYLE} title={betaVersion} data-testid="beta-chip">
          <Trans>BETA</Trans>
        </span>
      )}

      {/* Preview build mark (preview builds only; src/preview). */}
      {previewBuild && <PreviewMark />}

      {/* Settings gear on the trailing edge — the modern menu-bar convention
          for reaching Settings (macOS reaches it via the app menu). */}
      {onOpenSettings !== undefined && (
        <GearButton onClick={onOpenSettings} shortcutHint={sc('open-settings')} />
      )}
    </div>
  )
}
