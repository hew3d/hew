/**
 * PluginDetail — one plugin's page in Settings > Plugins, opened from its
 * row, with three tabs:
 *
 *  - Overview: its name, version and source, what it is doing, what it can
 *    do, the optional permissions it may ask for (each a switch the person
 *    turns on or off; on asks, off does not), and where its saved data is
 *    kept, in plain words.
 *  - Console: the lines it printed, newest first, each as wrapped text and
 *    cut to a bound. "Clear view" only empties what is shown here; nothing
 *    is deleted.
 *  - Activity: the changes of state it went through, newest first, in plain
 *    words.
 *
 * Everything a plugin wrote is data: names go through `displayName` and sit
 * in set-apart blocks, console text is cleaned by `paneData` and rendered as
 * text in its own block, and a stop reason is never shown, only the words
 * the pane matches it to. Escape closes the page (unless a question is open
 * over it) and the pane puts focus back on the row.
 */

import { useCallback, useEffect, useRef, useState, type CSSProperties, type KeyboardEvent as ReactKeyboardEvent, type ReactNode } from 'react'
import { i18n, type MessageDescriptor } from '@lingui/core'
import { msg, t } from '@lingui/core/macro'
import { compactCount, intlLocale } from '../i18n/format'
import { grantCapable } from './installer'
import { requestGrant } from './grantSheet'
import { PathText } from './pathText'
import { activityText, visibleActivity, runLines, type ActivityEntry, type ConsoleLine, type PaneData, type RunView } from './paneData'
import { errorText, PluginError, toPluginError } from './pluginError'
import { permissionText, withoutNetwork } from './permissionCopy'
import type { PluginLang } from './contributionView'
import { cleanText, displayName, listedLine } from './pluginText'
import { shortWindowWarning, useWindowWarning } from './windowWarningParts'
import { buttonStyle } from './styles'
import type { InstallSource, Listed, PluginInstaller } from './types'

type InstalledRow = Extract<Listed, { kind: 'installed' }>

/** A switch pressed just as its plugin went, or while a question is open, says
 *  nothing: the page is read again, and the shell brings its question forward. */
const QUIET: ReadonlySet<string> = new Set(['confirmation_open', 'not_installed'])

const noteStyle: CSSProperties = { fontSize: '11px', lineHeight: 1.5, color: 'var(--text-faint, #888)', maxWidth: '36em' }
const headingStyle: CSSProperties = { margin: '14px 0 4px', fontSize: '12px', fontWeight: 600, color: 'var(--text-primary, #eee)' }
const listStyle: CSSProperties = { margin: 0, paddingInlineStart: '18px', lineHeight: 1.5 }

/** The source of a plugin, in Hew's words, with anything it named set apart. */
export function sourceLine(source: InstallSource): ReactNode {
  if (source.kind === 'file') {
    // A folder copied on the web is stored as a file with an `origin` the
    // kernel does not read.
    if (source.origin !== 'folder') return t`From file`
    return (
      <>
        <div>
          {t`Copied from a folder`}
        </div>
        <PathText label={t`Folder name`} value={source.name} />
      </>
    )
  }
  if (source.kind === 'dir') {
    return (
      <>
        <div>
          {t`Developer folder`}
        </div>
        <PathText label={t`Folder`} value={source.path} />
      </>
    )
  }
  if (source.kind === 'index') return listedLine(source.url)
  const kind = source.kind
  return t`From ${kind}`
}

type Tab = 'overview' | 'console' | 'activity'
const TABS: readonly { id: Tab; label: MessageDescriptor }[] = [
  { id: 'overview', label: msg`Overview` },
  { id: 'console', label: msg`Console` },
  { id: 'activity', label: msg`Activity` },
]

function when(at: number): string {
  if (!(at > 0)) return ''
  const d = new Date(at)
  return Number.isNaN(d.getTime()) ? '' : d.toLocaleTimeString(intlLocale())
}

