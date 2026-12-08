/**
 * ListSheet — the bottom sheet that draws a plugin's list in Shop Mode
 * (docs/design/plugins/impl/M5-PLAN.md D42 to D47), on the shared `Sheet.tsx`
 * frame. It reads an `OpenSheet` (neutral shapes in `preview/pluginUiTypes.ts`)
 * and owns no state but its rows' press timers. `plugins/PluginListSheet.tsx`
 * is the plugin-side name for it.
 *
 * It lives here, in code every build carries, because `ShopApp.tsx` draws it
 * where it draws the Parts sheet and may import nothing of `plugins/` (the
 * preview wall); like `Sheet.tsx` and `ExtraPageRows.tsx` it is unreachable
 * in a production build, where no store is ever handed over. Every word it
 * says is a catalog message; the words of a list itself (its title, rows and
 * the one-line state message) come from the store as data.
 *
 * An entity row (its `node` is set) behaves as a Parts row: tap selects,
 * long press isolates, the eye hides or shows, and it dims while its node
 * is in `hiddenKeys`. A plain row is a tap and nothing else, reported by id.
 */
import { useCallback, useEffect, useRef, type RefObject } from 'react'
import { useLingui } from '@lingui/react/macro'
import { nodeKey, type NodeRef } from '../panels/treeModel'
import type { OpenSheet, SheetRowView } from '../preview/pluginUiTypes'
import { EyeIcon, EyeOffIcon } from './icons'
import { rowSubtitle } from './listRows'
import type { ShopOrientation } from './orientation'
import { Sheet } from './Sheet'
import type { SheetDetent } from './sheetDetents'
import { LONG_PRESS_MS, LONG_PRESS_SLOP_PX } from './ShopApp'

export interface ListSheetProps {
  sheet: OpenSheet
  /** Shop's `hiddenKeys` (`nodeKey`s). */
  hiddenKeys: ReadonlySet<string>
  orientation: ShopOrientation
  containerRef: RefObject<HTMLDivElement | null>
  detent: SheetDetent
  onDetentChange: (detent: SheetDetent) => void
  onHeightChange?: (heightPx: number) => void
  /** A tap on an entity row. */
  onSelectRow: (node: NodeRef) => void
  /** A long press on an entity row. */
  onLongPressRow: (node: NodeRef) => void
  /** The eye of an entity row. */
  onToggleNode: (node: NodeRef) => void
  /** A tap on a plain row. */
  onPlainRow: (rowId: string) => void
  onClose: () => void
}

export function ListSheet({
  sheet,
  hiddenKeys,
  orientation,
  containerRef,
  detent,
  onDetentChange,
  onHeightChange,
  onSelectRow,
  onLongPressRow,
  onToggleNode,
  onPlainRow,
  onClose,
}: ListSheetProps) {
  const { t } = useLingui()
  const title = (
    <div style={{ flex: 1, minWidth: 0, display: 'flex', flexDirection: 'column', gap: '2px' }}>
      <span style={{ ...ellipsis, fontFamily: 'var(--font-family-ui)', fontSize: '16px', fontWeight: 600, lineHeight: 1.2, color: 'var(--shop-text)' }}>{sheet.title}</span>
      <span style={{ ...ellipsis, fontFamily: 'var(--font-family-ui)', fontSize: '12px', color: 'var(--shop-text-muted)' }}>{sheet.pluginName}</span>
    </div>
  )
  const actions = (
    <div style={{ display: 'flex', alignItems: 'center', gap: '8px', minWidth: 0 }}>
      {sheet.peek !== '' && (
        <span
          style={{
            ...ellipsis,
            maxWidth: '140px',
            fontFamily: 'var(--font-family-ui)', fontSize: '11.5px', fontWeight: 600,
            color: 'var(--shop-on-accent)', background: 'var(--shop-accent-fill)', borderRadius: '9px', padding: '7px 11px',
          }}
        >
          {sheet.peek}
        </span>
      )}
      <button
        type="button"
        aria-label={t`Close list`}
        onPointerDown={(e) => e.stopPropagation()}
        onClick={onClose}
        style={{
          flexShrink: 0, width: 'var(--hit-min)', height: 'var(--hit-min)', margin: 'calc((30px - var(--hit-min)) / 2) 0',
          display: 'flex', alignItems: 'center', justifyContent: 'center',
          background: 'none', border: 'none', cursor: 'pointer', color: 'var(--shop-text-muted)',
          fontFamily: 'var(--font-family-ui)', fontSize: '22px', lineHeight: 1,
        }}
      >
        <span aria-hidden="true">{'×'}</span>
      </button>
    </div>
  )

  return (
    <Sheet
      testId="plugin-sheet"
      orientation={orientation}
      containerRef={containerRef}
      detent={detent}
      onDetentChange={onDetentChange}
      onHeightChange={onHeightChange}
      title={title}
      actions={actions}
      dialogLabel={sheet.title}
    >
      {sheet.message !== null && (
        <div
          role="status"
          style={{ padding: '18px 16px', fontFamily: 'var(--font-family-ui)', fontSize: '14px', color: 'var(--shop-text-muted)' }}
        >
          {sheet.message}
        </div>
      )}
      {sheet.sections.map((section) => (
        <div key={section.id}>
          <div
            style={{
              position: 'sticky', top: 0, padding: '8px 16px', background: 'var(--surface-sheet)',
              borderBottom: '1px solid var(--shop-hairline-2)',
              fontFamily: 'var(--font-family-ui)', fontSize: '11.5px', fontWeight: 600, letterSpacing: '0.06em',
              textTransform: 'uppercase', color: 'var(--shop-text-muted)',
            }}
          >
            <span>{section.title}</span>
          </div>
          {section.rows.map((row) => (
            <ListRow
              key={row.id}
              row={row}
              hidden={row.node !== null && hiddenKeys.has(nodeKey(row.node))}
              onSelectRow={onSelectRow}
              onLongPressRow={onLongPressRow}
              onToggleNode={onToggleNode}
              onPlainRow={onPlainRow}
            />
          ))}
        </div>
      ))}
    </Sheet>
  )
}

