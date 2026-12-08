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
import { createPortal } from 'react-dom'
import { ConsentSheet, WINDOWS_LINE } from './ConsentSheet'
import { useSheetZ } from '../panels/sheetZ'
import { DevRequestNotice } from './DevRequestNotice'
import { devProblems, pageProblems, pruneDevProblems, seedDevProblems, setPageProblems, watchDevProblems } from './devProblems'
import { checkPluginPage } from './pageCheck'
import { PathText } from './pathText'
import { paneDataFor, runLines, runView, type PaneData } from './paneData'
import { PluginDetail, sourceLine } from './PluginDetail'
import { pluginInstaller } from './installer'
import { errorText, toPluginError } from './pluginError'
import { permissionText } from './permissionCopy'
import { cleanText, displayName } from './pluginText'
import type { PluginLang } from './contributionView'
import { defaultLangEnv, LANG_OVERRIDE_KEY, type LangEnv } from './langEnv'
import { loadPluginLang } from './pluginLangLoad'
import { isLocaleTag, MAX_CATALOG_BYTES, type LocalesDecl, type Messages } from './pluginLocale'
import { buttonStyle } from './styles'
import { needsConsent, type Installed, type Listed, type PendingView, type PluginInstaller, type PluginManifest } from './types'
import { recordFingerprint, rollbackFingerprint } from './webPluginStore'

/** The desktop shell's refusals for a "no" in its own confirmation. */
const DECLINED: ReadonlySet<string> = new Set(['rollback_declined', 'enable_declined', 'uninstall_declined', 'developer_mode_declined'])

/** Refusals that are advice, not failures: shown as a plain notice. */
const NOTICES: Readonly<Record<string, string>> = {
  confirmation_open: 'Another confirmation is already open. Answer it first, then try again.',
  plugin_changed: 'This plugin changed while you were deciding. Check it, then try again.',
}

const noteStyle: CSSProperties = { fontSize: '11px', lineHeight: 1.5, color: 'var(--text-faint, #888)', maxWidth: '36em' }

const cardStyle: CSSProperties = {
  display: 'flex',
  gap: '12px',
  alignItems: 'flex-start',
  padding: '10px 12px',
  border: '1px solid var(--border-hairline, rgba(128,128,128,0.25))',
  borderRadius: '8px',
  background: 'var(--surface-bar, #202020)',
}

