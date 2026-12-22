/* oxlint-disable lingui/no-unlocalized-strings -- plugin install copy is English only until the feature graduates, and stays out of the catalogs. */
/**
 * "Get plugins": the plugin list's header, switch, states and rows
 * (INDEX-PLAN I49). The rows and the sentences are shared with Shop Mode.
 * Every word here that the list wrote is shown as text.
 */

import { useEffect, useState, type CSSProperties, type ReactNode } from 'react'
import { ExternalLink } from '../panels/library/ExternalLink'
import { useLingui } from '@lingui/react/macro'
import { CHECK_SOURCES_HELP, CHECK_SOURCES_LABEL, setCheckSources, useCheckSources } from '../settings/checkSources'
import { GenericGlyph } from './GenericGlyph'
import { GONE_LINE, rowLine, type PluginList } from './indexList'
import { permissionText } from './permissionCopy'
import { blockedLine } from './pluginText'
import { buttonStyle } from './styles'
import type { IndexPlugin, IndexView, PluginInstaller } from './types'

export const OFF_LINE = 'This copy of Hew does not reach the plugin list. Install from a file.'

const noteStyle: CSSProperties = { fontSize: '11px', lineHeight: 1.5, color: 'var(--text-faint, #888)', maxWidth: '36em' }
const listStyle: CSSProperties = { margin: '4px 0 0', paddingInlineStart: '18px', lineHeight: 1.5 }
const lineStyle: CSSProperties = { marginTop: '4px', color: 'var(--text-primary, #eee)', overflowWrap: 'anywhere' }

export const timeText = (at: number): string => new Date(at).toLocaleString()

/** The button that reads the list again: Retry after a failed first read,
 *  Check now before any read, else Refresh. */
export function refreshLabel(view: IndexView, fetching: boolean, error: string | null): 'Retry' | 'Check now' | 'Refresh' {
  if (view.state !== 'none') return 'Refresh'
  return !fetching && error !== null ? 'Retry' : 'Check now'
}

/** "Last checked {time}" for a list that has been read. */
export function LastChecked({ at }: { at: number }) {
  return (
    <span style={noteStyle}>
      Last checked <time dateTime={new Date(at).toISOString()}>{timeText(at)}</time>
    </span>
  )
}

/** What a list says about its last read: a stale or failed read, the first
 *  fetch under way, and a list nobody has checked yet. */
export function ListNotes({ view, fetching, error }: { view: IndexView; fetching: boolean; error: string | null }) {
  const none = view.state === 'none'
  return (
    <>
      {view.stale && view.fetchedAt !== undefined ? (
        <div role="status">Could not reach the plugin list. Showing the list from {timeText(view.fetchedAt)}.</div>
      ) : (
        error !== null && !fetching && <div role="status">{error}</div>
      )}
      {none && fetching && <div style={noteStyle}>Loading...</div>}
      {none && !fetching && error === null && <div style={noteStyle}>Hew has not checked the plugin list yet.</div>}
    </>
  )
}

/** A listed plugin's icon, or the generic glyph; no request without a hash,
 *  and without `mayFetch` only a cached icon is shown. */
export function ListedIcon({ installer, id, sha, mayFetch }: { installer: PluginInstaller; id: string; sha: string | undefined; mayFetch: boolean }) {
  const [url, setUrl] = useState<string | null>(null)
  useEffect(() => {
    if (sha === undefined) return
    let gone = false
    let made: string | null = null
    installer
      .indexIcon(id, mayFetch)
      .then((next) => {
        if (next === null) return
        if (gone) URL.revokeObjectURL(next)
        else {
          made = next
          setUrl(next)
        }
      })
      .catch(() => undefined)
    return () => {
      gone = true
      if (made !== null) URL.revokeObjectURL(made)
      setUrl(null)
    }
  }, [installer, id, sha, mayFetch])
  return url === null ? <GenericGlyph /> : <img src={url} alt="" width={32} height={32} style={{ flexShrink: 0, objectFit: 'contain' }} />
}

