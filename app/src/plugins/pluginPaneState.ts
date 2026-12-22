/**
 * What the screens that manage plugins (Settings > Plugins and the Library's
 * Plugins side) keep beside `usePluginRows`: the developer mode the shell
 * reports, what the folder watcher and the page check said, a folder's review,
 * and the rules that hang off them.
 */

import { i18n } from '@lingui/core'
import { msg } from '@lingui/core/macro'
import { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react'
import { devProblems, pageProblems, setPageProblems, watchDevProblems } from './devProblems'
import { checkPluginPage } from './pageCheck'
import { runView } from './paneData'
import { errorText, logRefusal, toPluginError } from './pluginError'
import { QUIET, type usePluginRows } from './pluginRows'
import { blockOf, needsConsent, type Listed, type PluginInstaller } from './types'

type Rows = ReturnType<typeof usePluginRows>
type InstalledListed = Extract<Listed, { kind: 'installed' }>

/** What a plugin's row depends on, as one string: a notice raised for the
 *  plugin lasts while this stays the same. */
function pluginSig(items: Listed[] | null, problems: Record<string, string>, id: string): string {
  const l = items?.find((x) => (x.kind === 'installed' ? x.installed.id : x.id) === id)
  if (l === undefined) return 'gone'
  if (l.kind !== 'installed') return `unreadable:${l.reason}`
  const i = l.installed
  return JSON.stringify([i.version, i.enabled, needsConsent(i), i.needs_consent_reason ?? null, problems[id] ?? null, l.dev_problem ?? null])
}

/** Why a plugin's optional-permission switches are locked, or null. */
export function optionalLock(l: InstalledListed, devMode: boolean | null, host: Parameters<typeof runView>[1]): string | null {
  if (l.installed.source.kind === 'dir' && devMode === false) return i18n._(msg`Turn on developer mode to change what this plugin may ask for.`)
  if (needsConsent(l.installed) && (l.review_block ?? null) !== null) return i18n._(msg`This plugin's folder changed, so what it may ask for cannot change.`)
  if (needsConsent(l.installed)) return i18n._(msg`This plugin's folder changed. Review the change in the plugin list before changing what it may ask for.`)
  if (blockOf(l.installed) !== null) return i18n._(msg`The Hew plugin list blocked this plugin, so what it may ask for cannot change.`)
  const run = runView(l, host)?.kind
  if (run === 'held_back') return i18n._(msg`Hew is holding this plugin back, so what it may ask for cannot change right now.`)
  return null
}

/** Whether the window pages of this plugin are checked: the shell's developer
 *  mode on the desktop; on the web, which has no such switch, a folder copied
 *  in. Nothing is read from a folder that waits for a review. */
function pagesChecked(l: InstalledListed, tier: PluginInstaller['tier'], devMode: boolean | null): boolean {
  if (needsConsent(l.installed)) return false
  if (tier === 'desktop') return devMode === true
  const { source } = l.installed
  return source.kind === 'file' && source.origin === 'folder'
}

/** Whether this browser can hand the page a folder. */
export function hasFolderPicker(): boolean {
  return typeof window !== 'undefined' && typeof (window as { showDirectoryPicker?: unknown }).showDirectoryPicker === 'function'
}

/** "From folder…": the browser's folder picker, then `stage`. */
export async function pickAndStageFolder(inst: PluginInstaller, stage: Rows['stage']): Promise<void> {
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

/** Developer mode as the shell last said; display only. Null until known, and
 *  on the web. */
export function useDevMode(inst: PluginInstaller) {
  const [devMode, setDevMode] = useState<boolean | null>(null)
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
  return { devMode, setDevMode, readDevMode }
}

/** The folder problems and what the page check found pointing outside each
 *  package, by plugin id. */
export function useFolderReports(inst: PluginInstaller, items: Listed[] | null, devMode: boolean | null) {
  const [problems, setProblems] = useState<Record<string, string>>(() => devProblems(inst))
  const [pages, setPages] = useState<Record<string, string[]>>(() => pageProblems(inst))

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

  return { problems, pages }
}

/** A Review that lost a race says nothing: the row, read again, shows that
 *  nothing waits or why the change cannot be accepted. */
const REVIEW_RACES: ReadonlySet<string> = new Set([
  ...QUIET,
  'not_installed',
  'no_review_pending',
  'folder_id_changed',
  'hew_version_unsupported',
  'dependency_missing',
  'command_name_taken',
])

/** A folder's review. Its other refusals (a manifest that does not read) are told as notices, which end when
 *  the plugin changes: the person can fix the folder and try again. */
export function useReview(rows: Rows, problems: Record<string, string>): (id: string) => Promise<void> {
  const { installer: inst, items, refresh, setBusy, setError, setNotice, noticeScope, setPending, setSheetError } = rows
  const itemsRef = useRef<Listed[] | null>(null)
  const problemsRef = useRef<Record<string, string>>({})

  useEffect(() => {
    itemsRef.current = items
    problemsRef.current = problems
    if (noticeScope !== null && pluginSig(items, problems, noticeScope.id) !== noticeScope.sig) setNotice(null)
  }, [items, problems, noticeScope, setNotice])

  // A folder notice for the plugin also ends on any change the watcher
  // reports for it. The screen listens in the commit that shows the notice:
  // a change that arrived between the two would be lost.
  const scopedId = noticeScope?.id
  useLayoutEffect(() => {
    if (scopedId === undefined) return
    return inst.onDevChanged?.((change) => {
      if (change.id === scopedId) setNotice(null)
    })
  }, [inst, scopedId, setNotice])

  return async (id: string): Promise<void> => {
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
      if (!REVIEW_RACES.has(toPluginError(e).refusal)) {
        setNotice(errorText(e), { id, sig: pluginSig(itemsRef.current, problemsRef.current, id) })
      }
      await refresh()
    } finally {
      setBusy(false)
    }
  }
}
