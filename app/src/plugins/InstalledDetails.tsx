/* oxlint-disable lingui/no-unlocalized-strings -- plugin copy; English only until the feature graduates. */
/**
 * The Details page inside the Library window: the way back, the plugin's
 * controls, and `PluginDetail`'s tabs.
 */

import { useEffect, useRef } from 'react'
import { CardChanges, CardControls, OfferLines } from './cardParts'
import type { PaneData } from './paneData'
import { PluginDetail } from './PluginDetail'
import { optionalLock } from './pluginPaneState'
import type { usePluginRows } from './pluginRows'
import { byLine, type SideItem } from './sideItems'

type Rows = ReturnType<typeof usePluginRows>

export function InstalledDetails({
  rows,
  item,
  data,
  devMode,
  backTitle,
  onBack,
  onBusyChange,
}: {
  rows: Rows
  item: SideItem
  data: PaneData
  devMode: boolean | null
  backTitle: string
  onBack: () => void
  onBusyChange: (busy: boolean) => void
}) {
  const back = useRef<HTMLButtonElement>(null)
  useEffect(() => back.current?.focus(), [])
  const { listed, facts, id, card } = item
  if (listed.kind !== 'installed') return null
  return (
    <>
      <button ref={back} type="button" className="hwplg-link" onClick={onBack}>
        ‹ {backTitle}
      </button>
      <div className="hwplg-status" style={{ alignItems: 'flex-start' }}>
        <div>
          <div className="hwplg-name">{facts.name}</div>
          <div className="hwplg-faint">{byLine(item)}</div>
        </div>
        <CardControls rows={rows} installer={rows.installer} row={listed} name={facts.name} state={card} />
      </div>
      <OfferLines state={card} fromList={listed.installed.source.kind === 'index'} said={item.run?.kind === 'blocked'} />
      <div>
        <CardChanges rows={rows} row={listed} state={card} />
      </div>
      <PluginDetail
        headless
        row={listed}
        installer={rows.installer}
        lang={rows.langs[id]}
        data={data}
        run={item.run}
        lockReason={optionalLock(listed, devMode, data.hostStates()?.[id])}
        onClose={onBack}
        onChanged={rows.refresh}
        onBusyChange={onBusyChange}
      />
    </>
  )
}
