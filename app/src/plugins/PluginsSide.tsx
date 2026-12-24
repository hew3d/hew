/**
 * The Plugins side of the Library window, reached through the `pluginsSide`
 * loader root: the sidebar, the installed plugins in a list or a grid, the
 * detail pane, the Details page and the footer line. The dialog keeps the
 * frame, the switch, the search box and the column widths.
 *
 * Every change goes through the installer (`installer.ts`), and installing
 * shows the consent sheet first. Anything a plugin wrote is cleaned before it
 * is shown.
 *
 * The `data-plugins-side` attribute is the marker the production artifact
 * check looks for.
 */

import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { i18n } from '@lingui/core'
import { plural, t } from '@lingui/core/macro'
import { intlLocale } from '../i18n/format'
import type { PluginsSideProps } from '../preview/pluginUiTypes'
import { Refusal } from './cardParts'
import { TurnOnSheet } from './confirmSheets'
import { ConsentSheet } from './ConsentSheet'
import { DevRequestNotice } from './DevRequestNotice'
import { filterInstalled, installedCounts, type Chip, type InstalledView } from './installedFilter'
import { InstalledDetails } from './InstalledDetails'
import { InstalledPane } from './InstalledPane'
import { InstalledHeader, InstalledItems, NothingInstalled, type InstallChoice } from './InstalledView'
import { pluginInstaller } from './installer'
import { defaultLangEnv, type LangEnv } from './langEnv'
import { offerOf, stageable } from './indexList'
import { filterListed, installedOnList, type ListChip, type ListedEntry } from './listedState'
import { ListedPane } from './ListedPane'
import { ListedView } from './ListedView'
import { paneDataFor, type PaneData } from './paneData'
import { hasFolderPicker, pickAndStageFolder, useDevMode, useFolderReports, useReview } from './pluginPaneState'
import { usePluginRows } from './pluginRows'
import { PluginsSidebar, VIEW_TITLES } from './PluginsSidebar'
import { sideItem } from './sideItems'
import { useSideKeys } from './sideKeys'
import { SIDE_CSS } from './sideStyles'
import { buttonStyle } from './styles'
import type { PluginInstaller } from './types'
import { readViewForm, writeViewForm, type ViewForm } from './viewForm'

const time = (at: number): string => new Date(at).toLocaleString(intlLocale())

// The key caps are key names, the same in every language.
// oxlint-disable-next-line lingui/no-unlocalized-strings -- key name
const ESC = 'Esc'

/** "Last checked" follows the list's count when the list has been read. */
function ListFooter({ listed, installed, at }: { listed: number; installed: number; at: number | undefined }) {
  if (at === undefined) return t`${listed} listed · ${installed} installed`
  const when = time(at)
  return (
    t`${listed} listed · ${installed} installed · Last checked ${when}`
  )
}

/** "N plugins · N on · N updates", the installed side's footer. */
function installedFooter(all: number, on: number, updates: number): string {
  const allText = plural(all, { one: '# plugin', other: '# plugins' })
  const updateText = plural(updates, { one: '# update', other: '# updates' })
  return t`${allText} · ${on} on · ${updateText}`
}

