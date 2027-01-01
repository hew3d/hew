/**
 * The one list of every setting and settings block
 * (docs/design/settings-overhaul.md D1 to D7, table 4.1). Both layouts
 * render from it, so nothing can exist in one and be missing from the other.
 *
 * A *setting* is one value with a control, bound to its store. A *block* is
 * anything that is not a single value; each layout supplies its renderer
 * (`BlockRenderers`), and its named parts are what search finds.
 *
 * Nothing here imports plugin code: a layout's plugins renderer reaches it
 * through `plugins/loaderRoots.ts`, so the plugin UI stays in its own chunk.
 */

import { useLayoutEffect, useMemo, useReducer, useState, type ComponentType } from 'react'
import { i18n, type MessageDescriptor } from '@lingui/core'
import { msg } from '@lingui/core/macro'
import { getLanguageSetting, setLanguageSetting, subscribe as subscribeLanguage, SYSTEM_LANGUAGE, type LanguageSetting } from '../i18n/language'
import { languageOptions } from '../i18n/languageOptions'
import { isTauri } from '../io/fileHost'
import { spaceMousePresent } from '../input/spaceMouseReader'
import { previewBuild, previewFeatures } from '../preview'
import { PREVIEW_SETTINGS } from '../preview/copy'
import { isMac } from '../platform'
import { updaterAvailable } from '../updater/updateIpc'
import { readAutoUpdate, useAutoUpdateSetting } from './autoUpdate'
import { CHECK_SOURCES_HELP, CHECK_SOURCES_LABEL, getCheckSources, setCheckSources, subscribeCheckSources } from './checkSources'
import { getDebugMode, setDebugMode, subscribe as subscribeDebugMode } from './debugMode'
import {
  automaticMark,
  getDecimalMarkSetting,
  setDecimalMarkSetting,
  subscribeDecimalMarkSetting,
  type DecimalMarkSetting,
} from './decimalMark'
import { getCopiesLinked, setCopiesLinked, subscribeCopiesLinked } from './editing'
import { getCheckLibraryUpdates, setCheckLibraryUpdates, subscribeCheckLibraryUpdates } from './libraryUpdates'
import { getLinkedCopyNotices, setLinkedCopyNoticesOn, subscribeLinkedCopyNotices } from './linkedCopyNotices'
import { getThemeSetting, setThemeSetting, subscribe as subscribeTheme, type ThemeSetting } from './theme'
import {
  DEFAULT_FORMAT_FOR_SYSTEM,
  DEFAULT_PRECISION,
  LENGTH_FORMATS_BY_SYSTEM,
  LENGTH_FORMAT_OPTIONS,
  PRECISION_OPTIONS,
  getLengthSystem,
  getLengthUnit,
  getPrecision,
  precisionLabel,
  setLengthUnit,
  setPrecision,
  subscribe as subscribeUnits,
  type LengthFormat,
  type LengthSystem,
  type Precision,
} from './units'
import {
  DEFAULT_ZOOM_WHEEL_STOP,
  ZOOM_WHEEL_LABELS,
  getAnimateViewChanges,
  getMeasurementsPosition,
  getRightButtonPan,
  getShowToolHints,
  getShowToolPointer,
  getSmoothCamera,
  getTrackpadNavigation,
  getZoomWheelStop,
  setAnimateViewChanges,
  setMeasurementsPosition,
  setRightButtonPan,
  setShowToolHints,
  setShowToolPointer,
  setSmoothCamera,
  setTrackpadNavigation,
  setZoomWheelStop,
  subscribeAnimateViewChanges,
  subscribeMeasurementsPosition,
  subscribeRightButtonPan,
  subscribeShowToolHints,
  subscribeShowToolPointer,
  subscribeSmoothCamera,
  subscribeTrackpadNavigation,
  subscribeZoomWheelStop,
  type MeasurementsPosition,
} from './view'
import {
  AXIS_LABELS,
  canReadSpaceMouse,
  getSpaceMouseSettings,
  setSpaceMouseSettings,
  subscribeSpaceMouseSettings,
  type SpaceMouseSettings,
} from './spaceMouse'
import { getShowWelcome, setShowWelcome, subscribeShowWelcome } from './welcomeScreen'

