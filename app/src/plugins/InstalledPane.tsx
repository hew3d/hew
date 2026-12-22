/** The detail pane for the selected installed plugin. */

import type { ReactNode } from 'react'
import { t } from '@lingui/core/macro'
import { EnableSwitch, OfferLines, Uninstall, unreadableLine } from './cardParts'
import { noteStyle } from './confirmSheets'
import { FolderState, PageProblems } from './folderParts'
import { PluginIcon } from './InstalledView'
import { goneLine } from './indexList'
import { runLines } from './paneData'
import { permissionText, withoutNetwork } from './permissionCopy'
import { sourceLine } from './PluginDetail'
import type { usePluginRows } from './pluginRows'
import { byLine, type SideItem } from './sideItems'
import { buttonStyle } from './styles'
import { shortWindowWarning, useWindowWarning } from './windowWarningParts'
import type { PluginManifest } from './types'

type Rows = ReturnType<typeof usePluginRows>

/** The Details button's name for the plugin it opens. */
function detailsOf(name: string): string {
  return t`Details of ${name}`
}

/** The offer's line: the version the Hew plugin list has. */
function OnListLine({ version }: { version: string }) {
  return t`Version ${version} is on the Hew plugin list.`
}

function Permissions({ manifest }: { manifest: PluginManifest }) {
  const required = withoutNetwork(manifest.permissions)
  const optional = withoutNetwork(manifest.optionalPermissions)
  const list = (names: string[]): ReactNode => (
    <ul>
      {names.map((p) => (
        <li key={p}>{permissionText(p)}</li>
      ))}
    </ul>
  )
  return (
    <div>
      <h3>
        {t`What it can do`}
      </h3>
      {required.length === 0 ? (
        <div style={noteStyle}>
          {t`It asks for no permissions.`}
        </div>
      ) : (
        list(required)
      )}
      {optional.length > 0 && (
        <>
          <div style={{ ...noteStyle, marginTop: '4px' }}>
            {t`May ask for later:`}
          </div>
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
  const windowWarning = useWindowWarning()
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
  const windowLine = (listed.manifest.contributes?.windows?.length ?? 0) > 0 ? shortWindowWarning(windowWarning) : null
  return (
    <>
      <div className="hwplg-cell">
        <PluginIcon url={rows.icons[id]} />
        <div>
          <div className="hwplg-name"><bdi>{facts.name}</bdi></div>
          <div className="hwplg-faint">{byLine(item)}</div>
        </div>
      </div>
      {facts.description !== '' && <div><bdi>{facts.description}</bdi></div>}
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
          <div style={{ marginBottom: '6px' }}>
            <OnListLine version={action.version} />
          </div>
          <button type="button" disabled={held} style={buttonStyle(held, !held)} onClick={() => void rows.stageListed(id, action.version)}>
            {action.label}
          </button>
        </div>
      )}
      {gone && <div>{goneLine()}</div>}
      <OfferLines state={card} fromList={listed.installed.source.kind === 'index'} said={item.run?.kind === 'blocked'} />
      <Permissions manifest={listed.manifest} />
      {windowLine !== null && <div style={{ marginTop: '4px', color: 'var(--status-warning, #e8c84a)' }}>{windowLine}</div>}
      <div className="hwplg-faint">{sourceLine(listed.installed.source)}</div>
      <div className="hwplg-actions">
        <button type="button" data-plugin-details={id} aria-label={detailsOf(facts.name)} style={buttonStyle()} onClick={() => onDetails(id)}>
          {t`Details`}
        </button>
        {uninstall}
      </div>
    </>
  )
}
