/**
 * PartsSheet — Shop Mode's Parts sheet, the "Cutlist" (design_handoff_shop_
 * mode/README.md §1 "Sheet header" + §2 "Cutlist"): an iOS-style BOTTOM
 * sheet over the fullscreen viewport in BOTH orientations, merging the
 * Outliner + Tags intents into one mobile list built from
 * `partsSheetModel.ts`'s pure section/row builder (itself a read of the
 * SAME `treeModel.ts`/`tagModel.ts` logic the desktop DocumentTree/
 * TagsPanel use — those two panels are untouched).
 *
 * Landscape used to render a wholly different left-edge SIDE sheet (a
 * 44px tab that toggled open to a 340px panel) — Kurt's on-device playtest
 * called for removing that composition entirely: landscape now uses this
 * SAME bottom sheet as portrait, just width-capped and centered over the
 * bottom edge (the root style below) rather than full-bleed — the detent
 * state machine, drag math, and row content are otherwise identical between
 * the two orientations, not forked. `ShopApp.tsx`'s landscape layout keeps
 * its right rail (tools) as a separate, unrelated floating object — this
 * component no longer renders anything landscape-specific beyond its own
 * root's width/position.
 *
 * `detent` is a CONTROLLED prop, owned by `ShopApp.tsx` (`onDetentChange`
 * settles it) rather than this component's own `useState` — a local
 * `useState('peek')` would reset on a `ShopApp` remount (the kernel reload
 * path) instead of surviving it. This component still owns every bit of the
 * DRAG/SNAP math itself (`dragHeightPx`, `containerHeightPx`, the pointer
 * handlers below) — only the SETTLED detent value lives one level up.
 *
 * The chrome (handle, header row, detents, drag, scroll area, portrait/
 * landscape placement, `onHeightChange`) lives in `Sheet.tsx`; this file
 * supplies the Cutlist title, the header chips, the column header and the
 * rows. Three detents (`sheetDetents.ts`), driven by a touch drag anywhere in the
 * header (handle bar + title row — the design's "whole header remains the
 * drag surface"; the column-header/row list below it is NOT part of the
 * drag zone, its own vertical scroll gesture would fight a drag-anywhere
 * handle): peek, half, full — snapping to the nearest one on release,
 * tracking the pointer 1:1 while dragging. The header's own unit chip
 * `stopPropagation`s on `pointerDown` (matching `EyeToggle`'s existing
 * precedent below) so a tap on it is never also read as the start of a
 * (zero-distance, so harmless either way) drag. The header used to also
 * carry a "Pull up"/"Pull down" text link duplicating the handle's own
 * affordance — removed (Kurt's playtest call: the drag handle alone is
 * the affordance) without touching the drag surface itself.
 *
 * Column header (metric only — hidden in imperial, where each row is
 * stacked instead) + tag sections (color dot via `tagPalette.ts`, name +
 * count, tinted row background, "Hide all"/"Show all" master toggle) + part
 * rows (metric: three right-aligned mono columns; imperial: a stacked
 * name/dims line so nothing wraps or clips — design §2) round out the
 * content. Every dimension goes through `settings/units.formatLengthIn`
 * with the LIVE current format (subscribed below), never the app-wide
 * singleton `formatLength` this file used before Wave 2 — a `LengthFormat`
 * change (this sheet's own unit chip, the Settings picker, or the desktop
 * window) must re-render every row immediately.
 *
 * The sheet composes with long-press isolate (`ShopApp.tsx`'s `pushHidden`)
 * rather than fighting it — this component only reports taps/toggles
 * upward, it owns no hidden-state itself. Tap a row: `onSelectRow`
 * (highlight + zoom). Long-press a row: `onLongPressRow` (isolate).
 */
