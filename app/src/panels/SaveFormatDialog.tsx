/**
 * SaveFormatDialog — the in-app format choice File ▸ Save As… shows before
 * the native save picker: Hew document, or SketchUp with a Version list
 * (every version from 2027 down to 3; the document's own preselected, 2027
 * for anything else). The picker's filter and forced extension follow the
 * choice (`FileHost.saveAs`'s `format`). The selection starts on the current
 * document's format (`hew` for a new document).
 *
 * Enter continues, Escape cancels; styled like ConfirmDialog.
 */

import { useCallback, useEffect, useState } from 'react'
import { Trans, useLingui } from '@lingui/react/macro'
import type { DocFormat } from '../io/fileHost'
import {
  SAVE_FORMAT_CHOICES,
  SKP_VERSION_FORMATS,
  isSkpFormat,
  isSkpVersionFormat,
  skpVersionLabel,
  versionFor,
  type SkpVersionFormat,
} from '../io/docFormat'
import { isComposingKey } from '../input/keyboard'

/** What the dialog answers: Hew, or one SketchUp version (never bare `skp`). */
export interface SaveFormatAnswer {
  format: 'hew' | SkpVersionFormat
}

interface SaveFormatDialogProps {
  /** The format selected when the dialog opens. */
  initial: DocFormat
  onChoose: (answer: SaveFormatAnswer) => void
  onCancel: () => void
}

const OVERLAY_STYLE: React.CSSProperties = {
  position: 'fixed',
  inset: 0,
  background: 'var(--backdrop-dim, rgba(0,0,0,0.6))',
  display: 'flex',
  alignItems: 'center',
  justifyContent: 'center',
  zIndex: 2000,
}

const DIALOG_STYLE: React.CSSProperties = {
  background: 'var(--surface-overlay, #2a2a2a)',
  border: '1px solid var(--border-strong, #4a4a4a)',
  borderRadius: 'var(--radius-control, 6px)',
  boxShadow: 'var(--shadow-palette, 0 8px 32px rgba(0,0,0,0.6))',
  padding: '20px 24px',
  minWidth: '360px',
  maxWidth: '480px',
  fontFamily: 'var(--font-family-ui, system-ui, sans-serif)',
  color: 'var(--text-secondary, #ddd)',
}

const HEADING_STYLE: React.CSSProperties = {
  fontSize: '15px',
  fontWeight: 600,
  color: 'var(--text-primary, #eee)',
  marginBottom: '14px',
}

const OPTION_STYLE: React.CSSProperties = {
  display: 'flex',
  alignItems: 'flex-start',
  gap: '10px',
  padding: '8px 4px',
  cursor: 'pointer',
}

const OPTION_LABEL_STYLE: React.CSSProperties = {
  fontSize: 'var(--font-size-menu-item, 13px)',
  color: 'var(--text-primary, #eee)',
}

const OPTION_HINT_STYLE: React.CSSProperties = {
  fontSize: 'var(--font-size-body, 12px)',
  color: 'var(--text-tertiary, #ccc)',
  marginTop: '2px',
}

const BUTTON_ROW_STYLE: React.CSSProperties = {
  display: 'flex',
  justifyContent: 'flex-end',
  gap: '10px',
  marginTop: '16px',
}

const CANCEL_BUTTON_STYLE: React.CSSProperties = {
  padding: '6px 20px',
  background: 'var(--surface-input, #444)',
  color: 'var(--text-primary, #eee)',
  border: '1px solid var(--border-strong, transparent)',
  borderRadius: 'var(--radius-control, 4px)',
  fontSize: 'var(--font-size-menu-item, 13px)',
  fontFamily: 'var(--font-family-ui, system-ui, sans-serif)',
  cursor: 'pointer',
}

const CONFIRM_BUTTON_STYLE: React.CSSProperties = {
  ...CANCEL_BUTTON_STYLE,
  background: 'var(--accent-base, #3a5e9e)',
  color: 'var(--accent-text-strong, #fff)',
  border: 'none',
}

export function SaveFormatDialog({ initial, onChoose, onCancel }: SaveFormatDialogProps) {
  const { t } = useLingui()
  const [kind, setKind] = useState<'hew' | 'skp'>(isSkpFormat(initial) ? 'skp' : 'hew')
  // The version list keeps the last version picked, starting on the file's own.
  const [version, setVersion] = useState<SkpVersionFormat>(versionFor(initial))
  const answer = useCallback((): SaveFormatAnswer => ({ format: kind === 'hew' ? 'hew' : version }), [kind, version])

  const handleKeyDown = useCallback(
    (e: KeyboardEvent) => {
      if (isComposingKey(e)) return
      if (e.key === 'Escape') {
        e.preventDefault()
        e.stopPropagation()
        onCancel()
      } else if (e.key === 'Enter') {
        // A focused button (Cancel, Continue) handles its own Enter, and
        // the version list uses it to open and pick.
        if (e.target instanceof HTMLButtonElement || e.target instanceof HTMLSelectElement) return
        e.preventDefault()
        e.stopPropagation()
        onChoose(answer())
      }
    },
    [onCancel, onChoose, answer],
  )

  useEffect(() => {
    document.addEventListener('keydown', handleKeyDown)
    return () => document.removeEventListener('keydown', handleKeyDown)
  }, [handleKeyDown])

  return (
    <div style={OVERLAY_STYLE} onClick={onCancel}>
      <div
        style={DIALOG_STYLE}
        onClick={(e) => e.stopPropagation()}
        role="dialog"
        aria-modal="true"
        aria-label={t`Save As`}
      >
        <div style={HEADING_STYLE}>
          <Trans>Save As</Trans>
        </div>
        <div role="radiogroup" aria-label={t`File format`}>
          {SAVE_FORMAT_CHOICES.map((choice) => (
            <label key={choice.format} style={OPTION_STYLE}>
              <input
                type="radio"
                name="save-format"
                value={choice.format}
                checked={kind === choice.format}
                onChange={() => setKind(choice.format)}
                autoFocus={choice.format === (isSkpFormat(initial) ? 'skp' : 'hew')}
              />
              <span>
                <div style={OPTION_LABEL_STYLE}>{choice.label}</div>
                <div style={OPTION_HINT_STYLE}>{choice.hint}</div>
                {choice.format === 'skp' && (
                  <div style={{ ...OPTION_HINT_STYLE, marginTop: '6px' }}>
                    <Trans>Version</Trans>
                  </div>
                )}
                {choice.format === 'skp' && (
                  <select
                    aria-label={t`SketchUp version`}
                    data-testid="save-skp-version"
                    value={version}
                    onChange={(e) => {
                      if (!isSkpVersionFormat(e.target.value)) return
                      setVersion(e.target.value)
                      setKind('skp')
                    }}
                    style={{ marginTop: '4px' }}
                  >
                    {SKP_VERSION_FORMATS.map((f) => {
                      const year = skpVersionLabel(f)
                      return (
                        <option key={f} value={f}>
                          {t`SketchUp ${year}`}
                        </option>
                      )
                    })}
                  </select>
                )}
              </span>
            </label>
          ))}
        </div>
        <div style={BUTTON_ROW_STYLE}>
          <button style={CANCEL_BUTTON_STYLE} onClick={onCancel}>
            <Trans>Cancel</Trans>
          </button>
          <button style={CONFIRM_BUTTON_STYLE} onClick={() => onChoose(answer())}>
            <Trans>Continue</Trans>
          </button>
        </div>
      </div>
    </div>
  )
}
