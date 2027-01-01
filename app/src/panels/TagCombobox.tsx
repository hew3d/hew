/**
 * TagCombobox — Object Info's add-tag field: a text input with a list of the
 * document's tags under it, filtered as you type, and a "Create" row for a
 * name that is not a tag yet.
 *
 * A picked tag is added by its own segment list, never re-read from text: a
 * flat tag named "Doors/Windows" must not become a nested one. Typed text
 * goes through `typedTagPath`.
 *
 * The list sits in the panel's flow, not floating over it: the tray section
 * scrolls, and would clip an overlay.
 */

import { useEffect, useId, useMemo, useRef, useState } from 'react'
import { useLingui } from '@lingui/react/macro'
import { isComposingKey } from '../input/keyboard'
import { tagPathKey } from './tagModel'
import { documentTagPaths, typedTagPath } from './tagPaths'

interface Props {
  scene: Parameters<typeof documentTagPaths>[0]
  /** The typed text, held by the caller. */
  value: string
  onValueChange: (value: string) => void
  /** Keys (`tagPathKey`) of the tags the whole selection has: not listed. */
  carried: ReadonlySet<string>
  /** Add these segments. False when nothing was added and the field stays. */
  onAdd: (segments: string[]) => boolean
  /** Close the field and add nothing. */
  onCancel: () => void
  label: string
  inputStyle: React.CSSProperties
  style?: React.CSSProperties
}

interface Row {
  segments: string[]
  create: boolean
}

const LIST_STYLE: React.CSSProperties = {
  marginTop: '2px',
  maxHeight: '160px',
  overflowY: 'auto',
  background: 'var(--surface-input, #1e1e1e)',
  border: '1px solid var(--border-strong, #444)',
  borderRadius: '3px',
  padding: '2px',
}

const OPTION_STYLE: React.CSSProperties = {
  padding: '2px 6px',
  borderRadius: '2px',
  fontSize: '12px',
  fontFamily: 'var(--font-family-ui)',
  color: 'var(--text-primary, #eee)',
  cursor: 'pointer',
  overflow: 'hidden',
  textOverflow: 'ellipsis',
  whiteSpace: 'nowrap',
}

const ACTIVE_OPTION_STYLE: React.CSSProperties = {
  ...OPTION_STYLE,
  background: 'var(--accent-tint-18, #1e3a5e)',
  color: 'var(--accent-text-on-tint, #aaccee)',
}

/** Whether the tag at `path` is among those `query` (lower case) asks for. */
function matches(path: string[], query: string): boolean {
  return [path.join('/'), path.join(' / ')].some((s) => s.toLowerCase().includes(query))
}

export function TagCombobox({ scene, value, onValueChange, carried, onAdd, onCancel, label, inputStyle, style }: Props) {
  const { t } = useLingui()
  const id = useId()
  const [open, setOpen] = useState(true)
  const [highlight, setHighlight] = useState(-1)
  const [hover, setHover] = useState(-1)
  // Set once the field has added or been cancelled: a blur that arrives as
  // the input is taken out of the page must not add the typed text as well.
  const done = useRef(false)

  // Read when the field opens: every node is asked for its tags.
  const known = useMemo(() => documentTagPaths(scene), [scene])
  const query = value.trim().toLowerCase()
  const rows: Row[] = known
    .filter((path) => path.length > 0 && !carried.has(tagPathKey(path)) && matches(path, query))
    .map((segments) => ({ segments, create: false }))
  const typed = typedTagPath(scene, value, known)
  if (typed.length > 0 && !known.some((path) => tagPathKey(path) === tagPathKey(typed))) {
    rows.push({ segments: typed, create: true })
  }
  const expanded = open && rows.length > 0
  const active = expanded && highlight < rows.length ? highlight : -1
  const listId = `${id}-list`
  const optionId = (index: number) => `${id}-option-${index}`
  const activeId = active >= 0 ? optionId(active) : undefined

  useEffect(() => {
    if (activeId !== undefined) document.getElementById(activeId)?.scrollIntoView?.({ block: 'nearest' })
  }, [activeId])

  const add = (segments: string[]) => {
    done.current = true
    if (!onAdd(segments)) done.current = false
  }
  const cancel = () => {
    done.current = true
    onCancel()
  }

  return (
    <div style={style}>
      <input
        style={inputStyle}
        autoFocus
        role="combobox"
        aria-label={label}
        aria-expanded={expanded}
        aria-controls={expanded ? listId : undefined}
        aria-activedescendant={activeId}
        aria-autocomplete="list"
        autoComplete="off"
        value={value}
        onChange={(e) => {
          onValueChange(e.target.value)
          setOpen(true)
          setHighlight(-1)
          setHover(-1)
        }}
        onKeyDown={(e) => {
          if (isComposingKey(e)) {
            // The IME's own Escape must not reach the viewport either.
            if (e.key === 'Escape') e.stopPropagation()
            return
          }
          if (e.key === 'ArrowDown') {
            e.preventDefault()
            if (!open) setOpen(true)
            else setHighlight(Math.min(active + 1, rows.length - 1))
          } else if (e.key === 'ArrowUp') {
            e.preventDefault()
            if (active > 0) setHighlight(active - 1)
          } else if (e.key === 'Enter') {
            if (active >= 0) add(rows[active].segments)
            else if (typed.length > 0) add(typed)
          } else if (e.key === 'Escape') {
            // Dismissing the list or the field must not also pop the
            // group/component edit context underneath.
            e.stopPropagation()
            e.preventDefault()
            if (expanded) {
              setOpen(false)
              setHighlight(-1)
            } else {
              cancel()
            }
          }
        }}
        onBlur={() => {
          if (done.current) return
          if (value.trim() === '') cancel()
          else if (typed.length > 0) add(typed)
        }}
        placeholder={t({ comment: 'Example tag path shown as placeholder text', message: 'Structure/Roof' })}
        spellCheck={false}
      />
      {expanded && (
        // A press on the list (its scrollbar too) keeps the focus in the
        // input, so the typed text is not committed by a blur.
        <div id={listId} role="listbox" aria-label={label} style={LIST_STYLE} onMouseDown={(e) => e.preventDefault()}>
          {rows.map((row, index) => {
            const name = row.segments.join(' / ')
            return (
              <div
                key={`${row.create ? 'create' : 'tag'}:${tagPathKey(row.segments)}`}
                id={optionId(index)}
                role="option"
                aria-selected={index === active}
                style={index === active || index === hover ? ACTIVE_OPTION_STYLE : OPTION_STYLE}
                onMouseEnter={() => setHover(index)}
                onMouseLeave={() => setHover(-1)}
                onMouseDown={(e) => {
                  e.preventDefault()
                  if (e.button === 0) add(row.segments)
                }}
              >
                {row.create ? t`Create "${name}"` : name}
              </div>
            )
          })}
        </div>
      )}
    </div>
  )
}