import { useCallback, useEffect, useMemo, useRef } from 'react'
import { useLingui } from '@lingui/react/macro'
import { i18n } from '@lingui/core'
import type { Scene as WasmScene } from '../wasm/loader'
import {
  formatLengthIn,
  LENGTH_FORMAT_SHORT_LABEL,
  LENGTH_FORMAT_NAME,
  LENGTH_SYSTEM_OF,
  type LengthFormat,
} from '../settings/units'
import { useLengthDisplay } from '../settings/useLengthDisplay'
import { nodeKey, type NodeRef } from '../panels/treeModel'
import { buildPartsSheetSections, totalPartCount, visiblePartCount, type PartsSheetRow, type PartsSheetSection } from './partsSheetModel'
import type { SheetDetent } from './sheetDetents'
import { Sheet } from './Sheet'
import { colorForTagPath, hexToRgba, UNFILED_TAG_COLOR } from './tagPalette'
import { ChevronDownIcon, EyeIcon, EyeOffIcon } from './icons'
import type { ShopOrientation } from './orientation'
import { LONG_PRESS_MS, LONG_PRESS_SLOP_PX } from './ShopApp'

export interface PartsSheetProps {
  scene: WasmScene
  hiddenKeys: ReadonlySet<string>
  hiddenTagPaths: ReadonlySet<string>
  /** Selects only the root's width/position (module doc) — every row/
   *  section/detent below is shared, unforked, between orientations. */
  orientation: ShopOrientation
  /** Long-press isolate's current target, or `null` — unioned into every
   *  row's `hidden` flag (`partsSheetModel.ts`'s module doc) so the sheet
   *  never shows a stale "visible" eye for a part isolate is hiding. */
  isolatedNode: NodeRef | null
  /** The currently selected node (whatever tap-to-inspect or a previous row
   *  tap last selected), or `null` — drives a row's terracotta "selected"
   *  wash (design §2). Compared by `nodeKey`, not by reference. */
  selectedNode: NodeRef | null
  /** The fullscreen viewport container this sheet floats over — its height
   *  is what "half"/"full" are fractions OF (see `sheetDetents.ts`). */
  containerRef: React.RefObject<HTMLDivElement | null>
  /** The sheet's SETTLED detent — controlled, owned by `ShopApp.tsx` (see
   *  this file's module doc on why). */
  detent: SheetDetent
  /** Settles `detent` to a new value — fired on drag-release snap only.
   *  Never fired mid-drag: `dragHeightPx` below tracks an in-progress drag
   *  locally so every intermediate frame doesn't round-trip through the
   *  parent. */
  onDetentChange: (detent: SheetDetent) => void
  onToggleNode: (node: NodeRef) => void
  onToggleTagPath: (path: string[]) => void
  onSelectRow: (node: NodeRef) => void
  onLongPressRow: (node: NodeRef) => void
  /** The header's unit chip (design §1) opens the SAME `UnitPicker`
   *  `ShopApp.tsx` renders for the overflow menu's Settings row — this
   *  component only requests it, never renders the picker itself. */
  onOpenUnitPicker: () => void
  /** Reports this sheet's own CURRENT height (px) on every change — detent
   *  settle AND live drag alike, in BOTH orientations now (the old
   *  landscape side sheet reported a WIDTH instead — module doc, that
   *  concept is gone with it). `ShopApp.tsx`'s workbench dock/toast track
   *  wherever this sheet's top edge currently is. Optional so tests/other
   *  embeddings that don't care about toast placement can omit it. */
  onHeightChange?: (heightPx: number) => void
}

