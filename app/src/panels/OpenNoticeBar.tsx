/**
 * OpenNoticeBar — the notice after Open about what Hew changed while opening
 * the file (groups nested inside themselves, items in two groups). Same card
 * as NewerDataBar: persistent, dismissible, non-modal, no timer; the next load
 * replaces it. Zero counts render nothing. FileNoticeColumn stacks it under
 * NewerDataBar.
 */

import { Trans, useLingui } from '@lingui/react/macro'
import { useEscapeDismiss } from './useEscapeDismiss'
import { itemsInTwoGroupsText, untangledText, type LoadNotes } from '../newer/loadNotes'

interface OpenNoticeBarProps {
  notes: LoadNotes
  onDismiss: () => void
}

// Placed by FileNoticeColumn, below NewerDataBar when both show.
const CARD_STYLE: React.CSSProperties = {
  pointerEvents: 'auto',
  width: '100%',
  boxSizing: 'border-box',
  background: 'var(--surface-overlay, #2a2a2a)',
  border: '1px solid var(--border-strong, #4a4a4a)',
  borderRadius: 'var(--radius-control, 6px)',
  boxShadow: 'var(--shadow-palette, 0 8px 32px rgba(0,0,0,0.6))',
  padding: '14px 16px',
  fontFamily: 'var(--font-family-ui, system-ui, sans-serif)',
  color: 'var(--text-secondary, #ddd)',
}

const BODY_STYLE: React.CSSProperties = {
  fontSize: 'var(--font-size-body, 12px)',
  color: 'var(--text-tertiary, #ccc)',
  lineHeight: 1.5,
}

const BUTTON_ROW_STYLE: React.CSSProperties = { display: 'flex', justifyContent: 'flex-end', marginTop: '12px' }

const BUTTON_STYLE: React.CSSProperties = {
  padding: '5px 14px',
  background: 'var(--surface-input, #444)',
  color: 'var(--text-primary, #eee)',
  border: '1px solid var(--border-strong, transparent)',
  borderRadius: 'var(--radius-control, 4px)',
  fontSize: 'var(--font-size-menu-item, 13px)',
  fontFamily: 'var(--font-family-ui, system-ui, sans-serif)',
  cursor: 'pointer',
}

export function OpenNoticeBar({ notes, onDismiss }: OpenNoticeBarProps) {
  const { t } = useLingui()
  const active = notes.groupsUntangled > 0 || notes.itemsInTwoGroups > 0
  useEscapeDismiss(onDismiss, active)
  if (!active) return null
  return (
    <div style={CARD_STYLE} role="status" aria-label={t`File notice`} data-testid="open-notice-bar">
      {notes.groupsUntangled > 0 && (
        <div style={BODY_STYLE} data-testid="open-notice-untangled">
          {untangledText(notes.groupsUntangled)}
        </div>
      )}
      {notes.itemsInTwoGroups > 0 && (
        <div style={BODY_STYLE} data-testid="open-notice-two-groups">
          {itemsInTwoGroupsText(notes.itemsInTwoGroups)}
        </div>
      )}
      <div style={BUTTON_ROW_STYLE}>
        <button style={BUTTON_STYLE} onClick={onDismiss} data-testid="open-notice-dismiss">
          <Trans>Dismiss</Trans>
        </button>
      </div>
    </div>
  )
}
