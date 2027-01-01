/**
 * The Keyboard shortcuts page (D33 to D35): a card per category with a filter
 * and Reset all at the top level, and a sub-page per category whose rows open
 * to change a command's shortcuts. Recording is `useShortcutCapture`'s.
 *
 * Escape (D26): while a recording or its question is pending, or the focused
 * filter has text, the block marks itself as Settings' Escape child and
 * handles the key itself.
 */

import { useEffect, useMemo, useRef, useState } from 'react'
import { Plural, Trans, useLingui } from '@lingui/react/macro'
import type { PaletteEntry } from '../../palette/registry'
import { isComposingKey } from '../../input/keyboard'
import { isMac } from '../../platform'
import { formatChordString } from '../../keymap/chord'
import { chordsFor, isCustomized, isPinnedTo, resetAllChords, resetChords, setChords } from '../../keymap/keymap'
import { useKeymap } from '../../keymap/useKeymap'
import { SETTINGS_ESCAPE_CHILD } from '../../settingsEscape'
import { SHORTCUT_CATEGORIES, categoryOf, type ShortcutCategoryId } from '../shortcutCategories'
import { listedCommands, useShortcutCapture, type Capture } from '../shortcuts'
import type { BlockProps } from './blocks'
import { matchCommands } from './commandMatch'
import { Icon, type IconName } from './icons'
import { Button, ClickCard, Flyout, IconButton, MessageBar, TextBox } from './primitives'
import './shortcuts.css'

const CATEGORY_ICONS: Record<ShortcutCategoryId, IconName> = {
  draw: 'draw',
  modify: 'modify',
  inspect: 'inspect',
  camera: 'camera',
  file: 'file',
  edit: 'editing',
  view: 'eye',
  window: 'window',
  help: 'help',
}