export interface PluginDetailProps {
  row: InstalledRow
  installer: PluginInstaller
  data: PaneData
  /** What the row says it is doing, if anything. */
  run: RunView | null
  /** Why the optional-permission switches are locked (the plugin waits for
   *  review, needs developer mode, or is held back), or null when they work. */
  lockReason?: string | null
  /** The plugin's language, which names it. */
  lang?: PluginLang
  onClose: () => void
  /** Asks the pane to list again after this page changed something. */
  onChanged: () => Promise<void>
  /** Draw no header of its own (Back, name, version): the Library's Details
   *  page draws one above. */
  headless?: boolean
  /** A permission question or change is under way on this page. */
  onBusyChange?: (busy: boolean) => void
}

export function PluginDetail({ row, installer, lang, data, run, lockReason = null, onClose, onChanged, headless = false, onBusyChange }: PluginDetailProps) {
  const id = row.installed.id
  const name = displayName(row.manifest, lang)
  const [tab, setTab] = useState<Tab>('overview')
  const [asking, setAsking] = useState(false)
  // "Clear view" lasts as long as this page is open, across tab switches.
  const [cleared, setCleared] = useState<ClearedView | null>(null)
  const root = useRef<HTMLDivElement>(null)
  const back = useRef<HTMLButtonElement>(null)
  const closeRef = useRef(onClose)
  closeRef.current = onClose
  const askingRef = useRef(asking)
  askingRef.current = asking

  useEffect(() => {
    back.current?.focus()
  }, [])

  // Escape closes the page, ahead of the Settings window's own handler; not
  // while a question is open over it (its own handler answers that).
  useEffect(() => {
    const onKey = (e: KeyboardEvent): void => {
      if (e.key !== 'Escape' || askingRef.current) return
      // A permission or review sheet over this page (a plugin's own request
      // opens one from outside this page) takes Escape first: its own
      // handler answers it, so the page stays.
      // So does a question asked in place (uninstall, roll back, turn on),
      // which marks itself the way this page does.
      if (document.querySelector('[data-plugin-sheet], [data-settings-escape-child]:not([data-plugin-detail])') !== null) return
      e.preventDefault()
      e.stopPropagation()
      closeRef.current()
    }
    window.addEventListener('keydown', onKey, true)
    return () => window.removeEventListener('keydown', onKey, true)
  }, [])

  const tabKeys = (e: ReactKeyboardEvent<HTMLElement>): void => {
    const at = TABS.findIndex((t) => t.id === tab)
    const next = e.key === 'ArrowRight' ? (at + 1) % TABS.length : e.key === 'ArrowLeft' ? (at + TABS.length - 1) % TABS.length : -1
    if (next < 0) return
    e.preventDefault()
    setTab(TABS[next].id)
    requestAnimationFrame(() => root.current?.querySelector<HTMLElement>(`[data-detail-tab="${TABS[next].id}"]`)?.focus())
  }

  return (
    // Marked as owning Escape, so Settings' own handler (which runs first)
    // leaves it to this page (`settingsEscape.ts`).
    <div ref={root} role="region" aria-label={t`Details of ${name}`} data-plugin-detail={id} data-settings-escape-child="" style={{ display: 'flex', flexDirection: 'column', gap: '8px' }}>
      {!headless && (
        <div style={{ display: 'flex', gap: '8px', alignItems: 'center' }}>
          <button ref={back} type="button" style={buttonStyle()} onClick={onClose}>
            {t`Back`}
          </button>
          <span style={{ color: 'var(--text-primary, #eee)', fontWeight: 600, overflowWrap: 'anywhere' }}><bdi>{name}</bdi></span>
          <span style={noteStyle}>{row.installed.version}</span>
        </div>
      )}
      <div role="tablist" aria-label={t`Plugin details`} onKeyDown={tabKeys} style={{ display: 'flex', gap: '4px', borderBottom: '1px solid var(--border-hairline, rgba(128,128,128,0.25))' }}>
        {TABS.map((t) => (
          <button
            key={t.id}
            type="button"
            role="tab"
            id={`plugin-tab-${t.id}`}
            data-detail-tab={t.id}
            aria-selected={tab === t.id}
            aria-controls={`plugin-panel-${t.id}`}
            tabIndex={tab === t.id ? 0 : -1}
            onClick={() => setTab(t.id)}
            style={{
              ...buttonStyle(),
              border: 'none',
              borderBottom: tab === t.id ? '2px solid var(--accent-strong, #3b6ae8)' : '2px solid transparent',
              borderRadius: 0,
              background: 'transparent',
            }}
          >
            {i18n._(t.label)}
          </button>
        ))}
      </div>
      <div role="tabpanel" id={`plugin-panel-${tab}`} aria-labelledby={`plugin-tab-${tab}`}>
        {tab === 'overview' && <Overview row={row} installer={installer} lang={lang} run={run} lockReason={lockReason} onChanged={onChanged} setAsking={setAsking} onBusyChange={onBusyChange} />}
        {tab === 'console' && <ConsoleTab id={id} data={data} cleared={cleared} setCleared={setCleared} />}
        {tab === 'activity' && <ActivityTab id={id} data={data} />}
      </div>
    </div>
  )
}

