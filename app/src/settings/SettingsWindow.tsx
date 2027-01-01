/**
 * SettingsWindow — the Mac's Settings window: a separate window with a tab
 * strip, one tab per page of the shared list (settingsList.ts).
 *
 * Each pane draws the list with the same cards and blocks as the Settings page
 * of the other layouts (page/sections.tsx), under the Mac skin. No OK/Cancel:
 * every control applies instantly through its binding. The window opens on
 * General each time, and its height follows the pane (useWindowFit.ts).
 *
 * The tab strip's colors come from theme tokens (app/src/theme/tokens.css) so
 * both light and dark themes render correctly; its icons are inline monochrome
 * stroke SVGs on `currentColor`.
 */

import { Fragment, useEffect, useRef, useState, type CSSProperties, type KeyboardEvent, type ReactElement } from 'react'
import { useLingui } from '@lingui/react/macro'
import {
  pagesWithItems,
  resolveText,
  sectionsOfPage,
  useAvailableItems,
  type PageId,
} from './settingsList'
import { SettingText } from './SettingText'
import { SHORTCUT_CATEGORIES } from './shortcutCategories'
import { useWindowFit } from './useWindowFit'
import { isRtl } from '../i18n/directionCore'
import { isComposingKey } from '../input/keyboard'
import { isAwaitingChord, isRecordingChord } from '../keymap/keymap'
import { openExternal, USER_GUIDE_URL } from '../appLinks'
import { childPopupOpen } from '../settingsEscape'
import { useTextFieldMenuActions } from '../clipboard/useTextFieldMenuActions'
import { onListKey, type ListMemory } from './page/pageKeys'
import { Button, MessageBar, PageRootContext, SettingsSkinContext } from './page/primitives'
import { Icon } from './page/icons'
import { SectionGroup, SettingsItemView } from './page/sections'
import type { SettingsPageActions } from './page/SettingsPage'
import { useListStops, useSettingsFocus } from './page/useSettingsFocus'
// After the sections, which pull in the block style sheets: the page's order.
import './page/page.css'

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