// ---------------------------------------------------------------------------
// Types
// ---------------------------------------------------------------------------

/** Which surface draws: the macOS desktop app's tabs, or everything else. */
export type Layout = 'mac' | 'new'

export function currentLayout(): Layout {
  return isTauri && isMac ? 'mac' : 'new'
}

/** A catalog message, or plain English for the Preview copy. */
export type Text = MessageDescriptor | string

export type PageId =
  | 'general'
  | 'units'
  | 'view'
  | 'editing'
  | 'shortcuts'
  | 'spacemouse'
  | 'appearance'
  | 'library'
  | 'plugins'
  | 'server'
  | 'advanced'
  | 'about'

export type SectionId = 'updates' | 'preview-features'

export interface PageDef {
  id: PageId
  label: Text
  layouts: readonly Layout[]
}

export interface SectionDef {
  id: SectionId
  label: Text
}

export type BlockId =
  | 'update-check'
  | 'units-preview'
  | 'shortcuts'
  | 'spacemouse-missing'
  | 'spacemouse-axes'
  | 'spacemouse-buttons'
  | 'library-folder'
  | 'library-sources'
  | 'plugins'
  | 'server'
  | 'diagnostic-log'
  | 'preview-features'
  | 'about'

/** The blocks only the new layout lists. */
export type NewOnlyBlockId = 'update-check' | 'about'

/** A layout's block renderers: one for every block it shows, so a new block
 *  fails the type check until it is drawn. */
export type BlockRenderers<L extends Layout, P extends object = object> = Record<
  L extends 'mac' ? Exclude<BlockId, NewOnlyBlockId> : BlockId,
  ComponentType<P>
>

export type SettingId =
  | 'language'
  | 'show-welcome'
  | 'auto-update'
  | 'units-system'
  | 'units-format'
  | 'units-decimal-mark'
  | 'units-precision'
  | 'view-zoom-speed'
  | 'view-smooth-camera'
  | 'view-animate-views'
  | 'view-right-button-pan'
  | 'view-trackpad-navigation'
  | 'view-tool-hints'
  | 'view-tool-pointer'
  | 'view-measurements-position'
  | 'editing-copies-linked'
  | 'editing-linked-notices'
  | 'spacemouse-lock-horizon'
  | 'spacemouse-show-pivot'
  | 'spacemouse-show-crosshair'
  | 'theme'
  | 'library-check-updates'
  | 'library-check-sources'
  | 'debug-mode'

export type SettingValue = string | number | boolean

export interface SettingOption<V extends SettingValue = SettingValue> {
  value: V
  /** Resolved in the current language. */
  label: string
}

export interface SettingBinding<V extends SettingValue = SettingValue> {
  /** The value and its setter, redrawing the caller when the value or the
   *  offered options change. A hook: call it once per component. */
  useValue(): { value: V; write(next: V): void }
  /** The plain store, absent where only a hook exists (automatic updates). */
  read?(): V
  write?(next: V): void
  subscribe?(onChange: () => void): () => void
}

interface ItemBase {
  page: PageId
  section?: SectionId
  /** Position within the page. */
  order: number
  label: Text
  description?: Text
  layouts: readonly Layout[]
  /** Whether this item exists here. A promise where the answer is read
   *  asynchronously; the item is not shown until it resolves (D5). */
  available(): boolean | Promise<boolean>
  /** Given where the answer of `available` can change while showing. */
  subscribeAvailable?(onChange: () => void): () => void
}

export interface SettingEntry<V extends SettingValue = SettingValue> extends ItemBase {
  kind: 'setting'
  id: SettingId
  control: 'switch' | 'dropdown' | 'slider' | 'radio'
  /** The options offered right now; empty for a switch. A slider's are its
   *  stops, in order. */
  options(): readonly SettingOption<V>[]
  /** The fixed default, which gives the setting its reset button; absent
   *  where there is none (D24). */
  defaultValue?(): V
  binding: SettingBinding<V>
}

export interface BlockPart {
  id: string
  label: Text
}

export interface SettingsBlock extends ItemBase {
  kind: 'block'
  id: BlockId
  /** The named parts search can find, as shown here and now. */
  parts(): readonly BlockPart[]
}

