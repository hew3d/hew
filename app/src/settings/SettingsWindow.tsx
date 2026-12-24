/**
 * SettingsWindow — standalone shell rendered in the separate Settings webview
 * window (Tauri) when the URL hash is `#settings` (see main.tsx).
 *
 * macOS-HIG preferences layout (kept identical on Windows/Linux — the style
 * is neutral enough everywhere): a top toolbar-style tab strip with one tab
 * per pane (icon above a short label, centered horizontally, active tab in a
 * subtle rounded-rect highlight like macOS toolbar tabs), and the selected
 * pane below in the classic right-aligned-labels form grid (SettingsForm.tsx).
 * No OK/Cancel — every control applies instantly via its settings singleton.
 *
 * All colors come from theme tokens (app/src/theme/tokens.css) so both light
 * and dark themes render correctly; icons are inline monochrome stroke SVGs
 * on `currentColor` (same hand-drawn stroke style as TitleBar.tsx's glyphs).
 */

import { Suspense, useState, type CSSProperties, type ReactElement } from 'react'
import { msg, t } from '@lingui/core/macro'
import type { MessageDescriptor } from '@lingui/core'
import { useLingui } from '@lingui/react/macro'
import { UnitsPane } from './UnitsPane'
import { ViewPane } from './ViewPane'
import { EditingPane } from './EditingPane'
import { ControlsPane } from './ControlsPane'
import { ThemePane } from './ThemePane'
import { LanguagePane } from './LanguagePane'
import { DebugPane } from './DebugPane'
import { FoldersPane } from './FoldersPane'
import { AdvancedPane } from './AdvancedPane'
import { paneAllowed, previewBuild } from '../preview'
import { usePluginsSwitch } from '../preview/usePluginsSwitch'
import { PluginsSettings } from '../preview/loaderRoots'
import { PREVIEW_SETTINGS } from '../preview/copy'
import { PreviewPane } from '../preview/PreviewPane'
import { useTextFieldMenuActions } from '../clipboard/useTextFieldMenuActions'

type Category =
  | 'units'
  | 'view'
  | 'controls'
  | 'editing'
  | 'theme'
  | 'language'
  | 'folders'
  | 'advanced'
  | 'debug'
  | 'preview'
  | 'plugins'

const iconProps = {
  width: 22,
  height: 22,
  viewBox: '0 0 24 24',
  fill: 'none',
  stroke: 'currentColor',
  strokeWidth: 1.5,
  strokeLinecap: 'round',
  strokeLinejoin: 'round',
  'aria-hidden': true,
  // The tab is a column flex box: without this a strip squeezed for height
  // (a horizontal scrollbar in a narrow window) crushes the icon first.
  style: { flexShrink: 0 },
} as const

/** Ruler — Units. */
function UnitsIcon() {
  return (
    <svg {...iconProps}>
      <rect x="2.5" y="8.5" width="19" height="7" rx="1.5" />
      <path d="M6.3 8.5v3.2M10.1 8.5v4.6M13.9 8.5v3.2M17.7 8.5v4.6" />
    </svg>
  )
}

/** Keyboard — Controls (keyboard shortcuts, and later the mouse). */
function ControlsIcon() {
  return (
    <svg {...iconProps}>
      <rect x="2.5" y="6.5" width="19" height="11" rx="1.8" />
      <path d="M6 10h.01M9 10h.01M12 10h.01M15 10h.01M18 10h.01M7.5 14h9" />
    </svg>
  )
}

/** Eye — View. */
function ViewIcon() {
  return (
    <svg {...iconProps}>
      <path d="M2.5 12S6 5.5 12 5.5 21.5 12 21.5 12 18 18.5 12 18.5 2.5 12 2.5 12z" />
      <circle cx="12" cy="12" r="3" />
    </svg>
  )
}

/** Two overlapping squares (a copy) — Editing. */
function EditingIcon() {
  return (
    <svg {...iconProps}>
      <rect x="3.5" y="3.5" width="12" height="12" rx="1.5" />
      <path d="M8.5 20.5h10a2 2 0 0 0 2-2v-10" />
    </svg>
  )
}