export function PartsSheet({
  scene,
  hiddenKeys,
  hiddenTagPaths,
  orientation,
  isolatedNode,
  selectedNode,
  containerRef,
  detent,
  onDetentChange,
  onToggleNode,
  onToggleTagPath,
  onSelectRow,
  onLongPressRow,
  onOpenUnitPicker,
  onHeightChange,
}: PartsSheetProps) {
  const { t } = useLingui()

  const sections = useMemo(
    () => buildPartsSheetSections(scene, hiddenKeys, hiddenTagPaths, isolatedNode),
    [scene, hiddenKeys, hiddenTagPaths, isolatedNode],
  )
  const totalCount = useMemo(() => totalPartCount(sections), [sections])
  const visibleCount = useMemo(() => visiblePartCount(sections), [sections])
  const shownLabel = t`${visibleCount} of ${totalCount} shown`

  // Live length format (design §1's unit chip must reflect — and every
  // row's dims must re-render on — ANY change: this sheet's own chip, the
  // Settings picker, or another window under Tauri, `settings/units.ts`'s
  // module doc on cross-window sync).
  const { format: unit } = useLengthDisplay()
  const metric = LENGTH_SYSTEM_OF[unit] === 'metric'

  const title = (
    <span style={{ fontFamily: 'var(--font-family-ui)', fontSize: '16px', fontWeight: 600, lineHeight: 1.2, color: 'var(--shop-text)', flexShrink: 0 }}>
      {t`Cutlist`}
    </span>
  )
  const actions = (
    <div style={{ display: 'flex', alignItems: 'center', gap: '8px', minWidth: 0 }}>
      <span style={{
        fontFamily: 'var(--font-family-ui)', fontSize: '11.5px', fontWeight: 600, whiteSpace: 'nowrap',
        // --shop-accent-fill, not the mark/wash --shop-accent itself
        // (tokens.css's own doc comment on it) — this is cream TEXT
        // on the fill, which needs the ≥4.5:1 darker terracotta.
        color: 'var(--shop-on-accent)', background: 'var(--shop-accent-fill)', borderRadius: '9px', padding: '7px 11px',
      }}>
        {shownLabel}
      </span>
      <UnitChip unit={unit} onOpenUnitPicker={onOpenUnitPicker} />
    </div>
  )
  // Column header (design §2): metric only — an imperial format's rows
  // are stacked instead (each carries its own L/W/H letters inline),
  // so a fixed-column header above them would describe nothing.
  const subheader = metric ? (
    <div style={{
      display: 'flex', alignItems: 'center', height: '22px', padding: '0 16px', flex: '0 0 auto',
      fontFamily: 'var(--font-family-mono)', fontSize: '10px', fontWeight: 600, letterSpacing: '0.08em',
      color: 'var(--shop-text-faint)',
    }}>
      <span style={{ flex: 1 }}>{t`PART`}</span>
      <span style={{ width: '64px', textAlign: 'right', color: 'var(--shop-axis-l)' }}>{t({ context: 'axis', comment: 'One-letter label for the length of a part', message: 'L' })}</span>
      <span style={{ width: '64px', textAlign: 'right', color: 'var(--shop-axis-w)' }}>{t({ context: 'axis', comment: 'One-letter label for the width of a part', message: 'W' })}</span>
      <span style={{ width: '64px', textAlign: 'right', color: 'var(--shop-axis-h)' }}>{t({ context: 'axis', comment: 'One-letter label for the height of a part', message: 'H' })}</span>
      <span aria-hidden="true" style={{ width: '48px', flexShrink: 0 }} />
    </div>
  ) : undefined

  return (
    <Sheet
      testId="parts-sheet"
      orientation={orientation}
      containerRef={containerRef}
      detent={detent}
      onDetentChange={onDetentChange}
      onHeightChange={onHeightChange}
      title={title}
      actions={actions}
      subheader={subheader}
    >
      {sections.map((section) => (
        <SectionBlock
          key={section.key}
          section={section}
          unit={unit}
          selectedNode={selectedNode}
          onToggleNode={onToggleNode}
          onToggleTagPath={onToggleTagPath}
          onSelectRow={onSelectRow}
          onLongPressRow={onLongPressRow}
        />
      ))}
    </Sheet>
  )
}

/** The header's unit chip (design §1).
 *
 *  Hit target: the design's 7×11px-padded chip alone is well under the
 *  44px `--hit-min` floor, but simply padding IT out would visibly grow
 *  the chip's own background/border pill — so the extra padding lands on
 *  this OUTER (invisible: no background/border of its own) button instead,
 *  cancelled by an equal-magnitude negative margin so the header row's
 *  layout doesn't inflate to match; the chip's real look (background,
 *  border, radius, its own 7×11 padding) moves to the inner span, sized
 *  exactly as before. Same technique as the section "Hide all"/"Show all"
 *  button below. */