export type SettingsItem = SettingEntry | SettingsBlock

export const isSettingEntry = (item: SettingsItem): item is SettingEntry => item.kind === 'setting'

/** The DOM id of an entry's control, in both layouts. */
export const settingDomId = (id: SettingId | BlockId): string => `settings-${id}`

/** `text` as plain words in the current language: what search matches. */
export function resolveText(text: Text): string {
  return typeof text === 'string' ? text : i18n._(text).replace(/<\/?\d+>/g, '')
}

// ---------------------------------------------------------------------------
// Pages and sections
// ---------------------------------------------------------------------------

const BOTH: readonly Layout[] = ['mac', 'new']
const NEW: readonly Layout[] = ['new']

/** The pages, in order (D11). */
export const PAGES: readonly PageDef[] = [
  { id: 'general', label: msg`General`, layouts: BOTH },
  { id: 'units', label: msg`Units`, layouts: BOTH },
  { id: 'view', label: msg`View`, layouts: BOTH },
  { id: 'editing', label: msg`Editing`, layouts: BOTH },
  { id: 'shortcuts', label: msg`Keyboard shortcuts`, layouts: BOTH },
  { id: 'spacemouse', label: msg`3D Mouse`, layouts: BOTH },
  { id: 'appearance', label: msg`Appearance`, layouts: BOTH },
  { id: 'library', label: msg`Library`, layouts: BOTH },
  { id: 'plugins', label: msg`Plugins`, layouts: BOTH },
  { id: 'server', label: msg`Server`, layouts: BOTH },
  { id: 'advanced', label: msg`Advanced`, layouts: BOTH },
  { id: 'about', label: msg`About Hew`, layouts: NEW },
]

export const SECTIONS: readonly SectionDef[] = [
  { id: 'updates', label: msg`Updates` },
  { id: 'preview-features', label: PREVIEW_SETTINGS.section },
]

// ---------------------------------------------------------------------------
// Bindings
// ---------------------------------------------------------------------------

function storeBinding<V extends SettingValue>(
  read: () => V,
  write: (next: V) => void,
  subscribe: (onChange: () => void) => () => void,
): SettingBinding<V> {
  function useValue() {
    const [, redraw] = useReducer((n: number) => n + 1, 0)
    useLayoutEffect(() => {
      const stop = subscribe(redraw)
      // A change between the render and the subscription.
      redraw()
      return () => void stop()
    }, [])
    return { value: read(), write }
  }
  return { useValue, read, write, subscribe }
}

/** Both subscriptions as one. */
const either =
  (...subscriptions: ((onChange: () => void) => () => unknown)[]) =>
  (onChange: () => void): (() => void) => {
    const stops = subscriptions.map((s) => s(onChange))
    return () => stops.forEach((stop) => stop())
  }

// ---------------------------------------------------------------------------
// Entry builders
// ---------------------------------------------------------------------------

const always = (): boolean => true
const none = (): readonly never[] => []

type Placed = Omit<ItemBase, 'available' | 'layouts'> & Partial<Pick<ItemBase, 'available' | 'layouts' | 'subscribeAvailable'>>

function setting<V extends SettingValue>(
  entry: Placed & Pick<SettingEntry<V>, 'id' | 'control' | 'defaultValue' | 'binding'> & Partial<Pick<SettingEntry<V>, 'options'>>,
): SettingEntry {
  // The list is read through the widened type: a layout only ever hands an
  // entry back the values that entry offered.
  return { kind: 'setting', layouts: BOTH, available: always, options: none, ...entry } as unknown as SettingEntry
}

function toggle(
  entry: Placed & { id: SettingId; defaultValue?: boolean; binding: SettingBinding<boolean> },
): SettingEntry {
  const { defaultValue, ...rest } = entry
  return setting<boolean>({
    ...rest,
    control: 'switch',
    defaultValue: defaultValue === undefined ? undefined : () => defaultValue,
  })
}

function block(entry: Placed & Pick<SettingsBlock, 'id'> & Partial<Pick<SettingsBlock, 'parts'>>): SettingsBlock {
  return { kind: 'block', layouts: BOTH, available: always, parts: none, ...entry }
}

