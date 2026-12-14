/* oxlint-disable lingui/no-unlocalized-strings -- plugin install copy is English only until the feature graduates, and stays out of the catalogs. */
/**
 * The parts of an installed plugin's card, shared by Settings > Plugins and
 * the Shop Mode sheet. Everything a plugin wrote is cleaned before it is shown.
 */

import type { CSSProperties, ReactNode } from 'react'
import { noteStyle, RemoveControls, RollbackConfirm } from './confirmSheets'
import { GenericGlyph } from './GenericGlyph'
import { BlockLink } from './GetPlugins'
import { cardButton, cardLine, GONE_LINE, installedEntry, rollbackBlockedLine } from './indexList'
import { permissionText } from './permissionCopy'
import { blockedLine, cleanText } from './pluginText'
import type { usePluginRows } from './pluginRows'
import { buttonStyle } from './styles'
import { blockOf, type IndexView, type Listed, type PluginInstaller, type PluginManifest } from './types'

type Rows = ReturnType<typeof usePluginRows>
type InstalledListed = Extract<Listed, { kind: 'installed' }>

export const cardStyle: CSSProperties = {
  display: 'flex',
  gap: '12px',
  alignItems: 'flex-start',
  padding: '10px 12px',
  border: '1px solid var(--border-hairline, rgba(128,128,128,0.25))',
  borderRadius: '8px',
  background: 'var(--surface-bar, #202020)',
}

/** What the plugin list says of one installed row. */
export function cardState(view: IndexView | null, l: Listed) {
  const entry = l.kind === 'installed' ? installedEntry(view, l.installed.id) : undefined
  const block = l.kind === 'installed' ? blockOf(l.installed) : null
  const offer = entry?.offer
  const blocked = block !== null || offer?.kind === 'blocked' || offer?.kind === 'replace'
  const action = offer === undefined ? null : cardButton(offer)
  return { entry, block, offer, blocked, action }
}
type CardState = ReturnType<typeof cardState>

/** The blocked line and the offer's line. `said` is set when the card already
 *  says why it is blocked. */
export function OfferLines({ state, fromList, said = false }: { state: CardState; fromList: boolean; said?: boolean }) {
  const { offer, block, blocked } = state
  const link = offer?.link ?? block?.link
  const line = offer === undefined ? null : cardLine(offer, fromList)
  if (!blocked && line === null) return null
  return (
    <div data-plugin-offer="" style={{ marginTop: '4px', color: 'var(--text-primary, #eee)', overflowWrap: 'anywhere' }}>
      {blocked && !said && <div>{blockedLine(block?.reason ?? offer?.reason ?? '')}</div>}
      {blocked && link !== undefined && <BlockLink href={link} />}
      {line !== null && <div>{line}</div>}
    </div>
  )
}

/** The "What it can do" disclosure of an installed plugin. */
export function ManifestPermissions({ manifest }: { manifest: PluginManifest }) {
  return (
    <details style={{ marginTop: '6px' }}>
      <summary style={{ cursor: 'pointer' }}>What it can do</summary>
      <ul style={{ margin: '4px 0 0', paddingInlineStart: '18px', lineHeight: 1.5 }}>
        {(manifest.permissions ?? []).map((p) => (
          <li key={p}>{permissionText(p)}</li>
        ))}
      </ul>
      {(manifest.permissions ?? []).length === 0 && <div style={noteStyle}>It asks for no permissions.</div>}
      {(manifest.optionalPermissions ?? []).length > 0 && (
        <>
          <div style={{ ...noteStyle, marginTop: '4px' }}>May ask for later:</div>
          <ul style={{ margin: 0, paddingInlineStart: '18px', lineHeight: 1.5 }}>
            {(manifest.optionalPermissions ?? []).map((p) => (
              <li key={p}>{permissionText(p)}</li>
            ))}
          </ul>
        </>
      )}
    </details>
  )
}

/** The card's way forward and back: the offer's button and Roll back, with
 *  the question Roll back asks. `children` sit between the two buttons. */
