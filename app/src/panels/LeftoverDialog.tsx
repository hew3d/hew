/**
 * LeftoverDialog — offered after a file from a newer Hew opens with data that
 * no longer matches the model (future-proof-files D25, D27). "Keep" is the
 * default and so is Escape: it writes nothing, and the file keeps the data.
 * "Clean up" removes it and marks the document changed; that cannot be undone.
 */

import { useEffect } from 'react'
import { Trans } from '@lingui/react/macro'
import { t } from '@lingui/core/macro'
import { isComposingKey } from '../input/keyboard'
import { useBusyReason } from './busyReason'
import { leftoverBodyText, leftoverLines, leftoverLineText, type Leftover } from '../newer/newerData'

interface LeftoverDialogProps {
  leftovers: readonly Leftover[]
  onKeep: () => void
  onCleanUp: () => void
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
  minWidth: '340px',
  maxWidth: '480px',
  fontFamily: 'var(--font-family-ui, system-ui, sans-serif)',
  color: 'var(--text-secondary, #ddd)',
}

const HEADING_STYLE: React.CSSProperties = {
  fontSize: '15px',
  fontWeight: 600,
  color: 'var(--text-primary, #eee)',
  marginBottom: '12px',
}

const BODY_STYLE: React.CSSProperties = {
  fontSize: 'var(--font-size-body, 13px)',
  color: 'var(--text-tertiary, #ccc)',
  marginBottom: '16px',
  lineHeight: '1.5',
}

const BUTTON_ROW_STYLE: React.CSSProperties = { display: 'flex', justifyContent: 'flex-end', gap: '10px' }

const KEEP_STYLE: React.CSSProperties = {
  padding: '6px 20px',
  background: 'var(--accent-base, #3a5e9e)',
  color: 'var(--accent-text-strong, #fff)',
  border: 'none',
  borderRadius: 'var(--radius-control, 4px)',
  fontSize: 'var(--font-size-menu-item, 13px)',
  fontFamily: 'var(--font-family-ui, system-ui, sans-serif)',
  cursor: 'pointer',
}

const CLEAN_STYLE: React.CSSProperties = {
  ...KEEP_STYLE,
  background: 'var(--surface-input, #444)',
  color: 'var(--text-primary, #eee)',
  border: '1px solid var(--border-strong, transparent)',
}

export function LeftoverDialog({ leftovers, onKeep, onCleanUp }: LeftoverDialogProps) {
  const busyReason = useBusyReason()
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (isComposingKey(e)) return
      if (e.key === 'Escape') {
        e.preventDefault()
        e.stopPropagation()
        onKeep()
      }
    }
    document.addEventListener('keydown', onKeyDown)
    return () => document.removeEventListener('keydown', onKeyDown)
  }, [onKeep])
  const heading = t`Leftover data from a newer Hew`
  return (
    <div style={OVERLAY_STYLE} onClick={onKeep} data-testid="leftover-dialog-overlay">
      <div style={DIALOG_STYLE} onClick={(e) => e.stopPropagation()} role="dialog" aria-modal="true" aria-label={heading} data-testid="leftover-dialog">
        <div style={HEADING_STYLE}>{heading}</div>
        <div style={BODY_STYLE}>
          <div>{leftoverBodyText(leftovers.length)}</div>
          <ul style={{ margin: '6px 0 0', paddingInlineStart: '18px' }}>
            {leftoverLines(leftovers).map((line) => (
              <li key={line.feature}>{leftoverLineText(line)}</li>
            ))}
          </ul>
        </div>
        <div style={BUTTON_ROW_STYLE}>
          <button
            style={CLEAN_STYLE}
            disabled={busyReason !== undefined}
            title={busyReason}
            onClick={onCleanUp}
            data-testid="leftover-clean-up"
          >
            <Trans>Clean up</Trans>
          </button>
          <button style={KEEP_STYLE} onClick={onKeep} autoFocus data-testid="leftover-keep">
            <Trans>Keep</Trans>
          </button>
        </div>
      </div>
    </div>
  )
}