const part = (id: string, label: Text): BlockPart => ({ id, label })

/** One of the 3D mouse's on/off settings, which share a store. */
function spaceMouseFlag(key: 'lockHorizon' | 'showPivot' | 'showCrosshair'): SettingBinding<boolean> {
  return storeBinding(
    () => getSpaceMouseSettings()[key],
    (next) => setSpaceMouseSettings({ ...getSpaceMouseSettings(), [key]: next } as SpaceMouseSettings),
    subscribeSpaceMouseSettings,
  )
}

// ---------------------------------------------------------------------------
// The list
// ---------------------------------------------------------------------------

const languageChoices = () =>
  // Offers the pseudo-locale only while Debug Mode is on.
  languageOptions({ systemLabel: i18n._(msg`System default`), debugMode: getDebugMode() })

const THEMES: readonly { value: ThemeSetting; label: MessageDescriptor }[] = [
  { value: 'light', label: msg`Light` },
  { value: 'dark', label: msg`Dark` },
  { value: 'auto', label: msg`Use system setting` },
]

const SYSTEMS: readonly { value: LengthSystem; label: MessageDescriptor }[] = [
  { value: 'metric', label: msg`Metric` },
  { value: 'imperial', label: msg`Imperial` },
]

const POSITIONS: readonly { value: MeasurementsPosition; label: MessageDescriptor }[] = [
  { value: 'top-right', label: msg`Top right` },
  { value: 'bottom-right', label: msg`Bottom right` },
]

/** Automatic names the mark it would give for Hew's language. */
const decimalMarkChoices = (): SettingOption<DecimalMarkSetting>[] => {
  const decimalMarkName = i18n._(automaticMark() === ',' ? msg`Comma` : msg`Period`)
  return [
    { value: 'auto', label: i18n._(msg`Automatic (${decimalMarkName})`) },
    { value: 'period', label: i18n._(msg`Period`) },
    { value: 'comma', label: i18n._(msg`Comma`) },
  ]
}

const resolved = <V extends SettingValue>(list: readonly { value: V; label: MessageDescriptor }[]) => (): SettingOption<V>[] =>
  list.map((o) => ({ value: o.value, label: i18n._(o.label) }))

