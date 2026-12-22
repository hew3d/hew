/** The sidebar of the Library window's Plugins side. */

import { i18n, type MessageDescriptor } from '@lingui/core'
import { msg, t } from '@lingui/core/macro'
import type { InstalledView } from './installedFilter'

export const VIEW_TITLES: Record<InstalledView, MessageDescriptor> = {
  all: msg`Installed plugins`,
  updates: msg`Updates`,
  attention: msg`Needs attention`,
  developer: msg`Developer folders`,
}

const ROWS: { view: InstalledView; label: MessageDescriptor; warns: boolean }[] = [
  { view: 'all', label: msg`All`, warns: false },
  { view: 'updates', label: msg`Updates`, warns: true },
  { view: 'attention', label: msg`Needs attention`, warns: true },
  { view: 'developer', label: msg`Developer folders`, warns: false },
]

function Row({ label, current, onSelect, children }: { label: string; current: boolean; onSelect: () => void; children?: React.ReactNode }) {
  return (
    <button type="button" className={`hwlib__cat-row${current ? ' hwlib__cat-row--active' : ''}`} aria-current={current ? 'true' : undefined} onClick={onSelect}>
      <span>{label}</span> {children}
    </button>
  )
}

export function PluginsSidebar({
  view,
  counts,
  showDeveloper,
  listCount,
  listWarning,
  installDisabled,
  onSelect,
  onInstallFile,
}: {
  view: InstalledView | 'list'
  counts: Record<InstalledView, number>
  showDeveloper: boolean
  /** How many plugins the list holds; null shows no number. */
  listCount: number | null
  listWarning: boolean
  installDisabled: boolean
  onSelect: (view: InstalledView | 'list') => void
  onInstallFile: () => void
}) {
  return (
    <>
      <div className="hwlib__section-label">
        {t`Installed`}
      </div>
      <div className="hwlib__cat-list">
        {ROWS.filter((r) => r.view !== 'developer' || showDeveloper).map((r) => (
          <Row key={r.view} label={i18n._(r.label)} current={view === r.view} onSelect={() => onSelect(r.view)}>
            <span className="hwlib__cat-count" data-tone={r.warns && counts[r.view] > 0 ? 'warning' : undefined}>
              {counts[r.view]}
            </span>
          </Row>
        ))}
      </div>
      <div className="hwlib__section-label">
        {t`Get plugins`}
      </div>
      <div className="hwlib__cat-list">
        <Row label={t`Hew plugin list`} current={view === 'list'} onSelect={() => onSelect('list')}>
          {listWarning ? (
            <span className="hwlib__cat-count" data-tone="warning">
              ⚠
            </span>
          ) : (
            listCount !== null && <span className="hwlib__cat-count">{listCount}</span>
          )}
        </Row>
      </div>
      <button type="button" className="hwplg-link" disabled={installDisabled} onClick={onInstallFile}>
        {t`Install from a file…`}
      </button>
    </>
  )
}