function Overview({
  row,
  installer,
  lang,
  run,
  lockReason,
  onChanged,
  setAsking,
  onBusyChange,
}: {
  row: InstalledRow
  installer: PluginInstaller
  lang?: PluginLang
  run: RunView | null
  lockReason: string | null
  onChanged: () => Promise<void>
  setAsking: (asking: boolean) => void
  onBusyChange?: (busy: boolean) => void
}) {
  const id = row.installed.id
  const required = withoutNetwork(row.manifest.permissions)
  const optional = withoutNetwork(row.manifest.optionalPermissions)
  const granted = row.installed.optional_granted
  const windowWarning = useWindowWarning()
  const windowLine = (row.manifest.contributes?.windows?.length ?? 0) > 0 ? shortWindowWarning(windowWarning) : null
  const [busy, setBusy] = useState<string | null>(null)
  const [error, setError] = useState<string | null>(null)
  useEffect(() => {
    onBusyChange?.(busy !== null)
    return () => onBusyChange?.(false)
  }, [busy, onBusyChange])

  const change = useCallback(
    async (name: string, on: boolean): Promise<void> => {
      setError(null)
      setBusy(name)
      try {
        if (on) {
          setAsking(true)
          try {
            // Asks: the shell's confirmation on the desktop, a sheet on the web.
            await requestGrant(installer, id, [name], undefined, lang)
          } finally {
            setAsking(false)
          }
        } else {
          // Taking one back asks nothing. The record is read again first,
          // so a name granted since this page last read it (in another
          // window, or by the plugin's own request) is kept.
          const cap = grantCapable(installer)
          if (cap === null) return
          const fresh = (await installer.list()).find((l) => l.kind === 'installed' && l.installed.id === id)
                // oxlint-disable-next-line lingui/no-unlocalized-strings -- host refusal: its English explanation is shown as it is (D35, mixed)
          if (fresh === undefined || fresh.kind !== 'installed') throw new PluginError('not_installed', 'The plugin is not installed.', { id })
          await cap.setGrant(
            id,
            [...fresh.installed.grant],
            fresh.installed.optional_granted.filter((n) => n !== name),
          )
        }
      } catch (e) {
        if (!QUIET.has(toPluginError(e).refusal)) setError(errorText(e))
      } finally {
        setBusy(null)
        await onChanged()
      }
    },
    [installer, id, onChanged, setAsking],
  )

  return (
    <div style={{ display: 'flex', flexDirection: 'column' }}>
      <div style={{ ...noteStyle, overflowWrap: 'anywhere' }}>{sourceLine(row.installed.source)}</div>
      {run !== null && (
        <div data-plugin-run="" style={{ marginTop: '8px', color: 'var(--text-primary, #eee)' }}>
          {runLines(run).map((line) => (
            <div key={line}>{line}</div>
          ))}
        </div>
      )}

      <h3 style={headingStyle}>
        {t`What it can do`}
      </h3>
      {required.length === 0 ? (
        <div style={noteStyle}>
          {t`It asks for no permissions.`}
        </div>
      ) : (
        <ul style={listStyle}>
          {required.map((p) => (
            <li key={p}>{permissionText(p)}</li>
          ))}
        </ul>
      )}
      {windowLine !== null && <div style={{ marginTop: '4px', color: 'var(--status-warning, #e8c84a)' }}>{windowLine}</div>}

      {optional.length > 0 && (
        <>
          <h3 style={headingStyle}>
            {t`It may ask for more`}
          </h3>
          <div style={noteStyle}>
            {t`These are off until you allow them. Turning one on asks you first; turning one off does not.`}
          </div>
          {lockReason !== null && (
            <div data-optional-locked="" style={{ ...noteStyle, marginTop: '4px' }}>
              {lockReason}
            </div>
          )}
          <ul style={{ listStyle: 'none', margin: '4px 0 0', padding: 0, display: 'flex', flexDirection: 'column', gap: '6px' }}>
            {optional.map((p) => (
              <li key={p}>
                <label style={{ display: 'flex', alignItems: 'center', gap: '8px', cursor: busy === null && lockReason === null ? 'pointer' : 'default' }}>
                  <input
                    type="checkbox"
                    role="switch"
                    data-optional-permission={p}
                    aria-label={allowLabel(p)}
                    checked={granted.includes(p)}
                    disabled={busy !== null || lockReason !== null}
                    onChange={(e) => void change(p, e.target.checked)}
                  />
                  <span>{permissionText(p)}</span>
                </label>
              </li>
            ))}
          </ul>
        </>
      )}
      {error !== null && (
        <div role="alert" style={{ marginTop: '6px', color: 'var(--danger-base, #e0574f)' }}>
          {error}
        </div>
      )}

      <h3 style={headingStyle}>
        {t`Where its data is kept`}
      </h3>
      <div style={{ ...noteStyle, maxWidth: '40em' }}>
        {t`Anything this plugin saves stays on this device. It does not travel with a model file, and it is not part of Undo. Removing the plugin removes what it saved.`}
      </div>
      <div style={{ ...noteStyle, maxWidth: '40em', marginTop: '4px' }}>
        {t`What it saves for one model is kept under that model's id. Two copies of the same file share it, and a SketchUp file has no place for the id, so what was saved for one is not found again when you reopen it.`}
      </div>
    </div>
  )
}