export function ShortcutsBlock({ id, sub, openSub }: BlockProps) {
  const { t, i18n } = useLingui()
  useKeymap()
  const [query, setQuery] = useState('')
  const [filterFocused, setFilterFocused] = useState(false)
  const [openRow, setOpenRow] = useState<string | null>(null)
  const [asking, setAsking] = useState(false)
  const { capture, listen, cancel, reassign } = useShortcutCapture()
  const root = useRef<HTMLDivElement>(null)
  const filter = useRef<HTMLInputElement>(null)
  const resetAll = useRef<HTMLButtonElement>(null)

  const entries = useMemo(
    () => listedCommands((d) => i18n._(d)),
    // `i18n.locale`: the entries carry resolved text.
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [i18n.locale],
  )
  const labelOf = (command: string): string => entries.find((e) => e.id === command)?.label ?? command

  const categories = SHORTCUT_CATEGORIES.map((category) => ({
    ...category,
    commands: entries.filter((e) => categoryOf(e.id) === category.id),
  })).filter((c) => c.commands.length > 0)

  const changed = entries.filter((e) => isCustomized(e.id)).length
  const searching = sub === null && query.trim() !== ''
  const found = searching ? matchCommands(query, entries) : []

  // Escape dismisses a pending question, else clears the focused filter. A
  // listening recording takes Escape before it gets here, except from a text
  // field, which is why this listens beside the capture hook.
  const escape = useRef({ capture, query })
  escape.current = { capture, query }
  useEffect(() => {
    const onKeyDown = (ev: KeyboardEvent): void => {
      // oxlint-disable-next-line lingui/no-unlocalized-strings -- KeyboardEvent.key identifier
      if (ev.key !== 'Escape' || ev.defaultPrevented || isComposingKey(ev)) return
      if (ev.ctrlKey || ev.altKey || ev.shiftKey || ev.metaKey) return
      const now = escape.current
      if (now.capture !== null) cancel()
      else if (ev.target === filter.current && now.query !== '') setQuery('')
      else return
      ev.preventDefault()
      ev.stopPropagation()
    }
    document.addEventListener('keydown', onKeyDown)
    return () => document.removeEventListener('keydown', onKeyDown)
  }, [cancel])

  // Focus moving away from the rows (the search box, the navigation, the
  // filter while listening) ends the recording: keys must not be taken from
  // out of sight.
  const phase = capture?.phase
  // WebKit does not focus a clicked button: the focus goes to what holds the
  // block (the content scroller), and the click must still reach the button.
  const pressingButton = useRef(false)
  useEffect(() => {
    if (phase === undefined) return
    const onFocus = (ev: FocusEvent): void => {
      const target = ev.target as Node
      if (pressingButton.current && target.contains(root.current)) return
      const typing = phase === 'listening' && target === filter.current
      if (typing || !root.current?.contains(target)) cancel()
    }
    document.addEventListener('focusin', onFocus)
    return () => document.removeEventListener('focusin', onFocus)
  }, [phase, cancel])

  const row = (entry: PaletteEntry, description: string) => {
    const mine = capture?.id === entry.id ? capture : null
    const owner = mine !== null && mine.phase !== 'listening' ? mine.owner : undefined
    return (
      <CommandRow
        key={entry.id}
        entry={entry}
        description={description}
        open={openRow === entry.id}
        onToggle={() => {
          cancel()
          setOpenRow(openRow === entry.id ? null : entry.id)
        }}
        capture={mine}
        ownerLabel={owner === undefined ? '' : labelOf(owner)}
        onListen={() => listen(entry.id)}
        onCancel={cancel}
        onReassign={reassign}
      />
    )
  }

  const current = sub === null ? undefined : categories.find((c) => c.id === sub)

  return (
    <div
      ref={root}
      id={id}
      className="hws-shortcuts"
      onMouseDownCapture={(e) => {
        pressingButton.current = (e.target as Element).closest('button') !== null
      }}
      onMouseUpCapture={() => {
        pressingButton.current = false
      }}
      {...{ [SETTINGS_ESCAPE_CHILD]: capture !== null || (filterFocused && query !== '') ? '' : undefined }}
    >
      {sub === null && (
        <div className="hws-toolbar">
          <TextBox
            ref={filter}
            id="settings-shortcut-filter"
            className="hws-filter"
            value={query}
            placeholder={t`Search commands…`}
            aria-label={t`Search commands`}
            onChange={(e) => setQuery(e.target.value)}
            onFocus={() => setFilterFocused(true)}
            onBlur={() => setFilterFocused(false)}
          />
          <Button
            ref={resetAll}
            data-settings-reset-all=""
            aria-haspopup="dialog"
            aria-expanded={asking}
            disabled={changed === 0}
            onClick={() => {
              cancel()
              setAsking((a) => !a)
            }}
          >
            <Icon name="reset" />
            <Trans>Reset all shortcuts</Trans>
          </Button>
          <Flyout anchor={resetAll} open={asking} onClose={() => setAsking(false)} label={t`Reset all shortcuts?`}>
            <div className="hws-fly-title">
              <Trans>Reset all shortcuts?</Trans>
            </div>
            <p className="hws-fly-body">
              <ChangedBody count={changed} />
            </p>
            <div className="hws-fly-buttons">
              <Button
                variant="accent"
                data-settings-reset-all-confirm=""
                onClick={() => {
                  resetAllChords()
                  setAsking(false)
                  filter.current?.focus()
                }}
              >
                <Trans>Reset</Trans>
              </Button>
              <Button
                data-autofocus=""
                onClick={() => {
                  setAsking(false)
                  resetAll.current?.focus()
                }}
              >
                <Trans>Cancel</Trans>
              </Button>
            </div>
          </Flyout>
        </div>
      )}

      {sub === null && !searching &&
        categories.map((category) => {
          const count = category.commands.length
          const customized = category.commands.filter((e) => isCustomized(e.id)).length
          return (
            <ClickCard
              key={category.id}
              icon={CATEGORY_ICONS[category.id]}
              title={i18n._(category.label)}
              description={
                <>
                  <CommandCount count={count} />
                  {customized > 0 && (
                    <>
                      {' · '}
                      <ChangedCount count={customized} />
                    </>
                  )}
                </>
              }
              onClick={() => {
                cancel()
                openSub(category.id)
              }}
              buttonProps={{
                'data-settings-category': category.id,
                'data-settings-count': count,
                'data-settings-changed': customized > 0 ? customized : undefined,
              }}
            />
          )
        })}

      {searching &&
        found.map((entry) => {
          const category = categories.find((c) => c.commands.includes(entry))
          return row(entry, category === undefined ? '' : i18n._(category.label))
        })}
      {searching && found.length === 0 && (
        <div className="hws-nomatch">
          <Trans>No matches for “{query}”.</Trans>
        </div>
      )}

      {current?.commands.map((entry) => row(entry, entry.description))}

      <p className="hws-keysnote">
        <Trans>
          Esc, Enter, Tab and the arrow keys stay with the tools (cancel, commit, axis lock), and so does
          the Measurements box while you type a value.
        </Trans>
      </p>
    </div>
  )
}

// The counts are components of their own so that each message's variable is
// `count`.
function CommandCount({ count }: { count: number }) {
  return <Plural value={count} one="# command" other="# commands" />
}

function ChangedCount({ count }: { count: number }) {
  return <Plural value={count} one="# changed" other="# changed" />
}

function ChangedBody({ count }: { count: number }) {
  return (
    <Plural
      value={count}
      one="# command you changed goes back to its defaults."
      other="# commands you changed go back to their defaults."
    />
  )
}

