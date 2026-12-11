/**
 * Rows for extra page sets, their option fields and the "Drawing pages" box
 * (M5-PLAN D16, D24, D29). Drawn from `PrintRow[]`: every word a row shows
 * arrives as data, so this shared component knows nothing about where the
 * pages come from. Used by the Print dialog and Shop's print sheet.
 *
 * A number, length or text field keeps what is typed in a draft and hands the
 * raw text to the owner when it loses focus; the owner clamps it and the
 * value it holds comes back through `rows`. A check or a select commits on
 * change.
 */
import { useState } from 'react'
import type { CSSProperties } from 'react'
import { t } from '@lingui/core/macro'
import type { PrintField, PrintRow } from './extraRows'

export interface ExtraPageRowsProps {
  rows: PrintRow[]
  drawingPagesBox: 'hidden' | 'on' | 'off'
  /** True while Print or Save PDF works. */
  disabled?: boolean
  /** Larger hit areas for the phone sheet. */
  touch?: boolean
  onChecked: (key: string, on: boolean) => void
  onOption: (key: string, fieldId: string, value: boolean | string | number) => void
  onDrawingPages: (on: boolean) => void
}

function FieldControl({ rowKey, field, disabled, touch, onOption }: { rowKey: string; field: PrintField; disabled: boolean; touch: boolean; onOption: ExtraPageRowsProps['onOption'] }) {
  // What is being typed; null when the field shows the stored value.
  const [draft, setDraft] = useState<string | null>(null)
  const minHeight = touch ? 44 : undefined
  const labelStyle: CSSProperties = { display: 'flex', alignItems: 'center', gap: 8, minHeight, font: 'inherit' }
  const inputStyle: CSSProperties = { font: 'inherit', minHeight, maxWidth: 160 }
  // A select takes the width its row has left, and its own line when its
  // longest choice (its `auto` basis) does not fit beside the label. The
  // inline `flex` wins over the dialog stylesheet's, which is for the inputs.
  const selectStyle: CSSProperties = { font: 'inherit', minHeight, flex: '1 1 auto', maxWidth: '100%', minWidth: 0 }
  if (field.kind === 'check') {
    return (
      <label style={labelStyle}>
        <input type="checkbox" disabled={disabled} checked={field.value === true} onChange={(e) => onOption(rowKey, field.id, e.target.checked)} />
        {field.label}
      </label>
    )
  }
  if (field.kind === 'select') {
    // A choice longer than the row is cut by the native control; the title
    // holds it whole.
    const chosen = (field.choices ?? []).find((c) => c.value === String(field.value))?.label
    return (
      <label style={{ ...labelStyle, flexWrap: 'wrap', rowGap: 2 }}>
        {field.label}
        <select disabled={disabled} style={selectStyle} title={chosen} value={String(field.value)} onChange={(e) => onOption(rowKey, field.id, e.target.value)}>
          {(field.choices ?? []).map((c) => (
            <option key={c.value} value={c.value}>
              {c.label}
            </option>
          ))}
        </select>
      </label>
    )
  }
  const numeric = field.kind === 'number' || field.kind === 'length'
  return (
    <label style={labelStyle}>
      {field.label}
      <input
        type={numeric ? 'number' : 'text'}
        disabled={disabled}
        style={inputStyle}
        {...(numeric ? { min: field.min, max: field.max, step: field.step } : {})}
        value={draft ?? String(field.value)}
        onChange={(e) => setDraft(e.target.value)}
        onBlur={() => {
          if (draft !== null) onOption(rowKey, field.id, numeric ? (draft.trim() === '' ? '' : Number(draft)) : draft)
          setDraft(null)
        }}
      />
    </label>
  )
}

export function ExtraPageRows({ rows, drawingPagesBox, disabled = false, touch = false, onChecked, onOption, onDrawingPages }: ExtraPageRowsProps) {
  if (rows.length === 0 && drawingPagesBox === 'hidden') return null
  const minHeight = touch ? 48 : undefined
  return (
    <div data-testid="extra-page-rows" style={{ display: 'flex', flexDirection: 'column', gap: 4, font: 'inherit' }}>
      {rows.map((row) => (
        <div key={row.key} data-testid={`extra-row-${row.key}`} {...(row.title !== null ? { title: row.title } : {})}>
          <div style={{ display: 'flex', alignItems: 'center', gap: 8, minHeight }}>
            <label style={{ display: 'flex', alignItems: 'center', gap: 8, flex: 1, minWidth: 0 }}>
              <input type="checkbox" checked={row.checked} disabled={disabled || row.disabled} onChange={(e) => onChecked(row.key, e.target.checked)} />
              {row.text}
            </label>
            {row.spinner && <span data-testid="extra-spinner" aria-hidden="true" style={{ width: 12, height: 12, borderRadius: '50%', border: '2px solid currentColor', borderTopColor: 'transparent', display: 'inline-block' }} />}
            {row.status !== '' && <span style={{ opacity: 0.7 }}>{row.status}</span>}
          </div>
          {row.note !== null && <div style={{ opacity: 0.7, paddingInlineStart: 24 }}>{row.note}</div>}
          {row.fields.length > 0 && (
            <div style={{ display: 'flex', flexDirection: 'column', paddingInlineStart: 24 }}>
              {row.fields.map((f) => (
                <FieldControl key={f.id} rowKey={row.key} field={f} disabled={disabled} touch={touch} onOption={onOption} />
              ))}
            </div>
          )}
        </div>
      ))}
      {drawingPagesBox !== 'hidden' && (
        <label style={{ display: 'flex', alignItems: 'center', gap: 8, minHeight }}>
          <input type="checkbox" disabled={disabled} checked={drawingPagesBox === 'on'} onChange={(e) => onDrawingPages(e.target.checked)} />
          {t`Drawing pages`}
        </label>
      )}
    </div>
  )
}