/** Every setting and block, page by page in the order each page shows them. */
export const SETTINGS_ITEMS: readonly SettingsItem[] = [
  // General
  setting<LanguageSetting>({
    id: 'language',
    page: 'general',
    order: 10,
    label: msg`Language`,
    description: msg`System default follows your OS language, when Hew is available in it.`,
    control: 'dropdown',
    options: languageChoices,
    defaultValue: () => SYSTEM_LANGUAGE,
    binding: storeBinding<LanguageSetting>(
      () => {
        const chosen = getLanguageSetting()
        return languageChoices().some((o) => o.value === chosen) ? chosen : SYSTEM_LANGUAGE
      },
      setLanguageSetting,
      either(subscribeLanguage, subscribeDebugMode),
    ),
  }),
  toggle({
    id: 'show-welcome',
    page: 'general',
    order: 20,
    label: msg`Show the welcome screen at startup`,
    description: msg`The welcome screen appears when Hew starts without a file.`,
    defaultValue: true,
    binding: storeBinding(getShowWelcome, setShowWelcome, subscribeShowWelcome),
  }),
  toggle({
    id: 'auto-update',
    page: 'general',
    section: 'updates',
    order: 30,
    label: msg`Automatically download and install updates`,
    description: msg`When a new version is out, Hew downloads it on its own and then asks before restarting. A version you skipped is never installed.`,
    // The shell holds it; only a copy that can install by itself has it.
    available: async () => (await updaterAvailable()) && (await readAutoUpdate()).supported,
    binding: {
      useValue: function useAutoUpdate() {
        const { enabled, setEnabled } = useAutoUpdateSetting()
        return { value: enabled, write: setEnabled }
      },
    },
  }),
  block({
    id: 'update-check',
    page: 'general',
    section: 'updates',
    order: 40,
    label: msg`Version`,
    layouts: NEW,
    available: () => updaterAvailable(),
    parts: () => [part('check', msg`Check for updates`)],
  }),

  // Units
  block({
    id: 'units-preview',
    page: 'units',
    order: 10,
    label: msg`How lengths read`,
  }),
  setting<LengthSystem>({
    id: 'units-system',
    page: 'units',
    order: 20,
    label: msg`Measurement system`,
    description: msg`Model geometry is always stored in meters internally.`,
    control: 'dropdown',
    options: resolved(SYSTEMS),
    binding: storeBinding<LengthSystem>(
      getLengthSystem,
      (next) => {
        // Choosing the current system again keeps the chosen format.
        if (next !== getLengthSystem()) setLengthUnit(DEFAULT_FORMAT_FOR_SYSTEM[next])
      },
      subscribeUnits,
    ),
  }),
  setting<LengthFormat>({
    id: 'units-format',
    page: 'units',
    order: 30,
    label: msg`Length format`,
    description: msg`How lengths are displayed — e.g. the Move tool's live measurement.`,
    control: 'dropdown',
    options: () =>
      LENGTH_FORMATS_BY_SYSTEM[getLengthSystem()].map((value) => {
        const option = LENGTH_FORMAT_OPTIONS.find((o) => o.value === value)
        return { value, label: option === undefined ? value : i18n._(option.label) }
      }),
    binding: storeBinding(getLengthUnit, setLengthUnit, subscribeUnits),
  }),
  setting<DecimalMarkSetting>({
    id: 'units-decimal-mark',
    page: 'units',
    order: 35,
    label: msg`Decimal mark`,
    description: msg`The mark before a number's decimals: 2.5 m or 2,5 m. With a comma, type lists with a semicolon, like 3;4.`,
    control: 'dropdown',
    options: decimalMarkChoices,
    defaultValue: () => 'auto',
    // Automatic's label follows the language.
    binding: storeBinding<DecimalMarkSetting>(
      getDecimalMarkSetting,
      setDecimalMarkSetting,
      either(subscribeDecimalMarkSetting, subscribeLanguage),
    ),
  }),
  setting<Precision>({
    id: 'units-precision',
    page: 'units',
    order: 40,
    label: msg`Precision`,
    description: msg`Precision sets how far readouts are rounded: a number of decimals, or a fraction of an inch. A rounded readout is marked with ~, and Exact shows every digit a length needs. Each format remembers its own choice.`,
    control: 'dropdown',
    options: () => {
      const format = getLengthUnit()
      return PRECISION_OPTIONS[format].map((value) => ({ value, label: precisionLabel(format, value) }))
    },
    defaultValue: () => DEFAULT_PRECISION[getLengthUnit()],
    // The units subscription calls on a precision change too.
    binding: storeBinding<Precision>(() => getPrecision(), (next) => setPrecision(next), subscribeUnits),
  }),

  // View
  setting<number>({
    id: 'view-zoom-speed',
    page: 'view',
    order: 10,
    label: msg`Zoom wheel speed`,
    description: msg`How far one turn of the mouse wheel moves the camera. The middle stop is the usual speed.`,
    control: 'slider',
    options: () => ZOOM_WHEEL_LABELS.map((label, value) => ({ value, label: i18n._(label) })),
    defaultValue: () => DEFAULT_ZOOM_WHEEL_STOP,
    binding: storeBinding(getZoomWheelStop, setZoomWheelStop, subscribeZoomWheelStop),
  }),
  toggle({
    id: 'view-smooth-camera',
    page: 'view',
    order: 20,
    label: msg`Coast after a drag`,
    description: msg`Orbit and pan glide to a stop when you let go.`,
    defaultValue: false,
    binding: storeBinding(getSmoothCamera, setSmoothCamera, subscribeSmoothCamera),
  }),
  toggle({
    id: 'view-animate-views',
    page: 'view',
    order: 22,
    label: msg`Animate view changes`,
    description: msg`The view die, Home and Scenes turn into place.`,
    defaultValue: true,
    binding: storeBinding(getAnimateViewChanges, setAnimateViewChanges, subscribeAnimateViewChanges),
  }),
  toggle({
    id: 'view-right-button-pan',
    page: 'view',
    order: 25,
    label: msg`Pan with the right mouse button`,
    description: msg`Off, holding the right button flies. On, right-drag pans (Shift orbits) and Fly starts from Camera › Fly.`,
    defaultValue: false,
    binding: storeBinding(getRightButtonPan, setRightButtonPan, subscribeRightButtonPan),
  }),
  toggle({
    id: 'view-trackpad-navigation',
    page: 'view',
    order: 27,
    label: msg`Trackpad navigation`,
    description: msg`Two-finger scroll orbits and Shift plus scroll pans. A mouse wheel orbits too.`,
    defaultValue: false,
    binding: storeBinding(getTrackpadNavigation, setTrackpadNavigation, subscribeTrackpadNavigation),
  }),
  toggle({
    id: 'view-tool-hints',
    page: 'view',
    order: 30,
    label: msg`Show tool hints`,
    description: msg`Hints are the small labels that follow the pointer, like Endpoint or On Edge.`,
    defaultValue: true,
    binding: storeBinding(getShowToolHints, setShowToolHints, subscribeShowToolHints),
  }),
  toggle({
    id: 'view-tool-pointer',
    page: 'view',
    order: 40,
    label: msg`Show tool pointer`,
    description: msg`The tool pointer is the cursor shaped like your current tool; off, you get the plain arrow.`,
    defaultValue: true,
    binding: storeBinding(getShowToolPointer, setShowToolPointer, subscribeShowToolPointer),
  }),
  setting<MeasurementsPosition>({
    id: 'view-measurements-position',
    page: 'view',
    order: 50,
    label: msg`Measurements box position`,
    description: msg`Where the box that shows the number you are typing sits. The fly speed readout moves with it.`,
    control: 'radio',
    options: resolved(POSITIONS),
    defaultValue: () => 'bottom-right',
    binding: storeBinding(getMeasurementsPosition, setMeasurementsPosition, subscribeMeasurementsPosition),
  }),

  // Editing
  toggle({
    id: 'editing-copies-linked',
    page: 'editing',
    order: 10,
    label: msg`Copies are linked`,
    description: msg`Turn this off to make copies independent; you can still choose a linked copy each time.`,
    defaultValue: true,
    binding: storeBinding(getCopiesLinked, setCopiesLinked, subscribeCopiesLinked),
  }),
  toggle({
    id: 'editing-linked-notices',
    page: 'editing',
    order: 20,
    label: msg`Tell me when a change reaches linked copies`,
    defaultValue: true,
    binding: storeBinding(() => getLinkedCopyNotices().on, setLinkedCopyNoticesOn, subscribeLinkedCopyNotices),
  }),

  // Keyboard shortcuts
  block({ id: 'shortcuts', page: 'shortcuts', order: 10, label: msg`Keyboard shortcuts` }),

  // 3D Mouse: only where the desktop shell reads the device.
  // A notice at the top of the page, there only while no device is found.
  block({
    id: 'spacemouse-missing',
    page: 'spacemouse',
    order: 5,
    label: msg`No 3D mouse found`,
    available: () => canReadSpaceMouse() && spaceMousePresent().then((found) => !found),
    // Asked again while Settings shows: a device plugged in meanwhile is found.
    subscribeAvailable: (onChange) => {
      if (!canReadSpaceMouse()) return () => {}
      const timer = setInterval(onChange, 2000)
      return () => clearInterval(timer)
    },
  }),
  toggle({
    id: 'spacemouse-lock-horizon',
    page: 'spacemouse',
    order: 10,
    label: msg`Lock horizon`,
    description: msg`The view stays level: a twist turns it about the vertical, and a tilt stops short of straight up and straight down.`,
    defaultValue: true,
    available: canReadSpaceMouse,
    binding: spaceMouseFlag('lockHorizon'),
  }),
  toggle({
    id: 'spacemouse-show-pivot',
    page: 'spacemouse',
    order: 20,
    label: msg`Show pivot`,
    description: msg`A ball marks the point the view turns about while the view moves.`,
    defaultValue: true,
    available: canReadSpaceMouse,
    binding: spaceMouseFlag('showPivot'),
  }),
  toggle({
    id: 'spacemouse-show-crosshair',
    page: 'spacemouse',
    order: 30,
    label: msg`Show crosshair`,
    description: msg`A crosshair marks the middle of the view while the view moves.`,
    defaultValue: true,
    available: canReadSpaceMouse,
    binding: spaceMouseFlag('showCrosshair'),
  }),
  block({
    id: 'spacemouse-axes',
    page: 'spacemouse',
    order: 40,
    label: msg`Axes`,
    available: canReadSpaceMouse,
    parts: () => AXIS_LABELS.map((label, i) => part(`axis-${i}`, label)),
  }),
  block({
    id: 'spacemouse-buttons',
    page: 'spacemouse',
    order: 50,
    label: msg`Buttons`,
    available: canReadSpaceMouse,
    parts: () => [part('add', msg`Add a button`)],
  }),

  // Appearance
  setting<ThemeSetting>({
    id: 'theme',
    page: 'appearance',
    order: 10,
    label: msg`App theme`,
    description: msg`“Use system setting” follows your OS's light or dark appearance.`,
    control: 'dropdown',
    options: resolved(THEMES),
    defaultValue: () => 'auto',
    binding: storeBinding(getThemeSetting, setThemeSetting, subscribeTheme),
  }),

  // Library
  block({
    id: 'library-folder',
    page: 'library',
    order: 10,
    label: msg`Library folder`,
    parts: () => [
      part('folder', msg`Library folder`),
      part('change', msg`Change…`),
      ...(isTauri ? [] : [part('use-browser-storage', msg`Use browser storage`)]),
    ],
  }),
  toggle({
    id: 'library-check-updates',
    page: 'library',
    order: 20,
    label: msg`Check the Library for newer parts`,
    description: msg`When a part you inserted from the Library has a newer version there, Hew says so under the menu bar. It never changes anything until you choose to update. With this off, Hew stops checking by itself and never shows that note, but it still checks when you open the Components panel or the Library, or save a part to the Library.`,
    defaultValue: true,
    binding: storeBinding(getCheckLibraryUpdates, setCheckLibraryUpdates, subscribeCheckLibraryUpdates),
  }),
  toggle({
    id: 'library-check-sources',
    page: 'library',
    order: 30,
    label: CHECK_SOURCES_LABEL,
    description: CHECK_SOURCES_HELP,
    defaultValue: true,
    binding: storeBinding(getCheckSources, setCheckSources, subscribeCheckSources),
  }),
  block({
    id: 'library-sources',
    page: 'library',
    order: 40,
    label: msg`Sources`,
    description: msg`Sources are published collections of Library items. Add, browse, and remove them in the Library.`,
  }),

  // Plugins (the whole page is one block; D12)
  block({
    id: 'plugins',
    page: 'plugins',
    order: 10,
    label: msg`Plugins`,
    // Developer mode is the desktop shell's own control.
    parts: () => [part('manage', msg`Manage plugins…`), ...(isTauri ? [part('developer-mode', msg`Developer mode`)] : [])],
  }),

  // Server
  block({
    id: 'server',
    page: 'server',
    order: 10,
    label: msg`Server`,
    // A getter: the web build has a note here and nothing to set.
    get description() {
      return isTauri
        ? msg`Where the desktop uploads and where the QR code points your phone. A self-hosted server must serve the Hew web app with the relay under /relay/ (see the self-hosting guide).`
        : msg`In the browser, Hew talks to the server it was loaded from — there is nothing to configure here.`
    },
    parts: () => [
      part('server', msg`Server`),
      ...(isTauri
        ? [part('address', msg`Address`), part('upload-key', msg`Upload key`), part('test-connection', msg`Test connection`)]
        : []),
    ],
  }),

  // Advanced
  toggle({
    id: 'debug-mode',
    page: 'advanced',
    order: 10,
    label: msg`Debug mode`,
    // The Debug tab's note, its bold words as tags (see SettingText).
    description: msg`Debug Mode enables the rolling diagnostic log <0>file</0>, low-level input recording, and kernel <1>torture mode</1> (extra validation and a re-tessellation self-check after every op — slower, but surfaces flakes at the exact op).`,
    defaultValue: false,
    binding: storeBinding(getDebugMode, setDebugMode, subscribeDebugMode),
  }),
  block({
    id: 'diagnostic-log',
    page: 'advanced',
    order: 20,
    label: msg`Diagnostic log`,
    parts: () => (isTauri ? [] : [part('download', msg`Download Diagnostic Log…`)]),
  }),
  block({
    id: 'preview-features',
    page: 'advanced',
    section: 'preview-features',
    order: 30,
    label: PREVIEW_SETTINGS.section,
    description: PREVIEW_SETTINGS.intro,
    // The build alone gates it (D14), not the pane wall.
    available: () => previewBuild,
    parts: () => [
      ...previewFeatures().map((f) => part(f.id, f.name)),
      ...(previewBuild ? [part('loft-use-up', PREVIEW_SETTINGS.loftUseUp.label)] : []),
    ],
  }),

  // About
  block({
    id: 'about',
    page: 'about',
    order: 10,
    label: msg`About Hew`,
    layouts: NEW,
    parts: () => [
      part('help', msg`Hew Help`),
      part('release-notes', msg`Release notes`),
      part('website', msg`Website`),
      part('report-bug', msg`Report Bug`),
      part('sent-reports', msg`Sent Reports`),
    ],
  }),
]