/** Half-filled circle (appearance) — Theme. */
function ThemeIcon() {
  return (
    <svg {...iconProps}>
      <circle cx="12" cy="12" r="8.5" />
      <path d="M12 3.5a8.5 8.5 0 0 1 0 17z" fill="currentColor" stroke="none" />
    </svg>
  )
}

/** Bug — Debug. */
function DebugIcon() {
  return (
    <svg {...iconProps}>
      <path d="M9.5 8.5a2.5 2.5 0 0 1 5 0" />
      <ellipse cx="12" cy="13.5" rx="4" ry="5" />
      <path d="M8 12H4.5M8 15.5l-3 1.8M16 12h3.5M16 15.5l3 1.8M9.9 8 7.8 5.6M14.1 8l2.1-2.4" />
    </svg>
  )
}

/** Globe — Language. */
function LanguageIcon() {
  return (
    <svg {...iconProps}>
      <circle cx="12" cy="12" r="8.5" />
      <path d="M3.5 12h17M12 3.5c2.6 2.6 2.6 14.4 0 17M12 3.5c-2.6 2.6-2.6 14.4 0 17" />
    </svg>
  )
}

/** Folder — Folders. */
function FoldersIcon() {
  return (
    <svg {...iconProps}>
      <path d="M3 7.5a1.5 1.5 0 0 1 1.5-1.5h4.4l1.8 2h8.8a1.5 1.5 0 0 1 1.5 1.5v7a1.5 1.5 0 0 1-1.5 1.5h-15A1.5 1.5 0 0 1 3 16.5z" />
    </svg>
  )
}

/** Sliders — Advanced. */
function AdvancedIcon() {
  return (
    <svg {...iconProps}>
      <path d="M4 7.5h16M4 12h16M4 16.5h16" />
      <circle cx="9" cy="7.5" r="1.8" fill="var(--surface-bar, #202020)" />
      <circle cx="15" cy="12" r="1.8" fill="var(--surface-bar, #202020)" />
      <circle cx="8" cy="16.5" r="1.8" fill="var(--surface-bar, #202020)" />
    </svg>
  )
}

/** Flask — Preview (unfinished features). */
function PreviewIcon() {
  return (
    <svg {...iconProps}>
      <path d="M9.5 3.5h5M10.5 3.5v6L5 19a1.5 1.5 0 0 0 1.3 2.2h11.4A1.5 1.5 0 0 0 19 19l-5.5-9.5v-6" />
      <path d="M7.5 15h9" />
    </svg>
  )
}

/** Puzzle piece — Plugins (a Preview feature, so English only). */
function PluginsIcon() {
  return (
    <svg {...iconProps} data-plugins-tab-icon="">
      <path d="M9.5 4.5a2 2 0 0 1 4 0V6h3.5v3.5h1.5a2 2 0 0 1 0 4H17V17h-3.5v-1.5a2 2 0 0 0-4 0V17H6v-3.5H4.5a2 2 0 0 1 0-4H6V6h3.5z" />
    </svg>
  )
}

/** A tab's label: a catalog message, or plain English for the Preview tab. */
const TABS: { id: Category; label: MessageDescriptor | string; icon: ReactElement }[] = [
  { id: 'units', label: msg`Units`, icon: <UnitsIcon /> },
  { id: 'view', label: msg`View`, icon: <ViewIcon /> },
  { id: 'controls', label: msg`Controls`, icon: <ControlsIcon /> },
  { id: 'editing', label: msg`Editing`, icon: <EditingIcon /> },
  { id: 'theme', label: msg`Theme`, icon: <ThemeIcon /> },
  { id: 'language', label: msg`Language`, icon: <LanguageIcon /> },
  { id: 'folders', label: msg`Folders`, icon: <FoldersIcon /> },
  // Shown only while the Plugins preview switch is on (filtered at render).
  ...(previewBuild ? [{ id: 'plugins' as const, label: msg`Plugins`, icon: <PluginsIcon /> }] : []),
  { id: 'advanced', label: msg`Advanced`, icon: <AdvancedIcon /> },
  { id: 'debug', label: msg`Debug`, icon: <DebugIcon /> },
  // Preview builds only, and English only (src/preview).
  ...(previewBuild ? [{ id: 'preview' as const, label: PREVIEW_SETTINGS.heading, icon: <PreviewIcon /> }] : []),
]

