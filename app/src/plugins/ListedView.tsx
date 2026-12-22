/**
 * The Hew plugin list in the Library window's Plugins side (D19): the header
 * with its chips, grid/list toggle and Refresh, the notice strip, and the
 * listed plugins as rows or tiles. Installed ones stay, marked "Installed".
 */

import type { CSSProperties, ReactNode } from 'react'
import { i18n, type MessageDescriptor } from '@lingui/core'
import { msg, t } from '@lingui/core/macro'
import { noteStyle } from './confirmSheets'
import { BlockLink, ListedIcon, LastChecked, ListNotes, OFF_LINE, refreshLabel, refreshText } from './GetPlugins'
import { goneLine, rowLine, stageable, type PluginList } from './indexList'
import type { ListChip, ListedEntry } from './listedState'
import { listedBy, listedByLine, listedMark } from './listedState'
import { blockedLine, cleanText, MAX_DESCRIPTION_SHOWN, MAX_NAME_CHARS } from './pluginText'
import { buttonStyle } from './styles'
import type { IndexView, PluginInstaller } from './types'
import type { ViewForm } from './viewForm'
import { cardWarnings, useWindowWarning } from './windowWarningParts'

const GRID = msg`Grid view`
const LIST = msg`List view`

const CHIPS: { chip: ListChip; label: MessageDescriptor }[] = [
  { chip: 'all', label: msg`All` },
  { chip: 'notInstalled', label: msg`Not installed` },
]

function InstallButton({ disabled, onClick }: { disabled: boolean; onClick: () => void }) {
  return (
    <button type="button" disabled={disabled} style={buttonStyle(disabled, !disabled)} onClick={onClick}>
      {t`Install`}
    </button>
  )
}

/** The header: the title, the chips, Last checked, the grid/list toggle and
 *  Refresh, Check now or Retry (none while the list is off). */
export function ListedHeader({
  index,
  list,
  working,
  chip,
  onChip,
  form,
  onForm,
}: {
  index: IndexView | null
  list: PluginList
  working: boolean
  chip: ListChip
  onChip: (chip: ListChip) => void
  form: ViewForm
  onForm: (form: ViewForm) => void
}) {
  const off = index?.state === 'off'
  return (
    <div className="hwplg-head">
      <h2>
        {t`Hew plugin list`}
      </h2>
      <div className="hwplg-tools">
        <div className="hwplg-seg" role="group" aria-label={t`Show`}>
          {CHIPS.map((c) => (
            <button key={c.chip} type="button" aria-pressed={chip === c.chip} onClick={() => onChip(c.chip)}>
              {i18n._(c.label)}
            </button>
          ))}
        </div>
        <div className="hwplg-seg" role="group" aria-label={t`View`}>
          <button type="button" aria-label={i18n._(GRID)} title={i18n._(GRID)} aria-pressed={form === 'grid'} onClick={() => onForm('grid')}>
            ▦
          </button>
          <button type="button" aria-label={i18n._(LIST)} title={i18n._(LIST)} aria-pressed={form === 'list'} onClick={() => onForm('list')}>
            ☰
          </button>
        </div>
        {index !== null && !off && index.fetchedAt !== undefined && <LastChecked at={index.fetchedAt} />}
        {index !== null && !off && (
          <button type="button" disabled={working} style={buttonStyle(working)} onClick={() => void list.refresh()}>
            {refreshText(refreshLabel(index, list.fetching, list.error))}
          </button>
        )}
      </div>
    </div>
  )
}

/** What one listed plugin's row or tile says of its state: its mark, the line
 *  ("Installed", or why it cannot be installed) and its Install button. */
function entryState({ plugin, offer, installed, gone, held }: ListedEntry, onInstall: (id: string, version: string) => void) {
  const state: { mark: string | null; line: string | null; link?: string; action: ReactNode } = { mark: listedMark(offer), line: null, action: null }
  if (state.mark !== null) return state
  if (offer?.kind === 'unreadable' || offer?.kind === 'folder') state.line = rowLine(offer)
  else if (installed) state.line = t`Installed`
  else if (gone) {
    state.line = goneLine()
    state.action = <InstallButton disabled onClick={() => undefined} />
  } else if (stageable(offer) && offer.kind === 'install') {
    state.action = <InstallButton disabled={held} onClick={() => onInstall(plugin.id, offer.version)} />
  } else if (offer?.kind === 'blocked') {
    state.line = blockedLine(offer.reason ?? '')
    state.link = offer.link
  } else if (offer !== undefined) state.line = rowLine(offer)
  return state
}