const ellipsis: React.CSSProperties = { overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }

function ListRow({
  row,
  hidden,
  onSelectRow,
  onLongPressRow,
  onToggleNode,
  onPlainRow,
}: {
  row: SheetRowView
  hidden: boolean
  onSelectRow: (node: NodeRef) => void
  onLongPressRow: (node: NodeRef) => void
  onToggleNode: (node: NodeRef) => void
  onPlainRow: (rowId: string) => void
}) {
  const { t } = useLingui()
  const rowLabel = row.label
  // What this draw shows. The handlers read `row.node` again at each press:
  // the store answers for the document as it is then, so a part deleted
  // since this row drew is not selected, isolated or hidden.
  const node = row.node
  // Tap, long press (entity rows only) or scroll, the same shape as a Parts
  // row: a drag past the slop cancels the press.
  const start = useRef<{ x: number; y: number } | null>(null)
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null)
  const fired = useRef(false)
  const clearTimer = useCallback(() => {
    if (timer.current !== null) {
      clearTimeout(timer.current)
      timer.current = null
    }
  }, [])
  // A row that unmounts mid-press must not fire it against a list that is gone.
  useEffect(() => clearTimer, [clearTimer])

  const onDown = (ev: React.PointerEvent<HTMLDivElement>): void => {
    start.current = { x: ev.clientX, y: ev.clientY }
    fired.current = false
    clearTimer()
    if (row.node === null) return
    timer.current = setTimeout(() => {
      timer.current = null
      fired.current = true
      const now = row.node
      if (now !== null) onLongPressRow(now)
    }, LONG_PRESS_MS)
  }
  const onMove = (ev: React.PointerEvent<HTMLDivElement>): void => {
    const s = start.current
    if (s === null) return
    const dx = ev.clientX - s.x
    const dy = ev.clientY - s.y
    if (dx * dx + dy * dy > LONG_PRESS_SLOP_PX * LONG_PRESS_SLOP_PX) {
      clearTimer()
      start.current = null
    }
  }
  const onUp = (): void => {
    clearTimer()
    const pressed = start.current !== null
    start.current = null
    if (!pressed || fired.current) return
    const now = row.node
    if (now === null) onPlainRow(row.id)
    else onSelectRow(now)
  }
  const subtitle = rowSubtitle(row)

  return (
    <div
      data-testid={`plugin-sheet-row-${row.id}`}
      onPointerDown={onDown}
      onPointerMove={onMove}
      onPointerUp={onUp}
      onPointerCancel={() => {
        clearTimer()
        start.current = null
      }}
      style={{
        display: 'flex', alignItems: 'center', gap: '10px', minHeight: '54px', padding: '0 16px',
        borderBottom: '1px solid var(--shop-hairline-2)',
        fontFamily: 'var(--font-family-ui)', cursor: 'pointer', userSelect: 'none', touchAction: 'pan-y',
        opacity: hidden ? 0.42 : 1,
      }}
    >
      <span style={{ flex: 1, minWidth: 0, display: 'flex', flexDirection: 'column', gap: '3px', padding: '8px 0' }}>
        <span style={{ ...ellipsis, fontSize: '15px', fontWeight: 500, color: 'var(--shop-text)' }}>{row.label}</span>
        {subtitle !== '' && (
          <span style={{ ...ellipsis, fontFamily: 'var(--font-family-mono)', fontSize: '12px', color: 'var(--shop-text-dim)' }}>{subtitle}</span>
        )}
      </span>
      {node !== null && (
        <button
          type="button"
          aria-label={hidden ? t`Show ${rowLabel}` : t`Hide ${rowLabel}`}
          onPointerDown={(e) => e.stopPropagation()}
          onClick={(e) => {
            e.stopPropagation()
            const now = row.node
            if (now !== null) onToggleNode(now)
          }}
          style={{
            flexShrink: 0, width: '48px', height: '48px', display: 'flex', alignItems: 'center', justifyContent: 'flex-end',
            background: 'none', border: 'none', cursor: 'pointer', padding: 0,
            color: hidden ? 'var(--shop-text-faint)' : 'var(--shop-text-muted)',
          }}
        >
          {hidden ? <EyeOffIcon size={20} /> : <EyeIcon size={20} />}
        </button>
      )}
    </div>
  )
}
