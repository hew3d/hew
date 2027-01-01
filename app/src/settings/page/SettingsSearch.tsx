/**
 * The Settings search: the box (in the navigation pane, or above the content
 * in the narrow widths while a search is active) and the result list that
 * replaces the page content.
 */

import type { ReactNode, Ref } from 'react'
import { Trans, useLingui } from '@lingui/react/macro'
import type { PaletteEntry } from '../../palette/registry'
import { SettingText } from '../SettingText'
import { SHORTCUT_CATEGORIES, categoryOf } from '../shortcutCategories'
import { PAGES, type BlockPart, type SettingsItem } from '../settingsList'
import { Icon } from './icons'
import { matchedParts } from './searchMatch'
import './search.css'

export function SearchBox({
  value,
  onChange,
  inputRef,
  closed,
}: {
  value: string
  onChange(next: string): void
  inputRef: Ref<HTMLInputElement>
  /** Drawn but not shown (the icon strip): out of the keyboard's reach. */
  closed?: boolean
}) {
  const { t } = useLingui()
  return (
    <div className="hws-search" data-settings-closed={closed ? '' : undefined}>
      <input
        ref={inputRef}
        id="settings-search"
        type="search"
        className="hws-searchinput"
        value={value}
        placeholder={t`Search settings…`}
        aria-label={t`Search settings`}
        autoComplete="off"
        spellCheck={false}
        onChange={(event) => onChange(event.currentTarget.value)}
      />
      <span className="hws-searchglass" aria-hidden="true">
        <Icon name="search" />
      </span>
    </div>
  )
}

export interface SearchResultsProps {
  query: string
  items: readonly SettingsItem[]
  commands: readonly PaletteEntry[]
  /** `part` is the block part the result names, if it names one. */
  onItem(item: SettingsItem, part?: string): void
  onCommand(entry: PaletteEntry): void
}

/** The results, in place of the page content. Choosing one opens it. */
export function SearchResults({ query, items, commands, onItem, onCommand }: SearchResultsProps) {
  const { i18n } = useLingui()
  const none = items.length === 0 && commands.length === 0
  const pageName = (item: SettingsItem): ReactNode => {
    const page = PAGES.find((p) => p.id === item.page)
    return page === undefined ? null : <SettingText text={page.label} />
  }
  const categoryName = (entry: PaletteEntry): string => {
    const category = SHORTCUT_CATEGORIES.find((c) => c.id === categoryOf(entry.id))
    return category === undefined ? '' : i18n._(category.label)
  }
  return (
    <div className="hws-results" data-settings-results="">
      {none && (
        <div className="hws-nomatch">
          <Trans>No matches for “{query}”.</Trans>
        </div>
      )}
      {items.flatMap((item) => {
        const parts: (BlockPart | undefined)[] = matchedParts(query, item)
        return (parts.length > 0 ? parts : [undefined]).map((part) => (
          <button
            key={`${item.id}/${part?.id ?? ''}`}
            type="button"
            className="hws-result"
            data-settings-result={item.id}
            data-settings-result-part={part?.id}
            onClick={() => onItem(item, part?.id)}
          >
            <span className="hws-resulttitle">
              <SettingText text={part?.label ?? item.label} />
            </span>
            <span className="hws-resultpath">
              {pageName(item)}
            </span>
          </button>
        ))
      })}
      {commands.map((entry) => (
        <button
          key={entry.id}
          type="button"
          className="hws-result"
          data-settings-result-command={entry.id}
          onClick={() => onCommand(entry)}
        >
          <span className="hws-resulttitle">{entry.label}</span>
          <span className="hws-resultpath">{categoryName(entry)}</span>
        </button>
      ))}
    </div>
  )
}