function UnitChip({ unit, onOpenUnitPicker }: { unit: LengthFormat; onOpenUnitPicker: () => void }) {
  const { t } = useLingui()
  const unitName = i18n._(LENGTH_FORMAT_NAME[unit])
  return (
    <button
      type="button"
      aria-label={t`Units: ${unitName}`}
      onPointerDown={(e) => e.stopPropagation()}
      onClick={onOpenUnitPicker}
      style={{
        display: 'flex', alignItems: 'center', justifyContent: 'center', flexShrink: 0,
        background: 'none', border: 'none', cursor: 'pointer',
        padding: 'calc((var(--hit-min) - 30px) / 2) 0',
        margin: 'calc((30px - var(--hit-min)) / 2) 0',
      }}
    >
      <span style={{
        display: 'flex', alignItems: 'center', gap: '5px', whiteSpace: 'nowrap',
        fontFamily: 'var(--font-family-mono)', fontSize: '12px', fontWeight: 600, color: 'var(--shop-text)',
        background: 'var(--shop-eyebg)', border: '1px solid var(--shop-hairline)', borderRadius: '9px',
        padding: '7px 11px',
      }}>
        {LENGTH_FORMAT_SHORT_LABEL[unit]}
        <ChevronDownIcon size={11} />
      </span>
    </button>
  )
}

function SectionBlock({
  section,
  unit,
  selectedNode,
  onToggleNode,
  onToggleTagPath,
  onSelectRow,
  onLongPressRow,
}: {
  section: PartsSheetSection
  unit: LengthFormat
  selectedNode: NodeRef | null
  onToggleNode: (node: NodeRef) => void
  onToggleTagPath: (path: string[]) => void
  onSelectRow: (node: NodeRef) => void
  onLongPressRow: (node: NodeRef) => void
}) {
  const { t } = useLingui()
  // Catch-all "Unfiled"/"Parts" section: the design's reserved fixed color,
  // never hashed (tagPalette.ts's module doc) — every real tag section gets
  // a stable hash-derived hue instead.
  const color = section.path === null ? UNFILED_TAG_COLOR : colorForTagPath(section.path)
  return (
    <div>
      <div
        style={{
          position: 'sticky',
          top: 0,
          display: 'flex',
          alignItems: 'center',
          gap: '8px',
          padding: '8px 16px',
          background: hexToRgba(color, 0.08),
          fontFamily: 'var(--font-family-ui)',
        }}
      >
        <span aria-hidden="true" style={{ width: '9px', height: '9px', borderRadius: '3px', background: color, flexShrink: 0 }} />
        <span style={{
          flex: 1, minWidth: 0, overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap',
          fontSize: '13px', fontWeight: 600, color: 'var(--shop-text)',
        }}>
          {section.label} · {section.rows.length}
        </span>
        {/* No master toggle for the untagged catch-all — nothing backs one
            (partsSheetModel.ts's module doc). Hit target: same outer-
            padding/negative-margin/inner-span technique as `UnitChip`
            above — the visible pill (background/radius/its own padding)
            stays on the inner span so growing the hit box doesn't grow
            the pill itself. */}
        {section.path !== null && (
          <button
            type="button"
            onPointerDown={(e) => e.stopPropagation()}
            onClick={(e) => { e.stopPropagation(); onToggleTagPath(section.path as string[]) }}
            style={{
              flexShrink: 0, background: 'none', border: 'none', cursor: 'pointer',
              display: 'flex', alignItems: 'center',
              padding: 'calc((var(--hit-min) - 25px) / 2) 0',
              margin: 'calc((25px - var(--hit-min)) / 2) 0',
            }}
          >
            <span style={{
              fontFamily: 'var(--font-family-ui)', fontWeight: 500, fontSize: '11px',
              color: 'var(--shop-text-muted)', background: 'var(--shop-eyebg)',
              borderRadius: '8px', padding: '6px 10px',
            }}>
              {section.hidden ? t`Show all` : t`Hide all`}
            </span>
          </button>
        )}
      </div>
      {section.rows.map((row) => (
        <PartRow
          key={`${row.node.kind}:${row.node.id}`}
          row={row}
          unit={unit}
          selected={selectedNode !== null && nodeKey(row.node) === nodeKey(selectedNode)}
          onToggleNode={onToggleNode}
          onSelectRow={onSelectRow}
          onLongPressRow={onLongPressRow}
        />
      ))}
    </div>
  )
}