/** The stand-in when a plugin has no icon. */
function GenericGlyph() {
  return (
    <svg
      width={32}
      height={32}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth={1.5}
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
      style={{ color: 'var(--text-faint, #888)', flexShrink: 0 }}
    >
      <path d="M9.5 4.5a2 2 0 0 1 4 0V6h3.5v3.5h1.5a2 2 0 0 1 0 4H17V17h-3.5v-1.5a2 2 0 0 0-4 0V17H6v-3.5H4.5a2 2 0 0 1 0-4H6V6h3.5z" />
    </svg>
  )
}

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
  if (runView(l, host)?.kind === 'held_back') return 'Hew is holding this plugin back, so what it may ask for cannot change right now.'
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
  const [items, setItems] = useState<Listed[] | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [notice, setNoticeText] = useState<string | null>(null)
  // A notice about one plugin's review or folder is tied to that plugin and
  // the state it was raised in; a change of either ends it.
  const [noticeScope, setNoticeScope] = useState<{ id: string; sig: string } | null>(null)
  const setNotice = useCallback((text: string | null, scope?: { id: string; sig: string }): void => {
    setNoticeText(text)
    setNoticeScope(text === null ? null : (scope ?? null))
  }, [])
  const itemsRef = useRef<Listed[] | null>(null)
  const problemsRef = useRef<Record<string, string>>({})
  const [busy, setBusy] = useState(false)
  const [menuOpen, setMenuOpen] = useState(false)
  const [pending, setPending] = useState<PendingView | null>(null)
  const [sheetBusy, setSheetBusy] = useState(false)
  const [sheetError, setSheetError] = useState<string | null>(null)
  const [confirming, setConfirming] = useState<string | null>(null)
  const [turningOn, setTurningOn] = useState<{ id: string; name: string; lines: string[]; showsWindows: boolean; shown: string } | null>(null)
  const [rollingBack, setRollingBack] = useState<{ id: string; version: string; lines: string[]; showsWindows: boolean; shown: string } | null>(null)
  const [icons, setIcons] = useState<Record<string, string>>({})
  // Developer mode as the shell last said; display only. Null until known,
  // and on the web.
  const [devMode, setDevMode] = useState<boolean | null>(null)
  // What the watcher last said about each folder plugin; kept outside the
  // pane so closing and reopening it does not lose it.
  const [problems, setProblems] = useState<Record<string, string>>(() => devProblems(inst))
  // What the page check found pointing outside each package.
  const [pages, setPages] = useState<Record<string, string[]>>(() => pageProblems(inst))
  const iconsRef = useRef<Record<string, string>>({})
  const fileInput = useRef<HTMLInputElement>(null)

  // Lists can finish out of order; only the answer to the latest request is
  // applied, so an earlier, slower one never lands over a newer one.
  const latest = useRef(0)
  const refresh = useCallback(async (): Promise<void> => {
    const mine = ++latest.current
    try {
      const listed = await inst.list()
      if (mine === latest.current) {
        pruneDevProblems(inst, listed.map((l) => (l.kind === 'installed' ? l.installed.id : l.id)))
        seedDevProblems(inst, listed)
        setItems(listed)
      }
    } catch (e) {
      if (mine !== latest.current) return
      setError(errorText(e))
      setItems((cur) => cur ?? [])
    }
  }, [inst])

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
    void refresh()
    void readDevMode()
    return inst.onChanged(() => {
      void refresh()
      void readDevMode()
    })
  }, [inst, refresh, readDevMode])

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

  // Icons are blob URLs the pane makes and revokes; they go only into <img>.
  useEffect(() => {
    if (items === null) return
    let cancelled = false
    void (async () => {
      const next: Record<string, string> = {}
      for (const l of items) {
        if (l.kind !== 'installed' || typeof l.manifest.icon !== 'string' || l.manifest.icon === '') continue
        const url = await inst.iconUrl(l.installed.id, l.manifest.icon)
        if (url !== null) next[l.installed.id] = url
      }
      if (cancelled) {
        Object.values(next).forEach((u) => URL.revokeObjectURL(u))
        return
      }
      Object.values(iconsRef.current).forEach((u) => URL.revokeObjectURL(u))
      iconsRef.current = next
      setIcons(next)
    })()
    return () => {
      cancelled = true
    }
  }, [items, inst])
  useEffect(
    () => () => {
      Object.values(iconsRef.current).forEach((u) => URL.revokeObjectURL(u))
    },
    [],
  )

  // Each installed plugin's language, turned-off ones too: the host tracks
  // only the plugins that are on, so the pane reads the catalogs itself
  // (`loadPluginLang`), again when the list or Hew's language changes.
  const [langs, setLangs] = useState<Record<string, PluginLang>>({})
  const [localeTick, setLocaleTick] = useState(0)
  const catalogCache = useRef(new Map<string, { key: string; cache: Map<string, Messages | null> }>())
  useEffect(() => langEnv.onLocaleChange(() => setLocaleTick((n) => n + 1)), [langEnv])
  useEffect(() => {
    if (items === null) return
    let cancelled = false
    void (async () => {
      const next: Record<string, PluginLang> = {}
      for (const l of items) {
        if (l.kind !== 'installed') continue
        const id = l.installed.id
        const locales = (l.manifest as { locales?: LocalesDecl }).locales
        if (typeof locales?.default !== 'string' || typeof locales.catalogs !== 'string') continue
        const key = JSON.stringify([l.installed.version, l.installed.installed_at_ms, locales])
        let kept = catalogCache.current.get(id)
        if (kept === undefined || kept.key !== key) {
          kept = { key, cache: new Map() }
          catalogCache.current.set(id, kept)
        }
        let override: string | null = null
        try {
          const stored = await langEnv.storageGet(id, LANG_OVERRIDE_KEY)
          override = isLocaleTag(stored) ? stored : null
        } catch {
          /* no override */
        }
        const hew = langEnv.locale()
        const loaded = await loadPluginLang({
          locales,
          override,
          hew,
          readFile: (path) => (inst.readFile === undefined ? Promise.reject(new Error('no readFile')) : inst.readFile(id, path, MAX_CATALOG_BYTES)),
          cache: kept.cache,
          hewLocale: () => langEnv.locale(),
        })
        next[id] = loaded.lang
      }
      if (!cancelled) setLangs(next)
    })()
    return () => {
      cancelled = true
    }
  }, [items, inst, langEnv, localeTick])

  const nameOf = (id: string): string => {
    const found = items?.find((l) => l.kind === 'installed' && l.installed.id === id)
    return found?.kind === 'installed' ? displayName(found.manifest, langs[id]) : id
  }

  const stage = async (run: () => Promise<PendingView | null>): Promise<void> => {
    setError(null)
    setNotice(null)
    setMenuOpen(false)
    setBusy(true)
    try {
      const view = await run()
      if (view !== null) {
        setSheetError(null)
        setPending(view)
      }
    } catch (e) {
      setError(errorText(e))
    } finally {
      setBusy(false)
    }
  }

  const install = async (): Promise<void> => {
    if (pending === null) return
    setSheetBusy(true)
    setSheetError(null)
    try {
      const record = await inst.commit(pending.token, true)
      const review = pending.consent.review === true
      setPending(null)
      // The desktop asks once more in a native dialog; a "no" there installs nothing.
      if (record === null) setNotice(review ? 'Nothing was changed.' : 'Nothing was installed.')
      await refresh()
    } catch (e) {
      setSheetError(errorText(e))
    } finally {
      setSheetBusy(false)
    }
  }

  const cancel = (): void => {
    // Once the install has started it cannot be taken back from here: the
    // answer is the install's own.
    if (sheetBusy) return
    const token = pending?.token
    setPending(null)
    setSheetError(null)
    if (token !== undefined) inst.commit(token, false).catch(() => undefined)
  }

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

  const run = async (work: () => Promise<void>): Promise<void> => {
    setError(null)
    setNotice(null)
    try {
      await work()
    } catch (e) {
      // A "no" in the shell's own confirmation is an answer, not a failure.
      const refusal = toPluginError(e).refusal
      if (NOTICES[refusal] !== undefined) setNotice(NOTICES[refusal])
      else if (!DECLINED.has(refusal)) setError(errorText(e))
    }
    await refresh()
  }

  // On the web the pane asks before turning a plugin on, as the desktop shell
  // does in its own dialog; turning one off asks nothing.
  const askToggle = (l: Extract<Listed, { kind: 'installed' }>, enabled: boolean): Promise<void> => {
    if (enabled && inst.tier === 'web') {
      setConfirming(null)
      setRollingBack(null)
      setTurningOn({
        id: l.installed.id,
        name: displayName(l.manifest, langs[l.installed.id]),
        lines: (l.manifest.permissions ?? []).map((p) => permissionText(p)),
        showsWindows: declaresWindow(l.manifest),
        shown: recordFingerprint(l.installed),
      })
      return Promise.resolve()
    }
    return toggle(l.installed.id, enabled)
  }

  const toggle = (id: string, enabled: boolean, shown?: string): Promise<void> =>
    run(async () => {
      const also = shown === undefined ? await inst.setEnabled(id, enabled) : await inst.setEnabled(id, enabled, shown)
      if (also.length > 0) {
        setNotice(`Turning off ${nameOf(id)} also turned off ${also.map(nameOf).join(', ')}, because they need it.`)
      }
    })

  // On the web the pane asks first and lists what the earlier version can do;
  // on the desktop the shell asks in its own dialog.
  const askRollback = (current: Installed): Promise<void> =>
    run(async () => {
      const id = current.id
      if (inst.previous === undefined) {
        await inst.rollback(id)
        return
      }
      const prev = await inst.previous(id)
      setConfirming(null)
      setTurningOn(null)
      setRollingBack({
        id,
        version: prev.installed.version,
        lines: (prev.manifest.permissions ?? []).map((p) => permissionText(p)),
        showsWindows: declaresWindow(prev.manifest),
        shown: rollbackFingerprint(current, prev.installed),
      })
    })

  const askRemove = (id: string): void => {
    setTurningOn(null)
    setRollingBack(null)
    setConfirming(id)
  }

  const remove = (id: string): Promise<void> =>
    run(async () => {
      setConfirming(null)
      await inst.uninstall(id)
    })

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
        <div role="alert" style={{ color: 'var(--danger-base, #e0574f)' }}>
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
          {items.map((l) =>
            l.kind === 'unreadable' ? (
              <li key={l.id} data-plugin-row={l.id} style={cardStyle}>
                <GenericGlyph />
                <div style={{ flex: 1, minWidth: 0 }}>
                  <div style={{ color: 'var(--text-primary, #eee)', overflowWrap: 'anywhere' }}>{l.id}</div>
                  <div style={noteStyle}>
                    Hew cannot read this plugin ({cleanText(l.reason, 200)}). It is left as it is. You can remove it.
                  </div>
                </div>
                <RemoveControls
                  id={l.id}
                  label={l.id}
                  confirming={confirming === l.id}
                  onAsk={() => (inst.tier === 'web' ? askRemove(l.id) : void remove(l.id))}
                  onKeep={() => setConfirming(null)}
                  onRemove={() => void remove(l.id)}
                />
              </li>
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
                  <details style={{ marginTop: '6px' }}>
                    <summary style={{ cursor: 'pointer' }}>What it can do</summary>
                    <ul style={{ margin: '4px 0 0', paddingInlineStart: '18px', lineHeight: 1.5 }}>
                      {(l.manifest.permissions ?? []).map((p) => (
                        <li key={p}>{permissionText(p)}</li>
                      ))}
                    </ul>
                    {(l.manifest.permissions ?? []).length === 0 && <div style={noteStyle}>It asks for no permissions.</div>}
                    {(l.manifest.optionalPermissions ?? []).length > 0 && (
                      <>
                        <div style={{ ...noteStyle, marginTop: '4px' }}>May ask for later:</div>
                        <ul style={{ margin: 0, paddingInlineStart: '18px', lineHeight: 1.5 }}>
                          {(l.manifest.optionalPermissions ?? []).map((p) => (
                            <li key={p}>{permissionText(p)}</li>
                          ))}
                        </ul>
                      </>
                    )}
                  </details>
                  {rollingBack !== null && rollingBack.id === l.installed.id && (
                    <RollbackConfirm
                      id={rollingBack.id}
                      version={rollingBack.version}
                      lines={rollingBack.lines}
                      showsWindows={rollingBack.showsWindows}
                      onKeep={() => setRollingBack(null)}
                      onRollBack={() => {
                        const { id, shown } = rollingBack
                        setRollingBack(null)
                        void run(async () => void (await inst.rollback(id, shown)))
                      }}
                    />
                  )}
                  <div style={{ display: 'flex', gap: '8px', marginTop: '8px', flexWrap: 'wrap' }}>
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
                    {l.previous_version !== null && (
                      <button
                        type="button"
                        style={buttonStyle()}
                        onClick={() => void askRollback(l.installed)}
                      >
                        Roll back to {l.previous_version}
                      </button>
                    )}
                  </div>
                </div>
                <div style={{ display: 'flex', flexDirection: 'column', gap: '8px', alignItems: 'flex-end' }}>
                  <label style={{ display: 'flex', alignItems: 'center', gap: '6px', cursor: 'pointer' }}>
                    <input
                      type="checkbox"
                      role="switch"
                      aria-label={`Turn ${displayName(l.manifest, langs[l.installed.id])} on or off`}
                      checked={l.installed.enabled}
                      onChange={(e) => void askToggle(l, e.target.checked)}
                    />
                    <span>{l.installed.enabled ? 'On' : 'Off'}</span>
                  </label>
                  <RemoveControls
                    id={l.installed.id}
                    label={displayName(l.manifest, langs[l.installed.id])}
                    confirming={confirming === l.installed.id}
                    onAsk={() => (inst.tier === 'web' ? askRemove(l.installed.id) : void remove(l.installed.id))}
                    onKeep={() => setConfirming(null)}
                    onRemove={() => void remove(l.installed.id)}
                  />
                </div>
              </li>
            ),
          )}
        </ul>
      )}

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

