/**
 * FileNoticeColumn — the one bottom-anchored place for the non-blocking
 * notices about the current file: the SketchUp save notice, NewerDataBar and
 * OpenNoticeBar, in that order. The cards stack in a column with a gap, so
 * however tall any grows (long translations, a narrow window) none covers
 * another. The column itself takes no clicks; only the cards do. Its padding
 * leaves room for the cards' shadows, which a scrolling column would
 * otherwise clip.
 */

import type { ReactNode } from 'react'

/** Room for a card's shadow (`--shadow-palette`: 8px offset, 32px blur). */
const SHADOW_ROOM = 24

const COLUMN_STYLE: React.CSSProperties = {
  position: 'fixed',
  left: '50%',
  // The cards' bottom edge sits 56px up, above the status bar.
  bottom: `${56 - SHADOW_ROOM}px`,
  transform: 'translateX(-50%)',
  zIndex: 1900,
  display: 'flex',
  flexDirection: 'column',
  gap: '8px',
  width: `min(${440 + 2 * SHADOW_ROOM}px, 100vw)`,
  boxSizing: 'border-box',
  padding: `${SHADOW_ROOM}px`,
  maxHeight: `calc(100vh - ${56 + 56 - SHADOW_ROOM}px)`,
  overflowY: 'auto',
  pointerEvents: 'none',
}

export function FileNoticeColumn({ children }: { children: ReactNode }) {
  return (
    <div style={COLUMN_STYLE} data-testid="file-notice-column">
      {children}
    </div>
  )
}