export function PluginsSide({
  installer,
  data: dataProp,
  langEnv: langEnvProp,
  colWidths,
  onResizeSidebar,
  onResizeDetail,
  query,
  onLockChange,
  sidebarSlot,
  footerSlot,
}: PluginsSideProps & { installer?: PluginInstaller; data?: PaneData; langEnv?: LangEnv }) {
  const inst = useMemo(() => installer ?? pluginInstaller(), [installer])
  const langEnv = useMemo(() => langEnvProp ?? defaultLangEnv(), [langEnvProp])
  const data = useMemo(() => dataProp ?? paneDataFor(inst.tier), [dataProp, inst.tier])
  const [view, setView] = useState<InstalledView | 'list'>('all')
  const [chip, setChip] = useState<Chip>('all')
  // Each view keeps its own grid or list (D22).
  const [installedForm, setInstalledForm] = useState<ViewForm>(() => readViewForm('installed'))
  const [listForm, setListForm] = useState<ViewForm>(() => readViewForm('list'))
  const [listChip, setListChip] = useState<ListChip>('all')
  const form = view === 'list' ? listForm : installedForm
  const [selectedId, setSelectedId] = useState<string | null>(null)
  // A card opened from a refusal's link, shown even where the search would
  // leave it out.
  const [linkedId, setLinkedId] = useState<string | null>(null)
  const [detailId, setDetailId] = useState<string | null>(null)
  const [menuOpen, setMenuOpen] = useState(false)
  const [detailBusy, setDetailBusy] = useState(false)
  const [requestBusy, setRequestBusy] = useState(false)
  // A host's change of state does not change the list the web store holds:
  // this makes the rows read it again.
  const [, setStateTick] = useState(0)
  const rows = usePluginRows(inst, langEnv, () => setMenuOpen(false))
  const {
    items, refresh, list, busy, error, notice, pending, sheetBusy, sheetError, confirming, setConfirming,
    turningOn, setTurningOn, rollingBack, setRollingBack, stage, install, cancel, toggle,
  } = rows
  const { devMode } = useDevMode(inst)
  const { problems, pages } = useFolderReports(inst, items, devMode)
  const askReview = useReview(rows, problems)
  const fileInput = useRef<HTMLInputElement>(null)

  // What a plugin is doing: on the desktop the shell says the list changed
  // (`plugins-state`); on the web the host's own state is read again.
  useEffect(
    () =>
      data.onState(() => {
        if (data.tier === 'desktop') void refresh()
        else setStateTick((n) => n + 1)
      }),
    [data, refresh],
  )

  const hosts = data.hostStates()
  const all = (items ?? []).map((l) => sideItem(l, { view: list.view, devMode, problems, langs: rows.langs, hosts, nameOf: rows.nameOf }))
  const facts = all.map((i) => i.facts)
  const counts = installedCounts(facts)
  const installedView = view === 'list' ? 'all' : view
  const shownIds = new Set(filterInstalled(facts, installedView, chip, query).map((f) => f.id))
  const shown = view === 'list' ? [] : all.filter((i) => shownIds.has(i.id))
  const selected = shown.find((i) => i.id === selectedId)
  const detail = detailId === null ? undefined : all.find((i) => i.id === detailId && i.listed.kind === 'installed')
  const showDeveloper = devMode === true || counts.developer > 0

  // A question belongs to what was on screen when it was asked.
  const dropQuestions = useCallback((): void => {
    setConfirming(null)
    setRollingBack(null)
  }, [setConfirming, setRollingBack])

  // It goes with its plugin, however that leaves the screen: a chip, the
  // search, its own switch, or another window removing it.
  const onScreen = detail !== undefined ? detail.id : selected?.id
  useEffect(() => {
    if (confirming !== null && confirming !== onScreen) setConfirming(null)
    if (rollingBack !== null && rollingBack.id !== onScreen) setRollingBack(null)
  }, [onScreen, confirming, rollingBack, setConfirming, setRollingBack])

  const select = (id: string): void => {
    setLinkedId(null)
    if (id !== selectedId) dropQuestions()
    setSelectedId(id)
  }
  // Closing a detail page puts focus back on the button that opens it.
  const returnFocus = useRef<string | null>(null)
  const openDetails = (id: string): void => {
    dropQuestions()
    returnFocus.current = id
    setSelectedId(id)
    setDetailId(id)
  }
  const closeDetails = (): void => {
    dropQuestions()
    setDetailId(null)
  }
  const choose = (next: InstalledView | 'list'): void => {
    dropQuestions()
    returnFocus.current = null
    setView(next)
    setSelectedId(null)
    setDetailId(null)
    setMenuOpen(false)
  }
  const openCard = (id: string): void => {
    choose('list')
    setListChip('all')
    setSelectedId(id)
    setLinkedId(id)
  }
  useEffect(() => {
    if (detailId !== null || returnFocus.current === null) return
    const id = returnFocus.current
    returnFocus.current = null
    document.querySelector<HTMLElement>(`[data-plugin-details="${CSS.escape(id)}"]`)?.focus()
  }, [detailId])

  // The plugin whose page is open was removed (here or in another window).
  const detailGone = detailId !== null && items !== null && detail === undefined
  useEffect(() => {
    if (detailGone) setDetailId(null)
  }, [detailGone])

  // Developer mode went off and nothing is left for that row.
  const developerGone = view === 'developer' && items !== null && !showDeveloper
  useEffect(() => {
    if (developerGone) setView('all')
  }, [developerGone])

  const locked =
    pending !== null || turningOn !== null || rollingBack !== null || confirming !== null || busy || sheetBusy || rows.running || detailBusy || requestBusy
  useEffect(() => onLockChange(locked), [locked, onLockChange])
  useEffect(() => () => onLockChange(false), [onLockChange])

  const errorBox = useRef<HTMLDivElement>(null)
  // A refusal is said at the top; the button pressed may be far below it.
  useEffect(() => {
    if (error !== null) errorBox.current?.scrollIntoView?.({ block: 'nearest' })
  }, [error])

  const index = list.view
  const off = index?.state === 'off'
  const stale = index !== null && !off && index.stale && index.fetchedAt !== undefined
  const listWarning = !off && (stale || (list.error !== null && !list.fetching))
  const listCount = index === null || off || index.state === 'none' ? null : index.plugins.length
  const listed = index === null || off ? [] : index.plugins
  // A developer folder is installed, though the list has no entry for it.
  const haveCopy = (id: string): boolean => installedOnList(index, id) || offerOf(index, id)?.kind === 'folder'
  const listedInstalled = listed.filter((p) => haveCopy(p.id)).length
  // The Hew plugin list view: the listed plugins the chip and search leave.
  const entryOf = (plugin: (typeof listed)[number]): ListedEntry => {
    const offer = offerOf(index, plugin.id)
    const gone = rows.list.isGone(plugin.id, offer)
    return { plugin, offer, installed: installedOnList(index, plugin.id), gone, held: rows.working || gone }
  }
  const entries: ListedEntry[] = filterListed(listed, haveCopy, listChip, query).map(entryOf)
  const linked = linkedId === selectedId ? listed.find((p) => p.id === linkedId) : undefined
  const listedSelected = view === 'list' ? (entries.find((e) => e.plugin.id === selectedId) ?? (linked === undefined ? undefined : entryOf(linked))) : undefined
  const paneEmpty = view === 'list' ? listedSelected === undefined : selected === undefined

  useSideKeys({
    blocked: pending !== null || turningOn !== null || rollingBack !== null || confirming !== null,
    menuOpen,
    closeMenu: () => setMenuOpen(false),
    ids: detail === undefined ? (view === 'list' ? entries.map((e) => e.plugin.id) : shown.map((i) => i.id)) : [],
    form,
    selectedId,
    select,
    open: (id) => {
      if (view === 'list') {
        // Enter runs the action of a listed plugin, when it has one (D30).
        const entry = entries.find((e) => e.plugin.id === id)
        if (entry !== undefined && !entry.held && stageable(entry.offer)) void rows.stageListed(id, entry.offer.version)
        return
      }
      if (all.some((i) => i.id === id && i.listed.kind === 'installed')) openDetails(id)
    },
  })

  const installFile = (): void => {
    setMenuOpen(false)
    if (inst.tier === 'web') fileInput.current?.click()
    else void stage(() => inst.pickAndStage('file'))
  }
  const choices: InstallChoice[] = [{ label: t`From file…`, run: installFile }]
  if (inst.tier === 'desktop' && devMode === true) choices.push({ label: t`Developer folder…`, run: () => void stage(() => inst.pickAndStage('dir')) })
  if (inst.tier === 'web' && inst.stageFolder !== undefined && hasFolderPicker()) {
    choices.push({ label: t`From folder…`, run: () => void pickAndStageFolder(inst, stage) })
  }

  const setForm = (next: ViewForm): void => {
    if (view === 'list') {
      setListForm(next)
      writeViewForm('list', next)
    } else {
      setInstalledForm(next)
      writeViewForm('installed', next)
    }
  }

  const staleWhen = stale && index?.fetchedAt !== undefined ? time(index.fetchedAt) : null
  const empty =
    items === null || (view === 'all' && items.length === 0) ? (
      <>
        <NothingInstalled loading={items === null} installDisabled={busy} onBrowse={() => choose('list')} onInstallFile={installFile} />
        {items !== null && listWarning && (
          <div className="hwplg-status">
            <div>
              {staleWhen !== null ? t`Could not reach the plugin list. Showing the list from ${staleWhen}.` : list.error}
            </div>
            <button type="button" disabled={rows.working} style={buttonStyle(rows.working)} onClick={() => void list.refresh()}>
              {index?.state === 'none' ? t`Retry` : t`Refresh`}
            </button>
          </div>
        )}
      </>
    ) : shown.length === 0 ? (
      <div className="hwplg-empty">{query.trim() === '' ? t`No plugins here.` : t`No plugins match “${query}”.`}</div>
    ) : null

  return (
    <>
      <style>{SIDE_CSS}</style>
      {sidebarSlot !== null &&
        createPortal(
          <PluginsSidebar
            view={view}
            counts={counts}
            showDeveloper={showDeveloper}
            listCount={listCount}
            listWarning={listWarning}
            installDisabled={busy}
            onSelect={choose}
            onInstallFile={installFile}
          />,
          sidebarSlot,
        )}
      {footerSlot !== null &&
        createPortal(
          <>
            <div className="hwlib__hints">
              {detail !== undefined ? (
                <>
                  <kbd>{ESC}</kbd> {t`Back`}
                </>
              ) : (
                <>
                  <kbd>↵</kbd> {view === 'list' ? t`Install` : t`Details`} · <kbd>{ESC}</kbd> {t`Close`}
                </>
              )}
            </div>
            <div className="hwlib__footer-path">
              {view === 'list'
                ? index !== null && !off && <ListFooter listed={listed.length} installed={listedInstalled} at={index.fetchedAt} />
                : items !== null && installedFooter(counts.all, facts.filter((f) => f.enabled === true).length, counts.updates)}
            </div>
          </>,
          footerSlot,
        )}
      <span className="hwlib__col-resize" role="separator" aria-orientation="vertical" aria-label={t`Resize sidebar`} onPointerDown={onResizeSidebar} />
      <div className="hwplg-center" data-plugins-side="" data-sheet-host="">
        {inst.tier === 'web' && (
          <input
            ref={fileInput}
            type="file"
            accept=".hewplugin"
            aria-label={t`Plugin package`}
            style={{ display: 'none' }}
            onChange={(e) => {
              const file = e.target.files?.[0]
              e.target.value = ''
              if (file !== undefined) void stage(() => inst.stageFile(file))
            }}
          />
        )}
        {inst.tier === 'desktop' && inst.devRequest !== undefined && <DevRequestNotice installer={inst} placement="pane" onBusyChange={setRequestBusy} />}
        {error !== null && (
          <div ref={errorBox} role="alert" style={{ color: 'var(--danger-base, #e0574f)' }}>
            <Refusal rows={rows} onOpen={openCard} />
          </div>
        )}
        {notice !== null && <div role="status">{notice}</div>}
        {detail !== undefined ? (
          <InstalledDetails
            key={detail.id}
            rows={rows}
            item={detail}
            data={data}
            devMode={devMode}
            backTitle={i18n._(VIEW_TITLES[installedView])}
            onBack={closeDetails}
            onBusyChange={setDetailBusy}
          />
        ) : view === 'list' ? (
          <ListedView
            index={index}
            list={list}
            working={rows.working}
            chip={listChip}
            onChip={setListChip}
            form={form}
            onForm={setForm}
            entries={entries}
            listedCount={listed.length}
            query={query}
            selectedId={selectedId}
            installer={inst}
            onSelect={select}
            onInstall={(id, version) => void rows.stageListed(id, version)}
          />
        ) : (
          <>
            <InstalledHeader
              title={i18n._(VIEW_TITLES[view])}
              chip={chip}
              onChip={setChip}
              form={form}
              onForm={setForm}
              install={{ choices, menu: inst.tier === 'desktop' || choices.length > 1, disabled: busy, open: menuOpen, setOpen: setMenuOpen }}
            />
            {empty ?? <InstalledItems rows={rows} items={shown} form={form} selectedId={selectedId} onSelect={select} />}
          </>
        )}
      </div>
      {detail === undefined && (
        <>
          <span className="hwlib__col-resize" role="separator" aria-orientation="vertical" aria-label={t`Resize detail pane`} onPointerDown={onResizeDetail} />
          <aside
            className={`hwlib__detail hwplg-pane${paneEmpty ? ' hwlib__detail--empty' : ''}`}
            aria-label={t`Selected plugin`}
            style={{ flex: `0 0 ${colWidths.detail}px`, width: colWidths.detail }}
          >
            {view === 'list' && listedSelected !== undefined ? (
              <ListedPane
                key={listedSelected.plugin.id}
                entry={listedSelected}
                installer={inst}
                fetchIcons={list.fetchIcons}
                onInstall={(id, version) => void rows.stageListed(id, version)}
              />
            ) : view === 'list' || selected === undefined ? (
              <div>
                {t`Select a plugin to see what it can do.`}
              </div>
            ) : (
              <InstalledPane
                key={selected.id}
                rows={rows}
                item={selected}
                devMode={devMode}
                problem={problems[selected.id]}
                pageReferences={pages[selected.id]}
                onReview={askReview}
                onDetails={openDetails}
              />
            )}
          </aside>
        </>
      )}

      {turningOn !== null && (
        <TurnOnSheet
          id={turningOn.id}
          name={turningOn.name}
          lines={turningOn.lines}
          showsWindows={turningOn.showsWindows}
          onCancel={() => setTurningOn(null)}
          onAccept={() => {
            const { id, shown: seen } = turningOn
            setTurningOn(null)
            void toggle(id, true, seen)
          }}
        />
      )}
      {pending !== null && <ConsentSheet consent={pending.consent} onInstall={() => void install()} onCancel={cancel} busy={sheetBusy} error={sheetError} lost={rows.lost} />}
    </>
  )
}