/** The Allow switch's name: the permission's own words, in Hew's frame. */
function allowLabel(p: string): string {
  const text = permissionText(p)
  return t`Allow: ${text}`
}

/** Reads a list now and again whenever `watch` says it may have changed. */
function useRead<T>(read: () => Promise<T[]>, watch: (fn: () => void) => () => void): { list: T[] | null; failed: boolean } {
  const [state, setState] = useState<{ list: T[] | null; failed: boolean }>({ list: null, failed: false })
  const latest = useRef(0)
  const readRef = useRef(read)
  readRef.current = read
  useEffect(() => {
    const again = (): void => {
      const mine = ++latest.current
      readRef.current().then(
        (list) => {
          if (mine === latest.current) setState({ list, failed: false })
        },
        () => {
          if (mine === latest.current) setState((s) => ({ list: s.list ?? [], failed: true }))
        },
      )
    }
    again()
    const off = watch(again)
    return () => {
      latest.current++
      off()
    }
  }, [watch])
  return state
}

const levelStyle = (level: ConsoleLine['level']): CSSProperties => ({
  color: level === 'error' ? 'var(--danger-base, #e0574f)' : level === 'warn' ? 'var(--status-warning, #e8c84a)' : 'var(--text-faint, #888)',
  flexShrink: 0,
  minWidth: '3.5em',
})

/** What "Clear view" cut: the lines showing when it was pressed. The list
 *  is bounded and a line's clock can move back, so neither the newest time
 *  nor a count of lines at that time says which lines are old; the lines
 *  themselves do. Two identical lines at one time are counted, one per
 *  line cleared. */
interface ClearedView {
  lines: ConsoleLine[]
}

const lineKey = (l: ConsoleLine): string => JSON.stringify([l.at, l.level, l.text])

/** The lines (newest first) that were not cleared: a line that matches a
 *  cleared one is hidden once per cleared line, and everything else shows. */
function afterCleared(list: ConsoleLine[], cleared: ClearedView | null): ConsoleLine[] {
  if (cleared === null) return list
  const left = new Map<string, number>()
  for (const l of cleared.lines) left.set(lineKey(l), (left.get(lineKey(l)) ?? 0) + 1)
  return list.filter((l) => {
    const key = lineKey(l)
    const n = left.get(key) ?? 0
    if (n === 0) return true
    left.set(key, n - 1)
    return false
  })
}

