/* oxlint-disable lingui/no-unlocalized-strings -- plugin install copy is English only until the feature graduates, and stays out of the catalogs. */
/**
 * PluginsPane — Settings ▸ Plugins: install add-ons made by other people,
 * turn them on and off, go back to the version before, and remove them.
 * Reached only while the Plugins preview switch is on (`paneAllowed`).
 *
 * Every change goes through the installer (`installer.ts`), which is the
 * desktop shell's commands or the browser store; the pane never touches
 * either. Installing always shows the consent sheet first. Anything a plugin
 * wrote (its name, its path) is cleaned before it is shown.
 *
 * On the desktop the pane also holds the Developer mode switch (the shell's
 * own state, which it asks natively before turning on; the pane's copy is
 * for display), offers "Developer folder…" only while it is on, shows each
 * folder plugin's state (needs developer mode, a change waiting for review,
 * a folder that cannot be found) with Review where there is one, and shows
 * a waiting live API request to load a folder. On the web, where the
 * browser has a folder picker, "From folder…" installs a copy of a folder.
 *
 * For a plugin being written (developer mode on the desktop, a folder copied
 * in on the web) it reads each window's page and says what points outside
 * the package (`pageCheck.ts`).
 */

import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type CSSProperties } from 'react'
import { CardChanges, CardControls, cardState, cardStyle, ManifestPermissions, OfferLines, UnreadableCard } from './cardParts'
import { noteStyle, TurnOnSheet } from './confirmSheets'
import { ConsentSheet } from './ConsentSheet'
import { DevRequestNotice } from './DevRequestNotice'
import { GenericGlyph } from './GenericGlyph'
import { ListedRow, ListSection } from './GetPlugins'
import { NOTICES, usePluginRows } from './pluginRows'
import { devProblems, pageProblems, pruneDevProblems, seedDevProblems, setPageProblems, watchDevProblems } from './devProblems'
import { checkPluginPage } from './pageCheck'
import { PathText } from './pathText'
import { paneDataFor, runLines, runView, type PaneData } from './paneData'
import { PluginDetail, sourceLine } from './PluginDetail'
import { pluginInstaller } from './installer'
import { errorText, logRefusal, toPluginError } from './pluginError'
import { displayName } from './pluginText'
import { defaultLangEnv, type LangEnv } from './langEnv'
import { buttonStyle } from './styles'
import { blockOf, needsConsent, type Listed, type PluginInstaller } from './types'

/** What a plugin's row depends on, as one string: a notice raised for the
 *  plugin lasts while this stays the same. */
function pluginSig(items: Listed[] | null, problems: Record<string, string>, id: string): string {
  const l = items?.find((x) => (x.kind === 'installed' ? x.installed.id : x.id) === id)
  if (l === undefined) return 'gone'
  if (l.kind !== 'installed') return `unreadable:${l.reason}`
  const i = l.installed
  return JSON.stringify([i.version, i.enabled, needsConsent(i), i.needs_consent_reason ?? null, problems[id] ?? null, l.dev_problem ?? null])
}

/** Why a folder plugin waits for a review, in plain words, beyond the line
 *  that says it does. */
const REVIEW_REASONS: Readonly<Record<string, string>> = {
  startup_added: 'It now asks to start whenever Hew starts.',
  id_changed: 'Its hew-plugin.json now names a different plugin.',
  requirements_unmet: "It now needs a Hew version or other plugins that aren't here.",
  consent_text_changed: 'Its name, or the reason it gives for starting with Hew, changed.',
  authority_changed: 'What its commands may do, or what it adds to Hew, changed.',
  command_name_taken: "One of its commands now has the same name as another plugin's command. Rename it in hew-plugin.json.",
}