const tabStyle: CSSProperties = {
  display: 'flex',
  flexDirection: 'column',
  alignItems: 'center',
  gap: '3px',
  minWidth: '64px',
  padding: '6px 10px 5px',
  border: 'none',
  borderRadius: 'var(--radius-control, 7px)',
  background: 'transparent',
  color: 'var(--text-tertiary, #bbb)',
  fontFamily: 'inherit',
  fontSize: '11px',
  lineHeight: 1.2,
  cursor: 'pointer',
}

const activeTabStyle: CSSProperties = {
  ...tabStyle,
  background: 'var(--accent-tint-15, rgba(91, 140, 255, 0.15))',
  color: 'var(--accent-text-on-tint, #bcd2ff)',
}

export function SettingsWindow({ onManagePlugins }: {
  /** Given where Settings is drawn inside a document window (the web modal):
   *  closes it and opens the Library on Plugins. */
  onManagePlugins?: () => void
} = {}) {
  const { t, i18n } = useLingui()
  const [active, setActive] = useState<Category>('units')
  useTextFieldMenuActions()
  usePluginsSwitch() // redraws when the switch changes
  const tabs = TABS.filter((tab) => tab.id !== 'plugins' || paneAllowed('plugins'))
  // The open pane's tab can go while it shows: the switch is on Preview.
  const shown: Category = tabs.some((tab) => tab.id === active) ? active : 'preview'

  return (
    <div
      style={{
        display: 'flex',
        flexDirection: 'column',
        // 100% (not 100vh): the dedicated settings window fills the viewport
        // through the html/body/#root height chain anyway, and the web build
        // embeds this same component inside a fixed-height modal box — a
        // viewport unit there overflows the clipped box and the tab panel's
        // scrollbar can never engage.
        height: '100%',
        background: 'var(--surface-window, #1a1a1a)',
        color: 'var(--text-secondary, #ddd)',
        fontFamily: 'var(--font-family-ui, system-ui, sans-serif)',
        fontSize: '13px',
        boxSizing: 'border-box',
        userSelect: 'none',
      }}
    >
      {/* Toolbar-style tab strip (icon above label, centered). */}
      <div
        role="tablist"
        aria-label={t`Settings`}
        style={{
          display: 'flex',
          // `safe`: a strip wider than its window (the Preview tab makes ten)
          // scrolls from the left instead of clipping both ends.
          justifyContent: 'safe center',
          overflowX: 'auto',
          gap: '2px',
          padding: '7px 12px',
          background: 'var(--surface-bar, #202020)',
          borderBottom: '1px solid var(--border-hairline, rgba(128, 128, 128, 0.25))',
          flexShrink: 0,
        }}
      >
        {tabs.map((tab) => {
          const selected = shown === tab.id
          return (
            <button
              key={tab.id}
              type="button"
              role="tab"
              id={`settings-tab-${tab.id}`}
              aria-selected={selected}
              aria-controls={`settings-pane-${tab.id}`}
              onClick={() => setActive(tab.id)}
              style={selected ? activeTabStyle : tabStyle}
            >
              {tab.icon}
              <span>{typeof tab.label === 'string' ? tab.label : i18n._(tab.label)}</span>
            </button>
          )
        })}
      </div>

      {/* Active pane (classic form grid inside — see SettingsForm.tsx). */}
      <div
        role="tabpanel"
        id={`settings-pane-${shown}`}
        aria-labelledby={`settings-tab-${shown}`}
        style={{ flex: 1, minHeight: 0, overflowY: 'auto', padding: '20px 24px 22px' }}
      >
        {shown === 'units' && <UnitsPane />}
        {shown === 'view' && <ViewPane />}
        {shown === 'controls' && <ControlsPane />}
        {shown === 'editing' && <EditingPane />}
        {shown === 'theme' && <ThemePane />}
        {shown === 'language' && <LanguagePane />}
        {shown === 'folders' && <FoldersPane />}
        {shown === 'advanced' && <AdvancedPane />}
        {shown === 'debug' && <DebugPane />}
        {previewBuild && shown === 'preview' && <PreviewPane />}
        {previewBuild && paneAllowed('plugins') && shown === 'plugins' && PluginsSettings !== null && (
          <Suspense fallback={null}>
            <PluginsSettings onManage={onManagePlugins} />
          </Suspense>
        )}
      </div>
    </div>
  )
}