/** One plugin of the list that is not installed. */
export function ListedRow({
  installer,
  plugin,
  working,
  fetchIcons,
  gone,
  onInstall,
}: {
  installer: PluginInstaller
  plugin: IndexPlugin
  working: boolean
  /** `PluginList.fetchIcons`. */
  fetchIcons: boolean
  /** A press found this version could not be had (I31). */
  gone: boolean
  onInstall: (id: string, version: string) => void
}) {
  const { offer } = plugin
  const why = gone ? GONE_LINE : rowLine(offer)
  const disabled = working || gone || offer.kind !== 'install'
  return (
    <li
      data-plugin-listed={plugin.id}
      style={{
        display: 'flex',
        gap: '12px',
        alignItems: 'flex-start',
        padding: '10px 12px',
        border: '1px solid var(--border-hairline, rgba(128,128,128,0.25))',
        borderRadius: '8px',
      }}
    >
      <ListedIcon installer={installer} id={plugin.id} sha={plugin.iconSha256} mayFetch={fetchIcons} />
      <div style={{ flex: 1, minWidth: 0, overflowWrap: 'anywhere' }}>
        <div style={{ display: 'flex', alignItems: 'baseline', gap: '8px', flexWrap: 'wrap' }}>
          <span style={{ color: 'var(--text-primary, #eee)', fontWeight: 600 }}>{plugin.name}</span>
          <span style={noteStyle}>{plugin.version}</span>
        </div>
        <div style={noteStyle}>
          By {plugin.author.name} · {plugin.license}
        </div>
        <div style={{ marginTop: '4px' }}>{plugin.description}</div>
        <details style={{ marginTop: '6px' }}>
          <summary style={{ cursor: 'pointer' }}>What it can do</summary>
          <ul style={listStyle}>
            {plugin.permissions.map((p) => (
              <li key={p.name}>{p.text || permissionText(p.name)}</li>
            ))}
          </ul>
          {plugin.permissions.length === 0 && <div style={noteStyle}>It asks for no permissions.</div>}
          {plugin.optional.length > 0 && (
            <>
              <div style={{ ...noteStyle, marginTop: '4px' }}>May ask for later:</div>
              <ul style={listStyle}>
                {plugin.optional.map((p) => (
                  <li key={p.name}>{p.text || permissionText(p.name)}</li>
                ))}
              </ul>
            </>
          )}
          {plugin.warnings.map((w) => (
            <div key={w} style={lineStyle}>
              {w}
            </div>
          ))}
        </details>
        {why !== null && <div style={lineStyle}>{why}</div>}
        {offer.kind === 'blocked' && (
          <div style={lineStyle}>
            <div>{blockedLine(offer.reason ?? '')}</div>
            {offer.link !== undefined && <BlockLink href={offer.link} />}
          </div>
        )}
      </div>
      {offer.kind !== 'blocked' && (
        <button type="button" disabled={disabled} style={buttonStyle(disabled, !disabled)} onClick={() => onInstall(plugin.id, plugin.version)}>
          Install
        </button>
      )}
    </li>
  )
}

/** The list's own page about a block. */
export function BlockLink({ href }: { href: string }) {
  return (
    <>
      <style>{`.hew-plugin-link { color: var(--accent-base, #5b8cff); text-decoration: underline; }`}</style>
      <ExternalLink href={href} className="hew-plugin-link">
        Why it was blocked
      </ExternalLink>
    </>
  )
}

/** The section's header, switch, state lines and, as `children`, its rows. */
export function ListSection({ list, working, empty, children }: { list: PluginList; working: boolean; empty: string; children: ReactNode[] }) {
  const checks = useCheckSources()
  const { i18n } = useLingui()
  const { view, fetching, error, refresh } = list
  if (view === null) return null
  const off = view.state === 'off'
  const none = view.state === 'none'
  const label = refreshLabel(view, fetching, error)
  return (
    <section aria-label="Get plugins" style={{ display: 'flex', flexDirection: 'column', gap: '8px', marginTop: '8px' }}>
      <div style={{ display: 'flex', alignItems: 'center', gap: '8px', flexWrap: 'wrap' }}>
        <h3 style={{ margin: 0, fontSize: '13px', fontWeight: 600, color: 'var(--text-primary, #eee)', flex: 1 }}>Get plugins</h3>
        {!off && view.fetchedAt !== undefined && <LastChecked at={view.fetchedAt} />}
        {!off && (
          <button type="button" disabled={working} style={buttonStyle(working)} onClick={() => void refresh()}>
            {label}
          </button>
        )}
      </div>
      {off ? (
        <div style={noteStyle}>{OFF_LINE}</div>
      ) : (
        <>
          <label style={{ display: 'flex', alignItems: 'center', gap: '6px', cursor: 'pointer' }}>
            <input type="checkbox" role="switch" aria-label={i18n._(CHECK_SOURCES_LABEL)} checked={checks} onChange={(e) => setCheckSources(e.target.checked)} />
            <span>{i18n._(CHECK_SOURCES_LABEL)}</span>
          </label>
          <div style={noteStyle}>{i18n._(CHECK_SOURCES_HELP)}</div>
          <ListNotes view={view} fetching={fetching} error={error} />
          {!none && children.length === 0 && <div style={noteStyle}>{view.plugins.length === 0 ? 'No plugins are listed yet.' : empty}</div>}
          {!none && children.length > 0 && (
            <ul style={{ listStyle: 'none', margin: 0, padding: 0, display: 'flex', flexDirection: 'column', gap: '8px' }}>{children}</ul>
          )}
        </>
      )}
    </section>
  )
}