/** Why a folder cannot be watched, from `plugins-dev-changed`. */
const FOLDER_PROBLEMS: Readonly<Record<string, string>> = {
  folder_missing: "Hew can't find this plugin's folder.",
  package_path_invalid: "Hew can't read this plugin's folder: a name in it isn't allowed, or it holds a link.",
  package_too_large: "This plugin's folder holds too many files, or too much data, for a plugin.",
  main_missing: "Hew can't find this plugin's main file.",
  folder_not_checked: "Hew is still checking this plugin's folder. It starts once the check is done. If this stays, the folder may be on a drive that isn't answering.",
}

/** What a folder plugin's row says about it, if anything. */
function folderState(
  l: Extract<Listed, { kind: 'installed' }>,
  devMode: boolean | null,
  problem: string | undefined,
): { lines: string[]; review: boolean; data?: { label: string; value: string } } | null {
  if (l.installed.source.kind !== 'dir') return null
  if (devMode === false) return { lines: ['Needs developer mode'], review: false }
  if (needsConsent(l.installed)) {
    // Nothing to review while the file cannot be read: fixing it is enough.
    if (l.installed.needs_consent_reason === 'manifest_unreadable') {
      return { lines: ["Hew can't read this plugin's hew-plugin.json. Fix the file and it starts again."], review: false }
    }
    const why = typeof l.installed.needs_consent_reason === 'string' ? REVIEW_REASONS[l.installed.needs_consent_reason] : undefined
    const reason = l.installed.needs_consent_reason
    const first =
      reason === 'permissions_changed' || why === undefined
        ? "This plugin's folder now asks for different permissions."
        : "This plugin's folder changed in a way you need to review."
    return { lines: [first, ...(why === undefined ? [] : [why])], review: true }
  }
  if (problem === 'main_missing' && typeof l.manifest.main === 'string') {
    return { lines: [FOLDER_PROBLEMS.main_missing], review: false, data: { label: 'Main file', value: l.manifest.main } }
  }
  if (problem !== undefined) {
    return { lines: [FOLDER_PROBLEMS[problem] ?? "Hew can't watch this plugin's folder right now."], review: false }
  }
  return null
}

/** Why a plugin's optional-permission switches are locked, or null. */
function optionalLock(l: Extract<Listed, { kind: 'installed' }>, devMode: boolean | null, host: Parameters<typeof runView>[1]): string | null {
  if (l.installed.source.kind === 'dir' && devMode === false) return 'Turn on developer mode to change what this plugin may ask for.'
  if (needsConsent(l.installed)) return "This plugin's folder changed. Review the change in the plugin list before changing what it may ask for."
  if (blockOf(l.installed) !== null) return 'The Hew plugin list blocked this plugin, so what it may ask for cannot change.'
  const run = runView(l, host)?.kind
  if (run === 'held_back') return 'Hew is holding this plugin back, so what it may ask for cannot change right now.'
  return null
}

/** The most references one row lists. */
const MAX_REFERENCES_SHOWN = 8

/** Whether the window pages of this plugin are checked: the shell's developer
 *  mode on the desktop; on the web, which has no such switch, a folder copied
 *  in. Nothing is read from a folder that waits for a review. */
function pagesChecked(l: Extract<Listed, { kind: 'installed' }>, tier: PluginInstaller['tier'], devMode: boolean | null): boolean {
  if (needsConsent(l.installed)) return false
  if (tier === 'desktop') return devMode === true
  const { source } = l.installed
  return source.kind === 'file' && source.origin === 'folder'
}

/** Whether this browser can hand the page a folder. */
function hasFolderPicker(): boolean {
  return typeof window !== 'undefined' && typeof (window as { showDirectoryPicker?: unknown }).showDirectoryPicker === 'function'
}