// ---------------------------------------------------------------------------
// What a layout shows
// ---------------------------------------------------------------------------

const itemsFor = (layout: Layout): readonly SettingsItem[] => SETTINGS_ITEMS.filter((i) => i.layouts.includes(layout))

/** A failed read (a refused shell command) means the item is not offered. */
function availability(item: SettingsItem): boolean | Promise<boolean> {
  const answer = item.available()
  return typeof answer === 'boolean' ? answer : answer.catch(() => false)
}

/** The items `layout` shows on this platform, once every answer is in. */
export async function resolveAvailableItems(layout: Layout): Promise<SettingsItem[]> {
  const items = itemsFor(layout)
  const answers = await Promise.all(items.map(availability))
  return items.filter((_, i) => answers[i])
}

/** The items `layout` shows on this platform. One whose availability is read
 *  asynchronously joins when the answer arrives. A row drawn with
 *  `useValue` should be keyed by its entry's id. */
export function useAvailableItems(layout: Layout): readonly SettingsItem[] {
  const [known, setKnown] = useState<ReadonlyMap<string, boolean>>(new Map())
  // A layout effect: what is known at once is on screen in the first paint.
  useLayoutEffect(() => {
    let cancelled = false
    const record = (id: string, answer: boolean): void => {
      if (cancelled) return
      setKnown((prev) => (prev.get(id) === answer ? prev : new Map(prev).set(id, answer)))
    }
    const ask = (item: SettingsItem): void => {
      const answer = availability(item)
      if (typeof answer === 'boolean') record(item.id, answer)
      else void answer.then((a) => record(item.id, a))
    }
    const stops = itemsFor(layout).flatMap((item) => {
      ask(item)
      return item.subscribeAvailable === undefined ? [] : [item.subscribeAvailable(() => ask(item))]
    })
    return () => {
      cancelled = true
      stops.forEach((stop) => stop())
    }
  }, [layout])
  return useMemo(() => itemsFor(layout).filter((i) => known.get(i.id) === true), [layout, known])
}

/** The pages of `layout` that have something among `items`, in order (D11). */
export function pagesWithItems(items: readonly SettingsItem[], layout: Layout): PageDef[] {
  return PAGES.filter((p) => p.layouts.includes(layout) && items.some((i) => i.page === p.id && i.layouts.includes(layout)))
}

/** `items` of one page, in order, grouped by section (none first). */
export function sectionsOfPage(
  items: readonly SettingsItem[],
  page: PageId,
): { section: SectionDef | undefined; items: SettingsItem[] }[] {
  const groups: { section: SectionDef | undefined; items: SettingsItem[] }[] = []
  for (const item of items.filter((i) => i.page === page).sort((a, b) => a.order - b.order)) {
    const last = groups[groups.length - 1]
    if (last !== undefined && last.section?.id === item.section) last.items.push(item)
    else groups.push({ section: SECTIONS.find((s) => s.id === item.section), items: [item] })
  }
  return groups
}