function ListedItem({
  entry,
  installer,
  form,
  selected,
  fetchIcons,
  onSelect,
  onInstall,
}: {
  entry: ListedEntry
  installer: PluginInstaller
  form: ViewForm
  selected: boolean
  fetchIcons: boolean
  onSelect: (id: string) => void
  onInstall: (id: string, version: string) => void
}) {
  const { plugin } = entry
  const name = cleanText(plugin.name, MAX_NAME_CHARS)
  const { mark, line, link, action } = entryState(entry, onInstall)
  const badge = mark === null ? null : <span className="hwplg-badge">{mark}</span>
  const by = listedBy(plugin)
  const sub = listedByLine(plugin)
  const warnings = cardWarnings(plugin.warnings, useWindowWarning())
  const warned = warnings.length > 0 && (
    <span className="hwplg-faint hwplg-reason hwplg-warn">{warnings.join(' ')}</span>
  )
  return (
    <div role="row" tabIndex={0} className="hwplg-item" data-plugin-listed={plugin.id} aria-selected={selected} onClick={() => onSelect(plugin.id)}>
      <div role="gridcell" className="hwplg-cell">
        <ListedIcon installer={installer} id={plugin.id} sha={plugin.iconSha256} mayFetch={fetchIcons} />
        <span className="hwplg-title">
          <span className="hwplg-name" title={name}>
            <bdi>{name}</bdi>
          </span>
          {form === 'list' && <span className="hwplg-version hwplg-faint">{plugin.version}</span>}
        </span>
        {form === 'list' ? (
          <>
            <span className="hwplg-line" title={[line, by].filter((part) => part !== null && part !== '').join(' · ')}>
              {badge}
              {line !== null && <span className="hwplg-state">{line}</span>}
              {link !== undefined && (
                <span className="hwplg-why">
                  <BlockLink href={link} />
                </span>
              )}
              {by !== '' && <span className="hwplg-source">{by}</span>}
            </span>
            {action !== null && <span className="hwplg-control hwplg-action">{action}</span>}
            {warned}
          </>
        ) : (
          <>
            <span className="hwplg-line" title={sub}>
              {sub}
            </span>
            <span className="hwplg-faint hwplg-clamp">{cleanText(plugin.description, MAX_DESCRIPTION_SHOWN)}</span>
            {warned}
            {line !== null && (
              <div className="hwplg-faint hwplg-reason">
                <div>{line}</div>
                {link !== undefined && <BlockLink href={link} />}
              </div>
            )}
            {(action !== null || badge !== null) && (
              <span className="hwplg-foot">
                {action}
                {badge}
              </span>
            )}
          </>
        )}
      </div>
    </div>
  )
}

/** The notice strip, then the listed plugins, or what is said instead. */
export function ListedView({
  index,
  list,
  working,
  chip,
  onChip,
  form,
  onForm,
  entries,
  listedCount,
  query,
  selectedId,
  installer,
  onSelect,
  onInstall,
}: {
  index: IndexView | null
  list: PluginList
  working: boolean
  chip: ListChip
  onChip: (chip: ListChip) => void
  form: ViewForm
  onForm: (form: ViewForm) => void
  entries: ListedEntry[]
  /** The plugins the list has, before the chip and search. */
  listedCount: number
  query: string
  selectedId: string | null
  installer: PluginInstaller
  onSelect: (id: string) => void
  onInstall: (id: string, version: string) => void
}) {
  const off = index?.state === 'off'
  const none = index?.state === 'none'
  let empty: string | null = null
  if (index !== null && !off && !none && entries.length === 0) {
    empty =
      listedCount === 0
        ? t`No plugins are listed yet.`
        : query.trim() === ''
          ? t`No plugins here.`
          : t`No plugins match “${query}”.`
  }
  const itemsStyle: CSSProperties = { display: 'flex', flexDirection: 'column', gap: '8px' }
  return (
    <section aria-label={t`Get plugins`} style={itemsStyle}>
      <ListedHeader index={index} list={list} working={working} chip={chip} onChip={onChip} form={form} onForm={onForm} />
      {index !== null &&
        (off ? (
          <div style={noteStyle}>{i18n._(OFF_LINE)}</div>
        ) : (
          <ListNotes view={index} fetching={list.fetching} error={list.error} />
        ))}
      {empty !== null && <div className="hwplg-empty">{empty}</div>}
      {entries.length > 0 && (
        <div role="grid" aria-label={t`Hew plugin list`} className={form === 'grid' ? 'hwplg-grid' : 'hwplg-list'} data-plugin-form={form}>
          {entries.map((entry) => (
            <ListedItem
              key={entry.plugin.id}
              entry={entry}
              installer={installer}
              form={form}
              selected={selectedId === entry.plugin.id}
              fetchIcons={list.fetchIcons}
              onSelect={onSelect}
              onInstall={onInstall}
            />
          ))}
        </div>
      )}
    </section>
  )
}
