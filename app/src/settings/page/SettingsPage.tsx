/**
 * The Settings page of the new layout (Windows, Linux and web): the shell
 * that covers the document window, its navigation in three widths, the
 * breadcrumb, and the current page drawn from the shared settings list.
 * Plain settings are drawn here; blocks by `BLOCK_RENDERERS`.
 */

import { useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import { Trans, useLingui } from '@lingui/react/macro'
import { focusAs, isComposingKey, isTabKey } from '../../input/keyboard'
import { isTextField } from '../../keymap/dispatch'
import { isAwaitingChord, isRecordingChord } from '../../keymap/keymap'
import type { PaletteEntry } from '../../palette/registry'
import { isMac, isWindows } from '../../platform'
import { childPopupOpen } from '../../settingsEscape'
import {
  pagesWithItems,
  settingDomId,
  sectionsOfPage,
  useAvailableItems,
  type BlockId,
  type PageDef,
  type PageId,
  type SettingId,
  type SettingsItem,
} from '../settingsList'
import { SettingText } from '../SettingText'
import { SHORTCUT_CATEGORIES, categoryOf } from '../shortcutCategories'
import { listedCommands } from '../shortcuts'
import { SectionGroup, SettingsItemView } from './sections'
import { coverWindow } from './coverWindow'
import { Icon, type IconName } from './icons'
import { landOn } from './landOn'
import {
  contentScroller,
  dialogAbove,
  forgetNavStop,
  moveTab,
  onPageKey,
  syncStops,
  tabbables,
  type ListMemory,
} from './pageKeys'
import { IconButton, PageRootContext } from './primitives'
import { SearchBox, SearchResults } from './SettingsSearch'
import { searchCommands, searchItems } from './searchMatch'
import { useSettingsFocus } from './useSettingsFocus'
import './page.css'

export interface SettingsPageActions {
  /** Opens the Library (the Sources card). */
  openLibrary(): void
  /** Opens the Library on Plugins. */
  managePlugins(): void
  reportBug(): void
  sentReports(): void
  /** Opens the user guide in the browser. */
  openHelp(): void
}

export interface SettingsPageProps {
  /** Closes the page. */
  onClose(): void
  actions: SettingsPageActions
  /** The page to show first; General when absent or no longer there. */
  initialPage?: PageId
  /** Told of the page shown, so the next opening can return to it. */
  onPageChange?: (page: PageId) => void
}

/** Above the workspace, its bars and its menus (1000); below everything the
 *  design lists as drawn over Settings, which moves above this while the
 *  page is up (`panels/sheetZ.ts`). */
export const Z_SETTINGS_PAGE = 1100

export type NavMode = 'full' | 'icons' | 'overlay'

const navModeFor = (width: number): NavMode => (width >= 1008 ? 'full' : width > 640 ? 'icons' : 'overlay')

/** A dialog that owns the keyboard, as `childPopupOpen` counts one. */
// oxlint-disable-next-line lingui/no-unlocalized-strings -- a CSS selector
const APP_DIALOG = '[role="dialog"]:not([aria-modal="false"]), [role="alertdialog"]'

/** The focus when the search box above the content goes: the icon strip's
 *  search button if it is shown, else the page itself. */
function focusAfterSearchBox(root: HTMLElement | null): void {
  const start = root?.querySelector<HTMLElement>('[data-settings-search-start]')
  ;(start ?? root)?.focus({ preventScroll: true })
}

/** `beforeChange` hears of a new mode while the old one is still on screen. */
function useNavMode(beforeChange: (next: NavMode) => void): NavMode {
  const [mode, setMode] = useState(() => navModeFor(window.innerWidth))
  const shown = useRef(mode)
  const before = useRef(beforeChange)
  before.current = beforeChange
  useEffect(() => {
    const measure = (): void => {
      const next = navModeFor(window.innerWidth)
      if (next === shown.current) return
      shown.current = next
      before.current(next)
      setMode(next)
    }
    window.addEventListener('resize', measure)
    measure()
    return () => window.removeEventListener('resize', measure)
  }, [])
  return mode
}

/** A page's icon. */
function pageIcon(id: PageId): ReactNode {
  if (id !== 'plugins') return <Icon name={id satisfies IconName} />
  return (
    <svg className="hws-icon" viewBox="0 0 16 16" aria-hidden="true" data-plugins-tab-icon="">
      <path d="M6 3.2a1.5 1.5 0 013 0V4h3v3h.8a1.5 1.5 0 010 3H12v3.5H9v-.8a1.5 1.5 0 00-3 0v.8H2.5V10h.8a1.5 1.5 0 000-3h-.8V4H6z" />
    </svg>
  )
}

/** Where a search result landed: a setting's card, or a shortcut command's row. */
type Landing = { kind: 'setting'; id: SettingId | BlockId; part?: string } | { kind: 'command'; id: string }

export function SettingsPage({ onClose, actions, initialPage, onPageChange }: SettingsPageProps) {
  const { t, i18n } = useLingui()
  const items = useAvailableItems('new')
  const pages = pagesWithItems(items, 'new')
  // A width step moves the search box, and a narrower one takes it off the
  // navigation: a person in it stays in it, above the content.
  const mode = useNavMode((next) => {
    if (searchBox.current === null || document.activeElement !== searchBox.current) return
    focusSearch.current = true
    setSearchOpen(next !== 'full')
  })
  const [navOpen, setNavOpen] = useState(false)
  const [page, setPage] = useState<PageId>(initialPage ?? 'general')
  const [sub, setSub] = useState<string | null>(null)
  const [root, setRoot] = useState<HTMLDivElement | null>(null)
  const [query, setQuery] = useState('')
  const [searchOpen, setSearchOpen] = useState(false)
  const [flash, setFlash] = useState<string | null>(null)
  const [landing, setLanding] = useState<Landing | null>(null)
  const nav = useRef<HTMLElement>(null)
  const menu = useRef<HTMLButtonElement>(null)
  const searchBox = useRef<HTMLInputElement>(null)
  const focusSearch = useRef(false)
  const placed = useRef(false)
  const lists = useRef<ListMemory>(new Map())

  const searching = query.trim() !== ''
  // The narrow widths move the box above the content while a search is active.
  const boxAbove = mode !== 'full' && (searching || searchOpen)
  const commandList = useMemo(() => listedCommands((d) => i18n._(d)), [i18n, i18n.locale, items])
  const hitItems = searching ? searchItems(query, items) : []
  const hitCommands: PaletteEntry[] = searching ? searchCommands(query, commandList) : []

  // The page shown stopped existing: General. (Nothing is known before the
  // first answers.)
  if (pages.length > 0 && !pages.some((p) => p.id === page)) {
    setPage('general')
    setSub(null)
  }
  if (mode !== 'overlay' && navOpen) setNavOpen(false)
  const open = mode === 'overlay' && navOpen

  const known = pages.length > 0
  useEffect(() => {
    if (known) onPageChange?.(page)
  }, [page, known, onPageChange])

  // A page change makes its item the navigation's Tab stop again. Declared
  // before the focus hook, whose effect gives the stops.
  useLayoutEffect(() => forgetNavStop(lists.current), [page])
  const { focusAfterRender, openSub, leaveSub, rootHandlers } = useSettingsFocus({ root, lists, sub, setSub, menu })
  const closeOverlay = (to: 'menu' | 'content', byKey = false): void => {
    focusAfterRender({ to, byKey })
    setNavOpen(false)
  }

  // The keys that belong to the page (D26), taken before anything it covers
  // can hear them. Re-registered at every render would put this handler after
  // a popup's own, so it reads the latest state from a ref.
  const keys = useRef({ query, boxAbove, sub, open, root, mode, onClose, searching, leaveSub, closeOverlay })
  keys.current = { query, boxAbove, sub, open, root, mode, onClose, searching, leaveSub, closeOverlay }
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent): void => {
      // A recording takes every key, these included.
      if (isComposingKey(e) || e.defaultPrevented || isAwaitingChord()) return
      const now = keys.current
      const chordKey = (e.ctrlKey || (isMac && e.metaKey)) && !e.altKey && !e.shiftKey
      // oxlint-disable-next-line lingui/no-unlocalized-strings -- KeyboardEvent.code identifiers
      if (chordKey && (e.code === 'KeyF' || e.code === 'KeyE')) {
        // A dialog or sheet over the page keeps the keyboard.
        const over = [...document.querySelectorAll('[role="dialog"]:not([aria-modal="false"]), [role="alertdialog"]')]
        if (over.some((el) => el !== now.root)) return
        e.preventDefault()
        e.stopPropagation()
        if (now.mode === 'full' || searchBox.current?.closest('.hws-searchtop')) searchBox.current?.focus()
        else {
          setNavOpen(false)
          startSearch()
        }
        return
      }
      // Alt+Left goes up a level, and a browser must not also go back.
      // oxlint-disable-next-line lingui/no-unlocalized-strings -- KeyboardEvent.key identifier
      if (e.key === 'ArrowLeft' && e.altKey && !e.ctrlKey && !e.shiftKey && !e.metaKey) {
        // On a Mac, Option+Left moves by a word in a text field: the field keeps it.
        if (isMac && isTextField(e.target)) return
        e.preventDefault()
        if (now.root === null || isRecordingChord() || dialogAbove(now.root)) return
        // oxlint-disable-next-line lingui/no-unlocalized-strings -- a CSS selector
        if (now.root.querySelector('.hws-listbox, .hws-flyout') !== null) return
        e.stopPropagation()
        if (now.sub !== null && !now.searching) now.leaveSub(true)
        else now.onClose()
        return
      }
      // While a conflict or refusal is being answered the recording keeps
      // the keys from going further; Tab still moves between its buttons.
      // oxlint-disable-next-line lingui/no-unlocalized-strings -- KeyboardEvent.key identifier
      if (isTabKey(e) && !e.ctrlKey && !e.metaKey && isRecordingChord()) {
        if (now.root !== null) moveTab(e, now.root, lists.current, now.open)
        return
      }
      if (e.key !== 'Escape' || e.ctrlKey || e.altKey || e.shiftKey || e.metaKey) return
      // A conflict or refusal message takes Escape itself.
      if (isRecordingChord()) return
      // A dropdown, flyout, sheet or message above the page takes it first.
      if (childPopupOpen(now.root)) return
      e.preventDefault()
      e.stopPropagation()
      if (now.open) {
        now.closeOverlay('menu', true)
      } else if (now.query !== '' || now.boxAbove) {
        clearSearch()
        // A box above the content unmounts with the search: the focus goes on.
        if (now.boxAbove) focusAfterSearchBox(now.root)
      } else if (now.sub !== null) {
        now.leaveSub(true)
      } else {
        now.onClose()
      }
    }
    window.addEventListener('keydown', onKeyDown, true)
    return () => window.removeEventListener('keydown', onKeyDown, true)
  }, [])

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent): void => {
      const now = keys.current
      if (now.root === null) return
      onPageKey(e, {
        root: now.root,
        memory: lists.current,
        overlay: now.open,
        leaveOverlay: () => now.closeOverlay('content', true),
      })
    }
    window.addEventListener('keydown', onKeyDown)
    return () => window.removeEventListener('keydown', onKeyDown)
  }, [])

  // Keys start on the current page's navigation item (at hamburger width, on
  // the content). An app dialog that was open before Settings mounted keeps
  // the focus it has.
  useEffect(() => {
    if (root === null || placed.current) return
    const at = document.activeElement
    if (at !== null && !root.contains(at) && at.closest(APP_DIALOG) !== null) {
      placed.current = true
      return
    }
    const target = mode === 'overlay' ? contentScroller(root) : nav.current?.querySelector<HTMLElement>('[aria-current="page"]')
    if (!target) return
    placed.current = true
    target.focus({ preventScroll: true })
  })

  // The focus is never left on nothing: a control that had it may go away
  // with any change, the page's or a block's.
  // The rescue returns the focus to the control in the page that last had it,
  // with its ring; the scroller (no ring) only when that control is gone.
  const inPage = useRef<HTMLElement | null>(null)
  /** The last input anywhere in the document was a key (not a pointer press). */
  const byKeyLast = useRef(true)
  const rescue = (): void => {
    if (root === null || !placed.current || document.activeElement !== document.body || dialogAbove(root)) return
    const was = inPage.current
    if (was !== null && tabbables(root).includes(was)) {
      focusAs(was, byKeyLast.current)
      return
    }
    contentScroller(root)?.focus({ preventScroll: true })
  }
  useEffect(() => {
    if (root === null) return
    // The placement effect above runs first, so the initial focus is seeded.
    const at = document.activeElement
    if (at instanceof HTMLElement && root.contains(at)) inPage.current = at
    let later: number | undefined
    const observer = new MutationObserver(() => {
      syncStops(root, lists.current)
      // After a block's own effects, which may place the focus themselves.
      window.clearTimeout(later)
      later = window.setTimeout(rescue)
    })
    observer.observe(root, { subtree: true, childList: true, attributes: true, attributeFilter: ['disabled', 'hidden'] })
    // A dialog over the page (the Save prompt, mounted beside the page) can
    // take the focused control with it. Its removal is outside `root`, and
    // the engine sends no focusout for it, so the last focused element is
    // watched for removal from the body.
    let lastFocus: Element | null = null
    const track = (e: FocusEvent): void => {
      lastFocus = e.target as Element
      if (e.target instanceof HTMLElement && root.contains(e.target)) inPage.current = e.target
    }
    const outside = new MutationObserver((records) => {
      const gone = records.some((r) =>
        [...r.removedNodes].some((n) => lastFocus !== null && (n === lastFocus || (n instanceof Element && n.contains(lastFocus)))),
      )
      if (!gone) return
      window.clearTimeout(later)
      later = window.setTimeout(rescue)
    })
    const onKey = (): void => {
      byKeyLast.current = true
    }
    const onPointer = (): void => {
      byKeyLast.current = false
    }
    document.addEventListener('focusin', track)
    document.addEventListener('keydown', onKey, true)
    document.addEventListener('pointerdown', onPointer, true)
    document.addEventListener('mousedown', onPointer, true)
    outside.observe(document.body, { childList: true, subtree: true })
    return () => {
      observer.disconnect()
      outside.disconnect()
      document.removeEventListener('focusin', track)
      document.removeEventListener('keydown', onKey, true)
      document.removeEventListener('pointerdown', onPointer, true)
      document.removeEventListener('mousedown', onPointer, true)
      window.clearTimeout(later)
    }
  }, [root])
  // What the page covers is out of reach from the moment the focus has moved
  // here. Uncovered in a layout effect: whatever closing Settings opens may
  // take the focus as it mounts.
  const uncover = useRef<(() => void) | null>(null)
  useEffect(() => {
    if (root !== null) uncover.current = coverWindow()
  }, [root])
  useLayoutEffect(() => () => {
    uncover.current?.()
    uncover.current = null
  }, [root])
  useEffect(() => {
    if (open) nav.current?.querySelector<HTMLElement>('[aria-current="page"]')?.focus()
  }, [open])

  // The narrowest width hides the navigation. WebKit drops the focus of what
  // CSS hides only later, past the rescue above, so it moves from here.
  useLayoutEffect(() => {
    if (root === null || mode !== 'overlay' || !nav.current?.contains(document.activeElement)) return
    contentScroller(root)?.focus({ preventScroll: true })
  }, [mode])

  // The box may have moved (between the navigation pane and above the
  // content): keep the focus a person had in it.
  useLayoutEffect(() => {
    if (!focusSearch.current) return
    focusSearch.current = false
    searchBox.current?.focus()
  })

  // A chosen result: scroll to its card and focus its control (or its row).
  useEffect(() => {
    if (landing === null) return
    if (landing.kind === 'setting') {
      const card = document.querySelector<HTMLElement>(`[data-settings-item="${landing.id}"]`)
      if (card === null) return
      return landOn(card, document.getElementById(settingDomId(landing.id)), landing.part)
    }
    const row = document.querySelector<HTMLElement>(`[data-settings-command="${landing.id}"]`)
    const head = row?.querySelector<HTMLButtonElement>('button[aria-expanded]') ?? null
    if (head !== null && head.getAttribute('aria-expanded') !== 'true') head.click()
    if (row !== null) {
      row.setAttribute('data-settings-flash', '')
      row.addEventListener('animationend', () => row.removeAttribute('data-settings-flash'), { once: true })
    }
    row?.scrollIntoView?.({ block: 'center' })
    head?.focus({ preventScroll: true })
  }, [landing])

  function clearSearch(): void {
    setQuery('')
    setSearchOpen(false)
  }
  const go = (next: PageId): void => {
    clearSearch()
    if (open) focusAfterRender({ to: 'scroller' })
    setPage(next)
    setSub(null)
    setNavOpen(false)
  }

  const typed = (next: string): void => {
    focusSearch.current = document.activeElement === searchBox.current
    if (next.trim() !== '' && mode !== 'full') setNavOpen(false)
    // Emptied to type something else: the box stays where it is.
    if (next === '') setSearchOpen(mode !== 'full' && !open)
    setQuery(next)
  }
  const startSearch = (): void => {
    focusSearch.current = true
    setSearchOpen(true)
  }
  const chooseItem = (item: SettingsItem, part?: string): void => {
    clearSearch()
    setNavOpen(false)
    setPage(item.page)
    setSub(null)
    setFlash(item.id)
    setLanding({ kind: 'setting', id: item.id, part })
  }
  const chooseCommand = (entry: PaletteEntry): void => {
    clearSearch()
    setNavOpen(false)
    setPage('shortcuts')
    setSub(categoryOf(entry.id) ?? null)
    setLanding({ kind: 'command', id: entry.id })
  }

  const current = pages.find((p) => p.id === page)
  const subLabel = page === 'shortcuts' ? SHORTCUT_CATEGORIES.find((c) => c.id === sub)?.label : undefined

  const backButton = (
    <IconButton className="hws-navbtn" icon="back" flip label={t`Back to the model`} data-settings-back="" onClick={onClose} />
  )
  const menuButton = (
    <button
      ref={menu}
      type="button"
      className="hws-navbtn"
      data-settings-menu=""
      aria-expanded={open}
      aria-label={open ? t`Close navigation` : t`Open navigation`}
      title={open ? t`Close navigation` : t`Open navigation`}
      onClick={() => {
        if (open) closeOverlay('menu')
        else setNavOpen(true)
      }}
    >
      <Icon name="menu" />
    </button>
  )
  // The pane carries the back button, except while a narrow window hides it.
  const buttonsInPane = mode !== 'overlay' || open

  const navItem = (p: PageDef) => (
    <button
      key={p.id}
      type="button"
      id={`settings-nav-${p.id}`}
      className="hws-navitem"
      aria-current={p.id === page ? 'page' : undefined}
      aria-label={typeof p.label === 'string' ? p.label : t(p.label)}
      title={mode === 'icons' ? (typeof p.label === 'string' ? p.label : t(p.label)) : undefined}
      onClick={() => go(p.id)}
    >
      <span className="hws-navicon">{pageIcon(p.id)}</span>
      <span className="hws-navlabel">
        <SettingText text={p.label} />
      </span>
    </button>
  )

  const blockProps = { onClose, actions, sub, openSub }
  const drawItem = (item: SettingsItem) => (
    <SettingsItemView
      key={item.id}
      item={item}
      blockProps={blockProps}
      data-settings-flash={flash === item.id ? '' : undefined}
      onAnimationEnd={() => setFlash(null)}
    />
  )

  return (
    <div
      ref={setRoot}
      className="hws hws-page"
      role="dialog"
      aria-modal="true"
      aria-label={t`Settings`}
      tabIndex={-1}
      data-settings-page=""
      data-settings-nav={mode}
      data-settings-nav-open={open ? '' : undefined}
      data-settings-font={isWindows ? 'segoe' : undefined}
      style={{ position: 'fixed', zIndex: Z_SETTINGS_PAGE }}
      {...rootHandlers}
    >
      <PageRootContext value={root}>
        <nav className="hws-nav" ref={nav} data-settings-closed={mode === 'overlay' && !open ? '' : undefined}>
          <div className="hws-navtop">
            {buttonsInPane && (
              <div className="hws-navbtns">
                {backButton}
                {open && menuButton}
              </div>
            )}
            {mode === 'icons' && (
              <IconButton
                className="hws-navbtn"
                icon="search"
                label={t`Search settings`}
                data-settings-search-start=""
                onClick={startSearch}
              />
            )}
            {!boxAbove && <SearchBox value={query} onChange={typed} inputRef={searchBox} closed={mode === 'icons'} />}
          </div>
          <div className="hws-navlist">{pages.filter((p) => p.id !== 'about').map(navItem)}</div>
          <div className="hws-navfoot">{pages.filter((p) => p.id === 'about').map(navItem)}</div>
        </nav>
        {open && (
          <div
            className="hws-scrim"
            onClick={() => closeOverlay('menu')}
          />
        )}
        <div className="hws-main">
          {boxAbove && (
            <div className="hws-searchtop">
              <SearchBox value={query} onChange={typed} inputRef={searchBox} />
            </div>
          )}
          <div className="hws-head">
            {!buttonsInPane && backButton}
            {mode === 'overlay' && !open && menuButton}
            <h1 className="hws-crumbs" id="settings-page-title" data-settings-breadcrumb="">
              {searching ? (
                <span aria-current="page">
                  <Trans>Search results</Trans>
                </span>
              ) : (
                current !== undefined &&
                (subLabel === undefined ? (
                  <span aria-current="page">
                    <SettingText text={current.label} />
                  </span>
                ) : (
                  <>
                    <button type="button" onClick={() => leaveSub()}>
                      <SettingText text={current.label} />
                    </button>
                    <span className="hws-crumbsep">
                      <Icon name="chevronForward" flip />
                    </span>
                    <span aria-current="page">{t(subLabel)}</span>
                  </>
                ))
              )}
            </h1>
          </div>
          <div
            className="hws-scroll"
            key={`${page}/${sub ?? ''}`}
            tabIndex={-1}
            role="region"
            aria-labelledby="settings-page-title"
          >
            <div className="hws-col">
              {searching ? (
                <SearchResults
                  query={query}
                  items={hitItems}
                  commands={hitCommands}
                  onItem={chooseItem}
                  onCommand={chooseCommand}
                />
              ) : (
                sectionsOfPage(items, page).map(({ section, items: group }) => (
                  // Fragments keep one flat column of headings and cards.
                  <SectionGroup key={section?.id ?? ''} heading={section && <SettingText text={section.label} />}>
                    {group.map(drawItem)}
                  </SectionGroup>
                ))
              )}
            </div>
          </div>
        </div>
      </PageRootContext>
    </div>
  )
}