export function CardChanges({ rows, row, state, children }: { rows: Rows; row: InstalledListed; state: CardState; children?: ReactNode }) {
  const { rollingBack, setRollingBack, working, run, stageListed, askRollback, installer } = rows
  const id = row.installed.id
  const previousBlocked = state.entry?.previousBlocked === true
  const { action } = state
  const gone = rows.list.isGone(id, state.offer)
  const held = working || gone
  return (
    <>
      {rollingBack !== null && rollingBack.id === id && (
        <RollbackConfirm
          id={rollingBack.id}
          version={rollingBack.version}
          lines={rollingBack.lines}
          showsWindows={rollingBack.showsWindows}
          onKeep={() => setRollingBack(null)}
          onRollBack={() => {
            const { id: target, shown } = rollingBack
            setRollingBack(null)
            void run(async () => void (await installer.rollback(target, shown)), target)
          }}
        />
      )}
      {previousBlocked && row.previous_version !== null && (
        <div style={{ ...noteStyle, marginTop: '4px' }}>{rollbackBlockedLine(row.previous_version)}</div>
      )}
      {gone && <div style={{ marginTop: '4px', color: 'var(--text-primary, #eee)' }}>{GONE_LINE}</div>}
      <div style={{ display: 'flex', gap: '8px', marginTop: '8px', flexWrap: 'wrap' }}>
        {action !== null && (
          <button type="button" disabled={held} style={buttonStyle(held, !held)} onClick={() => void stageListed(id, action.version)}>
            {action.label}
          </button>
        )}
        {children}
        {row.previous_version !== null && (
          <button type="button" disabled={previousBlocked} style={buttonStyle(previousBlocked)} onClick={() => void askRollback(row.installed)}>
            Roll back to {row.previous_version}
          </button>
        )}
      </div>
    </>
  )
}

/** The on/off switch. */
export function EnableSwitch({ rows, row, name, state }: { rows: Rows; row: InstalledListed; name: string; state: CardState }) {
  const { askToggle } = rows
  return (
    <label style={{ display: 'flex', alignItems: 'center', gap: '6px', cursor: 'pointer' }}>
      <input
        type="checkbox"
        role="switch"
        aria-label={`Turn ${name} on or off`}
        checked={row.installed.enabled}
        // A blocked plugin turns off and not on.
        disabled={state.blocked && !row.installed.enabled}
        onChange={(e) => void askToggle(row, e.target.checked)}
      />
      <span>{row.installed.enabled ? 'On' : 'Off'}</span>
    </label>
  )
}

/** The on/off switch and Uninstall. */
export function CardControls({
  rows,
  installer,
  row,
  name,
  state,
}: {
  rows: Rows
  installer: PluginInstaller
  row: InstalledListed
  name: string
  state: CardState
}) {
  return (
    <div style={{ display: 'flex', flexDirection: 'column', gap: '8px', alignItems: 'flex-end' }}>
      <EnableSwitch rows={rows} row={row} name={name} state={state} />
      <Uninstall rows={rows} installer={installer} id={row.installed.id} label={name} />
    </div>
  )
}

/** "Uninstall": the web asks here, the desktop shell in its own dialog. */
export function Uninstall({ rows, installer, id, label }: { rows: Rows; installer: PluginInstaller; id: string; label: string }) {
  const { confirming, setConfirming, askRemove, remove } = rows
  return (
    <RemoveControls
      id={id}
      label={label}
      confirming={confirming === id}
      onAsk={() => (installer.tier === 'web' ? askRemove(id) : void remove(id))}
      onKeep={() => setConfirming(null)}
      onRemove={() => void remove(id)}
    />
  )
}

/** What is said of an install Hew cannot read. */
export const unreadableLine = (reason: string): string => `Hew cannot read this plugin (${cleanText(reason, 200)}). It is left as it is. You can remove it.`

/** An install Hew cannot read, which can only be removed. */
export function UnreadableCard({ rows, installer, id, reason }: { rows: Rows; installer: PluginInstaller; id: string; reason: string }) {
  return (
    <li data-plugin-row={id} style={cardStyle}>
      <GenericGlyph />
      <div style={{ flex: 1, minWidth: 0 }}>
        <div style={{ color: 'var(--text-primary, #eee)', overflowWrap: 'anywhere' }}>{id}</div>
        <div style={noteStyle}>{unreadableLine(reason)}</div>
      </div>
      <Uninstall rows={rows} installer={installer} id={id} label={id} />
    </li>
  )
}
