/**
 * The detail pane for a plugin of the Hew plugin list (D24, listed): its
 * by-line, description, the action for its offer, what it can do, and the
 * homepage. The list names no source address, so there is no source line.
 */

import { t } from '@lingui/core/macro'
import type { ReactNode } from 'react'
import { ExternalLink } from '../panels/library/ExternalLink'
import { permissionText } from './permissionCopy'
import { noteStyle } from './confirmSheets'
import { BlockLink, ListedIcon } from './GetPlugins'
import { cardButton, cardLine, goneLine, rowLine, stageable } from './indexList'
import type { ListedEntry } from './listedState'
import { listedByLine } from './listedState'
import { blockedLine, cleanText, MAX_DESCRIPTION_SHOWN, MAX_NAME_CHARS } from './pluginText'
import { cardWarnings, useWindowWarning } from './windowWarningParts'
import { buttonStyle } from './styles'
import type { IndexOffer, IndexPlugin, PermissionLine, PluginInstaller } from './types'

/** The line that says why a listed plugin cannot be had as it stands. An
 *  installed copy speaks first with its own sentence (`cardLine`). */
function paneLine(offer: IndexOffer, installed: boolean): string | null {
  if (installed) {
    const own = cardLine(offer, false)
    if (own !== null) return own
  }
  return rowLine(offer)
}

function Permissions({ plugin }: { plugin: IndexPlugin }) {
  const names = (lines: PermissionLine[]): ReactNode => (
    <ul>
      {lines.map((p) => (
        <li key={p.name}><bdi>{permissionText(p.name, p.text)}</bdi></li>
      ))}
    </ul>
  )
  return (
    <div>
      <h3>
        {t`What it can do`}
      </h3>
      {plugin.permissions.length === 0 ? (
        <div style={noteStyle}>
          {t`It asks for no permissions.`}
        </div>
      ) : (
        names(plugin.permissions)
      )}
      {plugin.optional.length > 0 && (
        <>
          <div style={{ ...noteStyle, marginTop: '4px' }}>
            {t`May ask for later:`}
          </div>
          {names(plugin.optional)}
        </>
      )}
    </div>
  )
}

export function ListedPane({
  entry,
  installer,
  fetchIcons,
  onInstall,
}: {
  entry: ListedEntry
  installer: PluginInstaller
  fetchIcons: boolean
  onInstall: (id: string, version: string) => void
}) {
  const { plugin, offer, installed, gone, held } = entry
  const name = cleanText(plugin.name, MAX_NAME_CHARS)
  const warning = useWindowWarning()
  const line = offer === undefined ? null : paneLine(offer, installed)
  const action = offer === undefined ? null : cardButton(offer)
  const cannot = !installed && (offer?.kind === 'needsHew' || offer?.kind === 'needsPlugin' || offer?.kind === 'unreadable')
  return (
    <>
      <div className="hwplg-cell">
        <ListedIcon installer={installer} id={plugin.id} sha={plugin.iconSha256} mayFetch={fetchIcons} />
        <div>
          <div className="hwplg-name"><bdi>{name}</bdi></div>
          <div className="hwplg-faint">{listedByLine(plugin)}</div>
        </div>
      </div>
      {plugin.description !== '' && <div>{cleanText(plugin.description, MAX_DESCRIPTION_SHOWN)}</div>}
      {gone && <div>{goneLine()}</div>}
      {offer?.kind === 'blocked' && (
        <div>
          <div>{blockedLine(offer.reason ?? '')}</div>
          {offer.link !== undefined && <BlockLink href={offer.link} />}
        </div>
      )}
      {line !== null && <div>{line}</div>}
      {cardWarnings(plugin.warnings, warning).map((w) => (
        <div key={w}>{w}</div>
      ))}
      {action !== null ? (
        <button type="button" disabled={held} style={buttonStyle(held, !held)} onClick={() => onInstall(plugin.id, action.version)}>
          {action.label}
        </button>
      ) : stageable(offer) && offer.kind === 'install' ? (
        <button type="button" disabled={held} style={buttonStyle(held, !held)} onClick={() => onInstall(plugin.id, offer.version)}>
          {t`Install`}
        </button>
      ) : cannot ? (
        <button type="button" disabled style={buttonStyle(true)}>
          {t`Install`}
        </button>
      ) : null}
      <Permissions plugin={plugin} />
      {plugin.homepage !== undefined && (
        <ExternalLink href={plugin.homepage} className="hwplg-link">
          {t`Homepage`}
        </ExternalLink>
      )}
    </>
  )
}