export function PluginsPane({ installer, data: dataProp, langEnv: langEnvProp }: { installer?: PluginInstaller; data?: PaneData; langEnv?: LangEnv }) {
  const inst = useMemo(() => installer ?? pluginInstaller(), [installer])
  const langEnv = useMemo(() => langEnvProp ?? defaultLangEnv(), [langEnvProp])
  const data = useMemo(() => dataProp ?? paneDataFor(inst.tier), [dataProp, inst.tier])
  // The plugin whose detail page is open, and the row to give focus back to.
  const [detailId, setDetailId] = useState<string | null>(null)
  const returnFocus = useRef<string | null>(null)
  // A host's change of state does not change the list the web store holds:
  // this makes the rows read it again.
  const [, setStateTick] = useState(0)
  const rows = usePluginRows(inst, langEnv, () => setMenuOpen(false))
  const {
    items, refresh, icons, langs, list, working, busy, setBusy, error, setError, notice, setNotice, noticeScope,
    pending, setPending, sheetBusy, sheetError, setSheetError, turningOn, setTurningOn, stage, stageListed, install, cancel, run, toggle,
  } = rows
  const itemsRef = useRef<Listed[] | null>(null)
  const problemsRef = useRef<Record<string, string>>({})
  const [menuOpen, setMenuOpen] = useState(false)
  // Developer mode as the shell last said; display only. Null until known,
  // and on the web.
  const [devMode, setDevMode] = useState<boolean | null>(null)
  // What the watcher last said about each folder plugin; kept outside the
  // pane so closing and reopening it does not lose it.
  const [problems, setProblems] = useState<Record<string, string>>(() => devProblems(inst))
  // What the page check found pointing outside each package.
  const [pages, setPages] = useState<Record<string, string[]>>(() => pageProblems(inst))
  const fileInput = useRef<HTMLInputElement>(null)

  const latestMode = useRef(0)
  const readDevMode = useCallback(async (): Promise<void> => {
    if (inst.devMode === undefined) return
    const mine = ++latestMode.current
    try {
      const on = await inst.devMode()
      if (mine === latestMode.current) setDevMode(on)
    } catch {
      /* the switch stays as it was shown */
    }
  }, [inst])

  useEffect(() => {
    void readDevMode()
    return inst.onChanged(() => void readDevMode())
  }, [inst, readDevMode])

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

  // The plugin whose page is open was removed (here or in another window).
  useEffect(() => {
    if (detailId === null || items === null) return
    if (!items.some((x) => x.kind === 'installed' && x.installed.id === detailId)) setDetailId(null)
  }, [detailId, items])

  // Closing a detail page puts focus back on the row that opened it.
  useEffect(() => {
    if (detailId !== null || returnFocus.current === null) return
    const id = returnFocus.current
    returnFocus.current = null
    document.querySelector<HTMLElement>(`[data-plugin-details="${CSS.escape(id)}"]`)?.focus()
  }, [detailId])

  // A folder that cannot be watched is said once; a later notice for the
  // same plugin without a problem clears it.
  useEffect(() => {
    const read = (): void => {
      setProblems(devProblems(inst))
      setPages(pageProblems(inst))
    }
    read()
    return watchDevProblems(inst, read)
  }, [inst])

  // Window pages are read again with every new list, so a fixed page clears
  // its report.
  useEffect(() => {
    // Until the desktop has said whether developer mode is on, nothing is
    // read and nothing is forgotten.
    if (items === null || inst.readFile === undefined || (inst.tier === 'desktop' && inst.devMode !== undefined && devMode === null)) return
    const read = inst.readFile.bind(inst)
    let stale = false
    void (async () => {
      for (const l of items) {
        if (l.kind !== 'installed') continue
        const found = new Set<string>()
        if (pagesChecked(l, inst.tier, devMode)) {
          for (const w of l.manifest.contributes?.windows ?? []) {
            try {
              const bytes = await read(l.installed.id, w.html)
              checkPluginPage(new TextDecoder().decode(bytes)).forEach((r) => found.add(r))
            } catch {
              /* a page that cannot be read has nothing to report */
            }
          }
        }
        if (stale) return
        setPageProblems(inst, l.installed.id, [...found])
      }
    })()
    return () => {
      stale = true
    }
  }, [items, devMode, inst])

  useEffect(() => {
    itemsRef.current = items
    problemsRef.current = problems
    if (noticeScope !== null && pluginSig(items, problems, noticeScope.id) !== noticeScope.sig) setNotice(null)
  }, [items, problems, noticeScope, setNotice])

  // A folder notice for the plugin also ends on any change the watcher
  // reports for it. The pane listens in the commit that shows the notice:
  // a change that arrived between the two would be lost.
  const scopedId = noticeScope?.id
  useLayoutEffect(() => {
    if (scopedId === undefined) return
    return inst.onDevChanged?.((change) => {
      if (change.id === scopedId) setNotice(null)
    })
  }, [inst, scopedId, setNotice])

  const errorBox = useRef<HTMLDivElement>(null)
  // A refusal is said at the top; the button pressed may be far below it.
  useEffect(() => {
    if (error !== null) errorBox.current?.scrollIntoView?.({ block: 'nearest' })
  }, [error])

  // A review's refusals (nothing waiting, the folder names another plugin,
  // a manifest that does not read) are told as notices: the person can fix
  // the folder and try again.
  const askReview = async (id: string): Promise<void> => {
    if (inst.review === undefined) return
    setError(null)
    setNotice(null)
    setBusy(true)
    try {
      const view = await inst.review(id)
      setSheetError(null)
      setPending(view)
    } catch (e) {
      logRefusal(e, id)
      setNotice(NOTICES[toPluginError(e).refusal] ?? errorText(e), { id, sig: pluginSig(itemsRef.current, problemsRef.current, id) })
      await refresh()
    } finally {
      setBusy(false)
    }
  }

  const switchDevMode = (on: boolean): Promise<void> =>
    run(async () => {
      if (inst.setDevMode === undefined) return
      setDevMode(await inst.setDevMode(on))
    }).then(readDevMode)

  const pickFolder = async (): Promise<void> => {
    if (inst.stageFolder === undefined) return
    let dir: FileSystemDirectoryHandle
    try {
      dir = await (window as unknown as { showDirectoryPicker(o: { mode: 'read' }): Promise<FileSystemDirectoryHandle> }).showDirectoryPicker({ mode: 'read' })
    } catch {
      // Cancelled, or the browser refused: nothing to install.
      return
    }
    const stageFolder = inst.stageFolder.bind(inst)
    await stage(() => stageFolder(dir))
  }

  const detailRow = detailId === null ? undefined : items?.find((x) => x.kind === 'installed' && x.installed.id === detailId)
  if (detailRow !== undefined && detailRow.kind === 'installed') {
    return (
      <div style={{ display: 'flex', flexDirection: 'column', gap: '12px', maxWidth: '44em' }}>
        <PluginDetail
          row={detailRow}
          installer={inst}
          lang={langs[detailRow.installed.id]}
          data={data}
          run={folderState(detailRow, devMode, problems[detailRow.installed.id]) === null ? runView(detailRow, data.hostStates()?.[detailRow.installed.id]) : null}
          lockReason={optionalLock(detailRow, devMode, data.hostStates()?.[detailRow.installed.id])}
          onClose={() => setDetailId(null)}
          onChanged={refresh}
        />
      </div>
    )
  }

  return (
    <div style={{ display: 'flex', flexDirection: 'column', gap: '12px', maxWidth: '44em' }}>
      <div style={noteStyle}>
        Plugins are add-ons made by other people. A plugin that is turned on runs in a sandbox, and can do only what
        you allowed when you installed it.
      </div>

      {inst.tier === 'desktop' && inst.devMode !== undefined && (
        <div style={{ display: 'flex', flexDirection: 'column', gap: '4px' }}>
          <label style={{ display: 'flex', alignItems: 'center', gap: '6px', cursor: 'pointer' }}>
            <input
              type="checkbox"
              role="switch"
              aria-label="Developer mode"
              checked={devMode === true}
              disabled={devMode === null}
              onChange={(e) => void switchDevMode(e.target.checked)}
            />
            <span>Developer mode</span>
          </label>
          <div style={noteStyle}>Run a plugin you are writing straight from its folder. Turn this on only if you write plugins.</div>
        </div>
      )}

      {inst.tier === 'desktop' && inst.devRequest !== undefined && <DevRequestNotice installer={inst} placement="pane" />}

      <div style={{ display: 'flex', gap: '8px', alignItems: 'center', position: 'relative' }}>
        {inst.tier === 'web' ? (
          <>
            <button type="button" disabled={busy} style={buttonStyle(busy)} onClick={() => fileInput.current?.click()}>
              Install…
            </button>
            {inst.stageFolder !== undefined && hasFolderPicker() && (
              <button type="button" disabled={busy} style={buttonStyle(busy)} onClick={() => void pickFolder()}>
                From folder…
              </button>
            )}
            <input
              ref={fileInput}
              type="file"
              accept=".hewplugin"
              aria-label="Plugin package"
              style={{ display: 'none' }}
              onChange={(e) => {
                const file = e.target.files?.[0]
                e.target.value = ''
                if (file !== undefined) void stage(() => inst.stageFile(file))
              }}
            />
          </>
        ) : (
          <>
            <button
              type="button"
              disabled={busy}
              aria-haspopup="true"
              aria-expanded={menuOpen}
              style={buttonStyle(busy)}
              onClick={() => setMenuOpen((o) => !o)}
            >
              Install…
            </button>
            {menuOpen && (
              <>
                <button type="button" style={buttonStyle()} onClick={() => void stage(() => inst.pickAndStage('file'))}>
                  From file…
                </button>
                {devMode === true && (
                  <button type="button" style={buttonStyle()} onClick={() => void stage(() => inst.pickAndStage('dir'))}>
                    Developer folder…
                  </button>
                )}
              </>
            )}
          </>
        )}
      </div>

      {error !== null && (
        <div ref={errorBox} role="alert" style={{ color: 'var(--danger-base, #e0574f)' }}>
          {error}
        </div>
      )}
      {notice !== null && <div role="status">{notice}</div>}

      {items === null ? (
        <div style={noteStyle}>Loading…</div>
      ) : items.length === 0 ? (
        <div style={noteStyle}>No plugins are installed.</div>
      ) : (
        <ul style={{ listStyle: 'none', margin: 0, padding: 0, display: 'flex', flexDirection: 'column', gap: '8px' }}>
          {items.map((l) => {
            const state = cardState(list.view, l)
            return l.kind === 'unreadable' ? (
              <UnreadableCard key={l.id} rows={rows} installer={inst} id={l.id} reason={l.reason} />
            ) : (
              <li key={l.installed.id} data-plugin-row={l.installed.id} style={cardStyle}>
                {icons[l.installed.id] !== undefined ? (
                  <img src={icons[l.installed.id]} alt="" width={32} height={32} style={{ flexShrink: 0, objectFit: 'contain' }} />
                ) : (
                  <GenericGlyph />
                )}
                <div style={{ flex: 1, minWidth: 0 }}>
                  <div style={{ display: 'flex', alignItems: 'baseline', gap: '8px', flexWrap: 'wrap' }}>
                    <span style={{ color: 'var(--text-primary, #eee)', fontWeight: 600, overflowWrap: 'anywhere' }}>
                      {displayName(l.manifest, langs[l.installed.id])}
                    </span>
                    <span style={noteStyle}>{l.installed.version}</span>
                  </div>
                  <div style={{ ...noteStyle, overflowWrap: 'anywhere' }}>{sourceLine(l.installed.source)}</div>
                  {(() => {
                    const state = folderState(l, devMode, problems[l.installed.id])
                    if (state === null) return null
                    return (
                      <div data-plugin-folder-state="" style={{ marginTop: '4px' }}>
                        {state.lines.map((line) => (
                          <div key={line} style={{ color: 'var(--text-primary, #eee)' }}>
                            {line}
                          </div>
                        ))}
                        {state.data !== undefined && <PathText label={state.data.label} value={state.data.value} />}
                        {state.review && (
                          <div style={{ display: 'flex', gap: '8px', marginTop: '6px' }}>
                            <button type="button" disabled={busy} style={buttonStyle(busy, true)} onClick={() => void askReview(l.installed.id)}>
                              Review
                            </button>
                            {l.installed.enabled && (
                              <button type="button" style={buttonStyle()} onClick={() => void toggle(l.installed.id, false)}>
                                Turn Off
                              </button>
                            )}
                          </div>
                        )}
                      </div>
                    )
                  })()}
                  {(() => {
                    // The folder lines above already say why a folder plugin
                    // is not running.
                    if (folderState(l, devMode, problems[l.installed.id]) !== null) return null
                    const view = runView(l, data.hostStates()?.[l.installed.id])
                    if (view === null) return null
                    return (
                      <div data-plugin-run="" style={{ marginTop: '4px', color: 'var(--text-primary, #eee)' }}>
                        {runLines(view).map((line) => (
                          <div key={line}>{line}</div>
                        ))}
                      </div>
                    )
                  })()}
                  <OfferLines
                    state={state}
                    fromList={l.installed.source.kind === 'index'}
                    // A running plugin's lines above may already say it.
                    said={folderState(l, devMode, problems[l.installed.id]) === null && runView(l, data.hostStates()?.[l.installed.id])?.kind === 'blocked'}
                  />
                  {pages[l.installed.id] !== undefined && (
                    <div data-plugin-page-problems="" style={{ marginTop: '4px' }}>
                      <div style={{ color: 'var(--text-primary, #eee)' }}>
                        A window's page points outside the plugin's package. Windows load nothing from there.
                      </div>
                      {pages[l.installed.id].slice(0, MAX_REFERENCES_SHOWN).map((reference) => (
                        <PathText key={reference} label="Address" value={reference} />
                      ))}
                      {pages[l.installed.id].length > MAX_REFERENCES_SHOWN && (
                        <div style={noteStyle}>And {pages[l.installed.id].length - MAX_REFERENCES_SHOWN} more.</div>
                      )}
                    </div>
                  )}
                  <ManifestPermissions manifest={l.manifest} />
                  <CardChanges rows={rows} row={l} state={state}>
                    <button
                      type="button"
                      data-plugin-details={l.installed.id}
                      aria-label={`Details of ${displayName(l.manifest, langs[l.installed.id])}`}
                      style={buttonStyle()}
                      onClick={() => {
                        returnFocus.current = l.installed.id
                        setDetailId(l.installed.id)
                      }}
                    >
                      Details
                    </button>
                  </CardChanges>
                </div>
                <CardControls rows={rows} installer={inst} row={l} name={displayName(l.manifest, langs[l.installed.id])} state={state} />
              </li>
            )
          })}
        </ul>
      )}

      <ListSection list={list} working={working} empty="Every listed plugin is installed.">
        {(items === null || list.view === null ? [] : list.view.plugins)
          // An unreadable folder keeps its row, which says to remove it.
          .filter((p) => !items?.some((l) => l.kind === 'installed' && l.installed.id === p.id))
          .map((p) => (
            <ListedRow key={p.id} installer={inst} plugin={p} working={working} fetchIcons={list.fetchIcons} gone={list.isGone(p.id, p.offer)} onInstall={(id, version) => void stageListed(id, version)} />
          ))}
      </ListSection>

      {turningOn !== null && (
        <TurnOnSheet
          id={turningOn.id}
          name={turningOn.name}
          lines={turningOn.lines}
          showsWindows={turningOn.showsWindows}
          onCancel={() => setTurningOn(null)}
          onAccept={() => {
            const { id, shown } = turningOn
            setTurningOn(null)
            void toggle(id, true, shown)
          }}
        />
      )}

      {pending !== null && (
        <ConsentSheet consent={pending.consent} onInstall={() => void install()} onCancel={cancel} busy={sheetBusy} error={sheetError} />
      )}
    </div>
  )
}