/** The keys of a confirmation: focus starts on its safe button (Cancel),
 *  Escape cancels, Enter does nothing so a stray key never accepts, Tab stays
 *  inside the confirmation, and focus goes back to what had it (or to
 *  `restore`'s element, when that one has since been replaced). */
function useConfirmKeys(
  box: React.RefObject<HTMLElement | null>,
  safe: React.RefObject<HTMLElement | null>,
  onCancel: () => void,
  restore?: () => HTMLElement | null,
): void {
  const onCancelRef = useRef(onCancel)
  onCancelRef.current = onCancel
  const restoreRef = useRef(restore)
  restoreRef.current = restore
  useEffect(() => {
    const before = document.activeElement
    safe.current?.focus()
    // Escape is this confirmation's while it is open: Settings' own
    // handler, which runs first, leaves it alone (`settingsEscape.ts`).
    const marked = box.current
    marked?.setAttribute('data-settings-escape-child', '')
    const onKey = (e: KeyboardEvent): void => {
      if (e.key === 'Escape') {
        e.preventDefault()
        e.stopPropagation()
        onCancelRef.current()
      } else if (e.key === 'Enter') {
        e.preventDefault()
        e.stopPropagation()
      } else if (e.key === 'Tab' && box.current !== null) {
        const items = Array.from(box.current.querySelectorAll<HTMLElement>('button:not([disabled])'))
        if (items.length === 0) return
        const first = items[0]
        const last = items[items.length - 1]
        const at = document.activeElement
        if (!box.current.contains(at) || (e.shiftKey && at === first)) {
          e.preventDefault()
          ;(e.shiftKey ? last : first).focus()
        } else if (!e.shiftKey && at === last) {
          e.preventDefault()
          first.focus()
        }
      }
    }
    document.addEventListener('keydown', onKey, true)
    return () => {
      document.removeEventListener('keydown', onKey, true)
      marked?.removeAttribute('data-settings-escape-child')
      const kept = before instanceof HTMLElement && before.isConnected && before !== document.body ? before : null
      const back = kept ?? restoreRef.current?.() ?? null
      back?.focus()
    }
  }, [box, safe])
}

