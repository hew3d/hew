/**
 * The parts of an installed plugin's card, shared by Settings > Plugins and
 * the Shop Mode sheet. Everything a plugin wrote is cleaned before it is shown.
 */

import { Fragment, type CSSProperties, type ReactNode } from 'react'
import { t } from '@lingui/core/macro'
import { Trans } from '@lingui/react/macro'
import { noteStyle, RemoveControls, RollbackConfirm } from './confirmSheets'
import { GenericGlyph } from './GenericGlyph'
import { BlockLink } from './GetPlugins'
import { cardButton, cardLine, goneLine, installedEntry, rollbackBlockedLine } from './indexList'
import { permissionText, withoutNetwork } from './permissionCopy'
import { blockedLine, cleanText } from './pluginText'
import type { usePluginRows } from './pluginRows'
import { enabledDependents } from './requires'
import { buttonStyle } from './styles'
import { blockOf, type IndexView, type Listed, type PluginInstaller, type PluginManifest, type RollbackBlock } from './types'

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

/** The Roll back button's words, with the version it goes back to. */
function RollBackTo({ version }: { version: string }) {
  return t`Roll back to ${version}`
}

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
      <summary style={{ cursor: 'pointer' }}>
        {t`What it can do`}
      </summary>
      <ul style={{ margin: '4px 0 0', paddingInlineStart: '18px', lineHeight: 1.5 }}>
        {withoutNetwork(manifest.permissions).map((p) => (
          <li key={p}>{permissionText(p)}</li>
        ))}
      </ul>
      {withoutNetwork(manifest.permissions).length === 0 && (
        <div style={noteStyle}>
          {t`It asks for no permissions.`}
        </div>
      )}
      {withoutNetwork(manifest.optionalPermissions).length > 0 && (
        <>
          <div style={{ ...noteStyle, marginTop: '4px' }}>
            {t`May ask for later:`}
          </div>
          <ul style={{ margin: 0, paddingInlineStart: '18px', lineHeight: 1.5 }}>
            {withoutNetwork(manifest.optionalPermissions).map((p) => (
              <li key={p}>{permissionText(p)}</li>
            ))}
          </ul>
        </>
      )}
    </details>
  )
}

/** The kept copy's button, shown where the list offers none. */
function UpdateTo({ version }: { version: string }) {
  return t`Update to ${version}`
}

/** What is said beside the kept copy's button when it would fail for a reason
 *  other than the list's block. Null when the list's own line already says
 *  that of the same version. */
function keptReason(
  block: Exclude<RollbackBlock, { reason: 'blocked' }>,
  version: string,
  offer: CardState['offer'],
  nameOf: (id: string) => string,
): string | null {
  switch (block.reason) {
    case 'needs_hew': {
      if (offer?.kind === 'current' && offer.newer === version) return null
      const newer = version
      return t`Version ${newer} needs a newer Hew.`
    }
    case 'needs_plugin': {
      if (offer?.kind === 'needsPlugin' && offer.version === version) return null
      const names = block.names.map(nameOf).join(', ')
      return t`Version ${version} needs ${names}.`
    }
    case 'command_name_taken': {
      const name = cleanText(block.name, 256)
      return t`Cannot update: command name "${name}" is taken.`
    }
    case 'dependency_cycle':
      return t`Cannot update: its newer version and another plugin need each other.`
  }
}

/** What is said beside a Roll back that would fail for a reason other than
 *  the list's block. */
function rollbackReason(block: Exclude<RollbackBlock, { reason: 'blocked' }>, nameOf: (id: string) => string): string {
  switch (block.reason) {
    case 'needs_hew':
      return t`Cannot roll back: needs a newer Hew.`
    case 'needs_plugin': {
      const names = block.names.map(nameOf).join(', ')
      return t`Cannot roll back: needs ${names}.`
    }
    case 'command_name_taken': {
      const name = cleanText(block.name, 256)
      return t`Cannot roll back: command name "${name}" is taken.`
    }
    case 'dependency_cycle':
      return t`Cannot roll back: its earlier version and another plugin need each other.`
  }
}

/** The card's way forward and back: the offer's button, or else the newer
 *  kept copy's, and Roll back, with the question the swap asks. `children`
 *  sit between the two buttons. */
