/* oxlint-disable lingui/no-unlocalized-strings -- plugin install copy is English only until the feature graduates, and stays out of the catalogs. */
/**
 * What a screen that lists installed plugins does with them (Settings >
 * Plugins, and the Shop Mode sheet): the rows with their icons and names, the
 * list of listed plugins, and every change (install, update, turn on or off,
 * go back, remove). The screens draw; this holds the state.
 */

import { useCallback, useEffect, useRef, useState } from 'react'
import { pruneDevProblems, seedDevProblems } from './devProblems'
import { GONE_LINE, offerOf, offerSpeaks, stageable, usePluginList } from './indexList'
import { errorText, logRefusal, PluginError, toPluginError } from './pluginError'
import { permissionText } from './permissionCopy'
import { displayName } from './pluginText'
import type { PluginLang } from './contributionView'
import { LANG_OVERRIDE_KEY, type LangEnv } from './langEnv'
import { loadPluginLang } from './pluginLangLoad'
import { isLocaleTag, MAX_CATALOG_BYTES, type LocalesDecl, type Messages } from './pluginLocale'
import type { Installed, Listed, PendingView, PluginInstaller, PluginManifest } from './types'
import { recordFingerprint, rollbackFingerprint } from './webPluginStore'

/** The desktop shell's refusals for a "no" in its own confirmation. */
export const DECLINED: ReadonlySet<string> = new Set(['rollback_declined', 'enable_declined', 'uninstall_declined', 'developer_mode_declined'])

/** Refusals that are advice, not failures: shown as a plain notice. */
export const NOTICES: Readonly<Record<string, string>> = {
  confirmation_open: 'Another confirmation is already open. Answer it first, then try again.',
  plugin_changed: 'This plugin changed while you were deciding. Check it, then try again.',
}

/** Whether a manifest declares a window, which needs no permission, so the
 *  web's questions say it in a line of its own, as the desktop's do. */
/** The log line for a press the list no longer answers. Written only where
 *  the "no longer available" line is on screen. */
function logGone(id: string): void {
  logRefusal(new PluginError('install_not_on_list', GONE_LINE), id)
}

function declaresWindow(manifest: PluginManifest): boolean {
  return (manifest.contributes?.windows?.length ?? 0) > 0
}

/** `onStage` runs as an install begins (the pane closes its menu). */
export function usePluginRows(inst: PluginInstaller, langEnv: LangEnv, onStage?: () => void) {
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
  const [busy, setBusy] = useState(false)
  // Changes under way that `busy` does not cover (switch, uninstall, rollback).
  const [running, setRunning] = useState(0)
  const [pending, setPending] = useState<PendingView | null>(null)
  const [sheetBusy, setSheetBusy] = useState(false)
  const [sheetError, setSheetError] = useState<string | null>(null)
  const [confirming, setConfirming] = useState<string | null>(null)
  const [turningOn, setTurningOn] = useState<{ id: string; name: string; lines: string[]; showsWindows: boolean; shown: string } | null>(null)
  const [rollingBack, setRollingBack] = useState<{ id: string; version: string; lines: string[]; showsWindows: boolean; shown: string } | null>(null)
  const [icons, setIcons] = useState<Record<string, string>>({})
  const iconsRef = useRef<Record<string, string>>({})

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
      logRefusal(e)
      setError(errorText(e))
      setItems((cur) => cur ?? [])
    }
  }, [inst])

  useEffect(() => {
    void refresh()
    return inst.onChanged(() => void refresh())
  }, [inst, refresh])

  // Icons are blob URLs this makes and revokes; they go only into <img>.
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

  const list = usePluginList(inst)
  // One change at a time: a stage, a commit or a fetch holds every control
  // that would start another.
  const working = busy || sheetBusy || list.fetching

  const nameOf = (id: string): string => {
    const found = items?.find((l) => l.kind === 'installed' && l.installed.id === id)
    return found?.kind === 'installed' ? displayName(found.manifest, langs[id]) : id
  }

  const stage = async (run: () => Promise<PendingView | null>, id?: string): Promise<void> => {
    setError(null)
    setNotice(null)
    onStage?.()
    setBusy(true)
    try {
      const view = await run()
      if (view !== null) {
        setSheetError(null)
        setPending(view)
      }
    } catch (e) {
      logRefusal(e, id)
      setError(errorText(e))
    } finally {
      setBusy(false)
    }
  }

  /** Stages `version`, or null when the shell or the store says the list no
   *  longer has it. Writes no log line: the press logs what it shows. */
  const stageOnList = async (id: string, version: string): Promise<PendingView | null> => {
    try {
      return await inst.stageIndex(id, version)
    } catch (e) {
      if (toPluginError(e).refusal !== 'install_not_on_list') throw e
      return null
    }
  }

  // A press the list no longer answers (I31): one fetch, then one retry of a
  // changed offer, or a disabled button. A second press never fails as the
  // first did.
  const stageListed = (id: string, version: string): Promise<void> =>
    stage(async () => {
      const first = await stageOnList(id, version)
      if (first !== null) return first
      const before = offerOf(await list.reload(), id)
      const { ok, view } = await list.fetchNow()
      const after = offerOf(view, id)
      // The row or card says what it offers now; where it would say nothing,
      // the line goes at the top.
      if (!stageable(after)) {
        if (!offerSpeaks(after)) {
          setError(GONE_LINE)
          logGone(id)
        }
        return null
      }
      if (ok && (after.kind !== before?.kind || after.version !== before.version)) {
        const second = await stageOnList(id, after.version)
        if (second !== null) return second
        await list.reload()
      }
      list.markGone(id, after.version)
      logGone(id)
      return null
    }, id)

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
      await list.reload()
    } catch (e) {
      logRefusal(e)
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

  const run = async (work: () => Promise<void>, id?: string): Promise<void> => {
    setError(null)
    setNotice(null)
    setRunning((n) => n + 1)
    try {
      await work()
    } catch (e) {
      // A "no" in the shell's own confirmation is an answer, not a failure.
      logRefusal(e, id)
      const refusal = toPluginError(e).refusal
      if (NOTICES[refusal] !== undefined) setNotice(NOTICES[refusal])
      else if (!DECLINED.has(refusal)) setError(errorText(e))
    }
    await refresh()
    setRunning((n) => n - 1)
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
    }, id)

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
    }, current.id)

  const askRemove = (id: string): void => {
    setTurningOn(null)
    setRollingBack(null)
    setConfirming(id)
  }

  const remove = (id: string): Promise<void> =>
    run(async () => {
      setConfirming(null)
      await inst.uninstall(id)
    }, id)

  return {
    installer: inst,
    items,
    refresh,
    icons,
    langs,
    list,
    working,
    busy,
    setBusy,
    running: running > 0,
    error,
    setError,
    notice,
    setNotice,
    noticeScope,
    pending,
    setPending,
    sheetBusy,
    sheetError,
    setSheetError,
    confirming,
    setConfirming,
    turningOn,
    setTurningOn,
    rollingBack,
    setRollingBack,
    nameOf,
    stage,
    stageListed,
    install,
    cancel,
    run,
    askToggle,
    toggle,
    askRollback,
    askRemove,
    remove,
  }
}