function PartRow({
  row,
  unit,
  selected,
  onToggleNode,
  onSelectRow,
  onLongPressRow,
}: {
  row: PartsSheetRow
  unit: LengthFormat
  selected: boolean
  onToggleNode: (node: NodeRef) => void
  onSelectRow: (node: NodeRef) => void
  onLongPressRow: (node: NodeRef) => void
}) {
  const { t } = useLingui()
  const rowLabel = row.label
  // Tap-vs-long-press-vs-scroll, the SAME shape as ShopApp.tsx's viewport
  // wrapper handlers (shared timing constants) — a row sits inside a
  // scrollable list, so a drag-to-scroll starting on one must cancel the
  // long-press timer rather than firing isolate mid-scroll.
  const pressStartRef = useRef<{ x: number; y: number } | null>(null)
  const longPressTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null)
  const firedLongPressRef = useRef(false)

  const clearTimer = useCallback(() => {
    if (longPressTimerRef.current !== null) {
      clearTimeout(longPressTimerRef.current)
      longPressTimerRef.current = null
    }
  }, [])

  // Disarm on unmount: rows unmount wholesale when the document swaps (or
  // the sheet's sections rebuild), and an armed timer surviving that would
  // fire `onLongPressRow` with a node from the torn-down list — against
  // whatever document is loaded by then.
  useEffect(() => clearTimer, [clearTimer])

  const handlePointerDown = useCallback((ev: React.PointerEvent<HTMLDivElement>) => {
    pressStartRef.current = { x: ev.clientX, y: ev.clientY }
    firedLongPressRef.current = false
    clearTimer()
    longPressTimerRef.current = setTimeout(() => {
      longPressTimerRef.current = null
      firedLongPressRef.current = true
      onLongPressRow(row.node)
    }, LONG_PRESS_MS)
  }, [clearTimer, onLongPressRow, row.node])

  const handlePointerMove = useCallback((ev: React.PointerEvent<HTMLDivElement>) => {
    const start = pressStartRef.current
    if (start === null) return
    const dx = ev.clientX - start.x
    const dy = ev.clientY - start.y
    if (dx * dx + dy * dy > LONG_PRESS_SLOP_PX * LONG_PRESS_SLOP_PX) clearTimer()
  }, [clearTimer])

  const handlePointerUp = useCallback(() => {
    clearTimer()
    pressStartRef.current = null
    if (!firedLongPressRef.current) onSelectRow(row.node)
  }, [clearTimer, onSelectRow, row.node])

  // Imperial: a stacked name/dims line (design §2) so nothing wraps or
  // clips. Metric: three right-aligned mono columns matching the column
  // header above. Both share the row's outer div/pointer-handling; only
  // the NAME+DIMS content differs.
  const imperial = LENGTH_SYSTEM_OF[unit] === 'imperial'
  const nameColor = selected ? 'var(--shop-accent-text)' : 'var(--shop-text)'
  const nameWeight = selected ? 700 : 500

  return (
    <div
      onPointerDown={handlePointerDown}
      onPointerMove={handlePointerMove}
      onPointerUp={handlePointerUp}
      onPointerCancel={() => { clearTimer(); pressStartRef.current = null }}
      style={{
        display: 'flex',
        alignItems: 'center',
        gap: '10px',
        minHeight: '54px',
        // Nested indent +14px per depth level (design §2), on top of the
        // row's own 16px base inset.
        padding: `0 16px 0 ${16 + row.depth * 14}px`,
        borderBottom: '1px solid var(--shop-hairline-2)',
        fontFamily: 'var(--font-family-ui)',
        cursor: 'pointer',
        userSelect: 'none',
        touchAction: 'pan-y',
        opacity: row.hidden ? 0.42 : 1,
        background: selected ? 'var(--shop-row-selected-wash)' : 'transparent',
      }}
    >
      {imperial ? (
        <span style={{ flex: 1, minWidth: 0, display: 'flex', flexDirection: 'column', gap: '3px', padding: '8px 0' }}>
          <span style={{
            fontSize: '15px', fontWeight: nameWeight, color: nameColor,
            overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap',
          }}>
            {row.label}
          </span>
          {row.extentsM !== null && (
            <span style={{ fontFamily: 'var(--font-family-mono)', fontSize: '12px', color: 'var(--shop-text-dim)', whiteSpace: 'nowrap' }}>
              <span style={{ color: 'var(--shop-axis-l)' }}>{t({ context: 'axis', comment: 'One-letter label for the length of a part', message: 'L' })}</span> {formatLengthIn(row.extentsM[0], unit)}
              {' · '}
              <span style={{ color: 'var(--shop-axis-w)' }}>{t({ context: 'axis', comment: 'One-letter label for the width of a part', message: 'W' })}</span> {formatLengthIn(row.extentsM[1], unit)}
              {' · '}
              <span style={{ color: 'var(--shop-axis-h)' }}>{t({ context: 'axis', comment: 'One-letter label for the height of a part', message: 'H' })}</span> {formatLengthIn(row.extentsM[2], unit)}
            </span>
          )}
        </span>
      ) : (
        <>
          <span style={{
            flex: 1, minWidth: 0, fontSize: '15px', fontWeight: nameWeight, color: nameColor,
            overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap',
          }}>
            {row.label}
          </span>
          <span style={dimColumnStyle}>{row.extentsM !== null ? formatLengthIn(row.extentsM[0], unit) : ''}</span>
          <span style={dimColumnStyle}>{row.extentsM !== null ? formatLengthIn(row.extentsM[1], unit) : ''}</span>
          <span style={dimColumnStyle}>{row.extentsM !== null ? formatLengthIn(row.extentsM[2], unit) : ''}</span>
        </>
      )}
      <EyeToggle
        hidden={row.hidden}
        onToggle={() => onToggleNode(row.node)}
        label={row.hidden ? t`Show ${rowLabel}` : t`Hide ${rowLabel}`}
      />
    </div>
  )
}

