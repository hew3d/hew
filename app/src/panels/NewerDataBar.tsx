/**
 * NewerDataBar — the non-blocking notice after opening a file with features
 * from a newer Hew (future-proof-files D24, D25). Same card as the SketchUp
 * loss notice: dismissible, never a modal, and gone when another document is
 * loaded. It only says what the save will do; nothing here changes the file.
 */

import { Trans, useLingui } from '@lingui/react/macro'
import { useEscapeDismiss } from './useEscapeDismiss'
import { newerBarReadonlyText, newerBarText, type NewerBar } from '../newer/newerData'

interface NewerDataBarProps {
  bar: NewerBar
  onDismiss: () => void
}

// Placed by FileNoticeColumn, which stacks it with the open notice.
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

export function NewerDataBar({ bar, onDismiss }: NewerDataBarProps) {
  const { t } = useLingui()
  useEscapeDismiss(onDismiss)
  const readonlyText = newerBarReadonlyText(bar)
  return (
    <div style={CARD_STYLE} role="status" aria-label={t`Newer file notice`} data-testid="newer-data-bar">
      <div style={BODY_STYLE}>{newerBarText(bar)}</div>
      {readonlyText !== null && (
        <div style={BODY_STYLE} data-testid="newer-data-readonly">
          {readonlyText}
        </div>
      )}
      {bar.approx && (
        <div style={BODY_STYLE} data-testid="newer-data-approx">
          <Trans>Some are shown approximately.</Trans>
        </div>
      )}
      <div style={BUTTON_ROW_STYLE}>
        <button style={BUTTON_STYLE} onClick={onDismiss} data-testid="newer-data-dismiss">
          <Trans>Dismiss</Trans>
        </button>
      </div>
    </div>
  )
}