/** A 3D mouse: the cap on its base. */
function SpaceMouseIcon() {
  return (
    <svg {...iconProps}>
      <path d="M3.5 17.5h17l-1.5-3h-14z" />
      <path d="M7.5 14.5v-4.5a4.5 2.5 0 0 1 9 0v4.5" />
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

/** Toggle — General. */
function GeneralIcon() {
  return (
    <svg {...iconProps}>
      <rect x="2.5" y="7" width="19" height="10" rx="5" />
      <circle cx="7.5" cy="12" r="2.5" />
    </svg>
  )
}

/** Stacked servers — Server. */
function ServerIcon() {
  return (
    <svg {...iconProps}>
      <rect x="3.5" y="4" width="17" height="6.5" rx="1.5" />
      <rect x="3.5" y="13.5" width="17" height="6.5" rx="1.5" />
      <path d="M7 7.25h.01M7 16.75h.01" />
    </svg>
  )
}

/** Puzzle piece — Plugins. */
function PluginsIcon() {
  return (
    <svg {...iconProps} data-plugins-tab-icon="">
      <path d="M9.5 4.5a2 2 0 0 1 4 0V6h3.5v3.5h1.5a2 2 0 0 1 0 4H17V17h-3.5v-1.5a2 2 0 0 0-4 0V17H6v-3.5H4.5a2 2 0 0 1 0-4H6V6h3.5z" />
    </svg>
  )
}

/** The tab's icon, by page. */
function pageIcon(page: PageId): ReactElement {
  switch (page) {
    case 'general':
      return <GeneralIcon />
    case 'units':
      return <UnitsIcon />
    case 'view':
      return <ViewIcon />
    case 'editing':
      return <EditingIcon />
    case 'shortcuts':
      return <ControlsIcon />
    case 'spacemouse':
      return <SpaceMouseIcon />
    case 'appearance':
      return <ThemeIcon />
    case 'library':
      return <FoldersIcon />
    case 'plugins':
      return <PluginsIcon />
    case 'server':
      return <ServerIcon />
    case 'advanced':
      return <AdvancedIcon />
    case 'about':
      return <Fragment />
  }
}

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

/** A block leaves Settings open: there is nothing to close. */
const stay = (): void => {}

export function SettingsWindow() {
  const { t, i18n } = useLingui()
  const [active, setActive] = useState<PageId>('general')
  useTextFieldMenuActions()
  const items = useAvailableItems('mac')
  const pages = pagesWithItems(items, 'mac')
  // The open page can go while it shows (its items stop being available).
  const shown = pages.find((page) => page.id === active) ?? pages[0]
  const tabRefs = useRef<(HTMLButtonElement | null)[]>([])

  // The shortcut category open on the Keyboard shortcuts pane.
  const [sub, setSub] = useState<string | null>(null)
  /** Why the last block action failed, and on which pane. */
  const [error, setError] = useState<{ page: PageId; text: string } | null>(null)
  const [root, setRoot] = useState<HTMLDivElement | null>(null)
  const [strip, setStrip] = useState<HTMLDivElement | null>(null)
  const [pane, setPane] = useState<HTMLDivElement | null>(null)
  const [content, setContent] = useState<HTMLDivElement | null>(null)
  const lists = useRef<ListMemory>(new Map())
  const { openSub, leaveSub, rootHandlers } = useSettingsFocus({ root, lists, sub, setSub })
  useListStops(root, lists)
  const fits = useWindowFit(items, strip, content)

  const choose = (page: PageId): void => {
    if (page === shown?.id) return
    setActive(page)
    setSub(null)
    setError(null)
  }

  // A tab strip: Left and Right move to the neighboring tab and select it,
  // Home and End to the first and last. The strip is one Tab stop.
  const onTabKey = (e: KeyboardEvent<HTMLButtonElement>, index: number): void => {
    const last = pages.length - 1
    const previous = Math.max(0, index - 1)
    const next = Math.min(last, index + 1)
    // The strip is mirrored in a right-to-left language.
    const to = {
      ArrowLeft: isRtl() ? next : previous,
      ArrowRight: isRtl() ? previous : next,
      Home: 0,
      End: last,
    }[e.key]
    if (to === undefined) return
    e.preventDefault()
    choose(pages[to].id)
    tabRefs.current[to]?.focus()
  }

  // Escape leaves an open category, unless a recording, a popup or the filter
  // has it first. At the top level it does nothing: it never closes the window.
  const escape = useRef({ root, sub, leaveSub })
  escape.current = { root, sub, leaveSub }
  useEffect(() => {
    const onKeyDown = (e: globalThis.KeyboardEvent): void => {
      // oxlint-disable-next-line lingui/no-unlocalized-strings -- KeyboardEvent.key identifier
      if (e.key !== 'Escape' || e.ctrlKey || e.altKey || e.shiftKey || e.metaKey) return
      if (isComposingKey(e) || e.defaultPrevented || isAwaitingChord() || isRecordingChord()) return
      const now = escape.current
      if (now.sub === null || childPopupOpen(now.root)) return
      e.preventDefault()
      e.stopPropagation()
      now.leaveSub(true)
    }
    window.addEventListener('keydown', onKeyDown, true)
    return () => window.removeEventListener('keydown', onKeyDown, true)
  }, [])

  /** Runs a block's action; a failure shows on the pane it was asked from. */
  const run = (command: string, args?: Record<string, unknown>): void => {
    const page = shown?.id ?? active
    setError(null)
    void import('@tauri-apps/api/core')
      .then(({ invoke }) => invoke(command, args))
      .catch((e: unknown) => setError({ page, text: e instanceof Error ? e.message : String(e) }))
  }
  const actions: SettingsPageActions = {
    openLibrary: () => run('open_library_window'),
    managePlugins: () => run('open_library_window', { side: 'plugins' }),
    openHelp: () => openExternal(USER_GUIDE_URL),
    // Nothing on the Mac's list asks for these two.
    // oxlint-disable-next-line lingui/no-unlocalized-strings -- an action id
    reportBug: () => run('open_in_document', { action: 'report-bug' }),
    // oxlint-disable-next-line lingui/no-unlocalized-strings -- an action id
    sentReports: () => run('open_in_document', { action: 'sent-reports' }),
  }
  const blockProps = { onClose: stay, actions, sub, openSub }

  const category = shown?.id === 'shortcuts' ? SHORTCUT_CATEGORIES.find((c) => c.id === sub) : undefined

  return (
    <div
      ref={setRoot}
      {...rootHandlers}
      style={{
        display: 'flex',
        flexDirection: 'column',
        height: '100%',
        background: 'var(--surface-window, #1a1a1a)',
        color: 'var(--text-secondary, #ddd)',
        fontFamily: 'var(--font-family-ui, system-ui, sans-serif)',
        fontSize: '13px',
        boxSizing: 'border-box',
        userSelect: 'none',
      }}
    >
      {/* Toolbar-style tab strip (icon above label, centered), one tab per page. */}
      <div
        ref={setStrip}
        role="tablist"
        aria-label={t`Settings`}
        style={{
          display: 'flex',
          // `safe`: a strip wider than its window scrolls from the left instead
          // of clipping both ends.
          justifyContent: 'safe center',
          overflowX: 'auto',
          gap: '2px',
          padding: '7px 12px',
          background: 'var(--surface-bar, #202020)',
          borderBottom: '1px solid var(--border-hairline, rgba(128, 128, 128, 0.25))',
          flexShrink: 0,
        }}
      >
        {pages.map((page, index) => {
          const selected = shown?.id === page.id
          return (
            <button
              key={page.id}
              ref={(el) => {
                tabRefs.current[index] = el
              }}
              type="button"
              role="tab"
              id={`settings-tab-${page.id}`}
              aria-selected={selected}
              aria-controls={`settings-pane-${page.id}`}
              tabIndex={selected ? 0 : -1}
              onClick={() => choose(page.id)}
              onKeyDown={(e) => onTabKey(e, index)}
              style={selected ? activeTabStyle : tabStyle}
            >
              {pageIcon(page.id)}
              <span>{resolveText(page.label)}</span>
            </button>
          )
        })}
      </div>

      {shown !== undefined && (
        <SettingsSkinContext value="mac">
          <PageRootContext value={pane}>
            {/* A new element for each pane and category: the scroll offset and
                the blocks' own state start over. */}
            <div
              key={`${shown.id}/${sub ?? ''}`}
              ref={setPane}
              role="tabpanel"
              id={`settings-pane-${shown.id}`}
              aria-labelledby={`settings-tab-${shown.id}`}
              className="hws hws-scroll"
              data-settings-skin="mac"
              tabIndex={-1}
              style={{ overflowY: fits ? 'hidden' : undefined }}
              onKeyDown={(e) => {
                if (root !== null) onListKey(e.nativeEvent, root, lists.current)
              }}
            >
              <div className="hws-col" ref={setContent}>
                {error !== null && error.page === shown.id && (
                  <MessageBar tone="error" role="alert">
                    {error.text}
                  </MessageBar>
                )}
                {category !== undefined && (
                  <div className="hws-backrow">
                    <Button onClick={() => leaveSub()}>
                      <Icon name="back" flip />
                      {t`Back`}
                    </Button>
                    <h2>{i18n._(category.label)}</h2>
                  </div>
                )}
                {sectionsOfPage(items, shown.id).map(({ section, items: group }) => (
                  <SectionGroup key={section?.id ?? ''} heading={section && <SettingText text={section.label} />}>
                    {group.map((item) => (
                      <SettingsItemView key={item.id} item={item} blockProps={blockProps} />
                    ))}
                  </SectionGroup>
                ))}
              </div>
            </div>
          </PageRootContext>
        </SettingsSkinContext>
      )}
    </div>
  )
}
