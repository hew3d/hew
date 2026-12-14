/* oxlint-disable lingui/no-unlocalized-strings -- plugin copy; English only until the feature graduates. */
/**
 * The installed plugins in the Library window: the header's chips, form toggle
 * and Install…, then list rows or grid tiles, or what is said instead.
 */

import { useEffect, useRef, type ReactNode } from 'react'
import { EnableSwitch, unreadableLine } from './cardParts'
import { GenericGlyph } from './GenericGlyph'
import type { Chip } from './installedFilter'
import { runLines } from './paneData'
import type { usePluginRows } from './pluginRows'
import { sourceShort, updateMarkText, type SideItem } from './sideItems'
import { buttonStyle } from './styles'
import type { ViewForm } from './viewForm'

type Rows = ReturnType<typeof usePluginRows>

const INTRO = 'Plugins are add-ons made by other people. A plugin that is turned on runs in a sandbox, and can do only what you allowed when you installed it.'

const GRID = 'Grid view'
const LIST = 'List view'

export interface InstallChoice {
  label: string
  run: () => void
}

const CHIPS: { chip: Chip; label: string }[] = [
  { chip: 'all', label: 'All' },
  { chip: 'on', label: 'On' },
  { chip: 'off', label: 'Off' },
]

/** "Install…": a menu of the ways to install; where there is only one and
 *  `menu` is false, the button does it. */
function InstallButton({
  choices,
  menu,
  disabled,
  open,
  setOpen,
}: {
  choices: InstallChoice[]
  menu: boolean
  disabled: boolean
  open: boolean
  setOpen: (open: boolean) => void
}) {
  const wrap = useRef<HTMLDivElement>(null)
  useEffect(() => {
    if (!open) return
    const outside = (e: PointerEvent): void => {
      if (!wrap.current?.contains(e.target as Node)) setOpen(false)
    }
    window.addEventListener('pointerdown', outside, true)
    return () => window.removeEventListener('pointerdown', outside, true)
  }, [open, setOpen])
  return (
    <div ref={wrap} className="hwplg-menu-wrap">
      <button
        type="button"
        disabled={disabled}
        aria-haspopup={menu ? 'true' : undefined}
        aria-expanded={menu ? open : undefined}
        style={buttonStyle(disabled)}
        onClick={() => (menu ? setOpen(!open) : choices[0].run())}
      >
        Install…
      </button>
      {menu && open && (
        <div className="hwplg-menu">
          {choices.map((c) => (
            <button
              key={c.label}
              type="button"
              style={buttonStyle()}
              onClick={() => {
                setOpen(false)
                c.run()
              }}
            >
              {c.label}
            </button>
          ))}
        </div>
      )}
    </div>
  )
}

export function InstalledHeader({
  title,
  chip,
  onChip,
  form,
  onForm,
  install,
}: {
  title: string
  chip: Chip
  onChip: (chip: Chip) => void
  form: ViewForm
  onForm: (form: ViewForm) => void
  install: { choices: InstallChoice[]; menu: boolean; disabled: boolean; open: boolean; setOpen: (open: boolean) => void }
}) {
  return (
    <div className="hwplg-head">
      <h2>{title}</h2>
      <div className="hwplg-tools">
        <div className="hwplg-seg" role="group" aria-label="Show">
          {CHIPS.map((c) => (
            <button key={c.chip} type="button" aria-pressed={chip === c.chip} onClick={() => onChip(c.chip)}>
              {c.label}
            </button>
          ))}
        </div>
        <div className="hwplg-seg" role="group" aria-label="View">
          <button type="button" aria-label={GRID} title={GRID} aria-pressed={form === 'grid'} onClick={() => onForm('grid')}>
            ▦
          </button>
          <button type="button" aria-label={LIST} title={LIST} aria-pressed={form === 'list'} onClick={() => onForm('list')}>
            ☰
          </button>
        </div>
        <InstallButton {...install} />
      </div>
    </div>
  )
}

export function PluginIcon({ url }: { url: string | undefined }) {
  return url === undefined ? <GenericGlyph /> : <img className="hwplg-icon" src={url} alt="" width={32} height={32} />
}

/** What `Status` says, as one string. */
function statusText(item: SideItem): string {
  if (item.folder !== null) return item.folder.lines.join(' ')
  return item.run === null ? '' : runLines(item.run).join(' ')
}