/** Whether a manifest declares a window, which needs no permission, so the
 *  web's questions say it in a line of its own, as the desktop's do. */
function declaresWindow(manifest: PluginManifest): boolean {
  return (manifest.contributes?.windows?.length ?? 0) > 0
}

/** The web's in-pane "Go back to ...?": the same keys as the turn-on sheet. */
function RollbackConfirm({
  id,
  version,
  lines,
  showsWindows,
  onKeep,
  onRollBack,
}: {
  id: string
  version: string
  lines: string[]
  showsWindows: boolean
  onKeep: () => void
  onRollBack: () => void
}) {
  const box = useRef<HTMLDivElement>(null)
  const keep = useRef<HTMLButtonElement>(null)
  useConfirmKeys(box, keep, onKeep)
  return (
    <div ref={box} role="group" aria-label={`Go back to ${version}?`} style={{ marginTop: '8px' }}>
      <div>Go back to {version}? It will be able to:</div>
      <div data-consent="id" style={{ fontSize: '12px', color: 'var(--text-faint, #888)', overflowWrap: 'anywhere' }}>{`ID: ${id}`}</div>
      {showsWindows && <div data-consent="windows">{WINDOWS_LINE}</div>}
      <ul style={{ margin: '4px 0', paddingInlineStart: '18px', lineHeight: 1.5 }}>
        {lines.length === 0 ? <li>Nothing. It asks for no permissions.</li> : lines.map((t) => <li key={t}>{t}</li>)}
      </ul>
      <div style={{ display: 'flex', gap: '6px' }}>
        <button ref={keep} type="button" style={buttonStyle()} onClick={onKeep}>
          Keep this version
        </button>
        <button type="button" style={buttonStyle(false, true)} onClick={onRollBack}>
          Roll back
        </button>
      </div>
    </div>
  )
}