const dimColumnStyle: React.CSSProperties = {
  width: '64px', textAlign: 'right', flexShrink: 0, whiteSpace: 'nowrap',
  fontFamily: 'var(--font-family-mono)', fontSize: '12px', fontWeight: 500, color: 'var(--shop-text-dim)',
}

/** Eye toggle shared by a row's own hide/show — a plain 48×48 hit-area
 *  button (design §2), `stopPropagation`d on pointerdown (not just click)
 *  so it never also arms the owning row's long-press timer (the row's own
 *  `onPointerDown` never runs — matches DocumentTree.tsx's `Row` eye
 *  button's `e.stopPropagation()`, extended to pointer events here since
 *  this row's OWN gesture handling is pointer-based, not click-based). */
function EyeToggle({
  hidden,
  onToggle,
  label,
}: {
  hidden: boolean
  onToggle: () => void
  label: string
}) {
  return (
    <button
      type="button"
      aria-label={label}
      onPointerDown={(e) => e.stopPropagation()}
      onClick={(e) => {
        e.stopPropagation()
        onToggle()
      }}
      style={{
        flexShrink: 0,
        width: '48px',
        height: '48px',
        display: 'flex',
        alignItems: 'center',
        justifyContent: 'flex-end',
        background: 'none',
        border: 'none',
        color: hidden ? 'var(--shop-text-faint)' : 'var(--shop-text-muted)',
        cursor: 'pointer',
        padding: 0,
      }}
    >
      {hidden ? <EyeOffIcon size={20} /> : <EyeIcon size={20} />}
    </button>
  )
}