function ConsoleTab({ id, data, cleared, setCleared }: { id: string; data: PaneData; cleared: ClearedView | null; setCleared: (c: ClearedView) => void }) {
  const read = useCallback(() => data.console(id), [data, id])
  const watch = useCallback((fn: () => void) => data.onConsole(id, fn), [data, id])
  const { list, failed } = useRead<ConsoleLine>(read, watch)
  // "Clear view" hides what is already here; later lines show.
  const shown = afterCleared(list ?? [], cleared)
  const clear = (): void => {
    const all = list ?? []
    if (all.length === 0) return
    setCleared({ lines: all })
  }
  return (
    <div>
      <div style={{ display: 'flex', gap: '8px', alignItems: 'center', margin: '6px 0' }}>
        <button type="button" style={buttonStyle(shown.length === 0)} disabled={shown.length === 0} onClick={clear}>
          {t`Clear view`}
        </button>
        <span style={noteStyle}>
          {t`This only clears what is shown here. Nothing is deleted.`}
        </span>
      </div>
      {failed && (
        <div role="alert" style={{ color: 'var(--danger-base, #e0574f)' }}>
          {t`Hew could not read this plugin's console.`}
        </div>
      )}
      {list === null ? (
        <div style={noteStyle}>
          {t`Loading…`}
        </div>
      ) : shown.length === 0 ? (
        <div style={noteStyle}>
          {t`Nothing printed yet.`}
        </div>
      ) : (
        <ul data-plugin-console="" aria-label={t`Console lines, newest first`} style={{ listStyle: 'none', margin: 0, padding: 0, display: 'flex', flexDirection: 'column', gap: '2px', maxHeight: '360px', overflowY: 'auto' }}>
          {shown.map((l, i) => (
            <li key={i} style={{ display: 'flex', gap: '8px', alignItems: 'baseline' }}>
              <span style={{ ...noteStyle, flexShrink: 0 }}>{when(l.at)}</span>
              <span style={levelStyle(l.level)}>{l.level}</span>
              {/* Plain text, wrapped, in its own block: never markup, never part of Hew's sentences. */}
              <code style={{ fontFamily: 'ui-monospace, SFMono-Regular, Menlo, Consolas, monospace', fontSize: '12px', whiteSpace: 'pre-wrap', overflowWrap: 'anywhere', minWidth: 0 }}>{l.text}</code>
            </li>
          ))}
        </ul>
      )}
    </div>
  )
}

function ActivityTab({ id, data }: { id: string; data: PaneData }) {
  const read = useCallback(() => data.activity(id), [data, id])
  const watch = useCallback((fn: () => void) => data.onActivity(id, fn), [data, id])
  const { list: all, failed } = useRead<ActivityEntry>(read, watch)
  const [count, setCount] = useState(0)
  useEffect(() => {
    let live = true
    const again = (): void => {
      // A count that cannot be read shows as none.
      void data.failures?.(id).then(
        (n) => live && setCount(n),
        () => live && setCount(0),
      )
    }
    const stop = watch(again)
    again()
    return () => {
      live = false
      stop()
    }
  }, [data, id, watch])
  const list = all === null ? null : visibleActivity(all)
  const failures = compactCount(count)
  return (
    <div>
      {failed && (
        <div role="alert" style={{ color: 'var(--danger-base, #e0574f)' }}>
          {t`Hew could not read this plugin's activity.`}
        </div>
      )}
      {count > 0 && (
        <div data-plugin-failures="" style={{ marginTop: '6px' }}>
          {t`Failed commands: ${failures}`}
        </div>
      )}
      {list === null ? (
        <div style={noteStyle}>
          {t`Loading…`}
        </div>
      ) : list.length === 0 ? (
        <div style={{ ...noteStyle, marginTop: '6px' }}>
          {t`Nothing has happened yet.`}
        </div>
      ) : (
        <ul data-plugin-activity="" aria-label={t`Activity, newest first`} style={{ listStyle: 'none', margin: '6px 0 0', padding: 0, display: 'flex', flexDirection: 'column', gap: '2px', maxHeight: '360px', overflowY: 'auto' }}>
          {list.map((e, i) => (
            <li key={i} style={{ display: 'flex', gap: '8px', alignItems: 'baseline' }}>
              <span style={{ ...noteStyle, flexShrink: 0 }}>{when(e.at)}</span>
              <span>{activityText(e)}</span>
            </li>
          ))}
        </ul>
      )}
    </div>
  )
}