/** The web's "Turn on this plugin?": Cancel has focus, Escape cancels and
 *  Enter does nothing, so a stray key never turns a plugin on. */
function TurnOnSheet({
  id,
  name,
  lines,
  showsWindows,
  onAccept,
  onCancel,
}: {
  id: string
  name: string
  lines: string[]
  showsWindows: boolean
  onAccept: () => void
  onCancel: () => void
}) {
  const box = useRef<HTMLDivElement>(null)
  const cancelButton = useRef<HTMLButtonElement>(null)
  const zIndex = useSheetZ()
  useConfirmKeys(box, cancelButton, onCancel)

  return createPortal(
    <div
      onClick={(e) => e.stopPropagation()}
      style={{
        position: 'fixed',
        inset: 0,
        zIndex,
        background: 'var(--backdrop-dim, rgba(8,10,13,0.45))',
        display: 'flex',
        alignItems: 'center',
        justifyContent: 'center',
      }}
    >
      <div
        ref={box}
        role="dialog"
        aria-modal="true"
        aria-labelledby="plugin-turn-on-title"
        style={{
          width: 'min(420px, calc(100vw - 32px))',
          padding: '16px 18px',
          background: 'var(--surface-window, #1a1a1a)',
          color: 'var(--text-secondary, #ddd)',
          border: '1px solid var(--border-hairline, #333)',
          borderRadius: '10px',
          boxShadow: 'var(--shadow-palette, 0 8px 32px rgba(0,0,0,0.6))',
          fontFamily: 'var(--font-family-ui, system-ui, sans-serif)',
          fontSize: '13px',
        }}
      >
        <h2 id="plugin-turn-on-title" style={{ margin: 0, fontSize: '15px', color: 'var(--text-primary, #eee)' }}>
          Turn on this plugin?
        </h2>
        <div style={{ marginTop: '8px', overflowWrap: 'anywhere' }}>
          {name} will run in a sandbox. It will be able to:
        </div>
        <div data-consent="id" style={{ marginTop: '2px', fontSize: '12px', color: 'var(--text-faint, #888)', overflowWrap: 'anywhere' }}>{`ID: ${id}`}</div>
        {showsWindows && (
          <div data-consent="windows" style={{ marginTop: '4px' }}>
            {WINDOWS_LINE}
          </div>
        )}
        <ul style={{ margin: '4px 0 0', paddingInlineStart: '18px', lineHeight: 1.5 }}>
          {lines.length === 0 ? <li>Nothing. It asks for no permissions.</li> : lines.map((t) => <li key={t}>{t}</li>)}
        </ul>
        <div style={{ display: 'flex', justifyContent: 'flex-end', gap: '8px', marginTop: '14px' }}>
          <button ref={cancelButton} type="button" onClick={onCancel} style={buttonStyle()}>
            Cancel
          </button>
          <button type="button" onClick={onAccept} style={buttonStyle(false, true)}>
            Turn On
          </button>
        </div>
      </div>
    </div>,
    document.body,
  )
}