export function CardChanges({ rows, row, state, children }: { rows: Rows; row: InstalledListed; state: CardState; children?: ReactNode }) {
  const { rollingBack, setRollingBack, working, running, rollBack, stageListed, askRollback, nameOf } = rows
  const id = row.installed.id
  const block = row.rollback_block ?? null
  const previousBlocked = state.entry?.previousBlocked === true || block?.reason === 'blocked'
  const { action } = state
  // The list's button wins: the kept copy is offered only where there is none.
  const newer = action === null ? (row.kept_newer_version ?? null) : null
  const version = row.previous_version ?? newer
  // `blocked` is said by the list's own line above.
  const stopped = block === null || block.reason === 'blocked' || previousBlocked ? null : block
  const noSwap = previousBlocked || stopped !== null || running
  const reason =
    stopped === null || version === null
      ? null
      : newer !== null
        ? keptReason(stopped, newer, state.offer, nameOf)
        : rollbackReason(stopped, nameOf)
  const gone = rows.list.isGone(id, state.offer)
  const held = working || gone
  // Not every browser focuses a pressed button (Safari), and the question
  // gives the focus back to what had it.
  const ask = (button: HTMLButtonElement) => {
    button.focus()
    void askRollback(row.installed)
  }
  return (
    <>
      {rollingBack !== null && rollingBack.id === id && (
        <RollbackConfirm
          id={rollingBack.id}
          version={rollingBack.version}
          update={rollingBack.update}
          lines={rollingBack.lines}
          showsWindows={rollingBack.showsWindows}
          onKeep={() => setRollingBack(null)}
          onRollBack={() => {
            const { id: target, shown } = rollingBack
            setRollingBack(null)
            void rollBack(target, shown)
          }}
        />
      )}
      {previousBlocked && version !== null && <div style={{ ...noteStyle, marginTop: '4px' }}>{rollbackBlockedLine(version)}</div>}
      {reason !== null && <div style={{ ...noteStyle, marginTop: '4px', overflowWrap: 'anywhere' }}>{reason}</div>}
      {gone && <div style={{ marginTop: '4px', color: 'var(--text-primary, #eee)' }}>{goneLine()}</div>}
      <div style={{ display: 'flex', gap: '8px', marginTop: '8px', flexWrap: 'wrap' }}>
        {action !== null && (
          <button type="button" disabled={held} style={buttonStyle(held, !held)} onClick={() => void stageListed(id, action.version)}>
            {action.label}
          </button>
        )}
        {newer !== null && (
          <button
            type="button"
            data-kept-update={id}
            disabled={noSwap || held}
            style={buttonStyle(noSwap || held, !(noSwap || held))}
            onClick={(e) => ask(e.currentTarget)}
          >
            <UpdateTo version={newer} />
          </button>
        )}
        {children}
        {row.previous_version !== null && (
          <button type="button" data-rollback={id} disabled={noSwap} style={buttonStyle(noSwap)} onClick={(e) => ask(e.currentTarget)}>
            <RollBackTo version={row.previous_version} />
          </button>
        )}
      </div>
    </>
  )
}

/** The on/off switch, and what a plugin that cannot be turned on needs. */
export function EnableSwitch({ rows, row, name, state }: { rows: Rows; row: InstalledListed; name: string; state: CardState }) {
  const { askToggle, nameOf } = rows
  const on = row.installed.enabled
  // A blocked plugin, or one without what it requires, turns off and not on.
  const block = on ? null : (row.enable_block ?? null)
  const needed = block?.names.map(nameOf).join(', ') ?? ''
  const wrongVersion = block?.wrong_version.map(nameOf).join(', ') ?? ''
  return (
    <div>
      <label style={{ display: 'flex', alignItems: 'center', gap: '6px', whiteSpace: 'nowrap', cursor: 'pointer' }}>
        <input
          type="checkbox"
          role="switch"
          aria-label={t`Turn ${name} on or off`}
          checked={on}
          disabled={!on && (state.blocked || block !== null)}
          onChange={(e) => void askToggle(row, e.target.checked)}
        />
        <span>{on ? t`On` : t`Off`}</span>
      </label>
      {block !== null && block.names.length > 0 && (
        <div style={{ ...noteStyle, overflowWrap: 'anywhere' }}>
          {t`Needs ${needed}`}
        </div>
      )}
      {block !== null && block.wrong_version.length > 0 && (
        <div style={{ ...noteStyle, overflowWrap: 'anywhere' }}>
          {t`Needs a different version of ${wrongVersion}`}
        </div>
      )}
    </div>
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
  const { confirming, setConfirming, askRemove, remove, items, nameOf } = rows
  const dependents = enabledDependents(items ?? [], id)
  return (
    <RemoveControls
      id={id}
      label={label}
      dependents={dependents.map(nameOf)}
      confirming={confirming === id}
      onAsk={() => (installer.tier === 'web' ? askRemove(id) : void remove(id))}
      onKeep={() => setConfirming(null)}
      onRemove={() => void remove(id, dependents.length > 0 ? dependents : undefined)}
    />
  )
}

/** The refusal at the top of a screen. The plugins an install needs are
 *  named, and with `onOpen`, one the plugin list has is a link to its card.
 *  A screen that leaves some listed plugins without a card says so with
 *  `hasCard`. */
export function Refusal({ rows, onOpen, hasCard }: { rows: Rows; onOpen?: (id: string) => void; hasCard?: (id: string) => boolean }) {
  const { error, missing, list, nameOf } = rows
  if (missing === undefined) return <>{error}</>
  const listed = list.view === null || list.view.state === 'off' ? [] : list.view.plugins
  const names = (
    <>
      {missing.map((id, i) => (
        <Fragment key={id}>
          {i > 0 && ', '}
          {onOpen !== undefined && listed.some((p) => p.id === id) && (hasCard?.(id) ?? true) ? (
            <a
              href="#"
              style={{ color: 'var(--accent-base, #5b8cff)', textDecoration: 'underline' }}
              onClick={(e) => {
                e.preventDefault()
                onOpen(id)
              }}
            >
              {nameOf(id)}
            </a>
          ) : (
            nameOf(id)
          )}
        </Fragment>
      ))}
    </>
  )
  return (
    <Trans>This needs other plugins first: {names}.</Trans>
  )
}

/** What is said of an install Hew cannot read. */
export function unreadableLine(reason: string): string {
  const why = cleanText(reason, 200)
  return t`Hew cannot read this plugin (${why}). It is left as it is. You can remove it.`
}

/** An install Hew cannot read, which can only be removed. */
export function UnreadableCard({ rows, installer, id, reason }: { rows: Rows; installer: PluginInstaller; id: string; reason: string }) {
  return (
    <li data-plugin-row={id} tabIndex={-1} style={cardStyle}>
      <GenericGlyph />
      <div style={{ flex: 1, minWidth: 0 }}>
        <div style={{ color: 'var(--text-primary, #eee)', overflowWrap: 'anywhere' }}>{id}</div>
        <div style={noteStyle}>{unreadableLine(reason)}</div>
      </div>
      <Uninstall rows={rows} installer={installer} id={id} label={id} />
    </li>
  )
}
