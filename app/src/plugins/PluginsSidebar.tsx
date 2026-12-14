/* oxlint-disable lingui/no-unlocalized-strings -- plugin copy; English only until the feature graduates. */
/** The sidebar of the Library window's Plugins side. */

import type { InstalledView } from './installedFilter'

export const VIEW_TITLES: Record<InstalledView, string> = {
  all: 'Installed plugins',
  updates: 'Updates',
  attention: 'Needs attention',
  developer: 'Developer folders',
}

const ROWS: { view: InstalledView; label: string; warns: boolean }[] = [
  { view: 'all', label: 'All', warns: false },
  { view: 'updates', label: 'Updates', warns: true },
  { view: 'attention', label: 'Needs attention', warns: true },
  { view: 'developer', label: 'Developer folders', warns: false },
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
      <div className="hwlib__section-label">Installed</div>
      <div className="hwlib__cat-list">
        {ROWS.filter((r) => r.view !== 'developer' || showDeveloper).map((r) => (
          <Row key={r.view} label={r.label} current={view === r.view} onSelect={() => onSelect(r.view)}>
            <span className="hwlib__cat-count" data-tone={r.warns && counts[r.view] > 0 ? 'warning' : undefined}>
              {counts[r.view]}
            </span>
          </Row>
        ))}
      </div>
      <div className="hwlib__section-label">Get plugins</div>
      <div className="hwlib__cat-list">
        <Row label="Hew plugin list" current={view === 'list'} onSelect={() => onSelect('list')}>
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
        Install from a file…
      </button>
    </>
  )
}