/** "Uninstall", which asks before it does anything. */
function RemoveControls({
  id,
  label,
  confirming,
  onAsk,
  onKeep,
  onRemove,
}: {
  id: string
  label: string
  confirming: boolean
  onAsk: () => void
  onKeep: () => void
  onRemove: () => void
}) {
  if (!confirming) {
    return (
      <button type="button" data-uninstall={id} style={buttonStyle()} onClick={onAsk}>
        Uninstall
      </button>
    )
  }
  return <RemoveConfirm id={id} label={label} onKeep={onKeep} onRemove={onRemove} />
}

/** The web's "Remove ...?": the same keys as the turn-on sheet; focus goes
 *  back to the Uninstall button, which comes back in this one's place. */
function RemoveConfirm({ id, label, onKeep, onRemove }: { id: string; label: string; onKeep: () => void; onRemove: () => void }) {
  const box = useRef<HTMLDivElement>(null)
  const keep = useRef<HTMLButtonElement>(null)
  useConfirmKeys(box, keep, onKeep, () => document.querySelector<HTMLElement>(`[data-uninstall="${CSS.escape(id)}"]`))
  return (
    <div ref={box} role="group" aria-label={`Uninstall ${label}?`} style={{ display: 'flex', flexDirection: 'column', gap: '6px', alignItems: 'flex-end' }}>
      <div style={noteStyle}>Remove {label} and its settings?</div>
      <div data-consent="id" style={{ fontSize: '12px', color: 'var(--text-faint, #888)', overflowWrap: 'anywhere' }}>{`ID: ${id}`}</div>
      <div style={{ display: 'flex', gap: '6px' }}>
        <button ref={keep} type="button" style={buttonStyle()} onClick={onKeep}>
          Keep it
        </button>
        <button type="button" data-uninstall-confirm={id} style={buttonStyle(false, true)} onClick={onRemove}>
          Uninstall
        </button>
      </div>
    </div>
  )
}