/** The run status, or the folder state that stands in its place. */
function Status({ item }: { item: SideItem }) {
  if (item.folder !== null) {
    return (
      <span className="hwplg-state" data-plugin-folder-state="" data-tone={item.folderWarns ? 'warning' : undefined}>
        {item.folder.lines.map((line) => (
          <span key={line} style={{ marginInlineEnd: '4px' }}>
            {line}
          </span>
        ))}
      </span>
    )
  }
  if (item.run === null) return null
  return (
    <span className="hwplg-state" data-plugin-run="" data-tone={item.run.kind === 'stopped' || item.run.kind === 'blocked' ? 'warning' : undefined}>
      {runLines(item.run).map((line) => (
        <span key={line}>{line}</span>
      ))}
    </span>
  )
}

function Item({
  rows,
  item,
  form,
  selected,
  onSelect,
}: {
  rows: Rows
  item: SideItem
  form: ViewForm
  selected: boolean
  onSelect: (id: string) => void
}) {
  const { listed, facts, id } = item
  const mark = updateMarkText(item)
  const badge = mark === null ? null : <span className="hwplg-badge">{mark}</span>
  // The switch is its own control: using it selects nothing.
  const control =
    listed.kind === 'installed' ? (
      <span className="hwplg-control" onClick={(e) => e.stopPropagation()}>
        <EnableSwitch rows={rows} row={listed} name={facts.name} state={item.card} />
      </span>
    ) : null
  const title = (version: string | null) => (
    <span className="hwplg-title">
      <span className="hwplg-name" title={facts.name}>
        {facts.name}
      </span>
      {version !== null && <span className="hwplg-version hwplg-faint">{version}</span>}
    </span>
  )
  let body: ReactNode
  if (listed.kind !== 'installed') {
    const why = unreadableLine(listed.reason)
    body = (
      <>
        {title(null)}
        <span className={form === 'list' ? 'hwplg-line' : 'hwplg-faint hwplg-reason'} title={why}>
          {why}
        </span>
      </>
    )
  } else {
    const { version } = listed.installed
    const source = sourceShort(listed.installed.source)
    const status = statusText(item)
    if (form === 'list') {
      body = (
        <>
          {title(version)}
          <span className="hwplg-line" title={[status, source].filter((part) => part !== '').join(' · ')}>
            {badge}
            <Status item={item} />
            <span className="hwplg-source">{source}</span>
          </span>
          {control}
        </>
      )
    } else {
      const sub = `${version} · ${source}`
      body = (
        <>
          {title(null)}
          <span className="hwplg-line" title={sub}>
            <span>{version}</span>
            <span>{source}</span>
          </span>
          {status !== '' && (
            <span className="hwplg-line" title={status}>
              <Status item={item} />
            </span>
          )}
          <span className="hwplg-foot">
            {control}
            {badge}
          </span>
        </>
      )
    }
  }
  return (
    <div role="row" tabIndex={0} className="hwplg-item" data-plugin-row={id} aria-selected={selected} onClick={() => onSelect(id)}>
      <div role="gridcell" className="hwplg-cell">
        <PluginIcon url={rows.icons[id]} />
        {body}
      </div>
    </div>
  )
}

export function InstalledItems({
  rows,
  items,
  form,
  selectedId,
  onSelect,
}: {
  rows: Rows
  items: SideItem[]
  form: ViewForm
  selectedId: string | null
  onSelect: (id: string) => void
}) {
  return (
    <div role="grid" aria-label="Plugins" className={form === 'grid' ? 'hwplg-grid' : 'hwplg-list'} data-plugin-form={form}>
      {items.map((item) => (
        <Item key={item.id} rows={rows} item={item} form={form} selected={selectedId === item.id} onSelect={onSelect} />
      ))}
    </div>
  )
}

/** Nothing installed: what a plugin is, and the two ways to get one. While the
 *  list is still being read, `loading`. */
export function NothingInstalled({
  loading,
  installDisabled,
  onBrowse,
  onInstallFile,
}: {
  loading: boolean
  installDisabled: boolean
  onBrowse: () => void
  onInstallFile: () => void
}) {
  return (
    <div className="hwplg-empty">
      <div>{loading ? 'Loading…' : 'No plugins are installed.'}</div>
      <p>{INTRO}</p>
      {!loading && (
        <div className="hwplg-actions">
          <button type="button" style={buttonStyle(false, true)} onClick={onBrowse}>
            Browse the Hew plugin list
          </button>
          <button type="button" disabled={installDisabled} style={buttonStyle(installDisabled)} onClick={onInstallFile}>
            Install from a file…
          </button>
        </div>
      )}
    </div>
  )
}
