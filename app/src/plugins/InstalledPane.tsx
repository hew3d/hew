/* oxlint-disable lingui/no-unlocalized-strings -- plugin copy; English only until the feature graduates. */
/** The detail pane for the selected installed plugin. */

import type { ReactNode } from 'react'
import { EnableSwitch, OfferLines, Uninstall, unreadableLine } from './cardParts'
import { noteStyle } from './confirmSheets'
import { FolderState, PageProblems } from './folderParts'
import { PluginIcon } from './InstalledView'
import { GONE_LINE } from './indexList'
import { runLines } from './paneData'
import { permissionText } from './permissionCopy'
import { sourceLine } from './PluginDetail'
import type { usePluginRows } from './pluginRows'
import { byLine, type SideItem } from './sideItems'
import { buttonStyle } from './styles'
import type { PluginManifest } from './types'

type Rows = ReturnType<typeof usePluginRows>

function Permissions({ manifest }: { manifest: PluginManifest }) {
  const required = manifest.permissions ?? []
  const optional = manifest.optionalPermissions ?? []
  const list = (names: string[]): ReactNode => (
    <ul>
      {names.map((p) => (
        <li key={p}>{permissionText(p)}</li>
      ))}
    </ul>
  )
  return (
    <div>
      <h3>What it can do</h3>
      {required.length === 0 ? <div style={noteStyle}>It asks for no permissions.</div> : list(required)}
      {optional.length > 0 && (
        <>
          <div style={{ ...noteStyle, marginTop: '4px' }}>May ask for later:</div>
          {list(optional)}
        </>
      )}
    </div>
  )
}

export function InstalledPane({
  rows,
  item,
  devMode,
  problem,
  pageReferences,
  onReview,
  onDetails,
}: {
  rows: Rows
  item: SideItem
  devMode: boolean | null
  problem: string | undefined
  pageReferences: string[] | undefined
  onReview: (id: string) => Promise<void>
  onDetails: (id: string) => void
}) {
  const { listed, facts, id, card } = item
  const uninstall = <Uninstall rows={rows} installer={rows.installer} id={id} label={facts.name} />
  if (listed.kind !== 'installed') {
    return (
      <>
        <div className="hwplg-name">{id}</div>
        <div>{unreadableLine(listed.reason)}</div>
        {uninstall}
      </>
    )
  }
  const { action } = card
  const gone = rows.list.isGone(id, card.offer)
  const held = rows.working || gone
  return (
    <>
      <div className="hwplg-cell">
        <PluginIcon url={rows.icons[id]} />
        <div>
          <div className="hwplg-name">{facts.name}</div>
          <div className="hwplg-faint">{byLine(item)}</div>
        </div>
      </div>
      {facts.description !== '' && <div>{facts.description}</div>}
      <div className="hwplg-status">
        <div>
          {item.run !== null && (
            <div data-plugin-run="">
              {runLines(item.run).map((line) => (
                <div key={line}>{line}</div>
              ))}
            </div>
          )}
        </div>
        <EnableSwitch rows={rows} row={listed} name={facts.name} state={card} />
      </div>
      <FolderState rows={rows} row={listed} devMode={devMode} problem={problem} onReview={onReview} />
      <PageProblems references={pageReferences} />
      {action !== null && (
        <div>
          <div style={{ marginBottom: '6px' }}>Version {action.version} is on the Hew plugin list.</div>
          <button type="button" disabled={held} style={buttonStyle(held, !held)} onClick={() => void rows.stageListed(id, action.version)}>
            {action.label}
          </button>
        </div>
      )}
      {gone && <div>{GONE_LINE}</div>}
      <OfferLines state={card} fromList={listed.installed.source.kind === 'index'} said={item.run?.kind === 'blocked'} />
      <Permissions manifest={listed.manifest} />
      <div className="hwplg-faint">{sourceLine(listed.installed.source)}</div>
      <div className="hwplg-actions">
        <button type="button" data-plugin-details={id} aria-label={`Details of ${facts.name}`} style={buttonStyle()} onClick={() => onDetails(id)}>
          Details
        </button>
        {uninstall}
      </div>
    </>
  )
}
