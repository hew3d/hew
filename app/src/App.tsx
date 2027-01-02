import { noteDroppedFor } from './library/openPathInLibrary'
import { Fragment, Suspense, useEffect, useLayoutEffect, useState, useCallback, useRef, useMemo, useSyncExternalStore } from 'react'
import { useSelectionViews } from './useSelectionViews'
import { useClearSelectionOnDrawTool } from './useClearSelectionOnDrawTool'
import { i18n } from '@lingui/core'
import { ph, plural, t } from '@lingui/core/macro'
import { Trans, useLingui } from '@lingui/react/macro'
import { historyLabel } from './i18n/historyLabels'
import { useKeymap, useKeymapDispatch } from './keymap/useKeymap'
import { useSpaceMouseButtons } from './keymap/useSpaceMouseButtons'
import { isComposingKey } from './input/keyboard'
import { currentKeymap, defaultKeymapBindings, shortcutLabel, subscribeKeymap } from './keymap/keymap'
import { startNativeMenuSync } from './keymap/nativeMenu'
import { horizontalSign } from './i18n/direction'
import { joinList, listSeparator } from './i18n/listSeparator'
import { flushSync } from 'react-dom'
import { loadKernel, type Scene } from './wasm/loader'
import Viewport, {
  type ViewportApi,
  type InferenceInfo,
  type RescaleConfirmInfo,
  type FlyState,
} from './viewport/Viewport'
import { toggledRenderMode, type RenderMode } from './viewport/SceneRenderer'
import { InferenceTooltip } from './viewport/InferenceTooltip'
import { AnnotationEditor } from './viewport/AnnotationEditor'
import { SnapDot } from './viewport/SnapDot'
import { createInferenceStore, useInferenceInfo, type InferenceStore } from './viewport/inferenceStore'
import { MeasurementBox } from './viewport/MeasurementBox'
import type { BlockedEntry, OnMeasurement } from './tools/types'
import { ViewDie } from './viewport/ViewDie'
import { GeoReferenceInfo } from './panels/GeoReferenceInfo'
import { DocumentTree, type LinkedCopyActions } from './panels/DocumentTree'
import { MaterialPalette } from './panels/MaterialPalette'
import { MenuBar } from './panels/MenuBar'
import { CAMERA_HANDOFF_TOOL_NAMES } from './panels/cameraHandoffTools'
import { TitleBar, TITLE_BAR_HEIGHT } from './TitleBar'
import { isCoarsePointer, isLinux, isMac, isWindows } from './platform'
import { forwardToTextField, isOutlinerFilterFocused, isTextFieldFocused, pasteTextIntoFocusedField } from './clipboard/textFieldPaste'
import { nextPaint } from './paint'
import { BUSY_REFUSED } from './busyCard'
import { beginOpenAttempt, clearOpenAttempt, forgetSettledFailure, noteHandedBackOpen, openAttemptFailed } from './log/failedOpen'
import { getPanicCapture, recordKernelStop } from './log/panicCapture'
import { hewCliConvertCommand } from './io/hewCliConvert'
import { kernelMemoryBytes } from './wasm/kernelMemory'
import { formatBytes } from './log/reportBundle'

/** How long one step of a `.skp` open works before the overlay repaints:
 * long enough that the paint between steps costs little, short enough
 * that the bar moves several times a second. */
const OPEN_STEP_BUDGET_MS = 160

/** What `Scene.open_skp_begin`/`open_skp_step` hand back. */
interface OpenStepProgress {
  phase: 'shapes' | 'objects' | 'finishing' | 'source' | 'done'
  done: number
  total: number
  shapes: number
  report?: unknown
}
import { TagsPanel } from './panels/TagsPanel'
import { ComponentsPanel, PurgeUnusedButton } from './panels/ComponentsPanel'
import { ConfirmDialog } from './panels/ConfirmDialog'
import { getBusy, notifyBusy, pulseBusy, setOpenHold, subscribeBusy, useBusy } from './api/busyState'
import { busyBlocks } from './busy/commandClass'
import { NATIVE_MENU_COMMANDS, NATIVE_MENU_NEVER_GREYED } from './i18n/nativeMenuCommands'
import { useBusyReason } from './panels/busyReason'
import { forwardRouter } from './api/forwardRouter'
import { BusyNotice } from './panels/BusyNotice'
import { ScenesPanel, ScenesAddButton, useSceneRenameState } from './panels/ScenesPanel'
import { ObjectInfoPanel } from './panels/ObjectInfoPanel'
import { TraySection } from './panels/TraySection'
import { ChangesPanel } from './panels/ChangesPanel'
import { ModelHealthPanel, selectionObjectIds } from './panels/ModelHealthPanel'
import { bakeSmooth, setSmoothLevel, smoothDenseToasts, smoothLevels, smoothRefusal } from './panels/smoothActions'
import { ACTION_TOAST_MS, toastActionFor, type ToastAction } from './toastActions'
import { anyLocked, allLockableNodes, frozenCause, isLocked, isLockToastCode, gateSelection, leftBehindMessage, lockBlockFor, lockHintFor, parseLockedHintCode, lockToastSteps } from './lock/lockModel'
import { lockedAmong, setNodesLocked, unlockedAmong } from './lock/lockActions'
import { leaveBehind, refuseIfLocked, toastLocked } from './lock/lockGate'
import { HISTORY_TRIM_NOTE_MS, HISTORY_TRIM_TOOLTIP, historyTrimNote, takeHistoryTrim } from './historyTrim'
import { FloatingWindow } from './panels/FloatingWindow'
import { MakeSolidWizard } from './panels/MakeSolidWizard'
import { MakeSolidSketches, selectedSketchIds } from './panels/MakeSolidSketches'
import { BADGE_TOOLTIP_LIST, MENU, badgeText, importLogSplit, type WizardScope } from './health/healthCopy'
import { IsolationBar } from './viewport/IsolationBar'
import type { IsolationTarget } from './viewport/isolation'
import { EMPTY_SUMMARY, objectHealthStates, readHealthSummary, summarize, type HealthOverlay, type HealthScope } from './health/healthReport'
import { UnsavedChangesDialog, type UnsavedChangesDecision } from './panels/UnsavedChangesDialog'
import { parseHistoryEntries } from './panels/changesModel'
import { ToolRail } from './panels/ToolRail'
import { TrayHideRow, TrayShowTab } from './panels/TrayToggle'
import { ContextualDock } from './panels/ContextualDock'
import { nextSelection, mergeSelection, withNodes, isNodeItem, type SelItem, type SelectMode, canBoolean as canBooleanHelper, canBooleanInComponent, canMakeComponent, canPlaceInstance, canMakeUnique, canGroup as canGroupHelper, canUngroup as canUngroupHelper, nodeEq, nodeKey, nodeKindToNumber, nodeRefFromJs, resolveLabel, entityLabel, buildTreeIndexMap, linkedSetKind, pruneDeadSelection, structuralSelection, isSketchScopedKind, makeLabelFor, placementLabel, stripTagSuffix, type NodeRef } from './panels/treeModel'
import { SelectionPathStrip } from './panels/SelectionPathStrip'
import { buildSelectionPath, frameClickAction, hoverLine, type HitLeaf } from './panels/selectionPath'
import { tagPathKey } from './panels/tagModel'
import { deleteTag, nodeTagPaths, renameTag, setTagHidden } from './panels/tagPaths'
import { LogPanel } from './log/LogPanel'
import * as LogStore from './log/LogStore'
import { importReportLogNotes } from './log/importReportLog'
import { installTestHarness, type PrintRecorder } from './test/harness'
import {
  installLiveBridge,
  type EnterOutcome,
  type EnterRefusal,
  type LiveBridgeDeps,
  type LiveOpOutcome,
  type LiveOpRunner,
} from './api/liveBridge'
import { uiContextJson, uiIsolationJson, uiSelectionJson } from './api/viewMirror'
import { pumpEvents } from './api/eventPump'
import { createSelectionWriter } from './selectionWriter'
import { install as installConsoleCapture, restore as restoreConsoleCapture } from './log/consoleCapture'
import { MATERIAL_SENTINEL } from './tools/PaintTool'
import { EDIT_CONTEXT_HINT_CODE } from './tools/faceDraw'
import { getToolStageLabel, subscribeToolStageLabel } from './tools/stageLabel'
import {
  setFilletProfile,
  getFilletSettings,
  subscribeFilletSettings,
  getFilletMeasurementLabelOverride,
  subscribeFilletMeasurementLabel,
  profileSizeLabel,
} from './tools/filletSettings'
import { panelsForTool } from './tools/toolPanels'
import { outlinerDrawing, resolveDraft, setKernelHidden, type OutlinerDrawing, type PlaneUnitsScene } from './tools/planeUnits'
import { setDeformMode, getDeformMode, subscribeDeformMode } from './tools/deformMode'
import { runToolAction } from './tools/toolActions'
import { smoothLevelFor } from './curveActions'
import { USER_GUIDE_URL } from './appLinks'
import { makeFileHost, isTauri, FileReadError, UnsupportedFileError, type DocFormat, type ExportFileType, type FileHost, type FileRef, type ImportReport, type ImportPick, type OpenPick } from './io/fileHost'
import {
  panelIdFor,
  savePanelFormats,
  exportChoiceFrom,
  exportPanelFormats,
  hasNativeSavePanel,
  pickSaveTarget,
  isSkpExportFormat,
  saveFormatFrom,
  type ExportFormat as PanelExportFormat,
} from './io/savePanel'
import { applyCompat, isSkpContainerYear, isSkpFormat, nameForFormat, normalizeDocFormat, saveFormatForPath, skpTarget, versionFor, type SkpVersionFormat } from './io/docFormat'
import {
  INITIAL_SESSION,
  deriveTitle,
  documentName,
  documentBaseName,
  saveStateLabel,
  afterMutation,
  markNonUndoableDirty,
  NON_UNDOABLE_REASON,
  afterSave, applyWriteThroughSave,
  afterOpen,
  afterPartialOpen,
  canRevertToSaved,
  afterImport,
  afterRecovery,
  type DocSessionState,
  libraryItemTitle,
} from './io/documentSession'
import { nextRelativeTimeBoundary } from './io/relativeTime'
import { makeRecoveryStore, shouldPromptRecovery, type RecoveryListing, type RecoverySnapshot, type RecoveryMeta } from './io/recoveryStore'
import { isNodeHidden, nodeAndGroupsAbove } from './io/hiddenNodes'
import { loadHewBytes, isPanicError, isSceneEmpty, seedHiddenKeysFromRegistry, seedHiddenTagPathsFromRegistry, unionHiddenLeafIds } from './io/documentLoad'
import { liveNodes, liveUserHiddenNodes, nodesWithHiddenFlag } from './io/hiddenNodes'
import { writeShellModeOverride } from './shop/shellMode'
import { listRecents, recordRecent, type RecentEntry } from './io/recents'
import { ImportReportDialog } from './panels/ImportReportDialog'
import { SaveFormatDialog, type SaveFormatAnswer } from './panels/SaveFormatDialog'
import { SkpLossNotice, type SkpLossNoticeData } from './panels/SkpLossNotice'
import { NewerDataBar } from './panels/NewerDataBar'
import { OpenNoticeBar } from './panels/OpenNoticeBar'
import { FileNoticeColumn } from './panels/FileNoticeColumn'
import { NO_LOAD_NOTES, readLoadNotes, type LoadNotes } from './newer/loadNotes'
import { LeftoverDialog } from './panels/LeftoverDialog'
import { newerBarFor, newerWarningText, readNewerData, type Leftover, type NewerBar } from './newer/newerData'
import { BusyOverlay, ImportingOverlay, type OpenProgress, ensureSpinnerKeyframes } from './panels/ImportingOverlay'
import { RecoveryDialog } from './panels/RecoveryDialog'
import { WelcomeScreen, type SampleEntry } from './panels/WelcomeScreen'
import { getShowWelcome, setShowWelcome, subscribeShowWelcome } from './settings/welcomeScreen'
import { formatLength, getLengthUnit, setLengthUnit, homeFramingScale, subscribe as subscribeLengthUnit, type LengthFormat } from './settings/units'
import { StlExportDialog } from './panels/StlExportDialog'
import { StlUnitsDialog } from './panels/StlUnitsDialog'
import { RescaleConfirmDialog } from './panels/RescaleConfirmDialog'
import { setLastStlImportUnit } from './settings/stlImportUnit'
import { ExportDialog, type ExportFormat } from './panels/ExportDialog'
import { PhoneShareDialog, type PhoneShareDocument } from './panels/PhoneShareDialog'
import { PrintDialog } from './panels/PrintDialog'
import { lineArtSvgDocument, projectAnnotationOverlay, requestLineDrawing } from './print/lineArt'
import { printViewDirection } from './print/printJob'
import { scaleRatio } from './print/scale'
import type { SvgExportOptions } from './panels/ExportDialog'
import { makePrintHost } from './print/printHost'
import { TextDialog, type TextDialogResult } from './panels/TextDialog'
import { layoutGlyphRun } from './text/glyphRun'
import { collectNonSolidObjects } from './io/solidGating'
import { friendlyErrorText, isErrorLevelCode, kernelErrorMessage, parseKernelErrorCode } from './kernelErrors'
import { CommandPalette } from './palette/CommandPalette'
import { toolHint, toolActionId, type PaletteEntry } from './palette/registry'
import type { TagReveal } from './panels/TagsPanel'
import { LibraryDialog, type LibrarySideRequest } from './panels/LibraryDialog'
import { SaveToLibraryPopover } from './panels/SaveToLibraryPopover'
import { libraryStore } from './io/libraryStore'
import { useLibraryEditRegistration } from './library/editRegistration'
import { buildItemGhost } from './library/ghostBuilder'
import { readItemSummary, renderItemThumbnail, sha256Hex, withoutRemoteNote, withoutRemoteNoteIfAny } from './library/itemFiles'
import { loadThumbnails as loadSceneThumbnails, saveThumbnails as saveSceneThumbnails } from './scenes/sceneThumbnails'
import {
  buildLibraryItem,
  builtInProfileItem,
  formatBytes as formatSizeLocalized,
  metaForEditSave,
  metaForLibrarySave,
  metaForProfileReplace,
} from './library/libraryModel'
import { builtInFilletProfile, builtInItemBytes, bundledProfiles, chainFirstFix, chainItemBytes, profileShapeOfBytes, shapeProfile } from './library/profiles'
import { selectionChain } from './library/profileSelection'
import { useProfileSections } from './library/useProfileSections'
import { itemFileName } from './library/fileNaming'
import type { LibraryCategory, LibraryItem, LibraryItemMeta } from './library/types'
import type { LibraryPlacement } from './tools/LibraryPlaceTool'
import { parseInsertResult } from './tools/LibraryPlaceTool'
import { BEHIND_SETTINGS, OVER_SETTINGS } from './settingsEscape'
import { copiedToast, cutTargets, isCopyableDrawing, nothingToCopyToast, pastedDrawingRefs, withClipboardDrawing, type ClipboardDrawing } from './clipboard/drawingClipboard'
import { prepareImageForPlacement, pictureName } from './tools/imageInfo'
import { classifyDroppedFile, firstDroppableIndex, firstDroppablePath } from './io/dropRouting'
import { createAfterModalSheets } from './io/whenNoModalSheet'
import { receiveSiteHandoffFile, siteHandoffRequested, stripSiteHandoffParam, type SiteHandoffFile } from './io/siteHandoff'
import { browserImageResizer } from './tools/imageResizer'
import { pictureShows } from './tools/pictureShows'
import {
  getClipboard,
  hasClipboardContent,
  setClipboardBytes,
  refreshClipboardFromShell,
  repointLinkSource,
  type LinkSource,
} from './clipboard/modelClipboard'
import { resolveLinkSource, pasteLinkedCopies, planPaste, independentPasteOrigin, canLinkNow, recordLinkNodes, linkedGhostParts, originalGoneNotice, cannotLinkNotice, canPasteLinkedNow } from './clipboard/linkedPaste'
import { buildLinkedGhost } from './clipboard/linkedGhost'
import { getCopiesLinked, subscribeCopiesLinked } from './settings/editing'
import { routeBooleanMany } from './viewport/placementBoolean'
import { CutScopeStrip } from './panels/CutScopeStrip'
import { findLookAlikes, linkSimilar, linkSimilarMessage, linkSimilarScope, countLookAlikes, restrictToSelection } from './linkSimilar'
import { useLookAlikeGroups } from './useLookAlikeGroups'
import { blockedWhileEditing, promoteForSave, undoPromotionIfUnmoved, linkGates, linkedPlacementOf, wrapperPlacementOf, explodableOf, isLinkedSet, isWrapperPlacement, unlinkCopy, unlinkAllCopies, makeUniqueCopy, promoteToComponent } from './linkedCopies'
import { useLinkedCopyNotices, type LinkedCopyNoticeHooks, type NoticeStamp } from './useLinkedCopyNotices'
import { SettingsPage, type SettingsPageActions } from './settings/page/SettingsPage'
import type { PageId } from './settings/settingsList'
import { getDebugMode, subscribe as subscribeDebugMode } from './settings/debugMode'
import { getTrayLayout, setTrayLayout, subscribe as subscribeTrayLayout } from './settings/trayLayout'
import { getMeasurementsPosition, subscribeMeasurementsPosition, getShowPartAxes, setShowPartAxes, subscribeShowPartAxes, getHideRestOfModel, setHideRestOfModel, subscribeHideRestOfModel, getRealisticMaterials, setRealisticMaterials, subscribeRealisticMaterials, resolveRealisticMaterials, currentRealisticMaterials } from './settings/view'
import { sessionRenderProfile } from './viewport/gpuCapability'
import { useViewSetting } from './settings/useViewSetting'
import { getSceneTransitions, setSceneTransitions, subscribe as subscribeSceneTransitions } from './settings/sceneTransitions'
import { useScenesController } from './scenes/useScenesController'
import { parseCameraJson, parseSectionJson, parseViewStyleJson, type SectionPlaneJson, type ViewStyleJson } from './scenes/scenesModel'
import type { SceneSource } from './print/printJob'
import * as diagnosticLog from './log/diagnosticLog'
import * as inputRecorder from './recording/inputRecorder'
import { ReportBugDialog } from './panels/ReportBugDialog'
import { SentReportsDialog } from './panels/SentReportsDialog'
import { FollowNoticeBar, useFollowedReports } from './panels/FollowNoticeBar'
import { LibraryUpdateBar } from './panels/LibraryUpdateBar'
import { LibraryUpdateReview } from './panels/LibraryUpdateReview'
import { useLibraryLinks } from './library/useLibraryLinks'
import { defaultSourcesBinding } from './library/sourcesDeps'
import {
  canUpdateLibraryFrom,
  needsLibraryConfirm,
  libraryConfirmKind,
  isItemRoot,
  itemStates,
  outcomeToast,
  parseUpdateOutcome,
  updateCount,
  type LibraryLink,
  type UpdateOutcome,
} from './library/libraryUpdates'
import { useCheckLibraryUpdates } from './settings/libraryUpdates'
import { UpdateReadyBar } from './updater/UpdateReadyBar'
import { getFollowHost, totalUnread } from './io/followHost'
import { startWebLaunchCheck } from './io/webFollowHost'
import { actionAllowed, behaviorEnabled, previewBuild } from './preview'
import { loadNativeMenuPush, loadPluginHost, PluginWindowLayer, UpdateDot, useUpdateCount, type ExtraPagesStore, type PluginToastLook, type PluginUi, type PluginWindows, type SurfaceEdit, type WhenAppState, pluginsSide } from './plugins/loaderRoots'
import { extraItemFrom, extraMenuFrom } from './panels/extraItems'
import { getResolvedTheme, subscribeResolved as subscribeResolvedTheme } from './settings/theme'
import { PREVIEW_TAG } from './preview/copy'
import { TOOLS, isToolAction, toolLabel, usableTool, type ToolName } from './tools/toolRegistry'

/** Autosave tick interval (ms). Exported as a test seam (App.autosave.test.tsx
 *  drives fake timers by this exact value rather than hardcoding it). */
export const AUTOSAVE_INTERVAL_MS = 12000
/** Toast code of the failed-autosave warning, so a later success can remove it. */
// oxlint-disable-next-line lingui/no-unlocalized-strings -- a toast code, not copy
const RECOVERY_WRITE_FAILED_CODE = 'RecoveryWriteFailed'

/** Operands drawn with at least this many triangles get the busy card
 *  before a boolean: a dense scan takes seconds to combine. */
export const LARGE_BOOLEAN_TRIANGLES = 100_000
/** The busy card's words for a boolean of kind `op` (0 Union, 1 Subtract, 2 Intersect). */
function booleanBusyLabel(op: number): string {
  switch (op) {
    case 0:
      return t`Combining…`
    case 1:
      return t`Subtracting…`
    case 2:
      return t`Intersecting…`
    default:
      return t`Working…`
  }
}
/** Right-tray width: default/bounds (px) + localStorage persistence key.
 *  Default is sized so typical nested tag/outliner labels fit untruncated. */
const TRAY_WIDTH_DEFAULT = 304
const TRAY_WIDTH_MIN = 220
const TRAY_WIDTH_MAX = 560
const TRAY_WIDTH_KEY = 'hew.trayWidth'
const RAIL_NARROW_KEY = 'hew.railNarrow'
const TRAY_COLLAPSED_KEY = 'hew.trayCollapsed'
const DOCK_HIDDEN_KEY = 'hew.dockHidden'
const clampTrayWidth = (w: number): number =>
  Math.min(TRAY_WIDTH_MAX, Math.max(TRAY_WIDTH_MIN, Math.round(w)))
/** The system clipboard's text (desktop shell), for a native Paste that a
 *  plugin window's text field takes. */
const readClipboardText = (): Promise<string | null> =>
  import('@tauri-apps/plugin-clipboard-manager').then(({ readText }) => readText())
/** `useSyncExternalStore`'s two halves while no plugin host runs. */
const subscribeToNothing = (): (() => void) => () => {}
const noPluginWindows = (): null => null
/** Blur the focused element when it sits inside `el`, reporting whether it
 *  did. Called before a tray section or the whole tray unmounts from a menu
 *  item or shortcut: the tray's name and dimension fields commit on blur, and
 *  a macOS native-menu accelerator never moves DOM focus, so without this
 *  the field would unmount mid-edit and drop what was typed. */
function blurFocusWithin(el: Element | null): boolean {
  const active = document.activeElement
  if (el === null || !(active instanceof HTMLElement) || !el.contains(active)) return false
  active.blur()
  return true
}

interface AppState {
  kernelVersion: string
  scene: Scene
}

/** Whether this window says where plugins are installed from when handed a
 *  package. Without a Plugins side a package is a file Hew cannot use. */
const noticesPackages = (): boolean => pluginsSide !== null
const refusedDrop = (name: string): boolean => {
  const kind = classifyDroppedFile(name)
  return kind === 'unsupported' || (kind === 'plugin-package' && !noticesPackages())
}

interface Toast {
  /** Says nothing about the document and acts on none: it outlives a change
   *  of document, and shows above a modal sheet so it can be answered. */
  aboveDocument?: boolean
  id: number
  message: string
  code?: string
  /** Error-level (red bubble, error log) vs warning — classified ONCE at
   * creation via kernelErrors' isErrorLevelCode, the single source. */
  isError: boolean
  /** Library save's thumbnail-render toast: 'pending' shows a spinner,
   * 'done' a checkmark. Undefined for every ordinary toast (no icon). */
  state?: 'pending' | 'done'
  /** A linked-copy notice, with the history position it may act on. */
  linkedNotice?: NoticeStamp
  /** True while the toast should stay up regardless of the normal 4s
   * auto-dismiss — the thumbnail-render toast's "still working" phase.
   * `updateToast` schedules its own short auto-dismiss once a patch turns
   * this back to false. */
  sticky?: boolean
  /** Guidance rather than a warning (`EDIT_CONTEXT_HINT_CODE`: "double-click
   * it to edit the component"): drawn in the accent tint, larger, and kept
   * up longer, so the way in is not missed at the bottom of the window. */
  emphasis?: boolean
  /** Buttons on the toast (the DegenerateInput toast offers Model Health; a
   * locked hint offers Unlock and Make Unique). */
  actions?: ToastAction[]
  /** Stays up until the person dismisses it (a click). For an error they
   * must be able to read, such as a failed import or open: the ordinary
   * 4 s toast can vanish before a long reason is read. */
  persistent?: boolean
}

let toastCounter = 0

/** Tools that create new geometry — picking one clears a lingering
 * top-level selection (the contextual dock should switch to draw context,
 * not stay pinned to the old object). */
// oxlint-disable-next-line lingui/no-unlocalized-strings -- ToolName identifiers, not copy
const DRAW_TOOLS: ReadonlySet<string> = new Set(['Line', 'Rectangle', 'Circle', 'Polygon', 'Arc'])

/** Tool name → native menu item id, for the macOS menu's radio checks.
 * Exported for the native-menu parity test (`nativeMenuParity.test.ts`):
 * every id here must exist as a real item in the Tauri shell's menu. */
/** Deform's four mode entries on the native menu, keyed by mode. They are
 * radio items like the tools: only the running mode is checked. */
export const DEFORM_MENU_IDS: Record<string, string> = {
  'twist': 'tool-deform-twist',
  'bend': 'tool-deform-bend',
  'taper': 'tool-deform-taper',
  'bend-to-path': 'tool-deform-bend-path',
}

export const TOOL_MENU_IDS: Record<string, string> = {
  Select: 'tool-select',
  Rectangle: 'draw-rectangle',
  Circle: 'draw-circle',
  Polygon: 'draw-polygon',
  Arc: 'draw-arc',
  Line: 'draw-line',
  'Push/Pull': 'tool-pushpull',
  'Follow Me': 'tool-follow-me',
  Revolve: 'tool-revolve',
  Loft: 'tool-loft',
  // Deform's menu item is its Twist entry; the four mode entries below it
  // (Twist, Bend, Taper, Bend to Path) all open the one tool.
  Deform: 'tool-deform-twist',
  Offset: 'tool-offset',
  Fillet: 'tool-fillet',
  'Array along Path': 'tool-path-array',
  Shell: 'tool-shell',
  Project: 'tool-project',
  Eraser: 'tool-eraser',
  Paint: 'tool-paint',
  'Position Texture': 'tool-position-texture',
  Move: 'tool-move',
  Rotate: 'tool-rotate',
  Scale: 'tool-scale',
  Flip: 'tool-flip',
  'Tape Measure': 'tool-tape-measure',
  Dimension: 'tool-dimension',
  Protractor: 'tool-protractor',
  Slice: 'tool-slice',
  'Section Plane': 'tool-section-plane',
  'Edit Vertex': 'tool-edit-vertex',
  'Drawing Axes': 'tool-axes',
  Text: 'tool-text',
  Orbit: 'cam-orbit',
  Pan: 'cam-pan',
  Zoom: 'cam-zoom',
  'Zoom Window': 'cam-zoom-window',
  'Position Camera': 'cam-position-camera',
  'Look Around': 'cam-look-around',
  Walk: 'cam-walk',
}

/** What a report calls each kind of file a user opens or imports. */
/* oxlint-disable lingui/no-unlocalized-strings -- bug-report bundle text, English for the maintainer (see failedOpen.ts) */
/** The most characters of a sent file name the handoff confirmation shows. */
const MAX_HANDOFF_NAME_LENGTH = 120
function truncateHandoffName(name: string): string {
  return name.length > MAX_HANDOFF_NAME_LENGTH ? `${name.slice(0, MAX_HANDOFF_NAME_LENGTH)}…` : name
}

const OPEN_FILE_LABELS = {
  skp: 'SketchUp model (.skp)',
  gltf: 'glTF model (.glb/.gltf)',
  stl: 'STL model (.stl)',
  dae: 'COLLADA model (.dae)',
  hew: 'Hew document (.hew)',
  recovered: 'Recovered document (.hew)',
} as const
/* oxlint-enable lingui/no-unlocalized-strings */

/** The section plane the kernel holds for a just-loaded document
 * (docs/design/scenes.md §4). Read it BEFORE `notifyLoaded`, whose "new
 * document, clean view state" reset deletes the viewport's plane and,
 * through handleSectionChanged, would otherwise clear the kernel's too. */
function readLoadedSection(scene: Scene): SectionPlaneJson | null {
  try {
    const json = scene.section_plane_json()
    return json === undefined ? null : (parseSectionJson(JSON.parse(json)) ?? null)
  } catch {
    return null
  }
}

/** The user's own `.hew` behind a load, for applyLoadedBytes to keep should
 *  it fail (failedOpen.ts). Loads of Hew's own bytes (a blank document, a
 *  bundled sample, an API load) pass none. */
interface LoadedFile {
  name: string
  label: string
  /** The file's path on the desktop, which `document_opened` reports. */
  path?: string
}

/** Kernel memory this close to the 4 GiB a wasm32 kernel can address, when
 *  a trap ends an open, means the open ran out of memory rather than hitting
 *  some other abort. The bar sits well under the ceiling because a browser
 *  may refuse the last growth before it. */
const KERNEL_MEMORY_NEAR_CEILING = 3 * 1024 * 1024 * 1024

/** The way left for a SketchUp file that does not fit: `hew-cli` converts it
 *  natively. The web build offers it too, so the copy says where `hew-cli`
 *  comes from. */
function hewCliRoute(fileName: string): { text: string; command: string } {
  // oxlint-disable-next-line lingui/no-unlocalized-strings -- URL
  const guide = 'https://github.com/hew3d/hew/blob/main/docs/API_GUIDE.md#install-hew-cli'
  const { command, namesFile } = hewCliConvertCommand(fileName, { isMac, isWindows })
  const what = t`hew-cli, a command-line program that comes with the Hew desktop app, isn't held to that limit and can convert this file to a .hew file to open here.`
  const how = namesFile
    ? isWindows
      ? t`In Command Prompt, go to the folder that holds the file and run the command below.`
      : t`In a terminal, go to the folder that holds the file and run the command below.`
    : isWindows
      ? t`This file's name has characters that can't be put safely into a command. Rename the file to model.skp, then, in Command Prompt, go to the folder that holds it and run the command below.`
      : t`This file's name has characters that can't be put safely into a command. Rename the file to model.skp, then, in a terminal, go to the folder that holds it and run the command below.`
  const help = isWindows
    ? t`The command looks for hew-cli where Hew installs by default, for the current user only. If it isn't there, see ${guide}`
    : isLinux
      ? t`If the terminal can't find hew-cli, as with the Flatpak and AppImage versions of Hew, see ${guide}`
      : t`If hew-cli isn't there, see ${guide}`
  return { text: `${what} ${how} ${help}`, command }
}

/** An open or import of `file` failed with `err`: keep the file for a bug
 *  report (failedOpen.ts) and log the file's size and the kernel's memory
 *  beside the toast's message.
 *
 *  A wasm trap (`WebAssembly.RuntimeError`, not a typed refusal) means the
 *  kernel is gone: its stack unwound without running anything, so the Scene
 *  stays borrowed and every later call throws "recursive use of an object".
 *  Rust's out-of-memory abort runs no panic hook, so nothing on the kernel
 *  side ever names the cause; this is where the page does, from the memory
 *  the kernel had reached, and hands over to the crash screen with that
 *  explanation instead of letting the next render trip over the borrow. */
/* oxlint-disable lingui/no-unlocalized-strings -- the open-failure note, log line, and kernel-stop summary go into the bug-report bundle and diagnostic log, English for the maintainer; only the crash-screen headline/detail are wrapped */
function noteOpenFailure(what: string, err: unknown, file: { name: string; bytes: Uint8Array }): void {
  const fileName = file.name
  const size = formatBytes(file.bytes.byteLength)
  const memory = kernelMemoryBytes()
  const memoryNote = memory !== null ? `; kernel memory ${formatBytes(memory)}` : ''
  // A Rust panic ends in the same trap, but its hook has already captured
  // the real message (and fired the crash screen) by the time the trap
  // reaches this catch: that capture names the cause, not the memory.
  const panic = getPanicCapture()
  const trapped = panic === null && err instanceof WebAssembly.RuntimeError
  const outOfMemory = trapped && memory !== null && memory >= KERNEL_MEMORY_NEAR_CEILING
  openAttemptFailed(
    panic !== null
      ? `Hew hit an internal error opening it (${panic.message}${memoryNote}).`
      : outOfMemory
        ? `Hew ran out of memory opening it${memoryNote}.`
        : trapped
          ? `Hew stopped while opening it (${err.message}${memoryNote}).`
          : friendlyErrorText(err),
  )
  const cause = panic !== null ? '; kernel panic' : outOfMemory ? '; out of memory' : trapped ? '; kernel trap' : ''
  LogStore.log.warn('app', `${what} failed on a ${size} file${memoryNote}${cause}`)
  if (!trapped) return
  if (outOfMemory) {
    recordKernelStop(`Out of memory opening ${file.name} (${size})${memoryNote}`, {
      headline: t`This model is too large for Hew to open`,
      detail: t`Hew ran out of memory opening ${fileName} (${size}). Hew can use up to 4 GB of memory, and this model needs more. A lighter copy may open: in SketchUp, run Purge Unused and remove or simplify the heaviest components. Reload to keep working.`,
      route: /\.skp$/i.test(fileName) ? hewCliRoute(fileName) : undefined,
    })
  } else {
    recordKernelStop(`Kernel trap opening ${file.name} (${size}): ${err.message}${memoryNote}`, {
      headline: t`Hew stopped while opening the file`,
      detail: t`Hew stopped while opening ${fileName} (${size}) and can't continue. Reload to keep working, and use Report this crash to send the file.`,
    })
  }
}
/* oxlint-enable lingui/no-unlocalized-strings */

/** True when a kernel call failed with an ordinary typed refusal: the kernel
 *  is alive and the document untouched. A wasm trap or a captured panic means
 *  the kernel is gone. */
function isKernelRefusal(err: unknown): boolean {
  return getPanicCapture() === null && !(err instanceof WebAssembly.RuntimeError)
}

/** Extract the filename from an absolute path (cross-platform / or \). */
function basenameOf(path: string): string {
  return path.replace(/[/\\]+/g, '/').split('/').filter(Boolean).pop() ?? path
}

/** True when a window holds nothing worth protecting — no named file, no
 *  unsaved edits, no geometry — so a File ▸ Open or File ▸ New pick may
 *  reuse it in place instead of opening a fresh window. Stricter than
 *  `isSceneEmpty` alone: a saved-then-emptied document (currentRef set, but
 *  the model has since been deleted down to nothing) still has a real file
 *  behind it and must not be silently abandoned by reusing the window. */
export function isPristineDocument(session: DocSessionState, scene: Scene): boolean {
  return session.currentRef === null && !session.dirty && isSceneEmpty(scene)
}


/**
 * Write an export's bytes: to the path the native save panel already
 * picked (`target`, consumed here), else through the host's own export
 * picker (the browser, and the PDF print path).
 */
async function writeExport(
  host: FileHost,
  target: { current: string | null },
  bytes: Uint8Array,
  name: string,
  fileType: ExportFileType,
): Promise<string | null> {
  const path = target.current
  target.current = null
  if (path !== null && host.writeTo !== undefined) {
    await host.writeTo(path, bytes)
    return path
  }
  return host.exportBinary(bytes, name, fileType)
}
/** Where the document stood when a save serialized it. */
interface SavePoint {
  /** The app's change generation: moves on every reported change,
   * including those that push no undo entry, and never goes back. */
  generation: number
  /** The kernel's undo depth: moves even if a change path forgot to
   * report itself to the app. */
  undoDepth: number
}
function savePointOf(scene: Scene, generation: number): SavePoint {
  return { generation, undoDepth: scene.undo_depth() }
}
function movedSince(scene: Scene, point: SavePoint, currentGeneration: number): boolean {
  return currentGeneration !== point.generation || scene.undo_depth() !== point.undoDepth
}
/** Calls `scene.mark_saved()` ONLY when neither the change generation nor
 * the undo depth has moved since the bytes were serialized — every save flow
 * here grabs the bytes to write, then awaits a host write that can take a
 * while (Tauri fs, a browser download, a Library write-through). An edit
 * landing during that await must never be silently marked clean: the written
 * bytes predate it. A skipped mark returns `false`, whatever the kernel's
 * own mark says (it cannot see changes outside the undo stack); otherwise
 * this returns `scene.at_saved_mark()`. `afterSave`/`applyWriteThroughSave`
 * honor the answer through their `atSavedMark` parameter. */
function markSavedIfUnmoved(scene: Scene, atCapture: SavePoint, currentGeneration: number): boolean {
  if (movedSince(scene, atCapture, currentGeneration)) return false
  scene.mark_saved()
  return scene.at_saved_mark()
}

/** What `Scene.save_skp` / `export_skp` return. */
interface SkpWrite {
  bytes: Uint8Array
  /** What the file could not hold exactly, as short phrases. */
  simplified: string[]
  writer_notes: string[]
}

type SkpLosses = Pick<SkpWrite, 'simplified' | 'writer_notes'>

/** The part of a live `save` reply that says what a SketchUp file could not
 *  hold: both lists for a SketchUp file, empty when it holds everything, and
 *  neither for a `.hew`. */
function lossNotes(out: Partial<SkpLosses> | undefined): Partial<SkpLosses> {
  const { simplified, writer_notes } = out ?? {}
  return simplified === undefined && writer_notes === undefined
    ? {}
    : { simplified: simplified ?? [], writer_notes: writer_notes ?? [] }
}

/** "Undo Push/Pull" / "Redo Move" — the Edit menu's Lane C labels (docs/
 * design/v1.1-cycle.md), derived from the top undo/redo entry each render.
 * Falls back to the bare verb when there is nothing to undo/redo. */
function undoRedoMenuLabels(scene: Scene | null): { undo: string; redo: string } {
  const entries = parseHistoryEntries(scene?.history_entries_json())
  const topUndo = entries.undo[entries.undo.length - 1]
  const topRedo = entries.redo[0]
  const undoWhat = topUndo !== undefined ? historyLabel(topUndo.kind, topUndo.label) : null
  const redoWhat = topRedo !== undefined ? historyLabel(topRedo.kind, topRedo.label) : null
  return {
    undo: undoWhat !== null ? t`Undo ${undoWhat}` : t`Undo`,
    redo: redoWhat !== null ? t`Redo ${redoWhat}` : t`Redo`,
  }
}

/** Whether two id lists name the same set of ids, ignoring order and
 *  duplicates (a node hidden by two sources appears twice in a union). */
function sameIds(a: readonly bigint[], b: readonly bigint[]): boolean {
  const sa = new Set(a)
  const sb = new Set(b)
  return sa.size === sb.size && [...sa].every((id) => sb.has(id))
}

/** Whether two session stacks are the SAME sequence of frames (identity at
 *  every position, ignoring label — a label can legitimately change under a
 *  stack that is otherwise the same frame, e.g. a rename) — `handleSessionChange`'s
 *  pending-rescale invalidation (finding 5, group-session.md) fires whenever
 *  this is false, not just when the innermost frame's identity changes:
 *  undo/redo stays live behind the confirmation dialog, and a change ANYWHERE
 *  in the stack (an outer frame popping, a sibling frame's identity shifting)
 *  means the kernel's own idea of "the innermost frame" when Confirm is
 *  eventually clicked may no longer be the one the dialog named. */
export function sameSessionStackIdentity(
  a: { node: NodeRef }[],
  b: { node: NodeRef }[],
): boolean {
  if (a.length !== b.length) return false
  return a.every((f, i) => nodeEq(f.node, b[i].node))
}


/**
 * Multi-window dedupe (desktop): if some document window already has `path`
 * open, raise and focus it and answer `true` — the caller then skips its own
 * open. Two windows on one file would be confusing at best and, at worst,
 * two writers that don't know about each other. `false` on the web (single
 * window) or an older shell without the command.
 */
async function focusExistingWindowFor(path: string): Promise<boolean> {
  if (!isTauri) return false
  try {
    const { invoke } = await import('@tauri-apps/api/core')
    return await invoke<boolean>('focus_window_with_path', { path })
  } catch {
    return false
  }
}

/** The Tauri bridge every native menu push waits on. It is one shared
 *  promise because its callbacks run in the order they were added, so the
 *  pushes reach the shell oldest first. A separate import per push promises
 *  no such order (under Vitest they can finish out of order), and an older
 *  menu state landing last would stay on the menu bar. A failed load is
 *  dropped, so the next push tries again. */
let menuBridge: Promise<typeof import('@tauri-apps/api/core')> | null = null
function loadMenuBridge(): Promise<typeof import('@tauri-apps/api/core')> {
  menuBridge ??= import('@tauri-apps/api/core').catch((error: unknown) => {
    menuBridge = null
    throw error
  })
  return menuBridge
}

/** What to do about a drawing that cannot be a profile. */
function profileRedrawHint(): string {
  return t`Draw one open line or arc that runs from one side to the other without doubling back.`
}

/** The snap dot and tooltip chip. They re-render per pointer move; keeping
 *  the subscription here keeps `App` itself out of that loop. */
function InferenceOverlays({ store, detailFor }: {
  store: InferenceStore
  detailFor: (object: bigint | undefined, instance: bigint | undefined) => ReturnType<typeof hoverLine> | null
}) {
  const info = useInferenceInfo(store)
  const object = info?.object
  const instance = info?.instance
  const detail = useMemo(() => detailFor(object, instance), [detailFor, object, instance])
  return (
    <>
      <SnapDot info={info} />
      <InferenceTooltip info={info} detail={detail} />
    </>
  )
}

/** The Library folder chosen now; null when it cannot be told. */
const libraryFolder = async (): Promise<string | null> => {
  try {
    return (await libraryStore().folderInfo()).path
  } catch {
    return null
  }
}

export default function App() {
  const { t, i18n: activeI18n } = useLingui()
  /** Tray section titles: the heading text AND the key `toggleSection` uses
   *  to find a section's body, so every use shares these. */
  const trayTitle = {
    objectInfo: t`Object Info`,
    outliner: t`Outliner`,
    materials: t`Materials`,
    components: t`Components`,
    tags: t`Tags`,
    scenes: t`Scenes`,
    changes: t`Changes`,
  }
  const [state, setState] = useState<AppState | null>(null)
  const [error, setError] = useState<string | null>(null)
  // oxlint-disable-next-line lingui/no-unlocalized-strings -- ToolName identifier
  const [toolName, setToolName] = useState<string>('Select')
  /** The Fillet tool's sticky profile, for its measurement label. */
  const filletSettings = useSyncExternalStore(subscribeFilletSettings, getFilletSettings, getFilletSettings)
  // A tool's stage can rename its value (the Arc tool's "Bulge").
  const toolStageLabel = useSyncExternalStore(subscribeToolStageLabel, getToolStageLabel, getToolStageLabel)
  // A held grip names its own value ("Stop", "Position", "Radius").
  const filletGripLabel = useSyncExternalStore(
    subscribeFilletMeasurementLabel,
    getFilletMeasurementLabelOverride,
    getFilletMeasurementLabelOverride,
  )
  /** Live stage-aware guidance from the active tool (Tool.statusHint);
   *  null = fall back to the palette's static tool description. */
  const [toolStageHint, setToolStageHint] = useState<string | null>(null)
  /** Fly's live state (docs/design/fly-navigation.md §4): `'hold'` while the
   * right button is down on the canvas, `'latched'` while Camera ▸ Fly is
   * on — drives the status-bar movement hint, the speed readout in the
   * Measurements box, and the Camera ▸ Fly check mark. */
  const [fly, setFly] = useState<FlyState>({ mode: 'off', speedText: '', locked: false, canLock: false })
  const flyModeRef = useRef(fly.mode)
  flyModeRef.current = fly.mode
  /** Precision snapping (the Ctrl/⌘+Alt chord held) — modal state, so it
   * gets a status-bar chip rather than living only in the viewport. */
  const [precisionSnap, setPrecisionSnap] = useState(false)
  /** Undo steps kept by the last undo-memory trim (historyTrim.ts), shown
   * as a status-bar note for a while; null when there is no note. */
  const [historyTrimKept, setHistoryTrimKept] = useState<number | null>(null)
  const historyTrimTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null)
  useEffect(() => () => {
    if (historyTrimTimerRef.current !== null) clearTimeout(historyTrimTimerRef.current)
  }, [])
  const [measurement, setMeasurement] = useState<string>('')
  /** True when `measurement` is a finished Tape Measure reading kept on
   *  screen for reference (tape-measure-rework part 1) rather than a live
   *  typed buffer — every other tool's callback never passes `frozen`, so
   *  this stays false for them. */
  const [measurementFrozen, setMeasurementFrozen] = useState(false)
  /** Set when `measurement` is a typed value that cannot be applied (D32). */
  const [measurementBlocked, setMeasurementBlocked] = useState<BlockedEntry | undefined>(undefined)
  /** Live inference-cursor info for the tooltip chip. */
  const [inferenceStore] = useState(createInferenceStore)
  const setInferenceInfo = inferenceStore.set
  const [toasts, setToasts] = useState<Toast[]>([])
  // Pending auto-dismiss timers for toasts. A timer drops itself from the
  // set when it fires; unmount clears whatever is still pending so no
  // dismiss runs after the app is gone.
  const toastTimersRef = useRef(new Set<ReturnType<typeof setTimeout>>())
  useEffect(() => () => {
    for (const timer of toastTimersRef.current) clearTimeout(timer)
    toastTimersRef.current.clear()
  }, [])
  /** Per-object watertight map (bigint key) */
  const [watertightMap, setWatertightMap] = useState<Map<bigint, boolean>>(new Map())
  /** Place Image reads a picture before it arms; a bump drops that one. */
  const imagePlacementTokenRef = useRef(0)
  /** Tool driven from toolbar clicks */
  // oxlint-disable-next-line lingui/no-unlocalized-strings -- ToolName identifier
  const [activeTool, setActiveToolState] = useState<ToolName>('Select')
  /** Every write to `activeTool` goes through the Preview wall: a tool this
   * build withholds becomes Select (src/preview), so no path (a library
   * action, a stale id, a restored state) can arm it. */
  const setActiveTool = useCallback((next: ToolName | ((prev: ToolName) => ToolName)) => {
    setActiveToolState((prev) => usableTool(typeof next === 'function' ? next(prev) : next))
  }, [])
  /** Which Deform mode (Twist, Bend, Taper, Bend to Path) the next or the running Deform tool is in. */
  const deformMode = useSyncExternalStore(subscribeDeformMode, getDeformMode)
  /** Bumped on every EXPLICIT camera-tool selection (menu/native
   * menu/keyboard) — see `activateTool` below. Forces Viewport to re-apply
   * the tool even when `name` is unchanged from `activeTool`'s current
   * value, which React's setState would otherwise treat as a no-op (it
   * bails out on an unchanged value, so re-choosing the menu's own already-
   * checked entry would silently do nothing without this). `activeTool`
   * itself stays truthful at all times now — Viewport's
   * `onInternalToolChange` (see `handleInternalToolChange` below) reports
   * every internal transition (auto-handoffs, Escape-to-Select, one-shot
   * reverts) the instant it happens — so this exists purely to force a real
   * re-application of an explicit reselect, not to paper over any drift. */
  const [toolActivationSeq, setToolActivationSeq] = useState(0)
  /** An open or an import is pending (see `holdOpen`): it replaces the
   * document when it lands, and until then nothing else may touch the earlier
   * one. A ref, so the check is synchronous. Every open and import entry
   * point takes it, and it covers the whole run, the wait for a save in
   * flight included. */
  const skpOpenStepsRef = useRef(false)
  /** Saves between their last prompt and their last call into the kernel. An
   * open waits for them rather than meeting them half way. */
  const savesRunningRef = useRef(0)
  const savesWaitersRef = useRef<Array<() => void>>([])
  /** Marks the start of a save's kernel-facing part; call the result when it
   * ends, on every way out. */
  const beginSave = useCallback((): (() => void) => {
    savesRunningRef.current += 1
    let ended = false
    return () => {
      if (ended) return
      ended = true
      savesRunningRef.current -= 1
      if (savesRunningRef.current === 0) for (const wake of savesWaitersRef.current.splice(0)) wake()
    }
  }, [])
  const savesSettled = useCallback((): Promise<void> => (
    savesRunningRef.current === 0 ? Promise.resolve() : new Promise((resolve) => { savesWaitersRef.current.push(resolve) })
  ), [])
  /** Whether a plugin command or a pending open holds the document now: the
   *  store, or the scene itself, which a stale store must not hide
   */
  const heldNow = useCallback((): boolean => getBusy() !== null || sceneRef.current?.busy() === true || skpOpenStepsRef.current, [])
  /** The floor under every control that writes: while the document is
   *  held it pulses the busy notice and answers true. */
  const pulseIfHeld = useCallback((): boolean => {
    if (!heldNow()) return false
    pulseBusy()
    return true
  }, [heldNow])

  /** The one entry point every camera-tool selection (Camera menu, native
   * menu, keyboard shortcut) should go
   * through — see `toolActivationSeq`'s doc comment. Scoped to the camera
   * group: forcing every tool to re-apply on a same-name reselect from a
   * menu or the rail would also reset in-progress non-camera gestures (e.g.
   * a multi-click Line chain). Only a tool's keyboard shortcut does that,
   * on purpose (the keymap dispatcher's `run` below). */
  const activateTool = useCallback((name: ToolName) => {
    // A camera tool is live; a model tool is not (a tool without a command
    // id counts as a model tool).
    if (busyBlocks(toolActionId(name) ?? '', heldNow())) {
      pulseBusy()
      return
    }
    // A pick, even of the tool already active, drops a picture still being read.
    imagePlacementTokenRef.current += 1
    setActiveTool(name)
    // An armed placement leaves `activeTool` as it was, so choosing that
    // same tool has to be forced through to end the placement.
    if (CAMERA_HANDOFF_TOOL_NAMES.has(name) || viewportApi.current?.placementArmed?.() === true) {
      setToolActivationSeq((s) => s + 1)
    }
  }, [])
  /** The truthful source `activeTool` is built from for every INTERNAL tool
   * transition — Viewport's switchToolRef reports the tool that just
   * actually became active here on EVERY invocation, whether the parent
   * requested it (an echo, this then no-ops) or Viewport decided it
   * internally (an auto-handoff, an Escape, a one-shot revert). Skips the
   * update when the name already matches: both a harmless React bailout on
   * an echo, and — the important part — this must never fight
   * `toolActivationSeq` above, which forces a real reapply for an EXPLICIT
   * reselect; this callback only follows what Viewport already did, it
   * never itself requests a switch or touches that counter. */
  const handleInternalToolChange = useCallback((name: string) => {
    setActiveTool((prev) => (prev === name ? prev : (name as ToolName)))
  }, [])

  /** Sticky banner: true once a kernel panic / borrow-lock is detected */
  const [kernelPanicked, setKernelPanicked] = useState(false)
  /** The selection: one ordered list in pick order (index 0 = primary)
   * mixing nodes, construction guides and annotations in any count
   * (`SelItem`). Everything else reads the per-kind views below. */
  const [selection, setSelectionState] = useState<SelItem[]>([])
  const {
    /** Selected nodes, in pick order. */
    nodes: selectedIds,
    /** Selected construction guides, in pick order. */
    guides: selectedGuides,
    /** Selected dimension/leader-text annotations, in pick order
     * (docs/design/dimensions-text.md). */
    annotations: selectedAnnotations,
  } = useSelectionViews(selection)
  // Stable ref to the Scene for undo/redo button state queries
  const sceneRef = useRef<Scene | null>(null)
  // The whole selection, always current: `selection` above is the render
  // copy. Every change goes through `setSelection`, which keeps this and the
  // Scene's mirror (`Scene.set_ui_selection`) in step in the same
  // synchronous call (selectionWriter.ts).
  const selectionRef = useRef(selection)
  const [setSelection] = useState(() =>
    createSelectionWriter({ ref: selectionRef, scene: () => sceneRef.current, setState: setSelectionState }),
  )
  // Live mirrors for the test harness (read at call time).
  const selectedGuidesLive = useRef<bigint[]>([])
  selectedGuidesLive.current = selectedGuides
  const selectedAnnotationsLive = useRef<bigint[]>([])
  selectedAnnotationsLive.current = selectedAnnotations
  /** Session-only hidden node set (keyed by nodeKey). Cleared on load/new. */
  const [hiddenKeys, setHiddenKeys] = useState<Set<string>>(new Set())
  /** The nodes the person's most recent hide action changed (Edit ▸ Unhide
   *  Last). This window's only; cleared when a document replaces this one. */
  const [lastHidden, setLastHidden] = useState<NodeRef[]>([])
  /** Whether Paste/Paste In Place have something to work with — gates the
   *  Edit menu items, the native menu (sync_menu_state), and the palette.
   *  Reflects THIS window's local clipboard cache; refreshed from the
   *  shared Tauri shell state on focus (see the effect below) so switching
   *  into a window after copying elsewhere picks it up promptly. */
  const [clipboardAvailable, setClipboardAvailable] = useState(() => hasClipboardContent())
  // Bumped when the clipboard's content changes, for what reads it.
  const [clipboardRev, setClipboardRev] = useState(0)
  // A stable per-mount tag for the clipboard content's informational
  // `sourceDocId` (never read by `insert_item` itself — see modelClipboard's
  // doc comment).
  const clipboardSourceIdRef = useRef<string>(
    typeof crypto.randomUUID === 'function' ? crypto.randomUUID() : String(Date.now()),
  )
  useEffect(() => {
    if (!isTauri) return
    const refresh = () => {
      void refreshClipboardFromShell().then(() => {
        setClipboardAvailable(hasClipboardContent())
        setClipboardRev((r) => r + 1)
      })
    }
    refresh()
    window.addEventListener('focus', refresh)
    return () => window.removeEventListener('focus', refresh)
  }, [])
  /** Object-context path: app-only sticky editing of at most one plain
   *  object (or, via the K1/K2 fallback, a component instance whose pose/
   *  grouping can't support a real session), sitting logically inside the
   *  innermost open session frame, if any (docs/design/group-session.md).
   *  Empty = nothing pushed past the session stack (or top level, if no
   *  session is open either). A group NodeRef is never pushed here anymore
   *  — a group entry always opens a session instead (`sessionStack` below). */
  const [activeContext, setActiveContextState] = useState<NodeRef[]>([])
  /** The open kernel session stack, outermost first — mirrors the
   *  viewport's own belief (`ViewportApi.sessionStack`), pushed up via
   *  `onSessionChange` on open, close, and every undo/redo resync. Each
   *  frame is a group or a component instance (always innermost) plus its
   *  display label. Drives menu gating (Make Group/Make Component/Place
   *  Copy/Import/3D Text refuse only while the INNERMOST frame is a
   *  component; whole-model rescale refuses while ANY frame is open) and
   *  the breadcrumb/"editing" chips. Scoping/dimming stay inside the
   *  viewport, which owns the renderer and needs no cross-render state to
   *  apply them. */
  const [sessionStack, setSessionStack] = useState<{ node: NodeRef; label: string }[]>([])
  /** The leaf a viewport click hit, paired with the node that click selected
   *  (docs/design/selection-path.md "The strip"): the strip's crumbs below
   *  the selection exist only for such a selection. Any other route to the
   *  selection clears it (the effect below). */
  const [pathHit, setPathHit] = useState<{ leaf: HitLeaf; sel: NodeRef } | null>(null)
  /** The select snap of the click in flight — the viewport fires it just
   *  before `onSelect` (see `handleSelect` in Viewport.tsx). */
  const selectSnapLeafRef = useRef<HitLeaf | null>(null)
  /** The innermost open session frame's NodeRef, or `null`. */
  const innermostSessionNode: NodeRef | null =
    sessionStack.length > 0 ? sessionStack[sessionStack.length - 1].node : null
  /** Whether a COMPONENT frame is innermost — the gate for grouping/
   *  Make Component/Place Copy/Import/3D Text (docs/design/group-session.md
   *  §"Gate changes"): the kernel permits all of these during a group-only
   *  stack, so this is narrower than "any session open"
   *  (`sessionStack.length > 0`, still used for whole-model rescale). */
  const componentFrameOpen = innermostSessionNode?.kind === 'instance'
  // A picture still being read does not arm once the person has moved on:
  // another tool, a component opened, or Escape.
  useEffect(() => {
    imagePlacementTokenRef.current += 1
  }, [activeTool, componentFrameOpen])
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape' && !isComposingKey(e)) imagePlacementTokenRef.current += 1
    }
    window.addEventListener('keydown', onKey, true)
    return () => window.removeEventListener('keydown', onKey, true)
  }, [])
  /** Bumped on any document change so the tree re-queries entity lists. */
  const [docRev, setDocRev] = useState(0)
  /** View-only isolation (ViewportApi.isolate): how many objects are shown, or
   *  null when everything is. The viewport owns the targets; this feeds the bar. */
  const [isolatedCount, setIsolatedCount] = useState<number | null>(null)
  /** Width of the open Make Solid wizard (it covers the viewport's right side),
   *  so the isolation bar centers in the part left uncovered. */
  const [fixWizardWidth, setFixWizardWidth] = useState(0)
  // Bumped once per document LOAD (open/new/recover/library-open — every
  // path funnels through applyLoadedBytes), never on an in-document edit.
  // Panels that cache blob URLs keyed by a wasm handle use this to drop the
  // cache across loads: a fresh document restarts its SlotMap key versions,
  // so material #1 of document B collides with the cached handle of material
  // #1 of document A (audit q-web-robustness).
  const [docGeneration, setDocGeneration] = useState(0)
  // The clipboard's link check reads the generation of the moment, not the closure's.
  const docGenerationRef = useRef(0)
  const linkedNoticesRef = useRef<LinkedCopyNoticeHooks | null>(null)
  const runLinkedOpRef = useRef<(op: (scene: NonNullable<typeof sceneRef.current>) => void) => boolean>(() => false)
  docGenerationRef.current = docGeneration
  /** Currently selected material id for the Paint tool. */
  const [currentMaterialId, setCurrentMaterialId] = useState<bigint>(MATERIAL_SENTINEL)
  const currentMaterialIdRef = useRef(currentMaterialId)
  currentMaterialIdRef.current = currentMaterialId
  // Picking a material makes it current AND activates the Paint tool, so the
  // next click paints with it (Ctrl/Cmd-click fills the whole object). This is
  // the whole-object path that the removed "Fill selected object" button used
  // to serve — the status bar spells out the Ctrl/Cmd-click shortcut.
  const handleSelectMaterial = (id: bigint) => {
    if (pulseIfHeld()) return
    setCurrentMaterialId(id)
    setActiveTool('Paint')
  }
  /** Document session: currentRef + dirty flag. */
  const [docSession, setDocSession] = useState<DocSessionState>(INITIAL_SESSION)
  // File ▸ Revert to Saved has a file to return to and changes to throw away.
  const revertable = canRevertToSaved(docSession)
  /** Ticks purely to refresh the "Edited/Saved <relative time>" indicator —
   * nothing else reads this state. Scheduled on demand, at the exact next
   * moment the label's text would change (see the save-state-indicator-tick
   * effect below), not on a fixed interval. */
  const [nowTick, setNowTick] = useState(() => Date.now())
  /** Tray-section expanded state ( sections; the showX names predate the
   * tray — they used to mean floating-panel visibility). Initialized from and
   * written back to the trayLayout singleton so the layout survives
   * relaunches; the setters, shortcuts, and Window-menu checkmarks are
   * untouched. */
  /** Pane visibility: Model info (DocumentTree) */
  const [showModelInfo, setShowModelInfo] = useState(() => getTrayLayout().modelInfo)
  /** Pane visibility: Materials (MaterialPalette) */
  const [showMaterials, setShowMaterials] = useState(() => getTrayLayout().materials)
  /** Pane visibility: Components (ComponentsPanel) */
  const [showComponents, setShowComponents] = useState(() => getTrayLayout().components)
  /** Pane visibility: Tags */
  const [showTags, setShowTags] = useState(() => getTrayLayout().tags)
  /** Pane visibility: Scenes (docs/design/scenes.md §5) */
  const [showScenes, setShowScenes] = useState(() => getTrayLayout().scenes)
  /** Pane visibility: Changes (Lane C, docs/design/v1.1-cycle.md) */
  const [showChanges, setShowChanges] = useState(() => getTrayLayout().changes)
  /** Model Health's floating window (docs/design/import-health.md §5). Not
   * part of the persisted tray layout: it draws a viewport overlay, so it
   * starts closed every launch and is opened by the Object menu, Object
   * Info's Show link, or the status badge. */
  const [showModelHealth, setShowModelHealth] = useState(false)
  const showModelHealthRef = useRef(showModelHealth)
  showModelHealthRef.current = showModelHealth
  /** Model Health's scope select and its one-object filter (Object Info's
   * Show link) — lifted here so the entry points can set them. */
  const [healthScope, setHealthScope] = useState<HealthScope>('document')
  const [healthObjectFilter, setHealthObjectFilter] = useState<bigint | null>(null)
  /** The Make Solid wizard: null when closed, else where it was opened from
   *  (the last import, the selection with its object ids, or the whole model). */
  const [makeSolid, setMakeSolid] = useState<{ scope: WizardScope; objectIds: bigint[]; nonce: number } | null>(null)
  /** Make Solid on a selection of sketches (wireframe faces §6): the second
   *  input of Object ▸ Make Solid…; null when closed. */
  const [makeSolidSketches, setMakeSolidSketches] = useState<{ sketchIds: bigint[]; nonce: number } | null>(null)
  /** The sides of the viewport the Model Health window covers (zeros while
   *  it is closed). */
  const [healthCover, setHealthCover] = useState({ left: 0, right: 0 })
  // Framing an isolated item fits it beside the wizard and the Model Health
  // window, not under them.
  useEffect(() => {
    const wizard = makeSolid !== null || makeSolidSketches !== null ? fixWizardWidth : 0
    viewportApi.current?.setFramingInset?.(Math.max(wizard, healthCover.right), healthCover.left)
  }, [makeSolid, makeSolidSketches, fixWizardWidth, healthCover])
  const openMakeSolid = useCallback((scope: WizardScope, objectIds: bigint[] = []) => {
    setMakeSolidSketches(null)
    setMakeSolid((prev) => ({ scope, objectIds, nonce: (prev?.nonce ?? 0) + 1 }))
  }, [])
  const openMakeSolidSketches = useCallback((sketchIds: bigint[]) => {
    setMakeSolid(null)
    setMakeSolidSketches((prev) => ({ sketchIds, nonce: (prev?.nonce ?? 0) + 1 }))
  }, [])
  // The window is about the selection it opened on: a different one closes
  // it (and with it the overlay it drew).
  const sketchSelectionRef = useRef(selectedIds)
  useEffect(() => {
    if (sketchSelectionRef.current === selectedIds) return
    sketchSelectionRef.current = selectedIds
    setMakeSolidSketches(null)
  }, [selectedIds])
  /** Bumped on every request to open Model Health, to bring its window
   * forward (the window takes focus). */
  const [healthFocusNonce, setHealthFocusNonce] = useState(0)
  /** Pane visibility: Object Info */
  const [showObjectInfo, setShowObjectInfo] = useState(() => getTrayLayout().objectInfo)
  /** Debug Log panel visibility (default hidden — opt-in via Window menu only). */
  const [showDebugLog, setShowDebugLog] = useState(false)
  /** Library browser dialog visibility (Window ▸ Library, ⇧⌘L / bare ⇧L,
   * the tool rail's Library row, and the command palette's "Library" entry
   * all toggle/open this — see the `toggle-library`/`open-library`
   * menuActionRef cases). Not part of trayLayout — it's a modal, not a
   * docked pane. */
  const [showLibrary, setShowLibrary] = useState(false)
  /** The web Library dialog's side, asked for by `open-plugins`. A new `seq`
   * each time, so the dialog applies it once and reopens on Library. */
  const [librarySideRequest, setLibrarySideRequest] = useState<LibrarySideRequest>()
  /** View ▸ Axes / Grid / Guides visibility. Default all shown. */
  const [showAxes, setShowAxes] = useState(true)
  const [showGrid, setShowGrid] = useState(true)
  // Whole-model render mode (View ▸ X-ray / Wireframe): one value, so the
  // two are mutually exclusive. Per window, not saved in the file, not
  // persisted, so a new document starts Shaded.
  const [renderMode, setRenderMode] = useState<RenderMode>('shaded')
  const xrayOn = renderMode === 'xray'
  const wireframeOn = renderMode === 'wireframe'
  const toggleXray = useCallback(() => setRenderMode((m) => toggledRenderMode(m, 'xray')), [])
  const toggleWireframe = useCallback(() => setRenderMode((m) => toggledRenderMode(m, 'wireframe')), [])
  const [showGuides, setShowGuides] = useState(true)
  /** View ▸ Tangent Edges: thin lines on fillet rails and other tangent
   * joints. Default off; not captured by Scenes. */
  const [tangentEdgesVisible, setTangentEdgesVisible] = useState(false)
  /** Camera ▸ Parallel Projection checkbox state (docs/design/camera.md §1)
   * — a RENDER CACHE of the rig's own truth, mirroring showAxes/showGrid's
   * pattern but populated from Viewport's `onProjectionChange` callback
   * (mount + every `toggleProjection`) rather than toggled directly here. */
  const [parallelProjection, setParallelProjection] = useState(false)
  /** View ▸ Section Cut's check/enabled state — a RENDER CACHE of the
   * section manager's own truth, never toggled directly by this component.
   * Populated only by `handleSectionChanged` re-reading
   * `viewportApi.current?.getSectionState()` (D3, section-plane-polish);
   * unlike showAxes/showGrid/showGuides (which this component itself owns
   * and pushes DOWN into the viewport), the section's existence/active flag
   * is owned by the viewport's session-only SectionManager and pulled UP
   * here, so it can never independently drift from kernel/session truth. */
  const [sectionPlaneMenuState, setSectionPlaneMenuState] = useState<{ checked: boolean; exists: boolean }>({
    checked: false,
    exists: false,
  })
  /** Command palette visibility (⌘/ / Ctrl+/). */
  const [paletteOpen, setPaletteOpen] = useState(false)
  /** Query the palette opens with — '' everywhere except Help ▸ Search,
   *  which hands its typed text over (see MenuBar's onHelpSearch). */
  const [paletteSeed, setPaletteSeed] = useState('')
  const openPalette = useCallback((seed = '') => {
    setPaletteSeed(seed)
    setPaletteOpen(true)
  }, [])
  /** True while the user is pointer-dragging the camera (orbit/pan/dolly) —
   * fades the contextual dock out of the way. Fed by Viewport's
   * OrbitControls start/end events; never persisted. */
  const [cameraDragging, setCameraDragging] = useState(false)
  /** True while the cursor is aimed at a live sketch's extrudable region AND
   * nothing is selected ( hover-dock) — Viewport polls+throttles this
   * via SketchHoverGate and only calls back on a true/false transition. An
   * explicit selection's dock always wins; ContextualDock only consults this
   * when the derived context is 'empty'. */
  const [hoveringSketchRegion, setHoveringSketchRegion] = useState(false)
  /** Tag-path hide set: each entry is tagPathKey(path). Cleared on load/new. */
  const [hiddenTagPaths, setHiddenTagPaths] = useState<Set<string>>(new Set())
  /** Import report to display (null = no dialog). */
  const [importReport, setImportReport] = useState<ImportReport | null>(null)
  // Whether the report (and the busy overlay) belong to File ▸ Open of a
  // .skp — the document's own file, "Opening" — or to an import.
  const [reportOpened, setReportOpened] = useState(false)
  /** Result of a `.skp` write that could not hold everything exactly (a
   * Save / Save As / Export notice); null = none showing. */
  const [skpNotice, setSkpNotice] = useState<SkpLossNoticeData | null>(null)
  // Features from a newer Hew (future-proof-files D24, D25): the bar after
  // open, the leftover dialog, and the one-time warning when an edit first
  // drops data this build cannot update. All are per loaded document.
  const [newerBar, setNewerBar] = useState<NewerBar | null>(null)
  const [openNotes, setOpenNotes] = useState<LoadNotes>(NO_LOAD_NOTES)
  const [leftoverPrompt, setLeftoverPrompt] = useState<Leftover[] | null>(null)
  const newerCarriedRef = useRef(false)
  const newerWarnedRef = useRef(false)
  const newerWarnRef = useRef<(() => void) | null>(null)
  /** Why the last load refused — the live API's `open` reports it (a file
   *  from a newer Hew says which version it needs). */
  const lastLoadErrorRef = useRef<string | null>(null)
  /** Save As format dialog: the format pre-selected, plus the resolver of
   * the promise `promptSaveFormat` hands the Save As flow; null = closed. */
  const [saveFormatPrompt, setSaveFormatPrompt] = useState<{ initial: DocFormat } | null>(null)
  /** True while import_dae is running (blocks main thread). */
  const [isImporting, setIsImporting] = useState(false)
  /** How far a `.skp` open has come (the overlay's bar); null while an
   * import gives no progress. */
  const [openProgress, setOpenProgress] = useState<OpenProgress | null>(null)
  /** Display name of the file being imported (shown in the overlay). */
  const [importingName, setImportingName] = useState('')
  /** The busy card's line while a long edit runs (`runBusy`), else null. */
  const [busyNote, setBusyNote] = useState<string | null>(null)
  /** Show the busy card, let it paint, then run `work` — a long synchronous
   *  edit holds the main thread, so the card must be on screen first. */
  const busyRef = useRef(false)
  const runBusy = useCallback((message: string, work: () => void): boolean => {
    // One at a time, and no keys while the card paints: a second command or
    // an Undo in those frames would run against objects the first consumes.
    // A refused one is the caller's to tell (false).
    if (busyRef.current) return false
    busyRef.current = true
    // Keys pressed while the work freezes the main thread queue up and
    // fire once it returns, so the listener outlives the work and drops
    // every key stamped before the work ended.
    let endedAt = Infinity
    const swallow = (ev: KeyboardEvent) => {
      if (ev.timeStamp > endedAt) return
      ev.preventDefault()
      ev.stopImmediatePropagation()
    }
    window.addEventListener('keydown', swallow, true)
    flushSync(() => setBusyNote(message))
    void nextPaint().then(() => {
      try {
        work()
      } finally {
        endedAt = performance.now()
        window.setTimeout(() => window.removeEventListener('keydown', swallow, true), 100)
        busyRef.current = false
        setBusyNote(null)
      }
    })
    return true
  }, [])
  /**
   * Takes the guard of a pending open or import (`skpOpenStepsRef`): false
   * when another already holds it. While it is held every key is dropped, as
   * `runBusy` does (a key was aimed at the earlier document, and must reach
   * neither it nor the one about to replace it), including keys stamped
   * before the open ended. The returned function lets go and tells whoever
   * waited for the document (queued live-API frames, files handed over by the
   * shell). Pair it with a `finally`.
   */
  const holdOpen = useCallback((): (() => void) | null => {
    if (skpOpenStepsRef.current) return null
    skpOpenStepsRef.current = true
    setOpenHold(true)
    let endedAt = Infinity
    const swallow = (ev: KeyboardEvent) => {
      if (ev.timeStamp > endedAt) return
      ev.preventDefault()
      ev.stopImmediatePropagation()
    }
    window.addEventListener('keydown', swallow, true)
    let released = false
    return () => {
      if (released) return
      released = true
      endedAt = performance.now()
      window.setTimeout(() => window.removeEventListener('keydown', swallow, true), 100)
      skpOpenStepsRef.current = false
      setOpenHold(false)
      notifyBusy()
    }
  }, [])
  /** STL units-chooser modal: the picked file's name, or null when closed. */
  const [pendingStlImport, setPendingStlImport] = useState<{ name: string } | null>(null)
  /** Tape Measure "resize the model?" confirmation (design tool-parity §3,
   *  and group-session.md's scoped-rescale phase); null when closed. `scope`
   *  is the decision made HERE, in `handleRescaleArmed`, from the same
   *  `sessionStack` the confirm call below threads straight through — so the
   *  dialog's copy and the eventual `rescale_session`-vs-`rescale_document`
   *  call can never disagree. `null` = whole-model rescale. `scope.node` is
   *  the captured innermost frame's own identity (finding 5) — Ctrl/Cmd+Z
   *  and the native Edit>Undo both stay live while this dialog is up, so the
   *  session stack can change out from under it before Confirm; both
   *  `handleSessionChange` (any stack change while this is non-null) and the
   *  dialog's own onConfirm (a fresh re-read right before applying) use it to
   *  invalidate the pending arm rather than let the kernel rescale whatever
   *  frame is NOW innermost. */
  const [pendingRescaleConfirm, setPendingRescaleConfirm] = useState<{
    info: RescaleConfirmInfo
    scope: { label: string; isComponent: boolean; node: NodeRef } | null
  } | null>(null)
  /** Mirrors `pendingRescaleConfirm` for `handleSessionChange`'s call-time
   *  read — that callback has a stable (`[]`-deps) identity called from the
   *  viewport's own stable closures, so it can't read fresh render state
   *  directly; this ref is kept in lockstep by every `setPendingRescaleConfirm`
   *  call site (finding 5). */
  const pendingRescaleConfirmRef = useRef(pendingRescaleConfirm)
  pendingRescaleConfirmRef.current = pendingRescaleConfirm
  /** File ▸ Revert to Saved is waiting for its one confirmation. */
  const [revertPromptOpen, setRevertPromptOpen] = useState(false)
  /** A material delete pending confirmation (used on >0 faces/objects) —
   *  null once confirmed/cancelled, or when a delete of an UNUSED material
   *  never needed a modal at all (v1.1 assets lane). */
  const [pendingMaterialDelete, setPendingMaterialDelete] = useState<{
    id: bigint
    name: string
    usage: number
  } | null>(null)
  /** A component-definition delete pending confirmation (used by >0
   *  instances). */
  const [pendingComponentDelete, setPendingComponentDelete] = useState<{
    id: bigint
    name: string
    usage: number
  } | null>(null)
  /** Purge Unused's preview — what would be removed, shown before commit.
   *  null when no dialog is open (including the "nothing to purge" case,
   *  which never opens one — a toast alone is enough). */
  const [pendingPurgePreview, setPendingPurgePreview] = useState<{
    materialNames: string[]
    definitionNames: string[]
  } | null>(null)
  /** Recovery snapshot to offer at startup (null = no dialog). */
  const [recoveryPrompt, setRecoveryPrompt] = useState<RecoveryListing[] | null>(null)
  /** Welcome screen on a bare launch (startup-handoff effect decides). */
  const [welcomeOpen, setWelcomeOpen] = useState(false)
  /** True once any document has loaded — vetoes a late welcome-screen offer. */
  const documentLoadedRef = useRef(false)
  /** Mirror of welcomeOpen for the window-level key handlers (some have
   *  empty dep arrays, so they can't read the state directly). */
  const welcomeOpenRef = useRef(false)
  welcomeOpenRef.current = welcomeOpen
  /** The persisted "show welcome on startup" flag: the dialog's checkbox
   *  follows a change made here, in Settings or in another window. */
  const showWelcomeSetting = useViewSetting(getShowWelcome, subscribeShowWelcome)
  // The welcome screen's unit dropdown mirrors the units singleton; kept in
  // React state so the select re-renders, and re-synced from external
  // changes (the Settings surface) while the screen is up.
  const [welcomeUnit, setWelcomeUnit] = useState<LengthFormat>(getLengthUnit)
  useEffect(() => subscribeLengthUnit(setWelcomeUnit), [])
  /** Right-tray width (px), user-resizable via the drag handle; persisted. */
  const [trayWidth, setTrayWidth] = useState<number>(() => {
    const raw = window.localStorage.getItem(TRAY_WIDTH_KEY)
    const n = raw !== null ? Number(raw) : NaN
    return Number.isFinite(n) ? clampTrayWidth(n) : TRAY_WIDTH_DEFAULT
  })
  /** Icons-only tool rail (View ▸ Compact Tool Rail). Persisted like the
   *  tray width: read once at mount, so each open window keeps its own, and
   *  the last value set is what a new window or the next launch starts with
   *  (one localStorage origin serves every window). */
  const [railNarrow, setRailNarrow] = useState<boolean>(
    () => window.localStorage.getItem(RAIL_NARROW_KEY) === '1',
  )
  useEffect(() => {
    window.localStorage.setItem(RAIL_NARROW_KEY, railNarrow ? '1' : '0')
  }, [railNarrow])
  const toggleRailNarrow = useCallback(() => setRailNarrow((narrow) => !narrow), [])
  /** Tray hidden entirely (View ▸ Tray); persisted the same way as the rail
   *  above, and separately from its width so the width comes back
   *  unchanged. */
  const [trayCollapsed, setTrayCollapsed] = useState<boolean>(
    () => window.localStorage.getItem(TRAY_COLLAPSED_KEY) === '1',
  )
  useEffect(() => {
    window.localStorage.setItem(TRAY_COLLAPSED_KEY, trayCollapsed ? '1' : '0')
  }, [trayCollapsed])
  /** Contextual dock turned off (View ▸ Contextual Dock); persisted the
   *  same way as the rail and tray above. Everything on the dock also lives
   *  in the menus and palette, so hiding it takes nothing away. */
  const [dockHidden, setDockHidden] = useState<boolean>(
    () => window.localStorage.getItem(DOCK_HIDDEN_KEY) === '1',
  )
  useEffect(() => {
    window.localStorage.setItem(DOCK_HIDDEN_KEY, dockHidden ? '1' : '0')
  }, [dockHidden])
  const toggleDock = useCallback(() => setDockHidden((hidden) => !hidden), [])
  const trayCollapsedRef = useRef(trayCollapsed)
  trayCollapsedRef.current = trayCollapsed
  const trayRef = useRef<HTMLDivElement>(null)
  /** Whether the tray toggle that mounts next should take focus — true when
   *  the one it replaces (or anything else inside the hidden tray) had it. */
  const [trayToggleTakesFocus, setTrayToggleTakesFocus] = useState(false)
  const hideTray = useCallback(() => {
    if (trayCollapsedRef.current) return
    setTrayToggleTakesFocus(blurFocusWithin(trayRef.current))
    setTrayCollapsed(true)
  }, [])
  const showTray = useCallback(() => {
    if (!trayCollapsedRef.current) return
    const active = document.activeElement
    setTrayToggleTakesFocus(active instanceof HTMLElement && active.getAttribute('data-tray-show-tab') === 'true')
    setTrayCollapsed(false)
  }, [])
  const toggleTray = useCallback(() => {
    if (trayCollapsedRef.current) showTray()
    else hideTray()
  }, [hideTray, showTray])
  /** Every section shortcut and menu item goes through here. With the tray
   *  hidden, asking for a section brings the tray back with that section
   *  open, rather than flipping it unseen. Deliberately not an effect on the
   *  showX flags: those sync live across windows (settings/trayLayout.ts),
   *  while whether the tray is shown is each window's own.
   *  `title` names the TraySection, so a field focused inside it can commit
   *  before the section closes (see blurFocusWithin). */
  const toggleSection = useCallback((setShown: (update: (shown: boolean) => boolean) => void, title: string) => {
    if (trayCollapsedRef.current) {
      showTray()
      setShown(() => true)
    } else {
      blurFocusWithin(trayRef.current?.querySelector(`[data-tray-section-body="${CSS.escape(title)}"]`) ?? null)
      setShown((shown) => !shown)
    }
  }, [showTray])
  /** Open document windows (Tauri multi-window only) — the Window menu's
   *  tail of focus-this-window entries. Populated by `list_windows` at
   *  mount and kept fresh by the shell's `window-list` broadcast (window
   *  create/destroy/focus/title-change). Always empty on the web build
   *  (single window, no shell to ask) and on macOS Tauri, where the native
   *  menu renders its own tail directly — this only feeds the in-app
   *  MenuBar (Windows/Linux). */
  const [windowList, setWindowList] = useState<{ label: string; title: string; focused: boolean }[]>([])

  /** Imperative handle into the viewport (e.g. running a boolean). */
  const viewportApi = useRef<ViewportApi | null>(null)

  /** The in-context entries, always current: `activeContext` above is the
   *  render copy. Every change goes through `setActiveContext`, which keeps
   *  this and the Scene's mirror (`Scene.set_ui_context`) in step in the
   *  same synchronous call — so a bus-driven entry (`hew.view.enter`) whose
   *  session opens and fallback push both land in one call stack reports
   *  them in ONE `context_changed`, not a stack event now and a fallback
   *  event a render later. */
  const activeContextRef = useRef<NodeRef[]>([])
  const setActiveContext = useCallback((next: NodeRef[] | ((prev: NodeRef[]) => NodeRef[])) => {
    const value = typeof next === 'function' ? next(activeContextRef.current) : next
    activeContextRef.current = value
    setActiveContextState(value)
    sceneRef.current?.set_ui_context(uiContextJson(value))
  }, [])
  // Bytes of a fresh blank scene, captured once after kernel load, used for New.
  const blankBytesRef = useRef<Uint8Array | null>(null)
  // Stable file host instance.
  const fileHostRef = useRef(makeFileHost())
  // The path the native save panel picked for the export under way, which
  // the export writes to instead of asking again (`writeExport`); the last
  // format exported, which the next Export opens on.
  const exportTargetRef = useRef<string | null>(null)
  const lastExportFormatRef = useRef<PanelExportFormat>('glb')
  const printHostRef = useRef(makePrintHost())
  // Test-only recording print host (harness.ts `setPrintRecorder`).
  const printRecorderRef = useRef<PrintRecorder | null>(null)
  // Resolver for the in-flight StlUnitsDialog promise (see promptStlUnits);
  // null when no chooser is open.
  const stlUnitsResolveRef = useRef<((unitScale: number | null) => void) | null>(null)
  // Guards openDocument/importDocument against re-entry: a second gesture
  // started while the first is mid-flight (e.g. Ctrl+K ▸ "import" ▸ Enter
  // behind the units modal) would otherwise orphan the first, hanging it
  // forever. Shared between both entry points — they converge on the same
  // post-pick import steps (runImportPick) and must not race each other. A
  // ref (not state) so the guard is synchronous, before the first await.
  const openInFlightRef = useRef(false)
  // Every write path checks skpOpenStepsRef: saveToRef, saveAsDocument (before
  // its dialog and again after it answers), the live `save` op, the autosave
  // tick, and, for a save frame the Scene would serve itself (the socket's or
  // a plugin's), `LiveBridgeDeps.isOpeningDocument`. A half-built document is
  // never written.
  // The one-time `.skp` loss notice has been shown for the current document
  // (reset on every document load — Open / New — never on save).
  const skpNoticeShownRef = useRef(false)
  // The SketchUp version of this document's last SketchUp export; the next
  // Export opens its Version list there. Cleared by every New and Open, so a
  // newly opened file starts at its own version.
  const lastSkpExportVersionRef = useRef<SkpVersionFormat | null>(null)
  // Resolver for the Save As format dialog's promise (see promptSaveFormat).
  const saveFormatResolveRef = useRef<((answer: SaveFormatAnswer | null) => void) | null>(null)
  // `.skp` source persistence for crash recovery: the source (100+ MB) is
  // written to the recovery store only when it changes, tracked by a
  // generation counter bumped wherever `Scene` replaces it (a load clears it,
  // open_skp / save_skp set it, adoptSnapshot restores it).
  const skpSourceGenRef = useRef(0)
  const persistedSourceGenRef = useRef(-1)
  // Starts true: a crashed or dismissed earlier session may have left a
  // source beside this window's recovery slot, and a document without one
  // must clear it on its first autosave rather than inherit it.
  const sourceOnDiskRef = useRef(true)
  // Mirror of docSession kept up-to-date so callbacks can read current state
  // without capturing stale closures or causing impure updater functions.
  const docSessionRef = useRef<DocSessionState>(INITIAL_SESSION)
  /** The session of a document just loaded in place, on screen before this
   *  returns. The scene is replaced synchronously, so the refs and handlers a
   *  Save reads (keyboard, menus, live API, autosave) must name the new
   *  document before anything else can run: a Save pressed during the load is
   *  already waiting, and would write the new document over the old file.
   *  Every load that replaces the document commits through here. */
  const commitLoadedSession = useCallback((next: DocSessionState): void => {
    flushSync(() => setDocSession(next))
  }, [])
  // The desktop shell's recents list, for the in-app Open Recent menu.
  const [recentFiles, setRecentFiles] = useState<string[]>([])
  const recentsReadRef = useRef(0)
  /** Reads the list. Only the answer to the latest read is shown: an earlier
   *  one, asked before a file was added, can come back after it. */
  const refreshRecents = useCallback(async (): Promise<void> => {
    try {
      const { invoke } = await import('@tauri-apps/api/core')
      const read = ++recentsReadRef.current
      const list = await invoke<string[]>('get_recents')
      if (read === recentsReadRef.current) setRecentFiles(list)
    } catch { /* ignore */ }
  }, [])
  /** Adds `path` to the shell's recents, then reads the list back: the read a
   *  session change starts can reach the shell before the add does. */
  const pushRecent = useCallback((path: string): void => {
    import('@tauri-apps/api/core')
      .then(async ({ invoke }) => {
        await invoke('push_recent', { path })
        await refreshRecents()
      })
      .catch(() => { /* ignore */ })
  }, [refreshRecents])
  // When true, handleDocumentChanged suppresses the dirty-marking setState
  // (used during programmatic loads so the post-load afterOpen wins).
  const suppressDirtyRef = useRef(false)
  // saveDocument/saveAsDocument are defined much further down (they close
  // over docSession.currentRef); declared here (initial no-op, kept current
  // by an effect beside their real definitions) so confirmDiscard and the
  // unsaved-changes dialog's Save button — both defined earlier — can
  // trigger "the current save flow" without a forward reference.
  const saveDocumentRef = useRef<() => Promise<boolean>>(async () => false)
  const saveAsDocumentRef = useRef<() => Promise<boolean>>(async () => false)
  // The Library item this window is editing in place, when it is (Library ▸
  // Edit, or on the desktop any open of a file inside the Library folder):
  // Save then writes the item through the Library, restamping its prints,
  // instead of an ordinary file save. `ref` is the document's own file ref;
  // a binding whose ref is no longer the current one (New, an import, Save
  // As) is stale and ignored. Mirrored in state for the window title.
  // `dir` is the Library folder the item's file was opened from (desktop).
  // `elsewhere`: the last save found another Library folder chosen and wrote
  // the file the item was opened from.
  type LibraryEditBinding = { fileName: string; id: string; name: string; ref: FileRef; dir?: string | null; elsewhere?: boolean }
  const libraryEditRef = useRef<LibraryEditBinding | null>(null)
  // `bindLibraryItemForPath`, defined below the open paths that call it.
  const bindLibraryItemRef = useRef<(path: string, bytes: Uint8Array, ref: FileRef, announce: boolean) => Promise<void>>(async () => {})
  // Counts document loads, so an answer that lands after another load is dropped.
  const loadSeqRef = useRef(0)
  const [libraryEdit, setLibraryEditState] = useState<LibraryEditBinding | null>(null)
  // Desktop: tell the shell which item this window edits, so a source update skips it.
  useLibraryEditRegistration(isTauri && libraryEdit !== null && libraryEdit.elsewhere !== true ? libraryEdit.fileName : null)
  // Web: releases the Web Lock that keeps a second tab off the same item.
  const libraryEditLockRef = useRef<(() => void) | null>(null)
  // Web: this tab was opened by Library ▸ Edit (`?libraryEdit=`), so it must
  // not offer another window's crash snapshot or the welcome screen over the item.
  const libraryEditBootingRef = useRef(!isTauri && typeof location !== 'undefined' && new URLSearchParams(location.search).has('libraryEdit'))
  // Web: this tab was opened by a listed site's "Open in Hew" (`?handoff=1`).
  // True from the first render until the handoff ends, so the crash-recovery
  // offer and the welcome screen stay away (like `libraryEditBootingRef`).
  const siteHandoffBootingRef = useRef(siteHandoffRequested())
  // The file the site sent, while its confirmation is up.
  const [siteHandoffPrompt, setSiteHandoffPrompt] = useState<SiteHandoffFile | null>(null)
  // The item this window edits is gone from the Library: the question waiting
  // on an answer (true = save it back as an item, false = leave it).
  const [libraryItemGone, setLibraryItemGone] = useState<{ name: string; resolve: (saveBack: boolean) => void } | null>(null)
  const libraryItemGoneName = libraryItemGone?.name ?? ''
  const setLibraryEdit = useCallback((v: LibraryEditBinding | null) => {
    libraryEditRef.current = v
    setLibraryEditState(v)
    if (v === null) {
      libraryEditLockRef.current?.()
      libraryEditLockRef.current = null
    }
  }, [])
  // The item's name in the Library right now, re-read at the moment of use
  // (it may have been renamed since this window opened); the name the
  // window loaded when the Library cannot be read.
  const currentLibraryItemName = useCallback(async (binding: LibraryEditBinding): Promise<string> => {
    try {
      const bytes = await libraryStore().read(binding.fileName)
      const summary = await readItemSummary(bytes)
      const item = buildLibraryItem({ fileName: binding.fileName, size: bytes.length, mtimeMs: 0 }, summary, '')
      // Another Library folder may hold another item under this name.
      return item.meta.id === binding.id ? item.displayName : binding.name
    } catch {
      return binding.name
    }
  }, [])
  // Keep the window title on that name: when the window is looked at again,
  // and whenever the Library changes.
  useEffect(() => {
    if (libraryEdit === null) return
    const binding = libraryEdit
    let cancelled = false
    const refresh = () => {
      void currentLibraryItemName(binding).then((name) => {
        if (cancelled || libraryEditRef.current !== binding || name === binding.name) return
        setLibraryEdit({ ...binding, name })
      })
    }
    refresh()
    window.addEventListener('focus', refresh)
    const unsubscribe = libraryStore().subscribe(refresh)
    return () => {
      cancelled = true
      window.removeEventListener('focus', refresh)
      unsubscribe()
    }
  }, [libraryEdit, currentLibraryItemName, setLibraryEdit])
  // Save to Library's thumbnail pass is defined far below the save path.
  const renderAndWriteThumbnailRef = useRef<(toastId: number, name: string, bytes: Uint8Array, updated?: boolean) => void>(() => {})
  // Stable recovery-store instance (autosave / crash recovery). Made once:
  // every web store answers presence pings for this tab, so a spare one would
  // hide this tab's own snapshot from the recovery offer after a reload.
  const [recoveryStore] = useState(makeRecoveryStore)
  const recoveryStoreRef = useRef(recoveryStore)
  // pushUnionHidden is defined further down (it depends on `state`); reach it
  // through a ref (kept current beside its definition) like reconcileRef /
  // applyLoadedBytesRef, so applyLoadedBytes and importDocument — both defined
  // earlier — can push freshly-seeded hidden state without a stale closure.
  const pushUnionHiddenRef = useRef<(nextHiddenKeys: Set<string>, nextHiddenTagPaths: Set<string>) => void>(() => {})
  // Re-seeds the session's hidden-tag set from the document's tag registry
  // and re-pushes the visibility union. Undo/redo can change the registry
  // (delete tag restores/removes hidden flags with it), so handleUndo/
  // handleRedo — defined before the seeding helpers — reach the latest
  // closure through this ref, same pattern as pushUnionHiddenRef.
  const resyncTagVisibilityRef = useRef<() => void>(() => {})
  // Same forward-reference pattern for `reconcileVisibility` (the cheap,
  // change-detecting variant) — the live bridge and the test harness install
  // once on mount and reach the latest closure through it.
  const reconcileVisibilityRef = useRef<() => void>(() => {})
  // Latest tag handlers for the test harness — it installs once on mount
  // (before these are defined further down), so it reaches them through
  // refs, the same pattern as reconcileRef/applyLoadedBytesRef.
  const toggleTagPathRef = useRef<(path: string[]) => void>(() => {})
  const deleteTagRef = useRef<(path: string[]) => void>(() => {})
  // True when a mutation has occurred since the last successful autosave tick
  // (or since the last explicit Save, which also resets it). Avoids redundant
  // writes when the document hasn't changed between ticks.
  const dirtySinceAutosaveRef = useRef(false)
  // Moves on every document change (`armAutosaveTick`) and load. Unlike undo
  // depth, this never returns to an earlier value after undo.
  const documentGenerationRef = useRef(0)
  const documentIdentityRef = useRef(0)
  // The autosave write currently in flight (never rejects), or null before
  // the first write. clearRecoverySnapshot awaits it so a discard's clear
  // can't interleave with a write of the very snapshot being discarded.
  const autosaveWriteRef = useRef<Promise<void> | null>(null)
  // The re-homing of a just-recovered snapshot (never rejects). Autosave
  // writes and clears wait for it, so it can neither overwrite a newer
  // snapshot nor bring back a cleared one.
  const recoveryAdoptRef = useRef<Promise<void>>(Promise.resolve())
  // Reports whether an autosave stored its recovery copy; defined beside
  // the toasts and reached through a ref like `newerWarnRef`.
  const recoveryWriteReportRef = useRef<(stored: boolean) => void>(() => {})
  // The pending autosave `setTimeout` handle, or null while disarmed. Used
  // to be an unconditional `setInterval` running for the component's whole
  // lifetime, polling every 12s forever even on a clean, unedited document
  // (Lane F, "Render loop on demand" — the same idle-cost concern the render
  // loop had, applied to this timer). Now armed only by `armAutosaveTick`
  // (called wherever a mutation used to set `dirtySinceAutosaveRef.current =
  // true` directly) and disarmed the moment there's nothing left to do: a
  // successful write, an explicit Save/discard (`clearRecoverySnapshot`), or
  // a tick that finds the document already clean.
  const autosaveTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null)
  // Indirection for `armAutosaveTick` to reach the tick body defined by the
  // autosave effect below — same forward-reference-via-ref pattern as
  // `resyncTagVisibilityRef` above, needed because `armAutosaveTick` must be
  // callable from callbacks declared earlier in the component than that
  // effect.
  const runAutosaveTickRef = useRef<() => void>(() => {})
  /** Schedules the next autosave tick without reporting a change: what a
   *  tick that could not write uses to try again. */
  const scheduleAutosaveTick = useCallback((): void => {
    dirtySinceAutosaveRef.current = true
    if (autosaveTimerRef.current === null) {
      autosaveTimerRef.current = setTimeout(() => {
        autosaveTimerRef.current = null
        runAutosaveTickRef.current()
      }, AUTOSAVE_INTERVAL_MS)
    }
  }, [])
  /** The document changed: moves the change generation (a save in flight no
   *  longer matches the document) and schedules an autosave. */
  const armAutosaveTick = useCallback((): void => {
    documentGenerationRef.current += 1
    scheduleAutosaveTick()
  }, [scheduleAutosaveTick])
  // Resolved once this window's menu-open-path listener is registered (or
  // registration failed) — the startup-handoff effect awaits it before
  // telling the shell this webview is ready for live open delivery. Created
  // during render so the promise exists before any effect runs.
  const openListenerReadyRef = useRef<{ promise: Promise<void>; resolve: () => void } | null>(null)
  if (openListenerReadyRef.current === null) {
    let resolve!: () => void
    const promise = new Promise<void>((r) => { resolve = r })
    openListenerReadyRef.current = { promise, resolve }
  }

  // Install console capture on mount, restore on unmount.
  useEffect(() => {
    installConsoleCapture()
    return () => {
      restoreConsoleCapture()
    }
  }, [])

  useEffect(() => {
    loadKernel()
      .then((kernel) => {
        const kernelVersion = kernel.version()
        const scene = kernel.newScene()
        sceneRef.current = scene
        // Snapshot blank scene bytes for "New" resets.
        blankBytesRef.current = new Uint8Array(scene.save())
        setState({ kernelVersion, scene })
        LogStore.log.info('app', `Kernel loaded — version ${kernelVersion}`)
      })
      .catch((err: unknown) => {
        const msg = String(err)
        setError(msg)
        LogStore.log.error('app', `Kernel load failed: ${msg}`)
      })
  }, [])

  // ---------------------------------------------------------------- Debug Mode
  // Apply the GLOBAL half of Debug Mode's effects (file logging + input
  // recording + torture mode on the CURRENT scene) once on mount and on every
  // subsequent toggle. The PER-SCENE half — a freshly-created Scene (New/Open)
  // inheriting the current mode — is covered by wasm/loader.ts's newScene().
  useEffect(() => {
    const apply = (on: boolean): void => {
      diagnosticLog.setFileLogging(on)
      if (on) {
        inputRecorder.start()
      } else {
        inputRecorder.stop()
      }
      sceneRef.current?.set_torture_mode(on)
    }
    apply(getDebugMode())
    return subscribeDebugMode(apply)
  }, [])

  // View ▸ Scenes ▸ Scene Transitions checkmark (docs/design/scenes.md §5 —
  // a SPEC.md deviation: the design put this in Settings, but it lives in
  // the View menu at a fixed 600ms instead, same posture as `showDebugMode`
  // above). `useScenesController` reads the singleton directly for the tween
  // duration; this is only the menu/palette checkmark's own render cache.
  const measurementsPosition = useViewSetting(getMeasurementsPosition, subscribeMeasurementsPosition)
  const copiesLinked = useViewSetting(getCopiesLinked, subscribeCopiesLinked)
  /** View ▸ Part Axes: an app-wide setting kept in localStorage and synced across windows (settings/view.ts). */
  const showPartAxes = useViewSetting(getShowPartAxes, subscribeShowPartAxes)
  /** View ▸ Hide Rest of Model: an app-wide setting, synced across windows (settings/view.ts). */
  const hideRestOfModel = useViewSetting(getHideRestOfModel, subscribeHideRestOfModel)
  /** View ▸ Realistic Materials, resolved: the stored choice, or what suits this GPU. */
  const realisticMaterials = resolveRealisticMaterials(
    useViewSetting(getRealisticMaterials, subscribeRealisticMaterials),
    sessionRenderProfile().software,
  )
  const [sceneTransitionsOn, setSceneTransitionsOn] = useState(() => getSceneTransitions())
  useEffect(() => subscribeSceneTransitions(setSceneTransitionsOn), [])

  // ---------------------------------------------------------------- tray layout persistence
  // Write the four section flags back to the singleton whenever any of them
  // changes (also fires once on mount, writing the just-restored values —
  // harmless). The subscription mirrors the other settings singletons and
  // covers cross-window/tab changes; for locally-originated changes it echoes
  // the values React already has, so the setState calls bail out.
  useEffect(() => {
    setTrayLayout({
      modelInfo: showModelInfo,
      objectInfo: showObjectInfo,
      materials: showMaterials,
      components: showComponents,
      tags: showTags,
      scenes: showScenes,
      changes: showChanges,
    })
  }, [showModelInfo, showObjectInfo, showMaterials, showComponents, showTags, showScenes, showChanges])
  useEffect(() => {
    return subscribeTrayLayout((layout) => {
      setShowModelInfo(layout.modelInfo)
      setShowObjectInfo(layout.objectInfo)
      setShowMaterials(layout.materials)
      setShowComponents(layout.components)
      setShowTags(layout.tags)
      setShowScenes(layout.scenes)
      setShowChanges(layout.changes)
    })
  }, [])

  // Keep the ref in sync so side-effect callbacks can read current session state.
  // A layout effect, so it is current by the time the new session is on screen:
  // a key pressed in the window before a passive effect runs would otherwise act
  // on the previous document (a Save writing over its file).
  useLayoutEffect(() => {
    docSessionRef.current = docSession
  }, [docSession])

  // Pushes the viewport's current camera view into the document (docs/
  // design/camera.md §5) immediately before a `scene.save()` call, so the
  // saved bytes carry "what you were looking at when you last saved" —
  // session view state, NOT undoable (Document::set_camera_state's own
  // doc). A no-op if the viewport hasn't mounted yet (nothing to read).
  const pushCameraStateToScene = useCallback((scene: Scene) => {
    const state = viewportApi.current?.getCameraState()
    if (state === undefined) return
    scene.set_camera_state(
      state.projection,
      state.fovDeg,
      state.parallelHeight,
      new Float64Array(state.eye),
      new Float64Array(state.target),
      new Float64Array(state.up),
    )
  }, [])

  // ---------------------------------------------------------------- autosave
  // Snapshot the scene to the RecoveryStore so a crash or forced quit
  // doesn't lose work. Only writes when the document is dirty AND has
  // mutated since the last successful write (avoids redundant IO on an idle,
  // already-autosaved document) — armed on the first dirty mutation
  // (`armAutosaveTick`) and disarmed the instant there's nothing left to do,
  // rather than polling on a fixed interval for the component's whole
  // lifetime.
  const runAutosaveTick = useCallback((): void => {
    const scene = sceneRef.current
    const session = docSessionRef.current
    if (scene === null || !session.dirty || !dirtySinceAutosaveRef.current) return
    // A plugin command holds the document: snapshot it once the command
    // has ended (or been cancelled), not halfway through.
    if (scene.busy()) {
      scheduleAutosaveTick()
      return
    }
    // A `.skp` open is building the document between paints: the same hold,
    // and the same wait for its end.
    if (skpOpenStepsRef.current) {
      scheduleAutosaveTick()
      return
    }
    // `Scene.save()` is transparent to an open explode session (it
    // serializes as-if-closed), so autosave needs no special-casing here.
    // Crash-recovered documents should reopen at the last view too —
    // same posture as an explicit Save (docs/design/camera.md §5).
    pushCameraStateToScene(scene)
    const bytes = new Uint8Array(scene.save())
    const generationAtWrite = documentGenerationRef.current
    const meta: RecoveryMeta = {
      version: 1,
      name: session.currentRef?.name ?? session.importedName ?? 'Untitled',
      path: typeof session.currentRef?.handle === 'string' ? session.currentRef.handle : null,
      format: session.currentRef?.format ?? 'hew',
      savedAt: Date.now(),
    }
    // The `.skp` source rides beside the snapshot, but only when it CHANGED
    // (after an open or a save) — never rewritten per tick (100+ MB). Read
    // here, before the async write, so the generation matches the bytes.
    const sourceGen = skpSourceGenRef.current
    let sourceToWrite: { source: Uint8Array | null } | null = null
    if (sourceGen !== persistedSourceGenRef.current) {
      const source = scene.skp_source() ?? null
      // Nothing stored and nothing to store (a plain .hew document): just
      // record the generation as handled.
      sourceToWrite = source === null && !sourceOnDiskRef.current ? null : { source }
      if (sourceToWrite === null) persistedSourceGenRef.current = sourceGen
    }
    // Keep the in-flight write observable so clearRecoverySnapshot can
    // wait it out — the shell does not order recovery_write against
    // recovery_clear, so a clear overlapping a write can leave the
    // snapshot (or half of it) on disk. The stored promise never rejects.
    // Source first, snapshot second: a crash between the two leaves a stale
    // source beside an older snapshot (still a valid base), never a new
    // snapshot with no source where one is due (an unbound document whose
    // source will not store is the exception, below).
    const identityAtWrite = documentIdentityRef.current
    const write = (async () => {
      await recoveryAdoptRef.current
      let sourceFailure: { error: unknown } | null = null
      if (sourceToWrite !== null) {
        try {
          await recoveryStoreRef.current.writeSource(sourceToWrite.source)
          persistedSourceGenRef.current = sourceGen
          sourceOnDiskRef.current = sourceToWrite.source !== null
        } catch (error) {
          // A snapshot bound to a file must not lose its source: saving it
          // would write over that file with less than it holds. An unbound
          // one is still worth storing without it.
          if (meta.path !== null) throw error
          sourceFailure = { error }
        }
      }
      if (sourceFailure === null) await recoveryStoreRef.current.write(bytes, meta)
      else {
        // The older source goes only as the newer snapshot arrives: if that
        // will not store either, the older copy keeps its base.
        await recoveryStoreRef.current.write(bytes, meta, { dropSource: true })
        sourceOnDiskRef.current = false
        throw sourceFailure.error
      }
    })().then(() => {
      // An earlier write finishing late says nothing about the newer edits.
      if (autosaveWriteRef.current === write) recoveryWriteReportRef.current(true)
      // Only mark clean while this write is still the latest — a stale
      // disarm could suppress the re-write that follows a superseding
      // edit-plus-clear interleave.
      // Nor may a write whose snapshot predates a save's new file binding
      // (which moves the source generation).
      if (
        autosaveWriteRef.current === write &&
        documentGenerationRef.current === generationAtWrite &&
        skpSourceGenRef.current === sourceGen
      ) dirtySinceAutosaveRef.current = false
    }).catch((error: unknown) => {
      LogStore.log.warn('app', `Autosave failed: ${error instanceof Error ? error.message : String(error)}`)
      if (documentIdentityRef.current === identityAtWrite) recoveryWriteReportRef.current(false)
      // Re-arm so the next tick retries instead of going permanently silent
      // (a one-shot timer has to re-schedule itself).
      scheduleAutosaveTick()
    })
    autosaveWriteRef.current = write
  }, [pushCameraStateToScene, scheduleAutosaveTick])
  useEffect(() => {
    runAutosaveTickRef.current = runAutosaveTick
  }, [runAutosaveTick])
  // Clear any pending autosave timer on unmount — nothing left to arm it
  // again once the component is gone.
  useEffect(() => () => {
    if (autosaveTimerRef.current !== null) {
      clearTimeout(autosaveTimerRef.current)
      autosaveTimerRef.current = null
    }
  }, [])

  // ---------------------------------------------------------------- save-state indicator tick
  // The "Edited/Saved <relative time>" text in TitleBar/MenuBar needs to
  // advance even when nothing else changes (e.g. sitting idle after an edit,
  // "Edited just now" should become "Edited 2 minutes ago"). Used to be a
  // flat 30s `setInterval` for the App's whole lifetime — re-rendering this
  // (large) component every 30s forever, including on a blank document with
  // no label to show at all. Instead, tick only while there's a reference
  // point to report from (`lastEditAt` while dirty, `lastSavedAt` while
  // clean — exactly `saveStateLabel`'s own two cases; docs/design/
  // v1.1-cycle.md Lane F applies the same on-demand principle to this timer
  // as to the render loop), and schedule exactly one `setTimeout` at the
  // next moment the text would actually change (`nextRelativeTimeBoundary`)
  // rather than polling on a fixed cadence. Re-armed whenever the reference
  // point itself changes (a fresh edit, a save); goes idle entirely once the
  // label settles on a fixed date string past 24h.
  useEffect(() => {
    const refMs = docSession.dirty ? docSession.lastEditAt : docSession.lastSavedAt
    if (refMs === null) return
    let timer: ReturnType<typeof setTimeout> | null = null
    const scheduleNext = () => {
      const boundary = nextRelativeTimeBoundary(refMs, Date.now())
      if (boundary === null) return
      timer = setTimeout(() => {
        setNowTick(Date.now())
        scheduleNext()
      }, Math.max(0, boundary - Date.now()))
    }
    scheduleNext()
    return () => {
      if (timer !== null) clearTimeout(timer)
    }
  }, [docSession.dirty, docSession.lastEditAt, docSession.lastSavedAt])

  // (The startup recovery check lives in the startup-handoff effect below —
  // it must run strictly AFTER any pending file-association open or recovery
  // handoff has been consumed, or the dialog races the open and can appear
  // over, then replace, a document the user explicitly double-clicked.)

  // The Library item this window is editing, while its binding is current.
  const libraryEditingName = libraryEdit !== null && libraryEdit.ref === docSession.currentRef ? libraryEdit.name : undefined
  const shownDocumentName = libraryEditingName !== undefined ? libraryItemTitle(libraryEditingName) : documentName(docSession)

  // Update document.title whenever session state changes. Under Tauri, also
  // push the title to the shell via `set_window_title` — the in-app MenuBar
  // no longer renders a title for the native case, so the title now lives
  // solely in the OS title bar. `set_window_title` (rather than a bare
  // window.setTitle) also refreshes the shell's open-window list/menu, so
  // the Window-menu entry for this window tracks its document name and
  // dirty mark live.
  useEffect(() => {
    const title = deriveTitle(docSession, libraryEditingName)
    document.title = title
    if (isTauri) {
      // A preview build says so in the native window title too (English, like
      // the rest of the Preview surfaces): the one cue a native title bar can
      // carry. The web tab keeps the plain title; its menu bar has the mark.
      const windowTitle = previewBuild ? `${title} · ${PREVIEW_TAG}` : title
      import('@tauri-apps/api/core').then(({ invoke }) => {
        invoke('set_window_title', { title: windowTitle }).catch(() => { /* ignore */ })
      }).catch(() => { /* ignore */ })
    }
  }, [docSession, libraryEditingName, activeI18n.locale])
  // Tell the shell which file this window has open (`DocumentPaths` in
  // main.rs) so opening the same path again focuses this window instead of
  // minting a second one. A Tauri FileRef handle is the absolute path; a
  // web handle (or an untitled/imported document) reports nothing.
  //
  // The mount-time run (currentRef still null) reports NOTHING: a window
  // minted for a queued open already holds a claim on its path in the
  // shell (`take_pending_window_open` moved it into the registry), and a
  // `null` here would erase that claim in the very window it protects.
  // Only a real transition to/from a path is reported.
  const lastReportedPathRef = useRef<string | null | undefined>(undefined)
  // Claims taken by opens in flight, oldest first (see openPathInPlace).
  const claimsRef = useRef<{ path: string; replaced: string | null }[]>([])
  useEffect(() => {
    if (!isTauri) return
    const handle = docSession.currentRef?.handle
    const path = typeof handle === 'string' ? handle : null
    if (lastReportedPathRef.current === undefined && path === null) {
      lastReportedPathRef.current = null
      return
    }
    if (lastReportedPathRef.current === path) return
    lastReportedPathRef.current = path
    import('@tauri-apps/api/core').then(({ invoke }) => {
      invoke('set_document_path', { path }).catch(() => { /* older shell — ignore */ })
    }).catch(() => { /* ignore */ })
  }, [docSession.currentRef])

  // Tell the shell whether this document has unsaved changes — the live
  // API's `hew.meta.documents` `dirty`, which only this window can know.
  useEffect(() => {
    if (!isTauri) return
    import('@tauri-apps/api/core').then(({ invoke }) => {
      invoke('set_document_dirty', { dirty: docSession.dirty }).catch(() => { /* older shell — ignore */ })
    }).catch(() => { /* ignore */ })
  }, [docSession.dirty])

  // Tell the shell this document's persistent id (`document_id`, minted
  // by the first save) — the live API's `hew.meta.documents`
  // `document_id`. A save awaits it once the file has landed, before the
  // save reports success, so a client that saves and then lists documents
  // sees the id; it is also re-read after every session change (open,
  // New, close) and right after a copy or a phone share mints one. Only a
  // change is reported.
  const lastReportedDocumentIdRef = useRef<string | null | undefined>(undefined)
  const reportDocumentId = useCallback(async (): Promise<void> => {
    if (!isTauri) return
    const scene = sceneRef.current
    if (scene === null) return
    const id = scene.document_id() ?? null
    if (lastReportedDocumentIdRef.current === id) return
    lastReportedDocumentIdRef.current = id
    try {
      const { invoke } = await import('@tauri-apps/api/core')
      await invoke('set_document_id', { id })
    } catch { /* older shell — ignore */ }
  }, [])
  useEffect(() => {
    void reportDocumentId()
  }, [docSession, reportDocumentId])

  // Warn before unload when there are unsaved changes. (The "also clear
  // the recovery snapshot on a CLEAN unload" half of this lives further
  // down, right after `clearRecoverySnapshot` is defined — referencing it
  // here would be a TDZ error, since this effect runs before that `const`
  // is reached during render.)
  useEffect(() => {
    const handler = (e: BeforeUnloadEvent) => {
      if (docSession.dirty) {
        e.preventDefault()
        // Legacy support
        e.returnValue = ''
      }
    }
    window.addEventListener('beforeunload', handler)
    return () => window.removeEventListener('beforeunload', handler)
  }, [docSession.dirty])

  const handleStatusChange = useCallback((name: string) => {
    // LibraryPlaceTool (viewport-level one-shot, armed imperatively via
    // armLibraryPlacement rather than the rail's switchToolRef path) reports
    // its real internal name here on every pointer move — 'LibraryPlace' is
    // not a `ToolName` and would otherwise leak into the status bar
    // literally. The "Inserting <name>…" pill already names what's
    // happening; the tool-name label falls back to Select, matching the
    // rail's own `activeTool` state, which armLibraryPlacement never changes.
    // oxlint-disable-next-line lingui/no-unlocalized-strings -- ToolName identifiers
    setToolName(name === 'LibraryPlace' || name === 'PlaceImage' ? 'Select' : name)
  }, [])

  const handleMeasurement = useCallback<OnMeasurement>((text, opts) => {
    setMeasurement(text)
    setMeasurementFrozen(opts?.frozen === true)
    setMeasurementBlocked(opts?.blocked)
  }, [])

  const handleInferenceChange = useCallback((info: InferenceInfo | null) => {
    setInferenceInfo(info)
  }, [])

  // Objects already told their Smooth surface is off (once per object).
  const smoothDenseWarnedRef = useRef(new Set<bigint>())

  const handleSceneChange = useCallback((wtMap: Map<bigint, boolean>, touchedObjectIds?: readonly bigint[]) => {
    setWatertightMap(new Map(wtMap))
    // A committed edit that names the objects it touched: say so once if one
    // of them is smoothed and its surface can no longer be drawn. Only the
    // touched objects are read, never the whole document.
    const scene = sceneRef.current
    if (scene !== null) {
      // On a dense model the kernel may have let the oldest undo steps go
      // to stay under its memory budget: say so once in the status bar.
      const kept = takeHistoryTrim(scene)
      if (kept !== null) {
        setHistoryTrimKept(kept)
        if (historyTrimTimerRef.current !== null) clearTimeout(historyTrimTimerRef.current)
        historyTrimTimerRef.current = setTimeout(() => {
          historyTrimTimerRef.current = null
          setHistoryTrimKept(null)
        }, HISTORY_TRIM_NOTE_MS)
      }
      // A commit names the objects it touched; a refresh that names none
      // (an undo, a boolean) checks every smoothed object instead, a short
      // list the kernel keeps.
      const complete = touchedObjectIds === undefined
      const ids = touchedObjectIds ?? Array.from(scene.smoothed_object_ids())
      if (ids.length > 0 || complete) {
        for (const t of smoothDenseToasts(scene, ids, smoothDenseWarnedRef.current, complete)) {
          handleToastRef.current(t.message, t.code)
        }
      }
    }
  }, [])

  const handleSelect = useCallback((node: NodeRef | null, mode: SelectMode) => {
    // Every route to a selection starts without a hit leaf; the viewport
    // click and the crumb click set it again right after this returns.
    setPathHit(null)
    setSelection((cur) => nextSelection<SelItem>(cur, node, mode))
  }, [])

  /** The viewport's own Select click: the plain selection change, plus the
   *  hit leaf the click's snap named so the strip can show what is below the
   *  selected container. Only a replace-mode click on a node qualifies. */
  const handleViewportSelect = useCallback((node: NodeRef | null, mode: SelectMode) => {
    const leaf = selectSnapLeafRef.current
    selectSnapLeafRef.current = null
    handleSelect(node, mode)
    setPathHit(node !== null && mode === 'replace' && leaf !== null ? { leaf, sel: node } : null)
  }, [handleSelect])

  const handleSelectSnap = useCallback((snap: { object?: bigint; instance?: bigint } | null) => {
    selectSnapLeafRef.current =
      snap !== null && snap.object !== undefined ? { object: snap.object, instance: snap.instance } : null
  }, [])

  /** Lift a multi-entry selection (marquee, Select All, Invert Selection,
   * a bus `hew.selection.set`) from the viewport. `mode` is the Select
   * tool's modifier matrix (`selectModeFor`): replace / toggle / add /
   * subtract — see `mergeSelection`. */
  const handleSelectMany = useCallback((items: SelItem[], mode: SelectMode) => {
    setSelection((cur) => mergeSelection(cur, items, mode))
  }, [])

  /** The Outliner's row click: its modifier reading is a list's (Shift or
   * ⌘/Ctrl = toggle the row), not the viewport's four-way matrix, so it
   * keeps a boolean and maps onto toggle/replace here. */
  const handleOutlinerSelect = useCallback(
    (node: NodeRef, additive: boolean) => handleSelect(node, additive ? 'toggle' : 'replace'),
    [handleSelect],
  )

  /** Edit ▸ Select None (⇧⌘A / Ctrl+Shift+A): clear every kind of selection
   * — nodes, guides, annotations — without touching the editing context. */
  const handleSelectNone = useCallback(() => {
    setSelection([])
  }, [])

  /** Replace the selection outright (Object Info's "(N instances)" click). */
  const handleReplaceSelection = useCallback(
    (nodes: NodeRef[]) => handleSelectMany(nodes, 'replace'),
    [handleSelectMany],
  )

  /** Open the Model Health window, or bring it forward if it is already
   *  open. With no `view` an open window keeps its scope and filter; a
   *  closed one (or any call with a `view`) starts from the whole document
   *  unless told otherwise — Object Info's Show link asks for one object. */
  const openModelHealth = useCallback((view?: { scope?: HealthScope; objectFilter?: bigint | null }) => {
    if (view !== undefined || !showModelHealthRef.current) {
      setHealthScope(view?.scope ?? 'document')
      setHealthObjectFilter(view?.objectFilter ?? null)
    }
    setShowModelHealth(true)
    setHealthFocusNonce((n) => n + 1)
  }, [])

  // The DegenerateInput toast (below) reaches Model Health through this ref.
  const openModelHealthRef = useRef(openModelHealth)
  // Buttons for a locked hint's toast (assigned each render, beside the
  // handlers it calls; handleToast below reads it).
  const lockToastActionsRef = useRef<(code: string | undefined) => ToastAction[] | undefined>(() => undefined)
  openModelHealthRef.current = openModelHealth

  // The viewport draws ONE health overlay. The Model Health panel and the
  // Make Solid wizard both ask for one; while the wizard has something
  // isolated its overlay wins, and when that ends the panel's comes back.
  // This pair of handlers is the only place the arbitration lives.
  const panelOverlayRef = useRef<HealthOverlay | null>(null)
  const wizardOverlayRef = useRef<HealthOverlay | null>(null)
  /** Bumped when the wizard's isolation ends or is replaced from outside it. */
  const [wizardIsolationLost, setWizardIsolationLost] = useState(0)
  const handleHealthOverlay = useCallback((overlay: HealthOverlay | null) => {
    panelOverlayRef.current = overlay
    if (wizardOverlayRef.current === null) viewportApi.current?.setHealthOverlay(overlay)
  }, [])
  const handleWizardOverlay = useCallback((overlay: HealthOverlay | null) => {
    wizardOverlayRef.current = overlay
    viewportApi.current?.setHealthOverlay(overlay ?? panelOverlayRef.current)
  }, [])
  const handleHealthFrame = useCallback(
    (min: [number, number, number], max: [number, number, number]) => {
      viewportApi.current?.zoomToWorldBounds(min, max)
    },
    [],
  )
  /** Isolate the targets (view only) and push the merged hidden sets to the
   *  kernel's snap/pick registration, which the viewport cannot reach. */
  const syncKernelHidden = useCallback(() => {
    const scene = sceneRef.current
    const api = viewportApi.current
    if (scene === null || api === null) return
    const eff = api.getEffectiveHiddenIds()
    setKernelHidden(scene, eff.objects, eff.instances)
  }, [])
  /** Whether the isolation on screen is Model Health's own (a row it
   *  isolated). Its window closing or its scope changing ends only that one,
   *  never the wizard's. */
  const panelOwnsIsolationRef = useRef(false)
  /** The viewport's isolation changed (Escape, a document change, the API). */
  const handleIsolationChange = useCallback(
    (shown: number | null) => {
      setIsolatedCount(shown)
      // Isolation ended (Show everything, Escape, a click on nothing): the
      // wizard's open-edge overlay and its selection go with it.
      if (shown === null) {
        panelOwnsIsolationRef.current = false
        if (wizardOverlayRef.current !== null) handleWizardOverlay(null)
        setWizardIsolationLost((n) => n + 1)
      }
      syncKernelHidden()
    },
    [syncKernelHidden, handleWizardOverlay],
  )
  /** The viewport's isolation targets changed: mirror them into the Scene,
   *  where the bus's `hew.view.hidden` reads them. */
  const handleIsolationTargetsChange = useCallback((targets: IsolationTarget[] | null) => {
    const scene = sceneRef.current
    if (scene === null) return
    scene.set_ui_isolation(uiIsolationJson(targets))
    pumpEvents(scene)
  }, [])
  const handleIsolate = useCallback(
    (targets: IsolationTarget[], opts?: { frame?: boolean }) => {
      panelOwnsIsolationRef.current = false
      viewportApi.current?.isolate(targets, opts)
      syncKernelHidden()
    },
    [syncKernelHidden],
  )
  const handleIsolateRef = useRef(handleIsolate)
  handleIsolateRef.current = handleIsolate
  /** Model Health isolates its own row: the wizard's overlay and selection
   *  give way, and the panel's overlay draws. */
  const handlePanelIsolate = useCallback(
    (targets: IsolationTarget[], opts?: { frame?: boolean }) => {
      if (wizardOverlayRef.current !== null) {
        wizardOverlayRef.current = null
        viewportApi.current?.setHealthOverlay(panelOverlayRef.current)
        setWizardIsolationLost((n) => n + 1)
      }
      handleIsolate(targets, opts)
      panelOwnsIsolationRef.current = true
    },
    [handleIsolate],
  )
  /** Escape belongs to an armed viewport gesture or an open modal dialog
   *  before it closes the Make Solid wizard. */
  const wizardEscapeBusy = useCallback((): boolean => {
    const api = viewportApi.current
    if (api?.hasArmedGesture?.() === true || api?.isCapturingInput?.() === true) return true
    return document.querySelector('[role="dialog"][aria-modal="true"]') !== null
  }, [])
  const handleClearIsolation = useCallback(() => {
    viewportApi.current?.clearIsolation()
    syncKernelHidden()
  }, [syncKernelHidden])
  /** Model Health ends its own isolation only (see panelOwnsIsolationRef). */
  const handlePanelClearIsolation = useCallback(() => {
    if (panelOwnsIsolationRef.current) handleClearIsolation()
  }, [handleClearIsolation])
  // A document change while isolated keeps the targets that still exist and
  // drops the rest (the viewport clears isolation when none are left).
  useEffect(() => {
    const api = viewportApi.current
    if (api === null || (api.getIsolation?.() ?? null) === null) return
    // Nothing resolved differently: skip the kernel's whole-registry rebuild.
    if (api.refreshIsolation() === false) return
    syncKernelHidden()
  }, [docRev, syncKernelHidden])
  const handleHealthSelectNode = useCallback(
    (node: NodeRef) => handleSelectMany([node], 'replace'),
    [handleSelectMany],
  )
  const handleShowObjectHealth = useCallback(
    (id: bigint) => openModelHealth({ scope: 'document', objectFilter: id }),
    [openModelHealth],
  )

  /** Lift a guide pick from the viewport, combined with the selection as
   * `mode` says (a plain click replaces it). `null` deselects every guide
   * and keeps the rest. */
  const handleSelectGuide = useCallback((id: bigint | null, mode: SelectMode = 'replace') => {
    setSelection((cur) => {
      if (id !== null) return nextSelection<SelItem>(cur, { kind: 'guide', id }, mode)
      const kept = cur.filter((s) => s.kind !== 'guide')
      return kept.length === cur.length ? cur : kept
    })
  }, [])

  /** Lift an annotation pick from the viewport, as `handleSelectGuide` does
   * for a guide (docs/design/dimensions-text.md). */
  const handleSelectAnnotation = useCallback((id: bigint | null, mode: SelectMode = 'replace') => {
    setSelection((cur) => {
      if (id !== null) return nextSelection<SelItem>(cur, { kind: 'annotation', id }, mode)
      const kept = cur.filter((s) => s.kind !== 'annotation')
      return kept.length === cur.length ? cur : kept
    })
  }, [])
  // The live bridge (installed once) reaches the selection handlers through
  // refs, like the Outliner eye's `handleToggleHiddenRef`.
  const handleSelectManyRef = useRef(handleSelectMany)
  handleSelectManyRef.current = handleSelectMany
  const handleSelectNoneRef = useRef(handleSelectNone)
  handleSelectNoneRef.current = handleSelectNone

  /** The in-viewport annotation text editor's pending target — either an
   * existing annotation being edited (`id` set, double-click) or a
   * brand-new leader the Text tool just placed (`id` null). `null` = the
   * editor is closed. Viewport.tsx tracks the actual anchor/geometry
   * internally; this only carries what the DOM editor needs to render
   * (docs/design/dimensions-text.md). */
  const [annotationEditor, setAnnotationEditor] = useState<{
    id: bigint | null
    screenX: number
    screenY: number
    initialText: string
    placeholder: string
    /** Which opening this is: a new one must not inherit the last field. */
    openSeq: number
  } | null>(null)
  const annotationOpenSeqRef = useRef(0)

  const handleOpenAnnotationEditor = useCallback(
    (info: { id: bigint | null; screenX: number; screenY: number; initialText: string; placeholder: string }) => {
      setAnnotationEditor({ ...info, openSeq: ++annotationOpenSeqRef.current })
    },
    [],
  )

  const handleCommitAnnotationEditor = useCallback((text: string) => {
    // Held: answer false so the editor stays open with the typed text.
    if (pulseIfHeld()) return false
    viewportApi.current?.commitAnnotationEditorText(text)
    setAnnotationEditor(null)
    setDocRev((r) => r + 1)
    return true
  }, [])

  const handleCloseAnnotationEditor = useCallback(() => setAnnotationEditor(null), [])

  const handleCancelAnnotationEditor = useCallback(() => {
    viewportApi.current?.cancelAnnotationEditor()
    setAnnotationEditor(null)
  }, [])

  /** Push an object-context (or K1/K2 instance-fallback) entry — the
   *  viewport's own double-click gesture calls this directly (it already
   *  resolved one container level at a time, and only ever hands this a
   *  plain object or a K1/K2 instance fallback, never a group — groups
   *  route to a session open instead, `Viewport.tsx`'s dblclick handler).
   *  Object pushes are allowed even while a session is open now (design:
   *  an object context sits logically inside the innermost frame) — the
   *  old "no-op while a session is open" guard is gone. The Outliner and
   *  the contextual dock's "enter-context" verb go through `enterNode`
   *  below instead, since THEY can be handed any node kind including one
   *  buried behind session frames that aren't open yet. */
  const handleEnterContext = useCallback((node: NodeRef) => {
    setActiveContext((prev) => [...prev, node])
    setSelection([node])
  }, [])

  const handleExitContext = useCallback(() => {
    setActiveContext((prev) => prev.slice(0, -1))
    // A definition member is selectable only through the instance context
    // that poses it. Never carry that scoped handle back to the parent level,
    // where Delete/transform commands would otherwise retain a route to
    // geometry that is no longer visibly selected.
    setSelection([])
  }, [])

  /** Clear the whole OBJECT-context path (never the session stack) — the
   *  viewport's undo/redo reconcile calls this when a history step changes
   *  which session frames are open while an object context is still
   *  pushed on top (the object context's assumptions about "logically
   *  inside the innermost frame" no longer hold; the kernel's answer
   *  wins). */
  const handleExitAllContexts = useCallback(() => {
    setActiveContext([])
    setSelection([])
  }, [])

  /**
   * The viewport's session stack changed: a frame opened, closed, or the
   * whole stack resynced across an undo/redo boundary
   * (`ViewportApi.sessionStack` crossing a boundary the same way
   * `activeContext` can). Clearing the selection whenever the INNERMOST
   * frame's identity actually changes — not just on close — matters
   * because opening a session on group/instance B while some OTHER node
   * was selected (e.g. from before B's session opened) would otherwise
   * leave that stale selection sitting outside the new session's scope,
   * lighting up commands (Make Unique, Place Copy, boolean's 2-operand
   * gate) for geometry the app is supposed to treat as unreachable while
   * the session is open. A mid-session commit that leaves the innermost
   * frame's IDENTITY unchanged (the common case: drawing/editing inside an
   * open group) must NOT clear the selection on every refresh.
   */
  /** Mirrors `sessionStack` for `handleSessionChange`'s call-time comparison
   *  (finding 4): the callback below reads and writes this ref directly,
   *  as ordinary call-time state, INSTEAD of diffing inside a
   *  `setSessionStack` updater. An updater runs at React's reconciliation
   *  time, not synchronously when `handleSessionChange` is called — so a
   *  `setSelection([])` written inside one used to land on a LATER render
   *  pass, after `enterNode`'s own trailing `setSelection([target])` (a
   *  plain call-time setState in the same synchronous call stack) had
   *  already resolved, silently clobbering it. Doing the diff and every
   *  clear here at call time, before `setSessionStack` even runs, restores
   *  ordinary call-order semantics: whichever `setSelection` call happens
   *  LAST in the synchronous stack wins, so `enterNode`'s final selection
   *  sticks. */
  const prevSessionStackRef = useRef<{ node: NodeRef; label: string }[]>([])
  const handleSessionChange = useCallback(
    (frames: { node: NodeRef; label: string }[]) => {
      const prev = prevSessionStackRef.current
      const prevInnermost = prev.length > 0 ? prev[prev.length - 1].node : null
      const nextInnermost = frames.length > 0 ? frames[frames.length - 1].node : null
      const innermostChanged = prevInnermost === null || nextInnermost === null
        ? prevInnermost !== nextInnermost
        : !nodeEq(prevInnermost, nextInnermost)
      if (innermostChanged) setSelection([])
      // Tape Measure scoped-rescale invalidation (finding 5,
      // group-session.md): the confirmation dialog captured a specific
      // innermost frame at arm time. Undo/redo (Ctrl/Cmd+Z and the native
      // Edit menu) stay live while it's up, so the stack can change before
      // Confirm — ANY change, not just the innermost frame's identity,
      // since even an outer frame changing means the captured scope no
      // longer names a session state the kernel actually has. Cancel the
      // arm outright rather than let a stale confirm apply to whatever is
      // innermost NOW.
      if (pendingRescaleConfirmRef.current !== null && !sameSessionStackIdentity(prev, frames)) {
        viewportApi.current?.cancelPendingRescale()
        pendingRescaleConfirmRef.current = null
        setPendingRescaleConfirm(null)
      }
      prevSessionStackRef.current = frames
      setSessionStack(frames)
      linkedNoticesRef.current?.sessionChanged()
    },
    [],
  )

  /**
   * Entry convergence (docs/design/group-session.md): the ONE shared
   * helper the Outliner's double-click rows and the contextual dock's
   * "enter-context" verb both call, given ANY target node — unlike the
   * viewport's own double-click (which resolves and enters one container
   * level at a time), these two callers can be handed a node buried behind
   * session frames that aren't open yet (a nested object two groups deep,
   * clicked directly in the Outliner). Builds the target's full container
   * chain root→leaf (walking `node_parent`), diffs it against the
   * currently open session stack (the common outermost prefix stays open),
   * closes whatever's open past the divergence innermost-first, opens the
   * remainder outermost-first (groups via `runOpenGroupSession`, an
   * instance via the same fallback-aware open the viewport's own double-
   * click uses), and finishes with an object-context push if the leaf is a
   * plain object. This is what makes the Outliner and the viewport reach
   * IDENTICAL state for the same target — before this helper, the Outliner
   * pushed the bare clicked node with no ancestor walk, producing
   * non-contiguous breadcrumbs like "Model → Object 1" for a nested object
   * with no Group shown.
   */
  const enterNode = useCallback((target: NodeRef, opts?: { keepFallback?: boolean }): EnterOutcome => {
    const scene = sceneRef.current
    const api = viewportApi.current
    if (scene === null || api === null) {
      return { refused: { name: 'enter_refused', detail: { code: 'window_not_ready' } } }
    }
    // An armed gesture owns this click, same as Escape's own refusal
    // posture (finding 3, adversarial review): re-homing session state out
    // from under a mid-flight Move/Rotate/PushPull/draw gesture would either
    // fold geometry back while the gesture still holds stale handles, or
    // silently retarget the gesture's eventual commit via the shallower
    // EditContext this would push. Silently ignore, no toast — exactly what
    // Escape does when `toolHasArmedGesture` is true.
    api.settleForContextChange?.()
    if (api.hasArmedGesture()) return { refused: { name: 'gesture_in_progress' } }
    if (isSketchScopedKind(target.kind)) {
      // No kernel NodeId / container chain — select-only, same as today.
      setSelection([target])
      return { ok: true }
    }
    // A locked thing (or a shape also used inside a locked group) is not
    // opened for editing, from the Outliner and the path strip as from the
    // viewport: say so, with Unlock (OW-1). Nothing is half-entered.
    const locked = lockHintFor(scene, target, { shape: true })
    if (locked !== null) {
      handleToastRef.current(locked.message, locked.code)
      // `indirect` is set only when the lock is on a group that holds a shape
      // this node shares; the explanation then says to make it unique. A lock
      // on the node itself or a group above it is not indirect.
      return {
        refused: {
          // Data from a newer Hew has no Unlock: its refusal is its own.
          name: lockBlockFor(scene, target, { shape: true })?.reason === 'newer' ? 'newer_node' : 'locked_node',
          ...(parseLockedHintCode(locked.code)?.indirect === true ? { detail: { indirect: true } } : {}),
        },
      }
    }

    // Build the root→leaf container chain by walking node_parent upward,
    // then reversing.
    const ancestors: NodeRef[] = []
    let cur: NodeRef | undefined = target
    // A group met twice is a parent cycle from a malformed file: stop there.
    const climbed = new Set<bigint>()
    while (cur !== undefined) {
      ancestors.push(cur)
      const kindNum = cur.kind === 'group' ? 1 : cur.kind === 'instance' ? 2 : 0
      const parentGroupId = scene.node_parent(kindNum, cur.id)
      if (parentGroupId !== undefined && climbed.has(parentGroupId)) break
      if (parentGroupId !== undefined) climbed.add(parentGroupId)
      cur = parentGroupId !== undefined ? { kind: 'group', id: parentGroupId } : undefined
    }
    ancestors.reverse()

    // An open session frame erases exactly the parent links of its OWN
    // direct members (the ungroup posture / explode bake) — so walking
    // `node_parent` from any target reachable only THROUGH an open session
    // stops short, landing on one of the innermost frame's own live members
    // as the chain's (spurious) root, with every open frame above it
    // missing entirely (finding 1). Recognize that case via
    // `sessionMembers()` (kernel truth for the innermost frame's live direct
    // members) and splice the WHOLE open stack back in as the chain's
    // prefix, rather than let the short walked chain read as "outside every
    // open frame" and have the diff below close the entire stack. A target
    // that is genuinely outside the open stack (its walked root matches none
    // of the innermost frame's members) falls through unchanged — the
    // existing close-all behavior stands for that case.
    const openStack = api.sessionStack()
    const innermostMembers = api.sessionMembers()
    const walkedRoot = ancestors[0]
    const rootIsSessionMember = openStack.length > 0 && innermostMembers !== null &&
      walkedRoot !== undefined && innermostMembers.some((m) => nodeEq(m, walkedRoot))
    const fullChain = rootIsSessionMember ? [...openStack, ...ancestors] : ancestors

    // Split into the SESSIONABLE prefix (group/instance frames) and a
    // trailing plain-object leaf, if any.
    const leaf = fullChain[fullChain.length - 1]
    const objectLeaf = leaf?.kind === 'object' ? leaf : null
    const framesChain = objectLeaf !== null ? fullChain.slice(0, -1) : fullChain

    // Diff against the open stack — common outermost prefix stays open.
    let common = 0
    while (
      common < openStack.length && common < framesChain.length &&
      nodeEq(openStack[common], framesChain[common])
    ) common++

    // A later step of a bus path keeps the fallback entries the earlier
    // steps pushed: the path's instances that could not take a session stay
    // in the chain, so the window ends inside the leaf with them beneath it.
    // Only when the frames above them stay open, though; closing a session
    // drops the context tail that sat inside it.
    if (opts?.keepFallback !== true || openStack.length > common) setActiveContext([])
    for (let i = openStack.length; i > common; i--) {
      api.runCloseInnermostSession()
    }
    // A frame the window declines does not stop the walk (a person sees the
    // same toasts and the same selection as ever); the first refusal is
    // what a bus caller is told.
    const refusals: EnterRefusal[] = []
    const note = (outcome: EnterOutcome | undefined): void => {
      if (outcome !== undefined && 'refused' in outcome) refusals.push(outcome.refused)
    }
    for (let i = common; i < framesChain.length; i++) {
      const frame = framesChain[i]
      if (frame.kind === 'group') {
        note(api.runOpenGroupSession(frame.id))
      } else if (frame.kind === 'instance') {
        // Fallback-aware: silently pushes the instance as a K1/K2 context
        // via the SAME `onEnterContext` callback wiring the viewport's own
        // double-click uses, on the two refusals the design treats as "no
        // session for this instance" — identical behavior reaching a
        // component frame through the Outliner/dock instead of a direct
        // viewport double-click.
        note(api.runOpenExplodeSessionOrFallback(frame.id, frame))
      }
    }
    if (objectLeaf !== null) {
      setActiveContext((prev) => [...prev, objectLeaf])
    }
    // A container that is now open for editing is not left selected: its
    // contents replaced it, so a command would act on a handle that is gone.
    const opened = target.kind === 'group'
      ? refusals.length === 0
      : target.kind === 'instance' && api.sessionStack().some((n) => nodeEq(n, target))
    setSelection(opened ? [] : [target])
    return refusals.length === 0 ? { ok: true } : { refused: refusals[0] }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [])

  /** Where the window stands (open session frames, in-context entries,
   *  selection, history depth), and a function that puts it back: the bus's
   *  `hew.view.enter` takes one before its steps and calls it when a step is
   *  declined, so a refused entry leaves nothing behind. Opening or closing
   *  a session is a history step, so the steps the walk took are taken back
   *  with the app's own Undo (which also puts the frames back the way an
   *  ordinary Undo does); whatever that leaves different (frames, context,
   *  selection) is then set explicitly. */
  const snapshotEntry = useCallback((): (() => boolean) => {
    const scene = sceneRef.current
    const undoBefore = scene?.undo_depth() ?? 0
    const stack = viewportApi.current?.sessionStack() ?? []
    const context = [...activeContextRef.current]
    const selection = [...selectionRef.current]
    return () => {
      const api = viewportApi.current
      if (api === null) return false
      for (let added = (scene?.undo_depth() ?? 0) - undoBefore; added > 0 && scene?.can_scene_undo() === true; added--) {
        api.runUndo()
      }
      const now = api.sessionStack()
      let common = 0
      while (common < now.length && common < stack.length && nodeEq(now[common], stack[common])) common++
      for (let i = now.length; i > common; i--) api.runCloseInnermostSession()
      for (let i = common; i < stack.length; i++) {
        const frame = stack[i]
        if (frame.kind === 'group') api.runOpenGroupSession(frame.id)
        else if (frame.kind === 'instance') api.runOpenExplodeSession(frame.id)
      }
      setActiveContext(context)
      setSelection(selection)
      // Whether the frames are where they were; a later step may still differ.
      const after = api.sessionStack()
      return after.length === stack.length && after.every((f, i) => nodeEq(f, stack[i]))
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [])
  const snapshotEntryRef = useRef(snapshotEntry)
  snapshotEntryRef.current = snapshotEntry

  /** Breadcrumb crumb click at combined depth `depth` (0 = outermost
   *  session frame … sessionStack.length + activeContext.length - 1 = the
   *  deepest object-context entry): close/pop everything past it. A crumb
   *  inside the session-stack region closes frames innermost-first (and
   *  drops any object-context tail, which sits inside whatever frame is
   *  closing); a crumb inside the object-context region just truncates
   *  `activeContext`. */
  const handleSetPathDepth = useCallback((depth: number) => {
    const api = viewportApi.current
    // An armed gesture owns the click — same refusal posture as Escape and
    // `enterNode` above (finding 3): a crumb click bypassed this guard
    // entirely before, so closing a session (or popping an object context)
    // mid-gesture could re-home geometry the gesture still holds stale
    // handles into. Silently ignore, no toast.
    api?.settleForContextChange?.()
    if (api?.hasArmedGesture()) return
    // The synchronous ref, not the render copy: bus frames can land before
    // the render that follows a session change.
    const stackLen = prevSessionStackRef.current.length
    if (depth < stackLen) {
      setActiveContext([])
      setSelection([])
      for (let i = stackLen; i > depth; i--) api?.runCloseInnermostSession()
    } else {
      setActiveContext((prev) => prev.slice(0, depth - stackLen))
      setSelection([])
    }
  }, [])

  // The live bridge (installed once) reaches the entry convergence and the
  // breadcrumb truncation through refs, like the selection handlers.
  const enterNodeRef = useRef(enterNode)
  enterNodeRef.current = enterNode
  const setPathDepthRef = useRef(handleSetPathDepth)
  setPathDepthRef.current = handleSetPathDepth

  /** The root "Model" breadcrumb crumb: exit everything — every open
   *  session frame, innermost-first, plus the object-context tail. */
  const handleExitToModel = useCallback(() => {
    const api = viewportApi.current
    // Same armed-gesture refusal as `handleSetPathDepth`/`enterNode` above
    // (finding 3) — the Model crumb is a close path too.
    api?.settleForContextChange?.()
    if (api?.hasArmedGesture()) return
    setActiveContext([])
    setSelection([])
    for (let i = prevSessionStackRef.current.length; i > 0; i--) api?.runCloseInnermostSession()
  }, [])

  // ---------------------------------------------------------------- scenes
  // The Scenes controller (docs/design/scenes.md §5): entries, active Scene,
  // drift, thumbnails, and every Add/Update/Activate/... against the kernel
  // + viewport. The tray section, View ▸ Scenes menu, palette, and Page
  // Up/Down all drive this one object. Deps arrive as callbacks so the
  // controller never reaches into this component's state directly.
  const scenesDisplay = useMemo(() => ({ grid: showGrid, axes: showAxes, guides: showGuides }), [showGrid, showAxes, showGuides])
  const scenesSetDisplay = useCallback((d: { grid: boolean; axes: boolean; guides: boolean }) => {
    setShowGrid(d.grid)
    setShowAxes(d.axes)
    setShowGuides(d.guides)
  }, [])
  const scenesSetHiddenState = useCallback((next: { hiddenKeys?: Set<string>; hiddenTagPaths?: Set<string> }) => {
    if (next.hiddenKeys !== undefined) setHiddenKeys(next.hiddenKeys)
    if (next.hiddenTagPaths !== undefined) setHiddenTagPaths(next.hiddenTagPaths)
  }, [])
  const scenesMarkDirty = useCallback(() => {
    // Scenes state lives outside the kernel's undo stack (docs/design/
    // scenes.md) — `at_saved_mark()` can't see a Scene add/update/rename,
    // so this is a non-undoable-dirty reason, not a plain `afterMutation`.
    setDocSession((s) => markNonUndoableDirty(s, NON_UNDOABLE_REASON.scenesEdited, Date.now()))
    armAutosaveTick()
    // A Scene edit records no history entry; `scenes_changed` is how a
    // subscriber hears of it.
    if (sceneRef.current !== null) pumpEvents(sceneRef.current)
  }, [armAutosaveTick])
  const scenesToast = useCallback((message: string) => handleToastRef.current?.(message), [])
  // A Scene's view style lands in the viewport the way a loaded
  // document's does (the kernel already made it the document's own).
  const scenesSetViewStyle = useCallback((style: ViewStyleJson) => {
    viewportApi.current?.setViewStyle(style)
    setShowAxes(style.axes)
  }, [])
  const scenes = useScenesController({
    scene: state?.scene ?? null,
    viewportApi,
    docRev,
    hiddenKeys,
    hiddenTagPaths,
    display: scenesDisplay,
    setDisplay: scenesSetDisplay,
    setViewStyle: scenesSetViewStyle,
    setHiddenState: scenesSetHiddenState,
    exitAllContexts: handleExitToModel,
    markDirty: scenesMarkDirty,
    onToast: scenesToast,
  })
  const scenesRef = useRef(scenes)
  scenesRef.current = scenes
  // Inline-rename UI state shared between the Scenes tray section's header
  // ⊕ Add Scene button and its row list (ScenesPanel.tsx's own doc comment
  // on why this can't just be local state in one component).
  const scenesRename = useSceneRenameState(scenes)
  /** Add Scene from a menu: reveal the Scenes section first, so the new
   *  row's rename field is mounted when the hook focuses it. */
  const addSceneFromMenu = () => {
    if (pulseIfHeld()) return
    showTray()
    setShowScenes(true)
    scenesRename.add()
  }

  /** Validate and trim the context path when the document changes. */
  const trimContextPath = useCallback((scene: Scene, path: NodeRef[]): NodeRef[] => {
    const objectIds = new Set(Array.from(scene.object_ids()))
    const groupIds = new Set(Array.from(scene.group_ids()))
    const instanceIds = new Set(Array.from(scene.instance_ids()))

    let trimIndex = path.length
    for (let i = 0; i < path.length; i++) {
      const node = path[i]
      let alive: boolean
      if (node.kind === 'object') {
        alive = objectIds.has(node.id)
      } else if (node.kind === 'instance') {
        alive = instanceIds.has(node.id)
      } else {
        alive = groupIds.has(node.id)
      }
      if (!alive) {
        trimIndex = i
        break
      }
    }
    return path.slice(0, trimIndex)
  }, [])

  /** A change the kernel's undo history does not hold, which its saved mark
   *  therefore cannot show: the document is unsaved for `reason`. */
  const markUnsaved = useCallback((reason: string): void => {
    setDocSession((s) => markNonUndoableDirty(s, reason, Date.now()))
    armAutosaveTick()
  }, [armAutosaveTick])

  // Bump the tree's revision; trim stale context path entries; mark dirty.
  /** Drop dead or hidden entries from the selection (see
   *  pruneDeadSelection). Runs after every document change, and after a tag
   *  is hidden: a guide or annotation on it can no longer be selected. */
  const pruneSelection = useCallback(() => {
    setSelection((sel) => {
      const scene = sceneRef.current
      if (scene === null) return sel
      const deepest = activeContext.length > 0
        ? activeContext[activeContext.length - 1]
        : undefined
      if (deepest?.kind !== 'instance') return pruneDeadSelection(scene, sel)
      const component = scene.instance_def(deepest.id)
      if (component === undefined) return pruneDeadSelection(scene, sel)
      return pruneDeadSelection(
        scene,
        sel,
        Array.from(scene.component_member_objects(component)),
        Array.from(scene.component_member_sketches(component)),
      )
    })
  }, [activeContext])

  // Every scene mutation flows through here via Viewport's handleSceneRefresh.
  // (The first-sketch auto-zoom that used to fire here was removed by
  // maintainer decision: the welcome screen's unit choice already sets a
  // sensible initial framing, and yanking the camera on the first draw was
  // more irritating than helpful. Zoom Extents still covers sketches.)
  const handleDocumentChanged = useCallback(() => {
    setDocRev((r) => r + 1)
    setActiveContext((ctx) => {
      const scene = sceneRef.current
      if (scene === null) return ctx
      return trimContextPath(scene, ctx)
    })
    // Prune dead handles out of the selection. Undo/redo is the headline
    // case (the maintainer's repro: undo an array copy and Object Info kept
    // saying "3 selected" while the dock sat in Multi mode), but every
    // mutation that can kill nodes funnels through here — deletes, booleans
    // consuming operands, extrusions consuming sketches — so they all
    // reconcile at this one choke point. pruneDeadSelection returns the
    // same array when nothing died, so this setState is a no-op then.
    pruneSelection()
    // Recompute dirty on any mutation — but NOT during programmatic loads
    // (suppressDirtyRef is true while applyLoadedBytes calls notifyLoaded).
    // `atSavedMark` is the kernel's own answer (Lane C): this is the single
    // choke point every commit, undo, AND redo reconciles through (Viewport's
    // handleSceneRefresh doc comment), so undoing back to the saved depth
    // lands here with `atSavedMark: true` and cleans the document right back
    // up — no separate "undo to clean" plumbing needed.
    if (!suppressDirtyRef.current) {
      const atSavedMark = sceneRef.current?.at_saved_mark() ?? true
      setDocSession((s) => afterMutation(s, Date.now(), atSavedMark))
      armAutosaveTick()
    }
    // Every commit, undo, and redo reconciles here: subscribers hear of it
    // (docs/agents/HEW_API.md §4.5).
    if (sceneRef.current !== null) pumpEvents(sceneRef.current)
    // Tell the active tool, which ends a retype window another write made
    // stale (lost-actions D37 b).
    viewportApi.current?.documentChanged?.()
    linkedNoticesRef.current?.documentChanged()
    // The warning about data an edit would drop reads after the change landed.
    if (!suppressDirtyRef.current) newerWarnRef.current?.()
  }, [activeContext, trimContextPath, armAutosaveTick, pruneSelection])

  /** Re-tessellate + re-render after a kernel mutation committed OUTSIDE a
   *  tool — a tray panel calling a `Scene` method directly (material/
   *  component delete, purge) rather than routing through a dedicated
   *  Viewport method the way `deleteSelection`'s `runDelete` does. Mirrors
   *  the harness's own `act()` dispatch (`app/src/test/harness.ts`):
   *  `refreshScene()` already calls `handleDocumentChanged` internally
   *  (`Viewport.tsx`'s `handleSceneRefresh`), so call ONLY that when a
   *  viewport is mounted — falling back to `handleDocumentChanged()`
   *  directly (no re-tessellation possible) when it isn't, matching every
   *  App.test.tsx render (Viewport is mocked to `null` there; App guards
   *  every `viewportApi` call with optional chaining) so docRev/dirty/
   *  selection bookkeeping still happens under test. Calling both would
   *  double-fire `handleDocumentChanged` — harmless (idempotent) but not
   *  the point of this helper. */
  const refreshAfterPanelMutation = useCallback(() => {
    const api = viewportApi.current
    if (api !== null) api.refreshScene()
    else handleDocumentChanged()
  }, [handleDocumentChanged])

  /** After a rename from a panel: nothing drawn changes, so no
   *  re-tessellation — but an open session's "Editing …" breadcrumb shows a
   *  component's live name, so re-derive the session labels too. */
  const handleNameChanged = useCallback(() => {
    handleDocumentChanged()
    const api = viewportApi.current
    if (api !== null && api.sessionStack().length > 0) api.refreshSessionScope()
  }, [handleDocumentChanged])

  // Re-derive the View ▸ Section Cut menu state from the section
  // manager's own truth (`getSectionState`) — called by the viewport
  // whenever a section is placed/offset-committed/toggled/deleted, or a
  // fresh document clears it (Viewport's `onSectionChanged`). Deliberately
  // NOT a toggle: this always re-READS live state rather than flipping a
  // local boolean, so it can never drift from what the session actually
  // holds (D3, section-plane-polish).
  const handleSectionChanged = useCallback(() => {
    const state = viewportApi.current?.getSectionState() ?? null
    setSectionPlaneMenuState({ checked: state !== null && state.active, exists: state !== null })
    // The kernel owns the persisted plane (docs/design/scenes.md §4); the
    // viewport's SectionManager is its mirror. Every committed change lands
    // here, so this is the one write-through point. View state — never
    // dirties, like the camera.
    const scene = sceneRef.current
    if (scene !== null) {
      try {
        if (state === null) scene.clear_section_plane()
        else scene.set_section_plane(state.origin[0], state.origin[1], state.origin[2], state.normal[0], state.normal[1], state.normal[2], state.active)
      } catch {
        /* a non-unit normal from a degenerate placement — the viewport keeps its own copy; nothing persists */
      }
    }
    scenesRef.current.refreshDrift()
  }, [])

  // Semantic test harness `window.__hew_test`, installed only in
  // debug/test builds (dev server, or a build with VITE_HEW_TEST=1 for the
  // Playwright E2E build). Live values are read through refs so the harness
  // object is installed once and never goes stale.
  const reconcileRef = useRef(handleDocumentChanged)
  reconcileRef.current = handleDocumentChanged
  const selectedIdsRef = useRef(selectedIds)
  selectedIdsRef.current = selectedIds
  // Read live for the harness's toggleNodeHidden/isNodeHidden (Lane D:
  // outliner.spec.ts) — handleToggleHidden is defined further down (it
  // depends on later state), so it's reached through a ref like
  // applyLoadedBytesRef below; hiddenKeys is simple state, kept current the
  // same way selectedIdsRef is.
  const hiddenKeysRef = useRef(hiddenKeys)
  hiddenKeysRef.current = hiddenKeys
  // The hidden tag paths, read the same way. Both refs are also written the
  // moment the hidden state is re-read from the document
  // (`reseedHiddenStateFromScene`), so a reconcile in the same tick — a bus
  // hide's re-seed then reconcile — works from the fresh sets, never the
  // last render's.
  const hiddenTagPathsRef = useRef(hiddenTagPaths)
  hiddenTagPathsRef.current = hiddenTagPaths
  const handleToggleHiddenRef = useRef<(node: NodeRef) => void>(() => {})
  // applyLoadedBytes is defined further down (it depends on later state setters);
  // the harness installs once on mount, so reach it through a ref (kept current
  // below, beside that definition) like reconcileRef.
  const applyLoadedBytesRef = useRef<((bytes: Uint8Array, file?: LoadedFile) => boolean) | null>(null)
  // The desktop half of `--live` (docs/agents/HEW_API.md §11.2) and the test
  // harness's `apiDispatch` apply a dispatch through the same deps.
  const liveOpRef = useRef<LiveOpRunner | null>(null)
  // `pushCameraStateToScene` is defined further up the component; the
  // bridge (installed once) reaches it through this ref.
  const pushCameraStateRef = useRef<(scene: Scene) => void>(() => {})
  const liveBridgeDepsRef = useRef<LiveBridgeDeps | null>(null)
  liveBridgeDepsRef.current ??= {
    pushCameraState: (scene) => pushCameraStateRef.current(scene),
    runOp: (op, args) =>
      liveOpRef.current !== null
        ? liveOpRef.current(op, args)
        // oxlint-disable-next-line lingui/no-unlocalized-strings -- live-API refusal text, English (developer surface)
        : Promise.resolve({ ok: false, refusal: 'window_not_ready', message: 'the window is still starting' }),
    getScene: () => sceneRef.current,
    isOpeningDocument: () => skpOpenStepsRef.current,
    pluginDisplayName: (id) => forwardRouter()?.displayName?.(id) ?? null,
    getViewportApi: () => viewportApi.current,
    reconcile: () => reconcileRef.current(),
    noteApiChange: () => linkedNoticesRef.current?.historyStepped(),
    // A live `hew.scenes.apply` drives the SAME activation path the Scenes
    // tray uses (docs/design/scenes.md §7): the kernel state is already
    // written by the time the directive arrives; this syncs panels, the
    // renderer, and the camera exactly as a row click would.
    activateScene: (sid) => scenesRef.current.activate(sid),
    reconcileVisibility: () => reconcileVisibilityRef.current(),
    // A live `hew.library.insert` of a material item: dirty for the same
    // reason as the Library's own "Add to palette".
    markLibraryMaterialsDirty: () => {
      setDocSession((s) => markNonUndoableDirty(s, NON_UNDOABLE_REASON.libraryMaterials, Date.now()))
      armAutosaveTick()
    },
    reseedViewState: () => {
      const scene = sceneRef.current
      if (scene !== null) reseedHiddenStateRef.current(scene)
    },
    // A bus `hew.selection.set`/`clear`: the merged selection, applied
    // through the app's own selection handlers.
    selectMany: (nodes, mode) => handleSelectManyRef.current(nodes, mode),
    selectNone: () => handleSelectNoneRef.current(),
    // A bus isolation is nobody's panel's: Model Health closing must not
    // end it (`handleIsolate` hands ownership back to the app).
    isolate: (targets, opts) => handleIsolateRef.current(targets, opts),
    // A bus `hew.view.enter`/`exit`/`exit_all` drives the Outliner's own
    // entry convergence and the breadcrumb's own truncation.
    enterNode: (node, opts) => enterNodeRef.current(node, opts),
    snapshotEntry: () => snapshotEntryRef.current(),
    setPathDepth: (depth) => setPathDepthRef.current(depth),
    contextDepth: () => prevSessionStackRef.current.length + activeContextRef.current.length,
    markUnrecordedWrite: (write) =>
      markUnsaved(
        {
          materials: NON_UNDOABLE_REASON.materialsAdded,
          tags: NON_UNDOABLE_REASON.tagsAdded,
          scenes: NON_UNDOABLE_REASON.scenesEdited,
          libraryMetadata: NON_UNDOABLE_REASON.libraryMetadata,
          visibility: NON_UNDOABLE_REASON.visibilityChanged,
        }[write],
      ),
  }
  useEffect(() => {
    if (!(import.meta.env.DEV || import.meta.env.VITE_HEW_TEST === '1')) return
    return installTestHarness({
      liveBridge: liveBridgeDepsRef.current ?? undefined,
      getScene: () => sceneRef.current,
      getViewportApi: () => viewportApi.current,
      isolate: (targets) => {
        panelOwnsIsolationRef.current = false
        const n = viewportApi.current?.isolate(targets) ?? 0
        syncKernelHidden()
        return n
      },
      clearIsolation: () => handleClearIsolation(),
      reconcile: () => reconcileRef.current(),
      getSelection: () => selectedIdsRef.current,
      getSelectedGuides: () => selectedGuidesLive.current,
      getSelectedAnnotations: () => selectedAnnotationsLive.current,
      setSelectedObjects: (ids) =>
        setSelection(ids.map((id) => ({ kind: 'object' as const, id }))),
      setSelection: (items) => setSelection(items),
      loadBytes: (bytes) => applyLoadedBytesRef.current?.(bytes) ?? false,
      toggleTagPath: (path) => toggleTagPathRef.current(path),
      deleteTag: (path) => deleteTagRef.current(path),
      // Rendered before returning: the handler works from the hidden set of the
      // last render, so a second call that beat the render would repeat the
      // first toggle instead of undoing it. A click is rendered this way too.
      toggleNodeHidden: (node) => flushSync(() => handleToggleHiddenRef.current(node)),
      isNodeHidden: (node) => hiddenKeysRef.current.has(nodeKey(node)),
      reconcileVisibility: () => reconcileVisibilityRef.current(),
      setPrintRecorder: (r) => {
        printRecorderRef.current = r
      },
      reseedViewState: () => {
        const scene = sceneRef.current
        if (scene !== null) reseedHiddenStateRef.current(scene)
      },
    })
  }, [])

  // The desktop half of `--live` (docs/agents/HEW_API.md §11.2): wires the Tauri
  // shell's local-socket JSON-RPC frames to this document's own live
  // Scene, exactly like installTestHarness above — a no-op outside Tauri
  // (isTauri gate lives inside installLiveBridge itself).
  useEffect(() => {
    pushCameraStateRef.current = pushCameraStateToScene
  }, [pushCameraStateToScene])
  useEffect(() => {
    const deps = liveBridgeDepsRef.current
    if (deps === null) return
    return installLiveBridge(deps)
  }, [])

  // The host's way to plugin menus and toolbars: null while none runs, or
  // while it is not given (the `plugin-contributions` behavior is off).
  const [pluginUi, setPluginUi] = useState<PluginUi | null>(null)
  const pluginAppStateRef = useRef<(() => WhenAppState) | null>(null)
  const [pluginUiRevision, setPluginUiRevision] = useState(0)
  const stopPluginUiRef = useRef<(() => void) | null>(null)
  // Subscribed as it is handed over, not in a later effect, so that no
  // change is missed between the two.
  const takePluginUi = useCallback((ui: PluginUi | null) => {
    stopPluginUiRef.current?.()
    stopPluginUiRef.current = ui?.subscribe(() => setPluginUiRevision(ui.revision())) ?? null
    setPluginUi(ui)
    setPluginUiRevision(ui?.revision() ?? 0)
  }, [])

  // The store of extra print pages the running host hands over (null while
  // none runs or none is given).
  const [pluginPrint, setPluginPrint] = useState<ExtraPagesStore | null>(null)

  // The plugin windows the running host asks this window to draw.
  const [pluginWindows, setPluginWindows] = useState<PluginWindows | null>(null)
  // Installed plugins with an update, as the plugin host or Settings last said.
  const pluginUpdates = useUpdateCount()
  const pluginWindowProps = useSyncExternalStore(
    pluginWindows?.subscribe ?? subscribeToNothing,
    pluginWindows?.snapshot ?? noPluginWindows,
  )

  // The plugin host of this window, started once the document's Scene exists.
  // `surfaceEditRef` holds what a native Edit menu command asks the running
  // host first; null while none runs.
  const surfaceEditRef = useRef<SurfaceEdit | null>(null)
  // Whether a plugin window's text field has the keyboard: Undo and Redo are
  // then the field's, in the native menu.
  const [pluginFieldFocused, setPluginFieldFocused] = useState(false)
  // Whether one of its other controls has: Delete and Cut are then disabled.
  const [pluginControlFocused, setPluginControlFocused] = useState(false)
  useEffect(() => {
    const deps = liveBridgeDepsRef.current
    if (state?.scene === undefined || deps === null || loadPluginHost === null) return
    let stop: (() => void) | null = null
    let cancelled = false
    loadPluginHost()
      .then((start) => {
        if (cancelled) return
        stop = start({
          bridge: deps,
          toast: (message, look) => handleToastRef.current(message, undefined, { plugin: look ?? { isError: false } }),
          onPluginWindows: setPluginWindows,
          onSurfaceEdit: (edit) => { surfaceEditRef.current = edit },
          onSurfaceFieldFocus: setPluginFieldFocused,
          onSurfaceControlFocus: setPluginControlFocused,
          onPluginUi: takePluginUi,
          onPluginPrint: setPluginPrint,
          appState: () => pluginAppStateRef.current!(),
        })
      })
      .catch((err: unknown) => LogStore.log.error('plugins', `The plugin host did not start: ${String(err)}`))
    return () => {
      cancelled = true
      stop?.()
      // A host that stops no longer says where the keyboard went.
      setPluginFieldFocused(false)
      setPluginControlFocused(false)
    }
  }, [state?.scene])

  // The bus reads the selection and the active tool from the Scene
  // (docs/agents/HEW_API.md §7, "Selection and view state"). `setSelection`
  // already mirrors every selection change; this seeds a replaced Scene.
  useEffect(() => {
    const scene = state?.scene
    if (scene === undefined) return
    // From the ref, as for the in-context entries below.
    scene.set_ui_selection(uiSelectionJson(selectionRef.current))
    pumpEvents(scene)
  }, [state?.scene])
  // The in-context entries: `setActiveContext` already mirrors every change
  // into the Scene; this re-seeds a replaced Scene and pumps, so
  // `context_changed` reaches subscribers when the user's own clicks (not a
  // bus entry, which the bridge pumps) moved the entries.
  useEffect(() => {
    const scene = state?.scene
    if (scene === undefined) return
    // From the ref: a bus entry that landed after this render committed
    // must not be overwritten by the render copy.
    scene.set_ui_context(uiContextJson(activeContextRef.current))
    pumpEvents(scene)
  }, [state?.scene, activeContext])
  // The active tool, mirrored whenever it changes, with a pump so
  // `tool_changed` reaches subscribers.
  useEffect(() => {
    const scene = state?.scene
    if (scene === undefined) return
    scene.note_tool_changed(activeTool)
    pumpEvents(scene)
  }, [state?.scene, activeTool])

  const handleToast = useCallback((message: string, code?: string, opts?: { persistent?: boolean; plugin?: PluginToastLook; actions?: PluginToastLook['actions']; aboveDocument?: boolean; linkedNotice?: NoticeStamp }) => {
    // Severity lives beside the copy table in kernelErrors.ts (one source; a
    // new code gets its level where it gets its message).
    // A plugin's toast brings its own look; its words are the plugin's, so
    // nothing is read from them.
    const plugin = opts?.plugin
    const isError = plugin !== undefined ? plugin.isError : code !== undefined && isErrorLevelCode(code)
    const level = isError ? 'error' : 'warn'
    const logMessage = code !== undefined ? `[${code}] ${message}` : message
    LogStore.log[level](plugin !== undefined ? 'plugins' : 'tool', logMessage)

    // The panic check reads raw kernel error text; a coded app toast is a typed
    // message whose words can carry the user's file name.
    if (plugin === undefined && code === undefined && isPanicError(message)) {
      setKernelPanicked(true)
    }

    const id = ++toastCounter
    const emphasis = code === EDIT_CONTEXT_HINT_CODE
    // A boolean refused for a zero-area face points at the repair: the
    // selection is the operands, so Model Health lists them.
    const modelHealth = toastActionFor(code, (view) => {
      // The window opens in the part Settings covers (D31).
      closeSettings()
      openModelHealthRef.current(view)
    })
    // A locked hint (or the kernel's own locked refusal) offers the way out.
    const actions =
      opts?.actions ?? (plugin !== undefined ? plugin.actions : modelHealth !== undefined ? [modelHealth] : lockToastActionsRef.current(code))
    const persistent = opts?.persistent === true
    // Never two lock toasts: a new one replaces the old. Nor two identical
    // ordinary toasts (the same words and code) stacked from a repeated action.
    const isLockToast = isLockToastCode(code)
    setToasts((prev) => [
      // Nor two linked-copy notices: only the newest edit can be taken back.
      ...prev.filter((x) => (opts?.linkedNotice === undefined || x.linkedNotice === undefined) &&
        (isLockToast ? !isLockToastCode(x.code) : !(x.sticky !== true && x.message === message && x.code === code))),
      { id, message, code, isError, emphasis, actions, persistent, aboveDocument: opts?.aboveDocument, linkedNotice: opts?.linkedNotice },
    ])
    if (persistent) return
    const timer = setTimeout(() => {
      toastTimersRef.current.delete(timer)
      setToasts((prev) => prev.filter((t) => t.id !== id))
    }, actions !== undefined ? ACTION_TOAST_MS : emphasis ? 7000 : 4000)
    toastTimersRef.current.add(timer)
  }, [])
  const handleToastRef = useRef(handleToast)
  handleToastRef.current = handleToast

  // Linked-copy notices (useLinkedCopyNotices.ts). The hooks object is stable,
  // so callbacks declared above reach it through a ref.
  const linkedNotices = useLinkedCopyNotices({
    sceneRef,
    docGenerationRef,
    activeContext,
    show: (message, action, linkedNotice) => handleToast(message, undefined, {
      // The button changes the document, so it closes Settings first (D31);
      // while the document is held it does nothing, and Settings stays.
      actions: [{ label: action.label, run: () => { if (!heldNow()) closeSettings(); action.run() } }],
      linkedNotice,
    }),
    close: (keep) => setToasts((prev) => {
      const next = prev.filter((x) => x.linkedNotice === undefined || keep(x.linkedNotice))
      return next.length === prev.length ? prev : next
    }),
    write: (op) => runLinkedOpRef.current(op),
    undo: () => viewportApi.current?.runUndo(),
    redo: () => viewportApi.current?.runRedo(),
    held: () => pulseIfHeld(),
  })
  linkedNoticesRef.current = linkedNotices
  // A new document can reuse a generation number; its stamp tells them apart.
  useEffect(() => { linkedNotices.documentChanged() }, [docGeneration, linkedNotices])

  // The first time an edit leaves data from a newer Hew that this build cannot
  // update (`touched` above zero), say so once for this document. Undo can
  // bring the count back down; the warning does not repeat.
  newerWarnRef.current = () => {
    if (!newerCarriedRef.current || newerWarnedRef.current) return
    const scene = sceneRef.current
    if (scene === null) return
    const report = readNewerData(scene)
    if (report.touched === 0) return
    newerWarnedRef.current = true
    handleToastRef.current(newerWarningText(report))
  }

  // A lock changes the color of a selected thing's edges and nothing else the
  // renderer reads, so every document change (Lock, Unlock, undo, redo, Make
  // Unique) re-colors the selection.
  useEffect(() => {
    viewportApi.current?.refreshSelectionColors?.()
  }, [docRev])

  // A failed open's persistent error toast — except while a new window is
  // running the open handed to it by another window (`open_in_new_window`):
  // there the failure is held back so the startup handoff can pass it to
  // the opener and close this empty window (`window_open_refused`). `refusal`
  // is false for a kernel that died (a trap or panic): that window keeps its
  // crash screen, so the toast shows here as ever.
  const deferOpenFailureRef = useRef(false)
  // Desktop drag over the window with only files Hew cannot use (see the native drag-drop effect).
  const [dropNotAllowed, setDropNotAllowed] = useState(false)
  // A file is being dragged over the window: while a plugin holds the
  // document that is refused with the same cue (lost-actions D30).
  const [fileDragOver, setFileDragOver] = useState(false)
  const deferredOpenFailureRef = useRef<{ message: string; code: string | null } | null>(null)
  const toastOpenFailure = useCallback((message: string, refusal: boolean, code?: string | null) => {
    if (deferOpenFailureRef.current && refusal) {
      deferredOpenFailureRef.current = { message, code: code ?? null }
      return
    }
    handleToast(message, code ?? undefined, { persistent: true })
  }, [handleToast])

  const dismissToast = useCallback((id: number) => {
    setToasts((prev) => prev.filter((t) => t.id !== id))
  }, [])

  // A failed autosave stays on screen until one succeeds or nothing is left
  // unsaved. Said once per document: dismissing it is not undone by the next
  // retry.
  const recoveryWarnedForRef = useRef<number | null>(null)
  recoveryWriteReportRef.current = (stored) => {
    if (stored) {
      if (recoveryWarnedForRef.current === null) return
      recoveryWarnedForRef.current = null
      setToasts((prev) => prev.filter((x) => x.code !== RECOVERY_WRITE_FAILED_CODE))
      return
    }
    if (!docSessionRef.current.dirty || recoveryWarnedForRef.current === documentIdentityRef.current) return
    recoveryWarnedForRef.current = documentIdentityRef.current
    handleToast(
      t`Hew couldn’t save a complete recovery copy of this document. If Hew closes unexpectedly, you could lose recent changes. Save your work now. Hew will keep trying.`,
      RECOVERY_WRITE_FAILED_CODE,
      { persistent: true },
    )
  }

  // A lock toast goes away on a press anywhere outside it (the press still
  // does what it normally does: this only listens, in the capture phase, and
  // never stops the event) and on Escape (also only listening, so a tool's own
  // Escape still runs).
  const lockToastUp = toasts.some((x) => isLockToastCode(x.code))
  useEffect(() => {
    if (!lockToastUp) return
    const dismissLock = () => setToasts((prev) => prev.filter((x) => !isLockToastCode(x.code)))
    const onPointerDown = (e: PointerEvent) => {
      if (e.target instanceof Element && e.target.closest('[data-lock-toast]') !== null) return
      dismissLock()
    }
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') dismissLock()
    }
    window.addEventListener('pointerdown', onPointerDown, true)
    window.addEventListener('keydown', onKeyDown)
    return () => {
      window.removeEventListener('pointerdown', onPointerDown, true)
      window.removeEventListener('keydown', onKeyDown)
    }
  }, [lockToastUp])

  // A sticky, updatable toast — the Library save flow's "Rendering
  // thumbnail…" → "Saved" progression. Bypasses handleToast's LogStore/
  // isPanicError/auto-dismiss machinery (none of that applies to a status
  // toast with no kernel error code) and starts with no auto-dismiss timer
  // at all; updateToast arms one once the caller flips `sticky` back off.
  const pushStickyToast = useCallback((message: string): number => {
    const id = ++toastCounter
    setToasts((prev) => [...prev, { id, message, isError: false, state: 'pending', sticky: true }])
    return id
  }, [])

  const updateToast = useCallback((id: number, patch: Partial<Toast>) => {
    setToasts((prev) => prev.map((t) => (t.id === id ? { ...t, ...patch } : t)))
    if (patch.sticky === false) {
      setTimeout(() => {
        setToasts((prev) => prev.filter((t) => t.id !== id))
      }, 2400)
    }
  }, [])

  const handleRescaleArmed = useCallback((info: RescaleConfirmInfo) => {
    // Tape Measure scoped rescale (docs/design/group-session.md): with a
    // session frame open, the confirmation names the innermost frame and
    // (on Confirm) resizes just its contents in place, rather than refusing
    // outright — the design's replacement for the old blanket
    // `ExplodeSessionScope` decline this block used to show. The decision
    // is made HERE, once, and threaded through `pendingRescaleConfirm` so
    // the dialog and the eventual commit read the same answer.
    const innermost = sessionStack[sessionStack.length - 1]
    const scope = innermost === undefined
      ? null
      : { label: innermost.label, isComponent: innermost.node.kind === 'instance', node: innermost.node }
    setPendingRescaleConfirm({ info, scope })
  }, [sessionStack])

  // Report Bug — assemble the bundle and tell the user what happened.
  // The write is otherwise silent (Tauri saves a file, web downloads), so
  // without a toast it looks like the menu item does nothing.
  // Help ▸ Hew Help — the online user guide. A Tauri webview swallows a
  // blank-target navigation, so on desktop the URL goes to the OS default
  // browser via the opener plugin (the WelcomeScreen guide-link pattern);
  // the web build just opens a tab.
  const handleOpenGuide = useCallback(() => {
    if (isTauri) {
      void import('@tauri-apps/plugin-opener')
        .then(({ openUrl }) => openUrl(USER_GUIDE_URL))
        .catch(() => {
          /* best effort — nothing useful to do if the OS can't open the URL */
        })
    } else {
      window.open(USER_GUIDE_URL, '_blank', 'noopener')
    }
  }, [])

  // Help ▸ Report Bug… / palette / native Help menu all just open the
  // dialog (docs/design/report-bug.md §2) — it reads sceneRef itself at
  // build time via the scene prop below, so there's nothing else to do here.
  const [reportBugOpen, setReportBugOpen] = useState(false)
  const handleReportBug = useCallback(() => {
    setReportBugOpen(true)
  }, [])

  // Help ▸ Sent Reports… (docs/design/follow-a-report.md §2.2). `id` selects a
  // report first (the notice bar's View with exactly one report).
  const [sentReports, setSentReports] = useState<{ id: string | null } | null>(null)
  const handleSentReports = useCallback((id: string | null = null) => {
    setSentReports({ id })
  }, [])
  const followedReports = useFollowedReports()
  const sentReportsNew = totalUnread(followedReports)
  // The web build checks followed reports once per launch (the desktop shell
  // does its own); a no-op when this build has nothing to follow.
  useEffect(() => {
    if (isTauri) return
    return startWebLaunchCheck(getFollowHost())
  }, [])

  // Whether this desktop build carries the update check (every build we ship
  // does — see the shell's `updater` feature). The in-app
  // menu bar (Windows/Linux) shows "Check for Updates" only when true; macOS
  // reaches it through the native menu instead. Stays false on the web build,
  // where the invoke simply never resolves.
  const [updaterAvailable, setUpdaterAvailable] = useState(false)
  useEffect(() => {
    if (!isTauri) return
    let cancelled = false
    import('@tauri-apps/api/core')
      .then(({ invoke }) => invoke<boolean>('updater_available'))
      .then((ok) => { if (!cancelled) setUpdaterAvailable(ok) })
      .catch(() => { /* command absent (updater compiled out) — leave hidden */ })
    return () => { cancelled = true }
  }, [])

  // Manual "Check for Updates" — hands off to the shell, which runs the whole
  // flow (check → native confirm → download → restart prompt).
  const handleCheckForUpdates = useCallback(() => {
    import('@tauri-apps/api/core')
      .then(({ invoke }) => invoke('check_for_updates'))
      .catch(() => { /* ignore */ })
  }, [])

  // View ▸ Shop Mode: the mirror of ShopApp's own "Use full editor" — pin
  // the override and reload so `main.tsx`'s `resolveShellMode` picks it up
  // on the next boot. Never called from the desktop shell or a fine-pointer
  // session (MenuBars's `onEnterShopMode` prop is only wired up when neither
  // holds — see the render below), so this doesn't need to re-check either.
  const handleEnterShopMode = useCallback(() => {
    writeShellModeOverride('shop')
    window.location.reload()
  }, [])

  useEffect(() => {
    const unsub = LogStore.subscribe((entries) => {
      const latest = entries[entries.length - 1]
      if (latest === undefined) return
      if (latest.source === 'console' && latest.level === 'error') {
        if (isPanicError(latest.message)) {
          setKernelPanicked(true)
        }
      }
    })
    return unsub
  }, [])

  // The innermost open session frame's current direct-member list (any node
  // kind) — `ViewportApi.sessionMembers()`, re-read whenever the document or
  // the session stack itself changes (mid-session fold-ins/deletes shift
  // membership without changing the session stack's own identity). `null`
  // when no session is open. Threaded to the Outliner (DocumentTree) so it
  // can nest the innermost frame's members under its synthetic header row.
  // eslint-disable-next-line react-hooks/exhaustive-deps
  const sessionMembers = useMemo(
    () => viewportApi.current?.sessionMembers?.() ?? null,
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [docRev, sessionStack],
  )

  // The hit leaf outlives only the selection it produced: any other route to
  // a different selection (Outliner, Object Info, palette, marquee, script)
  // drops it so the strip never shows crumbs from a stale click.
  useEffect(() => {
    if (pathHit === null) return
    if (selectedIds.length === 1 && nodeEq(selectedIds[0], pathHit.sel)) return
    setPathHit(null)
  }, [selectedIds, pathHit])

  // The Outliner's positional-label index (per parent container), built once
  // per document revision and shared by the palette entries and the path.
  const sharedTreeIndex = useMemo(() => {
    const scene = state?.scene
    if (scene == null) return null
    return buildTreeIndexMap(
      scene.top_level_nodes().map(nodeRefFromJs),
      (groupId) => scene.group_members(groupId).map(nodeRefFromJs),
    )
    // docRev: membership changes on every mutation without changing identity.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [state?.scene, docRev])

  // Selection path (docs/design/selection-path.md): one label resolver shared
  // with the Outliner, Object Info, and the hover tip line. The positional
  // fallback index is the Outliner's (per parent container), recomputed per
  // document revision.
  const pathLabels = useMemo(() => {
    const scene = state?.scene
    if (scene == null || sharedTreeIndex === null) return null
    const frameLabels = new Map(sessionStack.map((f) => [nodeKey(f.node), f.label]))
    // The Outliner's drawn-unit numbering, read once and only if a drawn or
    // free-sketch label is asked for.
    let drawing: OutlinerDrawing | undefined
    const drawingOnce = () =>
      (drawing ??= outlinerDrawing(scene as unknown as Parameters<typeof outlinerDrawing>[0], Array.from(scene.object_ids())))
    const labelFor = makeLabelFor(scene, sharedTreeIndex, frameLabels, drawingOnce)
    const parentOf = (n: NodeRef): NodeRef | undefined => {
      const kindNum = nodeKindToNumber(n.kind)
      if (kindNum < 0) return undefined
      const p = scene.node_parent(kindNum, n.id)
      return p === undefined ? undefined : { kind: 'group' as const, id: p }
    }
    const memberName = (objectId: bigint): string | undefined => {
      const name = scene.object_name(objectId)
      const stripped = name === undefined ? '' : stripTagSuffix(name)
      return stripped === '' ? undefined : stripped
    }
    return { scene, labelFor, parentOf, memberName }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [state?.scene, sharedTreeIndex, sessionStack])

  const pathCrumbs = useMemo(() => {
    if (pathLabels === null) return []
    const { scene, labelFor, parentOf, memberName } = pathLabels
    // The object or free sketch a drawn selection lives on.
    const draftOwner = (ref: NodeRef): NodeRef | null => {
      const r = resolveDraft(scene as unknown as PlaneUnitsScene, ref)
      if (r === null) return null
      let sketch: bigint | null = null
      for (const e of r.edges) {
        if (e.store.kind === 'free') sketch = sketch ?? e.store.sketch
        else return { kind: 'object', id: e.store.object }
      }
      return sketch !== null ? { kind: 'sketch', id: sketch } : null
    }
    return buildSelectionPath({
      sessionStack,
      activeContext,
      selected: selectedIds,
      hitLeaf: pathHit !== null && selectedIds.length === 1 && nodeEq(selectedIds[0], pathHit.sel) ? pathHit.leaf : null,
      parentOf,
      sessionMembers,
      labelFor,
      memberName,
      draftOwner,
      isLinkedCopy: (id) => isWrapperPlacement(scene, id),
    })
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [pathLabels, sessionStack, activeContext, selectedIds, pathHit, sessionMembers])

  /** The hover tip's second line for the object under the cursor (Select tool
   *  only — the viewport forwards `object` solely then). */
  const hoverDetailFor = useCallback((inferenceObject: bigint | undefined, inferenceInstance: bigint | undefined) => {
    if (pathLabels === null || (inferenceObject === undefined && inferenceInstance === undefined)) return null
    // An open session frame erases its direct members' parent links, so a
    // member under the cursor names the innermost frame as its parent.
    const frame = sessionStack.length > 0 ? sessionStack[sessionStack.length - 1].node : null
    const parentOf = (n: NodeRef): NodeRef | undefined =>
      pathLabels.parentOf(n) ??
      (frame !== null && sessionMembers?.some((m) => nodeEq(m, n)) === true ? frame : undefined)
    // An instance that is an open frame (or in the object context) shows its
    // parts as ordinary objects, not as closed-definition members.
    const isOpenInstance = (id: bigint): boolean =>
      sessionStack.some((f) => f.node.kind === 'instance' && f.node.id === id) ||
      activeContext.some((n) => n.kind === 'instance' && n.id === id)
    return hoverLine(
      { object: inferenceObject, instance: inferenceInstance },
      parentOf, pathLabels.labelFor, pathLabels.memberName, isOpenInstance,
      (id) => isWrapperPlacement(pathLabels.scene, id),
    )
  }, [pathLabels, sessionStack, activeContext, sessionMembers])

  /** A strip crumb click: the selection becomes that node, nothing else
   *  changes. The hit leaf stays paired with it so the crumbs below survive. */
  const handlePathSelect = useCallback((node: NodeRef) => {
    const h = pathHit
    handleSelect(node, 'replace')
    setPathHit(h === null ? null : { leaf: h.leaf, sel: node })
  }, [handleSelect, pathHit])

  /** `Model` crumb: with anything open, exit everything; otherwise clear. */
  const handlePathModel = useCallback(() => {
    if (sessionStack.length > 0 || activeContext.length > 0) handleExitToModel()
    else handleSelectNone()
  }, [sessionStack, activeContext, handleExitToModel, handleSelectNone])

  // Compute the lit set for isolation.
  // When the context is non-empty, compute the leaf objects of the deepest context node.
  // When entering an object (deepest is an object), lit = {that object}.
  // When entering an instance (deepest is an instance), lit = member objects of the def.
  // NOTE: this is a hook, so it must run on every render — keep it above the
  // early returns below (Rules of Hooks). It guards `state === null` itself.
  const activeLitSet: Set<bigint> | null = useMemo(() => {
    if (state === null || activeContext.length === 0) return null
    const deepest = activeContext[activeContext.length - 1]
    if (deepest.kind === 'instance') {
      // Light all definition member objects when inside a component
      const componentId = state.scene.instance_def(deepest.id)
      if (componentId === undefined) return null
      const members = Array.from(state.scene.component_member_objects(componentId))
      return new Set(members)
    }
    const kind = deepest.kind === 'group' ? 1 : 0
    const leaves = Array.from(state.scene.node_leaf_objects(kind, deepest.id))
    return new Set(leaves)
  }, [activeContext, state])

  // Link identical copies: objects that are the same shape as another. One
  // whole-model read (a signature per loose Object) once the document has
  // settled, off the render path and skipped for a very large model; the
  // selection only narrows it.
  const lookAlikeGroups = useLookAlikeGroups(state?.scene, docRev, componentFrameOpen)
  const canLinkSimilarNow = restrictToSelection(lookAlikeGroups, selectedIds).length > 0

  // Selection-dependent command availability — one derivation shared by the
  // render-body handlers, the native Edit menu (sync_menu_state), and the
  // in-app MenuBar, so every surface agrees on what's currently possible.
  // NOTE: hook — must stay above the early returns (Rules of Hooks).
  const menuGates = useMemo(() => {
    const scene = state?.scene
    if (scene == null) return null
    const objectIdSet = new Set(Array.from(scene.object_ids()))
    const groupIdSet = new Set(Array.from(scene.group_ids()))
    const instanceIdSet = new Set(Array.from(scene.instance_ids()))
    // Booleans take plain solids, whole groups, AND component instances
    // (boolean_nodes; the kernel owns eligibility — solidity, an instance
    // nested inside a group — and refuses typed). An instance operand is
    // allowed here even though the kernel refuses it directly
    // (`BooleanOperandHasInstance`): `Viewport.tsx`'s `runBoolean`
    // transparently explodes it and retries (playtest finding 4). Liveness
    // here; top-level-ness in canBooleanHelper below.
    const isBooleanOperand = (n: NodeRef) =>
      (n.kind === 'object' && objectIdSet.has(n.id)) ||
      (n.kind === 'group' && groupIdSet.has(n.id)) ||
      (n.kind === 'instance' && instanceIdSet.has(n.id))
    const deepest = activeContext.length > 0 ? activeContext[activeContext.length - 1] : undefined
    const activeComponent = deepest?.kind === 'instance'
      ? scene.instance_def(deepest.id)
      : undefined
    const componentMemberIds = activeComponent !== undefined
      ? new Set(Array.from(scene.component_member_objects(activeComponent)))
      : null
    const booleanOperands = selectedIds.filter((n) =>
      componentMemberIds !== null
        ? n.kind === 'object' && componentMemberIds.has(n.id)
        : isBooleanOperand(n),
    )
    const isSketchKind = (n: NodeRef) => isSketchScopedKind(n.kind)
    const parentOf = (n: NodeRef) => {
      if (isSketchKind(n)) return undefined
      const k = n.kind === 'group' ? 1 : n.kind === 'instance' ? 2 : 0
      return scene.node_parent(k, n.id)
    }
    // Sketch-scoped selections have no kernel NodeId — any in the selection
    // disqualifies the node-level commands.
    const hasSketch = selectedIds.some(isSketchKind)
    // The kernel refuses grouping, component creation, instance placement,
    // import, and 3D Text outright while a COMPONENT frame is open
    // (`DocumentError::ExplodeSessionScope` — each would either restructure
    // the document tree or place a new instance the session can't fold
    // back cleanly; a definition is flat, so nothing can host a session or
    // absorb a fold-in inside one). A GROUP-only stack does NOT refuse
    // these — their products fold into the open group at close, the same
    // "everything you make while editing goes into the context" semantic
    // replacing ops already get inside a group session
    // (docs/design/group-session.md) — so the gate keys on the INNERMOST
    // frame's kind, not "any session open". Selection is already scoped to
    // the innermost frame's own scope (`handleSessionChange` clears any
    // stale selection whenever the innermost frame's identity changes), so
    // these would rarely light up on their own inside a component frame —
    // this is the explicit, defensive gate the instructions call for,
    // matching `canMakeComponent`'s existing `activeContext` guard rather
    // than relying solely on that transitive effect. Boolean/ungroup/
    // explode/make-unique are deliberately NOT gated here: a boolean
    // between two session members is exactly the "unmodified tool set"
    // editing a session is for, and the other three all require an
    // 'instance' selection, which scoped picking already makes unreachable
    // while a component frame is open. `componentFrameOpen` itself is the
    // top-level derived const (shared with the import/3D-Text gates and the
    // native menu sync below).
    // Object ▸ Smooth / Soften Edges…: enabled with one or more solids in
    // the selection; the check mark follows the shared level (none when the
    // selection mixes levels).
    let smoothObjects: bigint[] = []
    let smoothLevel: number | null = null
    // Soften Edges… lives in Object Info's Smooth section, which renders only
    // for direct solid Object nodes (groups and instances show no angle
    // field), so its gate does not expand the selection the way canSmooth does.
    let canSoften = false
    try {
      canSoften = selectedIds.some((n) => n.kind === 'object' && scene.object_solid(n.id))
    } catch {
      canSoften = false
    }
    try {
      smoothObjects = selectionObjectIds(scene, selectedIds)
      const levels = smoothLevels(scene, smoothObjects)
      if (levels.length > 0 && levels.every((l) => l === levels[0])) smoothLevel = levels[0]
    } catch {
      smoothObjects = []
    }
    // Any placement of a linked wrapper reads as a plain Object or Group, a
    // set of one included: Place Copy and Make Unique speak of components.
    // Explode stays for a real linked set only; an Object has no Explode.
    const wrapperSelection = wrapperPlacementOf(scene, selectedIds) !== null
    const linkedSelection = wrapperSelection
    // Lock (OW-1): Lock needs something unlocked selected, Unlock ▸ Selected
    // something locked, Unlock ▸ All anything locked anywhere. A component
    // open for editing refuses Lock (the kernel's ExplodeSessionScope) but
    // not Unlock: "unlocking stays allowed".
    let canLock = false
    let canUnlock = false
    let canUnlockAll = false
    try {
      canLock = !componentFrameOpen && unlockedAmong(scene, selectedIds).length > 0
      canUnlock = lockedAmong(scene, selectedIds).length > 0
      canUnlockAll = anyLocked(scene)
    } catch {
      canLock = canUnlock = canUnlockAll = false
    }
    let canHide = false
    let canUnhideLast = false
    let canUnhideAll = false
    try {
      canHide = nodesWithHiddenFlag(scene, selectedIds, false).length > 0
      canUnhideLast = nodesWithHiddenFlag(scene, liveNodes(scene, lastHidden), true).length > 0
      canUnhideAll = liveUserHiddenNodes(scene).length > 0
    } catch {
      canHide = canUnhideLast = canUnhideAll = false
    }
    // Exactly one thing is selected, it is a node, and it is not frozen: a
    // node that is not frozen always has one writable name field.
    let canRename = false
    const only = selectedIds.length === 1 && selectedGuides.length === 0 && selectedAnnotations.length === 0 ? selectedIds[0] : null
    if (only !== null && nodeKindToNumber(only.kind) >= 0) {
      try {
        canRename = frozenCause(scene, only) === null
      } catch {
        canRename = false
      }
    }
    return {
      canRename,
      canHide,
      canUnhideLast,
      canUnhideAll,
      canLock,
      canUnlock,
      canUnlockAll,
      booleanOperands,
      canSmooth: smoothObjects.length > 0,
      canSoften,
      smoothLevel,
      // Same top-level rule the kernel enforces (GroupedOperand): a nested
      // node picked in the Outliner must not light the commands up only to
      // be refused on commit. Editing INSIDE a component instance's own
      // definition (component-edit-parity.md phase A2) is the one exception:
      // two or more selected members of that SAME definition may boolean
      // together via `boolean_in_component_many`, checked with `canBooleanInComponent`.
      canBoolean:
        activeContext.length === 0
          ? canBooleanHelper(selectedIds, parentOf, isBooleanOperand)
          : (() => {
              if (componentMemberIds === null) return false
              return canBooleanInComponent(selectedIds, (n) => componentMemberIds.has(n.id))
            })(),
      // Drawn lines and shapes are left out of a group (handleGroup says so).
      canGroup: !componentFrameOpen &&
        canGroupHelper(selectedIds.filter((n) => !isSketchKind(n)), parentOf),
      canUngroup: !hasSketch && canUngroupHelper(selectedIds),
      canMakeComponent:
        !componentFrameOpen && activeContext.length === 0 && canMakeComponent(selectedIds, parentOf),
      // A linked copy has its own copy actions; Make Unique and Place Copy speak of components.
      canPlaceCopy: !componentFrameOpen && canPlaceInstance(selectedIds) && !linkedSelection,
      // The components explode; anything else selected is left as it is.
      canExplode: explodableOf(scene, selectedIds).length > 0,
      canMakeUnique: canMakeUnique(selectedIds) && !linkedSelection,
      // Object ▸ Flip Along: anything that can move can flip (solids,
      // groups, placements, and drawing).
      canFlip: selectedIds.some(
        (n) => n.kind === 'object' || n.kind === 'group' || n.kind === 'instance' || isSketchScopedKind(n.kind),
      ),
      // Linked copies: Unlink / Unlink all / Make component (promote) on one
      // placement of a linked set, not while a component is open for editing.
      ...linkGates(scene, selectedIds, componentFrameOpen),
      // Object ▸ Save Selection to Library… — the dock's Save to Library
      // verb's gate (one object, group, or instance, on a platform with a
      // library backend), so the command survives the dock being hidden.
      canSaveSelectionToLibrary:
        libraryStore().available() &&
        selectedIds.length === 1 &&
        (selectedIds[0].kind === 'object' || selectedIds[0].kind === 'group' || selectedIds[0].kind === 'instance'),
      // Copy/Cut (Lane D, and drawing since v1.5 decisions D3): at least
      // one node a Copy can take — a structural node, a drawn shape, or a
      // whole sketch. (The name predates drawing on the clipboard.)
      hasStructuralSelection: selectedIds.some(
        (n) => n.kind === 'object' || n.kind === 'group' || n.kind === 'instance' || isCopyableDrawing(n),
      ),
      // Paste/Paste In Place: whether this window's clipboard cache has
      // anything (kept fresh on focus — see the `clipboardAvailable` effect).
      clipboardHasContent: clipboardAvailable,
      // Paste linked: the originals are still here and can be linked now.
      canPasteLinked: clipboardAvailable && canPasteLinkedNow(scene, getClipboard()?.linkSource ?? null, clipboardSourceIdRef.current, docGenerationRef.current),
    }
    // docRev: entity lists change on every mutation without changing identity.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [state, selectedIds, activeContext, docRev, sessionStack, clipboardAvailable, clipboardRev, hiddenKeys, lastHidden, selectedGuides, selectedAnnotations])

  // Choosing a Draw tool at top level clears the selection (see the hook).
  useClearSelectionOnDrawTool(activeTool, DRAW_TOOLS, activeContext.length > 0, () =>
    setSelection((cur) => (cur.length > 0 ? [] : cur)),
  )

  // ---------------------------------------------------------------- palette: dynamic Model entries
  // Object/group/component/tag names as searchable palette entries. Selecting
  // one "jumps" there: nodes get selected + revealed in the Outliner/Entity
  // Info; tags get revealed + flashed in the Tags panel. Labels match the
  // Outliner exactly (same resolveLabel fallbacks).
  const paletteModelEntries = useMemo((): PaletteEntry[] => {
    const scene = state?.scene
    if (scene == null || sharedTreeIndex === null) return []
    const entries: PaletteEntry[] = []

    // Positional fallback indices ("Object N") must be the Outliner's — the
    // tree numbers nodes within their parent container, not within the flat
    // per-kind id lists these loops iterate.
    const treeIndex = sharedTreeIndex
    const indexOf = (kind: NodeRef['kind'], id: bigint) =>
      treeIndex.get(nodeKey({ kind, id })) ?? 0

    const pushNode = (kind: NodeRef['kind'], id: bigint, label: string, linkedKind: 'object' | 'group' | false = false) => {
      entries.push({
        id: `jump-node:${kind}:${id}`,
        label:
          kind === 'object' || linkedKind === 'object'
            ? t({ comment: 'Command palette entry that jumps to a named object', message: `Object: ${label}` })
            : kind === 'group' || linkedKind === 'group'
              ? t({ comment: 'Command palette entry that jumps to a named group', message: `Group: ${label}` })
              : t({ comment: 'Command palette entry that jumps to a named component instance', message: `Component: ${label}` }),
        description: t`Select it and reveal it in the Outliner.`,
        // oxlint-disable-next-line lingui/no-unlocalized-strings -- palette group ID
        group: 'Model',
        synonyms: [label],
      })
    }
    Array.from(scene.object_ids()).forEach((id) => {
      pushNode('object', id, resolveLabel(scene.object_name(id), undefined, 'object', indexOf('object', id)))
    })
    Array.from(scene.group_ids()).forEach((id) => {
      pushNode('group', id, resolveLabel(scene.group_name(id), undefined, 'group', indexOf('group', id)))
    })
    Array.from(scene.instance_ids()).forEach((id) => {
      pushNode('instance', id, placementLabel(scene, id, indexOf('instance', id)), scene.is_linked(id) ? linkedSetKind(scene, scene.instance_def(id) ?? 0n) : false)
    })

    // Unique tag paths across all nodes (same walk the Tags panel does).
    const seenTags = new Set<string>()
    const allNodes: { kindNum: number; id: bigint }[] = [
      ...Array.from(scene.object_ids()).map((id) => ({ kindNum: 0, id })),
      ...Array.from(scene.group_ids()).map((id) => ({ kindNum: 1, id })),
      ...Array.from(scene.instance_ids()).map((id) => ({ kindNum: 2, id })),
    ]
    for (const { kindNum, id } of allNodes) {
      for (const path of nodeTagPaths(scene, kindNum, id)) {
        const key = tagPathKey(path)
        if (seenTags.has(key)) continue
        seenTags.add(key)
        const tagLabel = path.join(' / ')
        entries.push({
          id: `jump-tag:${key}`,
          label: t({ comment: 'Command palette entry that jumps to a tag; the placeholder is the tag path', message: `Tag: ${tagLabel}` }),
          description: t`Reveal this tag in the Tags panel.`,
          // oxlint-disable-next-line lingui/no-unlocalized-strings -- palette group ID
          group: 'Model',
          synonyms: path,
        })
      }
    }
    return entries
    // docRev: names/tags change on every mutation without changing identity.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [state, sharedTreeIndex, t])

  // Model Health's cheap whole-document summary, once per document change —
  // the status badge and the Outliner icons read it (component-definition
  // members included, which the tessellation-derived watertight map never
  // sees). The full report is the panel's, read only while its window is open.
  const documentHealth = useMemo(
    () => (state === null ? EMPTY_SUMMARY : readHealthSummary(state.scene)),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [state, docRev],
  )
  const objectHealth = useMemo(() => objectHealthStates(documentHealth), [documentHealth])
  const healthSummary = useMemo(() => summarize(documentHealth), [documentHealth])

  /** Active Tags-panel reveal (palette jump); cleared after a short flash. */
  const [revealTag, setRevealTag] = useState<TagReveal | null>(null)
  const revealNonceRef = useRef(0)
  /** Bumped on each Object Info → Materials reveal so the palette scrolls the
   *  swatch into view even when it was already the current material. */
  const [materialRevealNonce, setMaterialRevealNonce] = useState(0)
  /** A Rename command Object Info has yet to act on (a nonce; null once the
   *  panel has focused its name field, so a later remount does not). */
  const [renameRequest, setRenameRequest] = useState<number | null>(null)
  const handleRenameFocused = useCallback(() => setRenameRequest(null), [])

  /** The one "select and reveal" for Object Info's links: bring the tray back,
   *  open the pane, select the target in it, and have the pane expand and
   *  scroll to it. A tag target is a path (selected, parents expanded, row
   *  scrolled into view); a material target is a handle (made the palette's
   *  current material — without picking up the Paint tool — and scrolled
   *  into view). The scene selection is left alone, so Object Info keeps
   *  showing what the person had selected. */
  const revealInTray = useCallback((pane: 'tags' | 'materials', target: string[] | bigint) => {
    showTray()
    if (pane === 'tags' && Array.isArray(target)) {
      setShowTags(true)
      const nonce = ++revealNonceRef.current
      setRevealTag({ key: JSON.stringify(target), nonce, select: true })
      // The flash fades; the selection (the panel's active row) stays.
      setTimeout(() => {
        setRevealTag((cur) => (cur?.nonce === nonce ? null : cur))
      }, 2000)
    } else if (pane === 'materials' && typeof target === 'bigint') {
      setShowMaterials(true)
      setCurrentMaterialId(target)
      setMaterialRevealNonce((n) => n + 1)
    }
  }, [showTray])

  // ---------------------------------------------------------------- document lifecycle events
  // Tells the Scene a lifecycle step for its next event drain
  // (docs/agents/HEW_API.md §4.5): `document_will_save`, `_saved`,
  // `_opened`, `_closed`. The path is the file's on the desktop (a web
  // file handle has none to give); the caller pumps.
  const noteDocumentEvent = useCallback(
    (kind: 'will_save' | 'saved' | 'opened' | 'closed', title: string, ref: FileRef | null, format?: string) => {
      const scene = sceneRef.current
      if (scene === null) return
      const path = typeof ref?.handle === 'string' ? ref.handle : undefined
      scene.note_document_event(kind, title, path, format)
    },
    [],
  )

  // The display units live in Settings, not the document: mirror them into
  // the Scene (what a live `.skp` export opens in, and `units_changed`).
  useEffect(() => {
    const scene = state?.scene
    if (scene === undefined) return
    const mirror = (): void => {
      scene.set_display_units(getLengthUnit())
      pumpEvents(scene)
    }
    mirror()
    return subscribeLengthUnit(mirror)
  }, [state?.scene])

  // The page going away closes its document, for anyone still listening.
  useEffect(() => {
    const onPageHide = (event: PageTransitionEvent): void => {
      // A page kept for the back/forward cache comes back as it was: nothing
      // closed. Only a page that is really going away closes its document.
      if (event.persisted) return
      const scene = sceneRef.current
      if (scene === null) return
      noteDocumentEvent('closed', documentName(docSessionRef.current), docSessionRef.current.currentRef)
      pumpEvents(scene)
    }
    window.addEventListener('pagehide', onPageHide)
    return () => window.removeEventListener('pagehide', onPageHide)
  }, [noteDocumentEvent])

  // ---------------------------------------------------------------- shared reset helper
  // Used by New, Open — loads bytes into the scene and resets all UI state.
  // Seeds the app's hidden-state mirrors (hidden nodes, hidden tag paths)
  // from the document's own registries, and with `push` sends them to the
  // renderer and the kernel's pick/snap exclusion. What a load does, and
  // what an aborted plugin command needs: its abort restores the whole
  // document, view state included (docs/agents/PLUGINS.md "Compounds").
  const reseedHiddenStateFromScene = useCallback(
    (scene: Scene, push = true): { keys: Set<string>; tagPaths: Set<string> } => {
      const keys = seedHiddenKeysFromRegistry(scene)
      setHiddenKeys(keys)
      hiddenKeysRef.current = keys
      const tagPaths = seedHiddenTagPathsFromRegistry(scene)
      setHiddenTagPaths(tagPaths)
      hiddenTagPathsRef.current = tagPaths
      if (push) pushUnionHiddenRef.current(keys, tagPaths)
      return { keys, tagPaths }
    },
    [],
  )
  const reseedHiddenStateRef = useRef(reseedHiddenStateFromScene)
  reseedHiddenStateRef.current = reseedHiddenStateFromScene

  // The two halves of showing a just-loaded document the way its file says,
  // shared by every load: a `.hew` (applyLoadedBytes), and an open or an
  // import, once its document has been swapped in.

  // The section cut and view style the document holds. `section` comes from
  // `readLoadedSection`, called before `notifyLoaded`.
  const applyLoadedView = useCallback((scene: Scene, section: SectionPlaneJson | null) => {
    // Re-establish the loaded plane in the viewport (fires onSectionChanged →
    // writes the same plane back into the kernel; idempotent).
    if (section !== null) viewportApi.current?.setSectionPlane(section)
    // The document's view style (kernel `ViewStyle`): a `.skp`'s backdrop
    // and axes follow the file; a document without one is shown Hew's way.
    const styleJson = scene.view_style_json()
    const style = styleJson === undefined ? null : parseViewStyleJson(JSON.parse(styleJson))
    viewportApi.current?.setViewStyle(style)
    // A document without one starts with the default (axes shown); the last
    // document's View ▸ Axes choice does not carry over.
    setShowAxes(style === null ? true : style.axes)
  }, [])

  // Restore the saved camera view (docs/design/camera.md §5) if the
  // document carries one; absent (every pre-v13 file, or a v13+ document
  // that never saved a view — File ▸ New's blank bytes always land here)
  // falls back to the default framing (zoomExtents for a non-empty model,
  // or the mount-time home view for a blank one). `keepCamera` leaves the
  // view alone.
  const frameLoadedDocument = useCallback((scene: Scene, keepCamera: boolean) => {
    const savedCamera = scene.camera_state()
    if (keepCamera) {
      savedCamera?.free()
    } else if (savedCamera !== undefined) {
      try {
        const applyState = {
          projection: savedCamera.projection() as 'perspective' | 'parallel',
          fovDeg: savedCamera.fov_deg(),
          parallelHeight: savedCamera.parallel_height(),
          eye: [savedCamera.eye_x(), savedCamera.eye_y(), savedCamera.eye_z()] as [number, number, number],
          target: [savedCamera.target_x(), savedCamera.target_y(), savedCamera.target_z()] as [number, number, number],
          up: [savedCamera.up_x(), savedCamera.up_y(), savedCamera.up_z()] as [number, number, number],
        }
        requestAnimationFrame(() => viewportApi.current?.applyCameraState(applyState))
      } finally {
        savedCamera.free()
      }
    } else {
      // Frame the freshly-loaded model (Open / Recover / drag-drop / file
      // association all funnel through here). Empty documents (File ▸ New's
      // blank bytes) keep the framing. Either way the view starts upright.
      const empty = isSceneEmpty(scene)
      requestAnimationFrame(() => {
        viewportApi.current?.setUpright()
        if (!empty) viewportApi.current?.zoomExtents()
      })
    }
  }, [])

  /**
   * The reset half of a load: everything the app resets once a new document
   * is the live one. It runs only after the kernel took the document (a
   * `.hew` through `Scene.load`, an open or an import at its swap), never
   * before: a refused load changes nothing here. `bytes` seeds the scene
   * thumbnail cache (none for a document that has no `.hew` bytes yet).
   */
  const resetForLoadedDocument = useCallback((
    scene: Scene,
    bytes: Uint8Array | null,
    file: LoadedFile | undefined,
    opts: { keepCamera?: boolean; announce?: boolean } | undefined,
    keptCamera: ReturnType<NonNullable<typeof viewportApi.current>['getCameraState']> | undefined,
  ): void => {
    profileSourceRef.current = null
    loadSeqRef.current += 1
    imagePlacementTokenRef.current += 1
    setLibraryEdit(null)
    // Material keys name different materials in the loaded document.
    setCurrentMaterialId(MATERIAL_SENTINEL)
    // Scene.load reuses the WASM Scene handle. A pending Save of the prior
    // document must not bind its old file to this newly loaded document.
    documentGenerationRef.current += 1
    documentIdentityRef.current += 1
    // Any successful load supersedes the welcome screen — e.g. a warm
    // file-association open delivered while it was showing. The ref covers
    // the other ordering: a load that lands while the startup-handoff effect
    // is still awaiting its recovery check must also veto the offer it makes
    // at the end (the state setters alone can't — the later one wins).
    // A document replaced in place: subscribers hear the old one closed
    // and the new one opened (the reset follows in the same drain).
    if (documentLoadedRef.current) noteDocumentEvent('closed', documentName(docSessionRef.current), docSessionRef.current.currentRef)
    // An open or import announces the real document itself, once its
    // report is in hand (`announce: false`).
    if (opts?.announce !== false) {
      noteDocumentEvent(
        'opened',
        file?.name ?? documentName(afterOpen(null, 0)),
        file?.path === undefined ? null : { name: file.name, format: 'hew', handle: file.path },
      )
    }
    documentLoadedRef.current = true
    // A click's toast about the document just replaced (a refusal, a lock
    // hint, a toast with actions that name its things) does not outlive it.
    // Runs before this load raises its own toasts, and leaves sticky
    // (pending) toasts such as Library saves alone.
    setToasts((prev) => prev.filter((t) => t.sticky === true || t.aboveDocument === true || !(t.code === EDIT_CONTEXT_HINT_CODE || isLockToastCode(t.code) || t.actions !== undefined)))
    if (file !== undefined) clearOpenAttempt()
    else forgetSettledFailure()
    // `Scene.load` cleared the `.skp` source, and this is a new document:
    // the one-time `.skp` loss notice is due again (never reset on save).
    skpSourceGenRef.current += 1
    skpNoticeShownRef.current = false
    lastSkpExportVersionRef.current = null
    setSkpNotice(null)
    // What the file carries from a newer Hew: the bar now (its counts are those
    // at load), the leftover dialog once the document is on screen.
    newerWarnedRef.current = false
    const carried = readNewerData(scene)
    newerCarriedRef.current = carried.features.length > 0
    setNewerBar(newerBarFor(carried))
    setOpenNotes(readLoadNotes(scene))
    setLeftoverPrompt(null)
    if (carried.leftovers.length > 0) {
      const seq = loadSeqRef.current
      requestAnimationFrame(() => {
        if (loadSeqRef.current === seq) setLeftoverPrompt(carried.leftovers)
      })
    }
    setDocGeneration((g) => g + 1)
    // A new document starts in normal rendering. Revert keeps the window as
    // it is, so it keeps the person's render mode too.
    if (opts?.keepCamera !== true) setRenderMode('shaded')
    setWelcomeOpen(false)
    setSelection([])
    setActiveContext([])
    // A material id names a palette entry of the outgoing document.
    setCurrentMaterialId(MATERIAL_SENTINEL)
    // The wasm handle is reused and mutated in place across New/Open, so
    // the Scenes controller must be told explicitly that this is a new
    // document (docs/design/scenes.md §5): no active Scene, no drift, no
    // thumbnails carried over — a stale sid could otherwise collide with a
    // same-numbered Scene in the newly opened file.
    scenesRef.current.resetForDocument()
    // Handles are reused across documents: what was hidden last means nothing now.
    setLastHidden([])
    // Seed from the just-loaded document's registries rather than clearing —
    // hidden .skp layers/nodes (or a re-opened .hew with tags/nodes previously
    // hidden via the eye toggle) must come up hidden on first render, not
    // visible.
    const { keys: seededHiddenKeys, tagPaths: seededHiddenTagPaths } = reseedHiddenStateFromScene(scene, false)
    // Also clear the renderer's hidden set: it keys by dense ids that the new
    // document reuses, so stale ids would silently hide (and un-pick) unrelated
    // objects after a load. (No-op if the viewport isn't mounted yet.)
    viewportApi.current?.setHidden([], [])
    const loadedSection = readLoadedSection(scene)
    // Suppress dirty-marking while notifyLoaded triggers handleDocumentChanged;
    // the caller will commit the authoritative afterOpen state (dirty=false).
    suppressDirtyRef.current = true
    try {
      viewportApi.current?.notifyLoaded()
    } finally {
      suppressDirtyRef.current = false
    }
    // Push the seeded hides now that the scene is tessellated (notifyLoaded
    // above), so hidden-by-default tags/nodes take effect on first render
    // instead of waiting for the user to touch an eye toggle.
    pushUnionHiddenRef.current(seededHiddenKeys, seededHiddenTagPaths)
    applyLoadedView(scene, loadedSection)
    // Revert keeps the view it had; otherwise the saved view, or a fit.
    frameLoadedDocument(scene, keptCamera !== undefined)
    // A document with Scenes opens on its first Scene (docs/design/scenes.md
    // §5, playtest; SketchUp's own behavior) — activated instantly, no tween,
    // AFTER the saved-camera/zoom-extents frame above so the Scene's camera
    // (if it captures one) wins. Activation is view state: never dirties.
    requestAnimationFrame(() => {
      scenesRef.current.activateFirstOnLoad()
      if (keptCamera !== undefined) viewportApi.current?.applyCameraState(keptCamera)
    })
    // Scene thumbnail cache (docs/design/scenes.md §5 "Add"): the derived
    // JPEGs live in IndexedDB, keyed by content hash + sid, never in the
    // file itself — restore whatever this exact document's bytes had cached
    // from a prior session. Fire-and-forget: a cache miss/failure just shows
    // placeholders, and must never delay or block the load it rides on.
    if (bytes !== null) {
      void (async () => {
        try {
          const hash = await sha256Hex(bytes)
          const cached = await loadSceneThumbnails(hash)
          if (cached.size > 0) scenesRef.current.mergeThumbnails(cached)
        } catch {
          /* best-effort — placeholders are fine */
        }
      })()
    }
    pumpEvents(scene)
  }, [reseedHiddenStateFromScene, noteDocumentEvent, setLibraryEdit, applyLoadedView, frameLoadedDocument])
  const resetForLoadedDocumentRef = useRef(resetForLoadedDocument)
  resetForLoadedDocumentRef.current = resetForLoadedDocument

  const applyLoadedBytes = useCallback((bytes: Uint8Array, file?: LoadedFile, opts?: { keepCamera?: boolean; announce?: boolean }): boolean => {
    const scene = sceneRef.current
    if (scene === null) return false
    // Revert to Saved reloads the document under the person's feet: the view
    // stays where it is, over the camera the file was saved with.
    const keptCamera = opts?.keepCamera === true ? viewportApi.current?.getCameraState() : undefined
    if (file !== undefined) beginOpenAttempt({ name: file.name, label: file.label, bytes })
    const loaded = loadHewBytes(scene, bytes)
    if (!loaded.ok) {
      lastLoadErrorRef.current = friendlyErrorText(loaded.error)
      if (file !== undefined) noteOpenFailure('Open', loaded.error, { name: file.name, bytes })
      if (loaded.panicked) {
        setKernelPanicked(true)
      }
      // A file that would not open keeps its reason on screen until dismissed.
      if (file !== undefined) toastOpenFailure(friendlyErrorText(loaded.error), !loaded.panicked, parseKernelErrorCode(loaded.error))
      else handleToast(friendlyErrorText(loaded.error))
      return false
    }
    resetForLoadedDocument(scene, bytes, file, opts, keptCamera)
    return true
  }, [handleToast, toastOpenFailure, resetForLoadedDocument])
  // Keep the harness's Open path ( __hew_test.load) pointed at the latest
  // applyLoadedBytes closure.
  applyLoadedBytesRef.current = applyLoadedBytes

  // ---------------------------------------------------------------- unsaved-changes dialog
  // The in-app UnsavedChangesDialog (Lane C, docs/design/v1.1-cycle.md)
  // replaces the native `ask`/`confirm` this guard used to show — it lists
  // the entries since the saved mark AND the non-undoable reasons
  // (Scenes/Library/…), and offers Save (runs the current save flow and
  // only proceeds on success) as a third option alongside Discard/Cancel.
  // Promise-plus-ref-resolver, same shape as promptStlUnits above: the
  // dialog itself is rendered declaratively near the bottom of this
  // component; this bridges that to the imperative call sites (confirmDiscard,
  // the Tauri close guard) that need to await a decision.
  const unsavedChangesResolveRef = useRef<((decision: UnsavedChangesDecision) => void) | null>(null)
  const [unsavedChangesPromptOpen, setUnsavedChangesPromptOpen] = useState(false)

  const requestUnsavedChangesDecision = useCallback((): Promise<UnsavedChangesDecision> => {
    return new Promise((resolve) => {
      // Defense in depth, mirroring promptStlUnits: a clobbered prior
      // prompt resolves 'cancel' rather than hanging forever.
      if (unsavedChangesResolveRef.current !== null) {
        unsavedChangesResolveRef.current('cancel')
      }
      unsavedChangesResolveRef.current = resolve
      setUnsavedChangesPromptOpen(true)
    })
  }, [])

  const resolveUnsavedChangesPrompt = useCallback((decision: UnsavedChangesDecision) => {
    setUnsavedChangesPromptOpen(false)
    const resolve = unsavedChangesResolveRef.current
    unsavedChangesResolveRef.current = null
    resolve?.(decision)
  }, [])

  // ---------------------------------------------------------------- discard guard
  // Returns true if it's safe to proceed (no unsaved changes, the user chose
  // Don't Save, or Save just succeeded). Reads current session state from
  // docSessionRef to stay pure-function-safe.
  const confirmDiscard = useCallback(async (): Promise<boolean> => {
    if (!docSessionRef.current.dirty) return true
    const decision = await requestUnsavedChangesDecision()
    // 'save' arrives only once the dialog's own Save has written the file
    // (UnsavedChangesDialog's onSave below) — saving again here would write
    // it twice, and a document with no file yet would ask where twice.
    return decision !== 'cancel'
  }, [requestUnsavedChangesDecision])

  /** The session with every update already queued applied to it, which
   *  `docSessionRef` (a render behind) may not have yet. */
  const readLatestSession = useCallback((): Promise<DocSessionState> => new Promise((resolve) => {
    setDocSession((session) => {
      resolve(session)
      return session
    })
  }), [])

  // Drop this window's autosave snapshot once its document has actually been
  // discarded (replaced in place, or the window is closing) — a discarded
  // document must not resurface in the next launch's recovery prompt. Called
  // only AFTER the discard is irreversible, never at confirm time: a
  // confirmed-then-cancelled Open leaves the dirty document (and its crash
  // snapshot) untouched. Replace-in-place call sites additionally gate on
  // the pre-replace dirty flag — replacing a clean document discards
  // nothing. A clear only ever removes the copy this window wrote or
  // adopted, never one still waiting to be recovered (see RecoveryStore).
  //
  // Disarms the autosave tick first, then waits out any write already in
  // flight — the shell does not order recovery_write against recovery_clear,
  // so an overlapping clear could strand the discarded snapshot (or half of
  // it) on disk. Also used after Save/Save As: the same ordering guarantee
  // applies to clearing the snapshot of a just-saved document.
  const clearRecoverySnapshot = useCallback(async (): Promise<void> => {
    let generationAtClear = documentGenerationRef.current
    dirtySinceAutosaveRef.current = false
    // Cancel any pending timer outright — a discard/Save has nothing left
    // for it to do, and letting it fire anyway (to find `dirtySinceAutosave
    // Ref.current` already false and no-op) would just be idle wakeups; the
    // next mutation re-arms via `armAutosaveTick`.
    if (autosaveTimerRef.current !== null) {
      clearTimeout(autosaveTimerRef.current)
      autosaveTimerRef.current = null
    }
    await recoveryAdoptRef.current
    const inFlight = autosaveWriteRef.current
    await inFlight
    // A newer write while we awaited means the document changed under us
    // (e.g. a first edit to the replacement document re-armed the tick) —
    // the slot no longer holds the discarded document, so leave it alone.
    if (autosaveWriteRef.current !== inFlight) return
    // So does a change that left the document unsaved. One that left it
    // clean has nothing to keep, and the snapshot must still go.
    while (documentGenerationRef.current !== generationAtClear) {
      generationAtClear = documentGenerationRef.current
      const latest = await readLatestSession()
      if (latest.dirty || autosaveWriteRef.current !== inFlight) return
    }
    await recoveryStoreRef.current.clear().catch(() => { /* best effort */ })
    // Nothing is left unsaved, so a warning about its recovery copy is over.
    recoveryWriteReportRef.current(true)
    // The slot's `.skp` source went with the snapshot: the next autosave of
    // a `.skp` document must write it again.
    persistedSourceGenRef.current = -1
    sourceOnDiskRef.current = false
  }, [readLatestSession])

  // Drop this window's autosave/recovery snapshot the moment the session
  // state transitions dirty → clean, wherever that happens. The common
  // case is `handleDocumentChanged` computing `atSavedMark: true` after an
  // undo (or a run of them) lands back on the saved depth — the document
  // reads clean, but autosave may already have written a snapshot for it
  // while it was still dirty, and nothing else clears it: Save/Open/
  // Import/discard flows each call `clearRecoverySnapshot` at their own
  // choke point, but "the user undid everything" isn't one of them. Left
  // alone, that stale snapshot survives a subsequent clean close (correctly
  // silent — nothing dirty to warn about) and falsely offers recovery on
  // the next launch (the maintainer's repro).
  //
  // `wasDirtyRef` (not `docSessionRef`, which this same render already
  // updated for the CURRENT state) holds the previous render's dirty flag
  // so this only fires on the actual transition, not on every clean
  // render (mount, a fresh document, a page that was never dirty). Runs
  // AFTER `clearRecoverySnapshot`'s own definition so it can close over it
  // directly; `clearRecoverySnapshot` itself is racesafe (it awaits any
  // write still in flight before clearing, and bails if a newer write
  // superseded it — see its own doc comment), so a write that completes
  // after this transition is either awaited-then-cleared or represents a
  // genuinely newer edit and is correctly left alone. `clear()` is a
  // scoped no-op when there's nothing to clear, so redundant calls here
  // (e.g. right after a save flow already cleared it) are harmless.
  const wasDirtyRef = useRef(false)
  useEffect(() => {
    if (wasDirtyRef.current && !docSession.dirty) {
      void clearRecoverySnapshot()
    }
    wasDirtyRef.current = docSession.dirty
  }, [docSession.dirty, clearRecoverySnapshot])

  // Web build: beforeunload can't await a save/discard decision the way
  // the Tauri close guard does, so a dirty document only gets the native
  // "leave site?" prompt above. But when the document is NOT dirty, this
  // is still a real close — best-effort clear this window's snapshot the
  // same way the Tauri close handler does unconditionally, in case the
  // dirty→clean effect above hasn't run yet (e.g. the transition and the
  // unload land in the same tick) or a stale snapshot predates this
  // session's own dirty tracking. Fire-and-forget: unload doesn't wait.
  useEffect(() => {
    const handler = () => {
      if (!docSessionRef.current.dirty) void clearRecoverySnapshot()
    }
    window.addEventListener('beforeunload', handler)
    return () => window.removeEventListener('beforeunload', handler)
  }, [clearRecoverySnapshot])

  // ---------------------------------------------------------------- document lifecycle

  const newDocument = useCallback(async () => {
    if (pulseIfHeld()) return
    const scene = sceneRef.current
    if (scene === null) return
    if (!isPristineDocument(docSessionRef.current, scene)) {
      // Non-pristine (a named file, unsaved edits, or existing geometry):
      // never overwrite it. On the desktop, File ▸ New opens a fresh
      // document window (the macOS staple); the current window keeps its
      // state untouched, so no discard prompt is needed. Only the web
      // build, which can't open OS windows, falls back to replace-in-place.
      // (Note: this is stricter than a bare isSceneEmpty check — a
      // saved-then-emptied document, currentRef set but nothing left in the
      // model, is still not pristine and must not be reused silently.)
      if (isTauri) {
        try {
          const { invoke } = await import('@tauri-apps/api/core')
          await invoke('new_window')
          return
        } catch {
          // fall through to the in-window reset below
        }
      }
      if (!(await confirmDiscard())) return
      // A hold may have begun while the dialog was up.
      if (pulseIfHeld()) return
    }
    // Pristine (or web fallback): reset in place — a pristine document is
    // reused rather than spawning a second empty one.
    const blank = blankBytesRef.current
    if (blank === null) return
    const discardsUnsaved = docSessionRef.current.dirty
    if (applyLoadedBytes(blank)) {
      commitLoadedSession(afterOpen(null, Date.now()))
      if (discardsUnsaved) void clearRecoverySnapshot()
    }
  }, [confirmDiscard, applyLoadedBytes, clearRecoverySnapshot, pulseIfHeld])

  // Show the STL units-chooser modal and resolve with the chosen unit_scale,
  // or null if the user cancels (Escape / backdrop click / Cancel button).
  // A promise-plus-ref-resolver bridges the imperative runImportPick flow
  // below to the declarative modal rendered near the bottom of this
  // component (see the `pendingStlImport` block).
  const promptStlUnits = useCallback((fileName: string): Promise<number | null> => {
    return new Promise((resolve) => {
      // Defense in depth: if a chooser is somehow already open, fail its
      // promise cleanly (null) before taking over the resolver slot, so a
      // clobbered import bails rather than hanging forever.
      if (stlUnitsResolveRef.current !== null) {
        stlUnitsResolveRef.current(null)
      }
      stlUnitsResolveRef.current = resolve
      setPendingStlImport({ name: fileName })
    })
  }, [])

  // The post-pick import steps, shared by openDocument (the unified Open
  // dialog's non-hew branch) and importDocument (File ▸ Import…'s explicit,
  // import-only dialog) — both converge here once a pick is in hand. The
  // caller has already confirmed discard and holds openInFlightRef for the
  // whole gesture; `scene` is the live Scene it captured at the top of that
  // gesture.
  const runImportPick = useCallback(async (scene: Scene, pick: ImportPick): Promise<boolean> => {
    // STL carries no units of its own — ask before doing any blocking work
    // (unlike the other formats, which get no prompt at all). Cancelling
    // here leaves the current document untouched, same as cancelling the
    // file picker.
    let stlUnitScale = 0.001 // unused for non-STL kinds
    if (pick.kind === 'stl') {
      const chosen = await promptStlUnits(pick.name)
      if (chosen === null) return false
      // A hold may have begun while the units dialog was up.
      if (pulseIfHeld()) return false
      stlUnitScale = chosen
    }
    // The same guard an open takes: nothing else replaces or touches the
    // document until the import lands or is refused.
    const release = holdOpen()
    if (release === null) return false

    // Show the overlay BEFORE any blocking work.
    //
    // flushSync forces a synchronous DOM commit so the overlay card is in the
    // DOM immediately, rather than waiting for React's next async render cycle.
    // nextPaint() then waits two animation frames before we freeze the main
    // thread.  One rAF is NOT enough: rAF callbacks run before their frame is
    // painted, so resolving there would let the awaiting continuation start
    // the synchronous import ahead of the paint and the overlay would not
    // show until partway through the freeze.  See nextPaint() in paint.ts.
    //
    // NOTE: the import runs synchronously on the main thread, so the CSS
    // spinner animation will freeze while it parses.  The text message still
    // communicates progress.  True smooth animation would require running the
    // import in a Web Worker (future work — needs a SharedArrayBuffer channel
    // to the WASM module).
    flushSync(() => {
      setImportingName(pick.name)
      setReportOpened(false)
      setIsImporting(true)
    })
    let report: ImportReport
    let discardsUnsaved = false
    try {
      // A save started before this import writes the document it was started
      // on: the import begins once it has ended.
      await savesSettled()
      await nextPaint()
      // First, so the catch below only ever blames this file.
      beginOpenAttempt({ name: pick.name, label: OPEN_FILE_LABELS[pick.kind], bytes: pick.bytes })
      // The kernel builds the imported document on the side and swaps it in
      // only if the import succeeds (`import_as_document`): a refusal leaves
      // the earlier document, its name, its unsaved mark and its recovery
      // snapshot exactly as they were. STL has no internal object names, so
      // name its Objects from the file stem (the picked basename minus the
      // .stl extension); a blank stem falls back to "Imported" in the kernel.
      const stlStem = pick.name.replace(/\.stl$/i, '').trim() || undefined
      discardsUnsaved = docSessionRef.current.dirty
      report = scene.import_as_document(
        pick.kind,
        pick.bytes,
        pick.kind === 'dae' && Object.keys(pick.images).length > 0 ? pick.images : null,
        stlUnitScale,
        stlStem,
      ) as ImportReport
    } catch (err: unknown) {
      noteOpenFailure('Import', err, pick)
      // A wasm trap mid-import (an out-of-memory abort on a model too big
      // for the browser kernel) hands the page to the crash screen inside
      // noteOpenFailure; the toast below is for ordinary refusals.
      handleToast(t`Import failed: ${ph({ reason: friendlyErrorText(err) })}`, undefined, { persistent: true })
      // Nothing else changes: the earlier document is still the live one.
      setIsImporting(false)
      release()
      return false
    }
    try {
      clearOpenAttempt()
      // The imported document is the live one: reset what the app keeps for
      // a document, then tessellate and seed hidden state from the
      // registries the import populated (hidden .skp layers, groups and
      // components come up hidden). A `.skp` brings its section cut and view
      // style along (`applyLoadedView`, in the reset).
      resetForLoadedDocumentRef.current(scene, null, undefined, { announce: false }, undefined)
      // The earlier document is gone: so is its autosave snapshot.
      if (discardsUnsaved) void clearRecoverySnapshot()

      // Commit the session state.
      //
      // afterImport() sets currentRef=null (so Save always prompts — no silent
      // overwrite risk on either WebFileHost or TauriFileHost) and dirty=true.
      // The importedName is used by deriveTitle (window title) and by
      // saveAsDocument's suggested filename.
      commitLoadedSession(afterImport(pick.name, Date.now()))
      // The reset above ran with dirty-marking suppressed: the import's own
      // commit is what schedules the recovery copy of the imported document.
      armAutosaveTick()
      noteDocumentEvent('opened', pick.name, null)
      pumpEvents(scene)

      setImportReport(report)
      const fmt =
        // oxlint-disable-next-line lingui/no-unlocalized-strings -- diagnostic log line, English for the maintainer
        pick.kind === 'gltf' ? 'glTF' : pick.kind === 'skp' ? 'SKP' : pick.kind === 'stl' ? 'STL' : 'DAE'
      LogStore.log.info('app', `Imported ${fmt}: ${report.objects_created} objects (${importLogSplit(report.health.solids, report.health.flat_sheets + report.health.bent_sheets + report.health.cappable + report.health.holes + report.health.mixed + report.health.non_manifold)})`)
      for (const note of importReportLogNotes(report)) LogStore.log.warn('app', `Imported ${fmt}: ${note}`)
      requestAnimationFrame(() => {
        viewportApi.current?.setUpright()
        viewportApi.current?.zoomExtents()
      })
      return true
    } finally {
      // Always clear the overlay and the guard, so they can never get stuck.
      setIsImporting(false)
      release()
    }
  }, [handleToast, clearRecoverySnapshot, promptStlUnits, holdOpen, savesSettled, noteDocumentEvent, armAutosaveTick])

  // The ONE open-skp path: every route that opens a `.skp` as the document's
  // OWN file (File ▸ Open, Open Recent, drag-drop, argv / single-instance /
  // Open With, the web recents shelf) lands here. It steps `Scene.open_skp_*`
  // (the kernel builds the document on the side, imports AND keeps the bytes
  // as the source a later save builds on, and swaps it in at the end; a
  // refusal leaves the earlier document untouched), runs the reset half of a
  // load (notify loaded, seed hidden keys/tags, scenes, the report), and
  // commits `afterOpen` with the container's format — NOT `afterImport`. The
  // result is a clean document titled `Model.skp` whose Save writes the file
  // back in its own container. File ▸ Import… stays runImportPick: additive
  // semantics, no rebinding. Resolves true when the document landed.
  const runOpenSkp = useCallback(async (
    scene: Scene,
    pick: { name: string; bytes: Uint8Array; handle: unknown },
    // Revert to Saved reloads the document in place: `keepCamera` leaves the
    // view where it is (no zoom-to-fit), `silentReport` skips the import
    // report dialog (the person is returning to a file they already opened).
    opts?: { keepCamera?: boolean; silentReport?: boolean },
  ): Promise<boolean> => {
    // The open yields to the event loop between steps, so a second open
    // (a drop, a recent, a path from the shell) could land while the
    // document is half built; refuse it. Every way out of here settles
    // the overlay and the guard.
    // The hold is taken inside the `try` below, so a throw while taking it
    // cannot leak it; `release` is let go last, in every way out.
    let release: (() => void) | null = null
    const keptCamera = opts?.keepCamera === true ? viewportApi.current?.getCameraState() : undefined
    // Ends the overlay. The guard is let go separately, and last on the
    // success path: whatever waited for the document (a queued live-API
    // frame, a plugin command) runs on the opened document, so the session
    // must already have committed it, or the dirty mark of that edit is
    // overwritten by the open's own clean one.
    const settle = () => {
      setIsImporting(false)
      setOpenProgress(null)
    }
    let step: OpenStepProgress
    let report: ImportReport & { container: string }
    // Ends the open the app gives up on. The kernel keeps a begun open until
    // something ends it, and refuses every edit meanwhile. This stands in for
    // a kernel `open_skp_abandon`: a begin that is refused (bytes that are not
    // a .skp) clears the pending open before it parses, stages nothing and
    // leaves the live document alone. Its one gap: the begin first checks for
    // an open plugin compound, so an open abandoned while a plugin is
    // mid-change stays pending until the compound ends.
    const abandonOpen = () => {
      try {
        scene.open_skp_begin(new Uint8Array(0))
      } catch {
        // The refusal is the point.
      }
    }
    try {
      release = holdOpen()
      if (release === null) return false
      flushSync(() => {
        setImportingName(pick.name)
        setReportOpened(true)
        setIsImporting(true)
        setOpenProgress({ phase: 'read', done: 0, total: 0, bytes: pick.bytes.byteLength })
      })
      // A save started before this open writes the document it was started
      // on: the open begins once it has ended.
      await savesSettled()
      await nextPaint()

      // The open runs in steps between paints, so the overlay can say how
      // far it has come: reading the file is the one step that cannot be
      // split; the placements and then the objects come a budget of work
      // at a time (see `Scene.open_skp_step`). The kernel builds the document
      // on the side and swaps it in at the last step, so until then the
      // earlier document is the live one, untouched, and a refusal at any step
      // leaves it, its name, its unsaved mark and its recovery snapshot as they
      // were. Noted before the kernel sees the file: a kernel that dies
      // mid-open never gets as far as a catch below.
      beginOpenAttempt({ name: pick.name, label: OPEN_FILE_LABELS.skp, bytes: pick.bytes })
      LogStore.log.info('app', `Opening SKP: ${formatBytes(pick.bytes.byteLength)}`)
      step = scene.open_skp_begin(pick.bytes) as OpenStepProgress
      while (step.phase !== 'done') {
        flushSync(() => setOpenProgress({ phase: step.phase as OpenProgress['phase'], done: step.done, total: step.total, shapes: step.shapes }))
        await nextPaint()
        step = scene.open_skp_step(OPEN_STEP_BUDGET_MS) as OpenStepProgress
      }
      report = step.report as ImportReport & { container: string }
      flushSync(() => setOpenProgress({ phase: 'view', done: 0, total: 1 }))
      await nextPaint()
      // The file IS this state: its import actions are on the undo stack, but
      // nothing is unsaved. Without the mark the document would read dirty
      // (and Undo-to-clean would never land) right after opening.
      scene.mark_saved()
    } catch (err: unknown) {
      abandonOpen()
      noteOpenFailure('SKP open', err, pick)
      toastOpenFailure(t`Open failed: ${ph({ reason: friendlyErrorText(err) })}`, isKernelRefusal(err), parseKernelErrorCode(err))
      settle()
      release?.()
      return false
    }

    // The new document is the live one: reset what the app keeps for a
    // document, tessellate it and seed hidden state from its registries. The
    // dirty mark is suppressed there: afterOpen owns it. The overlay stays up
    // (its last phase) until the view is ready.
    const discardsUnsaved = docSessionRef.current.dirty
    try {
      try {
        resetForLoadedDocumentRef.current(scene, null, undefined, { keepCamera: opts?.keepCamera, announce: false }, keptCamera)
      } catch (err: unknown) {
        // The kernel has swapped the document in already: the open succeeded
        // and the session is committed below as on any open (so the earlier
        // file binding and dirty mark do not outlive it, and a later Save
        // never writes this document over the old path). A failed reset is
        // not a failed open: no failure toast or report, only the console.
        console.error('SKP open: resetting the app for the opened document failed', err)
      } finally {
        // As on a clean open: the attempt is over and the earlier
        // document's autosave snapshot goes with the document.
        clearOpenAttempt()
        if (discardsUnsaved) void clearRecoverySnapshot()
        settle()
      }
      // The report names the file's own version (`skp2023`), or `skp` for a
      // container file whose year Hew cannot name; an empty or unknown answer
      // is a SketchUp file too, never a Hew one.
      const containerFormat = normalizeDocFormat(report.container)
      const format: DocFormat = containerFormat === 'hew' ? 'skp' : containerFormat
      // A file read only in part is not bound to the document: a Save over it
      // would replace the whole file with the part, so Save asks where.
      const inPart = report.incomplete === true
      const ref: FileRef | null = inPart ? null : { name: pick.name, format, handle: pick.handle ?? null }
      commitLoadedSession(inPart ? afterPartialOpen(pick.name, Date.now()) : afterOpen(ref, Date.now()))
      // The import is done: announce the real document.
      noteDocumentEvent('opened', pick.name, ref, format)
      pumpEvents(scene)
      if (opts?.silentReport !== true || inPart) setImportReport(report)
      const kernelMemory = kernelMemoryBytes()
      LogStore.log.info('app', `Opened SKP: ${report.objects_created} objects (${importLogSplit(report.health.solids, report.health.flat_sheets + report.health.bent_sheets + report.health.cappable + report.health.holes + report.health.mixed + report.health.non_manifold)})${kernelMemory === null ? '' : `; kernel memory ${formatBytes(kernelMemory)}`}`)
      for (const note of importReportLogNotes(report)) LogStore.log.warn('app', `Opened SKP: ${note}`)
      if (isTauri && typeof pick.handle === 'string') {
        const path = pick.handle
        // The shell may hold this window's claim on the path (openPath takes
        // it before the open): a window not bound to the file gives it up.
        if (inPart) lastReportedPathRef.current = null
        if (inPart) {
          import('@tauri-apps/api/core').then(({ invoke }) =>
            invoke('set_document_path', { path: null }).catch(() => { /* older shell — ignore */ })
          ).catch(() => { /* ignore */ })
        }
        pushRecent(path)
      } else if (!isTauri) {
        void recordRecent(pick.bytes, pick.name, 'open', undefined, undefined, undefined, format)
      }
      return true
    } finally {
      release?.()
    }
  }, [toastOpenFailure, clearRecoverySnapshot, noteDocumentEvent, holdOpen, savesSettled, pushRecent])

  // The unified Open dialog: ONE picker accepting `.hew` plus every import
  // format, dispatching on the extension the user picked (see
  // fileHost.ts's openAny doc comment). A `.hew` pick applies directly; every
  // other kind converges on runImportPick, the same post-pick steps
  // importDocument's explicit, import-only dialog feeds.
  const openDocument = useCallback(async () => {
    const scene = sceneRef.current
    if (scene === null || pulseIfHeld()) return
    // Re-entrancy guard: shared with importDocument (see openInFlightRef) —
    // a second gesture started while this one is mid-flight (e.g. Ctrl+K
    // behind the STL units modal) would otherwise orphan it. A ref (not
    // state) so the check is synchronous, before the first await.
    if (openInFlightRef.current || skpOpenStepsRef.current) return
    openInFlightRef.current = true
    try {
      // Reuse THIS window only when it's pristine (see isPristineDocument);
      // otherwise the pick lands in a fresh window on the desktop (Tauri),
      // leaving the current document completely untouched. Only the web
      // build, which can't open OS windows, falls back to a guarded
      // replace-in-place — and only that fallback needs the discard prompt:
      // a pristine reuse discards nothing (dirty is false by definition),
      // and the new-window path never touches this window at all.
      const pristine = isPristineDocument(docSessionRef.current, scene)
      const opensNewWindow = !pristine && isTauri
      if (!pristine && !opensNewWindow) {
        if (!(await confirmDiscard())) return
        if (pulseIfHeld()) return
      }

      let pick: OpenPick | null
      try {
        pick = await fileHostRef.current.openAny()
      } catch (err: unknown) {
        if (err instanceof UnsupportedFileError) {
          if (noticesPackages() && classifyDroppedFile(err.fileName) === 'plugin-package') showPackageNoticeRef.current()
          // oxlint-disable-next-line lingui/no-unlocalized-strings -- app error code identifier
          else handleToast(t`Hew cannot open this kind of file.`, 'UnsupportedFileType')
          return
        }
        handleToast(t`Open failed: ${ph({ reason: friendlyErrorText(err) })}`, undefined, { persistent: true })
        return
      }
      if (pick === null) return // user cancelled — current document unchanged
      // A hold may have begun while the picker was up.
      if (pulseIfHeld()) return

      // Already open in another window? Focus it and stop — never a second
      // window on the same file (a `.hew` or `.skp` pick; an import lands as
      // a new untitled document and has no window to be "already open" in).
      if (
        (pick.kind === 'hew' || pick.kind === 'skp') &&
        typeof pick.handle === 'string' &&
        (await focusExistingWindowFor(pick.handle))
      ) return
      // A hold may have begun during that round trip.
      if (pulseIfHeld()) return

      if (opensNewWindow) {
        // Every Tauri pick (hew or import) carries a real filesystem path —
        // hew's `handle`, import kinds' `path` — so this should always
        // resolve; the fallback below only matters against an older shell.
        const path = pick.kind === 'hew' ? (pick.handle as string | null) : (pick.path ?? null)
        if (typeof path === 'string') {
          try {
            const { invoke } = await import('@tauri-apps/api/core')
            await invoke('open_in_new_window', { path })
            return
          } catch {
            // fall through to the guarded in-place replace below
          }
        }
        if (!(await confirmDiscard())) return
        if (pulseIfHeld()) return
      }

      if (pick.kind === 'hew') {
        const discardsUnsaved = docSessionRef.current.dirty
        const ok = applyLoadedBytes(pick.bytes, {
          name: pick.name,
          label: OPEN_FILE_LABELS.hew,
          path: typeof pick.handle === 'string' ? pick.handle : undefined,
        })
        if (!ok) return
        const openedRef: FileRef = { name: pick.name, format: 'hew', handle: pick.handle }
        commitLoadedSession(afterOpen(openedRef, Date.now()))
        if (discardsUnsaved) void clearRecoverySnapshot()
        if (isTauri && typeof pick.handle === 'string') {
          pushRecent(pick.handle)
          // A file inside the Library folder is the Library item itself.
          await bindLibraryItemRef.current(pick.handle, pick.bytes, openedRef, true)
        } else if (!isTauri) {
          // Web build only — the Tauri desktop shell has its own path-based
          // recents (push_recent above); this is the IndexedDB-backed shelf
          // WelcomeScreen/ShopApp read (io/recents.ts). Fire-and-forget: a
          // lost write here must never interrupt the open that triggered it.
          void recordRecent(pick.bytes, pick.name)
        }
        return
      }

      // A `.skp` picked through Open becomes the document's own file.
      if (pick.kind === 'skp') {
        await runOpenSkp(scene, { name: pick.name, bytes: pick.bytes, handle: pick.handle ?? null })
        return
      }

      await runImportPick(scene, pick)
    } finally {
      openInFlightRef.current = false
    }
  }, [confirmDiscard, applyLoadedBytes, handleToast, clearRecoverySnapshot, runImportPick, runOpenSkp, pulseIfHeld, pushRecent])

  // File ▸ Import…'s explicit, import-only dialog (no `.hew` in its filter) —
  // kept alongside the unified Open dialog above for users who specifically
  // want an import-labeled entry point. Converges on the same runImportPick
  // steps once a pick is in hand.
  const importDocument = useCallback(async () => {
    const scene = sceneRef.current
    if (scene === null || pulseIfHeld()) return
    // Importing into the current document restructures it (new top-level
    // nodes at minimum) — refused outright by the kernel only while a
    // COMPONENT frame is open (`ExplodeSessionScope`; a group-only stack
    // folds the import's products in at close, docs/design/group-session.md).
    // The menu item is disabled for this reason too (see
    // `editGates.canImport`); this re-check covers the keyboard shortcut and
    // command-palette dispatch, which bypass a disabled menu item the same
    // way `handleGroup`/`handleMakeComponent`'s re-checks do for their own
    // gates.
    if (componentFrameOpen) {
      // oxlint-disable-next-line lingui/no-unlocalized-strings -- kernel error code identifier
      handleToast(kernelErrorMessage('ExplodeSessionScope', ''), 'ExplodeSessionScope')
      return
    }
    // Re-entrancy guard: shared with openDocument (see openInFlightRef) — a
    // second gesture started while this one is mid-flight (e.g. Ctrl+K ▸
    // "import" ▸ Enter behind the units modal) would otherwise orphan it,
    // hanging it forever and silently discarding its work. Refuse it. A ref
    // (not state) so the check is synchronous, before the first await.
    if (openInFlightRef.current || skpOpenStepsRef.current) return
    openInFlightRef.current = true
    try {
      // Same pristine-else-new-window rule as openDocument (see
      // isPristineDocument): reuse THIS window only when it's pristine;
      // otherwise the pick lands in a fresh window on the desktop (Tauri),
      // leaving the current document completely untouched. Only the web
      // build, which can't open OS windows, falls back to a guarded
      // replace-in-place — and only that fallback needs the discard prompt
      // (a pristine reuse discards nothing, and the new-window path never
      // touches this window at all).
      const pristine = isPristineDocument(docSessionRef.current, scene)
      const opensNewWindow = !pristine && isTauri
      if (!pristine && !opensNewWindow) {
        if (!(await confirmDiscard())) return
        if (pulseIfHeld()) return
      }

      // Known limitation: openForImport() couples the picker with the file read
      // (and, for COLLADA on the web, a texture-directory picker AFTER the
      // read), so reading a large file happens before the overlay below can
      // appear.  Separating "picker closed" from "bytes read" needs a FileHost
      // API change; until then the overlay covers everything from here on.
      let pick: ImportPick | null
      try {
        pick = await fileHostRef.current.openForImport()
      } catch (err: unknown) {
        if (err instanceof UnsupportedFileError) {
          // oxlint-disable-next-line lingui/no-unlocalized-strings -- app error code identifier
          handleToast(t`Hew cannot open this kind of file.`, 'UnsupportedFileType')
          return
        }
        handleToast(t`Import failed: ${ph({ reason: friendlyErrorText(err) })}`, undefined, { persistent: true })
        return
      }
      if (pick === null) return // user cancelled — current document unchanged
      // A hold may have begun while the picker was up.
      if (pulseIfHeld()) return

      if (opensNewWindow) {
        // Every Tauri import pick carries a real filesystem path (see
        // openDocument's identical comment) — the fallback below only
        // matters against an older shell.
        if (typeof pick.path === 'string') {
          try {
            const { invoke } = await import('@tauri-apps/api/core')
            await invoke('open_in_new_window', { path: pick.path })
            return
          } catch {
            // fall through to the guarded in-place replace below
          }
        }
        if (!(await confirmDiscard())) return
        if (pulseIfHeld()) return
      }

      await runImportPick(scene, pick)
    } finally {
      openInFlightRef.current = false
    }
  }, [confirmDiscard, handleToast, runImportPick, componentFrameOpen, pulseIfHeld])

  // Place Image (File ▸ Import Image…, a picture dropped on the viewport):
  // arm the placement gesture with the picture. Unlike File ▸ Import…, it
  // adds to the current document — nothing is replaced. The picture's size
  // is read from its header first. An unreadable picture is refused with the
  // same words the kernel would use, before anything is decoded. A picture
  // over 64 megapixels is downscaled to a smaller copy and placed, with a
  // note; it is not refused. `at` is a drop point (client pixels): the ghost
  // starts there.
  const startImagePlacement = useCallback(async (fileName: string, bytes: Uint8Array, at?: { clientX: number; clientY: number }) => {
    if (pulseIfHeld()) return
    // The kernel refuses an import while a component is open
    // (ExplodeSessionScope); say so now rather than after two clicks.
    if (componentFrameOpen) {
      // oxlint-disable-next-line lingui/no-unlocalized-strings -- kernel error code
      handleToast(kernelErrorMessage('ExplodeSessionScope', ''), 'ExplodeSessionScope')
      return
    }
    // Latest wins: a slower earlier picture never arms over a later one.
    const token = ++imagePlacementTokenRef.current
    let prepared: Awaited<ReturnType<typeof prepareImageForPlacement>>
    try {
      prepared = await prepareImageForPlacement(bytes, browserImageResizer)
    } catch (err: unknown) {
      if (token !== imagePlacementTokenRef.current) return
      // The browser's own text goes to the log; the toast says what to try.
      LogStore.log.warn('app', `Could not make a smaller copy of ${fileName}: ${friendlyErrorText(err)}`)
      // oxlint-disable-next-line lingui/no-unlocalized-strings -- toast code, not copy
      handleToast(t`Hew couldn’t use “${ph({ name: fileName })}” as a picture. Save it as a PNG or JPEG, or make it smaller, and place it again.`, 'ImageUnusable')
      return
    }
    if (token !== imagePlacementTokenRef.current) return
    // A hold may have begun while the picture was being prepared.
    if (pulseIfHeld()) return
    if (!prepared.ok) {
      handleToast(kernelErrorMessage(prepared.code, ''), prepared.code)
      return
    }
    // A picture this renderer would draw blank is refused before the clicks.
    const shows = await pictureShows(prepared.bytes, prepared.info.format)
    if (token !== imagePlacementTokenRef.current) return
    if (pulseIfHeld()) return
    if (!shows) {
      // oxlint-disable-next-line lingui/no-unlocalized-strings -- kernel error code
      handleToast(kernelErrorMessage('ImageUnreadable', ''), 'ImageUnreadable')
      return
    }
    if (prepared.downscaledFrom !== null) {
      handleToast(t`Using a smaller copy of the picture (it was over 64 megapixels).`)
    }
    // Placing needs the window (D31); a picture refused above left Settings up.
    closeSettings()
    viewportApi.current?.armImagePlacement(
      {
        bytes: prepared.bytes,
        format: prepared.info.format,
        name: pictureName(fileName),
        pixelWidth: prepared.info.width,
        pixelHeight: prepared.info.height,
      },
      at,
    )
  }, [componentFrameOpen, handleToast, pulseIfHeld, t])

  const importImage = useCallback(async () => {
    if (pulseIfHeld()) return
    if (componentFrameOpen) {
      // oxlint-disable-next-line lingui/no-unlocalized-strings -- kernel error code
      handleToast(kernelErrorMessage('ExplodeSessionScope', ''), 'ExplodeSessionScope')
      return
    }
    let picked: { name: string; bytes: Uint8Array } | null
    try {
      picked = (await fileHostRef.current.openImage?.()) ?? null
    } catch (err: unknown) {
      const reason = friendlyErrorText(err)
      handleToast(err instanceof FileReadError
        ? t`Couldn't read that picture. Check that the file is still there, then pick it again.`
        : t`Couldn't open the picture: ${reason}`)
      return
    }
    if (picked === null) return
    if (pulseIfHeld()) return
    await startImagePlacement(picked.name, picked.bytes)
  }, [componentFrameOpen, handleToast, pulseIfHeld, startImagePlacement, t])

  // Scene thumbnail cache (docs/design/scenes.md §5 "Add"): persist the
  // controller's CURRENT thumbnail map under the just-written bytes' own
  // content hash, so a later re-open of this exact save finds them again
  // (`applyLoadedBytes`'s matching load). Re-keys on every save rather than
  // once — an edit since the last save changes the content hash, and Save
  // As always does. Fire-and-forget: never blocks or fails a save.
  const persistSceneThumbnails = useCallback((savedBytes: Uint8Array) => {
    const thumbs = scenesRef.current.thumbnails
    if (thumbs.size === 0) return
    void (async () => {
      try {
        const hash = await sha256Hex(savedBytes)
        await saveSceneThumbnails(hash, thumbs)
      } catch {
        /* best-effort */
      }
    })()
  }, [])

  /** Show the non-blocking "the SketchUp file can't hold everything exactly"
   * notice for a Save / Save As — at most once per document (the flag resets
   * on every document load, never on save; later saves are silent). */
  const noteSkpSimplified = useCallback((simplified: string[], writerNotes: string[] = [], always = false) => {
    if ((simplified.length === 0 && writerNotes.length === 0) || (skpNoticeShownRef.current && !always)) return
    skpNoticeShownRef.current = true
    setSkpNotice({ simplified, writerNotes, offerHewCopy: true })
  }, [])

  // Both return a promise resolving `true` iff the write actually landed —
  // false for a user cancel OR a failure (already toasted) — so the
  // unsaved-changes dialog's Save button can await one and only continue
  // the original discard-triggering action (Close/Open/New/Import) on
  // success. Ordinary trigger sites (menu, shortcut) call these
  // fire-and-forget and ignore the result, exactly as before.
  /** Why the last `saveToRef` failed — the live API reports it to its client. */
  // oxlint-disable-next-line lingui/no-unlocalized-strings -- live-API refusal text, English
  const lastSaveErrorRef = useRef('the document could not be saved')
  // oxlint-disable-next-line lingui/no-unlocalized-strings -- live-API refusal text, English
  const DOC_CHANGED_BEFORE_SAVE = 'the document changed before it could be saved'
  // The write landed, but the window has moved on: the caller must not take
  // the file for the document as it is now (docs/agents/HEW_API.md §7).
  // oxlint-disable-next-line lingui/no-unlocalized-strings -- live-API refusal text, English
  const SAVE_WRITTEN_BUT_STALE = 'the file was written, but it is already out of date: the document changed during the save; save again'
  // oxlint-disable-next-line lingui/no-unlocalized-strings -- live-API refusal text, English
  const SAVE_WRITTEN_BUT_REPLACED = 'the file was written, but it is already out of date: another document replaced this one in the window during the save'
  // Serialize document writes in capture order. Without this, a slow Save A
  // can finish after a newer Save B and overwrite B's current bytes on disk.
  // A failed/cancelled write still releases the queue for the next attempt.
  const documentWriteTailRef = useRef<Promise<void>>(Promise.resolve())
  // Writes not yet finished, and how many were ever queued: what a reader of
  // a document file checks.
  const documentWritesPendingRef = useRef(0)
  const documentWriteCountRef = useRef(0)
  const queueDocumentWrite = useCallback((write: () => Promise<FileRef | null>): Promise<FileRef | null> => {
    documentWritesPendingRef.current += 1
    documentWriteCountRef.current += 1
    const result = documentWriteTailRef.current.then(write)
    const done = (): void => { documentWritesPendingRef.current -= 1 }
    documentWriteTailRef.current = result.then(done, done)
    return result
  }, [])
  /** Resolves once no document write is pending. Callers check
   *  `documentWritesPendingRef` first, so that an idle queue costs no await
   *  (a web permission prompt must follow its click closely). By the time it
   *  resolves, each save has run up to its first await after its write. */
  const documentWritesSettled = useCallback(async (): Promise<void> => {
    while (documentWritesPendingRef.current > 0) await documentWriteTailRef.current
  }, [])

  /** The file the last landed save bound, set ahead of the render that
   *  brings it into `docSession`. */
  const committedSaveRef = useRef<{ ref: FileRef } | null>(null)

  /** The session half of a write that landed on the document it came from. */
  const commitSave = useCallback((ref: FileRef, atSavedMark: boolean): void => {
    const now = Date.now()
    committedSaveRef.current = { ref }
    setDocSession((prev) => {
      const saved = afterSave(ref, now, atSavedMark, prev)
      return atSavedMark ? saved : markNonUndoableDirty(saved, NON_UNDOABLE_REASON.changedDuringSave, now)
    })
    // The work is now safely on disk — drop the autosave snapshot. Called
    // before any further await: the clear must not take a later edit's.
    if (atSavedMark) void clearRecoverySnapshot()
    // Still unsaved: the snapshot must follow the new file binding.
    else scheduleAutosaveTick()
  }, [clearRecoverySnapshot, scheduleAutosaveTick])
  /** A save's answer, read after its last await: true only if the file still
   *  holds the document in this window. Otherwise says why for the live API. */
  const stillSaved = useCallback((scene: Scene, identity: number, point: SavePoint, atSavedMark: boolean): boolean => {
    if (sceneRef.current !== scene || documentIdentityRef.current !== identity) {
      lastSaveErrorRef.current = SAVE_WRITTEN_BUT_REPLACED
      return false
    }
    if (!atSavedMark || movedSince(scene, point, documentGenerationRef.current)) {
      lastSaveErrorRef.current = SAVE_WRITTEN_BUT_STALE
      return false
    }
    return true
  }, [SAVE_WRITTEN_BUT_STALE, SAVE_WRITTEN_BUT_REPLACED])

  /** Writes the document to `ref`, in `ref.format`, and commits the post-save
   * session state. The one save path: Save is this with the document's own
   * ref; the live API's `hew.doc.save` is this with a ref for the path the
   * client named. A document with no file yet saves as Save As does, the
   * format chosen along with the place (SketchUp's File ▸ Save the same).
   * `units` names the display units a SketchUp file opens in, over the
   * file's own (the API's `units`); absent, a save back keeps the file's
   * units and a new file takes the app's. */
  const saveToRef = useCallback(
    async (ref: FileRef | null, units?: string, lost?: Partial<SkpLosses>): Promise<boolean> => {
      // A `.skp` open is still building the document: nothing is written.
      if (skpOpenStepsRef.current) return false
      const scene = sceneRef.current
      if (scene === null) return false
      if (ref === null) return saveAsDocumentRef.current()
      // A window editing a Library item writes the item through the Library.
      let libEdit = libraryEditRef.current !== null && libraryEditRef.current.ref === ref && ref === docSessionRef.current.currentRef ? libraryEditRef.current : null
      // The item's file is gone and another folder is chosen now: the folder
      // listing below cannot tell that the item was deleted.
      let movedAndGone = false
      // The item's file is not in the folder chosen now: it is written where
      // it was opened from, still as a Library item.
      let elsewhere = false
      let savedDir: string | null | undefined
      if (libEdit !== null && isTauri && typeof ref.handle === 'string') {
        // The Library folder may have moved since this window opened.
        const generation = docGenerationRef.current
        const now = await libraryStore().nameForPath(ref.handle)
        const dir = await libraryFolder()
        if (now === null && dir !== libEdit.dir) {
          try {
            const { invoke } = await import('@tauri-apps/api/core')
            await invoke<ArrayBuffer>('read_file', { path: ref.handle })
          } catch {
            movedAndGone = true
            savedDir = dir
          }
        }
        if (docGenerationRef.current !== generation || sceneRef.current !== scene) {
          lastSaveErrorRef.current = DOC_CHANGED_BEFORE_SAVE
          handleToast(t`Save was canceled because the document changed. Try saving again.`)
          return false
        }
        // A file that is not in the folder chosen now is saved where it was
        // opened from. No file at all: the item was deleted, which the check
        // below asks about.
        elsewhere = now !== null ? now !== libEdit.fileName : dir !== libEdit.dir && !movedAndGone
      }
      if (libEdit !== null && !elsewhere) {
        // Saving must not quietly recreate an item that was deleted elsewhere.
        const generation = docGenerationRef.current
        const editName = libEdit.name
        let gone: boolean
        let names: string[] = []
        try {
          names = (await libraryStore().list()).map((f) => f.fileName)
          gone = movedAndGone || !names.includes(libEdit.fileName)
        } catch {
          gone = movedAndGone
        }
        if (movedAndGone) {
          // The same item in the new folder (the folder was moved) is not gone.
          const key = libEdit.fileName.toLowerCase()
          const there = names.find((n) => n.toLowerCase() === key)
          if (there !== undefined) {
            try {
              const bytes = await libraryStore().read(there)
              const found = buildLibraryItem({ fileName: there, size: bytes.length, mtimeMs: 0 }, await readItemSummary(bytes), '')
              if (found.meta.id === libEdit.id) {
                gone = false
                libEdit = { ...libEdit, fileName: there, dir: savedDir }
              }
            } catch {
              /* unreadable: treated as another item */
            }
          }
        }
        if (docGenerationRef.current !== generation || sceneRef.current !== scene) {
          lastSaveErrorRef.current = DOC_CHANGED_BEFORE_SAVE
          handleToast(t`Save was canceled because the document changed. Try saving again.`)
          return false
        }
        if (gone) {
          const saveBack = await new Promise<boolean>((resolve) => setLibraryItemGone({ name: editName, resolve }))
          if (!saveBack) {
            // oxlint-disable-next-line lingui/no-unlocalized-strings -- live-API refusal text, English
            lastSaveErrorRef.current = 'the Library item was deleted, and saving it back was declined'
            return false
          }
          if (docGenerationRef.current !== generation || sceneRef.current !== scene) {
            lastSaveErrorRef.current = DOC_CHANGED_BEFORE_SAVE
            handleToast(t`Save was canceled because the document changed. Try saving again.`)
            return false
          }
          if (movedAndGone) {
            // Another item of that name in the new folder is not overwritten.
            const stem = libEdit.fileName.replace(/\.hew$/, '')
            const taken = new Set(names.map((n) => n.toLowerCase()))
            let fileName = libEdit.fileName
            for (let n = 2; taken.has(fileName.toLowerCase()); n++) fileName = `${stem}-${n}.hew`
            libEdit = { ...libEdit, fileName, dir: savedDir }
          }
        }
      }
      // An open may have begun during the awaits above: the save yields to it.
      if (skpOpenStepsRef.current) return false
      // `Scene.save()` is transparent to an open explode session — it
      // serializes as-if-closed, so saving mid-session needs no special
      // handling here (the session, and its dimming/scoping, is untouched).
      pushCameraStateToScene(scene)
      const identityAtSave = documentIdentityRef.current
      // The first save mints the document's persistent id (a `.skp` save
      // inside `save_skp`); a canceled save leaves it on the document.
      // (An item file never carries one: it is a separate document.)
      if (libEdit === null) scene.ensure_document_id()
      const docGenerationAtMeta = docGenerationRef.current
      noteDocumentEvent('will_save', documentName(docSessionRef.current), ref, ref.format)
      pumpEvents(scene)
      // From here to its last call into the kernel the save is in flight: an
      // open or import that starts meanwhile waits for it (`savesSettled`).
      const endSave = beginSave()
      try {
        // A `.skp` file saves in its own container — NEVER the `.hew` bytes
        // (they would corrupt the file). `save_skp` builds on the file the
        // document came from; the written file becomes the source of the
        // next save only once it is on disk (`commit_skp_save` below).
        let bytes: Uint8Array
        let simplified: string[] = []
        let writerNotes: string[] = []
        const skp = isSkpFormat(ref.format)
        // The save point is read right before the document is serialized,
        // and nothing awaits between the two: an edit made during any later
        // step is not in these bytes.
        let savePoint: SavePoint
        // An ordinary file still has a step to wait for once serialized.
        let stripping: Promise<Uint8Array> | null = null
        if (skp) {
          savePoint = savePointOf(scene, documentGenerationRef.current)
          const out = scene.save_skp(skpTarget(ref.format), units ?? getLengthUnit(), units !== undefined) as SkpWrite
          bytes = out.bytes
          simplified = out.simplified
          writerNotes = out.writer_notes
          // The live API reports them to its client, on every save.
          if (lost !== undefined) Object.assign(lost, { simplified, writer_notes: writerNotes })
        } else if (libEdit !== null) {
          // Closes open sessions, merges the item's `hew.library` keys and
          // restamps its prints, so other documents see it as newer. A plain
          // `save()` would leave the old prints behind.
          // The Library's metadata as it is NOW wins over what this window
          // loaded: a rename or keyword made meanwhile must survive.
          let current: unknown
          try {
            let now: Uint8Array
            if (elsewhere) {
              const { invoke } = await import('@tauri-apps/api/core')
              now = new Uint8Array(await invoke<ArrayBuffer>('read_file', { path: ref.handle }))
            } else {
              now = await libraryStore().read(libEdit.fileName)
            }
            current = (await readItemSummary(now)).doc_attrs?.['hew.library']
          } catch {
            current = undefined // the item is gone (saved back on request): this window's own
          }
          if (docGenerationRef.current !== docGenerationAtMeta || sceneRef.current !== scene) {
            lastSaveErrorRef.current = DOC_CHANGED_BEFORE_SAVE
            handleToast(t`Save was canceled because the document changed. Try saving again.`)
            return false
          }
          savePoint = savePointOf(scene, documentGenerationRef.current)
          bytes = new Uint8Array(scene.extract_document_item(JSON.stringify(metaForEditSave(current, new Date().toISOString()))))
        } else {
          // An ordinary document file never carries a Library item's remote note.
          savePoint = savePointOf(scene, documentGenerationRef.current)
          stripping = withoutRemoteNoteIfAny(new Uint8Array(scene.save()))
          // Reported by the queued write, which may not have started yet.
          stripping.catch(() => {})
          bytes = new Uint8Array()
        }
        // Queued before any further await, so writes land in capture order.
        const newRef = await queueDocumentWrite(async () => {
          if (stripping !== null) bytes = await stripping
          if (libEdit !== null) {
            if (libraryEditRef.current?.ref === ref && (libraryEditRef.current.elsewhere === true) !== elsewhere) {
              setLibraryEdit({ ...libraryEditRef.current, elsewhere })
            }
            if (elsewhere) return fileHostRef.current.save(bytes, ref)
            await libraryStore().write(libEdit.fileName, bytes)
            if (!movedAndGone) return ref
            // Written into another folder: that file is this window's now.
            const path = await libraryStore().itemPath(libEdit.fileName, { edit: true })
            const written = path === null ? ref : { ...ref, name: libEdit.fileName.split('/').pop()!, handle: path }
            if (libraryEditRef.current?.ref === ref) setLibraryEdit({ ...libEdit, ref: written })
            return written
          }
          return fileHostRef.current.save(bytes, ref)
        })
        if (newRef === null) return false // user cancelled
        // A written Library item gets a current thumbnail and "Saved" time,
        // whatever this window holds by now.
        const refreshItemThumbnail = async (): Promise<void> => {
          // A thumbnail would go into the other folder's cache.
          if (libEdit === null || elsewhere) return
          const itemName = await currentLibraryItemName(libEdit)
          renderAndWriteThumbnailRef.current(pushStickyToast(t`Rendering thumbnail for "${itemName}"…`), itemName, bytes, true)
        }
        if (sceneRef.current !== scene || documentIdentityRef.current !== identityAtSave) {
          lastSaveErrorRef.current = SAVE_WRITTEN_BUT_REPLACED
          await refreshItemThumbnail()
          return false
        }
        // The document is now bound to `newRef`: a `.skp` takes the written
        // file as the source of its next save; a `.hew` has none.
        if (skp) scene.commit_skp_save()
        else scene.set_skp_source(undefined)
        skpSourceGenRef.current += 1
        // See `markSavedIfUnmoved`'s doc comment: only claim the kernel's own
        // saved mark when nothing has edited the document since the bytes
        // above were grabbed.
        const atSavedMark = markSavedIfUnmoved(scene, savePoint, documentGenerationRef.current)
        commitSave(newRef, atSavedMark)
        await reportDocumentId()
        noteDocumentEvent('saved', newRef.name, newRef, newRef.format)
        pumpEvents(scene)
        LogStore.log.info('app', `Saved: ${newRef.name}`)
        if ((libEdit === null || elsewhere) && isTauri && typeof newRef.handle === 'string') {
          pushRecent(newRef.handle)
        }
        if (newRef.format === 'hew') persistSceneThumbnails(bytes)
        noteSkpSimplified(simplified, writerNotes)
        await refreshItemThumbnail()
        return stillSaved(scene, identityAtSave, savePoint, atSavedMark)
      } catch (err: unknown) {
        lastSaveErrorRef.current = friendlyErrorText(err)
        handleToast(t`Save failed: ${ph({ reason: friendlyErrorText(err) })}`)
        return false
      } finally {
        endSave()
      }
    },
    [beginSave, handleToast, toastOpenFailure, pushCameraStateToScene, noteSkpSimplified, noteDocumentEvent, reportDocumentId, setLibraryEdit, pushStickyToast, DOC_CHANGED_BEFORE_SAVE, SAVE_WRITTEN_BUT_REPLACED, currentLibraryItemName, queueDocumentWrite, commitSave, stillSaved, pushRecent],
  )

  const saveDocument = useCallback(
    (): Promise<boolean> => (pulseIfHeld() ? Promise.resolve(false) : saveToRef(docSession.currentRef)),
    [docSession.currentRef, saveToRef, pulseIfHeld],
  )

  // Save As's in-app format choice (the native picker follows it). Resolves
  // with the chosen format, or null when the dialog is canceled.
  const promptSaveFormat = useCallback((initial: DocFormat): Promise<SaveFormatAnswer | null> => {
    return new Promise((resolve) => {
      // Defense in depth: fail a still-open prompt cleanly before taking
      // over the resolver slot.
      if (saveFormatResolveRef.current !== null) saveFormatResolveRef.current(null)
      saveFormatResolveRef.current = resolve
      setSaveFormatPrompt({ initial })
    })
  }, [])
  const settleSaveFormat = useCallback((answer: SaveFormatAnswer | null) => {
    const resolve = saveFormatResolveRef.current
    saveFormatResolveRef.current = null
    setSaveFormatPrompt(null)
    resolve?.(answer)
  }, [])

  const saveAsDocument = useCallback(async (): Promise<boolean> => {
    if (pulseIfHeld() || skpOpenStepsRef.current) return false
    const scene = sceneRef.current
    if (scene === null) return false
    // The format comes from the platform's save panel on the desktop (its
    // format list, with the path), from the in-app step in the browser.
    const initial = docSession.currentRef?.format ?? 'hew'
    let format: DocFormat
    let target: string | null = null
    if (hasNativeSavePanel() && fileHostRef.current.writeTo !== undefined) {
      try {
        const name = nameForFormat(documentName(docSessionRef.current), initial)
        const pick = await pickSaveTarget(t`Save As`, name, savePanelFormats(initial), panelIdFor(initial))
        if (pick === null) return false // panel canceled
        format = saveFormatFrom(pick)
        target = pick.path
      } catch (err: unknown) {
        handleToast(t`Save As failed: ${ph({ reason: friendlyErrorText(err) })}`)
        return false
      }
    } else {
      const chosen = await promptSaveFormat(initial)
      if (chosen === null) return false // dialog canceled
      format = chosen.format
    }
    // The dialog may have been open when an open or a plugin command
    // started: it does not write a half-built document, however it was
    // answered.
    if (skpOpenStepsRef.current || pulseIfHeld()) return false
    pushCameraStateToScene(scene)
    const identityAtSave = documentIdentityRef.current
    scene.ensure_document_id()
    // When saving an imported model (currentRef=null, importedName set), suggest
    // the imported filename so the user sees a sensible default in the Save As
    // dialog — its known extension (.skp/.dae/…) swapped for the chosen
    // format's, never stacked (`Model.skp` suggests `Model.hew`).
    const suggestedName = nameForFormat(documentName(docSessionRef.current), format)
    noteDocumentEvent('will_save', documentName(docSessionRef.current), null, format)
    pumpEvents(scene)
    // In flight until its last call into the kernel: an open waits for it.
    const endSave = beginSave()
    try {
      // Read right before serialization (see `saveToRef`).
      const savePoint = savePointOf(scene, documentGenerationRef.current)
      let stripping: Promise<Uint8Array> | null = null
      // `save_skp` builds on the document's source (if any) and stages the
      // written file as the next source; a canceled picker or failed write
      // never commits it, so the source moves only once the write landed.
      let bytes: Uint8Array = new Uint8Array()
      let simplified: string[] = []
      let writerNotes: string[] = []
      if (isSkpFormat(format)) {
        const out = scene.save_skp(skpTarget(format), getLengthUnit(), undefined) as SkpWrite
        bytes = out.bytes
        simplified = out.simplified
        writerNotes = out.writer_notes
      } else {
        // Save As makes an ordinary document: the note of the Library item
        // this one was opened from stays behind (design 7.2).
        stripping = withoutRemoteNoteIfAny(new Uint8Array(scene.save()))
        stripping.catch(() => {})
      }
      const host = fileHostRef.current
      const newRef = await queueDocumentWrite(async () => {
        if (stripping !== null) bytes = await stripping
        return target !== null && host.writeTo !== undefined
          ? host.writeTo(target, bytes, format)
          : host.saveAs(bytes, suggestedName, format)
      })
      if (newRef === null) return false // user cancelled
      if (sceneRef.current !== scene || documentIdentityRef.current !== identityAtSave) {
        lastSaveErrorRef.current = SAVE_WRITTEN_BUT_REPLACED
        return false
      }
      // The document is now bound to `newRef`: a `.skp` takes the written
      // file as the source of its next save; a `.hew` has none.
      if (isSkpFormat(format)) scene.commit_skp_save()
      else scene.set_skp_source(undefined)
      skpSourceGenRef.current += 1
      const atSavedMark = markSavedIfUnmoved(scene, savePoint, documentGenerationRef.current)
      commitSave(newRef, atSavedMark)
      // A copy saved elsewhere is an ordinary document, not the Library item.
      setLibraryEdit(null)
      await reportDocumentId()
      noteDocumentEvent('saved', newRef.name, newRef, newRef.format)
      pumpEvents(scene)
      LogStore.log.info('app', `Saved as: ${newRef.name}`)
      if (isTauri && typeof newRef.handle === 'string') {
        pushRecent(newRef.handle)
      }
      if (format === 'hew') persistSceneThumbnails(bytes)
      // A deliberate choice of format: what it drops is listed every time.
      noteSkpSimplified(simplified, writerNotes, true)
      return stillSaved(scene, identityAtSave, savePoint, atSavedMark)
    } catch (err: unknown) {
      handleToast(t`Save As failed: ${ph({ reason: friendlyErrorText(err) })}`)
      return false
    } finally {
      endSave()
    }
  }, [beginSave, docSession.currentRef, handleToast, pushCameraStateToScene, promptSaveFormat, noteSkpSimplified, noteDocumentEvent, reportDocumentId, queueDocumentWrite, commitSave, stillSaved, SAVE_WRITTEN_BUT_REPLACED, pushRecent])

  // The loss notice's "Save a .hew copy": write the document as `.hew`
  // through the Save As picker WITHOUT rebinding — `currentRef` (and the
  // `.skp` source) stay exactly as they are.
  const saveHewCopy = useCallback(async () => {
    const scene = sceneRef.current
    if (scene === null) return
    pushCameraStateToScene(scene)
    scene.ensure_document_id()
    void reportDocumentId()
    const suggestedName = nameForFormat(documentName(docSessionRef.current), 'hew')
    try {
      const bytes = await withoutRemoteNoteIfAny(new Uint8Array(scene.save()))
      const copy = await fileHostRef.current.saveAs(bytes, suggestedName, 'hew')
      if (copy !== null) {
        setSkpNotice(null)
        handleToast(t`Saved a .hew copy.`)
        LogStore.log.info('app', `Saved a .hew copy: ${copy.name}`)
      }
    } catch (err: unknown) {
      handleToast(t`Save a .hew copy failed: ${ph({ reason: friendlyErrorText(err) })}`)
    }
  }, [handleToast, pushCameraStateToScene, reportDocumentId])

  /** Desktop: when `path` is a file inside the Library folder and its bytes
   * carry a Library id, bind this window to that item so Save writes through
   * the Library. Used by an open by path and by crash-recovery adoption, so a
   * recovered item is never saved as a plain document over its Library file.
   * Called right after the load; a later load drops the binding. */
  const bindLibraryItemForPath = useCallback(
    async (path: string, bytes: Uint8Array, ref: FileRef, announce: boolean): Promise<void> => {
      const scene = sceneRef.current
      const seq = loadSeqRef.current
      let libraryName: string | null
      let dir: string | null
      try {
        libraryName = await libraryStore().nameForPath(path)
        dir = await libraryFolder()
      } catch {
        return
      }
      if (libraryName === null || sceneRef.current !== scene || loadSeqRef.current !== seq) return
      try {
        const summary = await readItemSummary(bytes)
        const item = buildLibraryItem({ fileName: libraryName, size: bytes.length, mtimeMs: 0 }, summary, '')
        // A file with no `hew.library` id is an ordinary document.
        if (item.meta.id !== undefined && loadSeqRef.current === seq) {
          setLibraryEdit({ fileName: libraryName, id: item.meta.id, name: item.displayName, ref, dir })
          if (announce) {
            const itemName = item.displayName
            handleToast(t`Editing "${itemName}" from the Library. Saving updates the Library.`)
          }
        }
      } catch {
        /* unreadable summary: an ordinary document */
      }
    },
    [handleToast, setLibraryEdit],
  )
  bindLibraryItemRef.current = bindLibraryItemForPath
  /** A Library item's bytes without its remote note, for opening it as an
   * ordinary document (design 7.2). When that cannot be done the open fails
   * the way any open does (a refusal toast), and `null` comes back: the
   * document is never opened with the note. */
  const withoutNoteOrReport = useCallback(
    async (bytes: Uint8Array): Promise<Uint8Array | null> => {
      try {
        return await withoutRemoteNote(bytes)
      } catch (err) {
        toastOpenFailure(t`Open failed: ${ph({ reason: friendlyErrorText(err) })}`, isKernelRefusal(err), parseKernelErrorCode(err))
        return null
      }
    },
    [toastOpenFailure],
  )
  // ---------------------------------------------------------------- open by path (Tauri only)
  // Reads the file at `path` and applies it to the CURRENT window
  // unconditionally — no pristine check, no discard guard. Callers must have
  // already established it's safe: openPath below (the pristine-else-
  // new-window branch) after confirming pristine-ness or an explicit discard,
  // or the guaranteed-fresh window a queued open_in_new_window/take_pending_open
  // delivery lands in. Drag-drop, recents, and file-association/second-instance
  // opens hand openPath `.hew` or `.skp` paths (each filters/records only those
  // extensions upstream), but a pick delivered to a new window can be any
  // format the unified Open dialog accepts, so this dispatches on extension
  // the same way openDocument does.
  const openPathInPlace = useCallback(async (path: string): Promise<boolean> => {
    const scene = sceneRef.current
    if (scene === null) return false
    const { invoke } = await import('@tauri-apps/api/core')
    // An open that does not land gives the claim it took back to the
    // document the window still has: the file that document is bound to (or
    // none), so a second open of that file still finds this window.
    const earlierHandle = docSessionRef.current.currentRef?.handle
    const earlierPath = typeof earlierHandle === 'string' ? earlierHandle : null
    // What the window held when this open took its claim: another open that
    // began first (and now holds the document) may have taken one already.
    const claim: { path: string; replaced: string | null } = { path, replaced: earlierPath }
    const takeClaim = (): void => {
      claim.replaced = lastReportedPathRef.current ?? null
      claimsRef.current.push(claim)
      lastReportedPathRef.current = path
      invoke('set_document_path', { path }).catch(() => { /* older shell — ignore */ })
    }
    const giveUpClaim = (): void => {
      // A claim taken since (by an open that landed or is running) is not
      // this open's to undo.
      const chain = claimsRef.current
      const at = chain.indexOf(claim)
      if (at < 0) return
      chain.splice(at, 1)
      // A later open took its claim over this one's: it now stands where
      // this one stood, so it restores what this one had replaced.
      const later = chain[at]
      if (later !== undefined && later.replaced === path) later.replaced = claim.replaced
      if (lastReportedPathRef.current !== path) return
      lastReportedPathRef.current = claim.replaced
      invoke('set_document_path', { path: claim.replaced }).catch(() => { /* ignore */ })
    }
    // A pending save may be writing this very file: read what it leaves.
    // An unreadable file says so through the open-failure path (a window
    // opened only for it hands the failure to its opener) and yields null.
    const readFile = async (): Promise<ArrayBuffer | null> => {
      if (documentWritesPendingRef.current > 0) await documentWritesSettled()
      try {
        return await invoke<ArrayBuffer>('read_file', { path })
      } catch (err) {
        toastOpenFailure(t`Open failed: ${ph({ reason: friendlyErrorText(err) })}`, true, parseKernelErrorCode(err))
        return null
      }
    }
    if (/\.hew$/i.test(path)) {
      // Claim the path in the shell BEFORE the read/apply, so a second open
      // of the same file racing this one focuses this window instead of
      // opening its own copy (`DocumentPaths` in main.rs). Released again if
      // the open fails to land — the session effect never re-reports an
      // unchanged null.
      takeClaim()
      let landed = false
      try {
        const buf = await readFile()
        if (buf === null) return false
        const bytes = new Uint8Array(buf)
        const discardsUnsaved = docSessionRef.current.dirty
        // A Library item opened as a document gives up its remote note (design 7.2).
        const opened = (await noteDroppedFor(path, (p) => libraryStore().nameForPath(p))) ? await withoutNoteOrReport(bytes) : bytes
        // A hold may have begun during the waits above.
        if (pulseIfHeld()) return false
        if (opened !== null && applyLoadedBytes(opened, { name: basenameOf(path), label: OPEN_FILE_LABELS.hew, path })) {
          landed = true
          const openedRef: FileRef = { name: basenameOf(path), format: 'hew', handle: path }
          commitLoadedSession(afterOpen(openedRef, Date.now()))
          if (discardsUnsaved) void clearRecoverySnapshot()
          pushRecent(path)
          // A file inside the Library folder is the Library item itself.
          await bindLibraryItemForPath(path, bytes, openedRef, true)
        }
      } finally {
        if (landed) claimsRef.current = claimsRef.current.filter((c) => c !== claim)
        else giveUpClaim()
      }
      return landed
    }
    if (/\.skp$/i.test(path)) {
      // A `.skp` path opens as the document's own file (Open Recent, drag-
      // drop, argv, Open With, a File ▸ Open pick delivered to a new
      // window): claim the path like `.hew`, release it if the open fails.
      takeClaim()
      let landed = false
      try {
        const buf = await readFile()
        if (buf === null) return false
        if (pulseIfHeld()) return false
        landed = await runOpenSkp(scene, { name: basenameOf(path), bytes: new Uint8Array(buf), handle: path })
      } finally {
        if (landed) claimsRef.current = claimsRef.current.filter((c) => c !== claim)
        else giveUpClaim()
      }
      return landed
    }
    const buf = await readFile()
    if (buf === null) return false
    if (pulseIfHeld()) return false
    const bytes = new Uint8Array(buf)
    const { resolveImportPickFromPath } = await import('./io/tauriFileHost')
    let pick: ImportPick
    try {
      pick = await resolveImportPickFromPath(path, bytes)
    } catch (err: unknown) {
      if (!(err instanceof UnsupportedFileError)) throw err
      // Through the open-failure path, so a window opened only to show this
      // file hands the refusal back to its opener and closes.
      // oxlint-disable-next-line lingui/no-unlocalized-strings -- app error code identifier
      toastOpenFailure(t`Hew cannot open this kind of file.`, true, 'UnsupportedFileType')
      return false
    }
    return runImportPick(scene, pick)
  }, [applyLoadedBytes, clearRecoverySnapshot, runImportPick, runOpenSkp, toastOpenFailure, bindLibraryItemForPath, withoutNoteOrReport, documentWritesSettled, pulseIfHeld, pushRecent])

  // File ▸ Revert to Saved, after its confirmation (and the live API's
  // `hew.doc.revert`, which asks none): read the saved file again, load it
  // into THIS window through the same load an Open uses, and leave the
  // window, camera and panels where they are. A load starts a document with
  // no undo or redo history and no unsaved mark, so both stacks are empty and
  // the document reads clean. The file is read BEFORE anything is replaced,
  // so one that has gone missing leaves the document as it was.
  //
  // A refusal carries its message; `shown` marks one already toasted here (a
  // failed read or load), so the menu path does not say it twice.
  const revertToSaved = useCallback(async (): Promise<
    { ok: true } | { ok: false; message: string; shown?: true }
  > => {
    // A save still writing changes both the file to read and what the checks
    // below see. With no write pending there is no wait here, so a web
    // permission prompt still follows its click.
    let session = docSessionRef.current
    // (A loop: another save can start while the session is being read.)
    while (documentWritesPendingRef.current > 0) {
      await documentWritesSettled()
      session = await readLatestSession()
    }
    const ref = session.currentRef
    const scene = sceneRef.current
    if (!canRevertToSaved(session) || ref === null || scene === null) {
      return { ok: false, message: t`There is nothing to revert.` }
    }
    // The kernel's undo depth moves with every edit: an edit made while the
    // read or a permission prompt is pending changes it, though neither the
    // file nor the dirty flag does.
    const depthAtStart = scene.undo_depth()
    const writesAtStart = documentWriteCountRef.current
    let bytes: Uint8Array
    try {
      if (typeof ref.handle === 'string') {
        const { invoke } = await import('@tauri-apps/api/core')
        bytes = new Uint8Array(await invoke<ArrayBuffer>('read_file', { path: ref.handle }))
      } else {
        // A web file handle: a person's click on Revert is the gesture a
        // permission prompt needs.
        const handle = ref.handle as {
          getFile: () => Promise<File>
          queryPermission?: (d: { mode: 'read' }) => Promise<PermissionState>
          requestPermission?: (d: { mode: 'read' }) => Promise<PermissionState>
        }
        if (handle.queryPermission !== undefined && (await handle.queryPermission({ mode: 'read' })) !== 'granted') {
          await handle.requestPermission?.({ mode: 'read' })
        }
        bytes = new Uint8Array(await (await handle.getFile()).arrayBuffer())
      }
    } catch (err: unknown) {
      const message = friendlyErrorText(err)
      handleToast(t`Revert failed: ${message}`)
      return { ok: false, message, shown: true }
    }
    // The read (or a permission prompt) took time. If the person saved
    // elsewhere, closed, or opened another file meanwhile, this revert is
    // for a document that is gone; and if the document was saved or undone
    // back to clean, there is nothing left to throw away.
    const savedDuringRead = documentWriteCountRef.current !== writesAtStart
    if (savedDuringRead) await documentWritesSettled()
    // Not `docSessionRef`: it is a render behind, and a New or Open made
    // during the read may not have reached it yet.
    const latest = await readLatestSession()
    if (latest.currentRef !== ref || sceneRef.current !== scene || scene.undo_depth() !== depthAtStart) {
      const message = t`Revert canceled: the document changed while the file was being read.`
      handleToast(message)
      return { ok: false, message, shown: true }
    }
    if (!latest.dirty) {
      const message = t`Nothing to revert: the document is already at its saved state.`
      handleToast(message)
      return { ok: false, message, shown: true }
    }
    // The bytes in hand may predate a save made during the read.
    if (savedDuringRead) {
      const message = t`Revert canceled: the document changed while the file was being read.`
      handleToast(message)
      return { ok: false, message, shown: true }
    }
    // A hold may have begun during the waits above.
    if (pulseIfHeld()) return { ok: false, message: t`Revert canceled: the document changed while the file was being read.`, shown: true }
    let landed: boolean
    const editing = libraryEditRef.current
    // The same file again: the paint material in hand stays, if it is in it.
    const paintId = currentMaterialIdRef.current
    const paintName = paintId === MATERIAL_SENTINEL ? undefined : scene.material_info(paintId)?.name()
    if (isSkpFormat(ref.format)) {
      if (skpOpenStepsRef.current) {
        return { ok: false, message: t`Another file is still opening; try again in a moment.` }
      }
      landed = await runOpenSkp(scene, { name: ref.name, bytes, handle: ref.handle }, { keepCamera: true, silentReport: true })
    } else {
      landed = applyLoadedBytes(
        bytes,
        { name: ref.name, label: OPEN_FILE_LABELS.hew, path: typeof ref.handle === 'string' ? ref.handle : undefined },
        { keepCamera: true },
      )
      if (landed) {
        commitLoadedSession(afterOpen(ref, Date.now()))
        // The same file again: still the Library item being edited.
        if (editing !== null && editing.ref === ref) setLibraryEdit(editing)
      }
    }
    if (!landed) return { ok: false, message: t`The saved file could not be loaded.`, shown: true }
    if (paintName !== undefined && scene.material_info(paintId)?.name() === paintName) setCurrentMaterialId(paintId)
    // The unsaved work this replaced is gone: so is its crash snapshot.
    void clearRecoverySnapshot()
    if (isTauri && typeof ref.handle === 'string') {
      pushRecent(ref.handle)
    } else if (!isTauri && !isSkpFormat(ref.format)) {
      void recordRecent(bytes, ref.name)
    }
    handleToast(t`Reverted to the saved file.`)
    return { ok: true }
  }, [applyLoadedBytes, runOpenSkp, clearRecoverySnapshot, handleToast, setLibraryEdit, documentWritesSettled, readLatestSession, t, pulseIfHeld, pushRecent])

  // Tauri-only. The entry point for every "open this path" gesture that can
  // land on a window the user may already be working in: native/in-app "Open
  // Recent", native drag-drop, and a live file-association or second-instance
  // open delivered via the `menu-open-path` listener below (which also covers
  // a warm macOS "open document" Apple event and a native recent-file click —
  // see that listener's own doc comment). It also covers the two
  // guaranteed-fresh-window deliveries in the startup-handoff effect
  // (open_in_new_window's queued path, and a cold-start take_pending_open
  // path): a freshly spawned window is pristine by construction, so the
  // pristine check below reduces to the same in-place apply those deliveries
  // always had — this is not a special case, it just falls out of the rule.
  //
  // Follows the same pristine-else-new-window rule as openDocument (see
  // isPristineDocument): a non-pristine window is never silently replaced —
  // the path opens in a fresh window instead, leaving this window's document
  // completely untouched. Only a pristine reuse (or an invoke failure against
  // an older shell) proceeds to replace in place; the discard prompt is
  // reachable ONLY from that fallback, never from an ordinary new-window open
  // (nothing is discarded when a new window opens).
  /** Opens `path`'s BYTES as an import-shaped copy named `name` — the
   * library Open-as-Document contract in a fresh window (see the pristine
   * route in `onLibraryOpenAsDocument`): Save prompts, no recents entry,
   * no path binding. */
  const openLibraryCopy = useCallback(
    async (path: string, name: string | null) => {
      const scene = sceneRef.current
      if (scene === null) return
      try {
        const { invoke } = await import('@tauri-apps/api/core')
        const buf = await invoke<ArrayBuffer>('read_file', { path })
        const bytes = new Uint8Array(buf)
        // A Library item opened as a copy gives up its remote note (design 7.2, decision 36).
        const noteless = await withoutRemoteNote(bytes)
        // A hold may have begun during the read.
        if (pulseIfHeld()) return
        const ok = applyLoadedBytes(noteless, { name: basenameOf(path), label: OPEN_FILE_LABELS.hew })
        if (ok) commitLoadedSession(afterImport(name ?? t`Library Item`, Date.now()))
      } catch (err) {
        const message = t`Couldn't open the library item: ${ph({ reason: friendlyErrorText(err) })}`
        if (deferOpenFailureRef.current) toastOpenFailure(message, isKernelRefusal(err), parseKernelErrorCode(err))
        else handleToast(message)
      }
    },
    [applyLoadedBytes, handleToast, toastOpenFailure, pulseIfHeld],
  )
  const openLibraryCopyRef = useRef(openLibraryCopy)
  useEffect(() => { openLibraryCopyRef.current = openLibraryCopy }, [openLibraryCopy])

  const openPath = useCallback(async (path: string) => {
    const scene = sceneRef.current
    // An open made inside the window is blocked while the document is held;
    // one from outside waits first (`openFromOutside`).
    if (scene === null || pulseIfHeld()) return
    // Already open in some window (this one included)? Focus it, done.
    if (await focusExistingWindowFor(path)) return
    // A hold may have begun during the await.
    if (pulseIfHeld()) return
    const pristine = isPristineDocument(docSessionRef.current, scene)
    if (!pristine) {
      try {
        const { invoke } = await import('@tauri-apps/api/core')
        await invoke('open_in_new_window', { path })
        return
      } catch {
        // Older shell without the command, or the invoke itself failed —
        // fall through to a guarded in-place replace, same as openDocument.
      }
      if (!(await confirmDiscard())) return
      if (pulseIfHeld()) return
    }
    await openPathInPlace(path)
  }, [confirmDiscard, openPathInPlace, pulseIfHeld])

  // A file the OS or a second launch hands over while a plugin holds the
  // document is kept, and opened when the document is free again, in the
  // order it arrived (lost-actions D22). Cancel frees it too.
  const outsideTailRef = useRef<Promise<void>>(Promise.resolve())
  const outsideWaitingRef = useRef(0)
  const whenFree = useCallback((): Promise<void> => new Promise((resolve) => {
    if (!heldNow()) {
      resolve()
      return
    }
    const unsubscribe = subscribeBusy(() => {
      if (heldNow()) return
      unsubscribe()
      resolve()
    })
  }), [heldNow])
  const openFromOutside = useCallback((path: string): Promise<void> => {
    // Opening needs the window, so Settings closes (D31), but only once the
    // file's turn comes: one that waits leaves it open.
    const open = (): Promise<void> => {
      closeSettings()
      return openPathRef.current(path)
    }
    if (outsideWaitingRef.current === 0 && !heldNow()) return open()
    outsideWaitingRef.current++
    const run = outsideTailRef.current
      .then(async () => {
        await whenFree()
        await open()
      })
      .finally(() => { outsideWaitingRef.current-- })
    outsideTailRef.current = run.catch(() => { /* the caller's to report */ })
    return run
  }, [heldNow, whenFree])

  // ---------------------------------------------------------------- Open Recent (in-app menu; Linux web menu,  port)
  // The recents list is owned by the Rust shell (recents.json). The native
  // macOS/Windows menu has its own "Open Recent" submenu; the in-app web menu
  // (used on Linux + web) reads the list via `get_recents` and re-fetches after
  // any open/save/import (those change the session); `pushRecent` re-reads it too.
  useEffect(() => {
    if (isTauri) void refreshRecents()
  }, [docSession.currentRef, docSession.importedName, refreshRecents])

  // A recent entry can go stale (file moved or deleted since); surface the
  // failure instead of letting the rejection vanish as an unhandled promise —
  // "clicking did nothing" is the worst outcome for a welcome-screen row.
  const openRecent = useCallback((path: string) => {
    openPath(path).catch(() => {
      handleToast(t`Couldn't open ${ph({ fileName: basenameOf(path) })} — the file may have been moved or deleted.`, undefined, { persistent: true })
    })
  }, [openPath, handleToast])

  // ---------------------------------------------------------------- bundled samples
  // Fetched from the app's own assets (app/public/samples/, generated by
  // `cargo run -p kernel --example build_samples`). A sample opens like an
  // import: no file handle, so Save always prompts for a location.
  const openSample = useCallback(async (sample: SampleEntry) => {
    if (pulseIfHeld()) return
    try {
      const res = await fetch(`samples/${sample.file}`)
      if (!res.ok) throw new Error(`HTTP ${res.status}`)
      const bytes = new Uint8Array(await res.arrayBuffer())
      // A hold may have begun during the fetch.
      if (pulseIfHeld()) return
      if (applyLoadedBytes(bytes)) {
        commitLoadedSession(afterImport(sample.title, Date.now()))
        LogStore.log.info('app', `Opened sample ${sample.file}`)
      }
    } catch (err: unknown) {
      handleToast(t`Couldn't open the sample: ${ph({ reason: friendlyErrorText(err) })}`)
    }
  }, [applyLoadedBytes, handleToast, pulseIfHeld])
  const clearRecent = useCallback(() => {
    import('@tauri-apps/api/core')
      .then(({ invoke }) => invoke('clear_recent'))
      .then(() => setRecentFiles([]))
      .catch(() => { /* ignore */ })
  }, [])

  // ---------------------------------------------------------------- offline recents (web build; io/recents.ts)
  // Distinct from recentFiles/openRecent above (Tauri's path-based shell
  // recents.json, re-read from disk): these already carry their bytes,
  // recorded on every successful web-build open (this component's own
  // applyLoadedBytes-adjacent open paths below, and ShopApp.tsx's). Loaded
  // once per welcome-screen showing so a model opened earlier in the SAME
  // session (or in Shop Mode, sharing the one IndexedDB store) shows up.
  const [webRecents, setWebRecents] = useState<RecentEntry[]>([])
  useEffect(() => {
    if (isTauri) return
    listRecents().then(setWebRecents)
  }, [welcomeOpen])

  const openWebRecent = useCallback((entry: RecentEntry) => {
    if (pulseIfHeld()) return
    // A recorded `.skp` re-opens through the open-skp path (no handle: the
    // shelf stores bytes, so Save asks where to write).
    if (entry.format !== undefined && entry.format !== 'hew') {
      const scene = sceneRef.current
      if (scene !== null) void runOpenSkp(scene, { name: entry.name, bytes: entry.bytes, handle: null })
      return
    }
    if (applyLoadedBytes(entry.bytes, { name: entry.name, label: OPEN_FILE_LABELS.hew })) {
      commitLoadedSession(afterImport(entry.name, Date.now()))
      // Bumps the entry back to most-recently-used — the LRU behavior a
      // "recents" list is expected to have, matching ShopApp.tsx's
      // identical re-record-on-reopen choice.
      void recordRecent(entry.bytes, entry.name)
    }
  }, [applyLoadedBytes, runOpenSkp])

  // ---------------------------------------------------------------- recovery prompt actions

  /** Load a claimed snapshot into THIS window's document and session. Shared
   *  by the startup dialog (first/newest snapshot) and by recovery windows
   *  spawned for the remaining snapshots (take_pending_recovery below). */
  const adoptSnapshot = useCallback((snapshot: RecoverySnapshot): boolean => {
    // The snapshot is .hew bytes whatever the document's display name is
    // (an imported "house.skp", a Library item, "Untitled"); only a file
    // extension comes off, so "Plan v1.2" stays whole.
    const stem = snapshot.meta.name.replace(/\.(hew|skp|dae|stl|glb|gltf)$/i, '')
    const baseName = stem === '' ? t`Untitled` : stem
    const name = `${baseName}.hew`
    const ok = applyLoadedBytes(snapshot.bytes, { name, label: OPEN_FILE_LABELS.recovered })
    if (!ok) return false
    const scene = sceneRef.current
    if (scene === null) return false
    const { meta } = snapshot
    // meta.savedAt is when the autosave snapshot was written — the best
    // available lower bound for "edits existed as of here". Always dirty
    // via the 'Recovered document' reason, not `at_saved_mark()`: `Scene.
    // load` is clean-at-depth-0 by kernel default, but this content was
    // never written to the real file, only to the recovery slot.
    // A `.skp` document recovers with the source it persisted beside the
    // snapshot (Scene.load, above, cleared it), so a Save still builds on the
    // original file; bumping the generation re-writes it under this window's
    // own slot on the next autosave.
    scene.set_skp_source(snapshot.source ?? undefined)
    skpSourceGenRef.current += 1
    // The recovered document's format: the source blob holds the file as last
    // opened or saved, so for a SketchUp document it is the authority (it names
    // the file's own version). A Hew document, a missing blob and a blob that
    // does not parse fall back to the recorded format; an old record's
    // `skp2026` reads as the year 2026.
    const recorded = normalizeDocFormat(meta.format)
    let recoveredFormat: DocFormat = recorded
    if (recorded !== 'hew' && snapshot.source !== null) {
      const SceneClass = scene.constructor as unknown as { skp_source_container(b: Uint8Array): string }
      const fromBlob = normalizeDocFormat(SceneClass.skp_source_container(snapshot.source))
      if (fromBlob !== 'hew') recoveredFormat = fromBlob
    }
    const recoveredRef: FileRef | null =
      meta.path !== null ? { name: meta.name, format: recoveredFormat, handle: meta.path } : null
    commitLoadedSession(afterRecovery(recoveredRef, meta.path !== null ? undefined : meta.name, meta.savedAt))
    // Recovering a Library item's own file keeps it the Library item: a Save
    // must go through the Library, never write a plain document over the file.
    if (isTauri && recoveredRef !== null && meta.path !== null && recoveredFormat === 'hew') {
      void bindLibraryItemForPath(meta.path, snapshot.bytes, recoveredRef, false)
    }
    // The recovered document still only exists in the recovery snapshot —
    // the caller re-homes it to this window's own slot (the next autosave
    // tick refreshes it in place); arm the tick so it will actually fire if
    // nothing else changes.
    scheduleAutosaveTick()
    if (snapshot.pathWithheld === true) {
      handleToastRef.current(
        t`Hew can’t save over the original file after this recovery. Save will ask you where to put it.`,
        undefined,
        { persistent: true },
      )
    }
    return true
  }, [applyLoadedBytes, scheduleAutosaveTick, bindLibraryItemForPath])
  const adoptSnapshotRef = useRef(adoptSnapshot)
  useEffect(() => { adoptSnapshotRef.current = adoptSnapshot }, [adoptSnapshot])

  /** Recover the snapshot in `slot` into this window; true once it loaded.
   *  The stored copy is re-homed only then, so one that will not load (a
   *  newer Hew wrote it, or it is damaged) is still there afterwards. */
  const recoverSlot = useCallback(async (slot: string): Promise<boolean> => {
    const snapshot = await recoveryStoreRef.current.claim(slot)
    if (snapshot === null) return false
    if (!adoptSnapshotRef.current(snapshot)) {
      handleToastRef.current(
        t`Hew kept the autosaved copy and will offer it again the next time you open Hew.`,
        undefined,
        { persistent: true },
      )
      return false
    }
    recoveryAdoptRef.current = recoveryStoreRef.current.adopt(slot).catch((error: unknown) => {
      // The copy stays where it was and is offered again.
      LogStore.log.warn('app', `Could not re-home the recovered snapshot: ${error instanceof Error ? error.message : String(error)}`)
    })
    return true
  }, [t])
  const recoverSlotRef = useRef(recoverSlot)
  useEffect(() => { recoverSlotRef.current = recoverSlot }, [recoverSlot])

  const handleRecover = useCallback(() => {
    const listings = recoveryPrompt
    if (listings === null || listings.length === 0 || pulseIfHeld()) return
    void (async () => {
      // One snapshot loads here; every other one opens in its own window
      // (new_window parks the slot for the new webview to claim at mount).
      // Each snapshot is re-homed once it has loaded, so nothing is shadowed,
      // overwritten, or silently discarded — with N crashed documents, all
      // N come back.
      //
      // This window prefers its OWN slot when one exists (the dialog only
      // runs in the window labeled "main"): claiming a different slot while
      // recovery-main.hew still holds an unclaimed document would force the
      // shell's no-clobber fallbacks instead of the clean rename path.
      const ownIdx = listings.findIndex((l) => l.slot === 'main')
      const ordered =
        ownIdx > 0
          ? [listings[ownIdx], ...listings.filter((_, i) => i !== ownIdx)]
          : listings
      const [first, ...rest] = ordered
      // The web build has one window: if the newest copy will not load, the
      // next one is tried, so a bad copy does not hide the ones behind it.
      for (const listing of isTauri ? [first] : ordered) {
        try {
          if (await recoverSlot(listing.slot)) break
        } catch {
          /* claim failed — leave this window blank rather than guessing */
        }
      }
      if (isTauri && rest.length > 0) {
        try {
          const { invoke } = await import('@tauri-apps/api/core')
          for (const listing of rest) {
            await invoke('new_window', { recoverSlot: listing.slot })
          }
        } catch {
          /* window spawn failed — the slots stay on disk for next launch */
        }
      }
    })()
    setRecoveryPrompt(null)
  }, [recoveryPrompt, recoverSlot])

  // Declining recovery (Discard or Esc) is a fresh launch: the Welcome screen
  // the recovery prompt pre-empted is offered now, unless the user turned it
  // off or a document loaded in the meantime (KB-39).
  const offerWelcomeAfterDecline = useCallback(() => {
    if (getShowWelcome() && !documentLoadedRef.current) setWelcomeOpen(true)
  }, [])

  const handleDiscardRecovery = useCallback(() => {
    // The dialog listed every snapshot, so this is an informed Discard All —
    // per-window saves use clear(), which drops only that window's own slot.
    recoveryStoreRef.current.discardAll().catch(() => { /* ignore */ })
    setRecoveryPrompt(null)
    offerWelcomeAfterDecline()
  }, [offerWelcomeAfterDecline])

  // Escape closes the prompt WITHOUT clearing — the snapshot survives and is
  // re-offered next launch, so an accidental keypress can't lose work.
  const handleDismissRecovery = useCallback(() => {
    setRecoveryPrompt(null)
    offerWelcomeAfterDecline()
  }, [offerWelcomeAfterDecline])

  // ---------------------------------------------------------------- undo/redo for Edit menu
  // Tag-visibility resync is NOT called here: it hangs off the viewport's
  // onHistoryChanged (handleHistoryChanged below), the choke point shared by
  // every undo/redo entry point — menu, palette, AND the viewport's own
  // Cmd+Z/Cmd+Shift+Z keydown, which never passes through these handlers.
  const handleUndo = useCallback(() => {
    if (pulseIfHeld()) return
    viewportApi.current?.runUndo()
  }, [])

  const handleRedo = useCallback(() => {
    if (pulseIfHeld()) return
    viewportApi.current?.runRedo()
  }, [])

  // Fired by the viewport after ANY successful undo/redo. Undoing/redoing a
  // tag deletion changes the tag registry (and its hidden flags): re-seed so
  // content hidden solely via a restored hidden tag re-hides — and stays
  // unpickable — no matter which entry point drove the history step.
  const handleHistoryChanged = useCallback(() => {
    resyncTagVisibilityRef.current()
    linkedNoticesRef.current?.historyStepped()
  }, [])

  // ---------------------------------------------------------------- zoom extents
  const handleZoomExtents = useCallback(() => {
    viewportApi.current?.zoomExtents()
  }, [])

  // ---------------------------------------------------------------- glTF export
  /** "Export cages instead" (a Smooth object's cage, not its smooth surface),
   *  chosen in the Export dialog or panel and held across the solid-gating
   *  confirmation step. */
  const exportCagesRef = useRef<boolean | undefined>(undefined)
  const exportGltf = useCallback(async () => {
    const api = viewportApi.current
    if (api === null) {
      handleToast(t`Export failed: viewport not ready.`)
      return
    }
    let bytes: Uint8Array | null
    try {
      bytes = await api.exportGlb(exportCagesRef.current)
    } catch (err: unknown) {
      handleToast(t`Export failed: ${ph({ reason: friendlyErrorText(err) })}`)
      return
    }
    if (bytes === null) {
      handleToast(t`Nothing to export — the model has no visible faces.`)
      return
    }
    // Suggest a name derived from the current document, dropping its file extension.
    const base = documentBaseName(docSessionRef.current)
    try {
      const exportedTo = await writeExport(fileHostRef.current, exportTargetRef, bytes, base, {
        description: t`glTF Binary`,
        ext: 'glb',
        mime: 'model/gltf-binary',
      })
      if (exportedTo !== null) {
        handleToast(t`Exported glTF.`)
        LogStore.log.info('app', `Exported glTF (${bytes.length} bytes)`)
      }
    } catch (err: unknown) {
      handleToast(t`Export failed: ${ph({ reason: friendlyErrorText(err) })}`)
    }
  }, [docSession.currentRef, docSession.importedName, handleToast])

  // ---------------------------------------------------------------- USDZ export
  // Like glTF, USDZ is a visualization/AR format, not a slicer input — no
  // solid-gating dialog, same posture as exportGltf above (module doc,
  // crates/mesh-export's "Non-solid inclusion": Scene::export always
  // includes non-solid geometry, the gating dialogs only ever warn ahead of
  // the STL/3MF slicer formats below).
  const exportUsdz = useCallback(async () => {
    const api = viewportApi.current
    if (api === null) {
      handleToast(t`Export failed: viewport not ready.`)
      return
    }
    let bytes: Uint8Array | null
    try {
      bytes = await api.exportUsdz(exportCagesRef.current)
    } catch (err: unknown) {
      handleToast(t`Export failed: ${ph({ reason: friendlyErrorText(err) })}`)
      return
    }
    if (bytes === null) {
      handleToast(t`Nothing to export — the model has no visible faces.`)
      return
    }
    // Suggest a name derived from the current document, dropping its file extension.
    const base = documentBaseName(docSessionRef.current)
    try {
      const exportedTo = await writeExport(fileHostRef.current, exportTargetRef, bytes, base, {
        // oxlint-disable-next-line lingui/no-unlocalized-strings -- file-format name
        description: 'USDZ',
        ext: 'usdz',
        mime: 'model/vnd.usdz+zip',
      })
      if (exportedTo !== null) {
        handleToast(t`Exported USDZ.`)
        LogStore.log.info('app', `Exported USDZ (${bytes.length} bytes)`)
      }
    } catch (err: unknown) {
      handleToast(t`Export failed: ${ph({ reason: friendlyErrorText(err) })}`)
    }
  }, [docSession.currentRef, docSession.importedName, handleToast])

  // ------------------------------------------------- slicer exports (STL/3MF)
  // Non-solid objects pending the solid-gating confirmation, plus which
  // format's export is waiting on it; null = no dialog. STL and 3MF feed
  // slicers, so both warn — never repair (rule 4) — when any exported object
  // is not a watertight solid.
  const [solidWarning, setSolidWarning] = useState<
    { format: 'stl' | '3mf'; names: string[]; ids: bigint[] } | null
  >(null)

  /** Curve resolution (segments per full turn; 0 = stored facets) chosen in
   *  the Export dialog, held across the solid-gating confirmation step. */
  const stlSegmentsRef = useRef(48)

  /** The actual export — runs directly when all objects are solid, or after
   *  "Export Anyway" in the gating dialog. */
  const doExportStl = useCallback(async () => {
    const api = viewportApi.current
    if (api === null) {
      handleToast(t`Export failed: viewport not ready.`)
      return
    }
    let bytes: Uint8Array | null
    try {
      bytes = await api.exportStl(stlSegmentsRef.current, exportCagesRef.current)
    } catch (err: unknown) {
      handleToast(t`Export failed: ${ph({ reason: friendlyErrorText(err) })}`)
      return
    }
    if (bytes === null) {
      handleToast(t`Nothing to export — the model has no visible faces.`)
      return
    }
    // Suggest a name derived from the current document, dropping its file extension.
    const base = documentBaseName(docSessionRef.current)
    try {
      const exportedTo = await writeExport(fileHostRef.current, exportTargetRef, bytes, base, {
        description: t`STL (Binary)`,
        ext: 'stl',
        mime: 'model/stl',
      })
      if (exportedTo !== null) {
        handleToast(t`Exported STL.`)
        LogStore.log.info('app', `Exported STL (${bytes.length} bytes)`)
      }
    } catch (err: unknown) {
      handleToast(t`Export failed: ${ph({ reason: friendlyErrorText(err) })}`)
    }
  }, [docSession.currentRef, docSession.importedName, handleToast])

  /** The actual 3MF export — runs directly when all objects are solid, or
   *  after "Export Anyway" in the gating dialog. */
  const doExport3mf = useCallback(async () => {
    const api = viewportApi.current
    if (api === null) {
      handleToast(t`Export failed: viewport not ready.`)
      return
    }
    let bytes: Uint8Array | null
    try {
      bytes = await api.export3mf(exportCagesRef.current)
    } catch (err: unknown) {
      handleToast(t`Export failed: ${ph({ reason: friendlyErrorText(err) })}`)
      return
    }
    if (bytes === null) {
      handleToast(t`Nothing to export — the model has no visible faces.`)
      return
    }
    // Suggest a name derived from the current document, dropping its file extension.
    const base = documentBaseName(docSessionRef.current)
    try {
      const exportedTo = await writeExport(fileHostRef.current, exportTargetRef, bytes, base, {
        // oxlint-disable-next-line lingui/no-unlocalized-strings -- file-format name
        description: '3MF',
        ext: '3mf',
        mime: 'model/3mf',
      })
      if (exportedTo !== null) {
        handleToast(t`Exported 3MF.`)
        LogStore.log.info('app', `Exported 3MF (${bytes.length} bytes)`)
      }
    } catch (err: unknown) {
      handleToast(t`Export failed: ${ph({ reason: friendlyErrorText(err) })}`)
    }
  }, [docSession.currentRef, docSession.importedName, handleToast])

  /** Entry point (Export dialog, STL/3MF formats): gate on solid status
   *  first. STL carries its chosen curve resolution (segments per turn)
   *  into `stlSegmentsRef`, held across the confirmation step. */
  const exportSolidGated = useCallback(async (format: 'stl' | '3mf', stlSegmentsPerTurn?: number) => {
    if (stlSegmentsPerTurn !== undefined) stlSegmentsRef.current = stlSegmentsPerTurn
    const scene = sceneRef.current
    const offenders = scene !== null ? collectNonSolidObjects(scene) : []
    if (offenders.length > 0) {
      setSolidWarning({ format, names: offenders.map((o) => o.name), ids: offenders.map((o) => o.id) })
      return
    }
    await (format === 'stl' ? doExportStl() : doExport3mf())
  }, [doExportStl, doExport3mf])

  // ---------------------------------------------------------------- unified Export dialog
  // File ▸ Export… opens ONE dialog with a Format select (glTF/STL/3MF/USDZ) —
  // the dialog's Export dispatches to the picked format; the slicer formats'
  // solid-gating dialog remains the follow-on step (chain unchanged).
  const [exportDialogOpen, setExportDialogOpen] = useState(false)
  const [printDialogOpen, setPrintDialogOpen] = useState(false)

  // ---------------------------------------------------------------- "Open on Phone" (docs/design/shop-mode.md §4)
  const [phoneShareOpen, setPhoneShareOpen] = useState(false)

  // The bytes+name PhoneShareDialog serializes and sends to the shell,
  // read once when the dialog mounts — the exact same `pushCameraStateToScene`
  // + `scene.save()` pair `saveDocument`/`saveAsDocument` use, and the same
  // base-name-plus-`.hew` derivation `saveAsDocument` suggests for `.hew`,
  // so the phone receives precisely what a real Save would have written.
  const getPhoneShareDocument = useCallback((): PhoneShareDocument | null => {
    const scene = sceneRef.current
    if (scene === null) return null
    pushCameraStateToScene(scene)
    // A shared document carries its id, so Shop Mode's per-document state
    // keys on the same identity as this one.
    scene.ensure_document_id()
    void reportDocumentId()
    const bytes = new Uint8Array(scene.save())
    // Always `.hew` bytes (a `.skp` document included), named `<base>.hew`.
    const name = nameForFormat(documentName(docSessionRef.current), 'hew')
    return { bytes, name }
  }, [pushCameraStateToScene, reportDocumentId])

  // File ▸ Open on Phone… is disabled on an empty document (nothing worth
  // sharing) — re-derived on every `docRev` bump (the same "something in
  // the document changed" signal the tree/tag panels re-read on), so a
  // draw/undo/redo on a previously-blank document flips it live rather
  // than only at the next unrelated re-render.
  const phoneShareDisabled = useMemo(() => {
    const scene = sceneRef.current
    return scene === null || isSceneEmpty(scene)
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [docRev])

  // -------------------------------------------------------------------- 3D Text
  // Draw ▸ 3D Text… (docs/design/3d-text.md): the dialog resolves text/font/
  // height/depth; OK lays out the glyph run (font-aware, app-side) and hands
  // the plain-geometry result to the viewport, which arms a placement tool —
  // the dialog and this handler never touch the kernel directly.
  const [textDialogOpen, setTextDialogOpen] = useState(false)

  // 3D Text placement is one of the ops the kernel refuses outright while a
  // COMPONENT frame is open (`ExplodeSessionScope`: placing a component
  // instance is exactly the "instance placement" a definition — flat, no
  // sessions inside it — can't host). A group-only stack folds the placed
  // text in at close instead (docs/design/group-session.md), so this only
  // gates on `componentFrameOpen`. Gating the dialog's OPEN keeps the user
  // from ever reaching the refusal in normal use; both the MenuBar item
  // (disabled via `editGates.canDrawText`) and the command-palette/native-
  // menu dispatch route through this one function.
  const openTextDialog = useCallback(() => {
    if (pulseIfHeld()) return
    if (componentFrameOpen) {
      // oxlint-disable-next-line lingui/no-unlocalized-strings -- kernel error code identifier
      handleToast(kernelErrorMessage('ExplodeSessionScope', ''), 'ExplodeSessionScope')
      return
    }
    setTextDialogOpen(true)
  }, [componentFrameOpen, handleToast])

  const handleTextPlace = useCallback((result: TextDialogResult) => {
    if (pulseIfHeld()) return
    setTextDialogOpen(false)
    const { text, font, heightMeters, depthMeters } = result
    const contours = layoutGlyphRun(font.font, text, heightMeters)
    if (contours.length === 0 || !contours.some((c) => c.fill)) {
      handleToast(t`Nothing to place — the text has no visible strokes at this size.`)
      return
    }
    imagePlacementTokenRef.current += 1
    const label = text.replace(/\s+/g, ' ').trim()
    viewportApi.current?.armTextPlacement({
      contours,
      scale: heightMeters / font.font.unitsPerEm,
      depth: depthMeters,
      name: `3D Text "${label}"`,
    })
  }, [handleToast])

  // -------------------------------------------------------------------- Library
  // The Library dialog (`LibraryDialog.tsx`) only reports intent — every
  // action that actually touches the open document or the storage seam is
  // wired here (the "later integration wave" its own doc comment names).

  /** "Inserting <name>…" pill (frame 1c) shown while a one-shot placement is
   * armed; cleared by the arm callback on both cancel and commit. */
  const [insertingItem, setInsertingItem] = useState<string | null>(null)
  // Arming a NEW placement cancels the previous tool, whose onDone fires
  // during the takeover — a generation stamp keeps that late callback from
  // clearing the pill the new placement just set (adversarial review S13).
  const insertingGenRef = useRef(0)

  /** What the SaveToLibraryPopover is currently prompting for — a single
   * structural selection (ContextualDock's `save-to-library` verb) or the
   * whole document (File ▸ Save to Library…). `null` = popover closed. */
  const [saveToLibraryTarget, setSaveToLibraryTarget] = useState<
    | { kind: 'selection'; nodeKinds: Uint8Array; nodeIds: BigUint64Array; defaultName: string }
    | { kind: 'document'; defaultName: string }
    | {
        /** A profile item (Fillet's More shapes menu, a built-in's copy, or an
         *  edited profile document). `build` makes the item bytes for the
         *  `hew.library` metadata the save mints. */
        kind: 'profile'
        defaultName: string
        build: (meta: Record<string, unknown>) => Promise<Uint8Array | null> | Uint8Array | null
        rows: Array<{ label: string; value: string }>
        /** The item an edited profile was opened from, to overwrite. */
        replace?: { fileName: string; id: string; name: string; meta: LibraryItemMeta }
      }
    | null
  >(null)
  /** The profile item this window's document was opened from ("Open for
   *  editing"), for Library ▸ Save's "Replace" offer. Cleared on any load. */
  const profileSourceRef = useRef<{ fileName: string; id: string; name: string; meta: LibraryItemMeta } | null>(null)

  /** The linked copy being promoted to a component (Make component), awaiting
   * its name. `null` = prompt closed. */
  /** A Subtract waiting for the scope strip's answer ("Cut all N copies" or "Only this one"). */
  const [cutScope, setCutScope] = useState<{ op: number; nodes: NodeRef[]; copies: number } | null>(null)
  // The strip belongs to the selection it was opened for.
  // It also goes when the document changes under it (undo, redo, any edit),
  // since the copy count it quotes may no longer be true.
  useEffect(() => {
    setCutScope(null)
  }, [selectedIds, docRev])

  const [promoteTarget, setPromoteTarget] = useState<{ instance: bigint; defaultName: string } | null>(null)
  // The prompt goes with its copy (Undo, a plugin, another document).
  useEffect(() => {
    setPromoteTarget((target) =>
      target !== null && sceneRef.current?.node_is_live(2, target.instance) === false ? null : target)
  }, [docRev])

  /** Lightweight per-item summary for the command palette's dynamic 'Library'
   * group (frame 1e) — NOT the full `LibraryItem` the dialog builds (no
   * thumbnail, no content hash): the palette only ever needs a label, a
   * category, and enough provenance to show "N in this model". */
  interface LibraryIndexEntry {
    fileName: string
    displayName: string
    category: LibraryCategory
    sourceId: string | null
    keywords: string[]
  }
  const [libraryIndex, setLibraryIndex] = useState<LibraryIndexEntry[]>([])
  const libraryIndexLoadedRef = useRef(false)

  const loadLibraryIndex = useCallback(async () => {
    const store = libraryStore()
    if (!store.available()) return
    try {
      const files = await store.list()
      const built: LibraryIndexEntry[] = []
      for (const file of files) {
        try {
          const bytes = await store.read(file.fileName)
          const summary = await readItemSummary(bytes)
          // contentHash is unused by the palette (only the dialog's
          // materialInPalette/placement-count lookups need it) — '' avoids
          // an unnecessary SHA-256 pass over every item on every reload.
          const item = buildLibraryItem(file, summary, '')
          built.push({
            fileName: file.fileName,
            displayName: item.displayName,
            category: item.category,
            sourceId: item.meta.id ?? null,
            keywords: item.meta.keywords ?? [],
          })
        } catch {
          // Unparsable file — a browser-detail-pane concern (it shows an
          // error tile); the palette just omits it.
        }
      }
      setLibraryIndex(built)
    } catch {
      // best effort — a listing failure just leaves the palette's Library
      // group empty, same as an empty library folder.
    }
  }, [])

  // Loaded lazily (first palette or dialog open), then kept fresh via the
  // store's own change subscription (a save/rename/delete from this window
  // OR another one — cross-window Library edits are real on desktop).
  useEffect(() => {
    if (!isTauri) return
    return libraryStore().subscribe(() => {
      void loadLibraryIndex()
    })
  }, [loadLibraryIndex])
  useEffect(() => {
    if (!paletteOpen && !showLibrary) return
    if (libraryIndexLoadedRef.current) return
    libraryIndexLoadedRef.current = true
    void loadLibraryIndex()
  }, [paletteOpen, showLibrary, loadLibraryIndex])

  // The Settings page of the new layout (Windows, Linux and web). The ref is
  // for handlers registered once, and changes with the state.
  const [settingsOpen, setSettingsOpen] = useState(false)
  const settingsOpenRef = useRef(false)
  /** The page shown last, for the next opening (D27). */
  const settingsPageRef = useRef<PageId>('general')
  const rememberSettingsPage = useCallback((page: PageId) => { settingsPageRef.current = page }, [])
  /** Web: a history entry of ours is standing, so Back closes Settings (D28). */
  const settingsHistoryRef = useRef(false)
  /** `popstate` events still to come from our own `history.back()`. */
  const settingsOwnPopsRef = useRef(0)

  // ---------------------------------------------------------------- settings
  // Settings open as a page covering this window, except on the macOS
  // desktop, where they are a separate OS window (macOS expects one).
  const openSettings = useCallback(() => {
    if (isTauri && isMac) {
      // Created by the shell (open_settings_window) rather than the JS
      // WebviewWindow API, so the capability set carries no window-creation
      // grants — a compromised webview must not be able to mint windows.
      import('@tauri-apps/api/core')
        .then(({ invoke }) => invoke('open_settings_window'))
        .catch(() => { /* ignore */ })
      return
    }
    if (settingsOpenRef.current) return
    settingsOpenRef.current = true
    // Settings take the keyboard, so Fly ends.
    if (flyModeRef.current !== 'off') viewportApi.current?.setFlyLatched(false)
    if (!isTauri) {
      history.pushState({ hewSettings: true }, '')
      settingsHistoryRef.current = true
    }
    setSettingsOpen(true)
  }, [])

  /** Closes the page: by its back button or Esc, and for whatever needs the
   *  window (D31). Does nothing when it is not open. */
  const closeSettings = useCallback(() => {
    if (!settingsOpenRef.current) return
    settingsOpenRef.current = false
    setSettingsOpen(false)
    if (settingsHistoryRef.current) {
      settingsHistoryRef.current = false
      settingsOwnPopsRef.current += 1
      history.back()
    }
  }, [])

  // Web: the browser's Back button closes Settings, leaving whatever is drawn
  // above it.
  useEffect(() => {
    if (isTauri) return
    const onPopState = (): void => {
      if (settingsOwnPopsRef.current > 0) {
        settingsOwnPopsRef.current -= 1
        return
      }
      if (!settingsHistoryRef.current) return
      settingsHistoryRef.current = false
      settingsOpenRef.current = false
      setSettingsOpen(false)
    }
    window.addEventListener('popstate', onPopState)
    return () => window.removeEventListener('popstate', onPopState)
  }, [])

  // `hew.library` source_id -> live placement count in the open document,
  // for the dialog's "In this model" scope AND the palette's "N in this
  // model" description line. Re-read on every docRev (an insert/undo/redo
  // changes this) rather than incrementally tracked — the wasm call is a
  // cheap document-registry walk, not a re-tessellation.
  // Every "open the Library" entry point (menu, rail, palette, ⇧L). On the
  // desktop shell this opens/focuses the REAL native Library window (the
  // Settings-window pattern, resizable); the web build keeps its in-app
  // modal.
  const libraryRefreshRef = useRef<() => void>(() => {})
  const openLibraryEntry = useCallback(() => {
    if (isTauri) {
      void import('@tauri-apps/api/core').then(({ invoke }) => invoke('open_library_window'))
      // The Library is its own window there, so this document's panel
      // state never changes: ask for the check an opening panel gets, which
      // is when a change made to the folder by hand is noticed.
      libraryRefreshRef.current()
    } else {
      setShowLibrary((v) => !v)
    }
  }, [])

  // `open-plugins` opens (never closes) the Library on its Plugins side.
  const openPluginsEntry = useCallback(() => {
    if (isTauri) {
      void import('@tauri-apps/api/core').then(({ invoke }) => invoke('open_library_window', { side: 'plugins' }))
      libraryRefreshRef.current()
    } else {
      setShowLibrary(true)
      setLibrarySideRequest((prev) => ({ side: 'plugins', seq: (prev?.seq ?? 0) + 1 }))
    }
  }, [])

  // A plugin package handed to this window is never read or staged: it says
  // where plugins are installed from (D26). A modal sheet stays in front.
  const [afterSheets] = useState(createAfterModalSheets)
  useEffect(() => () => afterSheets.cancel(), [afterSheets])
  const showPackageNotice = useCallback(() => {
    handleToast(t`Plugins are installed from the Library.`, undefined, {
      actions: [{ label: t`Open Plugins`, run: () => afterSheets.run(() => { closeSettings(); openPluginsEntry() }) }],
      aboveDocument: true,
    })
  }, [handleToast, afterSheets, openPluginsEntry, closeSettings, t])
  const showPackageNoticeRef = useRef(showPackageNotice)
  showPackageNoticeRef.current = showPackageNotice

  const libraryPlacements = useMemo((): Record<string, number> => {
    const scene = state?.scene
    if (scene == null) return {}
    try {
      return JSON.parse(scene.library_placements_json()) as Record<string, number>
    } catch {
      return {}
    }
    // docRev: an insert/undo/redo changes placement counts without changing
    // scene identity.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [state, docRev])

  // Library updates (v1.5 OW-2): where every part that came from the Library
  // stands against the item in the Library now. Checked after a document
  // opens, when the Library changes, and when the Library or the Components
  // panel opens (see useLibraryLinks); Settings ▸ Folders turns the automatic
  // checks and the bar off (a panel or the Save popover still checks).
  const checkLibraryUpdates = useCheckLibraryUpdates()
  // Placement counts are scoped to an open session, so while one is open the
  // last answer from outside it stands.
  const hasLibraryPlacements = Object.keys(libraryPlacements).length > 0
  const hadLibraryPlacementsRef = useRef(hasLibraryPlacements)
  if (sessionStack.length === 0) hadLibraryPlacementsRef.current = hasLibraryPlacements
  const libLinks = useLibraryLinks({
    scene: state?.scene ?? null,
    docRev,
    docGeneration,
    enabled: checkLibraryUpdates,
    sessionOpen: sessionStack.length > 0,
    openedKey: (showLibrary ? 1 : 0) + (showComponents ? 2 : 0),
    hasLinks: hasLibraryPlacements || (sessionStack.length > 0 && hadLibraryPlacementsRef.current),
  })
  libraryRefreshRef.current = () => void libLinks.refreshNow()
  const libraryItemStates = useMemo(() => itemStates(libLinks.links), [libLinks.links])
  const [libraryReviewOpen, setLibraryReviewOpen] = useState(false)
  const [libraryOutcome, setLibraryOutcome] = useState<{ outcome: UpdateOutcome; links: LibraryLink[] } | null>(null)
  const libraryReviewOpenRef = useRef(false)
  libraryReviewOpenRef.current = libraryReviewOpen
  /** Open Review fresh: no outcome from an earlier update is shown in it. */
  const openLibraryReview = useCallback(() => {
    setLibraryOutcome(null)
    setLibraryReviewOpen(true)
  }, [])
  const [libraryUpdateBusy, setLibraryUpdateBusy] = useState(false)
  const librarySessionOpenRef = useRef(false)
  librarySessionOpenRef.current = sessionStack.length > 0

  /** Update parts from the Library: the named definitions, or every part the
   *  Library has newer. One kernel step ("Update from Library"); a part the
   *  kernel refuses is skipped and named, the rest go through. */
  const handleLibraryUpdate = useCallback(
    async (request: { definitions: string[] } | { all: true }): Promise<void> => {
      const scene = sceneRef.current
      if (scene === null || libraryUpdateBusy || pulseIfHeld()) return
      setLibraryUpdateBusy(true)
      try {
        const before = libLinks.links
        const wanted =
          'all' in request
            ? before.filter((l) => l.state === 'library_newer')
            : before.filter((l) => request.definitions.includes(l.definition))
        const items = await libLinks.readItems(wanted.map((l) => l.item))
        // The document changed while the files were read: do nothing rather than guess.
        if (sceneRef.current !== scene) return
        let outcome: UpdateOutcome | null
        try {
          // While a group or component is open the kernel's own "all" sees
          // only what the session shows (nothing): name the parts instead, so
          // it refuses each one it cannot touch and Review says which.
          const asked =
            'all' in request && librarySessionOpenRef.current
              ? { definitions: wanted.map((l) => l.definition) }
              : request
          outcome = parseUpdateOutcome(scene.update_definitions_from_items({ ...asked, items }))
        } catch (err) {
          const code = parseKernelErrorCode(err)
          handleToast(kernelErrorMessage(code ?? 'Unknown', err instanceof Error ? err.message : String(err)), code ?? undefined)
          return
        }
        viewportApi.current?.refreshScene()
        setDocRev((r) => r + 1)
        if (outcome === null) return
        // The Review list shows what the last update did; one that left
        // nothing behind and was not run from the list leaves no old
        // outcome to show later.
        const showOutcome = outcome.skipped.length > 0 || libraryReviewOpenRef.current
        setLibraryOutcome(showOutcome ? { outcome, links: before } : null)
        // Skipped parts are named in the Review list, which opens to say so.
        if (outcome.skipped.length > 0) setLibraryReviewOpen(true)
        handleToast(outcomeToast(outcome, before))
        void libLinks.refreshNow()
      } finally {
        setLibraryUpdateBusy(false)
      }
    },
    // libLinks is rebuilt each render; its members read refs, so the latest links are what matter.
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [libLinks.links, libLinks.readItems, libLinks.refreshNow, libraryUpdateBusy, handleToast],
  )

  /** Update in Library: the Save popover's lead action, offered when the one
   *  selected part came from a Library item this model has changed. */
  const libraryUpdateOffer = useMemo(() => {
    const scene = state?.scene
    const target = saveToLibraryTarget
    if (scene == null || target === null || target.kind !== 'selection') return null
    if (target.nodeIds.length !== 1 || target.nodeKinds[0] !== 2) return null
    const def = scene.instance_def(target.nodeIds[0]!)
    if (def === undefined) return null
    const link = libLinks.byDefinition.get(def.toString())
    if (link === undefined || !canUpdateLibraryFrom(link.state)) return null
    const ref = libLinks.itemRef(link.item)
    if (ref === undefined) return null
    // Only the item's root part can stand for the item: a part nested in it
    // (the Leg of a Table that was exploded) carries the Table's id, and
    // saving it over the item would replace the whole Table with one leg.
    if (!isItemRoot(link, ref.rootSid)) return null
    // A linked copy cannot stand for an item: the extract would carry its
    // "linked" mark into the Library file, and saving it the usual way makes
    // it a component first (renaming and unlinking it). The popover says so.
    // The same holds for a wrapper left with one copy, which reads as a plain
    // Object but still carries the mark; only the wording differs.
    if (isWrapperPlacement(scene, target.nodeIds[0]!)) {
      return { linkedCopy: true as const, linkedSet: isLinkedSet(scene, target.nodeIds[0]!), itemName: ref.name }
    }
    return {
      linkedCopy: false as const,
      itemId: link.item,
      itemName: ref.name,
      fileName: ref.fileName,
      meta: ref.meta,
      confirm: needsLibraryConfirm(link.state),
      confirmKind: libraryConfirmKind(link.state),
    }
  }, [state, saveToLibraryTarget, libLinks])

  // The Save to Library popover opening always asks (even with the setting off),
  // so "Update in Library" is offered from an answer that is current.
  const saveToLibraryOpen = saveToLibraryTarget !== null
  const refreshLibraryLinks = libLinks.refreshNow
  useEffect(() => {
    if (saveToLibraryOpen) void refreshLibraryLinks()
  }, [saveToLibraryOpen, refreshLibraryLinks])

  const paletteLibraryEntries = useMemo((): PaletteEntry[] => {
    return libraryIndex.map((entry): PaletteEntry => {
      const inModel = entry.sourceId !== null ? (libraryPlacements[entry.sourceId] ?? 0) : 0
      const isMaterial = entry.category === 'material'
      const displayName = entry.displayName
      const descParts: string[] = [entry.category]
      if (entry.keywords.length > 0) descParts.push(joinList(entry.keywords))
      if (inModel > 0) descParts.push(plural(inModel, { one: '# in this model', other: '# in this model' }))
      return {
        id: `insert-library:${entry.fileName}`,
        label: isMaterial ? t`Add "${displayName}" to palette` : t`Insert "${displayName}"`,
        description: descParts.join(' — '),
        // oxlint-disable-next-line lingui/no-unlocalized-strings -- palette group ID
        group: 'Library',
        synonyms: entry.keywords,
      }
    })
  }, [libraryIndex, libraryPlacements, t])

  /** The window state a contributed item's `when` is read from. */
  const pluginAppState = (): WhenAppState => ({
    platform: isTauri ? 'desktop' : 'web',
    selectionMirror: uiSelectionJson(selection),
    sessionStack: sessionStack.map((f) => ({ kind: f.node.kind, id: f.node.id.toString() })),
    inContext: activeContext.map((n) => ({ kind: n.kind, id: n.id.toString() })),
    activeTool,
    documentSaved: !docSession.dirty,
  })
  pluginAppStateRef.current = pluginAppState
  const resolvedTheme = useSyncExternalStore(subscribeResolvedTheme, getResolvedTheme)
  // Set while a plugin command holds the document: plugin items are disabled.
  const busyReason = useBusyReason()
  const pluginView = useMemo(
    () => pluginUi?.view({ app: pluginAppState(), locale: activeI18n.locale, theme: resolvedTheme, busyReason }) ?? null,
    // The state `pluginAppState` reads is listed here.
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [pluginUi, pluginUiRevision, selection, sessionStack, activeContext, activeTool, docSession.dirty, activeI18n.locale, resolvedTheme, busyReason],
  )
  /** What the view adds to the menu bar, rail and dock; nothing without one. */
  const pluginProps = useMemo(() => {
    if (pluginView === null) return null
    const { roots } = pluginView
    return {
      menuItems: {
        file: extraMenuFrom(roots.file),
        edit: extraMenuFrom(roots.edit),
        object: extraMenuFrom(roots.object),
        view: extraMenuFrom(roots.view),
        draw: extraMenuFrom(roots.draw),
        tools: extraMenuFrom(roots.tools),
        camera: extraMenuFrom(roots.camera),
        window: extraMenuFrom(roots.window),
        help: extraMenuFrom(roots.help),
      },
      menus: pluginView.pluginMenus.map((m) => ({ key: m.plugin, label: m.name, items: extraMenuFrom(m.items) })),
      viewToolbars: {
        label: pluginView.words.toolbars,
        items: pluginView.toolbars.map((b) => ({ key: b.key, label: b.label, checked: b.shown })),
      },
      railGroups: pluginView.toolbars
        .filter((b) => b.shown)
        .map((b) => ({ key: b.key, label: b.label, items: b.items.map(extraItemFrom) })),
      dockVerbs: pluginView.dockVerbs.map(extraItemFrom),
    }
  }, [pluginView])
  const togglePluginToolbar = (key: string) => {
    const toolbar = pluginView?.toolbars.find((b) => b.key === key)
    if (toolbar !== undefined) pluginUi?.setToolbarShown(key, !toolbar.shown)
  }

  // macOS desktop: what the plugins contribute also goes to the native menu
  // bar. The push reads the window state through a ref, as it is when it
  // sends; it pushes by itself when the contributions change and on focus.
  const nativeMenuInputRef = useRef(() => ({ app: pluginAppState(), locale: activeI18n.locale, theme: resolvedTheme, busyReason }))
  nativeMenuInputRef.current = () => ({ app: pluginAppState(), locale: activeI18n.locale, theme: resolvedTheme, busyReason })
  const nativeMenuPushRef = useRef<{ refresh(): void } | null>(null)
  /** Called when this window gains focus, by the native menu's own focus
   *  subscription below. */
  const menuFocusListenersRef = useRef(new Set<() => void>())
  useEffect(() => {
    if (!isTauri || !isMac || pluginUi === null || loadNativeMenuPush === null) return
    let stop: (() => void) | null = null
    let cancelled = false
    loadNativeMenuPush()
      .then((start) => {
        if (cancelled) return
        const push = start({
          platform: { isTauri, isMac },
          ui: pluginUi,
          input: () => nativeMenuInputRef.current(),
          onFocus: (fn) => {
            menuFocusListenersRef.current.add(fn)
            return () => {
              menuFocusListenersRef.current.delete(fn)
            }
          },
          invoke: (command, args) => loadMenuBridge().then(({ invoke }) => invoke(command, args)),
        })
        nativeMenuPushRef.current = push
        stop = () => push.stop()
      })
      .catch((err: unknown) => LogStore.log.error('plugins', `The native menu push did not start: ${String(err)}`))
    return () => {
      cancelled = true
      nativeMenuPushRef.current = null
      stop?.()
    }
  }, [pluginUi])
  // The state `when` reads changed; the list is `pluginView`'s own.
  useEffect(() => {
    nativeMenuPushRef.current?.refresh()
  }, [selection, sessionStack, activeContext, activeTool, docSession.dirty, activeI18n.locale, resolvedTheme, busyReason])

  const paletteExtraEntries = useMemo(
    () => [
      ...paletteModelEntries,
      ...paletteLibraryEntries,
      ...(pluginView?.palette ?? []).map((item): PaletteEntry => ({
        id: item.id,
        label: item.label,
        description: item.description,
        // oxlint-disable-next-line lingui/no-unlocalized-strings -- palette group ID
        group: 'Extra',
        icon: item.icon ?? undefined,
        chip: item.pluginName,
        synonyms: [item.pluginName],
      })),
    ],
    [paletteModelEntries, paletteLibraryEntries, pluginView],
  )

  /** The display name a freshly-opened SaveToLibraryPopover should pre-fill
   * for a single structural selection — mirrors the Outliner/palette's own
   * `resolveLabel` fallbacks (`paletteModelEntries` above does the identical
   * walk per-node across the whole document; this is the same lookup for
   * one already-known node). */
  const librarySelectionDisplayName = useCallback(
    (node: NodeRef): string => {
      const scene = state?.scene
      if (scene == null) return t`Item`
      const index = sharedTreeIndex?.get(nodeKey(node)) ?? 0
      if (node.kind === 'object') return resolveLabel(scene.object_name(node.id), undefined, 'object', index)
      if (node.kind === 'group') return resolveLabel(scene.group_name(node.id), undefined, 'group', index)
      if (node.kind === 'instance') return placementLabel(scene, node.id, index)
      return t`Item`
    },
    [state, sharedTreeIndex, t],
  )

  /** Fire-and-forget thumbnail render + write, resolving `toastId` from a
   * "Rendering…" spinner to a "Saved" checkmark either way — a thumbnail
   * that fails to render is an honest no-thumbnail item (see
   * `renderItemThumbnail`'s doc comment), not a failed save. */
  const renderAndWriteThumbnail = useCallback((toastId: number, name: string, bytes: Uint8Array, updated = false) => {
    void (async () => {
      try {
        const hash = await sha256Hex(bytes)
        const png = await renderItemThumbnail(bytes, 256)
        if (png !== null) await libraryStore().writeThumbnail(hash, png)
      } catch {
        // Best effort — the item itself already saved successfully.
      } finally {
        updateToast(toastId, {
          message: updated ? t`Updated "${name}" in the Library` : t`Saved "${name}" to library`,
          state: 'done',
          sticky: false,
        })
      }
    })()
  }, [updateToast])
  renderAndWriteThumbnailRef.current = renderAndWriteThumbnail

  /** Commits the SaveToLibraryPopover's chosen name: extracts the selection
   * or whole document as item bytes, writes it under a collision-proofed
   * file name, and (selection/document items only — materials render their
   * own swatch, see `handleSaveMaterialToLibrary`) kicks off the thumbnail
   * toast. Kernel refusals (an open component session, …) route through
   * kernelErrors.ts like every other call site. */
  const handleSaveToLibraryCommit = useCallback(
    (
      name: string,
      opts?: {
        replace?: boolean
        /** Update in Library: write over this item, keeping its id and the
         *  name, keywords, collection and category the Library has now. */
        update?: { id: string; fileName: string; meta: Record<string, unknown> }
      },
    ) => {
      const target = saveToLibraryTarget
      // A profile copy writes only the Library: live during a hold. Anything
      // that reads the model is held.
      if (target?.kind !== 'profile' && pulseIfHeld()) return
      setSaveToLibraryTarget(null)
      const scene = sceneRef.current
      if (scene === null || target === null) return
      if (target.kind === 'profile') {
        // A profile item: no thumbnail pass (the Library renders one from
        // its shape), no source stamping (nothing in the model came from it).
        void (async () => {
          const replacing = opts?.replace === true && target.replace !== undefined ? target.replace : null
          const id = replacing?.id ?? crypto.randomUUID()
          // The item's metadata as the Library holds it NOW, not as it was
          // when the profile was opened: only its remote note is carried over.
          let current: unknown
          if (replacing !== null) {
            try {
              current = (await readItemSummary(await libraryStore().read(replacing.fileName))).doc_attrs?.['hew.library']
            } catch {
              current = undefined // the item is gone: it is written back as a plain profile
            }
          }
          let bytes: Uint8Array | null
          try {
            bytes = await target.build(
              metaForProfileReplace(
                {
                  id,
                  name,
                  category: 'profile',
                  savedAt: new Date().toISOString(),
                  sourceDoc: documentName(docSessionRef.current),
                },
                current,
              ),
            )
          } catch (err) {
            const code = parseKernelErrorCode(err)
            handleToast(kernelErrorMessage(code ?? 'Unknown', err instanceof Error ? err.message : String(err)), code ?? undefined)
            return
          }
          const redrawHint = profileRedrawHint()
          const replacingName = replacing?.name ?? ''
          if (bytes === null) {
            // oxlint-disable-next-line lingui/no-unlocalized-strings -- kernel error code
            handleToast(t`This drawing isn't a profile Hew can use. ${redrawHint}`, 'InvalidProfile')
            return
          }
          // Only a shape the Fillet tool can read is worth keeping: a drawing
          // that is not one (a chain that doubles back, say) must not take
          // the place of a good saved profile, or become a blank one.
          let readable: boolean
          try {
            readable = (await profileShapeOfBytes(bytes, { strict: true })) !== null
          } catch {
            // Not a verdict on the drawing: the check itself could not run.
            handleToast(
              replacing !== null
                ? t`Hew couldn't check this drawing, so "${replacingName}" was left as it was. Try again; if it keeps happening, use Report Bug.`
                : t`Hew couldn't check this drawing, so nothing was saved. Try again; if it keeps happening, use Report Bug.`,
            )
            return
          }
          if (!readable) {
            handleToast(
              replacing !== null
                ? t`This drawing isn't a profile Hew can use, so "${replacingName}" was left as it was. ${redrawHint}`
                : t`This drawing isn't a profile Hew can use, so nothing was saved. ${redrawHint}`,
            )
            return
          }
          const fileName = replacing?.fileName ?? itemFileName(name, id, 'profile')
          try {
            await libraryStore().write(fileName, bytes)
          } catch (err) {
            const reason = err instanceof Error ? err.message : String(err)
            handleToast(t`Save profile failed: ${reason}`)
            return
          }
          handleToast(replacing !== null ? t`Replaced profile "${name}".` : t`Saved profile "${name}".`)
        })()
        return
      }
      const updating = opts?.update
      const id = updating?.id ?? crypto.randomUUID()
      const meta = metaForLibrarySave(
        {
          id,
          name,
          category: updating?.meta.category ?? (target.kind === 'document' ? 'model' : 'component'),
          savedAt: new Date().toISOString(),
          sourceDoc: documentName(docSessionRef.current),
        },
        updating?.meta,
      )
      let bytes: Uint8Array
      let promotedAt: bigint | null = null
      try {
        const extract = (): Uint8Array =>
          target.kind === 'document'
            ? scene.extract_document_item(JSON.stringify(meta))
            : scene.extract_item(target.nodeKinds, target.nodeIds, true, name, JSON.stringify(meta))
        // A linked set has no name of its own and a Library item needs one,
        // so saving it makes it a named component, but only if the save
        // goes through: a failed extract takes the promotion back.
        const linked =
          target.kind === 'selection' && target.nodeIds.length === 1 && target.nodeKinds[0] === 2
            ? wrapperPlacementOf(scene, [{ kind: 'instance', id: target.nodeIds[0] }])
            : null
        if (linked !== null && updating !== undefined) {
          // Never reached from the popover (it does not offer the update for a
          // linked copy): an extract would carry the "linked" mark into the
          // item, and promoting would silently rename and unlink the set.
          handleToast(
            isLinkedSet(scene, linked.instance)
              ? t`This part is a linked copy. Make it a component, or unlink it, before updating “${name}” in the Library.`
              : t`Make this part a component before updating “${name}” in the Library.`,
          )
          return
        }
        if (linked !== null) {
          try {
            const saved = promoteForSave(scene, linked.instance, name, extract)
            bytes = saved.value
            promotedAt = saved.promotedAt
          } finally {
            viewportApi.current?.refreshScene()
            setDocRev((r) => r + 1)
          }
        } else {
          bytes = extract()
        }
      } catch (err) {
        const code = parseKernelErrorCode(err)
        const rawMsg = err instanceof Error ? err.message : String(err)
        handleToast(kernelErrorMessage(code ?? 'Unknown', rawMsg), code ?? undefined)
        return
      }
      const fileName = updating?.fileName ?? itemFileName(name, id, target.kind === 'document' ? 'model' : 'component')
      // The stamp below runs after an await — if the user replaced the
      // document meanwhile (File ▸ New/Open), the captured node handles
      // could resolve against RECYCLED slots in the new document and stamp
      // the wrong entities (adversarial review). The document generation
      // changes exactly on document replacement (the session object also
      // changes on a clean-to-dirty flip, which a promoted save causes), so
      // capture it now and bail if it moved.
      const generationAtSave = docGenerationRef.current
      const sessionAtSave = docSessionRef.current
      void (async () => {
        try {
          await libraryStore().write(fileName, bytes)
        } catch (err) {
          // The item never landed, so the set should not stay promoted.
          if (promotedAt !== null && undoPromotionIfUnmoved(scene, promotedAt)) {
            viewportApi.current?.refreshScene()
            setDocRev((r) => r + 1)
          }
          handleToast(t`Save to Library failed: ${ph({ reason: err instanceof Error ? err.message : String(err) })}`)
          return
        }
        // Mark the SOURCE: the model an item was saved FROM contains it, by
        // definition — the selection (and its definition, for instances)
        // gets the item's provenance so "In this model" counts it
        // immediately and a re-insert reuses the existing definition
        // (playtest finding). Selection items only: a whole-document model
        // item has no meaningful in-model selection to mark.
        if (target.kind !== 'document' && docGenerationRef.current === generationAtSave) {
          let stamped = false
          try {
            // Capture cleanliness BEFORE the stamp dirties the session. A
            // save that promoted a linked set made a real, undoable edit,
            // so the stamp is not the only change: take the ordinary path.
            const wasClean = promotedAt === null && !docSessionRef.current.dirty
            const ref = docSessionRef.current.currentRef
            const hash = await sha256Hex(bytes)
            const summary = await readItemSummary(bytes)
            // `stamp_library_source` pushes no undo entry: only the change
            // generation sees it. The write-through takes its save point
            // when it serializes, so the stamp is part of what it saves.
            scene.stamp_library_source(
              target.nodeKinds,
              target.nodeIds,
              id,
              hash,
              summary.first_component_sid ?? undefined,
            )
            stamped = true
            armAutosaveTick()
            // The stamp is the "in this model" association — if it only
            // lives in memory, closing without a save silently severs it
            // (and the stamp-only "unsaved changes?" prompt reads as
            // spurious — playtest round 3). When the document was CLEAN
            // and bound to a REAL FILESYSTEM PATH (Tauri, string handle),
            // write the stamped bytes straight back to that file and stay
            // clean: the sole delta is the bookkeeping this very action
            // created. Anywhere else — web (an FSAA save can pop a
            // permission prompt or Save-As picker and rebind the
            // document), a handle-less session — stay on the ordinary
            // path: mark dirty, the user's next save carries the stamp.
            // `ref.format === 'hew'` is data-safety critical: this path
            // writes `scene.save()` — `.hew` bytes — straight to the file,
            // which for a `.skp`-bound document would replace the SketchUp
            // file with the wrong format. A `.skp` takes the ordinary path
            // (dirty; the user's next save writes the right container).
            const writeThrough =
              wasClean &&
              isTauri &&
              typeof ref?.handle === 'string' &&
              ref.format === 'hew' &&
              docSessionRef.current === sessionAtSave
            if (writeThrough) {
              // Camera-state parity with every other save path.
              pushCameraStateToScene(scene)
              scene.ensure_document_id()
              const docBytes = new Uint8Array(scene.save())
              const savePoint = savePointOf(scene, documentGenerationRef.current)
              const identityAtSave = documentIdentityRef.current
              const newRef = await queueDocumentWrite(() => fileHostRef.current.save(docBytes, ref))
              if (newRef !== null) {
                // An edit may have landed DURING the save — its dirty
                // state must never be clobbered clean (that would be
                // silent, autosave-suppressed data loss: the written
                // bytes predate the edit). Apply afterSave only when the
                // session is still exactly the one this flow captured, AND
                // only claim the kernel's saved mark when no later edit ran.
                const atSavedMark = markSavedIfUnmoved(scene, savePoint, documentGenerationRef.current)
                // A write that is stale for the same document leaves the
                // older saved mark behind, as a stale Save does.
                const stale = !atSavedMark && sceneRef.current === scene && documentIdentityRef.current === identityAtSave
                const now = Date.now()
                setDocSession((prev) => {
                  const next = applyWriteThroughSave(prev, sessionAtSave, newRef, now, atSavedMark)
                  return stale ? markNonUndoableDirty(next, NON_UNDOABLE_REASON.changedDuringSave, now) : next
                })
                if (stale) scheduleAutosaveTick()
                setDocRev((r) => r + 1)
              } else {
                // The write-through didn't land (host declined/cancelled) —
                // the stamp is still only in memory: non-undoable dirty,
                // same as the ordinary path below.
                reconcileRef.current()
                setDocSession((prev) => markNonUndoableDirty(prev, NON_UNDOABLE_REASON.libraryMetadata, Date.now()))
                setDocRev((r) => r + 1)
              }
            } else {
              // Ordinary path: the stamp landed but nothing wrote it to
              // disk — `at_saved_mark()` can't see it (no undo entry), so
              // it needs its own non-undoable-dirty reason.
              reconcileRef.current()
              setDocSession((prev) => markNonUndoableDirty(prev, NON_UNDOABLE_REASON.libraryMetadata, Date.now()))
              setDocRev((r) => r + 1)
            }
          } catch (err) {
            if (stamped) {
              // The DOCUMENT changed (the stamp landed) but the
              // write-through failed — surface it like any save failure
              // and leave the session honestly dirty so nothing is lost
              // silently.
              reconcileRef.current()
              setDocSession((prev) => markNonUndoableDirty(prev, NON_UNDOABLE_REASON.libraryMetadata, Date.now()))
              setDocRev((r) => r + 1)
              handleToast(t`Save failed: ${ph({ reason: friendlyErrorText(err) })}`)
            }
            // A failed stamp itself only costs the badge.
          }
        }
        const toastId = pushStickyToast(t`Rendering thumbnail for "${name}"…`)
        renderAndWriteThumbnail(toastId, name, bytes, updating !== undefined)
      })()
    },
    [saveToLibraryTarget, handleToast, pushStickyToast, renderAndWriteThumbnail, pushCameraStateToScene, armAutosaveTick, scheduleAutosaveTick, queueDocumentWrite],
  )

  /** Update in Library: write the selected part over the item it came from,
   *  keeping the item's id, name, keywords, collection and category as the
   *  Library has them now. Not an undo step, like any Save to Library. */
  const handleUpdateInLibrary = (offer: Extract<NonNullable<typeof libraryUpdateOffer>, { linkedCopy: false }>): void => {
    handleSaveToLibraryCommit(offer.itemName, {
      update: { id: offer.itemId, fileName: offer.fileName, meta: { ...offer.meta } },
    })
  }

  /** MaterialPalette's "Save to Library" button — no thumbnail render (a
   * pure-material item has nothing to render; `renderItemThumbnail` would
   * honestly return null), so this just writes and shows a plain toast. */
  const handleSaveMaterialToLibrary = useCallback(
    (materialId: bigint) => {
      const scene = sceneRef.current
      if (scene === null || pulseIfHeld()) return
      const info = scene.material_info(materialId)
      const name = info?.name() ?? 'Material'
      const id = crypto.randomUUID()
      const meta = {
        id,
        name,
        category: 'material',
        savedAt: new Date().toISOString(),
        sourceDoc: documentName(docSessionRef.current),
      }
      let bytes: Uint8Array
      try {
        bytes = scene.extract_material_item(materialId, JSON.stringify(meta))
      } catch (err) {
        const code = parseKernelErrorCode(err)
        const rawMsg = err instanceof Error ? err.message : String(err)
        handleToast(kernelErrorMessage(code ?? 'Unknown', rawMsg), code ?? undefined)
        return
      }
      const fileName = itemFileName(name, id, 'material')
      void (async () => {
        try {
          await libraryStore().write(fileName, bytes)
        } catch (err) {
          handleToast(t`Save to Library failed: ${ph({ reason: err instanceof Error ? err.message : String(err) })}`)
          return
        }
        handleToast(t`Saved "${name}" to library.`)
      })()
    },
    [handleToast],
  )

  /** A window editing a Library item is no place to insert one: the item
   * would land in the very file being edited. Says so and answers true. */
  const refuseInsertIntoLibraryEdit = useCallback((): boolean => {
    const editing = libraryEditRef.current
    if (editing === null || editing.ref !== docSessionRef.current.currentRef) return false
    handleToast(t`This window is editing a Library item. Switch to a model window to insert it.`)
    return true
  }, [handleToast])

  const onLibraryInsert = useCallback(
    (item: LibraryItem, bytes: Uint8Array) => {
      if (pulseIfHeld()) return
      setShowLibrary(false)
      if (refuseInsertIntoLibraryEdit()) return
      imagePlacementTokenRef.current += 1
      void (async () => {
        let ghost: Awaited<ReturnType<typeof buildItemGhost>>
        try {
          ghost = await buildItemGhost(bytes)
        } catch (err) {
          handleToast(t`Couldn't preview "${ph({ name: item.displayName })}": ${ph({ reason: friendlyErrorText(err) })}`, parseKernelErrorCode(err) ?? undefined)
          return
        }
        const gen = ++insertingGenRef.current
        setInsertingItem(item.displayName)
        viewportApi.current?.armLibraryPlacement(
          {
            bytes,
            sourceId: item.meta.id ?? null,
            contentHash: item.contentHash,
            displayName: item.displayName,
            ghost: ghost.group,
            bboxMin: ghost.bboxMin,
            bboxMax: ghost.bboxMax,
          },
          () => {
            if (insertingGenRef.current === gen) setInsertingItem(null)
          },
        )
      })()
    },
    [handleToast, refuseInsertIntoLibraryEdit],
  )

  // Open as Document: reuses THIS window only when it's pristine (same rule
  // as File ▸ Open — see `isPristineDocument`/`openDocument`). A non-pristine
  // window never gets silently replaced; the library folder's absolute path
  // (`itemPath`, built server-side from the SAME `resolved_library_dir` join
  // every other `library_*` command uses — main.rs's `library_item_path`)
  // lets this route through the exact `open_in_new_window` command File ▸
  // Open already uses for its own non-pristine case. A store/shell without
  // that path (web, or an older shell) falls back to an honest toast rather
  // than silently discarding the current document.
  const onLibraryOpenAsDocument = useCallback(
    (item: LibraryItem, bytes: Uint8Array) => {
      if (pulseIfHeld()) return
      setShowLibrary(false)
      void (async () => {
        const scene = sceneRef.current
        if (scene === null) return
        const pristine = isPristineDocument(docSessionRef.current, scene)
        if (pristine) {
          const opened = await withoutNoteOrReport(bytes)
          if (opened === null) return
          const ok = applyLoadedBytes(opened, { name: `${item.displayName}.hew`, label: OPEN_FILE_LABELS.hew })
          if (ok) {
            commitLoadedSession(afterImport(item.displayName, Date.now()))
            // An edited profile can replace the item it came from (and keeps its note).
            profileSourceRef.current =
              item.category === 'profile'
                ? { fileName: item.file.fileName, id: item.meta.id ?? '', name: item.displayName, meta: item.meta }
                : null
          }
          return
        }
        const cantRoute = () =>
          handleToast(t`Open the Library from an empty window to open this item as its own document.`)
        if (!isTauri) {
          cantRoute()
          return
        }
        const path = await libraryStore().itemPath(item.file.fileName)
        if (path === null) {
          cantRoute()
          return
        }
        try {
          const { invoke } = await import('@tauri-apps/api/core')
          await invoke('open_in_new_window', {
            path,
            asCopy: true,
            name: item.displayName,
          })
        } catch {
          cantRoute()
        }
      })()
    },
    [applyLoadedBytes, handleToast, withoutNoteOrReport],
  )

  // Library ▸ Edit: open the Library's own file for editing. The desktop
  // routes the item's real path through the ordinary open (focus the window
  // that has it, else this one when pristine, else a new window). The web
  // opens it here when this tab is pristine, else in a new tab, so the model
  // that uses the part stays open. A window editing an item saves it back
  // through the Library (`saveToRef`).
  const openLibraryItemForEdit = useCallback(
    async (fileName: string) => {
      const scene = sceneRef.current
      if (scene === null) return
      // Web Lock: a second tab on the same item says so and loads nothing.
      let release: (() => void) | null = null
      const locks = typeof navigator !== 'undefined' ? navigator.locks : undefined
      if (locks !== undefined) {
        const got = await new Promise<(() => void) | null>((resolve) => {
          locks
            .request(`hew-library-edit:${fileName}`, { ifAvailable: true }, (lock) => {
              if (lock === null) {
                resolve(null)
                return null
              }
              return new Promise<void>((done) => resolve(() => done()))
            })
            .catch(() => resolve(() => {}))
        })
        if (got === null) {
          // The item's own name when it reads; the file's name otherwise.
          let label = fileName.replace(/^.*\//, '').replace(/\.hew$/i, '')
          try {
            const bytes = await libraryStore().read(fileName)
            label = buildLibraryItem({ fileName, size: bytes.length, mtimeMs: 0 }, await readItemSummary(bytes), '').displayName
          } catch {
            /* keep the file's name */
          }
          handleToast(t`"${label}" is already open for editing in another tab.`)
          return
        }
        release = got
      }
      let bytes: Uint8Array
      try {
        bytes = await libraryStore().read(fileName)
      } catch (err) {
        release?.()
        handleToast(t`Couldn't read library item: ${ph({ reason: err instanceof Error ? err.message : String(err) })}`)
        return
      }
      let item: LibraryItem
      try {
        const summary = await readItemSummary(bytes)
        item = buildLibraryItem({ fileName, size: bytes.length, mtimeMs: 0 }, summary, '')
      } catch (err) {
        release?.()
        handleToast(t`Couldn't read library item: ${ph({ reason: err instanceof Error ? err.message : String(err) })}`)
        return
      }
      if (item.meta.id === undefined) {
        // No Library id: Save would take the ordinary path and never update the Library.
        release?.()
        const itemName = item.displayName
        handleToast(t`"${itemName}" can't be edited in place because it has no Library identity. Use Open as document, then Save to Library.`)
        return
      }
      const name = `${item.displayName}.hew`
      if (!applyLoadedBytes(bytes, { name, label: OPEN_FILE_LABELS.hew })) {
        release?.()
        return
      }
      const openedRef: FileRef = { name, format: 'hew', handle: null }
      commitLoadedSession(afterOpen(openedRef, Date.now()))
      // After the load, which clears any earlier binding (and its lock).
      setLibraryEdit({ fileName, id: item.meta.id, name: item.displayName, ref: openedRef })
      libraryEditLockRef.current = release
      const itemName = item.displayName
      handleToast(t`Editing "${itemName}" from the Library. Saving updates the Library.`)
    },
    [applyLoadedBytes, handleToast, setLibraryEdit],
  )

  const onLibraryEdit = useCallback(
    (item: LibraryItem) => {
      if (pulseIfHeld()) return
      const editing = libraryEditRef.current
      if (editing !== null && editing.fileName === item.file.fileName && editing.ref === docSessionRef.current.currentRef) {
        setShowLibrary(false)
        const itemName = item.displayName
        handleToast(t`You're already editing "${itemName}".`)
        return
      }
      if (item.meta.id === undefined) {
        const itemName = item.displayName
        handleToast(t`"${itemName}" can't be edited in place because it has no Library identity. Use Open as document, then Save to Library.`)
        return
      }
      if (isTauri) {
        setShowLibrary(false)
        void (async () => {
          const path = await libraryStore().itemPath(item.file.fileName, { edit: true })
          if (path === null) {
            const itemName = item.displayName
            handleToast(t`Couldn't open "${itemName}" for editing: its file is no longer in the Library.`)
            return
          }
          await openPathRef.current(path)
        })()
        return
      }
      const scene = sceneRef.current
      if (scene === null) return
      if (!isPristineDocument(docSessionRef.current, scene)) {
        // Opened inside the click, before any await, so the browser allows it.
        // oxlint-disable-next-line lingui/no-unlocalized-strings -- a URL, not copy
        const opened = window.open(`${location.pathname}?libraryEdit=${encodeURIComponent(item.file.fileName)}`, '_blank')
        if (opened === null) {
          // The Library stays open so the click can be repeated.
          handleToast(t`Your browser blocked the new tab. Allow pop-ups for this site, or save your model first so Edit can open the item in this tab.`)
        }
        return
      }
      setShowLibrary(false)
      void openLibraryItemForEdit(item.file.fileName)
    },
    [handleToast, openLibraryItemForEdit],
  )

  // Web: a tab opened by Library ▸ Edit boots with the item named in the URL.
  const libraryEditBootRef = useRef(false)
  useEffect(() => {
    if (isTauri || state?.scene == null || libraryEditBootRef.current) return
    libraryEditBootRef.current = true
    const params = new URLSearchParams(location.search)
    const wanted = params.get('libraryEdit')
    if (wanted === null) return
    params.delete('libraryEdit')
    const rest = params.toString()
    history.replaceState(null, '', `${location.pathname}${rest === '' ? '' : `?${rest}`}${location.hash}`)
    if (wanted.includes('..') || !/^(?:(?:Components|Materials|Models)\/)?[^/\\:]+\.hew$/i.test(wanted)) {
      libraryEditBootingRef.current = false
      return
    }
    void openLibraryItemForEdit(wanted).finally(() => {
      libraryEditBootingRef.current = false
    })
  }, [state, openLibraryItemForEdit])

  // Web: a tab opened by a listed site (`?handoff=1`) listens for the one
  // file the site sends. The kind is decided by name, as a drop's is; only a
  // .hew or .skp gets the confirmation.
  const siteHandoffBootRef = useRef(false)
  useEffect(() => {
    if (isTauri || state?.scene == null || siteHandoffBootRef.current) return
    siteHandoffBootRef.current = true
    if (!new URLSearchParams(location.search).has('handoff')) return
    const requested = siteHandoffRequested()
    // The listener starts (and `ready` goes out) while the parameter is still
    // in the address: receiveSiteHandoffFile reads it.
    const waiting = requested ? receiveSiteHandoffFile() : null
    stripSiteHandoffParam()
    if (waiting === null) {
      siteHandoffBootingRef.current = false
      return
    }
    void waiting.then((file) => {
      if (file === null) {
        siteHandoffBootingRef.current = false
        return
      }
      const kind = classifyDroppedFile(file.name)
      if (kind !== 'open' && kind !== 'import-skp') {
        // oxlint-disable-next-line lingui/no-unlocalized-strings -- app error code identifier
        handleToast(t`Hew cannot open this kind of file.`, 'UnsupportedFileType')
        file.reply('unsupported')
        siteHandoffBootingRef.current = false
        return
      }
      setSiteHandoffPrompt(file)
    })
  }, [state, handleToast])

  // The person confirmed the site's file: it opens the way a dropped one does.
  const openSiteHandoff = useCallback(async (file: SiteHandoffFile): Promise<void> => {
    // The dialog stays open, and nothing is sent, while the document is held
    // or another open is under way.
    if (pulseIfHeld()) return
    if (openInFlightRef.current || skpOpenStepsRef.current) return
    const scene = sceneRef.current
    if (scene === null) return
    setSiteHandoffPrompt(null)
    openInFlightRef.current = true
    let status: 'opened' | 'declined' | 'failed' = 'failed'
    try {
      if (!(await confirmDiscard())) {
        status = 'declined'
        return
      }
      let ok: boolean
      if (classifyDroppedFile(file.name) === 'import-skp') {
        ok = await runOpenSkp(scene, { name: file.name, bytes: file.bytes, handle: null })
      } else {
        const discardsUnsaved = docSessionRef.current.dirty
        ok = applyLoadedBytes(file.bytes, { name: file.name, label: OPEN_FILE_LABELS.hew })
        if (ok) {
          commitLoadedSession(afterOpen({ name: file.name, format: 'hew', handle: null }, Date.now()))
          if (discardsUnsaved) void clearRecoverySnapshot()
        }
      }
      status = ok ? 'opened' : 'failed'
    } catch (err: unknown) {
      toastOpenFailure(t`Open failed: ${ph({ reason: friendlyErrorText(err) })}`, isKernelRefusal(err), parseKernelErrorCode(err))
    } finally {
      openInFlightRef.current = false
      file.reply(status)
      siteHandoffBootingRef.current = false
    }
  }, [pulseIfHeld, confirmDiscard, runOpenSkp, applyLoadedBytes, clearRecoverySnapshot, toastOpenFailure])

  /** `Scene.insert_item_palette`, marking the document unsaved when the
   *  palette grew. Materials it already held are reused and change nothing.
   *  Throws what the kernel throws. */
  const insertPaletteItem = useCallback(
    (scene: Scene, bytes: Uint8Array): BigUint64Array => {
      const before = scene.material_ids().length
      const ids = scene.insert_item_palette(bytes)
      // A palette write pushes no undo entry.
      if (scene.material_ids().length > before) markUnsaved(NON_UNDOABLE_REASON.libraryMaterials)
      return ids
    },
    [markUnsaved],
  )

  /** MaterialPalette's "Add color" and "Add texture": the new material
   *  becomes current, and the document is unsaved. */
  const handleMaterialAdded = useCallback(
    (id: bigint): void => {
      setCurrentMaterialId(id)
      markUnsaved(NON_UNDOABLE_REASON.materialsAdded)
    },
    [markUnsaved],
  )

  const onLibraryPaintWith = useCallback(
    (_item: LibraryItem, bytes: Uint8Array) => {
      if (pulseIfHeld()) return
      const scene = sceneRef.current
      if (scene === null) return
      let ids: BigUint64Array
      try {
        ids = insertPaletteItem(scene, bytes)
      } catch (err) {
        const code = parseKernelErrorCode(err)
        const rawMsg = err instanceof Error ? err.message : String(err)
        handleToast(kernelErrorMessage(code ?? 'Unknown', rawMsg), code ?? undefined)
        return
      }
      // Palette entries serialize into the document — mark it dirty like
      // any other committed mutation (adversarial review S10), or a
      // close/quit after "Paint with this" silently drops the material.
      // The material-registry write itself pushes no undo entry
      // (conformance's `material_and_tag_registry_writes_add_no_undo_entry`),
      // so `handleDocumentChanged`'s `at_saved_mark()` read alone can't see
      // it: `insertPaletteItem` records a non-undoable reason, as for Scenes.
      handleDocumentChanged()
      setDocRev((r) => r + 1)
      if (ids.length === 0) return
      setCurrentMaterialId(ids[0])
      setActiveTool('Paint')
      setShowLibrary(false)
    },
    [handleToast, handleDocumentChanged, insertPaletteItem],
  )

  const onLibraryAddToPalette = useCallback(
    (item: LibraryItem, bytes: Uint8Array) => {
      if (pulseIfHeld()) return
      const scene = sceneRef.current
      if (scene === null) return
      let ids: BigUint64Array
      try {
        ids = insertPaletteItem(scene, bytes)
      } catch (err) {
        const code = parseKernelErrorCode(err)
        const rawMsg = err instanceof Error ? err.message : String(err)
        handleToast(kernelErrorMessage(code ?? 'Unknown', rawMsg), code ?? undefined)
        return
      }
      handleDocumentChanged()
      setDocRev((r) => r + 1)
      if (ids.length > 0) handleToast(t`Added "${ph({ name: item.displayName })}" to palette.`)
    },
    [handleToast, handleDocumentChanged, insertPaletteItem],
  )

  /** Library ▸ Use on a profile: arm the Fillet tool with it. */
  const onLibraryUseProfile = useCallback(
    (item: LibraryItem, bytes: Uint8Array | null) => {
      if (pulseIfHeld()) return
      void (async () => {
        let profile: ReturnType<typeof shapeProfile> | null = null
        if (bytes === null) {
          profile = await builtInFilletProfile(item.file.fileName)
        } else {
          const parsed = await profileShapeOfBytes(bytes)
          if (parsed !== null) profile = shapeProfile(item.meta.id ?? item.file.fileName, item.displayName, parsed.shape)
        }
        if (profile === null) {
          // oxlint-disable-next-line lingui/no-unlocalized-strings -- kernel error code and empty detail
          handleToast(kernelErrorMessage('InvalidProfile', ''), 'InvalidProfile')
          return
        }
        if (pulseIfHeld()) return
        setFilletProfile(profile)
        setShowLibrary(false)
        setActiveTool('Fillet')
      })()
    },
    [handleToast, pulseIfHeld],
  )

  /** The "Detected width" row of a profile save prompt, from the bytes it
   *  would write. */
  const profileWidthRows = useCallback(async (bytes: Uint8Array | null): Promise<Array<{ label: string; value: string }>> => {
    const parsed = bytes === null ? null : await profileShapeOfBytes(bytes)
    return parsed === null ? [] : [{ label: t`Detected width`, value: formatLength(parsed.width) }]
  }, [t])

  /** Library ▸ Save a copy on a built-in profile, and the Fillet card's
   *  "Save profile…" with a built-in chosen. */
  const openSaveBuiltInCopy = useCallback(
    (id: string, name: string) => {
      void (async () => {
        const build = (meta: Record<string, unknown>) => builtInItemBytes(id, meta)
        const preview = await build({ id: 'preview', name, category: 'profile' })
        setSaveToLibraryTarget({
          kind: 'profile',
          defaultName: `${name} copy`,
          build,
          rows: await profileWidthRows(preview),
        })
      })()
    },
    [profileWidthRows],
  )
  const onLibrarySaveProfileCopy = useCallback(
    // Writes only the Library, never the document: live during a hold.
    (item: LibraryItem) => {
      setShowLibrary(false)
      openSaveBuiltInCopy(item.file.fileName, item.displayName)
    },
    [openSaveBuiltInCopy],
  )

  /** The Fillet card's "Save profile…" (under More shapes): the selected drawn chain, else a
   *  copy of the built-in profile that is current. */
  const openSaveProfile = useCallback(() => {
    // Writes only the Library, never the document: live during a hold.
    const scene = sceneRef.current
    if (scene === null) return
    const chain = selectionChain(scene, selectedIds)
    if (chain !== null) {
      const fix = chainFirstFix(chain.segments)
      if (fix !== null) {
        handleToast(fix)
        return
      }
      void (async () => {
        const build = (meta: Record<string, unknown>) => chainItemBytes(chain.segments, chain.normal, meta)
        const preview = await build({ id: 'preview', name: 'Profile', category: 'profile' })
        if (preview === null) {
          const redrawHint = profileRedrawHint()
          // oxlint-disable-next-line lingui/no-unlocalized-strings -- kernel error code
          handleToast(t`This drawing isn't a profile Hew can use. ${redrawHint}`, 'InvalidProfile')
          return
        }
        setSaveToLibraryTarget({
          kind: 'profile',
          defaultName: t`My profile`,
          build,
          rows: await profileWidthRows(preview),
        })
      })()
      return
    }
    const current = getFilletSettings().profile
    if (current.kind === 'shape' && current.id.startsWith('builtin:')) {
      openSaveBuiltInCopy(current.id, current.name)
      return
    }
    handleToast(t`Select a drawn open line or arc first, then save it as a profile.`)
  }, [selectedIds, handleToast, openSaveBuiltInCopy, profileWidthRows])

  const profileCanSave = useMemo(() => {
    const scene = sceneRef.current
    const current = filletSettings.profile
    if (current.kind === 'shape' && current.id.startsWith('builtin:')) return true
    return scene !== null && selectedIds.length > 0 && selectionChain(scene, selectedIds) !== null
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [selectedIds, filletSettings.profile, docRev])
  const profileSections = useProfileSections({
    active: activeTool === 'Fillet' && behaviorEnabled('fillet-profiles'),
    canSave: profileCanSave,
    onSave: openSaveProfile,
  })

  const libraryMaterialInPalette = useCallback(
    async (bytes: Uint8Array): Promise<boolean> => {
      const scene = sceneRef.current
      if (scene === null) return false
      try {
        const matches = JSON.parse(scene.palette_matches_json(bytes)) as (string | null)[]
        return matches.length > 0 && matches.every((v) => v !== null)
      } catch {
        return false
      }
    },
    // `docRev` (not `[]`): LibraryDialog's "in palette" effect keys off THIS
    // callback's identity to know when to re-check (see its
    // `[open, items, materialInPalette]` deps) — a permanently-stable
    // identity meant "Add to palette" (or an undo/redo that adds/removes a
    // palette entry) never refreshed the modal's blue dot, "In this model"
    // line, or in-model scope filter until the dialog was closed and
    // reopened. `docRev` bumps on every palette mutation and on every
    // undo/redo (see `handleDocumentChanged`/`onLibraryAddToPalette`), so a
    // new identity here is exactly the live-refresh signal the window
    // variant already gets for free from its own inline-lambda prop.
    [docRev],
  )

  // SVG line drawing (docs/design/printing.md §7b): the kernel's hidden-line
  // drawing from a print camera, written as a true-size SVG at a drawing
  // scale — the same line work a Line-art print uses.
  const exportSvg = useCallback(async (svg: SvgExportOptions) => {
    const api = viewportApi.current
    const scene = sceneRef.current
    if (api === null || scene === null) {
      handleToast(t`Export failed: viewport not ready.`)
      return
    }
    const live = api.getPrintView()
    const { dir, up } = printViewDirection(svg.view, live)
    const extent = api.computePrintExtent(dir, up, { includeSketches: true, includeAnnotations: svg.includeDimensions, restrictTo: null })
    if (extent.empty) {
      handleToast(t`Nothing to export — the model has nothing visible.`)
      return
    }
    const camera = { kind: 'ortho' as const, center: extent.center, dir, up, rect: extent.rect, depth: extent.depth }
    const section = api.getSectionState()
    const res = requestLineDrawing({
      scene,
      camera,
      section: section !== null && section.active ? { origin: section.origin, normal: section.normal } : null,
      hidden: api.getHiddenIds(),
      only: null,
      includeHidden: svg.hiddenDashed,
    })
    if (res.kind !== 'ok') {
      handleToast(res.kind === 'too-complex' ? t`Export failed: the model is too complex for a vector line drawing.` : t`Export failed: ${ph({ reason: res.message })}`)
      return
    }
    const annotations = svg.includeDimensions ? projectAnnotationOverlay(api.collectAnnotationDrawing(), camera) : null
    const text = lineArtSvgDocument(res.drawing, scaleRatio(svg.scale), { hiddenDashed: svg.hiddenDashed, annotations })
    const bytes = new TextEncoder().encode(text)
    const base = documentBaseName(docSessionRef.current)
    try {
      const exportedTo = await writeExport(fileHostRef.current, exportTargetRef, bytes, base, { description: t`SVG line drawing`, ext: 'svg', mime: 'image/svg+xml' })
      if (exportedTo !== null) {
        handleToast(t`Exported SVG.`)
        LogStore.log.info('app', `Exported SVG line drawing (${bytes.length} bytes, ${res.drawing.kinds.length} segments)`)
      }
    } catch (err: unknown) {
      handleToast(t`Export failed: ${ph({ reason: friendlyErrorText(err) })}`)
    }
  }, [docSession.currentRef, docSession.importedName, handleToast])

  // SketchUp export (`.skp`, any version from 2027 to 3): a copy
  // written out through `Scene.export_skp`, which leaves the document's own
  // `.skp` source alone. Whatever the file could not hold exactly is listed
  // in the same notice a `.skp` Save shows — every time (an export is a
  // deliberate act, not a recurring save), and with no "Save a .hew copy".
  const exportSkp = useCallback(async (version: SkpVersionFormat) => {
    const scene = sceneRef.current
    if (scene === null) {
      handleToast(t`Export failed: viewport not ready.`)
      return
    }
    let out: SkpWrite
    try {
      pushCameraStateToScene(scene)
      // Always a version name: the writer is never asked for "by content".
      out = scene.export_skp(version, getLengthUnit()) as SkpWrite
    } catch (err: unknown) {
      handleToast(t`Export failed: ${ph({ reason: friendlyErrorText(err) })}`)
      return
    }
    const base = documentBaseName(docSessionRef.current)
    try {
      const exportedTo = await writeExport(fileHostRef.current, exportTargetRef, out.bytes, base + '.skp', {
        description: t`SketchUp model`,
        ext: 'skp',
        mime: 'application/vnd.sketchup.skp',
      })
      if (exportedTo !== null) {
        handleToast(t`Exported SketchUp file.`)
        lastSkpExportVersionRef.current = version
        LogStore.log.info('app', `Exported ${version} (${out.bytes.length} bytes)`)
        if (out.simplified.length > 0 || out.writer_notes.length > 0) {
          setSkpNotice({ simplified: out.simplified, writerNotes: out.writer_notes, offerHewCopy: false })
        }
      }
    } catch (err: unknown) {
      handleToast(t`Export failed: ${ph({ reason: friendlyErrorText(err) })}`)
    }
  }, [handleToast, pushCameraStateToScene])

  const handleExportFormat = useCallback((format: ExportFormat, stlSegmentsPerTurn: number, svg?: SvgExportOptions, skpVersion?: SkpVersionFormat, cages?: boolean) => {
    if (pulseIfHeld()) return
    setExportDialogOpen(false)
    exportCagesRef.current = cages === true && behaviorEnabled('export-cages') ? true : undefined
    if (isSkpExportFormat(format)) {
      void exportSkp(skpVersion ?? versionFor(docSessionRef.current.currentRef?.format))
    } else if (format === 'glb') {
      void exportGltf()
    } else if (format === 'usdz') {
      void exportUsdz()
    } else if (format === 'svg') {
      if (svg !== undefined) void exportSvg(svg)
    } else {
      void exportSolidGated(format, format === 'stl' ? stlSegmentsPerTurn : undefined)
    }
  }, [exportGltf, exportUsdz, exportSolidGated, exportSvg, exportSkp])

  // File ▸ Export…: on the desktop, the platform's own save panel with the
  // format list and the chosen format's options in it (io/savePanel.ts);
  // in the browser, which has no such panel, the in-app Export dialog.
  const openExport = useCallback(async () => {
    if (pulseIfHeld()) return
    if (!hasNativeSavePanel() || fileHostRef.current.writeTo === undefined) {
      setExportDialogOpen(true)
      return
    }
    exportTargetRef.current = null
    const unit = getLengthUnit()
    const initial = lastExportFormatRef.current
    const extension = isSkpExportFormat(initial) ? 'skp' : initial
    const name = `${documentBaseName(docSessionRef.current)}.${extension}`
    try {
      const pick = await pickSaveTarget(t`Export`, name, exportPanelFormats(unit, lastSkpExportVersionRef.current ?? versionFor(docSessionRef.current.currentRef?.format), sceneRef.current?.has_smoothed_objects() === true), initial)
      if (pick === null) return
      const choice = exportChoiceFrom(pick, unit)
      if (choice === null) return
      lastExportFormatRef.current = choice.format
      exportTargetRef.current = pick.path
      handleExportFormat(choice.format, choice.stlSegmentsPerTurn, choice.svg, choice.skpVersion, choice.cages)
    } catch (err: unknown) {
      handleToast(t`Export failed: ${ph({ reason: friendlyErrorText(err) })}`)
    }
  }, [handleExportFormat, handleToast])

  // ---------------------------------------------------------------- stable refs for Tauri event listeners
  // These refs always track the latest callbacks so Tauri event handlers
  // (registered once) don't capture stale closures.
  const newDocumentRef = useRef(newDocument)
  const openDocumentRef = useRef(openDocument)
  const importDocumentRef = useRef(importDocument)
  const importImageRef = useRef(importImage)
  const startImagePlacementRef = useRef(startImagePlacement)
  // saveDocumentRef/saveAsDocumentRef are declared earlier (with docSessionRef)
  // so confirmDiscard/the unsaved-changes dialog can use them too — this
  // block only keeps them current, like every other ref here.
  const handleUndoRef = useRef(handleUndo)
  const handleRedoRef = useRef(handleRedo)
  const handleZoomExtentsRef = useRef(handleZoomExtents)
  const openPathRef = useRef(openPath)
  // The desktop drop of a document or model: same re-entrancy and component
  // gates as the web drop (assigned after importDroppedModel below).
  const openDroppedPathRef = useRef<(path: string) => Promise<void>>(async () => {})
  const openSettingsRef = useRef(openSettings)
  useEffect(() => { newDocumentRef.current = newDocument }, [newDocument])
  useEffect(() => { openDocumentRef.current = openDocument }, [openDocument])
  useEffect(() => { importDocumentRef.current = importDocument }, [importDocument])
  useEffect(() => { importImageRef.current = importImage }, [importImage])
  useEffect(() => { startImagePlacementRef.current = startImagePlacement }, [startImagePlacement])
  useLayoutEffect(() => { saveDocumentRef.current = saveDocument }, [saveDocument])
  useLayoutEffect(() => { saveAsDocumentRef.current = saveAsDocument }, [saveAsDocument])
  useEffect(() => { handleUndoRef.current = handleUndo }, [handleUndo])
  useEffect(() => { handleRedoRef.current = handleRedo }, [handleRedo])
  useEffect(() => { handleZoomExtentsRef.current = handleZoomExtents }, [handleZoomExtents])
  useEffect(() => { openPathRef.current = openPath }, [openPath])
  useEffect(() => { openSettingsRef.current = openSettings }, [openSettings])

  // The webview half of the live API's window management (docs/agents/
  // HEW_API.md §4.2, `shells/tauri/src-tauri/src/live_router.rs`): the shell
  // creates and routes windows, but only this window knows whether its
  // document has unsaved work and can load a file through the same open
  // path the UI uses.
  /* oxlint-disable lingui/no-unlocalized-strings -- live-API refusal messages are a developer surface, English */
  // A layout effect, like Save's: `hew.doc.save` with no path writes the file
  // of the document on screen.
  useLayoutEffect(() => {
    liveOpRef.current = async (op, args): Promise<LiveOpOutcome> => {
      // `hew.doc.open`'s `load_notes`: what the load changed to open this
      // window's current file, as the kernel reports it.
      const loadNotesReply = (): NonNullable<LiveOpOutcome['loadNotes']> => {
        const scene = sceneRef.current
        const notes = scene ? readLoadNotes(scene) : NO_LOAD_NOTES
        return { groups_untangled: notes.groupsUntangled, items_in_two_groups: notes.itemsInTwoGroups }
      }
      // The client's `expect_generation`, checked by the shell before it
      // asked: an edit may have landed since, so compare again before
      // anything else for the operations that write, replace or close the
      // document, and refuse as the dispatcher does.
      const expected = args.expect_generation
      // The document's file, read again after any wait below: this closure's
      // own `docSession` predates it.
      let boundRef = docSession.currentRef
      if (op === 'save' && args.copy === true && documentWritesPendingRef.current > 0) {
        // `save_skp` stages the next SketchUp source in one slot, so a copy
        // taken while a save is still writing would replace what that save
        // is about to commit. Wait here, ahead of the checks below.
        const committed = committedSaveRef.current
        const identity = documentIdentityRef.current
        await documentWritesSettled()
        const replaced = documentIdentityRef.current !== identity
        // Another document is in the window now. With no path the copy would
        // go over a file the client did not name, holding the wrong document.
        if (replaced && typeof args.path !== 'string') {
          return { ok: false, refusal: 'save_failed', message: DOC_CHANGED_BEFORE_SAVE }
        }
        boundRef = !replaced && committedSaveRef.current !== null && committedSaveRef.current !== committed
          ? committedSaveRef.current.ref
          : docSessionRef.current.currentRef
      }
      if ((op === 'save' || op === 'revert' || op === 'close') && typeof expected === 'number' && Number.isInteger(expected)) {
        const actual = sceneRef.current?.history_generation()
        if (actual !== undefined && BigInt(expected) !== actual) {
          return {
            ok: false,
            refusal: 'generation_moved',
            message: 'The document changed since this envelope was computed. Read it again and resend.',
            detail: { expected, actual: Number(actual) },
          }
        }
      }
      // A plugin command holds the document: saving would write it half
      // done, and open, revert, and close would replace it under the
      // command (docs/agents/PLUGINS.md "Compounds").
      if ((op === 'save' || op === 'open' || op === 'revert' || op === 'close') && sceneRef.current?.busy()) {
        return { ok: false, refusal: 'document_busy', message: 'a plugin command is running on this document' }
      }
      // A `.skp` open is still building the document: a save waits for it.
      if (op === 'save' && skpOpenStepsRef.current) {
        return { ok: false, refusal: 'document_busy', message: 'a .skp file is still opening' }
      }
      if (op === 'save') {
        // `hew.doc.save`: a named path saves (and rebinds) there; none
        // re-saves in place (the shell only asks when the document has a file).
        // A path saves in the format its extension (or `format`) says; none
        // re-saves the document's own file in its own format.
        const path = typeof args.path === 'string' ? args.path : null
        const current = boundRef
        const units = typeof args.units === 'string' ? args.units : undefined
        let ref: FileRef | null = current
        if (path !== null || args.format !== undefined) {
          const target = path ?? (typeof current?.handle === 'string' ? current.handle : null)
          if (target === null) {
            return { ok: false, refusal: 'save_failed', message: 'the document has no file to save to' }
          }
          const format = saveFormatForPath(target, args.format, current?.format)
          if (format === null) {
            return {
              ok: false,
              refusal: 'format_mismatch',
              message: `${String(args.format)} contradicts the extension of ${basenameOf(target)}`,
            }
          }
          ref = { name: basenameOf(target), format, handle: target }
        }
        if (ref === null) {
          return { ok: false, refusal: 'save_failed', message: 'the document has no file to save to' }
        }
        // `compat` is deprecated: with by-content `skp` it writes `skp2026`; a
        // container year (2021 to 2027) is written as it is; Hew and the older
        // versions refuse it. An explicit `compat:false` is the same as absent.
        if (args.compat === true) {
          if (!(ref.format === 'skp' || isSkpContainerYear(ref.format))) {
            return {
              ok: false,
              refusal: 'format_mismatch',
              message: '`compat` is deprecated and applies to format "skp", where it writes "skp2026"; name the version instead',
            }
          }
          // The format the write binds: `skp` plus `compat` is the year 2026.
          const applied = applyCompat(ref.format, true)
          if (applied !== ref.format) ref = { ...ref, format: applied }
        }
        if (args.copy === true) {
          // Save a copy: write the bytes, change nothing about this document
          // (no rebinding to the file, no clean mark, no new SketchUp source:
          // `save_skp` only stages one, and nothing commits it).
          const scene = sceneRef.current
          if (scene === null) return { ok: false, refusal: 'save_failed', message: 'not ready' }
          pushCameraStateToScene(scene)
          try {
            // A copy carries the document's id (minted here if this is the
            // first write; `save_skp` mints its own).
            if (!isSkpFormat(ref.format)) scene.ensure_document_id()
            const out = isSkpFormat(ref.format)
              ? (scene.save_skp(skpTarget(ref.format), units ?? getLengthUnit(), units !== undefined) as SkpWrite)
              : null
            const bytes = out !== null ? out.bytes : new Uint8Array(scene.save())
            void reportDocumentId()
            await fileHostRef.current.save(bytes, ref)
            return { ok: true, ...lossNotes(out ?? undefined) }
          } catch (err) {
            return {
              ok: false,
              refusal: 'save_failed',
              message: err instanceof Error ? err.message : String(err),
            }
          }
        }
        lastSaveErrorRef.current = 'the document could not be saved'
        const lost: Partial<SkpLosses> = {}
        const saved = await saveToRef(ref, units, lost)
        return saved
          ? { ok: true, ...lossNotes(lost) }
          : { ok: false, refusal: 'save_failed', message: lastSaveErrorRef.current }
      }
      if (op === 'load_notes') return { ok: true, loadNotes: loadNotesReply() }
      if (op === 'open') {
        const path = typeof args.path === 'string' ? args.path : ''
        try {
          lastLoadErrorRef.current = null
          const landed = await openPathInPlace(path)
          return landed
            ? { ok: true, loadNotes: loadNotesReply() }
            : { ok: false, refusal: 'load_failed', message: lastLoadErrorRef.current ?? 'the file could not be loaded' }
        } catch (err) {
          return {
            ok: false,
            refusal: 'load_failed',
            message: err instanceof Error ? err.message : String(err),
          }
        }
      }
      if (op === 'revert') {
        if (!canRevertToSaved(docSessionRef.current)) {
          return {
            ok: false,
            refusal: 'nothing_to_revert',
            message: docSessionRef.current.dirty
              ? 'There is nothing to revert to: this document has not been saved to a file yet.'
              : 'There is nothing to revert: the document has no changes since the last save.',
          }
        }
        const reverted = await revertToSaved()
        return reverted.ok ? { ok: true } : { ok: false, refusal: 'load_failed', message: reverted.message }
      }
      if (op === 'close') {
        const refuse = (): LiveOpOutcome => ({
          ok: false,
          refusal: 'unsaved_changes',
          message: 'The document has unsaved changes; pass discard:true to close it anyway.',
        })
        if (docSessionRef.current.dirty && args.discard !== true) return refuse()
        // Dropping the autosave snapshot takes a moment; the user (or another
        // client) may edit meanwhile, so decide again afterwards, before the
        // answer that commits to destroying the window.
        await clearRecoverySnapshot()
        if (docSessionRef.current.dirty && args.discard !== true) return refuse()
        return {
          ok: true,
          afterReply: async () => {
            const { getCurrentWindow } = await import('@tauri-apps/api/window')
            await getCurrentWindow().destroy()
          },
        }
      }
      return { ok: false, refusal: 'host_capability_missing', message: `unknown operation ${op}` }
    }
  }, [openPathInPlace, clearRecoverySnapshot, saveToRef, docSession.currentRef, pushCameraStateToScene, revertToSaved, reportDocumentId])
  /* oxlint-enable lingui/no-unlocalized-strings */

  // ---------------------------------------------------------------- native menu-action dispatch
  // The dispatch switch lives in a ref refreshed every render. The listener
  // below is registered ONCE (so it survives StrictMode and re-renders without
  // re-subscribing), but Vite Fast Refresh re-renders this component WITHOUT
  // re-running a []-deps effect — so a switch captured inside that effect would
  // be frozen at its first-mount version and silently drop any case added later
  // (e.g. a newly-added pane toggle). Routing through this ref keeps it current.
  // Delete: deletes everything selected (nodes, guides, annotations) as one
  // Undo step and clears the selection. Shared by the Edit ▸
  // Delete menu item and the Delete/Backspace key handler below — both
  // dispatch through `menuActionRef.current('edit-delete')` so this always
  // sees the current `selectedIds` (the ref is reassigned fresh every render;
  // see the Fast-Refresh note above `menuActionRef`).
  /** Whether `n` is still a node in the model. `false` for what has no node
   *  of its own (drawn things). */
  const isStillLive = (n: NodeRef): boolean => {
    const kind = nodeKindToNumber(n.kind)
    return kind >= 0 && sceneRef.current?.node_is_live(kind, n.id) === true
  }

  const deleteSelection = () => {
    if (pulseIfHeld() || selection.length === 0) return
    // Locked items are left behind: the delete runs on the rest (OW-1).
    // Guides and annotations carry no lock and always go; a lone one is
    // named by its kind in the Undo step (`runDelete`).
    const scene = sceneRef.current
    const go = scene === null || selectedIds.length === 0
      ? selectedIds
      : (leaveBehind(scene, selectedIds, handleToast, { descendants: true, deleting: true }) ?? [])
    if (go.length === 0 && selectedGuides.length === 0 && selectedAnnotations.length === 0) return
    viewportApi.current?.runDelete(go, selectedGuides, selectedAnnotations)
    // A node the delete failed on stays selected.
    setSelection(selectedIds.filter((n) => !go.some((c) => nodeEq(c, n)) || isStillLive(n)))
    setDocRev((r) => r + 1)
  }

  /** Palette: Smooth Off / 1 / 2 / 3 and Bake Smooth on the selected objects
   *  (the same calls Object Info's Smooth row makes). */
  const smoothSelection = (what: number | 'bake') => {
    const scene = sceneRef.current
    if (scene === null) return
    const ids = selectionObjectIds(scene, selectedIds)
    if (ids.length === 0) {
      handleToast(t`Select an object first.`)
      return
    }
    try {
      if (what === 'bake') {
        if (bakeSmooth(scene, ids) === 0) {
          handleToast(t`Nothing selected is smooth. Set a Smooth level first.`)
          setMenuSyncTick((t) => t + 1)
          return
        }
      } else {
        setSmoothLevel(scene, ids, what)
      }
    } catch (err) {
      const level = typeof what === 'number' ? what : Math.max(0, ...ids.map((id) => scene.smooth_level(id)))
      const r = smoothRefusal(err, level)
      handleToast(r.message, r.code)
      // muda already toggled the clicked native check item; re-push the real
      // state so the refused level does not stay checked beside the true one.
      setMenuSyncTick((t) => t + 1)
      return
    }
    refreshAfterPanelMutation()
  }

  /** Object ▸ Soften Edges…: bring up Object Info and put the cursor in its
   *  angle field, so the menu and the panel share one prompt. */
  const revealSoftenAngle = () => {
    if (menuGates?.canSoften !== true) return
    setShowObjectInfo(true)
    showTray()
    // The field mounts once the pane opens; focus it on the next frame.
    requestAnimationFrame(() => {
      const field = document.querySelector<HTMLInputElement>('[data-soften-angle]')
      field?.focus()
      field?.select()
    })
  }

  // ── Copy / Cut / Paste / Paste In Place (Lane D) ─────────────────────────
  const isStructuralNode = (n: NodeRef): boolean =>
    n.kind === 'object' || n.kind === 'group' || n.kind === 'instance'

  /** Copy: `extract_clipboard` of the selection — its structural nodes
   *  (unwrapped, unlike Save to Library's component wrap: a copied plain box
   *  stays a plain box) and its drawing (v1.5 decisions D3: drawn shapes at
   *  the granularity Move uses, whole sketches, detached shapes by their
   *  islands), then store it. Returns what was copied on success (so Cut
   *  deletes exactly what was captured) or `null` on refusal/error — Cut
   *  must NOT delete anything when this fails, or the geometry is lost with
   *  no backup on the clipboard. */
  const doCopy = (source: readonly NodeRef[] = selectedIds): NodeRef[] | null => {
    const scene = sceneRef.current
    if (scene === null) return null
    const structural = source.filter(isStructuralNode)
    const drawing = source.filter(isCopyableDrawing)
    const sel = structuralSelection(structural) ?? { kinds: new Uint8Array(0), ids: new BigUint64Array(0) }
    // Both reads happen while the drawing's names are good (see
    // `withClipboardDrawing`). `null`: nothing to copy.
    const read = (named: ClipboardDrawing) => {
      if (structural.length === 0 && named.shapes === 0) return null
      // The window nonce makes this a CLIPBOARD copy: the kernel stamps
      // every definition the copy carries with where it came from, so a
      // paste back into this same document (handlePaste passes the same
      // nonce) places the ORIGINAL definition — a linked instance, as
      // Move+copy makes — instead of minting an unlinked duplicate. The
      // scene composes its document epoch in, so a copy taken before
      // File ▸ Open/New in this window never links into the new document.
      const bytes = scene.extract_clipboard(sel.kinds, sel.ids, named.json, clipboardSourceIdRef.current)
      // Paste In Place's affine (see ClipboardContent.placementAffine): the
      // kernel's own reconstruction of this exact selection's original world
      // position — `Scene.extract_clipboard_placement` runs the SAME logic
      // `extract_clipboard` used above (crates/kernel's
      // `extract_placement_with_drawing`/`visible_world_bottom_center`, which
      // count the copied drawing too), covering BOTH the identity-axes
      // re-origin case and the moved-axes case, so this can never drift from
      // what the copy actually did and Paste In Place never has to
      // special-case either axes state itself. `undefined` (no visible
      // content) falls back to `null`.
      let placement: Float64Array | number[] | undefined
      try {
        placement = scene.extract_clipboard_placement(sel.kinds, sel.ids, named.json)
      } catch {
        placement = undefined
      }
      return { bytes, shapes: named.shapes, placement }
    }
    let copy: ReturnType<typeof read>
    let unnamed: unknown
    try {
      let reading = false
      try {
        copy = withClipboardDrawing(scene, [...structural, ...drawing], (named) => {
          reading = true
          return read(named)
        })
      } catch (err) {
        // Drawing that cannot be named is left out; a refused read is said.
        if (reading) throw err
        unnamed = err
        copy = read({ json: '[]', shapes: 0 })
      }
    } catch (err) {
      const code = parseKernelErrorCode(err)
      const rawMsg = err instanceof Error ? err.message : String(err)
      handleToast(kernelErrorMessage(code ?? 'Unknown', rawMsg), code ?? undefined)
      return null
    }
    if (copy === null) {
      // With nothing else to copy, why the drawing was left out is the news.
      const code = parseKernelErrorCode(unnamed)
      if (code !== null) handleToast(kernelErrorMessage(code, String(unnamed)), code)
      else if (source.length > 0) handleToast(nothingToCopyToast())
      return null
    }
    const { bytes, shapes } = copy
    const kinds = [...new Set(structural.map((n) => n.kind as string))]
    if (shapes > 0) kinds.push('drawing')
    const placementAffine = copy.placement === undefined ? null : Array.from(copy.placement)
    const objects = structural.length
    // Where the copy came from, so a paste back into this document can link
    // (see clipboard/linkedPaste.ts). A copy that carries drawing has none:
    // a linked paste places only the copied nodes, so it would drop the
    // shapes; the plain paste draws them (and still places the original
    // definitions through the window nonce).
    const linkSource: LinkSource | null =
      shapes > 0
        ? null
        : {
            documentId: scene.ensure_document_id(),
            nonce: clipboardSourceIdRef.current,
            generation: docGenerationRef.current,
            nodes: recordLinkNodes(scene, structural.map((n) => ({ kind: n.kind as 'object' | 'group' | 'instance', id: n.id }))),
          }
    void setClipboardBytes(bytes, objects + shapes, kinds, clipboardSourceIdRef.current, placementAffine, linkSource, shapes).then(() => {
      setClipboardAvailable(true)
      setClipboardRev((r) => r + 1)
      handleToast(copiedToast(objects, shapes))
    })
    return shapes > 0 ? [...structural, ...drawing] : structural
  }

  const handleCopy = () => {
    doCopy()
  }

  const handleCut = () => {
    const scene = sceneRef.current
    // Copying a locked thing is allowed; deleting it is not, so Cut leaves
    // locked items in place (OW-1) and puts only what it removes on the
    // clipboard: a paste must never bring back a copy of what stayed.
    const kept = scene === null ? selectedIds : leaveBehind(scene, selectedIds, handleToast, { descendants: true })
    if (kept === null) return
    const copied = doCopy(kept)
    if (copied === null) return
    // Delete exactly what the copy carried (a picked curve's whole shape).
    const go = scene === null ? copied : cutTargets(scene, copied)
    viewportApi.current?.runDelete(go, [], [], { cut: true })
    // Only nodes were copied: guides and annotations stay, still selected.
    setSelection((cur) => cur.filter((n) => !isNodeItem(n) || !go.some((c) => nodeEq(c, n))))
    setDocRev((r) => r + 1)
  }

  /** Paste (cursor placement) / Paste In Place (identity affine, no
   *  gesture). Both resolve the clipboard the same way: this window's own
   *  cache first, else a fresh pull from the shared Tauri shell state (a
   *  cross-window paste with nothing copied locally yet). */
  const handlePaste = (inPlace: boolean, mode: 'default' | 'independent' | 'linked' = 'default') => {
    void (async () => {
      // ALWAYS await a fresh pull before reading — never trust the local
      // cache outright. Under Tauri, the focus-triggered refresh effect
      // may still be in flight (switch straight into this window and hit
      // ⌘V before its `clipboard_get` round trip lands): reading local
      // `current` unconditionally here could hand back a stale
      // cross-window clipboard. `refreshClipboardFromShell` is a no-op on
      // the web build and cheap (and correctly a no-op) when this
      // window's own cache already matches the shell's bytes — see its
      // doc comment.
      await refreshClipboardFromShell()
      const content = getClipboard()
      if (content === null) return // nothing to paste; the shortcut/menu is a silent no-op
      const scene = sceneRef.current
      if (scene === null) return

      // A linked paste: same document, same window, every copied node still
      // live. The preference picks the default; the menu can force either.
      const plan = planPaste(
        mode,
        getCopiesLinked(),
        resolveLinkSource(scene, content.linkSource, clipboardSourceIdRef.current, docGenerationRef.current),
        clipboardSourceIdRef.current,
      )
      if (plan.kind === 'refuse') {
        // Asked for a link and none is possible: say so instead of quietly
        // pasting something else.
        handleToast(t`This can't be pasted linked: the original isn't in this model any more, or this copy came from another model. Use Paste independent instead.`)
        return
      }
      const linkNodes = plan.kind === 'linked' ? plan.nodes : null
      // A link the kernel would refuse (a locked holder, another group open)
      // gives way to an independent copy, and says so.
      const blocked = linkNodes !== null && !canLinkNow(scene, linkNodes)
      // Paste independent gets its own shape: no provenance to reuse by.
      const [sourceId, contentHash] = mode === 'independent' ? [undefined, undefined] : [content.sourceId, content.contentHash]
      // An independent paste must not link back to the originals either:
      // without the window's origin the kernel makes its own definitions.
      const pasteOrigin =
        plan.kind === 'plain'
          ? (plan.origin ?? independentPasteOrigin(clipboardSourceIdRef.current))
          : clipboardSourceIdRef.current

      if (inPlace) {
        if (linkNodes !== null && !blocked) {
          try {
            const { result, sources } = pasteLinkedCopies(scene, linkNodes, content.placementAffine, new Float64Array(content.placementAffine ?? [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0]))
            repointLinkSource(content, sources)
            viewportApi.current?.refreshScene()
            setSelection(result.rootIds.map((id) => ({ kind: 'instance' as const, id })))
          } catch (err) {
            const code = parseKernelErrorCode(err)
            const rawMsg = err instanceof Error ? err.message : String(err)
            handleToast(kernelErrorMessage(code ?? 'Unknown', rawMsg), code ?? undefined)
          }
          return
        }
        // The kernel-computed reconstruction affine — see
        // `ClipboardContent.placementAffine`'s doc comment for why a bare
        // identity affine would NOT overlap the original in EITHER axes
        // state extract_item has (identity re-origin, or a moved frame).
        // `null` (no content to anchor on) falls back to plain identity.
        const affine = new Float64Array(
          content.placementAffine ?? [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0],
        )
        let raw: unknown
        try {
          raw = scene.insert_item(
            content.bytes,
            affine,
            sourceId,
            contentHash,
            pasteOrigin,
          )
        } catch (err) {
          const code = parseKernelErrorCode(err)
          const rawMsg = err instanceof Error ? err.message : String(err)
          handleToast(kernelErrorMessage(code ?? 'Unknown', rawMsg), code ?? undefined)
          return
        }
        const result = parseInsertResult(raw)
        // Additive kernel mutation made outside a tool — refreshScene is the
        // harness's own choke point for exactly this (re-tessellate +
        // reconcile + docRev, see ViewportApi.refreshScene's doc comment).
        viewportApi.current?.refreshScene()
        const refs: NodeRef[] = result.rootKinds.map((k, i) => ({
          kind: k === 0 ? 'object' as const : k === 1 ? 'group' as const : 'instance' as const,
          id: result.rootIds[i],
        }))
        // The pasted drawing, found again by geometry (v1.5 decisions D3).
        refs.push(...pastedDrawingRefs(scene, result.drawn))
        setSelection(refs)
        if (blocked) handleToast(cannotLinkNotice())
        return
      }

      // Cursor placement: arm the same one-shot LibraryPlaceTool the Library
      // browser uses, with a ghost built straight from the clipboard bytes.
      //
      // A linked paste places the LIVE nodes, which may have been edited
      // since Copy, so the ghost (and the bounds the snap and the origin
      // cue use) come from a fresh copy of them. A plain paste can still
      // place live definitions, which the kernel's preview shows. No
      // preview (nothing links, or it cannot be built) means the copy-time
      // bytes already are the paste.
      let previewBytes = content.bytes
      let orientation = content.placementAffine
      const linkedNow = linkNodes === null || blocked ? null : linkedGhostParts(scene, linkNodes, content.placementAffine, clipboardSourceIdRef.current)
      // The one part of an unmoved source is its own bytes and frame.
      const live = linkedNow !== null && linkedNow[0].move === null ? linkedNow[0].bytes : null
      if (live !== null) {
        previewBytes = live
      } else if (linkedNow === null) {
        try {
          const shown = pasteOrigin === undefined ? undefined : scene.clipboard_paste_preview(content.bytes, pasteOrigin)
          if (shown !== undefined) previewBytes = shown
        } catch {
          // Fall back to the copy-time bytes; the placement itself decides.
        }
      }
      imagePlacementTokenRef.current += 1
      let ghost: Awaited<ReturnType<typeof buildItemGhost>>
      try {
        ghost = linkedNow !== null && live === null ? await buildLinkedGhost(linkedNow) : await buildItemGhost(previewBytes)
      } catch (err) {
        handleToast(t`Couldn't preview the paste: ${ph({ reason: friendlyErrorText(err) })}`, parseKernelErrorCode(err) ?? undefined)
        return
      }
      viewportApi.current?.armLibraryPlacement({
        // A linked paste that can no longer link inserts these, turned by
        // `orientation`: they must be the pair the ghost was built from.
        bytes: live ?? content.bytes,
        sourceId: sourceId ?? null,
        contentHash: contentHash ?? null,
        // The paste half of the clipboard link (see doCopy): the same
        // window nonce, so an instance copied from THIS document places
        // its original definition rather than an unlinked copy.
        origin: pasteOrigin,
        orientation,
        displayName: content.kinds.length === 1 && content.kinds[0] === 'drawing' ? t`Pasted shapes` : t`Pasted objects`,
        ghost: ghost.group,
        bboxMin: ghost.bboxMin,
        bboxMax: ghost.bboxMax,
        linkedCommit:
          linkNodes === null
            ? undefined
            : (affine) => {
                // The source may have gone while the ghost was up, or
                // become one that cannot be linked.
                const nodes = resolveLinkSource(scene, content.linkSource, clipboardSourceIdRef.current, docGenerationRef.current)
                if (nodes === null) return originalGoneNotice()
                if (blocked || !canLinkNow(scene, nodes)) return cannotLinkNotice()
                const { result, sources } = pasteLinkedCopies(scene, nodes, content.placementAffine, affine)
                // Recorded on the clipboard this ghost came from, which may
                // no longer be the current one.
                repointLinkSource(content, sources)
                return result
              },
      })
    })()
  }

  const menuActionRef = useRef<(payload: string) => void>(() => {})
  menuActionRef.current = (payload: string) => {
    // The Preview wall (src/preview): a command this build withholds is
    // dropped here, wherever it came from (the native menu, a keymap chord,
    // the palette, the dock, a saved binding).
    if (!actionAllowed(payload)) return
    // A plugin toolbar's check item in the native menu
    // (`plugin-toolbar:<plugin id>:<toolbar id>`). It shows or hides a
    // toolbar and leaves the document alone, so a running command does not
    // hold it, as with the web menu bar's own entry. (Dropping it would also
    // leave the check mark the native menu has already flipped.)
    if (payload.startsWith('plugin-toolbar:')) {
      const [, plugin, toolbar] = payload.split(':')
      togglePluginToolbar(`${plugin}/${toolbar}`)
      return
    }
    // A plugin command holds the document (docs/agents/PLUGINS.md
    // "Compounds"): a command that would act on it pulses the busy notice
    // and does nothing (busy/commandClass.ts).
    if (busyBlocks(payload, heldNow())) {
      pulseBusy()
      return
    }
    // A plugin's item (menu bar, rail, dock, palette, native menu): the
    // host runs it with the window's state as it is now.
    if (payload.startsWith('plugin:')) {
      void pluginUi?.run(payload, pluginAppState())
      return
    }
    // Palette "jump" entries (dynamic Model group) carry their target in the
    // id. Nodes: select + reveal in the Outliner/Object Info (the tree
    // scrolls its primary selection into view). Tags: reveal + flash in the
    // Tags panel.
    if (payload.startsWith('jump-node:')) {
      const [, kindStr, idStr] = payload.split(':')
      const kind = kindStr as NodeRef['kind']
      if ((kind === 'object' || kind === 'group' || kind === 'instance') && /^\d+$/.test(idStr)) {
        setSelection([{ kind, id: BigInt(idStr) }])
        setShowModelInfo(true)
        setShowObjectInfo(true)
        showTray()
      }
      return
    }
    if (payload.startsWith('jump-tag:')) {
      const key = payload.slice('jump-tag:'.length)
      setShowTags(true)
      showTray()
      const nonce = ++revealNonceRef.current
      setRevealTag({ key, nonce })
      // Let the highlight fade back out unless another jump superseded it.
      setTimeout(() => {
        setRevealTag((cur) => (cur?.nonce === nonce ? null : cur))
      }, 2000)
      return
    }
    // Command palette's dynamic 'Library' group (frame 1e): Enter goes
    // straight to cursor placement (materials: straight into the palette) —
    // the Library modal never opens for this path, unlike a tile click in
    // the dialog itself.
    if (payload.startsWith('insert-library:')) {
      const fileName = payload.slice('insert-library:'.length)
      const entry = libraryIndex.find((e) => e.fileName === fileName)
      void (async () => {
        const store = libraryStore()
        if (!store.available()) return
        let bytes: Uint8Array
        try {
          bytes = await store.read(fileName)
        } catch (err) {
          handleToast(t`Couldn't read library item: ${ph({ reason: err instanceof Error ? err.message : String(err) })}`)
          return
        }
        if (entry?.category === 'material') {
          const scene = sceneRef.current
          if (scene === null) return
          let ids: BigUint64Array
          try {
            ids = insertPaletteItem(scene, bytes)
          } catch (err) {
            const code = parseKernelErrorCode(err)
            const rawMsg = err instanceof Error ? err.message : String(err)
            handleToast(kernelErrorMessage(code ?? 'Unknown', rawMsg), code ?? undefined)
            return
          }
          // Palette entries serialize into the document (adversarial
          // review S10) — same dirty-marking as the dialog's flows.
          reconcileRef.current()
          setDocRev((r) => r + 1)
          if (ids.length > 0) handleToast(t`Added "${ph({ name: entry.displayName })}" to palette.`)
          return
        }
        if (refuseInsertIntoLibraryEdit()) return
        imagePlacementTokenRef.current += 1
        const displayName = entry?.displayName ?? fileName
        let ghost: Awaited<ReturnType<typeof buildItemGhost>>
        try {
          ghost = await buildItemGhost(bytes)
        } catch (err) {
          handleToast(t`Couldn't preview "${displayName}": ${ph({ reason: friendlyErrorText(err) })}`, parseKernelErrorCode(err) ?? undefined)
          return
        }
        const contentHash = await sha256Hex(bytes)
        const gen = ++insertingGenRef.current
        setInsertingItem(displayName)
        viewportApi.current?.armLibraryPlacement(
          {
            bytes,
            sourceId: entry?.sourceId ?? null,
            contentHash,
            displayName,
            ghost: ghost.group,
            bboxMin: ghost.bboxMin,
            bboxMax: ghost.bboxMax,
          },
          () => {
            if (insertingGenRef.current === gen) setInsertingItem(null)
          },
        )
      })()
      return
    }
    switch (payload) {
      case 'new':      newDocumentRef.current(); break
      case 'open':     openDocumentRef.current(); break
      case 'import':   importDocumentRef.current(); break
      case 'import-image': void importImageRef.current(); break
      case 'export':   void openExport(); break
      case 'print':    setPrintDialogOpen(true); break
      // macOS native "Open on Phone…" — always enabled natively (macOS has
      // no live disabled-state push for it, same posture as
      // save-to-library-doc), so the empty-document gate the web MenuBar
      // enforces via `openOnPhoneDisabled` is enforced here with a toast.
      case 'open-on-phone':
        if (phoneShareDisabled) handleToast(t`Nothing to share yet — the document is empty`)
        else setPhoneShareOpen(true)
        break
      case 'draw-3d-text': openTextDialog(); break
      case 'save':     saveDocumentRef.current(); break
      case 'save-as':  saveAsDocumentRef.current(); break
      case 'revert-to-saved':
        if (canRevertToSaved(docSessionRef.current)) setRevertPromptOpen(true)
        break
      case 'undo':     handleUndoRef.current(); break
      case 'redo':     handleRedoRef.current(); break
      // On macOS the native Edit items carry key equivalents and are
      // ungated, so a Cmd+C/X/A pressed while a text field has focus lands
      // HERE (WebKit gave the page the key first; the field itself has no
      // editing key equivalents of its own) — forward it to the field's
      // editing command instead of the scene. Paste In Place in a field is
      // simply not ours. See main.rs's Edit menu comment.
      case 'edit-select-all':
        // oxlint-disable-next-line lingui/no-unlocalized-strings -- editing command name
        if (forwardToTextField('selectAll')) break
        // The welcome screen is modal: on the macOS desktop AppKit runs the
        // native Select All key equivalent before the page can swallow it.
        if (welcomeOpenRef.current) break
        viewportApi.current?.selectAll()
        break
      // Select None / Invert Selection have no text-field analog: like
      // Paste In Place, a fire that lands while a field has focus (the
      // native macOS ⇧⌘A key equivalent reaches here regardless) simply
      // does nothing rather than changing the scene selection out from
      // under an in-progress rename. The Outliner filter holds no edit, so
      // Select None works from it: a native menu click leaves focus there.
      case 'edit-select-none':
        if ((isTextFieldFocused() && !isOutlinerFilterFocused()) || welcomeOpenRef.current) break
        handleSelectNone()
        break
      case 'edit-invert-selection':
        if (isTextFieldFocused()) break
        viewportApi.current?.invertSelection()
        break
      case 'edit-delete': deleteSelection(); break
      // Object ▸ Smooth levels: curveActions.ts says which level each id sets.
      case 'smooth-off':
      case 'smooth-1':
      case 'smooth-2':
      case 'smooth-3': {
        const level = smoothLevelFor(payload)
        if (level !== undefined) smoothSelection(level)
        break
      }
      case 'bake-smooth': smoothSelection('bake'); break
      case 'soften-edges': revealSoftenAngle(); break
      case 'edit-copy':
        if (forwardToTextField('copy')) break
        handleCopy()
        break
      case 'edit-cut':
        if (forwardToTextField('cut')) break
        handleCut()
        break
      case 'edit-paste':
        // Desktop only: the native Edit item fires here even while a text
        // field has focus (see main.rs's Edit menu comment) — paste OS text
        // into the field through the clipboard plugin instead of the scene.
        // On the web the browser pastes into fields itself and this
        // dispatch only ever comes from the in-app menu.
        if (isTauri && isTextFieldFocused()) {
          void import('@tauri-apps/plugin-clipboard-manager').then(({ readText }) =>
            pasteTextIntoFocusedField(readText),
          )
          break
        }
        handlePaste(false)
        break
      case 'edit-paste-in-place':
        if (isTextFieldFocused()) break
        handlePaste(true)
        break
      case 'edit-paste-independent':
        if (isTextFieldFocused()) break
        handlePaste(false, 'independent')
        break
      case 'edit-paste-linked':
        if (isTextFieldFocused()) break
        handlePaste(false, 'linked')
        break
      case 'close':
        // Trigger the beforeunload / close-guard path by emitting the
        // Tauri window close request — handled by the close guard effect.
        import('@tauri-apps/api/window').then(({ getCurrentWindow }) => {
          getCurrentWindow().close().catch(() => { /* ignore */ })
        }).catch(() => { /* ignore */ })
        break
      // Tool activations from native menu
      /* oxlint-disable lingui/no-unlocalized-strings -- ToolName identifiers, not copy */
      case 'tool-select':
      case 'tool-rectangle':
      case 'tool-circle':
      case 'tool-polygon':
      case 'tool-arc':
      case 'tool-line':
      case 'tool-pushpull':
      case 'tool-follow-me':
      case 'tool-revolve':
      case 'tool-loft':
      case 'tool-skin':
      case 'tool-deform-twist':
      case 'tool-deform-bend':
      case 'tool-deform-taper':
      case 'tool-deform-bend-path':
      case 'tool-offset':
      case 'tool-fillet':
      case 'tool-chamfer':
      case 'tool-path-array':
      case 'tool-shell':
      case 'tool-project':
      case 'tool-eraser':
      case 'tool-paint':
      case 'tool-position-texture':
      case 'tool-move':
      case 'tool-rotate':
      case 'tool-scale':
      case 'tool-flip':
      case 'tool-tape-measure':
      case 'tool-dimension':
      case 'tool-protractor':
      case 'tool-slice':
      case 'tool-section-plane':
      case 'tool-edit-vertex':
      case 'tool-axes':
      case 'tool-text':
      case 'tool-orbit':
      case 'tool-pan':
      case 'tool-zoom':
      case 'tool-position-camera':
      case 'tool-walk':
      case 'tool-look-around':
      case 'tool-zoom-window':
        // Every tool command: the table in tools/toolActions.ts says which tool
        // it opens and what mode it sets first.
        runToolAction(payload, activateTool)
        break
      /* oxlint-enable lingui/no-unlocalized-strings */
      case 'toggle-parallel-projection': viewportApi.current?.toggleProjection(); break
      // Camera ▸ Fly (docs/design/fly-navigation.md §10): the LATCHED fly
      // mode for trackpads — a hold of the right button needs no menu.
      case 'toggle-fly':          viewportApi.current?.toggleFlyLatched(); break
      // Window pane toggles — must use functional updaters (StrictMode safe)
      case 'toggle-model-info':   toggleSection(setShowModelInfo, trayTitle.outliner); break
      case 'toggle-materials':    toggleSection(setShowMaterials, trayTitle.materials); break
      case 'toggle-components':   toggleSection(setShowComponents, trayTitle.components); break
      case 'toggle-tags':         toggleSection(setShowTags, trayTitle.tags); break
      case 'toggle-scenes':       toggleSection(setShowScenes, trayTitle.scenes); break
      case 'toggle-changes':      toggleSection(setShowChanges, trayTitle.changes); break
      case 'toggle-object-info':  toggleSection(setShowObjectInfo, trayTitle.objectInfo); break
      case 'toggle-tray':         toggleTray(); break
      case 'toggle-compact-rail': toggleRailNarrow(); break
      case 'toggle-dock':         toggleDock(); break
      case 'toggle-debug-log':    setShowDebugLog((v) => !v); break
      case 'toggle-axes':         setShowAxes((v) => !v); break
      case 'toggle-part-axes':    setShowPartAxes(!getShowPartAxes()); break
      case 'toggle-hide-rest':    setHideRestOfModel(!getHideRestOfModel()); break
      case 'toggle-realistic-materials': setRealisticMaterials(!currentRealisticMaterials()); break
      case 'reset-axes':         viewportApi.current?.resetAxes(); break
      case 'toggle-grid':         setShowGrid((v) => !v); break
      case 'toggle-xray':         toggleXray(); break
      case 'toggle-wireframe':    toggleWireframe(); break
      case 'toggle-guides':       setShowGuides((v) => !v); break
      case 'toggle-tangent-edges': setTangentEdgesVisible((v) => !v); break
      case 'toggle-section-active': viewportApi.current?.toggleSectionActive(); break
      case 'edit-delete-guides':  viewportApi.current?.deleteAllGuides(); break
      case 'zoom-extents':        handleZoomExtentsRef.current(); break
      case 'view-top':            viewportApi.current?.setStandardView('top'); break
      case 'view-bottom':         viewportApi.current?.setStandardView('bottom'); break
      case 'view-front':          viewportApi.current?.setStandardView('front'); break
      case 'view-back':           viewportApi.current?.setStandardView('back'); break
      case 'view-left':           viewportApi.current?.setStandardView('left'); break
      case 'view-right':          viewportApi.current?.setStandardView('right'); break
      case 'view-iso':            viewportApi.current?.setStandardView('iso'); break
      case 'view-home':           viewportApi.current?.goHomeView(); break
      case 'open-settings':       openSettingsRef.current(); break
      case 'report-bug': handleReportBug(); break
      case 'sent-reports': handleSentReports(); break
      case 'open-guide': handleOpenGuide(); break
      case 'open-library':   openLibraryEntry(); break
      case 'toggle-library': openLibraryEntry(); break
      case 'open-plugins':   openPluginsEntry(); break
      case 'purge-unused': requestPurgeUnused(); break
      case 'make-solid': {
        // Object ▸ Make Solid…: the selected objects when anything is
        // selected, else the whole model.
        const scene = sceneRef.current
        const ids = scene === null ? [] : selectionObjectIds(scene, selectedIds)
        // A selection of sketches is the second input; one that also holds
        // Objects keeps today's behavior (the Objects' wizard).
        const sketches = selectedSketchIds(selectedIds, scene ?? undefined)
        if (ids.length > 0) openMakeSolid('selection', ids)
        else if (sketches.length > 0) openMakeSolidSketches(sketches)
        else openMakeSolid('model')
        break
      }
      case 'model-health': openModelHealth(); break
      // Contextual dock only (needs a single selected object/group/instance)
      // — same posture as 'enter-context' above: excused from the palette
      // in registry.ts rather than registered, since it needs a picked node.
      case 'save-to-library': {
        if (selectedIds.length !== 1) break
        const node = selectedIds[0]
        const sel = structuralSelection([node])
        if (sel === null) {
          // oxlint-disable-next-line lingui/no-unlocalized-strings -- kernel error code identifier
          handleToast(kernelErrorMessage('InvalidSelection', ''), 'InvalidSelection')
          break
        }
        setSaveToLibraryTarget({
          kind: 'selection',
          nodeKinds: sel.kinds,
          nodeIds: sel.ids,
          defaultName: librarySelectionDisplayName(node),
        })
        break
      }
      case 'save-to-library-doc': {
        // A document that is just one drawn open chain saves as a profile
        // item, and offers to replace the one it was opened from.
        const defaultName = documentName(docSession)
        const scene = sceneRef.current
        void (async () => {
          let asProfile: Uint8Array | null = null
          // Profiles belong to the Fillet preview (the Preview wall): without
          // it a drawn chain saves as an ordinary model.
          if (scene !== null && behaviorEnabled('fillet-profiles')) {
            try {
              const bytes = scene.extract_document_item(JSON.stringify({ category: 'profile' }))
              if ((await readItemSummary(bytes)).profile_chain_only) asProfile = bytes
            } catch {
              /* not a profile; the ordinary model save follows */
            }
          }
          if (scene === null || asProfile === null) {
            setSaveToLibraryTarget({ kind: 'document', defaultName })
            return
          }
          const source = profileSourceRef.current
          setSaveToLibraryTarget({
            kind: 'profile',
            defaultName: source?.name ?? defaultName,
            build: (meta) => scene.extract_document_item(JSON.stringify(meta)),
            rows: await profileWidthRows(asProfile),
            replace: source !== null && source.id !== '' ? source : undefined,
          })
        })()
        break
      }
      case 'open-palette':        openPalette(); break
      // Contextual dock only — these need the current selection, not
      // just a bare trigger, so unlike every case above they aren't also
      // reachable from a static native-menu item; the dock and (once
      // adds outliner actions there too) other selection-aware UI are the
      // only callers. handleUngroup/handleMakeUnique already read
      // `selectedIds` from their own closure (no args needed); this case is
      // defined before their `const` declarations later in this render, but
      // the switch only ever *runs* on a later click, by which point this
      // render has fully executed and the closure sees the real function.
      case 'enter-context':
        // Entry convergence (docs/design/group-session.md): the dock can
        // hand this ANY selected node kind, including a group/instance
        // buried behind session frames that aren't open yet — `enterNode`
        // (not the simpler `handleEnterContext`) opens/closes exactly the
        // frames needed.
        if (selectedIds.length === 1) enterNode(selectedIds[0])
        break
      case 'ungroup': handleUngroup(); break
      case 'make-unique': handleMakeUnique(); break
      case 'explode-instance': handleExplodeInstance(); break
      // Edit-menu object commands (also reachable from the contextual dock
      // via the aliases above). Selection-gated: the native menu items are
      // enabled/disabled through sync_menu_state, and the handlers themselves
      // re-check the selection, so a stale click is a no-op.
      case 'edit-group': handleGroup(); break
      case 'edit-ungroup': handleUngroup(); break
      case 'edit-make-component': handleMakeComponent(); break
      case 'edit-place-copy': handlePlaceInstance(); break
      case 'edit-explode': handleExplodeInstance(); break
      case 'edit-make-unique': handleMakeUnique(); break
      case 'edit-link-identical-copies': handleLinkSimilar('menu'); break
      case 'edit-unlink': handleUnlink(false); break
      case 'edit-unlink-all': handleUnlink(true); break
      case 'edit-select-all-copies': handleSelectAllCopies(); break
      case 'edit-lock': handleLock(); break
      case 'edit-unlock-selected': handleUnlock(false); break
      case 'edit-unlock-all': handleUnlock(true); break
      case 'edit-hide': handleHide(); break
      case 'edit-unhide-last': handleUnhideLast(); break
      case 'edit-unhide-all': handleUnhideAll(); break
      case 'edit-rename': handleRename(); break
      case 'edit-flip-red': handleFlipAlong(0); break
      case 'edit-flip-green': handleFlipAlong(1); break
      case 'edit-flip-blue': handleFlipAlong(2); break
      case 'edit-union': handleBoolean(0); break
      case 'edit-subtract': handleBoolean(1); break
      case 'edit-intersect': handleBoolean(2); break
      // View ▸ Scenes (docs/design/scenes.md §5): Add/Update/Next/Previous
      // drive the ScenesController exclusively — see its own module doc on
      // why the UI never reaches the kernel directly for Scenes.
      case 'scenes-add': addSceneFromMenu(); break
      case 'scenes-update': {
        const sid = scenesRef.current.activeSid
        if (sid !== null) scenesRef.current.update(sid)
        break
      }
      case 'scenes-next': scenesRef.current.next(); break
      case 'scenes-previous': scenesRef.current.previous(); break
      case 'scenes-transitions': setSceneTransitions(!sceneTransitionsOn); break
    }
  }

  // ---------------------------------------------------------------- native menu-action listener (Tauri only)
  // Registered once; dispatches through menuActionRef so the handler is always
  // the latest one (HMR/StrictMode safe).
  useEffect(() => {
    if (!isTauri) return
    let unlisten: (() => void) | undefined
    let cancelled = false
    // Window-scoped listener (NOT the module-level `listen`, whose Any
    // target also receives events emit_to'd at OTHER document windows —
    // with File ▸ New's multi-window support, a menu action must only run
    // in the window it was routed to).
    import('@tauri-apps/api/webviewWindow').then(({ getCurrentWebviewWindow }) => {
      return getCurrentWebviewWindow().listen<string>('menu-action', (event) => {
        // A native Edit command while a plugin window has the focus is that
        // window's (its text field's, or dropped), not the model's. Asked
        // here only: a key or a click in Hew's own UI never reaches it.
        if (surfaceEditRef.current?.(event.payload, readClipboardText) === true) return
        menuActionRef.current(event.payload)
      })
    }).then((fn) => { if (cancelled) fn(); else unlisten = fn }).catch(() => { /* ignore if not in Tauri */ })
    return () => { cancelled = true; unlisten?.() }
  }, [])

  // ---------------------------------------------------------------- library-window bridge (Tauri only)
  // The native Library window owns no document; its actions arrive here —
  // at the ACTIVE document window — via `library_dispatch` (main.rs), the
  // same routing as native menu actions. The item is re-resolved from the
  // shared store by name, then handed to the exact handlers the web
  // build's in-app modal uses, so the two hostings cannot drift.
  const libraryBridgeRef = useRef({
    onLibraryInsert,
    onLibraryOpenAsDocument,
    onLibraryEdit,
    onLibraryPaintWith,
    onLibraryAddToPalette,
    onLibraryUseProfile,
    onLibrarySaveProfileCopy,
    openLibraryReview,
    handleToast,
    pulseIfHeld,
  })
  libraryBridgeRef.current = {
    onLibraryInsert,
    onLibraryOpenAsDocument,
    onLibraryEdit,
    onLibraryPaintWith,
    onLibraryAddToPalette,
    onLibraryUseProfile,
    onLibrarySaveProfileCopy,
    openLibraryReview,
    handleToast,
    pulseIfHeld,
  }
  useEffect(() => {
    if (!isTauri) return
    let unlisten: (() => void) | undefined
    let cancelled = false
    import('@tauri-apps/api/webviewWindow').then(({ getCurrentWebviewWindow }) => {
      return getCurrentWebviewWindow().listen<string>('library-action', (event) => {
        void (async () => {
          const bridge = libraryBridgeRef.current
          let payload: { action?: string; fileName?: string }
          try {
            payload = JSON.parse(event.payload) as { action?: string; fileName?: string }
          } catch {
            return
          }
          if (payload.action === 'review') {
            closeSettings()
            bridge.openLibraryReview()
            return
          }
          const fileName = payload.fileName
          if (fileName === undefined) return
          // Insert, open, edit, paint, add to palette and use profile are
          // floored here: the Library window may not have heard of the hold.
          const writes = ['insert', 'open', 'edit', 'paint', 'add-palette', 'use-profile'].includes(payload.action ?? '')
          if (writes && bridge.pulseIfHeld()) return
          // What acts on this window closes Settings first (D31).
          if (['insert', 'open', 'edit', 'paint', 'use-profile'].includes(payload.action ?? '')) closeSettings()
          // A built-in profile is not a file: it is read from the kernel.
          if (fileName.startsWith('builtin:')) {
            const bundled = (await bundledProfiles()).find((p) => p.id === fileName)
            if (bundled === undefined) return
            const item = builtInProfileItem(bundled.id, bundled.name)
            if (payload.action === 'use-profile') bridge.onLibraryUseProfile(item, null)
            else if (payload.action === 'save-copy') bridge.onLibrarySaveProfileCopy(item)
            return
          }
          const store = libraryStore()
          if (!store.available()) return
          try {
            const bytes = await store.read(fileName)
            const hash = await sha256Hex(bytes)
            const summary = await readItemSummary(bytes)
            const entries = await store.list()
            const file = entries.find((e) => e.fileName === fileName) ?? {
              fileName,
              size: bytes.length,
              mtimeMs: 0,
            }
            const item = buildLibraryItem(file, summary, hash)
            // if/else rather than switch: the palette drift-guard test
            // scrapes `case '…':` labels out of this file as menu action
            // ids, and these are library-window verbs, not palette actions.
            const action = payload.action
            // A command can take the document while the item is read.
            if (writes && bridge.pulseIfHeld()) return
            if (action === 'insert') bridge.onLibraryInsert(item, bytes)
            else if (action === 'open') bridge.onLibraryOpenAsDocument(item, bytes)
            else if (action === 'edit') bridge.onLibraryEdit(item)
            else if (action === 'paint') bridge.onLibraryPaintWith(item, bytes)
            else if (action === 'add-palette') bridge.onLibraryAddToPalette(item, bytes)
            else if (action === 'use-profile') bridge.onLibraryUseProfile(item, bytes)
          } catch (err) {
            bridge.handleToast(
              t`Couldn't read library item: ${ph({ reason: err instanceof Error ? err.message : String(err) })}`,
            )
          }
        })()
      })
    }).then((fn) => { if (cancelled) fn(); else unlisten = fn }).catch(() => { /* ignore if not in Tauri */ })
    return () => { cancelled = true; unlisten?.() }
  }, [])

  // Push this document's placements to the Library window: on every change,
  // on that window's mount-time request, and when THIS window gains focus
  // (multi-window: the focused document's counts are the ones the Library
  // shows).
  useEffect(() => {
    if (!isTauri) return
    let cancelled = false
    const unlisteners: Array<() => void> = []
    void import('@tauri-apps/api/event').then(async ({ listen }) => {
      const push = (): void => {
        let paletteHashes: string[] = []
        try {
          const scene = sceneRef.current
          if (scene !== null) {
            paletteHashes = JSON.parse(scene.palette_content_hashes_json()) as string[]
          }
        } catch {
          /* hashes are a badge nicety — never block the placements push */
        }
        // Routed through the SHELL, which forwards only the ACTIVE document
        // window's push — a background window's data can never race the
        // active one's into the Library (adversarial review).
        void import('@tauri-apps/api/core').then(({ invoke }) =>
          invoke('library_push_placements', {
            payload: JSON.stringify({ placements: libraryPlacements, linkStates: libraryItemStates, paletteHashes, busyReason: busyReason ?? null }),
          }),
        ).catch(() => { /* the Library window may simply not exist */ })
      }
      push()
      const u1 = await listen('library-placements-request', push)
      if (cancelled) { u1(); return }
      unlisteners.push(u1)
      const { getCurrentWebviewWindow } = await import('@tauri-apps/api/webviewWindow')
      const u2 = await getCurrentWebviewWindow().listen('tauri://focus', push)
      if (cancelled) { u2(); return }
      unlisteners.push(u2)
    }).catch(() => { /* ignore if not in Tauri */ })
    return () => {
      cancelled = true
      unlisteners.forEach((u) => u())
    }
  }, [libraryPlacements, libraryItemStates, busyReason])

  // ---------------------------------------------------------------- menu-open-path listener (Tauri only)
  // Emitted by Rust when a recent-file menu item is clicked, or when a file
  // is opened via the macOS "open document" Apple event (warm case). The
  // startup-handoff effect below waits for this registration before telling
  // the shell the window is ready for live delivery.
  useEffect(() => {
    if (!isTauri) return
    let unlisten: (() => void) | undefined
    let cancelled = false
    // Window-scoped for the same multi-window reason as menu-action above.
    import('@tauri-apps/api/webviewWindow').then(({ getCurrentWebviewWindow }) => {
      return getCurrentWebviewWindow().listen<string>('menu-open-path', (event) => {
        void openFromOutside(event.payload)
      })
    }).then((fn) => {
      if (cancelled) { fn(); return }
      unlisten = fn
      openListenerReadyRef.current?.resolve()
    }).catch(() => {
      // Registration failed — resolve anyway so the handoff effect (which
      // only needs the poll path in that case) can proceed.
      openListenerReadyRef.current?.resolve()
    })
    return () => { cancelled = true; unlisten?.() }
  }, []) // openPath accessed via openPathRef — no dep needed

  // A package the shell was handed (a second launch, a macOS open) arrives
  // with no path, only to be said. One from a cold start is polled below.
  useEffect(() => {
    if (!isTauri || !noticesPackages()) return
    let unlisten: (() => void) | undefined
    let cancelled = false
    import('@tauri-apps/api/webviewWindow').then(({ getCurrentWebviewWindow }) => {
      return getCurrentWebviewWindow().listen('plugin-package-opened', () => showPackageNoticeRef.current())
    }).then((fn) => { if (cancelled) fn(); else unlisten = fn }).catch(() => { /* ignore if not in Tauri */ })
    return () => { cancelled = true; unlisten?.() }
  }, [])

  // ---------------------------------------------------------------- open-window list (Tauri only)
  // Feeds the in-app MenuBar's Window-menu tail (Windows/Linux — macOS's
  // native menu renders its own tail shell-side). `list_windows` seeds this
  // window's initial view; the shell's `window-list` broadcast (emitted to
  // every window on create/destroy/focus/title-change — see
  // refresh_window_list in main.rs) keeps it live after that. A plain
  // (non-window-scoped) listener is correct here, unlike menu-action/
  // menu-open-path above: the list is identical for every window and
  // reading it is never destructive.
  useEffect(() => {
    if (!isTauri) return
    let unlisten: (() => void) | undefined
    let cancelled = false
    // Register the listener BEFORE doing any fetch. The reverse order (fetch
    // and listen started in parallel) raced this window's OWN startup
    // delivery: a freshly spawned window's docSession-title-push effect
    // (below) can invoke `set_window_title` — broadcasting the corrected
    // title — before this window's own `window-list` listener has finished
    // its dynamic import + subscribe round trip. That broadcast would then
    // be silently dropped (nobody listening yet), with nothing to correct it
    // until the next focus/create/destroy event fires a fresh one — exactly
    // the "stays Untitled until focused" symptom. Listening first means
    // nothing between mount and "listener ready" can be missed: anything
    // already committed shell-side by then is picked up by the catch-up
    // fetch below, and anything after is captured live by the listener.
    let broadcastSeenSinceListening = false
    import('@tauri-apps/api/event').then(({ listen }) =>
      listen<{ label: string; title: string; focused: boolean }[]>('window-list', (event) => {
        broadcastSeenSinceListening = true
        setWindowList(event.payload)
      }),
    ).then((fn) => {
      if (cancelled) { fn(); return }
      unlisten = fn
      // Catch-up fetch, now that the listener is definitely live. Guarded
      // the same way a fetch-vs-broadcast race is always guarded here: a
      // broadcast landing in the gap between "listener registered" and
      // "this fetch resolves" must win, not be clobbered by a slower,
      // now-stale snapshot.
      import('@tauri-apps/api/core')
        .then(({ invoke }) => invoke<{ label: string; title: string; focused: boolean }[]>('list_windows'))
        .then((list) => { if (!cancelled && !broadcastSeenSinceListening) setWindowList(list) })
        .catch(() => { /* older shell without the command — ignore */ })
    }).catch(() => { /* not in Tauri, or registration failed */ })
    return () => { cancelled = true; unlisten?.() }
  }, [])

  // ---------------------------------------------------------------- window-open-refused listener (Tauri only)
  // A window this one asked for (`open_in_new_window`) could not open the
  // file and has closed itself, handing the error back (KB-9). Show it
  // persistently here, and keep the file for Help ▸ Report Bug: the new
  // window's copy of the bytes went with it, so read them again from the
  // path (approved when it was picked; `read_file` checks the path, not the
  // window).
  useEffect(() => {
    if (!isTauri) return
    let unlisten: (() => void) | undefined
    let cancelled = false
    import('@tauri-apps/api/webviewWindow').then(({ getCurrentWebviewWindow }) => {
      return getCurrentWebviewWindow().listen<{ path: string; message: string; code?: string | null }>('window-open-refused', (event) => {
        const { path, message, code } = event.payload
        handleToastRef.current(message, code ?? undefined, { persistent: true })
        void noteHandedBackOpen(
          {
            name: basenameOf(path),
            label: /\.skp$/i.test(path) ? OPEN_FILE_LABELS.skp : OPEN_FILE_LABELS.hew,
            error: message,
          },
          async () => {
            const { invoke } = await import('@tauri-apps/api/core')
            return new Uint8Array(await invoke<ArrayBuffer>('read_file', { path }))
          },
        )
      })
    }).then((fn) => {
      if (cancelled) { fn(); return }
      unlisten = fn
    }).catch(() => { /* not in Tauri, or registration failed */ })
    return () => { cancelled = true; unlisten?.() }
  }, [])

  const focusWindow = useCallback((label: string) => {
    import('@tauri-apps/api/core')
      .then(({ invoke }) => invoke('focus_window', { label }))
      .catch(() => { /* ignore */ })
  }, [])

  // ---------------------------------------------------------------- startup handoff: recovery slot, buffered open, recovery prompt
  // Runs once, after the scene first becomes available (adopting a snapshot
  // or opening a buffered path into a still-loading kernel would silently
  // no-op), in strict order:
  //
  //  1. take_pending_recovery — this window was spawned to recover a
  //     specific crash snapshot; claim it and skip everything else.
  //  2. take_pending_window_open — this window was spawned by
  //     open_in_new_window (a File ▸ Open pick onto a non-pristine window);
  //     claim its queued path and skip everything else.
  //  3. take_pending_open — a cold-start file association buffered a path
  //     before this webview could listen; open it and skip the prompt (the
  //     user explicitly asked for that document).
  //  4. frontend_ready — from here on the shell delivers opens live (the
  //     open-path listener registration is awaited above, and the polls
  //     have drained the buffer, so nothing can be delivered twice or lost).
  //  5. Only then, and only in the primary window with nothing loaded, the
  //     crash-recovery offer. Ordering it after 1–3 (rather than racing
  //     them from a separate effect) is what keeps the dialog from
  //     appearing over — and its Recover then replacing — a document the
  //     user just double-clicked.
  //
  // Secondary document windows never prompt: a sibling window's live
  // autosave must not be "recovered" into them.
  const pendingHandoffCheckedRef = useRef(false)
  useEffect(() => {
    if (state === null || pendingHandoffCheckedRef.current) return
    pendingHandoffCheckedRef.current = true
    void (async () => {
      // Sampled before any await: a handoff that ends during the lookup
      // clears the ref, and this tab must still keep the offer and welcome away.
      const bootedAsHandoff = siteHandoffBootingRef.current
      if (isTauri) {
        try {
          await openListenerReadyRef.current?.promise
          const { invoke } = await import('@tauri-apps/api/core')
          const slot = await invoke<string | null>('take_pending_recovery')
          const windowOpen =
            slot == null
              ? await invoke<{ path: string; as_copy: boolean; name: string | null } | null>(
                  'take_pending_window_open',
                )
              : null
          const path =
            slot == null && windowOpen == null
              ? await invoke<string | null>('take_pending_open')
              : null
          if (noticesPackages() && (await invoke<boolean>('take_pending_package_notice').catch(() => false)) === true) {
            showPackageNoticeRef.current()
          }
          invoke('frontend_ready').catch(() => { /* older shell — ignore */ })
          if (slot != null) {
            await recoverSlotRef.current(slot)
            return
          }
          if (windowOpen != null) {
            // This window was made for the open: hold back a refusal's
            // toast, and if the open is refused hand it to the window that
            // asked for it and close this empty one (KB-9).
            deferOpenFailureRef.current = true
            deferredOpenFailureRef.current = null
            try {
              if (windowOpen.as_copy) {
                // Library "Open as Document": COPY semantics, matching the
                // pristine route exactly — the document is import-shaped
                // (Save always prompts), never path-bound to the library
                // item, and the library path never enters recents (whose
                // launch-time seeding grants WRITE approval — the round-3
                // review's silent-overwrite path).
                await openLibraryCopyRef.current(windowOpen.path, windowOpen.name)
              } else {
                await openFromOutside(windowOpen.path)
              }
            } finally {
              deferOpenFailureRef.current = false
            }
            const refused = deferredOpenFailureRef.current as { message: string; code: string | null } | null
            deferredOpenFailureRef.current = null
            if (refused !== null) {
              let handedBack = false
              try {
                handedBack = await invoke<boolean>('window_open_refused', {
                  path: windowOpen.path,
                  asCopy: windowOpen.as_copy,
                  name: windowOpen.name,
                  message: refused.message,
                  code: refused.code,
                })
              } catch {
                /* older shell — show it here */
              }
              if (!handedBack) handleToastRef.current(refused.message, refused.code ?? undefined, { persistent: true })
            }
            return
          }
          if (path != null) {
            await openFromOutside(path)
            return
          }
          const { getCurrentWindow } = await import('@tauri-apps/api/window')
          if (getCurrentWindow().label !== 'main') return
        } catch {
          /* not fatal — fall through to the recovery check */
        }
      }
      try {
        const listings = await recoveryStoreRef.current.list()
        if (!libraryEditBootingRef.current && !bootedAsHandoff && shouldPromptRecovery(docSessionRef.current, listings)) {
          setRecoveryPrompt(listings)
          return
        }
      } catch {
        /* ignore — no recovery prompt */
      }
      // Bare launch confirmed: nothing pending, nothing to recover, primary
      // window. Offer the welcome screen (unless the user turned it off, or
      // a live file-open landed while the recovery check above was in flight).
      if (getShowWelcome() && !documentLoadedRef.current && !libraryEditBootingRef.current && !bootedAsHandoff) setWelcomeOpen(true)
    })()
  }, [state]) // runs once, after the kernel is ready; handlers accessed via refs

  // ---------------------------------------------------------------- close guard (Tauri only)
  // Intercepts the native window close to warn about unsaved changes.
  //
  // Tauri v2 cannot honor a non-prevent decision made *after* an await: by the
  // time the async handler resolves, the synchronous prevent window has closed.
  // Fix: always call event.preventDefault() immediately (synchronously), then
  // explicitly call win.destroy() when we decide to close.  win.destroy() force-
  // closes the window bypassing onCloseRequested, so there is no re-entrancy loop.
  useEffect(() => {
    if (!isTauri) return
    let unlisten: (() => void) | undefined
    let cancelled = false
    // A close request while this guard's own prompt is already up (a second
    // click on the close button, or an update restart reaching a window
    // whose prompt the person opened by hand) is dropped: replacing the
    // prompt would answer the first one Cancel on the person's behalf, and
    // that Cancel would stop the restart. The person's answer to the prompt
    // that is up settles both.
    let promptUp = false
    import('@tauri-apps/api/window').then(({ getCurrentWindow }) => {
      const win = getCurrentWindow()
      return win.onCloseRequested(async (event) => {
        // Always prevent the default close; we decide explicitly below.
        event.preventDefault()
        if (promptUp) return
        if (docSessionRef.current.dirty) {
          // In-app UnsavedChangesDialog (Lane C) replaces the native `ask`
          // — its Save runs the current save flow and only resolves 'save'
          // on an actual successful write.
          promptUp = true
          let decision: UnsavedChangesDecision
          try {
            decision = await requestUnsavedChangesDecision()
          } finally {
            promptUp = false
          }
          if (decision === 'cancel') {
            // Keep the window open. An update restart closing every window
            // (updater.rs, "Restart") waits on this one: Cancel stops it.
            import('@tauri-apps/api/core')
              .then(({ invoke }) => invoke('close_cancelled'))
              .catch(() => { /* no restart running, or no updater */ })
            return
          }
          // 'save' means the dialog's Save already wrote the file.
        }
        // Whether the document was already clean (no prompt needed) or
        // just got saved/discarded above, the close is proceeding
        // irreversibly — drop this window's autosave snapshot before the
        // webview (and its ability to invoke the shell) is destroyed.
        // Unconditional (not just the dirty branch above): a document that
        // reads clean right now can still have a stale snapshot on disk —
        // e.g. autosave wrote one while dirty, then an undo brought the
        // document back to its saved mark — and leaving it behind would
        // falsely offer recovery on the next launch even though there was
        // never an unsaved-changes prompt to justify one.
        // `clearRecoverySnapshot` is a scoped no-op when there's nothing
        // to clear.
        await clearRecoverySnapshot()
        // Force-close, bypassing onCloseRequested (no loop).
        await win.destroy()
      })
    }).then((fn) => { if (cancelled) fn(); else unlisten = fn }).catch(() => { /* ignore */ })
    return () => { cancelled = true; unlisten?.() }
    // docSessionRef/saveDocumentRef are always current; clearRecoverySnapshot
    // and requestUnsavedChangesDecision both have stable ([]) deps.
  }, [clearRecoverySnapshot, requestUnsavedChangesDecision])

  // ---------------------------------------------------------------- native drag-drop (Tauri only)
  // The OS delivers file drops to Tauri's webview event bus rather than the
  // browser's dataTransfer API, so React onDrop never fires in the desktop build.
  // This effect subscribes to the Tauri webview drag-drop event and forwards
  // the first .hew, .skp or model path to openPath.  The existing React onDrop handlers are
  // kept for the web build. A drop that holds a file Hew cannot use toasts
  // once (the web handler does the same); while such a drag is over the
  // window, `enter` marks the viewport container `data-drop-cue="not-allowed"`.
  useEffect(() => {
    if (!isTauri) return
    let unlisten: (() => void) | undefined
    let cancelled = false
    import('@tauri-apps/api/webview')
      .then(({ getCurrentWebview }) =>
        getCurrentWebview().onDragDropEvent((event) => {
          if (event.payload.type === 'enter') {
            setFileDragOver(true)
            const paths = event.payload.paths
            setDropNotAllowed(paths.length > 0 && paths.every(refusedDrop))
            return
          }
          if (event.payload.type === 'leave') {
            setFileDragOver(false)
            setDropNotAllowed(false)
            return
          }
          if (event.payload.type === 'drop') {
            setFileDragOver(false)
            setDropNotAllowed(false)
            if (pulseIfHeld()) return
            // The first droppable file in drop order wins, as on the web: a
            // document or model opens or imports through openPath (which
            // dispatches on extension); a picture arms Place Image at the
            // drop point (the shell approved the dropped path for reading).
            const first = firstDroppablePath(event.payload.paths)
            const notice = noticesPackages() && event.payload.paths.some((p) => classifyDroppedFile(p) === 'plugin-package')
            if (notice) showPackageNoticeRef.current()
            if (event.payload.paths.length > 0 && (event.payload.paths.some(refusedDrop) || (first === undefined && !notice))) {
              // oxlint-disable-next-line lingui/no-unlocalized-strings -- app error code identifier
              handleToastRef.current(t`Hew cannot open this kind of file.`, 'UnsupportedFileType')
            }
            if (first === undefined) return
            if (classifyDroppedFile(first) !== 'image') {
              void openDroppedPathRef.current(first)
              return
            }
            const picture = first
            {
              const { x, y } = event.payload.position ?? { x: 0, y: 0 }
              const dpr = window.devicePixelRatio || 1
              import('@tauri-apps/api/core')
                .then(({ invoke }) => invoke<ArrayBuffer>('read_file', { path: picture }))
                .then((buf) => {
                  const name = picture.split(/[/\\]/).pop() ?? picture
                  startImagePlacementRef.current(name, new Uint8Array(buf), { clientX: x / dpr, clientY: y / dpr })
                })
                .catch((err: unknown) => {
                  const reason = friendlyErrorText(err)
                  handleToastRef.current(t`Couldn't open the picture: ${reason}`)
                })
            }
          }
        }),
      )
      .then((fn) => { if (cancelled) fn(); else unlisten = fn })
      .catch(() => { /* not in Tauri */ })
    return () => { cancelled = true; unlisten?.() }
  }, []) // openPath accessed via openPathRef — no dep needed

  // ---------------------------------------------------------------- global keyboard shortcuts
  // Every command shortcut — tools, File/Edit/Window commands, scenes, the
  // palette, Delete and the clipboard keys — runs through the keymap
  // (keymap/), which the person can change in Settings ▸ Controls. The
  // dispatcher keeps the guards the old hand-written handlers applied: IME
  // composition, the modal welcome screen, focused text fields, a tool typing
  // a measurement, open dialogs, and the macOS native menu's own
  // accelerators (keymap/dispatch.ts).
  // Re-render on a keymap change (Settings ▸ Controls, possibly in another
  // window) so the rail's palette chip and every shortcut shown stay true.
  useKeymap()
  // macOS desktop: keep the native menu's accelerators equal to the keymap.
  useEffect(() => {
    if (!(isTauri && isMac)) return
    return startNativeMenuSync({
      isMac,
      defaults: defaultKeymapBindings(),
      current: () => currentKeymap().bindings,
      subscribe: subscribeKeymap,
      invoke: (accelerators) =>
        import('@tauri-apps/api/core').then(({ invoke }) =>
          invoke<string[]>('set_menu_accelerators', { accelerators }),
        ),
    })
  }, [])
  // A keyboard shortcut or a 3D mouse button runs its command.
  const runBoundCommand = (id: string) => {
    // A tool's key restarts the tool even when it is already active
    // (SketchUp's habit): it drops a sticky idle plane lock or a half-made
    // gesture. A tool mid-measurement keeps its letters through
    // `toolCapturesKey`, so this never cuts a typed entry short.
    // The Settings shortcut closes the page it would otherwise open (D30).
    if (id === 'open-settings' && settingsOpenRef.current) {
      closeSettings()
      return
    }
    if (isToolAction(id) && !busyBlocks(id, heldNow())) setToolActivationSeq((s) => s + 1)
    menuActionRef.current(id)
  }
  useKeymapDispatch({
    isMac,
    nativeMenu: isTauri && isMac,
    run: runBoundCommand,
    welcomeOpen: () => welcomeOpenRef.current,
    busyNow: heldNow,
    toolCapturesKey: (key, code, shiftKey) => viewportApi.current?.isCapturingInput?.(key, code, shiftKey) ?? false,
  })
  useSpaceMouseButtons({ run: runBoundCommand, welcomeOpen: () => welcomeOpenRef.current })

  // Mirror the View ▸ Axes / Grid / Guides toggles into the viewport. The
  // viewport API ref is populated once the viewport mounts; all default to
  // visible so an early run before the ref is ready is a harmless no-op.
  useEffect(() => {
    viewportApi.current?.setAxesVisible(showAxes)
    // A document with a view style records the choice (a save back to its
    // `.skp` writes it); one without keeps none. While a plugin command
    // holds the document the kernel refuses the write (DocumentBusy); the
    // viewport still follows the toggle.
    try {
      sceneRef.current?.set_view_style_axes(showAxes)
    } catch (err) {
      if (!String(err).startsWith('DocumentBusy')) throw err
    }
  }, [showAxes])
  useEffect(() => { viewportApi.current?.setGridVisible(showGrid) }, [showGrid])
  useEffect(() => { viewportApi.current?.setPartAxesVisible(showPartAxes) }, [showPartAxes])
  useEffect(() => { viewportApi.current?.setRealisticMaterials(realisticMaterials) }, [realisticMaterials])
  useEffect(() => { viewportApi.current?.setRenderMode(renderMode) }, [renderMode])
  useEffect(() => { viewportApi.current?.setGuidesVisible(showGuides) }, [showGuides])
  useEffect(() => { viewportApi.current?.setTangentEdgesVisible(tangentEdgesVisible) }, [tangentEdgesVisible])

  // Undo/redo availability (queried from scene each render for menu state)
  const pluginBusy = useBusy() !== null
  const canUndo = sceneRef.current?.can_scene_undo() ?? false
  const canRedo = sceneRef.current?.can_scene_redo() ?? false
  // Lane C (docs/design/v1.1-cycle.md): "Undo Push/Pull" / "Redo Move".
  const { undo: undoLabel, redo: redoLabel } = undoRedoMenuLabels(sceneRef.current)

  // ---------------------------------------------------------------- native menu state sync (macOS)
  // Reflect UI state into the native menu bar: the active tool's radio
  // check, the View/Window toggles' check marks, and the enabled state of
  // the selection-gated Edit commands. macOS is the only platform that
  // attaches the native menu (Linux/Windows use the in-app MenuBar, which
  // reads this state directly as props).
  //
  // There is ONE menu bar shared by every document window, so the state it
  // shows must follow focus: gaining focus re-pushes this window's state
  // (menuFocusTick), and the shell ignores pushes from unfocused windows —
  // without this, switching from a window with a selection to one without
  // left the old window's check marks and Edit gates on the menu.
  const [menuFocusTick, setMenuFocusTick] = useState(0)
  // Bumped when an action is refused after the native menu already toggled
  // its check item (Smooth levels), so the effect below re-pushes the truth.
  const [menuSyncTick, setMenuSyncTick] = useState(0)
  useEffect(() => {
    if (!isTauri || !isMac) return
    let unlisten: (() => void) | undefined
    let cancelled = false
    import('@tauri-apps/api/window').then(({ getCurrentWindow }) =>
      getCurrentWindow().onFocusChanged(({ payload: focused }) => {
        if (!focused) return
        setMenuFocusTick((t) => t + 1)
        for (const fn of menuFocusListenersRef.current) fn()
      }),
    ).then((fn) => { if (cancelled) fn(); else unlisten = fn }).catch(() => { /* ignore */ })
    return () => { cancelled = true; unlisten?.() }
  }, [])
  useEffect(() => {
    if (!isTauri || !isMac) return
    const checked: Record<string, boolean> = {
      'view-axes': showAxes,
      'view-part-axes': showPartAxes,
      'view-hide-rest': hideRestOfModel,
      'view-realistic-materials': realisticMaterials,
      'view-grid': showGrid,
      'view-xray': xrayOn,
      'view-wireframe': wireframeOn,
      'view-guides': showGuides,
      'view-tangent-edges': tangentEdgesVisible,
      'view-section-plane': sectionPlaneMenuState.checked,
      // Sections read "on screen", as in the web MenuBar (see its props).
      'win-model-info': showModelInfo && !trayCollapsed,
      'win-materials': showMaterials && !trayCollapsed,
      'win-components': showComponents && !trayCollapsed,
      'win-tags': showTags && !trayCollapsed,
      'win-scenes': showScenes && !trayCollapsed,
      'win-changes': showChanges && !trayCollapsed,
      'win-object-info': showObjectInfo && !trayCollapsed,
      'view-tray': !trayCollapsed,
      'view-compact-rail': railNarrow,
      'view-dock': !dockHidden,
      'win-debug-log': showDebugLog,
      'win-library': showLibrary,
      'cam-parallel-projection': parallelProjection,
      'cam-fly': fly.mode === 'latched',
      'scenes-transitions': sceneTransitionsOn,
    }
    for (const [tool, id] of Object.entries(TOOL_MENU_IDS)) {
      checked[id] = tool === activeTool
    }
    // Deform's four modes are four radio items: only the running mode checks.
    for (const [mode, id] of Object.entries(DEFORM_MENU_IDS)) {
      checked[id] = activeTool === 'Deform' && deformMode === mode
    }
    // Object ▸ Smooth ▸ Off / 1 / 2 / 3: the selection's shared level.
    for (const level of [0, 1, 2, 3]) {
      checked[`object-smooth-${level === 0 ? 'off' : level}`] = menuGates?.smoothLevel === level
    }
    const enabled: Record<string, boolean> = {
      'edit-delete': selection.length > 0,
      'edit-group': menuGates?.canGroup ?? false,
      'edit-ungroup': menuGates?.canUngroup ?? false,
      'edit-make-component': (menuGates?.canMakeComponent ?? false) || (menuGates?.canPromote ?? false),
      'edit-place-copy': menuGates?.canPlaceCopy ?? false,
      'edit-save-selection-to-library': menuGates?.canSaveSelectionToLibrary ?? false,
      'edit-explode': menuGates?.canExplode ?? false,
      'edit-make-unique': menuGates?.canMakeUnique ?? false,
      'edit-link-identical-copies': canLinkSimilarNow,
      'edit-unlink': menuGates?.canUnlink ?? false,
      'edit-unlink-all': menuGates?.canUnlinkAll ?? false,
      'edit-select-all-copies': menuGates?.canUnlinkAll ?? false,
      'edit-lock': menuGates?.canLock ?? false,
      'edit-unlock-selected': menuGates?.canUnlock ?? false,
      'edit-unlock-all': menuGates?.canUnlockAll ?? false,
      'edit-hide': menuGates?.canHide ?? false,
      'edit-unhide-last': menuGates?.canUnhideLast ?? false,
      'edit-unhide-all': menuGates?.canUnhideAll ?? false,
      'edit-flip-red': menuGates?.canFlip ?? false,
      'edit-flip-green': menuGates?.canFlip ?? false,
      'edit-flip-blue': menuGates?.canFlip ?? false,
      'edit-paste-independent': menuGates?.clipboardHasContent ?? false,
      'edit-paste-linked': (menuGates?.canPasteLinked ?? false) && !copiesLinked,
      'edit-union': menuGates?.canBoolean ?? false,
      'edit-subtract': menuGates?.canBoolean ?? false,
      'edit-intersect': menuGates?.canBoolean ?? false,
      'object-smooth-off': menuGates?.canSmooth ?? false,
      'object-smooth-1': menuGates?.canSmooth ?? false,
      'object-smooth-2': menuGates?.canSmooth ?? false,
      'object-smooth-3': menuGates?.canSmooth ?? false,
      'object-bake-smooth': menuGates?.canSmooth ?? false,
      'object-soften-edges': menuGates?.canSoften ?? false,
      'edit-cut': menuGates?.hasStructuralSelection ?? false,
      'edit-copy': menuGates?.hasStructuralSelection ?? false,
      'edit-paste': menuGates?.clipboardHasContent ?? false,
      'edit-paste-in-place': menuGates?.clipboardHasContent ?? false,
      'view-section-plane': sectionPlaneMenuState.exists,
      'win-plugins': pluginsSide !== null,
      // Import and 3D Text refuse only while a COMPONENT frame is open
      // (ExplodeSessionScope) — gate the NATIVE items the same way the web
      // MenuBar/palette already are, so the kernel refusal stays a backstop
      // rather than a toast a user actually meets.
      'file-import': !componentFrameOpen,
      'file-import-image': !componentFrameOpen,
      // Revert to Saved: a file to return to and changes to throw away.
      'file-revert': revertable,
      'draw-3d-text': !componentFrameOpen,
      // View ▸ Scenes ▸ Update/Next/Previous (docs/design/scenes.md §5).
      'scenes-update': scenes.activeSid !== null,
      'scenes-next': scenes.entries.length > 0,
      'scenes-previous': scenes.entries.length > 0,
      // Lane C: native Undo/Redo now have a real handle (edit_undo/
      // edit_redo registered via gated_item — shells/tauri's own comment on
      // why), so sync their enabled state exactly like the web MenuBar's
      // `disabled={!canUndo}`.
      // A plugin command holding the document greys both (the web menu
      // shows the reason; a native item has only the greyed state).
      'edit-undo': canUndo && !pluginBusy,
      'edit-redo': canRedo && !pluginBusy,
    }
    // Lost actions D29: while a plugin holds the document, every native item
    // whose command is blocked greys; each one is named every push, so it
    // returns to its own condition when the run ends (an item the shell is
    // never told about keeps its last state). On macOS the clipboard items
    // and Select All/None must keep reaching text fields (they are built
    // ungated there); elsewhere they grey like the rest. Settings stays live.
    for (const [id, command] of Object.entries(NATIVE_MENU_COMMANDS)) {
      if (NATIVE_MENU_NEVER_GREYED.has(id) && (isMac || id === 'app-settings')) continue
      enabled[id] = (enabled[id] ?? true) && !busyBlocks(command, pluginBusy)
    }
    // D22: the Open Recent submenu greys whole.
    enabled['submenu:open-recent'] = !pluginBusy
    // "Undo Push/Pull" / "Redo Move" (docs/design/v1.1-cycle.md).
    const text: Record<string, string> = { 'edit-undo': undoLabel, 'edit-redo': redoLabel }
    // A plugin window's text field has its own history, which the model's
    // state says nothing about and a run holding the document does not
    // block: both items on, under their plain names.
    if (pluginFieldFocused) {
      const plain = undoRedoMenuLabels(null)
      enabled['edit-undo'] = enabled['edit-redo'] = true
      text['edit-undo'] = plain.undo
      text['edit-redo'] = plain.redo
    }
    // On macOS a disabled Cut has no Cmd+X, which a text field of any window
    // needs. So Cut is left on whatever the model has selected, nothing
    // included; it is off only while a plugin control has the focus (below).
    if (isMac) enabled['edit-cut'] = true
    // A plugin window's control keeps Delete and Cut from the model.
    if (pluginControlFocused) enabled['edit-delete'] = enabled['edit-cut'] = false
    loadMenuBridge()
      .then(({ invoke }) => invoke('sync_menu_state', { checked, enabled, text }))
      .catch(() => { /* shell without the command (older build) — ignore */ })
  }, [
    activeTool,
    deformMode,
    showAxes,
    showPartAxes,
    hideRestOfModel,
    realisticMaterials,
    showGrid,
    xrayOn,
    wireframeOn,
    showGuides,
    tangentEdgesVisible,
    sectionPlaneMenuState,
    showModelInfo,
    showMaterials,
    showComponents,
    showTags,
    showScenes,
    showChanges,
    showObjectInfo,
    trayCollapsed,
    railNarrow,
    dockHidden,
    showDebugLog,
    showLibrary,
    selectedIds,
    selection,
    menuGates,
    menuFocusTick,
    menuSyncTick,
    parallelProjection,
    fly.mode,
    componentFrameOpen,
    revertable,
    canUndo,
    canRedo,
    pluginBusy,
    undoLabel,
    redoLabel,
    pluginFieldFocused,
    pluginControlFocused,
    sceneTransitionsOn,
    scenes.activeSid,
    scenes.entries.length,
  ])

  // ---------------------------------------------------------------- drag-drop open
  // The busy notice pulses once per file drag while the document is held
  // (lost-actions Q2): on the drag's enter, or on the first dragover that
  // finds it held. Cleared when the drag leaves the surface or drops.
  const dragPulsedRef = useRef(false)
  const handleDragOver = useCallback((ev: React.DragEvent) => {
    ev.preventDefault()
    const held = heldNow()
    ev.dataTransfer.dropEffect = held ? 'none' : 'copy'
    // oxlint-disable-next-line lingui/no-unlocalized-strings -- DataTransfer type name
    if (!ev.dataTransfer.types?.includes('Files')) return
    setFileDragOver(true)
    if (held && !dragPulsedRef.current) {
      dragPulsedRef.current = true
      pulseBusy()
    }
  }, [heldNow])
  const handleDragLeave = useCallback((ev: React.DragEvent) => {
    // Moving between the surface's own children is not leaving it.
    if (ev.relatedTarget instanceof Node && ev.currentTarget.contains(ev.relatedTarget)) return
    dragPulsedRef.current = false
    setFileDragOver(false)
  }, [])

  // A dropped model (.stl, .dae, .glb, .gltf) imports through the same steps
  // as File ▸ Import…: the same gates, then runImportPick (STL asks its units).
  const importDroppedModel = useCallback(async (pick: ImportPick) => {
    const scene = sceneRef.current
    if (scene === null || pulseIfHeld()) return
    if (componentFrameOpen) {
      // oxlint-disable-next-line lingui/no-unlocalized-strings -- kernel error code identifier
      handleToast(kernelErrorMessage('ExplodeSessionScope', ''), 'ExplodeSessionScope')
      return
    }
    if (openInFlightRef.current || skpOpenStepsRef.current) return
    closeSettings()
    openInFlightRef.current = true
    try {
      if (!isPristineDocument(docSessionRef.current, scene) && !(await confirmDiscard())) return
      await runImportPick(scene, pick)
    } finally {
      openInFlightRef.current = false
    }
  }, [componentFrameOpen, closeSettings, confirmDiscard, handleToast, runImportPick])

  const openDroppedPath = useCallback(async (path: string) => {
    if (pulseIfHeld()) return
    if (classifyDroppedFile(path) === 'import-model' && componentFrameOpen) {
      // oxlint-disable-next-line lingui/no-unlocalized-strings -- kernel error code identifier
      handleToast(kernelErrorMessage('ExplodeSessionScope', ''), 'ExplodeSessionScope')
      return
    }
    // An open or import already in flight (a units dialog, a discard prompt)
    // owns the document.
    if (openInFlightRef.current || skpOpenStepsRef.current) return
    closeSettings()
    openInFlightRef.current = true
    try {
      await openPathRef.current(path)
    } catch (err: unknown) {
      handleToast(t`Drop open failed: ${ph({ reason: friendlyErrorText(err) })}`)
    } finally {
      openInFlightRef.current = false
    }
  }, [componentFrameOpen, closeSettings, handleToast, t])
  useEffect(() => { openDroppedPathRef.current = openDroppedPath }, [openDroppedPath])

  const handleDrop = useCallback(async (ev: React.DragEvent) => {
    ev.preventDefault()
    setFileDragOver(false)
    dragPulsedRef.current = false
    if (pulseIfHeld()) return
    // The first dropped file Hew can use. Any dropped file it cannot use
    // (alone or beside a usable one) toasts once.
    const files = Array.from(ev.dataTransfer.files)
    const names = files.map((f) => f.name)
    const index = firstDroppableIndex(names)
    const notice = noticesPackages() && names.some((n) => classifyDroppedFile(n) === 'plugin-package')
    if (notice) showPackageNotice()
    if (names.length > 0 && (names.some(refusedDrop) || (index === -1 && !notice))) {
      // oxlint-disable-next-line lingui/no-unlocalized-strings -- app error code identifier
      handleToast(t`Hew cannot open this kind of file.`, 'UnsupportedFileType')
    }
    if (index === -1) return
    const file = files[index]
    const kind = classifyDroppedFile(file.name)
    // A file that opens or imports needs the window (D31): each kind closes
    // Settings once past its own refusals, so a refused one leaves it up.
    if (kind === 'image') {
      // A dropped picture arms Place Image at the drop point; it does not
      // place by itself, and nothing about the document is replaced.
      const at = { clientX: ev.clientX, clientY: ev.clientY }
      try {
        await startImagePlacement(file.name, new Uint8Array(await file.arrayBuffer()), at)
      } catch (err: unknown) {
        const reason = friendlyErrorText(err)
        handleToast(t`Couldn't open the picture: ${reason}`)
      }
      return
    }
    if (kind === 'import-model') {
      try {
        const bytes = new Uint8Array(await file.arrayBuffer())
        const ext = file.name.slice(file.name.lastIndexOf('.') + 1).toLowerCase()
        // A COLLADA drop carries no texture folder (the web picker needs a
        // click), so its textures are reported missing, as a Tauri drop of a
        // .dae without siblings is.
        const pick: ImportPick = ext === 'stl'
          ? { kind: 'stl', name: file.name, bytes }
          : ext === 'dae'
            ? { kind: 'dae', name: file.name, bytes, images: {} }
            : { kind: 'gltf', name: file.name, bytes }
        await importDroppedModel(pick)
      } catch (err: unknown) {
        handleToast(t`Drop open failed: ${ph({ reason: friendlyErrorText(err) })}`)
      }
      return
    }
    if (kind === 'import-skp') {
      // A dropped `.skp` opens as the document's own file. The File System
      // Access handle (Chromium) must be requested synchronously — a
      // DataTransferItem is dead after the first await — so Save can write
      // back in place; without one, Save asks where to write.
      const item = ev.dataTransfer.items?.[index] as
        | (DataTransferItem & { getAsFileSystemHandle?: () => Promise<FileSystemHandle | null> })
        | undefined
      const handlePromise = item?.getAsFileSystemHandle?.() ?? Promise.resolve(null)
      // Same re-entrancy guard as File ▸ Open: an open or import already in
      // flight (a units dialog, a discard prompt) owns the document.
      if (openInFlightRef.current || skpOpenStepsRef.current) return
      closeSettings()
      openInFlightRef.current = true
      try {
        if (!(await confirmDiscard())) return
        const scene = sceneRef.current
        if (scene === null) return
        const bytes = new Uint8Array(await file.arrayBuffer())
        const dropped = await handlePromise.catch(() => null)
        const handle = dropped !== null && dropped.kind === 'file' ? dropped : null
        await runOpenSkp(scene, { name: file.name, bytes, handle })
      } catch (err: unknown) {
        handleToast(t`Drop open failed: ${ph({ reason: friendlyErrorText(err) })}`)
      } finally {
        openInFlightRef.current = false
      }
      return
    }
    if (kind !== 'open') return
    if (openInFlightRef.current || skpOpenStepsRef.current) return
    closeSettings()
    openInFlightRef.current = true
    try {
      if (!(await confirmDiscard())) return
      const buf = await file.arrayBuffer()
      const discardsUnsaved = docSessionRef.current.dirty
      const ok = applyLoadedBytes(new Uint8Array(buf), { name: file.name, label: OPEN_FILE_LABELS.hew })
      if (ok) {
        commitLoadedSession(afterOpen({ name: file.name, format: 'hew', handle: null }, Date.now()))
        if (discardsUnsaved) void clearRecoverySnapshot()
      }
    } catch (err: unknown) {
      handleToast(t`Drop open failed: ${ph({ reason: friendlyErrorText(err) })}`)
    } finally {
      openInFlightRef.current = false
    }
  }, [confirmDiscard, applyLoadedBytes, handleToast, clearRecoverySnapshot, runOpenSkp, startImagePlacement, importDroppedModel, showPackageNotice, closeSettings, t])

  // ── Hide/Show + Tags (must be declared BEFORE the early returns below so the
  // hook count is stable across the loading and loaded renders — Rules of Hooks).
  /**
   * Derive the union hidden id sets from both manual-hide and tag-hide
   * sources (`unionHiddenLeafIds`, documentLoad.ts — shared with Shop Mode's
   * boot-time seed so both shells compute the identical hidden set), then
   * push the result to the renderer AND the kernel's inference-hide state.
   *
   * Both sets are passed in explicitly so callers can pass the *next* set
   * (before setState is applied) without waiting for a re-render.
   */
  const pushUnionHidden = useCallback(
    (nextHiddenKeys: Set<string>, nextHiddenTagPaths: Set<string>, opts?: { onlyIfChanged?: boolean }) => {
      const scene = state?.scene
      if (scene === undefined) return
      const { objectIds, instanceIds } = unionHiddenLeafIds(scene, nextHiddenKeys, nextHiddenTagPaths)
      // `onlyIfChanged`: skip the push when the renderer already hides
      // exactly this set — `set_hidden` rebuilds the kernel's whole
      // snap/pick registration, too costly to pay after every mutation that
      // merely MIGHT have moved something in or out of hiding.
      const shown = opts?.onlyIfChanged === true ? viewportApi.current?.getHiddenIds() : undefined
      // Drafting hides with its own tags and its group's (the kernel's
      // `sketch_shown`), which the hidden leaf ids above do not cover: an
      // explicit visibility change rebuilds the sketch lines too.
      if (shown === undefined) viewportApi.current?.refreshSketches()
      if (shown !== undefined && sameIds(shown.objects, objectIds) && sameIds(shown.instances, instanceIds)) return
      // (1) Renderer: hide the meshes. (2) Kernel inference: drop the hidden
      // geometry so snap/pick_face skip it — otherwise you'd still snap to and
      // be unable to click past a hidden solid's edges/faces.
      viewportApi.current?.setHidden(objectIds, instanceIds)
      // While isolated, the kernel hides everything outside the isolated set
      // as well (the viewport merges it into its own hidden sets).
      const eff = viewportApi.current?.getEffectiveHiddenIds?.() ?? { objects: objectIds, instances: instanceIds }
      setKernelHidden(scene, eff.objects, eff.instances)
    },
    // state?.scene changes on every render; we capture it fresh via the closure.
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [state],
  )
  // Keep the ref pointed at the latest pushUnionHidden closure so callbacks
  // defined earlier (applyLoadedBytes, importDocument) never call a stale one.
  pushUnionHiddenRef.current = pushUnionHidden

  /** "Show" on a row a hidden group hides: unhide the groups above it, and
   *  hide their other direct members so only this row appears. */
  const showUnderHiddenGroups = (chain: NodeRef[], top: number) => {
    const scene = sceneRef.current
    if (scene === null) return
    const next = new Set(hiddenKeys)
    const set = (n: NodeRef, hidden: boolean) => {
      if (hidden) next.add(nodeKey(n))
      else next.delete(nodeKey(n))
      scene.set_node_user_hidden(nodeKindToNumber(n.kind), n.id, hidden)
    }
    set(chain[0], false)
    for (let i = top; i > 0; i--) {
      set(chain[i], false)
      for (const member of scene.group_members(chain[i].id)) {
        const other = nodeRefFromJs(member as { kind: string; id: bigint })
        if (!nodeEq(other, chain[i - 1])) set(other, true)
      }
    }
    setHiddenKeys(next)
    pushUnionHidden(next, hiddenTagPaths)
    markUnsaved(NON_UNDOABLE_REASON.visibilityChanged)
  }

  const handleToggleHidden = (node: NodeRef) => {
    const chain = sceneRef.current !== null && hiddenKeys.size > 0 ? nodeAndGroupsAbove(sceneRef.current, node) : [node]
    let top = chain.length - 1
    while (top > 0 && !hiddenKeys.has(nodeKey(chain[top]))) top--
    if (top > 0) {
      showUnderHiddenGroups(chain, top)
      return
    }
    const key = nodeKey(node)
    // Compute the next hidden set purely (no setState updater side effects).
    const next = new Set(hiddenKeys)
    const nowHidden = !next.has(key)
    if (next.has(key)) {
      next.delete(key)
    } else {
      next.add(key)
    }
    // Persist the choice in the document's USER-hidden registry (view state,
    // not undoable) so it survives save/load, mirroring how
    // handleToggleTagPath persists via set_tag_hidden — first, since the
    // renderer reads a definition member's hidden state from it.
    const kindNum = nodeKindToNumber(node.kind)
    if (kindNum >= 0) sceneRef.current?.set_node_user_hidden(kindNum, node.id, nowHidden)
    if (kindNum >= 0 && nowHidden) setLastHidden([node])
    setHiddenKeys(next)
    pushUnionHidden(next, hiddenTagPaths)
    markUnsaved(NON_UNDOABLE_REASON.visibilityChanged)
  }
  handleToggleHiddenRef.current = handleToggleHidden

  /**
   * Batch hide/show for many nodes at once (Lane D: the Outliner's
   * per-container "hide/show all children" control, plus the root Model
   * row's own eye, which has no single node of its own to toggle). One Set
   * mutation, one `pushUnionHidden` push, N `set_node_user_hidden` calls —
   * not N individual `handleToggleHidden` round trips.
   */
  const handleSetHiddenMany = useCallback((nodes: NodeRef[], hidden: boolean) => {
    if (nodes.length === 0) return
    const next = new Set(hiddenKeys)
    for (const n of nodes) {
      const k = nodeKey(n)
      if (hidden) next.add(k)
      else next.delete(k)
    }
    const scene = sceneRef.current
    // The kernel's flags are what is saved, and may be set where `hiddenKeys`
    // has no key (a copy unlinked while hidden).
    let changes = false
    if (scene !== null) {
      // Read before the writes. A hide that changes nothing leaves the last
      // hidden set alone.
      const differing = nodesWithHiddenFlag(scene, nodes, !hidden)
      changes = differing.length > 0
      const changed = hidden ? differing : []
      for (const n of nodes) {
        const kindNum = nodeKindToNumber(n.kind)
        if (kindNum >= 0) scene.set_node_user_hidden(kindNum, n.id, hidden)
      }
      if (changed.length > 0) setLastHidden(changed)
    }
    setHiddenKeys(next)
    pushUnionHidden(next, hiddenTagPaths)
    // Nothing to save when every row already had the flag asked for.
    if (changes) markUnsaved(NON_UNDOABLE_REASON.visibilityChanged)
  }, [hiddenKeys, hiddenTagPaths, pushUnionHidden, markUnsaved])

  /** Edit ▸ Hide: the selected objects, groups and instances not yet hidden. */
  const handleHide = () => {
    const scene = sceneRef.current
    if (scene !== null) handleSetHiddenMany(nodesWithHiddenFlag(scene, selectedIds, false), true)
  }

  /** Edit ▸ Unhide Last: what is left of the last hidden set, then forget it. */
  const handleUnhideLast = () => {
    const scene = sceneRef.current
    if (scene === null) return
    const nodes = nodesWithHiddenFlag(scene, liveNodes(scene, lastHidden), true)
    if (nodes.length === 0) return
    handleSetHiddenMany(nodes, false)
    setLastHidden([])
  }

  /** Edit ▸ Unhide All: every live node's own flag, whatever context is open.
   *  Hidden tags stay hidden. */
  const handleUnhideAll = () => {
    const scene = sceneRef.current
    if (scene !== null) handleSetHiddenMany(liveUserHiddenNodes(scene), false)
  }

  /** Edit the selected thing's name: bring Object Info into view and ask it
   *  to focus the field. */
  const handleRename = () => {
    if (menuGates?.canRename !== true) return
    setShowObjectInfo(true)
    showTray()
    setRenameRequest((n) => (n ?? 0) + 1)
  }

  const handleToggleTagPath = useCallback((path: string[]) => {
    const key = tagPathKey(path)
    const nowHidden = !hiddenTagPaths.has(key)
    const next = new Set(hiddenTagPaths)
    if (next.has(key)) {
      next.delete(key)
    } else {
      next.add(key)
    }
    // Persist the choice in the document's tag registry (view state, not
    // undoable) so it survives save/load, in addition to the session-only
    // hiddenTagPaths set below (which drives this render's UI immediately)
    // — first, since the renderer reads a definition member's tags from it.
    if (sceneRef.current !== null) setTagHidden(sceneRef.current, path, nowHidden)
    setHiddenTagPaths(next)
    pushUnionHidden(hiddenKeys, next)
    markUnsaved(NON_UNDOABLE_REASON.visibilityChanged)
    // A guide or annotation now on a hidden tag leaves the selection.
    pruneSelection()
  }, [hiddenTagPaths, hiddenKeys, pushUnionHidden, pruneSelection, markUnsaved])
  toggleTagPathRef.current = handleToggleTagPath

  // Hiding a selected thing deselects it, whatever hid it. A hidden row
  // clicked on purpose stays selected.
  const shownHiddenRef = useRef({ keys: hiddenKeys, tags: hiddenTagPaths })
  useEffect(() => {
    const before = shownHiddenRef.current
    shownHiddenRef.current = { keys: hiddenKeys, tags: hiddenTagPaths }
    const scene = sceneRef.current
    if (scene === null) return
    setSelection((sel) => {
      const kept = sel.filter((n) => !isNodeItem(n) ||
        !isNodeHidden(scene, n, hiddenKeys, hiddenTagPaths) ||
        isNodeHidden(scene, n, before.keys, before.tags))
      return kept.length === sel.length ? sel : kept
    })
  }, [hiddenKeys, hiddenTagPaths])

  // Re-seed hiddenTagPaths from the document's registry and re-push the
  // union — the shared tail of every operation that can change the registry
  // out from under the session set (delete tag, undo/redo of a deletion).
  const resyncTagVisibility = useCallback(() => {
    const scene = sceneRef.current
    if (scene === null) return
    const seeded = seedHiddenTagPathsFromRegistry(scene)
    setHiddenTagPaths(seeded)
    pushUnionHidden(hiddenKeys, seeded)
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [hiddenKeys, pushUnionHidden])
  resyncTagVisibilityRef.current = resyncTagVisibility

  // After a mutation that may have moved a node in or out of hiding without
  // going through the Tags panel or the Outliner eye — an Object Info tag
  // edit, a live API command (a tag assigned, hidden, renamed or deleted; a
  // node reparented into a hidden group), the harness's addNodeTag.
  // Re-seeds tags from the registry like `resyncTagVisibility`, but
  // cheaply: nothing to do when nothing is hidden at all, and no push when
  // the hidden set on screen is already right. Otherwise a node stays
  // visible and pickable under a hidden tag or group, or hidden without
  // one, until an unrelated resync (undo, a Tags-panel toggle) catches up.
  const reconcileVisibility = useCallback(() => {
    const scene = sceneRef.current
    if (scene === null) return
    // The latest sets, not this render's: a re-seed earlier in the same tick
    // (a bus hide) has already replaced them.
    const keys = hiddenKeysRef.current
    const tagPaths = hiddenTagPathsRef.current
    const seeded = seedHiddenTagPathsFromRegistry(scene)
    if (seeded.size === 0 && tagPaths.size === 0 && keys.size === 0) return
    if (seeded.size !== tagPaths.size || [...seeded].some((p) => !tagPaths.has(p))) {
      setHiddenTagPaths(seeded)
      hiddenTagPathsRef.current = seeded
    }
    pushUnionHidden(keys, seeded, { onlyIfChanged: true })
  }, [pushUnionHidden])
  reconcileVisibilityRef.current = reconcileVisibility

  const handleObjectInfoTagsChanged = useCallback(() => {
    reconcileVisibility()
    handleDocumentChanged()
  }, [reconcileVisibility, handleDocumentChanged])

  // Delete a tag everywhere (undoable, kernel-side): unassigns it — and its
  // sub-tags — from every node and drops the registry entries. Geometry is
  // never deleted; content hidden solely via the deleted tag becomes visible
  // again through the registry re-seed.
  const handleDeleteTag = useCallback((path: string[]) => {
    const scene = sceneRef.current
    if (scene === null) return
    try {
      deleteTag(scene, path)
    } catch (err: unknown) {
      handleToast(t`Delete tag failed: ${ph({ reason: friendlyErrorText(err) })}`)
      return
    }
    resyncTagVisibility()
    handleDocumentChanged()
  }, [resyncTagVisibility, handleDocumentChanged, handleToast])
  deleteTagRef.current = handleDeleteTag

  // Rename a tag in place (Tags panel: second click on the active row, or a
  // double-click) — the LAST segment only; parents stay. Undoable and
  // identity-preserving in the kernel (`rename_tag`): the registry entry
  // keeps its stable id and hidden flag, so `hiddenTagPaths` (keyed by
  // PATH) is re-seeded from the registry afterwards, exactly like delete.
  // Returns the inline error text for the panel, or null on success.
  const handleRenameTag = useCallback((path: string[], newSegment: string): string | null => {
    const scene = sceneRef.current
    if (scene === null) return t`No document.`
    try {
      renameTag(scene, path, newSegment)
    } catch (err: unknown) {
      return friendlyErrorText(err)
    }
    resyncTagVisibility()
    handleDocumentChanged()
    return null
  }, [resyncTagVisibility, handleDocumentChanged])

  // ---------------------------------------------------------------- materials: rename/delete

  /** Rename a palette material (MaterialPalette's inline Finder-style
   *  editor). Returns inline error text or null on success, mirroring
   *  handleRenameTag. */
  const handleRenameMaterial = useCallback((id: bigint, name: string): string | null => {
    if (pulseIfHeld()) return null
    const scene = sceneRef.current
    if (scene === null) return t`No document.`
    try {
      scene.set_material_name(id, name)
    } catch (err: unknown) {
      return friendlyErrorText(err)
    }
    handleDocumentChanged()
    return null
  }, [handleDocumentChanged])

  /** Actually deletes the material — the shared tail of both the
   *  immediate (unused) and confirmed (used) delete paths. */
  const doDeleteMaterial = useCallback((id: bigint, name: string) => {
    const scene = sceneRef.current
    if (scene === null) return
    try {
      scene.delete_material(id)
    } catch (err: unknown) {
      handleToast(t`Delete material failed: ${ph({ reason: friendlyErrorText(err) })}`)
      return
    }
    // Unpainting a face/object-base is a rendering change, not just
    // bookkeeping — re-tessellate so the viewport actually shows it.
    refreshAfterPanelMutation()
    // The Paint tool must never keep a deleted material as "current".
    setCurrentMaterialId((cur) => (cur === id ? MATERIAL_SENTINEL : cur))
    handleToast(t`Deleted material "${name}".`)
  }, [refreshAfterPanelMutation, handleToast])

  /** MaterialPalette's × button: an unused material deletes immediately;
   *  one used on any face/object-base opens the confirm dialog naming how
   *  many (docs/design/v1.1-cycle.md Lane A). */
  const handleDeleteMaterial = useCallback((id: bigint) => {
    if (pulseIfHeld()) return
    const scene = sceneRef.current
    if (scene === null) return
    const info = scene.material_info(id)
    const name = info?.name() ?? 'Material'
    const usage = scene.material_usage(id)
    if (usage === 0) {
      doDeleteMaterial(id, name)
      return
    }
    setPendingMaterialDelete({ id, name, usage })
  }, [doDeleteMaterial])

  // ---------------------------------------------------------------- components: rename/delete

  /** Rename a component definition from the Components panel. */
  const handleRenameComponent = useCallback((id: bigint, name: string): string | null => {
    if (pulseIfHeld()) return null
    const scene = sceneRef.current
    if (scene === null) return t`No document.`
    try {
      scene.set_component_name(id, name)
    } catch (err: unknown) {
      return friendlyErrorText(err)
    }
    handleNameChanged()
    return null
  }, [handleNameChanged])

  const doDeleteComponent = useCallback((id: bigint, name: string) => {
    const scene = sceneRef.current
    if (scene === null) return
    try {
      scene.delete_definition(id)
    } catch (err: unknown) {
      handleToast(t`Delete component failed: ${ph({ reason: friendlyErrorText(err) })}`)
      return
    }
    // Every instance vanishing from the scene is a rendering change.
    refreshAfterPanelMutation()
    handleToast(t`Deleted component "${name}".`)
  }, [refreshAfterPanelMutation, handleToast])

  /** ComponentsPanel's × button: a definition with no live instances
   *  deletes immediately; one with instances opens the confirm dialog
   *  naming how many. */
  const handleDeleteComponent = useCallback((id: bigint) => {
    if (pulseIfHeld()) return
    const scene = sceneRef.current
    if (scene === null) return
    const rawName = scene.component_name(id)
    // Same positional fallback ComponentsPanel's row uses, so the name in
    // the confirm dialog matches the button the user just clicked.
    const index = Array.from(scene.component_ids()).indexOf(id)
    const name = rawName !== undefined && rawName.length > 0 ? rawName : entityLabel('instance', index)
    const usage = scene.definition_usage(id)
    if (usage === 0) {
      doDeleteComponent(id, name)
      return
    }
    setPendingComponentDelete({ id, name, usage })
  }, [doDeleteComponent])

  // ---------------------------------------------------------------- purge unused

  /** File ▸ Purge Unused… / the Components panel's header button: preview
   *  what would go (docs/design/v1.1-cycle.md Lane A), or toast "Nothing
   *  to purge" outright when there is nothing pending — no modal for a
   *  no-op. */
  const requestPurgeUnused = useCallback(() => {
    if (pulseIfHeld()) return
    const scene = sceneRef.current
    if (scene === null) return
    const materialIds = Array.from(scene.unused_materials())
    const definitionIds = Array.from(scene.unused_definitions())
    if (materialIds.length === 0 && definitionIds.length === 0) {
      handleToast(t`Nothing to purge.`)
      return
    }
    const materialNames = materialIds.map((id) => scene.material_info(id)?.name() ?? t`Material`)
    const definitionNames = definitionIds.map((id) => {
      const n = scene.component_name(id)
      return n !== undefined && n.length > 0 ? n : t`Component`
    })
    setPendingPurgePreview({ materialNames, definitionNames })
  }, [handleToast, t])

  const confirmPurgeUnused = useCallback(() => {
    if (pulseIfHeld()) return
    const scene = sceneRef.current
    setPendingPurgePreview(null)
    if (scene === null) return
    let report: ReturnType<Scene['purge_unused']>
    try {
      report = scene.purge_unused()
    } catch (err: unknown) {
      handleToast(t`Purge failed: ${ph({ reason: friendlyErrorText(err) })}`)
      return
    }
    // Purged materials/definitions can remove geometry (a purged
    // definition's instances) or change face rendering — re-tessellate.
    refreshAfterPanelMutation()
    // The Paint tool must never keep a purged material as "current": a
    // purged handle no longer resolves in the palette at all.
    setCurrentMaterialId((cur) =>
      cur !== MATERIAL_SENTINEL && scene.material_info(cur) === undefined ? MATERIAL_SENTINEL : cur,
    )
    const purgedDefinitions = report.definitions()
    const purgedMaterials = report.materials()
    handleToast(
      t`Purged ${plural(purgedDefinitions, { one: '# definition', other: '# definitions' })}, ${plural(purgedMaterials, { one: '# material', other: '# materials' })}.`,
    )
  }, [refreshAfterPanelMutation, handleToast])

  const dropCue = dropNotAllowed || (fileDragOver && pluginBusy)

  // What the Settings page asks of the window. Each but Hew Help is called
  // after the page has closed itself.
  const settingsActions: SettingsPageActions = {
    // Opens, never toggles: a Library already open stays open.
    openLibrary: () => { if (isTauri) openLibraryEntry(); else setShowLibrary(true) },
    managePlugins: openPluginsEntry,
    reportBug: handleReportBug,
    sentReports: () => handleSentReports(null),
    openHelp: handleOpenGuide,
  }

  if (error !== null) {
    return (
      <main style={{ fontFamily: 'sans-serif', padding: '1rem', color: 'var(--danger-base, red)' }}>
        <h1><Trans>Hew — kernel load error</Trans></h1>
        <pre>{error}</pre>
      </main>
    )
  }

  // Confirmation-dialog bodies: whole sentences with the counts pluralized.
  const matDeleteName = pendingMaterialDelete?.name ?? ''
  const matDeleteUsage = pendingMaterialDelete?.usage ?? 0
  const materialDeleteBody = t`"${matDeleteName}" — used on ${plural(matDeleteUsage, { one: '# face', other: '# faces' })} — delete and unpaint them?`
  const compDeleteName = pendingComponentDelete?.name ?? ''
  const compDeleteUsage = pendingComponentDelete?.usage ?? 0
  const componentDeleteBody = t`Delete "${compDeleteName}" and its ${plural(compDeleteUsage, { one: '# instance', other: '# instances' })}?`
  const purgeDefinitionCount = pendingPurgePreview?.definitionNames.length ?? 0
  const purgeDefinitionList = pendingPurgePreview?.definitionNames.join(listSeparator()) ?? ''
  const purgeDefinitionsLine =
    purgeDefinitionCount > 0
      ? t`${plural(purgeDefinitionCount, { one: '# definition', other: '# definitions' })}: ${purgeDefinitionList}`
      : null
  const purgeMaterialCount = pendingPurgePreview?.materialNames.length ?? 0
  const purgeMaterialList = pendingPurgePreview?.materialNames.join(listSeparator()) ?? ''
  const purgeMaterialsLine =
    purgeMaterialCount > 0
      ? t`${plural(purgeMaterialCount, { one: '# material', other: '# materials' })}: ${purgeMaterialList}`
      : null
  // Modifier chord shown in the Precision-snap chip: a keyboard shortcut label, not translated.
  // oxlint-disable-next-line lingui/no-unlocalized-strings -- keyboard shortcut label
  const precisionKeys = isMac ? '⌘⌥' : 'Ctrl+Alt'
  // The status bar's movement keys while flying (fly-navigation.md §4).
  const flyKeys =
    fly.mode === 'hold'
      ? t`W S forward/back · A D strafe · E Q up/down · wheel speed · Shift fast`
      : fly.locked
        ? t`W S forward/back · A D strafe · E Q up/down · mouse or trackpad looks · wheel or pinch sets speed · Shift fast · Esc exits`
        : fly.canLock
          ? t`click the view to look with the mouse · W S forward/back · A D strafe · E Q up/down · scroll looks · pinch sets speed · Shift fast · Esc exits`
          : t`W S forward/back · A D strafe · E Q up/down · scroll looks · pinch sets speed · Shift fast · Esc exits`
  if (state === null) {
    return (
      <main style={{ fontFamily: 'sans-serif', padding: '1rem' }}>
        <p><Trans>Loading kernel…</Trans></p>
      </main>
    )
  }

  // Status badge summary, from the cheap whole-document health summary.
  // Not being solid is normal, so every object that isn't solid (panels and
  // sheets and kept ones included) counts, and the badge is neutral.
  const objectCount = healthSummary.objects
  const notSolidCount = healthSummary.open + healthSummary.surfaces

  // Selection-gated command availability — see the menuGates memo above.
  const booleanOperands = menuGates?.booleanOperands ?? []
  const canBoolean = menuGates?.canBoolean ?? false
  const canGroupNow = menuGates?.canGroup ?? false
  const canUngroupNow = menuGates?.canUngroup ?? false
  const canMakeComp = menuGates?.canMakeComponent ?? false
  const canPlace = menuGates?.canPlaceCopy ?? false
  const canExplode = menuGates?.canExplode ?? false
  const canUnique = menuGates?.canMakeUnique ?? false
  const runBooleanScoped = (op: number, nodes: NodeRef[], scope: 'all' | 'one') => {
    // Another long change holds the busy card: say so instead of nothing.
    if (busyRef.current) {
      handleToast(i18n._(BUSY_REFUSED))
      return
    }
    // A large boolean runs behind the busy card, the one card Mend's long
    // changes use too.
    if ((viewportApi.current?.operandTriangles?.(nodes) ?? 0) >= LARGE_BOOLEAN_TRIANGLES) {
      if (!runBusy(booleanBusyLabel(op), () => finishBoolean(op, nodes, scope))) handleToast(i18n._(BUSY_REFUSED))
      return
    }
    finishBoolean(op, nodes, scope)
  }

  const finishBoolean = (op: number, nodes: NodeRef[], scope: 'all' | 'one') => {
    // `scope` is passed only when the strip chose "Only this one", so a plain
    // run keeps the two-argument call.
    const api = viewportApi.current
    const result = scope === 'one' ? api?.runBoolean(op, nodes, scope) : api?.runBoolean(op, nodes)
    if (result === 'mutated-failed') {
      // The retried boolean failed AFTER auto-explode already committed
      // real mutations (make_unique/explode_instance/group_nodes) —
      // Viewport already refreshed the scene and pushed the exploded
      // pieces as the new selection (onSelectMany) and toasted the honest
      // recovery hint; this is not a no-op, so the outliner/watertight
      // status must still be re-derived from the document.
      setDocRev((r) => r + 1)
    } else if (result != null) {
      setSelection((cur) => withNodes(cur, [result]))
      setDocRev((r) => r + 1)
    }
  }

  const handleBoolean = (op: number) => {
    // Re-check the full gate (the accelerator path dispatches here
    // unconditionally, like handleGroup): two or more operands, each a plain
    // solid, a group or an instance, at the top level, passed in selection
    // order so the first selected is what a Subtract keeps.
    if (!(menuGates?.canBoolean ?? false)) return
    const scene0 = sceneRef.current
    // A boolean needs every operand: a locked one refuses it whole.
    if (scene0 !== null && refuseIfLocked(scene0, booleanOperands, handleToast, { descendants: true })) return
    // Cutting a part that has other linked copies: ask how far the cut
    // reaches first (the strip above the status bar). Everything else runs.
    if (scene0 !== null && routeBooleanMany(op, booleanOperands, (id) => scene0.is_linked(id)) === 'through-placement') {
      const def = scene0.instance_def(booleanOperands[0].id)
      const copies = def !== undefined ? scene0.definition_usage(def) : 1
      if (copies > 1) {
        setCutScope({ op, nodes: booleanOperands, copies })
        return
      }
    }
    runBooleanScoped(op, booleanOperands, 'all')
  }

  const handleGroup = () => {
    // Re-check eligibility: the keyboard accelerator (Ctrl+G) dispatches here
    // unconditionally, unlike the menu items sync_menu_state disables, so the
    // handler must enforce the same gate — one or more siblings, no sketches.
    if (!(menuGates?.canGroup ?? false)) return
    // Locked items are left behind; whatever is left is grouped.
    const scene = sceneRef.current
    const nodes = selectedIds.filter((n) => !isSketchScopedKind(n.kind))
    let go: NodeRef[] = nodes
    if (scene !== null) {
      const outcome = gateSelection(scene, nodes, { descendants: true })
      if (outcome.kind === 'refused') {
        toastLocked(handleToast, outcome.node, outcome.block)
        return
      }
      go = outcome.go
      if (outcome.kind === 'left-behind') {
        handleToast(leftBehindMessage(scene, outcome.left))
      }
    }
    if (go.length < 1) return
    const newGroupId = viewportApi.current?.runGroup(go)
    if (newGroupId != null) {
      setSelection((cur) => withNodes(cur, [{ kind: 'group', id: newGroupId }]))
      setDocRev((r) => r + 1)
      if (nodes.length < selectedIds.length) handleToast(t`The drawn lines and shapes were left out of the group.`)
    }
  }

  // Outliner drag-and-drop (DocumentTree's `dropTargetFor` already vetted
  // the drop before calling this — GroupCycle/ExplodeSessionScope are the
  // kernel's own backstop, surfaced as a toast by `runReparent` if a race
  // slips one through). Keeps the moved nodes selected — matches
  // `handleGroup`'s "select what you just acted on" posture — which also
  // auto-expands/reveals the target group via the existing
  // `ancestorGroupKeys` machinery (DocumentTree.tsx).
  const handleReparent = (nodes: NodeRef[], group: bigint | undefined) => {
    const ok = viewportApi.current?.runReparent(nodes, group)
    if (ok === true) {
      // Moving a node into (or out of) a hidden group hides (or shows) it.
      reconcileVisibility()
      setSelection(nodes)
      setDocRev((r) => r + 1)
    }
  }

  const handleUngroup = () => {
    if (selectedIds.length >= 1 && selectedIds.every((n) => n.kind === 'group')) {
      const scene = sceneRef.current
      if (scene !== null && refuseIfLocked(scene, selectedIds, handleToast, { descendants: true })) return
      viewportApi.current?.runUngroup(selectedIds.map((n) => n.id))
      setSelection((cur) => withNodes(cur, selectedIds.filter(isStillLive)))
      setDocRev((r) => r + 1)
    }
  }

  const handleMakeComponent = () => {
    // One placement of a linked set: Make component is the promote — the
    // set becomes a named component. Ask for the name first.
    const scene = sceneRef.current
    // Make Component needs every operand: a locked one refuses it whole.
    if (scene !== null && refuseIfLocked(scene, selectedIds, handleToast, { descendants: true })) return
    const linked = scene !== null && !componentFrameOpen ? wrapperPlacementOf(scene, selectedIds) : null
    if (linked !== null) {
      setPromoteTarget({ instance: linked.instance, defaultName: linkedLabelOf(linked.instance) })
      return
    }
    // Same re-check handleGroup does: dispatchers without a disabled state
    // (dock verbs are hidden, but keyboard/palette paths aren't) must not
    // hand the kernel an ineligible selection.
    if (!(menuGates?.canMakeComponent ?? false)) return
    const instanceId = viewportApi.current?.runMakeComponent(selectedIds)
    if (instanceId != null) {
      setSelection((cur) => withNodes(cur, [{ kind: 'instance', id: instanceId }]))
      setDocRev((r) => r + 1)
    }
  }

  /** Runs a linked-copy scene operation: a typed refusal is a toast, never a silent no-op. */
  const runLinkedOp = (op: (scene: NonNullable<typeof sceneRef.current>) => void): boolean => {
    const scene = sceneRef.current
    if (scene === null || pulseIfHeld()) return false
    try {
      op(scene)
    } catch (err) {
      const code = parseKernelErrorCode(err)
      const rawMsg = err instanceof Error ? err.message : String(err)
      handleToast(kernelErrorMessage(code ?? 'Unknown', rawMsg), code ?? undefined)
      return false
    }
    viewportApi.current?.refreshScene()
    setDocRev((r) => r + 1)
    return true
  }

  runLinkedOpRef.current = runLinkedOp

  /** Unlink this copy (or every copy). The copy becomes a new Object/Group, so
   *  the selection moves to what it became. `node` is the Outliner row the action came from; the Edit menu and dock
   *  act on the selection. */
  const handleUnlink = (all: boolean, node?: NodeRef) => {
    if (blockedWhileEditing(componentFrameOpen, handleToast)) return
    const scene = sceneRef.current
    const linked = scene !== null ? linkedPlacementOf(scene, node !== undefined ? [node] : selectedIds) : null
    if (linked === null || (all && linked.topLevel.length < 2)) return
    let made: NodeRef[] = []
    const ok = runLinkedOp((s) => {
      made = all ? unlinkAllCopies(s, linked.instance) : unlinkCopy(s, linked.instance)
    })
    if (ok && made.length > 0) setSelection((cur) => withNodes(cur, made))
  }

  /** Edit ▸ Link identical copies: over the selected Objects (two or more),
   *  else the whole model; the Model Health button always over the whole
   *  model, as its count is. One undo step; the status line says what
   *  happened. */
  const handleLinkSimilar = (origin: 'menu' | 'model-health') => {
    if (blockedWhileEditing(componentFrameOpen, handleToast)) return
    const scene = sceneRef.current
    if (scene === null) return
    let message = ''
    // Joining needs every operand free: a locked Object in a look-alike
    // group refuses the whole link (no merged lock state exists).
    const groups = findLookAlikes(scene, linkSimilarScope(origin, selectedIds))
    const operands = groups.flatMap((g) => g.members.map((m) => ({ kind: 'object' as const, id: m.object })))
    if (refuseIfLocked(scene, operands, handleToast)) return
    const ok = runLinkedOp((s) => {
      message = linkSimilarMessage(linkSimilar(s, groups))
    })
    if (ok) handleToast(message)
  }

  const handleSelectAllCopies = (node?: NodeRef) => {
    const scene = sceneRef.current
    const linked = scene !== null ? linkedPlacementOf(scene, node !== undefined ? [node] : selectedIds) : null
    if (scene === null || linked === null) return
    setSelection(linked.topLevel.map((id) => ({ kind: 'instance' as const, id })))
  }

  /** Outliner row actions for a linked copy (the row's "Copies" menu). */
  const linkedRowActions: LinkedCopyActions = {
    onUnlink: (node) => { if (!pulseIfHeld()) handleUnlink(false, node) },
    onUnlinkAll: (node) => { if (!pulseIfHeld()) handleUnlink(true, node) },
    onSelectCopies: (node) => { if (!pulseIfHeld()) handleSelectAllCopies(node) },
    onMakeComponent: (node) => {
      if (pulseIfHeld()) return
      if (blockedWhileEditing(componentFrameOpen, handleToast)) return
      if (node.kind === 'instance') setPromoteTarget({ instance: node.id, defaultName: linkedLabelOf(node.id) })
    },
    onRename: (node, name) => {
      if (pulseIfHeld()) return
      if (blockedWhileEditing(componentFrameOpen, handleToast)) return
      if (node.kind === 'instance' && name.trim() !== linkedLabelOf(node.id)) linkedNotices.rename(node.id, name)
    },
  }

  /** The label a linked copy shows in the Outliner (also the default name for Make component). */
  const linkedLabelOf = (instance: bigint): string => {
    const scene = sceneRef.current
    if (scene === null) return entityLabel('object', null)
    return placementLabel(scene, instance, sharedTreeIndex?.get(nodeKey({ kind: 'instance', id: instance })) ?? 0)
  }

  const handlePlaceInstance = () => {
    if (selectedIds.length === 1 && selectedIds[0].kind === 'instance') {
      const newId = viewportApi.current?.runPlaceInstance(selectedIds[0].id)
      if (newId != null) {
        setSelection((cur) => withNodes(cur, [{ kind: 'instance', id: newId }]))
        setDocRev((r) => r + 1)
      }
    }
  }

  const handleExplodeInstance = () => {
    const scene = sceneRef.current
    const go = scene === null ? [] : explodableOf(scene, selectedIds)
    if (go.length >= 1) {
      if (scene !== null && refuseIfLocked(scene, go, handleToast, { descendants: true })) return
      const left = selectedIds.filter((n) => !go.includes(n))
      // The explode reports its solids only; the nested components it
      // surfaces are the placements that were not there before.
      const before = new Set(scene?.instance_ids())
      const objectIds = viewportApi.current?.runExplodeInstance(go.map((n) => n.id))
      if (objectIds != null) {
        const surfaced = [...(scene?.instance_ids() ?? [])].filter((id) => !before.has(id))
        if (left.length > 0) handleToast(t`Only the components were exploded. The rest of the selection was left as it was.`)
        setSelection((cur) => withNodes(cur, [
          ...(left.filter(isNodeItem) as NodeRef[]),
          ...objectIds.map((id) => ({ kind: 'object' as const, id })),
          ...surfaced.map((id) => ({ kind: 'instance' as const, id })),
        ]))
        setDocRev((r) => r + 1)
      }
    }
  }

  /** Object ▸ Flip Along ▸ Red/Green/Blue: mirror the selection in place
   *  across the plane through its center whose normal is that axis. The
   *  copy toggle does not apply; the Flip tool makes copies. */
  const handleFlipAlong = (axis: 0 | 1 | 2) => {
    if (!(menuGates?.canFlip ?? false)) return
    // Locked items are left behind: the flip runs on the rest.
    const scene = sceneRef.current
    const go = scene === null ? [...selectedIds] : leaveBehind(scene, selectedIds, handleToast, { descendants: true })
    if (go === null) return
    if (viewportApi.current?.runFlipAlong?.(go, axis) != null) setDocRev((r) => r + 1)
  }

  const handleMakeUnique = () => {
    if (selectedIds.length === 1 && selectedIds[0].kind === 'instance') {
      const kept = viewportApi.current?.runMakeUnique(selectedIds[0].id)
      if (kept != null) {
        // Keep the same instance selected — its id is unchanged.
        viewportApi.current?.refreshSelectionColors?.()
        setDocRev((r) => r + 1)
      }
    }
  }

  // ---------------------------------------------------------------- Lock (OW-1)

  /** A lock or unlock landed. Only the selection colors redraw, so no
   *  viewport refresh reports the change: mark the document here, or the
   *  lock gets no unsaved mark, autosave or close prompt. */
  const handleLockChanged = () => {
    viewportApi.current?.refreshSelectionColors?.()
    // Through the ref: a lock toast keeps the closure from the render that
    // raised it.
    reconcileRef.current()
  }

  /** Lock or unlock nodes: one undo step, a typed refusal is a toast. The
   *  selection stays; its edges change color when the lock lands. */
  const applyLock = (nodes: readonly NodeRef[], locked: boolean): boolean => {
    const scene = sceneRef.current
    if (scene === null || nodes.length === 0) return false
    try {
      setNodesLocked(scene, nodes, locked)
    } catch (err) {
      const code = parseKernelErrorCode(err)
      const rawMsg = err instanceof Error ? err.message : String(err)
      handleToast(kernelErrorMessage(code ?? 'Unknown', rawMsg), code ?? undefined)
      return false
    }
    handleLockChanged()
    return true
  }

  /** Edit ▸ Lock: lock the selection. Only what is not already locked is
   *  sent, so a selection that is entirely locked records no step. */
  const handleLock = () => {
    const scene = sceneRef.current
    if (scene === null) return
    // Locking restructures nothing, but the kernel refuses it while a
    // component is open for editing: say so (the menu and palette rows are
    // dimmed, but shortcuts reach here).
    if (componentFrameOpen) {
      // oxlint-disable-next-line lingui/no-unlocalized-strings -- kernel error code identifier
      handleToast(kernelErrorMessage('ExplodeSessionScope', ''), 'ExplodeSessionScope')
      return
    }
    applyLock(unlockedAmong(scene, selectedIds), true)
  }

  /** Edit ▸ Unlock ▸ Selected / All. Unlocking a copy unlocks its shape's
   *  every copy; a node inside a locked group is unlocked by unlocking the
   *  group (the selection names the group, not the member). */
  const handleUnlock = (all: boolean) => {
    const scene = sceneRef.current
    if (scene === null) return
    if (all) {
      const everything = allLockableNodes(scene).filter((n) => isLocked(scene, n))
      applyLock(everything, false)
      return
    }
    applyLock(lockedAmong(scene, selectedIds), false)
  }

  /** The buttons a locked hint's toast carries, read from its code (the
   *  node the hint is about) or, for the kernel's own refusal that names no
   *  node, from the selection. */
  lockToastActionsRef.current = (code) => {
    const scene = sceneRef.current
    if (scene === null) return undefined
    const steps = lockToastSteps(scene, code, selectedIds)
    if (steps === undefined) return undefined
    return steps.map(({ action, node }): ToastAction => {
      if (action === 'unlock') return { label: t`Unlock`, run: () => { if (!pulseIfHeld()) { closeSettings(); applyLock([node], false) } } }
      return {
        label: t`Make Unique`,
        run: () => {
          const s = sceneRef.current
          if (s === null || pulseIfHeld()) return
          closeSettings()
          if (s.is_linked(node.id)) {
            // Make Unique keeps the placement's id, so the selection stays.
            runLinkedOp((sc) => makeUniqueCopy(sc, node.id))
          } else {
            viewportApi.current?.runMakeUnique(node.id)
          }
          viewportApi.current?.refreshSelectionColors?.()
          setDocRev((r) => r + 1)
        },
      }
    })
  }

  return (
    <main
      style={{
        fontFamily: 'var(--font-family-ui, sans-serif)',
        position: 'relative',
        display: 'flex',
        flexDirection: 'column',
        height: '100%',
        boxSizing: 'border-box',
        overflow: 'hidden',
        background: 'var(--surface-canvas-page, #1a1a1a)',
        // Where the Settings page begins: under the Linux title bar, which
        // stays visible and working.
        ...(isTauri && isLinux ? { '--settings-page-top': `${TITLE_BAR_HEIGHT}px` } : {}),
      } as React.CSSProperties}
    >
      {/* Linux desktop shell only: borderless window → draw our own title bar
          (KWin/WebKitGTK won't repaint the native one after setTitle). Windows
          and macOS keep native decorations, so their OS caption (which reflects
          setTitle) is the title bar — no custom one. */}
      {isTauri && isLinux && (
        <TitleBar name={shownDocumentName} saveState={saveStateLabel(docSession, nowTick)} />
      )}

      {/* App bar / menu bar.
          On macOS Tauri the native OS menu bar owns File/Edit (this renders
          nothing). On the web build and the Linux/Windows borderless shells,
          the in-app bar renders the menus (Linux settled on in-app chrome
          over the native GTK menubar — trialed and rejected); the
          centered title is shown by TitleBar on Linux/Windows so it is
          hidden here in that case. */}
      <div style={{ display: 'contents' }} {...{ [BEHIND_SETTINGS]: '' }}>
      <MenuBar
        extraItems={pluginProps?.menuItems}
        extraMenus={pluginProps?.menus}
        viewToolbars={pluginProps?.viewToolbars}
        onRunExtra={(id) => menuActionRef.current(id)}
        onToggleViewToolbar={togglePluginToolbar}
        name={shownDocumentName}
        saveState={saveStateLabel(docSession, nowTick)}
        nativeMenuBar={isTauri && isMac}
        hideTitle={isTauri && (isLinux || isWindows)}
        onNew={newDocument}
        onOpen={openDocument}
        onSave={saveDocument}
        onSaveAs={saveAsDocument}
        onRevertToSaved={() => { if (!pulseIfHeld()) setRevertPromptOpen(true) }}
        revertToSavedDisabled={!revertable}
        onImport={importDocument}
        onImportImage={() => void importImage()}
        onExport={() => void openExport()}
        onPrint={() => { if (!pulseIfHeld()) setPrintDialogOpen(true) }}
        onSaveToLibrary={() => menuActionRef.current('save-to-library-doc')}
        saveToLibraryDisabled={!libraryStore().available()}
        onPurgeUnused={() => menuActionRef.current('purge-unused')}
        onDrawText={openTextDialog}
        onClose={
          isTauri && !isMac
            ? () => {
                import('@tauri-apps/api/window')
                  .then(({ getCurrentWindow }) => getCurrentWindow().close())
                  .catch(() => { /* ignore */ })
              }
            : undefined
        }
        onExit={
          isTauri && !isMac
            ? () => {
                import('@tauri-apps/api/window')
                  .then(async ({ getAllWindows }) => {
                    // Close every window (each document window's close-guard
                    // still prompts for its own unsaved changes); the app exits
                    // once the last one is gone.
                    for (const w of await getAllWindows()) {
                      await w.close().catch(() => { /* keep closing the rest */ })
                    }
                  })
                  .catch(() => { /* ignore */ })
              }
            : undefined
        }
        recentFiles={recentFiles}
        onOpenRecent={openRecent}
        onClearRecent={clearRecent}
        onUndo={handleUndo}
        onRedo={handleRedo}
        canUndo={canUndo}
        canRedo={canRedo}
        undoLabel={undoLabel}
        redoLabel={redoLabel}
        activeTool={activeTool}
        onSelectTool={(name) => {
          // Fillet and Chamfer are one tool entered in two modes (the menu
          // actions set the mode, then activate it).
          if (name === 'Fillet' || name === 'Chamfer') {
            menuActionRef.current(name === 'Fillet' ? 'tool-fillet' : 'tool-chamfer')
            return
          }
          activateTool(name as ToolName)
        }}
        onSelectDeformMode={(mode) => {
          if (pulseIfHeld()) return
          setDeformMode(mode as 'twist' | 'bend' | 'taper' | 'bend-to-path')
          activateTool('Deform')
        }}
        deformMode={deformMode}
        // A section's check mark means "on screen": with the tray hidden
        // every section reads unchecked, and choosing one brings the tray
        // back with it open (toggleSection).
        showModelInfo={showModelInfo && !trayCollapsed}
        showMaterials={showMaterials && !trayCollapsed}
        showComponents={showComponents && !trayCollapsed}
        showTags={showTags && !trayCollapsed}
        showScenes={showScenes && !trayCollapsed}
        showChanges={showChanges && !trayCollapsed}
        showObjectInfo={showObjectInfo && !trayCollapsed}
        showTray={!trayCollapsed}
        onToggleTray={toggleTray}
        compactRail={railNarrow}
        onToggleCompactRail={toggleRailNarrow}
        showDock={!dockHidden}
        onToggleDock={toggleDock}
        showDebugLog={showDebugLog}
        showLibrary={showLibrary}
        onToggleModelInfo={() => toggleSection(setShowModelInfo, trayTitle.outliner)}
        onToggleMaterials={() => toggleSection(setShowMaterials, trayTitle.materials)}
        onToggleComponents={() => toggleSection(setShowComponents, trayTitle.components)}
        onToggleTags={() => toggleSection(setShowTags, trayTitle.tags)}
        onToggleScenes={() => toggleSection(setShowScenes, trayTitle.scenes)}
        onToggleChanges={() => toggleSection(setShowChanges, trayTitle.changes)}
        onToggleObjectInfo={() => toggleSection(setShowObjectInfo, trayTitle.objectInfo)}
        onToggleDebugLog={() => setShowDebugLog((v) => !v)}
        onToggleLibrary={() => setShowLibrary((v) => !v)}
        previewWindowItem={
          pluginsSide !== null
            ? { label: pluginsSide.label, onSelect: () => menuActionRef.current('open-plugins') }
            : undefined
        }
        onScenesAdd={addSceneFromMenu}
        onScenesUpdate={() => menuActionRef.current('scenes-update')}
        sceneUpdateEnabled={scenes.activeSid !== null}
        onScenesNext={() => { if (!pulseIfHeld()) scenes.next() }}
        onScenesPrevious={() => { if (!pulseIfHeld()) scenes.previous() }}
        scenesNavEnabled={scenes.entries.length > 0}
        sceneTransitionsChecked={sceneTransitionsOn}
        onToggleSceneTransitions={() => setSceneTransitions(!sceneTransitionsOn)}
        showAxes={showAxes}
        showGrid={showGrid}
        showGuides={showGuides}
        showTangentEdges={tangentEdgesVisible}
        onToggleAxes={() => {
          // The axes flag is recorded in the document's view style, which a
          // running plugin command holds (docs/agents/PLUGINS.md "Compounds").
          if (pulseIfHeld()) return
          setShowAxes((v) => !v)
        }}
        showPartAxes={showPartAxes}
        onTogglePartAxes={() => setShowPartAxes(!getShowPartAxes())}
        hideRestOfModel={hideRestOfModel}
        onToggleHideRestOfModel={() => setHideRestOfModel(!getHideRestOfModel())}
        showRealisticMaterials={realisticMaterials}
        onToggleRealisticMaterials={() => setRealisticMaterials(!currentRealisticMaterials())}
        onResetAxes={() => menuActionRef.current('reset-axes')}
        onToggleGrid={() => setShowGrid((v) => !v)}
        xray={xrayOn}
        wireframe={wireframeOn}
        onToggleXray={toggleXray}
        onToggleWireframe={toggleWireframe}
        onToggleGuides={() => setShowGuides((v) => !v)}
        onToggleTangentEdges={() => setTangentEdgesVisible((v) => !v)}
        onDeleteGuides={() => { if (!pulseIfHeld()) viewportApi.current?.deleteAllGuides() }}
        sectionPlaneChecked={sectionPlaneMenuState.checked}
        sectionPlaneExists={sectionPlaneMenuState.exists}
        onToggleSectionActive={() => { if (!pulseIfHeld()) viewportApi.current?.toggleSectionActive() }}
        onDelete={deleteSelection}
        onEditAction={(id) => menuActionRef.current(id)}
        editGates={{
          canGroup: canGroupNow,
          canUngroup: canUngroupNow,
          canMakeComponent: canMakeComp,
          canPlaceCopy: canPlace,
          canExplode: canExplode,
          canMakeUnique: canUnique,
          canUnlink: menuGates?.canUnlink ?? false,
          canUnlinkAll: menuGates?.canUnlinkAll ?? false,
          canLinkSimilar: canLinkSimilarNow,
          canPromote: menuGates?.canPromote ?? false,
          canFlip: menuGates?.canFlip ?? false,
          canLock: menuGates?.canLock ?? false,
          canUnlock: menuGates?.canUnlock ?? false,
          canUnlockAll: menuGates?.canUnlockAll ?? false,
          canHide: menuGates?.canHide ?? false,
          canUnhideLast: menuGates?.canUnhideLast ?? false,
          canUnhideAll: menuGates?.canUnhideAll ?? false,
          canBoolean,
          canSmooth: menuGates?.canSmooth ?? false,
          canSoften: menuGates?.canSoften ?? false,
          smoothLevel: menuGates?.smoothLevel ?? null,
          canSaveSelectionToLibrary: menuGates?.canSaveSelectionToLibrary ?? false,
          canImport: !componentFrameOpen,
          canDrawText: !componentFrameOpen,
          hasStructuralSelection: menuGates?.hasStructuralSelection ?? false,
          clipboardHasContent: menuGates?.clipboardHasContent ?? false,
          canPasteLinked: menuGates?.canPasteLinked ?? false,
        }}
        copiesLinked={copiesLinked}
        onZoomExtents={handleZoomExtents}
        onStandardView={(view) => viewportApi.current?.setStandardView(view)}
        onHomeView={() => viewportApi.current?.goHomeView()}
        parallelProjectionChecked={parallelProjection}
        onToggleParallelProjection={() => viewportApi.current?.toggleProjection()}
        flyChecked={fly.mode === 'latched'}
        onToggleFly={() => viewportApi.current?.toggleFlyLatched()}
        onOpenSettings={openSettings}
        onOpenGuide={handleOpenGuide}
        onOpenPalette={() => openPalette()}
        onHelpSearch={(q) => openPalette(q)}
        onReportBug={handleReportBug}
        onSentReports={() => handleSentReports()}
        sentReportsNew={sentReportsNew}
        onCheckForUpdates={updaterAvailable ? handleCheckForUpdates : undefined}
        onOpenOnPhone={isTauri ? () => { if (!pulseIfHeld()) setPhoneShareOpen(true) } : undefined}
        openOnPhoneDisabled={phoneShareDisabled}
        onEnterShopMode={!isTauri && isCoarsePointer() ? handleEnterShopMode : undefined}
        windowList={isTauri ? windowList : undefined}
        onFocusWindow={focusWindow}
      />

      {/* Reply notice for followed bug reports (follow-a-report §2.3). */}
      <FollowNoticeBar onView={handleSentReports} />
      <LibraryUpdateBar
        count={updateCount(libLinks.pending)}
        busy={libraryUpdateBusy}
        onUpdateAll={() => void handleLibraryUpdate({ all: true })}
        onReview={openLibraryReview}
        onLater={libLinks.dismiss}
      />
      {isTauri && <UpdateReadyBar />}
      </div>

      {/* Kernel panic sticky banner */}
      {kernelPanicked && (
        <div
          style={{
            background: '#8b0000',
            color: '#fff',
            padding: '10px 16px',
            display: 'flex',
            alignItems: 'center',
            gap: '12px',
            fontFamily: 'monospace',
            fontSize: '13px',
            // Lifted over the Settings page while that is up.
            zIndex: settingsOpen ? 3200 : 200,
            position: settingsOpen ? 'relative' : undefined,
            flexShrink: 0,
          }}
        >
          <span style={{ flex: 1 }}>
            <Trans>A kernel error occurred — the session is no longer usable. Reload the page to recover.</Trans>
          </span>
          {/* Before Reload, which forgets the file an open died on
              (failedOpen.ts) and the steps that led here. */}
          <button
            onClick={handleReportBug}
            style={{
              padding: '4px 14px',
              background: 'transparent',
              color: '#fff',
              border: '1px solid #fff',
              borderRadius: '3px',
              fontFamily: 'monospace',
              fontSize: '13px',
              fontWeight: 'bold',
              cursor: 'pointer',
            }}
          >
            <Trans>Report Bug…</Trans>
          </button>
          <button
            onClick={() => window.location.reload()}
            style={{
              padding: '4px 14px',
              background: '#fff',
              color: '#8b0000',
              border: 'none',
              borderRadius: '3px',
              fontFamily: 'monospace',
              fontSize: '13px',
              fontWeight: 'bold',
              cursor: 'pointer',
            }}
          >
            <Trans>Reload</Trans>
          </button>
        </div>
      )}

      {/* Body row: labeled left tool rail (`03_tool_rail.md`), the
          viewport, and the docked right tray (`06_docked_panels.md`)
          — the app-shell's full 3-column layout (`02_app_shell.md`). */}
      <div style={{ flex: 1, minHeight: 0, display: 'flex' }} {...{ [BEHIND_SETTINGS]: '' }}>
        <ToolRail
          activeTool={activeTool}
          onSelectTool={(name) => activateTool(name)}
          // The resting palette field lives at the top of the rail on every
          // platform ( — macOS forced it here since it has no in-window
          // menu bar, and the rest follow for consistency). The chip shows
          // the palette's key from the keymap (Cmd/Ctrl+`/` by default).
          onOpenPalette={() => openPalette()}
          // oxlint-disable-next-line lingui/no-unlocalized-strings -- command id
          paletteKbd={shortcutLabel('open-palette') || undefined}
          // The BROWSE entry point stays visible on every platform — the
          // dialog itself reports the web build's storage honestly
          // unavailable (matching Settings ▸ Folders' posture); only the
          // SAVE affordances hide where no store exists.
          onOpenLibrary={openLibraryEntry}
          libraryOpen={showLibrary}
          libraryMark={pluginUpdates > 0 && UpdateDot !== null ? <UpdateDot /> : undefined}
          narrow={railNarrow}
          onToggleNarrow={toggleRailNarrow}
          extraGroups={pluginProps?.railGroups}
          onRunExtra={(id) => menuActionRef.current(id)}
        />
        <div
          style={{ flex: 1, minWidth: 0, position: 'relative', cursor: dropCue ? 'not-allowed' : undefined }}
          data-drop-cue={dropCue ? 'not-allowed' : undefined}
          onDragEnter={handleDragOver}
          onDragOver={handleDragOver}
          onDragLeave={handleDragLeave}
          onDrop={handleDrop}
          // The inference cursor (snap dot + tooltip chip) tracks the pointer
          // inside the viewport; once the pointer leaves for the rail/tray it
          // would otherwise freeze at the edge and its label could sit on top
          // of panel content. Clear it on the way out.
          onPointerLeave={() => setInferenceInfo(null)}
        >
          {trayCollapsed && (
            <TrayShowTab onClick={showTray} focusOnMount={trayToggleTakesFocus} />
          )}
          <Viewport
            wasmScene={state.scene}
            onStatusChange={handleStatusChange}
            onSceneChange={handleSceneChange}
            onToast={handleToast}
            onBusy={runBusy}
            onToolHint={setToolStageHint}
            onPrecisionChange={setPrecisionSnap}
            activeTool={activeTool}
            activeToolSeq={toolActivationSeq}
            onInternalToolChange={handleInternalToolChange}
            activeContext={activeContext}
            selectedIds={selectedIds}
            activeLitSet={activeLitSet}
            onSelect={handleViewportSelect}
            onSelectSnap={handleSelectSnap}
            onSelectMany={handleSelectMany}
            onSelectGuide={handleSelectGuide}
            selectedGuides={selectedGuides}
            onSelectAnnotation={handleSelectAnnotation}
            selectedAnnotations={selectedAnnotations}
            onOpenAnnotationEditor={handleOpenAnnotationEditor}
            onCloseAnnotationEditor={handleCloseAnnotationEditor}
            onEnterContext={handleEnterContext}
            onExitContext={handleExitContext}
            onIsolationChange={handleIsolationChange}
            hideRestOfModel={hideRestOfModel}
            onHiddenRestChange={syncKernelHidden}
            onIsolationTargetsChange={handleIsolationTargetsChange}
            onExitAllContexts={handleExitAllContexts}
            onSessionChange={handleSessionChange}
            onDocumentChanged={handleDocumentChanged}
            onSectionChanged={handleSectionChanged}
            onCameraSettled={scenes.refreshDrift}
            onHistoryChanged={handleHistoryChanged}
            onLinkedPaint={linkedNotices.painted}
            onSharedShapeEdit={linkedNotices.sharedShapeEdited}
            apiRef={viewportApi}
            onMeasurement={handleMeasurement}
            onRescaleArmed={handleRescaleArmed}
            onRescaleDismissed={() => {
              pendingRescaleConfirmRef.current = null
              setPendingRescaleConfirm(null)
            }}
            onGuidePlaced={() => setShowGuides(true)}
            onInferenceChange={handleInferenceChange}
            onCameraDragChange={setCameraDragging}
            onHoverSketchRegionChange={setHoveringSketchRegion}
            currentMaterialId={currentMaterialId}
            onProjectionChange={(projection) => setParallelProjection(projection === 'parallel')}
            onToolReverted={() => setActiveTool('Select')}
            onSampleMaterial={setCurrentMaterialId}
            onFlyChange={setFly}
          />

          {/* Inference & viewport feedback (`07_inference_feedback.md`)
              — all net-new DOM overlays; Viewport.tsx rendered none of this
              before this milestone. */}
          <InferenceOverlays store={inferenceStore} detailFor={hoverDetailFor} />
          {/* The in-viewport annotation text editor (docs/design/
              dimensions-text.md): double-click-to-edit an existing dimension/
              leader, or the Text tool's second click wording a new leader. */}
          {annotationEditor !== null && (
            <AnnotationEditor
              key={annotationEditor.openSeq}
              screenX={annotationEditor.screenX}
              screenY={annotationEditor.screenY}
              initialText={annotationEditor.initialText}
              placeholder={annotationEditor.placeholder}
              onCommit={handleCommitAnnotationEditor}
              onCancel={handleCancelAnnotationEditor}
            />
          )}
          {/* Overlays that live INSIDE the viewport container: hovering them
              also hides the inference cursor (the container's pointerleave
              can't see moves into its own children). display:contents keeps
              them out of the layout while still catching the bubbled events. */}
          <div style={{ display: 'contents' }} onPointerOver={() => setInferenceInfo(null)}>
            {/* The active tool's floating panels (tools/toolPanels.tsx). */}
            {panelsForTool(toolName).map((panel) => (
              <Fragment key={panel.tool}>{panel.render({ profileSections })}</Fragment>
            ))}
            {/* While flying with no tool reading live, the box shows the
                flight speed instead (fly-navigation.md §3.4) — a tool's own
                measurement (a Line's length mid-gesture) always wins, since
                that is the number the gesture is about. */}
            {measurement === '' && fly.mode !== 'off' ? (
              <MeasurementBox toolName={toolName} value={fly.speedText} label={t`Fly speed`} frozen position={measurementsPosition} />
            ) : (
              <MeasurementBox
                toolName={toolName}
                value={measurement}
                label={
                  toolName === 'Fillet' && behaviorEnabled('fillet-profiles')
                    ? (filletGripLabel ?? profileSizeLabel(filletSettings.profile))
                    : toolName === 'Arc'
                      ? (toolStageLabel ?? undefined)
                      : undefined
                }
                frozen={measurementFrozen}
                blocked={measurementBlocked}
                position={measurementsPosition}
              />
            )}
            <ViewDie apiRef={viewportApi} />
          </div>

          {/* Selection path (docs/design/selection-path.md): where you are
              editing and what is selected, in one strip. It replaces the old
              "Editing X" pill — open frames read as crumbs carrying the
              Outliner's `editing` chip. */}
          <div style={{ display: 'contents' }} onPointerOver={() => setInferenceInfo(null)}>
            <SelectionPathStrip
              crumbs={pathCrumbs}
              onSelect={(node) => { if (!pulseIfHeld()) handlePathSelect(node) }}
              onModel={() => { if (!pulseIfHeld()) handlePathModel() }}
              onFrame={(depth) => {
                if (pulseIfHeld()) return
                // The innermost open frame has nothing to close.
                if (frameClickAction(depth, sessionStack.length, activeContext.length) === 'noop') return
                handleSetPathDepth(depth + 1)
              }}
              onEnter={(node) => { if (!pulseIfHeld()) enterNode(node) }}
            />
          </div>

          {/* Make Solid wizard: over the viewport's right side, non-modal. */}
          {makeSolid !== null && state !== null && (
            <MakeSolidWizard
              key={makeSolid.nonce}
              scene={state.scene}
              scope={makeSolid.scope}
              objectIds={makeSolid.objectIds}
              docRev={docRev}
              docGeneration={docGeneration}
              onClose={() => setMakeSolid(null)}
              onIsolate={handleIsolate}
              onClearIsolation={handleClearIsolation}
              onHealthOverlay={handleWizardOverlay}
              isolationLost={wizardIsolationLost}
              escapeBusy={wizardEscapeBusy}
              onGeometryChanged={refreshAfterPanelMutation}
              onToast={handleToast}
              onBusy={runBusy}
              onWidthChange={setFixWizardWidth}
            />
          )}

          {makeSolidSketches !== null && state !== null && (
            <MakeSolidSketches
              key={makeSolidSketches.nonce}
              scene={state.scene}
              sketchIds={makeSolidSketches.sketchIds}
              docRev={docRev}
              docGeneration={docGeneration}
              onClose={() => setMakeSolidSketches(null)}
              onHealthOverlay={handleWizardOverlay}
              escapeBusy={wizardEscapeBusy}
              onGeometryChanged={refreshAfterPanelMutation}
              onSelectObject={(id) => handleSelect({ kind: 'object', id }, 'replace')}
              onToast={handleToast}
              onWidthChange={setFixWizardWidth}
            />
          )}

          {/* Model Health: a floating, non-modal window over the viewport,
              closed at every launch. The panel unmounts with it, which clears
              its overlay and its isolation. */}
          {showModelHealth && state !== null && (
            <FloatingWindow
              title={MENU.modelHealth}
              storageKey="hew.ui.modelHealthWindow"
              onClose={() => setShowModelHealth(false)}
              reservedRight={makeSolid !== null || makeSolidSketches !== null ? fixWizardWidth : 0}
              onCoverChange={setHealthCover}
              focusNonce={healthFocusNonce}
              data-model-health-window
            >
              <ModelHealthPanel
                scene={state.scene}
                docRev={docRev}
                selectedIds={selectedIds}
                scope={healthScope}
                onScopeChange={setHealthScope}
                objectFilter={healthObjectFilter}
                onClearObjectFilter={() => setHealthObjectFilter(null)}
                onSelectNode={handleHealthSelectNode}
                onIsolate={handlePanelIsolate}
                onClearIsolation={handlePanelClearIsolation}
                onFrameBounds={handleHealthFrame}
                onOverlayChange={handleHealthOverlay}
                onGeometryChanged={refreshAfterPanelMutation}
                onToast={handleToast}
                lookAlikeCount={countLookAlikes(lookAlikeGroups)}
                onLinkLookAlikes={() => handleLinkSimilar('model-health')}
                onBusy={runBusy}
              />
            </FloatingWindow>
          )}

          {/* Plugins' own windows. Directly in this positioned box, which
              each one measures and stays inside, and through the loader's
              lazy entry, so their code is its own chunk. */}
          {PluginWindowLayer !== null && pluginWindowProps !== null && pluginWindowProps.windows.length > 0 && (
            <Suspense fallback={null}>
              <PluginWindowLayer {...pluginWindowProps} />
            </Suspense>
          )}

          {/* View-only isolation (Model Health): what is shown, and the way back. */}
          {isolatedCount !== null && (
            <IsolationBar
              count={isolatedCount}
              onShowEverything={handleClearIsolation}
              rightInset={makeSolid !== null || makeSolidSketches !== null ? fixWizardWidth : 0}
            />
          )}

          {/* Library placement pill (frame 1c): shown for the one-shot
              cursor-placement gesture LibraryPlaceTool drives — a
              viewport-level tool, not a rail selection, so the status bar's
              usual "active tool" chrome doesn't name it (see App.tsx's
              LibraryPlaceTool status-hint note). Cleared by the arm
              callback on both cancel and commit. Offset below the selection-path
              strip when it is showing (editing inside an open group/
              component while placing a library item) rather than overlap it. */}
          {insertingItem !== null && (
            <div
              style={{
                position: 'absolute',
                top: pathCrumbs.length > 0 ? '54px' : '14px',
                left: '50%',
                transform: 'translateX(-50%)',
                display: 'flex',
                alignItems: 'center',
                gap: '8px',
                padding: '6px 12px',
                background: 'var(--surface-overlay)',
                border: '1px solid var(--border-strong)',
                borderRadius: '7px',
                fontFamily: 'var(--font-family-ui)',
                fontSize: '11.5px',
                color: 'var(--text-secondary)',
                whiteSpace: 'nowrap',
                zIndex: 20,
                pointerEvents: 'none',
              }}
            >
              <span>
                <Trans>
                  Inserting <b style={{ color: 'var(--text-primary)' }}>{insertingItem}</b>
                </Trans>
              </span>
              <span
                style={{
                  fontFamily: 'var(--font-family-mono)',
                  fontSize: 'var(--font-size-kbd)',
                  fontWeight: 600,
                  padding: '1.5px 5px',
                  borderRadius: 'var(--radius-kbd)',
                  background: 'var(--kbd-bg)',
                  border: '1px solid var(--kbd-border)',
                  color: 'var(--kbd-text)',
                }}
              >
                <Trans comment="Escape key cap in the placement pill">Esc</Trans>
              </span>
              <span style={{ color: 'var(--text-faint)' }}><Trans>cancel</Trans></span>
            </div>
          )}

          {/* Contextual dock — bottom-center, self-hides only when
              there's no curated verb set for the current selection (a
              construction guide — a selected sketch gets its own 'sketch'
              context as of), and fades out while the camera is being
              dragged. Reuses the same menuActionRef dispatch the
              palette and every menu item already go through.
              activeToolId tells the dock which verb, if any,
              is the ACTUAL active tool — so it never shows a stale "selected"
              verb (e.g. Rectangle) while a different tool (e.g. Arc) is live.
              hoveringSketchRegion previews the Push/Pull verb when
              nothing is selected and the cursor is aimed at a sketch region
              — an explicit selection's dock always wins over this hint.
              View ▸ Contextual Dock turns it off entirely. */}
          {!dockHidden && (
          <div style={{ display: 'contents' }} onPointerOver={() => setInferenceInfo(null)}>
            <ContextualDock
              selectedIds={selectedIds}
              others={selectedGuides.length + selectedAnnotations.length}
              hidden={cameraDragging}
              activeToolId={toolActionId(activeTool)}
              hoveringSketchRegion={hoveringSketchRegion}
              gates={{ canGroup: canGroupNow, canMakeComponent: canMakeComp || (menuGates?.canPromote ?? false), canBoolean, canSaveToLibrary: libraryStore().available(), canUnlink: menuGates?.canUnlink ?? false, canUnlinkAll: menuGates?.canUnlinkAll ?? false, linkedKind: menuGates?.linkedKind ?? null, presentedKind: menuGates?.presentedKind ?? null, canLock: menuGates?.canLock ?? false, canUnlock: menuGates?.canUnlock ?? false }}
              onRun={(id) => menuActionRef.current(id)}
              extraVerbs={pluginProps?.dockVerbs}
            />
          </div>
          )}

          {/* A plugin command's progress notice, with Cancel. */}
          <div style={{ display: 'contents' }} {...{ [OVER_SETTINGS]: '' }}>
            <BusyNotice />
          </div>

          {/* Toast stack — positioned inside the viewport container. */}
          <div
            {...{ [OVER_SETTINGS]: '' }}
            style={{
              position: 'absolute',
              bottom: '16px',
              left: '50%',
              transform: 'translateX(-50%)',
              display: 'flex',
              flexDirection: 'column',
              gap: '6px',
              pointerEvents: 'none',
              // Above the sheets while a notice that must be answerable over
              // one is up.
              // And above the Settings page: a toast answers an action.
              zIndex: settingsOpen || toasts.some((x) => x.aboveDocument === true) ? 3100 : 100,
            }}
          >
            {toasts.map((toast) => {
              if (toast.state === 'pending') ensureSpinnerKeyframes()
              return (
                <div
                  key={toast.id}
                  data-testid="toast"
                  data-lock-toast={isLockToastCode(toast.code) ? '' : undefined}
                  data-emphasis={toast.emphasis === true ? 'true' : undefined}
                  onClick={() => dismissToast(toast.id)}
                  style={{
                    display: 'flex',
                    alignItems: 'center',
                    gap: '8px',
                    padding: '8px 16px',
                    // Tokenized (Library effort): error stays the saturated
                    // status-leaky fill (white text reads fine on it in both
                    // themes); an ordinary toast now follows the surface-
                    // overlay/text-primary pair instead of a hardcoded dark
                    // chip, so it's no longer illegible against the light
                    // theme's own light canvas.
                    // A guidance toast (emphasis) keeps the opaque overlay
                    // surface — it can land over the floating dock — and
                    // reads as guidance through the accent border and text.
                    background: toast.isError ? 'var(--status-leaky-bg)' : 'var(--surface-overlay)',
                    color: toast.isError ? '#fff' : toast.emphasis === true ? 'var(--accent-text-strong)' : 'var(--text-primary)',
                    border: toast.isError ? 'none' : toast.emphasis === true ? '2px solid var(--accent-base)' : '1px solid var(--border-strong)',
                    borderRadius: '4px',
                    fontFamily: toast.emphasis === true ? 'var(--font-family-ui)' : 'monospace',
                    fontSize: toast.emphasis === true ? '15px' : '13px',
                    fontWeight: toast.emphasis === true ? 600 : undefined,
                    cursor: 'pointer',
                    pointerEvents: 'auto',
                    boxShadow: '0 2px 8px rgba(0,0,0,0.4)',
                    maxWidth: '400px',
                    textAlign: 'center',
                  }}
                >
                  {toast.state === 'pending' && (
                    <span
                      aria-hidden="true"
                      style={{
                        width: '12px',
                        height: '12px',
                        flexShrink: 0,
                        border: '2px solid var(--border-strong)',
                        borderTopColor: 'var(--accent-base)',
                        borderRadius: '50%',
                        animation: 'hew-spin 0.8s linear infinite',
                      }}
                    />
                  )}
                  {toast.state === 'done' && (
                    <span aria-hidden="true" style={{ color: 'var(--status-solid)', flexShrink: 0 }}>✓</span>
                  )}
                  {/* The toast reads as plain words. The machine code stays in
                      the log line and the bug-report bundle (logMessage). One
                      flex item for the message and its dismiss hint, so a long
                      message wraps under it instead of in a narrow column. */}
                  <span>
                    {toast.message}
                    {toast.persistent === true && (
                      <span style={{ display: 'block', marginTop: '4px', opacity: 0.75, fontSize: '11px' }}>
                        <Trans>Click to dismiss</Trans>
                      </span>
                    )}
                  </span>
                  {toast.actions?.map((action) => (
                    <button
                      key={action.label}
                      type="button"
                      data-toast-action
                      onClick={(e) => {
                        e.stopPropagation()
                        action.run()
                        dismissToast(toast.id)
                      }}
                      style={{
                        flexShrink: 0,
                        background: 'transparent',
                        border: '1px solid currentColor',
                        borderRadius: '3px',
                        color: 'inherit',
                        cursor: 'pointer',
                        fontFamily: 'inherit',
                        fontSize: '12px',
                        padding: '2px 8px',
                        whiteSpace: 'nowrap',
                      }}
                    >
                      {action.label}
                    </button>
                  ))}
                  {isLockToastCode(toast.code) && (
                    <button
                      type="button"
                      data-toast-close
                      aria-label={t`Close`}
                      onClick={(e) => {
                        e.stopPropagation()
                        dismissToast(toast.id)
                      }}
                      style={{
                        flexShrink: 0,
                        background: 'transparent',
                        border: 'none',
                        color: 'inherit',
                        cursor: 'pointer',
                        fontFamily: 'inherit',
                        fontSize: '16px',
                        lineHeight: 1,
                        padding: '0 2px',
                      }}
                    >
                      ×
                    </button>
                  )}
                </div>
              )
            })}
          </div>
        </div>

        {/* Docked right tray (`06_docked_panels.md`) — permanently
            present, collapsible sections; replaces the old floating,
            draggable panels entirely (FloatingPanel.tsx deleted). Default
            order per spec: Object Info -> Outliner -> Materials, plus Tags
            as a 4th section (not in the spec's default list, but a real
            shipped Hew feature — kept rather than dropped). The showX/setShowX
            state pairs are unchanged from the floating-panel era; they now
            mean "expanded" instead of "visible," so every existing keyboard
            shortcut (Shift+Cmd+I/C/T/O) and Window-menu checkbox keeps
            working with its original meaning. */}
        {/* Tray resize handle — drag to adjust the tray width; the width is
            clamped and persisted so complex models' tag/outliner labels can
            be given room once and keep it across launches. */}
        {!trayCollapsed && (<>
        <div
          role="separator"
          aria-orientation="vertical"
          aria-label={t`Resize panels`}
          onPointerDown={(ev) => {
            ev.preventDefault()
            const startX = ev.clientX
            const startWidth = trayWidth
            const el = ev.currentTarget
            try {
              el.setPointerCapture(ev.pointerId)
            } catch {
              /* a recovered press can name a pointer the engine has already dropped */
            }
            const drag = { width: startWidth }
            const onMove = (mv: PointerEvent) => {
              // The handle rides the tray's inline-start edge. In English
              // that edge is the left side, so dragging left (a smaller
              // clientX) widens the tray; in Arabic the tray is on the left
              // and the handle on its right, so the same gesture is the
              // opposite pointer delta. `horizontalSign()` is the direction
              // multiplier that keeps "drag away from the viewport" = wider.
              drag.width = clampTrayWidth(startWidth + (startX - mv.clientX) * horizontalSign())
              setTrayWidth(drag.width)
            }
            // One teardown for every way the drag can end. pointerup alone
            // is not enough: an interrupted drag (pointercancel, or the
            // browser revoking capture) would otherwise leave the move
            // listener attached with its stale startX — merely hovering the
            // handle afterwards keeps resizing with no button held, and the
            // width never persists.
            // Window-level, because pointer events bubble: this hears the
            // drag whether or not capture held (capture failing above must
            // not strand the move listener).
            const endDrag = () => {
              window.removeEventListener('pointermove', onMove)
              window.removeEventListener('pointerup', endDrag)
              window.removeEventListener('pointercancel', endDrag)
              window.removeEventListener('lostpointercapture', endDrag)
              try {
                el.releasePointerCapture(ev.pointerId)
              } catch {
                /* capture already gone (lostpointercapture path) */
              }
              window.localStorage.setItem(TRAY_WIDTH_KEY, String(drag.width))
            }
            window.addEventListener('pointermove', onMove)
            window.addEventListener('pointerup', endDrag)
            window.addEventListener('pointercancel', endDrag)
            window.addEventListener('lostpointercapture', endDrag)
          }}
          style={{
            width: '5px',
            // The grab strip overhangs the tray's inline-start hairline, so
            // it uses the inline-end margin (right in English, left in
            // Arabic) rather than a physical one.
            marginInlineEnd: '-5px',
            flexShrink: 0,
            cursor: 'col-resize',
            zIndex: 5,
            // Invisible grab strip riding on the tray's hairline border.
            background: 'transparent',
          }}
        />
        <div
          ref={trayRef}
          role="complementary"
          aria-label={t`Tray`}
          style={{
            width: `${trayWidth}px`,
            flexShrink: 0,
            display: 'flex',
            flexDirection: 'column',
            minHeight: 0,
            overflowY: 'auto',
            background: 'var(--surface-panel)',
            // The tray is the last flex child, so it always sits at the
            // inline end (right in English, left in Arabic) and its divider
            // faces the viewport, which is the inline start.
            borderInlineStart: '1px solid var(--border-hairline)',
          }}
        >
          <TrayHideRow onClick={hideTray} focusOnMount={trayToggleTakesFocus} />
          <TraySection title={trayTitle.objectInfo} collapsed={!showObjectInfo} onToggle={() => setShowObjectInfo((v) => !v)}>
            <ObjectInfoPanel
              scene={state.scene}
              docRev={docRev}
              selectedIds={selectedIds}
              selectedAnnotations={selectedAnnotations}
              selectedGuides={selectedGuides}
              // Segments rebuilds a circle's chords, so it needs the repaint
              // path like every other tray panel that edits geometry; names
              // change nothing drawn and skip the re-tessellation.
              renameRequest={renameRequest}
              onRenameFocused={handleRenameFocused}
              onNameChanged={handleNameChanged}
              onGeometryChanged={refreshAfterPanelMutation}
              onTagsChanged={handleObjectInfoTagsChanged}
              onLockChanged={handleLockChanged}
              onSelectMany={handleReplaceSelection}
              onSelectTag={(path) => revealInTray('tags', path)}
              onSelectMaterial={(id) => revealInTray('materials', id)}
              sessionStack={sessionStack}
              sessionMembers={sessionMembers}
              onShowHealth={handleShowObjectHealth}
              onToast={handleToast}
            />
          </TraySection>
          <TraySection title={trayTitle.outliner} collapsed={!showModelInfo} onToggle={() => setShowModelInfo((v) => !v)}>
            <GeoReferenceInfo scene={state.scene} docRev={docRev} />
            <DocumentTree
              scene={state.scene}
              docRev={docRev}
              docGeneration={docGeneration}
              watertightMap={watertightMap}
              objectHealth={objectHealth}
              selectedIds={selectedIds}
              activeContext={activeContext}
              sessionStack={sessionStack}
              sessionMembers={sessionMembers}
              onSelect={handleOutlinerSelect}
              onEnterContext={(node) => { if (!pulseIfHeld()) enterNode(node) }}
              onExitContext={() => { if (!pulseIfHeld()) handleExitToModel() }}
              onSetContextDepth={(depth) => { if (!pulseIfHeld()) handleSetPathDepth(depth) }}
              hiddenKeys={hiddenKeys}
              hiddenTagPaths={hiddenTagPaths}
              onToggleHidden={(node) => { if (!pulseIfHeld()) handleToggleHidden(node) }}
              onSetHiddenMany={(nodes, hidden) => { if (!pulseIfHeld()) handleSetHiddenMany(nodes, hidden) }}
              onReparent={(nodes, group) => { if (!pulseIfHeld()) handleReparent(nodes, group) }}
              onUnlock={(node) => { if (!pulseIfHeld()) applyLock([node], false) }}
              onDropRefused={(reason) => handleToast(reason)}
              linkedActions={linkedRowActions}
              libraryLinks={libLinks.byDefinition}
              onReviewLibraryUpdates={openLibraryReview}
            />
          </TraySection>
          <TraySection title={trayTitle.materials} collapsed={!showMaterials} onToggle={() => setShowMaterials((v) => !v)}>
            <MaterialPalette
              scene={state.scene}
              docRev={docRev}
              docGeneration={docGeneration}
              currentMaterialId={currentMaterialId}
              revealNonce={materialRevealNonce}
              onSelectMaterial={handleSelectMaterial}
              onMaterialCreated={handleMaterialAdded}
              onDocumentChanged={handleDocumentChanged}
              onAlphaCommitted={() => viewportApi.current?.syncMaterialOpacity()}
              onSaveToLibrary={handleSaveMaterialToLibrary}
              onRenameMaterial={handleRenameMaterial}
              onDeleteMaterial={handleDeleteMaterial}
            />
          </TraySection>
          <TraySection
            title={trayTitle.components}
            collapsed={!showComponents}
            onToggle={() => setShowComponents((v) => !v)}
            headerRight={<PurgeUnusedButton onClick={requestPurgeUnused} />}
          >
            <ComponentsPanel
              scene={state.scene}
              docRev={docRev}
              docGeneration={docGeneration}
              onSelectNodes={handleReplaceSelection}
              onRenameComponent={handleRenameComponent}
              onDeleteComponent={handleDeleteComponent}
              libraryLinks={libLinks.byDefinition}
              onReviewLibraryUpdates={openLibraryReview}
            />
          </TraySection>
          <TraySection title={trayTitle.tags} collapsed={!showTags} onToggle={() => setShowTags((v) => !v)}>
            <TagsPanel
              scene={state.scene}
              docRev={docRev}
              hiddenTagPaths={hiddenTagPaths}
              onToggleTagPath={(path) => { if (!pulseIfHeld()) handleToggleTagPath(path) }}
              onDeleteTag={(path) => { if (!pulseIfHeld()) handleDeleteTag(path) }}
              revealTag={revealTag}
              onSelectNodes={handleReplaceSelection}
              onRenameTag={(path, segment) => (pulseIfHeld() ? null : handleRenameTag(path, segment))}
            />
          </TraySection>
          <TraySection
            title={trayTitle.scenes}
            collapsed={!showScenes}
            onToggle={() => setShowScenes((v) => !v)}
            headerRight={<ScenesAddButton rename={scenesRename} />}
          >
            <ScenesPanel scenes={scenes} rename={scenesRename} />
          </TraySection>
          <TraySection title={trayTitle.changes} collapsed={!showChanges} onToggle={() => setShowChanges((v) => !v)}>
            <ChangesPanel
              scene={state.scene}
              docRev={docRev}
              reasons={docSession.nonUndoableReasons}
              originBadge={pluginUi === null ? undefined : (connection) => pluginUi.originBadge(connection)}
            />
          </TraySection>
        </div>
        </>)}
      </div>

      {/* Status bar — the Studio instructor line (`02_app_shell.md`): active
          tool name in text/tertiary, a dim ·, then a one-line hint in
          text/faint. Snap state moved to the on-cursor inference dot and live
          Measurements to the top-right VCB + near-cursor readout, so both are
          dropped here (Refinement pass, issue E). Every color is now a theme
          token — the old bar hardcoded near-white text (`#eee`), which was
          unreadable on the light theme's light bar (the dark/light divergence
          the user flagged). Extra bottom padding avoids descender clipping
          under macOS Tahoe's rounded window corners. */}
      <div style={{ display: 'contents' }} {...{ [BEHIND_SETTINGS]: '' }}>
      {cutScope !== null && (
        <CutScopeStrip
          copies={cutScope.copies}
          onCancel={() => setCutScope(null)}
          onChoose={(scope) => {
            if (pulseIfHeld()) return
            const pending = cutScope
            setCutScope(null)
            runBooleanScoped(pending.op, pending.nodes, scope)
          }}
        />
      )}
      <div
        style={{
          height: 30,
          boxSizing: 'border-box',
          padding: '0 var(--space-6, 13px) 6px',
          background: 'var(--surface-bar)',
          fontFamily: 'var(--font-family-ui)',
          fontSize: 'var(--font-size-body, 12px)',
          borderTop: '1px solid var(--border-hairline)',
          display: 'flex',
          alignItems: 'center',
          gap: 'var(--space-3, 8px)',
          flexShrink: 0,
        }}
      >
        <span style={{ color: 'var(--text-tertiary)', fontWeight: 600, whiteSpace: 'nowrap', flexShrink: 0 }}>{toolLabel(toolName)}</span>
        {/* While flying (fly-navigation.md §4), the movement keys replace
            the tool's guidance — shown the moment the right button goes
            down, so a right-drag that used to pan explains itself. The
            tool itself keeps working underneath (its name stays). */}
        {fly.mode !== 'off' ? (
          <>
            <span style={{ color: 'var(--text-section)' }} aria-hidden="true">·</span>
            <span style={{ color: 'var(--text-tertiary)', fontWeight: 600, whiteSpace: 'nowrap', flexShrink: 0 }} data-testid="fly-hint"><Trans context="camera mode" comment="Status bar label while flying through the model">Fly</Trans></span>
            {/* One line: the status bar has no room for two. The keys give
                way only after the tool's own hint is down to its minimum,
                and the whole legend stays in the tooltip. */}
            <span
              style={{ color: 'var(--text-faint)', flexShrink: 1, minWidth: 0, overflow: 'hidden', whiteSpace: 'nowrap', textOverflow: 'ellipsis' }}
              title={flyKeys}
            >
              {flyKeys}
            </span>
            {/* The tool keeps working underneath, so its own stage guidance
                ("Click the next point…") stays visible after the keys —
                a latched flight can last a whole drawing session. */}
            {(toolStageHint ?? '') !== '' && (
              <>
                <span style={{ color: 'var(--text-section)' }} aria-hidden="true">·</span>
                {/* Truncated rather than wrapped: the legend plus a long stage
                    hint would otherwise grow the status bar to two lines. */}
                <span style={{ color: 'var(--text-faint)', flex: '1 1 0', minWidth: '12em', maxWidth: 'max-content', overflow: 'hidden', whiteSpace: 'nowrap', textOverflow: 'ellipsis' }}>{toolStageHint}</span>
              </>
            )}
          </>
        ) : (toolStageHint ?? toolHint(toolName)) !== '' && (
          /* Stage-aware guidance from the active tool when it provides one
             (Tool.statusHint — "Click the opposite corner…"), else the
             palette's static description; the app always says what to do
             next. */
          <>
            <span style={{ color: 'var(--text-section)' }} aria-hidden="true">·</span>
            <span style={{ color: 'var(--text-faint)' }}>{toolStageHint ?? toolHint(toolName)}</span>
          </>
        )}
        {/* Precision-snapping chip — the only cue that the chord is doing
            anything, and the mode is invisible otherwise (it changes which
            candidate wins, not what is drawn). Sits with the tool guidance
            rather than right-aligned with the document-level watertight badge,
            because it is about the gesture in progress. */}
        {precisionSnap && (
          <>
            <span style={{ color: 'var(--text-section)' }} aria-hidden="true">·</span>
            <span
              style={{
                padding: '2px 8px',
                fontSize: 'var(--font-size-dock-chip, 11px)',
                borderRadius: 4,
                background: 'var(--surface-raised, rgba(127,127,127,0.18))',
                color: 'var(--text-primary)',
                fontWeight: 600,
              }}
            >
              {t`Precision snap (${precisionKeys})`}
            </span>
          </>
        )}
        {/* Undo-memory note (historyTrim.ts): the oldest undo steps of a dense
            model were let go. Pushed right, ahead of the health badge. */}
        {historyTrimKept !== null && (
          <span
            data-testid="history-trim-note"
            title={HISTORY_TRIM_TOOLTIP}
            style={{
              marginInlineStart: 'auto',
              color: 'var(--text-secondary)',
              fontSize: 'var(--font-size-dock-chip, 11px)',
              whiteSpace: 'nowrap',
            }}
          >
            {historyTrimNote(historyTrimKept)}
          </span>
        )}
        {/* Model health badge — aggregate solids feedback; no other single-glance
            home (per-object status lives in the Outliner). Right-aligned and
            neutral: not being solid is normal for a SketchUp model. All solid:
            the plain "N objects ✓ solid". Otherwise "N objects · M not solid",
            and clicking it opens the Model Health window. */}
        {objectCount > 0 && (notSolidCount === 0 ? (
          <span
            style={{
              marginInlineStart: historyTrimKept !== null ? 8 : 'auto',
              padding: '2px 8px',
              fontSize: 'var(--font-size-dock-chip, 11px)',
              borderRadius: 4,
              background: 'var(--surface-overlay)',
              color: 'var(--text-secondary)',
            }}
          >
            {badgeText(objectCount, 0)}
          </span>
        ) : (
          <button
            type="button"
            data-health-badge="open"
            onClick={() => openModelHealth()}
            title={i18n._(BADGE_TOOLTIP_LIST)}
            style={{
              marginInlineStart: historyTrimKept !== null ? 8 : 'auto',
              padding: '2px 8px',
              fontSize: 'var(--font-size-dock-chip, 11px)',
              fontFamily: 'inherit',
              borderRadius: 4,
              border: 'none',
              cursor: 'pointer',
              background: 'var(--surface-overlay)',
              color: 'var(--text-secondary)',
            }}
          >
            {badgeText(objectCount, notSolidCount)}
          </button>
        ))}
      </div>

      {/* Debug Log panel — opt-in via Window menu, default hidden. */}
      {showDebugLog && <LogPanel panelHeight={160} />}
      </div>

      {/* Importing overlay — shown while an import blocks the main thread,
          and while a .skp open steps between paints (with its progress).
          The overlay is painted before the blocking call via a double rAF in
          importDocument; runOpenSkp settles it on every way out, so a
          thrown error or a refused open never leaves it stuck. */}
      {isImporting && <ImportingOverlay fileName={importingName} opening={reportOpened} progress={openProgress} />}
      {busyNote !== null && <BusyOverlay message={busyNote} />}

      {/* STL units-chooser — shown before the overlay above, since STL
          carries no unit information (see promptStlUnits). */}
      {pendingStlImport !== null && (
        <StlUnitsDialog
          fileName={pendingStlImport.name}
          onChoose={(unitScale, value) => {
            if (pulseIfHeld()) return
            setLastStlImportUnit(value)
            setPendingStlImport(null)
            stlUnitsResolveRef.current?.(unitScale)
            stlUnitsResolveRef.current = null
          }}
          onCancel={() => {
            setPendingStlImport(null)
            stlUnitsResolveRef.current?.(null)
            stlUnitsResolveRef.current = null
          }}
        />
      )}

      {/* Unsaved-changes prompt (Lane C, docs/design/v1.1-cycle.md) —
          replaces the native ask/confirm for every discard-triggering
          gesture: File ▸ Close/New/Open/Import's confirmDiscard, and the
          Tauri window close guard below. */}
      {unsavedChangesPromptOpen && (
        <UnsavedChangesDialog
          scene={state?.scene ?? null}
          reasons={docSession.nonUndoableReasons}
          onSave={async () => {
            const ok = await saveDocumentRef.current()
            // Only resolve (closing the dialog and letting the original
            // discard-triggering action proceed) on a REAL save — a
            // cancelled or failed save (already toasted by the save flow
            // itself) leaves the dialog up so the user can retry or fall
            // back to Don't Save/Cancel.
            if (ok) resolveUnsavedChangesPrompt('save')
            return ok
          }}
          onDontSave={() => resolveUnsavedChangesPrompt('dont-save')}
          onCancel={() => resolveUnsavedChangesPrompt('cancel')}
        />
      )}

      {/* Tape Measure resize-the-model / resize-in-context confirmation
          (design tool-parity §3; group-session.md's scoped-rescale phase). */}
      {pendingRescaleConfirm !== null && (
        <RescaleConfirmDialog
          currentDistance={pendingRescaleConfirm.info.currentDistance}
          typedDistance={pendingRescaleConfirm.info.typedDistance}
          factor={pendingRescaleConfirm.info.factor}
          blocked={pendingRescaleConfirm.info.blocked}
          scope={pendingRescaleConfirm.scope}
          onConfirm={() => {
            const { scope } = pendingRescaleConfirm
            setPendingRescaleConfirm(null)
            const api = viewportApi.current
            // Belt-and-suspenders re-check (finding 5, group-session.md):
            // `handleSessionChange`'s invalidation above already cancels this
            // arm the moment the stack changes while the dialog is up, but
            // re-read the LIVE stack right here too rather than trust that
            // every session mutation is guaranteed to route through
            // `onSessionChange` before this click resolves. If the captured
            // scope's innermost node no longer matches what's actually
            // innermost now, decline instead of letting the kernel rescale
            // whatever frame it finds — the dialog would then be lying about
            // what it just applied.
            const liveStack = api?.sessionStack() ?? []
            const liveInnermost = liveStack.length > 0 ? liveStack[liveStack.length - 1] : null
            const stillMatches = scope === null
              ? liveInnermost === null
              : liveInnermost !== null && nodeEq(liveInnermost, scope.node)
            if (!stillMatches) {
              api?.cancelPendingRescale()
              return
            }
            api?.confirmPendingRescale(scope !== null, scope?.label ?? null)
          }}
          onCancel={() => {
            setPendingRescaleConfirm(null)
            viewportApi.current?.cancelPendingRescale()
          }}
        />
      )}

      {/* The site's "Open in Hew": one confirmation, Open the default (the
          person asked for this a moment ago). Cancel, Escape and a click
          outside decline. */}
      {siteHandoffPrompt !== null && (
        <ConfirmDialog
          heading={t`Open this file?`}
          body={t`${ph({ host: siteHandoffPrompt.host })} wants to open ${ph({ name: truncateHandoffName(siteHandoffPrompt.name) })} (${ph({ size: formatSizeLocalized(siteHandoffPrompt.bytes.byteLength) })}) in Hew.`}
          confirmLabel={t`Open`}
          disabledReason={busyReason}
          onConfirm={() => {
            void openSiteHandoff(siteHandoffPrompt)
          }}
          onCancel={() => {
            const file = siteHandoffPrompt
            setSiteHandoffPrompt(null)
            file.reply('declined')
            siteHandoffBootingRef.current = false
          }}
        />
      )}

      {/* File ▸ Revert to Saved: one confirmation, Cancel the default. */}
      {revertPromptOpen && (
        <ConfirmDialog
          heading={t`Revert to Saved?`}
          body={t`This throws away everything you changed since the last save.`}
          confirmLabel={t`Revert`}
          danger
          cancelDefault
          disabledReason={busyReason}
          onConfirm={() => {
            if (pulseIfHeld()) return
            setRevertPromptOpen(false)
            void revertToSaved().then((r) => {
              if (!r.ok && r.shown !== true) handleToast(r.message)
            })
          }}
          onCancel={() => setRevertPromptOpen(false)}
        />
      )}

      {/* Saving an edit window whose Library item is gone: nothing is written
          unless the person asks for the item to come back. */}
      {libraryItemGone !== null && (
        <ConfirmDialog
          heading={t`This Library item is gone`}
          body={t`"${libraryItemGoneName}" was removed from the Library while you were editing it. Save it back to the Library as an item again, or cancel and nothing is saved.`}
          confirmLabel={t`Save back to Library`}
          cancelDefault
          disabledReason={busyReason}
          onConfirm={() => {
            if (pulseIfHeld()) return
            libraryItemGone.resolve(true)
            setLibraryItemGone(null)
          }}
          onCancel={() => {
            libraryItemGone.resolve(false)
            setLibraryItemGone(null)
          }}
        />
      )}

      {/* Material delete confirmation — only shown when the material is
          actually used somewhere (v1.1 assets lane); an unused one deletes
          immediately with no modal. */}
      {pendingMaterialDelete !== null && (
        <ConfirmDialog
          heading={t`Delete material?`}
          body={materialDeleteBody}
          confirmLabel={t`Delete`}
          danger
          disabledReason={busyReason}
          onConfirm={() => {
            if (pulseIfHeld()) return
            const { id, name } = pendingMaterialDelete
            setPendingMaterialDelete(null)
            doDeleteMaterial(id, name)
          }}
          onCancel={() => setPendingMaterialDelete(null)}
        />
      )}

      {/* Component definition delete confirmation — only shown when it has
          live instances; a definition with none deletes immediately. */}
      {pendingComponentDelete !== null && (
        <ConfirmDialog
          heading={t`Delete definition?`}
          body={componentDeleteBody}
          confirmLabel={t`Delete`}
          danger
          disabledReason={busyReason}
          onConfirm={() => {
            if (pulseIfHeld()) return
            const { id, name } = pendingComponentDelete
            setPendingComponentDelete(null)
            doDeleteComponent(id, name)
          }}
          onCancel={() => setPendingComponentDelete(null)}
        />
      )}

      {/* Purge Unused preview — lists what would go before committing
          (docs/design/v1.1-cycle.md Lane A). Never shown when there is
          nothing to purge — requestPurgeUnused toasts that case directly. */}
      {pendingPurgePreview !== null && (
        <ConfirmDialog
          heading={t`Purge unused?`}
          body={
            <>
              {purgeDefinitionsLine !== null && <div>{purgeDefinitionsLine}</div>}
              {purgeMaterialsLine !== null && <div>{purgeMaterialsLine}</div>}
            </>
          }
          confirmLabel={t`Purge`}
          danger
          disabledReason={busyReason}
          onConfirm={confirmPurgeUnused}
          onCancel={() => setPendingPurgePreview(null)}
        />
      )}

      {/* Import report modal — shown after a successful model import */}
      {importReport !== null && (
        <ImportReportDialog
          report={importReport}
          opened={reportOpened}
          onClose={() => setImportReport(null)}
          onMakeSolid={() => {
            if (pulseIfHeld()) return
            setImportReport(null)
            openMakeSolid('import')
          }}
        />
      )}

      {/* Save As format choice (Hew / SketchUp / SketchUp 2017) — shown
          before the native save picker, which follows the choice. */}
      {saveFormatPrompt !== null && (
        <SaveFormatDialog
          initial={saveFormatPrompt.initial}
          onChoose={(answer) => { if (!pulseIfHeld()) settleSaveFormat(answer) }}
          onCancel={() => settleSaveFormat(null)}
        />
      )}

      {/* Non-blocking notice: the SketchUp file could not hold everything
          exactly (a `.skp` Save / Save As, shown once per document, or an
          Export). */}
      {/* The file came from a newer Hew: what the save will keep. Then what
          the load changed to open the file. All three share one column. */}
      <FileNoticeColumn>
        {skpNotice !== null && (
          <SkpLossNotice
            notice={skpNotice}
            onSaveHewCopy={() => { void saveHewCopy() }}
            onDismiss={() => setSkpNotice(null)}
          />
        )}
        {newerBar !== null && <NewerDataBar bar={newerBar} onDismiss={() => setNewerBar(null)} />}
        <OpenNoticeBar notes={openNotes} onDismiss={() => setOpenNotes(NO_LOAD_NOTES)} />
      </FileNoticeColumn>

      {/* Data in the file that no longer matches the model: Keep or Clean up,
          after the document is on screen. */}
      {leftoverPrompt !== null && (
        <LeftoverDialog
          leftovers={leftoverPrompt}
          onKeep={() => setLeftoverPrompt(null)}
          onCleanUp={() => {
            if (pulseIfHeld()) return
            const scene = sceneRef.current
            setLeftoverPrompt(null)
            if (scene === null) return
            try {
              scene.discard_leftovers()
            } catch (err) {
              handleToast(friendlyErrorText(err))
              return
            }
            // The kernel marked the document changed; undo cannot bring it back.
            handleDocumentChanged()
          }}
        />
      )}

      {/* Unified Export dialog  — File ▸ Export…'s one entry
          point; the Format select decides glTF vs. STL vs. 3MF. The slicer
          formats' solid-gating confirmation below remains the follow-on
          step. */}
      {exportDialogOpen && (
        <ExportDialog
          onExport={handleExportFormat}
          initialSkpVersion={lastSkpExportVersionRef.current ?? versionFor(docSession.currentRef?.format)}
          onCancel={() => setExportDialogOpen(false)}
          hasSmoothed={sceneRef.current?.has_smoothed_objects() === true}
        />
      )}

      {/* File ▸ Print… (docs/design/printing.md): one dialog for paper and
          PDF; the shell's PrintHost hands the composed pages to the OS print
          dialog. */}
      {printDialogOpen && (
        <PrintDialog
          getViewportApi={() => viewportApi.current}
          getScene={() => sceneRef.current}
          getScenes={() => {
            // Each Scene: resolve every Scene the way activating it would —
            // camera pose, authoritative hidden leaf sets, section plane —
            // read-only (resolve_scene never mutates the document).
            const scn = sceneRef.current
            if (scn === null) return []
            const out: SceneSource[] = []
            for (const e of scenes.entries) {
              let resolved
              try {
                resolved = scn.resolve_scene(BigInt(e.sid))
              } catch {
                continue
              }
              try {
                const cj = resolved.camera_json()
                const cam = cj === undefined ? undefined : parseCameraJson(JSON.parse(cj))
                const hidden = resolved.has_hidden() ? { objects: Array.from(resolved.hidden_object_ids()), instances: Array.from(resolved.hidden_instance_ids()) } : null
                let section: SceneSource['section'] = undefined
                if (resolved.has_section()) {
                  const sj = resolved.section_json()
                  section = sj === undefined ? null : (parseSectionJson(JSON.parse(sj)) ?? null)
                }
                out.push({
                  sid: e.sid,
                  name: e.name,
                  camera: cam === undefined ? null : { projection: cam.projection, eye: cam.eye, target: cam.target, up: cam.up, fovDeg: cam.fovDeg, parallelHeight: cam.parallelHeight },
                  hidden,
                  section,
                })
              } finally {
                resolved.free()
              }
            }
            return out
          }}
          documentName={documentName(docSession)}
          sceneName={scenes.activeSid !== null && !scenes.activeDrifted ? (scenes.entries.find((e) => e.sid === scenes.activeSid)?.name ?? null) : null}
          printHost={printRecorderRef.current?.host ?? printHostRef.current}
          savePdf={(bytes, name) =>
            printRecorderRef.current?.savePdf !== undefined
              ? printRecorderRef.current.savePdf(bytes, name)
              : // usePrintController's `savePdf` contract is `Promise<boolean>` — narrower
                // than exportBinary's now-richer `Promise<string | null>` (the print flow
                // has no use for the saved location), so this is the one caller that
                // adapts back down at the boundary rather than widening its own contract.
                fileHostRef.current
                  // The saved document is read when Save PDF is clicked, so the picker
                  // opens in its folder (M5-FOLLOWUP P25).
                  .exportBinary(
                    bytes,
                    name,
                    // oxlint-disable-next-line lingui/no-unlocalized-strings -- file-format name
                    { description: 'PDF', ext: 'pdf', mime: 'application/pdf' },
                    { near: docSessionRef.current.currentRef },
                  )
                  .then((result) => result !== null)
          }
          onPagesReady={printRecorderRef.current?.onPages}
          pluginPrint={pluginPrint}
          onClose={() => setPrintDialogOpen(false)}
        />
      )}

      {/* File ▸ Open on Phone… (docs/design/shop-mode.md §4,
          workers/share-relay/README.md) — the QR handoff dialog. Encrypts
          and uploads to the cloud dead-drop on mount, best-effort
          invalidates it on unmount (PhoneShareDialog's own module doc);
          this render gate is the only thing that ever mounts or unmounts
          it. */}
      {phoneShareOpen && (
        <PhoneShareDialog
          getDocument={getPhoneShareDocument}
          onClose={() => setPhoneShareOpen(false)}
        />
      )}

      {/* Help ▸ Report Bug… / palette / native Help menu / the kernel-error
          banner (docs/design/report-bug.md §2). The crash screen's dialog
          renders inside ErrorBoundary instead, since by the time it's needed
          this whole tree is gone. After a panic the banner can still be up
          with the tree intact: report that panic as the crash screen would
          (an out-of-memory abort leaves no capture, so it stays a plain
          report). */}
      {reportBugOpen && (
        <ReportBugDialog
          scene={sceneRef.current}
          documentName={documentName(docSession)}
          crash={kernelPanicked ? getPanicCapture() : null}
          onClose={() => setReportBugOpen(false)}
        />
      )}

      {sentReports !== null && (
        <SentReportsDialog
          initialId={sentReports.id}
          onCheckForUpdates={updaterAvailable ? handleCheckForUpdates : undefined}
          onClose={() => setSentReports(null)}
        />
      )}

      {/* Draw ▸ 3D Text… (docs/design/3d-text.md) — resolves text/font/
          height/depth; OK arms the placement tool via handleTextPlace. */}
      {textDialogOpen && (
        <TextDialog
          onPlace={handleTextPlace}
          onCancel={() => setTextDialogOpen(false)}
        />
      )}

      {/* Slicer-format solid-gating confirmation — shown before an STL/3MF
          export when any exported object is not a watertight solid; never
          silent repair (rule 4). */}
      {solidWarning !== null && (
        <StlExportDialog
          offenders={solidWarning.names}
          // oxlint-disable-next-line lingui/no-unlocalized-strings -- file-format names
          formatLabel={solidWarning.format === 'stl' ? 'STL' : '3MF'}
          onExport={() => {
            if (pulseIfHeld()) return
            const format = solidWarning.format
            setSolidWarning(null)
            void (format === 'stl' ? doExportStl() : doExport3mf())
          }}
          onMakeSolid={() => {
            if (pulseIfHeld()) return
            // Cancels the export and opens Make Solid on the offenders
            // (component members are objects too, so their ids work as is).
            const ids = solidWarning.ids
            exportTargetRef.current = null
            setSolidWarning(null)
            openMakeSolid('export', ids)
          }}
          onCancel={() => {
            exportTargetRef.current = null
            setSolidWarning(null)
          }}
        />
      )}

      {/* Recovery prompt — shown once at startup when autosaved snapshots
          exist and nothing else was loaded yet. Lists every crashed
          document; Recover opens each beyond the first in its own window. */}
      {recoveryPrompt !== null && recoveryPrompt.length > 0 && (
        <RecoveryDialog
          listings={recoveryPrompt}
          onRecover={handleRecover}
          onDiscard={handleDiscardRecovery}
          onDismiss={handleDismissRecovery}
        />
      )}

      {/* Welcome screen — bare launches only (the startup-handoff effect
          gates on: no pending open, no recovery, primary window, and the
          persisted "show on startup" flag). Any successful load closes it. */}
      {welcomeOpen && (
        <WelcomeScreen
          recentFiles={recentFiles}
          onClose={() => setWelcomeOpen(false)}
          onOpen={() => {
            setWelcomeOpen(false)
            openDocumentRef.current()
          }}
          onOpenRecent={(path) => {
            setWelcomeOpen(false)
            openRecent(path)
          }}
          onOpenSample={(sample) => {
            setWelcomeOpen(false)
            void openSample(sample)
          }}
          webRecents={isTauri ? undefined : webRecents}
          onOpenWebRecent={(entry) => {
            setWelcomeOpen(false)
            openWebRecent(entry)
          }}
          showOnStartup={showWelcomeSetting}
          onShowOnStartupChange={setShowWelcome}
          unit={welcomeUnit}
          onUnitChange={(format) => {
            // Persists + broadcasts; the subscribe effect above updates
            // welcomeUnit, so no local setState needed.
            setLengthUnit(format)
            // A small-scale unit implies a small model: re-frame the (still
            // blank) scene closer so the first shape lands at a sensible
            // size. Guarded on emptiness — choosing a unit must never move
            // the camera over real work.
            const scene = sceneRef.current
            if (scene !== null && isSceneEmpty(scene)) {
              viewportApi.current?.setHomeFraming(homeFramingScale(format))
            }
          }}
        />
      )}

      {/* Command palette (⌘/ / Ctrl+/, one key everywhere). Selecting a
          result reuses the exact same dispatch the native menu and every
          menu click already go through. */}
      <CommandPalette
        open={paletteOpen}
        initialQuery={paletteSeed}
        onClose={() => setPaletteOpen(false)}
        onRun={(id) => {
          // A command acts on the document window: Settings closes first.
          if (settingsOpenRef.current) {
            if (id === 'open-settings') return
            closeSettings()
          }
          menuActionRef.current(id)
        }}
        extraEntries={paletteExtraEntries}
        extraGroupTitle={pluginView?.words.paletteGroup}
        gateReasons={{
          canExplode: t`needs a component`,
          canHide: t`needs an object, group or component`,
          canRename: t`needs one thing with an editable name`,
          canUnhideLast: t`nothing was hidden lately`,
          canUnhideAll: t`nothing is hidden`,
          canLock: componentFrameOpen ? t`close the component first` : undefined,
          canPasteLinked: copiesLinked ? t`Paste already makes linked copies` : t`nothing copied can be linked`,
        }}
        gates={{
          selection: selection.length > 0,
          canGroup: menuGates?.canGroup ?? false,
          canUngroup: menuGates?.canUngroup ?? false,
          canMakeComponent: (menuGates?.canMakeComponent ?? false) || (menuGates?.canPromote ?? false),
          canPlaceCopy: menuGates?.canPlaceCopy ?? false,
          canExplode: menuGates?.canExplode ?? false,
          canMakeUnique: menuGates?.canMakeUnique ?? false,
          canUnlink: menuGates?.canUnlink ?? false,
          canUnlinkAll: menuGates?.canUnlinkAll ?? false,
          canLinkSimilar: canLinkSimilarNow,
          canPromote: menuGates?.canPromote ?? false,
          canFlip: menuGates?.canFlip ?? false,
          canLock: menuGates?.canLock ?? false,
          canUnlock: menuGates?.canUnlock ?? false,
          canUnlockAll: menuGates?.canUnlockAll ?? false,
          canHide: menuGates?.canHide ?? false,
          canUnhideLast: menuGates?.canUnhideLast ?? false,
          canUnhideAll: menuGates?.canUnhideAll ?? false,
          canRename: menuGates?.canRename ?? false,
          canPasteLinked: (menuGates?.canPasteLinked ?? false) && !copiesLinked,
          canBoolean: menuGates?.canBoolean ?? false,
          canSoften: menuGates?.canSoften ?? false,
          canSaveSelectionToLibrary: menuGates?.canSaveSelectionToLibrary ?? false,
          canImport: !componentFrameOpen,
          canRevertToSaved: revertable,
          canDrawText: !componentFrameOpen,
          sceneActive: scenes.activeSid !== null,
          scenesAny: scenes.entries.length > 0,
          hasStructuralSelection: menuGates?.hasStructuralSelection ?? false,
          clipboardHasContent: menuGates?.clipboardHasContent ?? false,
        }}
      />

      {/* The Settings page of the new layout, covering the window below the
          Linux title bar. The wrapper takes the web build's file drops over
          the page, so the browser never navigates to the file (the desktop's
          drops arrive from the shell). */}
      {settingsOpen && (
        <div
          style={{ display: 'contents' }}
          onDragOver={(ev) => {
            // oxlint-disable-next-line lingui/no-unlocalized-strings -- DataTransfer type name
            if (ev.dataTransfer.types?.includes('Files')) handleDragOver(ev)
          }}
          onDragLeave={handleDragLeave}
          onDrop={(ev) => {
            // oxlint-disable-next-line lingui/no-unlocalized-strings -- DataTransfer type name
            if (ev.dataTransfer.types?.includes('Files')) void handleDrop(ev)
          }}
        >
          <SettingsPage
            onClose={closeSettings}
            actions={settingsActions}
            initialPage={settingsPageRef.current}
            onPageChange={rememberSettingsPage}
          />
        </div>
      )}

      {/* Library browser (Window ▸ Library, ⇧⌘L / bare ⇧L, the tool rail's
          Library row, and the command palette's "Library" entry all open
          this). The dialog only reports intent — every action that touches
          the live document or the storage seam is wired here (see the
          onLibraryInsert / onLibraryOpenAsDocument / onLibraryPaintWith /
          onLibraryAddToPalette / handleSaveToLibraryCommit callbacks above). */}
      <LibraryDialog
        open={showLibrary}
        sideRequest={librarySideRequest}
        // Library sources: built the first time the Library opens, never before.
        {...(showLibrary ? { sources: defaultSourcesBinding() } : {})}
        onClose={() => setShowLibrary(false)}
        placements={libraryPlacements}
        linkStates={libraryItemStates}
        onReviewUpdates={openLibraryReview}
        onInsert={onLibraryInsert}
        onOpenAsDocument={onLibraryOpenAsDocument}
        onEdit={onLibraryEdit}
        onPaintWith={onLibraryPaintWith}
        onAddToPalette={onLibraryAddToPalette}
        materialInPalette={libraryMaterialInPalette}
        onUseProfile={onLibraryUseProfile}
        onSaveProfileCopy={onLibrarySaveProfileCopy}
      />

      {/* Save to Library name prompt (frame 1d) — the ContextualDock's
          save-to-library verb (dock-anchored) and File ▸ Save to Library…
          (centered, whole document) share this one popover. */}
      {promoteTarget !== null && (
        <SaveToLibraryPopover
          defaultName={promoteTarget.defaultName}
          variant="dock"
          anchorVerb="edit-make-component"
          title={t`Make component`}
          inputLabel={t`Component name`}
          buttonLabel={t`Make component`}
          hint={null}
          onSave={(name) => {
            if (pulseIfHeld()) return
            const target = promoteTarget
            setPromoteTarget(null)
            runLinkedOp((s) => promoteToComponent(s, target.instance, name))
          }}
          onClose={() => setPromoteTarget(null)}
        />
      )}

      {saveToLibraryTarget !== null && (
        <SaveToLibraryPopover
          defaultName={saveToLibraryTarget.defaultName}
          variant={saveToLibraryTarget.kind === 'selection' ? 'dock' : 'modal'}
          anchorVerb="save-to-library"
          title={saveToLibraryTarget.kind === 'profile' ? t`Save profile` : undefined}
          rows={saveToLibraryTarget.kind === 'profile' ? saveToLibraryTarget.rows : undefined}
          hideOriginHint={saveToLibraryTarget.kind === 'profile'}
          replace={saveToLibraryTarget.kind === 'profile' ? saveToLibraryTarget.replace : undefined}
          updateInLibrary={
            libraryUpdateOffer === null || libraryUpdateOffer.linkedCopy
              ? undefined
              : { name: libraryUpdateOffer.itemName, confirm: libraryUpdateOffer.confirm, cannotCompare: libraryUpdateOffer.confirmKind === 'different' }
          }
          updateInLibraryBlocked={libraryUpdateOffer?.linkedCopy === true ? { name: libraryUpdateOffer.itemName, linkedSet: libraryUpdateOffer.linkedSet } : undefined}
          onUpdateInLibrary={libraryUpdateOffer === null || libraryUpdateOffer.linkedCopy ? undefined : () => handleUpdateInLibrary(libraryUpdateOffer)}
          savesToLibrary
          onSave={handleSaveToLibraryCommit}
          onClose={() => setSaveToLibraryTarget(null)}
        />
      )}

      {libraryReviewOpen && (
        <LibraryUpdateReview
          links={libLinks.links}
          itemName={(item) => libLinks.itemRef(item)?.name}
          outcome={libraryOutcome?.outcome ?? null}
          outcomeLinks={libraryOutcome?.links ?? []}
          busy={libraryUpdateBusy}
          onUpdateSelected={(definitions) => void handleLibraryUpdate({ definitions })}
          onUpdateAllNewer={() => void handleLibraryUpdate({ all: true })}
          onClose={() => {
            setLibraryReviewOpen(false)
            setLibraryOutcome(null)
          }}
        />
      )}
    </main>
  )
}