function CommandRow({
  entry,
  description,
  open,
  onToggle,
  capture,
  ownerLabel,
  onListen,
  onCancel,
  onReassign,
}: {
  entry: PaletteEntry
  description: string
  open: boolean
  onToggle(): void
  capture: Capture | null
  ownerLabel: string
  onListen(): void
  onCancel(): void
  onReassign(): void
}) {
  const { t } = useLingui()
  const chords = chordsFor(entry.id)
  const customized = isCustomized(entry.id)
  const label = entry.label
  const chordLabel = capture !== null && capture.phase !== 'listening' ? formatChordString(capture.chord, isMac) : ''
  const listening = capture?.phase === 'listening'
  const add = useRef<HTMLButtonElement>(null)
  const recording = useRef<HTMLSpanElement>(null)

  // Focus follows the recording: onto its prompt, then back to the button
  // that started it, unless it has moved somewhere else meanwhile.
  const active = capture !== null
  const wasActive = useRef(false)
  useEffect(() => {
    if (listening) {
      recording.current?.focus()
    } else if (!active && wasActive.current) {
      const at = document.activeElement
      if (at === null || at === document.body) add.current?.focus()
    }
    wasActive.current = active
  }, [active, listening])

  return (
    <div className="hws-cmd" data-settings-command={entry.id}>
      <button type="button" className="hws-cmdhead" aria-expanded={open} onClick={onToggle}>
        <span className="hws-cmdname">
          <span>
            {label}
            {customized && (
              <span
                className="hws-modmark"
                role="img"
                title={t`Changed from the default`}
                aria-label={t`Changed from the default`}
              />
            )}
          </span>
          {description !== '' && <span className="hws-desc">{description}</span>}
        </span>
        <span className="hws-keys">
          {chords.length === 0 ? (
            <span className="hws-nokey" data-settings-no-shortcut="">
              <Trans>No shortcut</Trans>
            </span>
          ) : (
            chords.map((c) => (
              <kbd key={c} className="hws-key">{formatChordString(c, isMac)}</kbd>
            ))
          )}
        </span>
        <Icon name="chevronDown" className="hws-chevron" />
      </button>

      {open && (
        <div className="hws-cmdedit">
          <div className="hws-editrow">
            {chords.map((c) => {
              const shown = formatChordString(c, isMac)
              return (
                <span key={c} className="hws-editchip">
                  <kbd className="hws-key">{shown}</kbd>
                  {/* The fixed native chord of this command (macOS desktop)
                      cannot be removed: the menu item would keep firing it. */}
                  {!isPinnedTo(entry.id, c) && (
                    <IconButton
                      icon="close"
                      label={t`Remove ${shown} from ${label}`}
                      title={t`Remove`}
                      data-settings-remove={c}
                      onClick={() => {
                        onCancel()
                        setChords(entry.id, chords.filter((x) => x !== c))
                        add.current?.focus()
                      }}
                    />
                  )}
                </span>
              )
            })}
            {listening ? (
              <>
                <span ref={recording} className="hws-rec" role="status" tabIndex={-1}>
                  <Trans>Press a key…</Trans>
                </span>
                <Button onClick={onCancel}>
                  <Trans>Cancel</Trans>
                </Button>
              </>
            ) : (
              <Button ref={add} data-settings-add="" aria-label={t`Add a shortcut to ${label}`} onClick={onListen}>
                <Icon name="plus" />
                <Trans>Add a shortcut</Trans>
              </Button>
            )}
            {customized && (
              <Button
                className="hws-cmdreset"
                data-settings-reset-command=""
                onClick={() => {
                  onCancel()
                  resetChords(entry.id)
                  add.current?.focus()
                }}
              >
                <Trans>Reset</Trans>
              </Button>
            )}
          </div>

          {capture?.phase === 'conflict' && (
            <MessageBar tone="warn" role="alert">
              <span className="hws-warntext">
                <Trans>
                  {chordLabel} is used by {ownerLabel}.
                </Trans>
              </span>
              <Button variant="accent" autoFocus onClick={onReassign}>
                <Trans>Reassign</Trans>
              </Button>
              <Button onClick={onListen}>
                <Trans>Try Another</Trans>
              </Button>
              <Button onClick={onCancel}>
                <Trans>Cancel</Trans>
              </Button>
            </MessageBar>
          )}
          {capture?.phase === 'refused' && (
            <MessageBar tone="warn" role="alert">
              <span className="hws-warntext">
                {capture.reason === 'system' ? (
                  <Trans>
                    {chordLabel} is reserved by macOS and can’t be a shortcut.
                  </Trans>
                ) : capture.reason === 'pinned' ? (
                  <Trans>
                    {chordLabel} stays with {ownerLabel} on this Mac and can’t be a shortcut.
                  </Trans>
                ) : (
                  <Trans>
                    {chordLabel} belongs to the tools and can’t be a shortcut.
                  </Trans>
                )}
              </span>
              <Button variant="accent" autoFocus onClick={onListen}>
                <Trans>Try Another</Trans>
              </Button>
              <Button onClick={onCancel}>
                <Trans>Cancel</Trans>
              </Button>
            </MessageBar>
          )}
        </div>
      )}
    </div>
  )
}
