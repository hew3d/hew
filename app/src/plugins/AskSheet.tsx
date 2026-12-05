/* oxlint-disable lingui/no-unlocalized-strings -- plugin sheet copy is English only until the feature graduates, and stays out of the catalogs. */
/**
 * AskSheet: the form of `hew.ui.ask`, drawn by Hew under the plugin's name.
 * It answers one value per field, by field id, only by a press of its own
 * accept button. Every text the plugin wrote is cleaned and shown as text.
 *
 * A number or a length must be readable and in range before the accept button
 * works. A length is typed and shown in the person's units and answered in
 * meters; one left as it was shown answers the plugin's own value, so that
 * rounding for display changes nothing.
 */

import { useId, useRef, useState, type CSSProperties, type ReactElement } from 'react'
import { PluginSheet } from './PluginSheet'
import { cleanText, MAX_NAME_CHARS } from './pluginText'
import { buttonStyle } from './styles'

/** One field of a form, as `crates/api/src/commands/ui.rs` checks it.
 *  `step` is a hint for a number's arrows and is not enforced. */
export type AskField = { id: string; label: string } & (
  | { kind: 'check'; default?: boolean }
  | { kind: 'text'; default?: string; placeholder?: string }
  | { kind: 'number' | 'length'; default?: number; placeholder?: string; min?: number; max?: number; step?: number }
  | { kind: 'select'; options: string[]; default?: string }
)

export type AskValue = boolean | string | number

export interface AskSheetProps {
  pluginName: string
  title: string
  fields: AskField[]
  /** `[accept, cancel]`. */
  buttons?: [string, string]
  /** The person's length units. `parse` answers meters, or null for text it
   *  cannot read. */
  lengths: { format(meters: number): string; parse(text: string): number | null }
  onSubmit: (values: Record<string, AskValue>) => void
  onCancel: () => void
}

const MAX_BUTTON_CHARS = 32
/** What a length read back from text may miss its bound by: unit conversion,
 *  not the person. */
const BOUND_SLACK = 1e-9

type Lengths = AskSheetProps['lengths']

/** What a field's control holds: a check's state, else the control's text. */
type Entry = boolean | string

function firstEntry(field: AskField, lengths: Lengths): Entry {
  switch (field.kind) {
    case 'check':
      return field.default ?? false
    // Shown cleaned; one left as it was shown answers the plugin's own.
    case 'text':
      return cleanText(field.default ?? '', Number.MAX_SAFE_INTEGER)
    case 'number':
      return field.default === undefined ? '' : String(field.default)
    case 'length':
      return field.default === undefined ? '' : lengths.format(field.default)
    case 'select':
      return field.default ?? field.options[0] ?? ''
  }
}

/** The field's answer, or undefined while there is none to give. */
function answer(field: AskField, entry: Entry, shownFirst: Entry, lengths: Lengths): AskValue | undefined {
  if (field.kind === 'text' && field.default !== undefined && entry === shownFirst) return field.default
  if (field.kind !== 'number' && field.kind !== 'length') return entry
  const text = String(entry)
  let value: number | null
  if (field.kind === 'length' && field.default !== undefined && text === shownFirst) value = field.default
  else if (text.trim() === '') value = null
  else value = field.kind === 'length' ? lengths.parse(text) : Number(text)
  if (value === null || !Number.isFinite(value)) return undefined
  const { min = -Infinity, max = Infinity } = field
  if (value < min - BOUND_SLACK || value > max + BOUND_SLACK) return undefined
  return Math.min(Math.max(value, min), max)
}

const inputStyle: CSSProperties = {
  width: '100%',
  boxSizing: 'border-box',
  padding: '4px 8px',
  fontSize: '13px',
  fontFamily: 'inherit',
  background: 'var(--surface-input, #2a2a2a)',
  color: 'var(--text-primary, #eee)',
  border: '1px solid var(--border-strong, #444)',
  borderRadius: '6px',
}

export function AskSheet({ pluginName, title, fields, buttons, lengths, onSubmit, onCancel }: AskSheetProps): ReactElement {
  const prefix = useId()
  const cancelRef = useRef<HTMLButtonElement>(null)
  const accepted = useRef(false)
  const [first] = useState<Entry[]>(() => fields.map((f) => firstEntry(f, lengths)))
  const [entries, setEntries] = useState<Entry[]>(first)

  const answers = fields.map((f, i) => answer(f, entries[i], first[i], lengths))
  const ready = answers.every((a) => a !== undefined)

  const set = (at: number, value: Entry): void => setEntries((cur) => cur.map((e, i) => (i === at ? value : e)))
  const cancel = (): void => {
    if (!accepted.current) onCancel()
  }
  const accept = (): void => {
    if (accepted.current || !ready) return
    accepted.current = true
    onSubmit(Object.fromEntries(fields.map((f, i) => [f.id, answers[i] as AskValue])))
  }

  const label = (text: string | undefined, fallback: string): string => cleanText(text ?? '', MAX_BUTTON_CHARS) || fallback

  return (
    <PluginSheet
      pluginName={pluginName}
      heading={cleanText(title, MAX_NAME_CHARS)}
      cancelRef={cancelRef}
      onCancel={cancel}
      buttons={
        <>
          <button ref={cancelRef} type="button" style={buttonStyle()} onClick={cancel}>
            {label(buttons?.[1], 'Cancel')}
          </button>
          <button type="button" disabled={!ready} style={buttonStyle(!ready, true)} onClick={accept}>
            {label(buttons?.[0], 'OK')}
          </button>
        </>
      }
    >
      <div style={{ display: 'flex', flexDirection: 'column', gap: '10px', marginTop: '12px' }}>
        {fields.map((field, i) => {
          const id = `${prefix}-${field.id}`
          const text = cleanText(field.label, MAX_NAME_CHARS)
          const entry = entries[i]
          if (field.kind === 'check') {
            return (
              <label key={field.id} style={{ display: 'flex', alignItems: 'center', gap: '8px' }}>
                <input type="checkbox" checked={entry === true} onChange={(e) => set(i, e.target.checked)} />
                <span style={{ overflowWrap: 'anywhere' }}>{text}</span>
              </label>
            )
          }
          return (
            <div key={field.id} style={{ display: 'flex', flexDirection: 'column', gap: '4px' }}>
              <label htmlFor={id} style={{ overflowWrap: 'anywhere' }}>
                {text}
              </label>
              {field.kind === 'select' ? (
                <select id={id} value={String(entry)} style={inputStyle} onChange={(e) => set(i, e.target.value)}>
                  {/* The value is the option as the plugin wrote it, which is
                      what it gets back. */}
                  {field.options.map((option) => (
                    <option key={option} value={option}>
                      {cleanText(option, MAX_NAME_CHARS)}
                    </option>
                  ))}
                </select>
              ) : (
                <input
                  id={id}
                  type={field.kind === 'number' ? 'number' : 'text'}
                  step={field.kind === 'number' ? (field.step ?? 'any') : undefined}
                  value={String(entry)}
                  placeholder={field.placeholder === undefined ? undefined : cleanText(field.placeholder, MAX_NAME_CHARS)}
                  aria-invalid={answers[i] === undefined ? true : undefined}
                  autoComplete="off"
                  style={inputStyle}
                  onChange={(e) => set(i, e.target.value)}
                />
              )}
            </div>
          )
        })}
      </div>
    </PluginSheet>
  )
}
