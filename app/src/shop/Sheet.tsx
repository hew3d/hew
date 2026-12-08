/**
 * Sheet — Shop Mode's bottom-sheet chrome, lifted out of `PartsSheet.tsx`
 * so another list can sit on the same frame (the plugin list sheet). It owns
 * everything that is not content: the grab handle, the header row, the three
 * detents (`sheetDetents.ts`), the 1:1 drag and snap math, the scroll area,
 * the portrait (normal-flow, full width) and landscape (self-positioned,
 * centered, width-capped) placement, and `onHeightChange`. Its callers own
 * the content and the settled `detent` value (controlled, so it survives a
 * `ShopApp` remount; see `PartsSheet.tsx`'s module doc).
 *
 * Drag surface: the handle bar plus the header row, and nothing below it.
 * The optional `subheader` and the scroll area are siblings outside the
 * pointer-handling div, because the list needs its own vertical scroll
 * gesture, which a drag-anywhere handle would fight. Interactive controls a
 * caller puts in `actions` should `stopPropagation` on `pointerDown` so a tap
 * on one is never also read as the start of a drag.
 */
import { useCallback, useEffect, useRef, useState, type ReactNode, type RefObject } from 'react'
import { clampDragHeightPx, detentHeightPx, nearestDetent, type SheetDetent } from './sheetDetents'
import type { ShopOrientation } from './orientation'
import { LANDSCAPE_RAIL_CLEARANCE_CSS } from './ShopApp'

/** Landscape's own cap on the (otherwise full-bleed) sheet width — wide
 *  enough for the metric column layout to keep breathing room, narrow
 *  enough to stay centered over the bottom edge rather than spanning a
 *  wide phone screen edge-to-edge the way portrait's sheet does. */
const LANDSCAPE_SHEET_MAX_WIDTH_PX = 520

export interface SheetProps {
  /** Selects only the root's width/position; detents and drag are shared. */
  orientation: ShopOrientation
  /** The fullscreen viewport container this sheet floats over — its height
   *  is what "half"/"full" are fractions OF (see `sheetDetents.ts`). */
  containerRef: RefObject<HTMLDivElement | null>
  /** The sheet's SETTLED detent — controlled by the caller. */
  detent: SheetDetent
  /** Settles `detent` to a new value — fired on drag-release snap only,
   *  never mid-drag. */
  onDetentChange: (detent: SheetDetent) => void
  /** Reports this sheet's own CURRENT height (px) on every change, detent
   *  settle and live drag alike, in both orientations. Optional. */
  onHeightChange?: (heightPx: number) => void
  /** `data-testid` of the root; the drag handle's is `${testId}-handle`. */
  testId: string
  /** Left side of the header row, under the grab bar. */
  title: ReactNode
  /** Right side of the header row (chips, buttons). Optional. */
  actions?: ReactNode
  /** A fixed row between the header and the scroll area (the Parts sheet's
   *  column header). Optional; outside the drag surface. */
  subheader?: ReactNode
  /** The scrollable content. */
  children: ReactNode
  /** When set, the root is a dialog with this accessible name. Optional. */
  dialogLabel?: string
}

export function Sheet({
  orientation,
  containerRef,
  detent,
  onDetentChange,
  onHeightChange,
  testId,
  title,
  actions,
  subheader,
  children,
  dialogLabel,
}: SheetProps) {
  const isLandscape = orientation === 'landscape'

  // ---------------------------------------------------------------- container height tracking
  // `sheetDetents.ts`'s half/full fractions need the viewport container's
  // REAL height in px, reactively (a phone rotation mid-session must
  // reflow the detents) — a ResizeObserver on the same containerRef
  // ShopApp already threads through for InspectCard positioning.
  // window.innerHeight is a reasonable pre-measurement default (avoids a
  // 0-height flash on first paint); ResizeObserver is absent in some test
  // runners, guarded rather than assumed.
  const [containerHeightPx, setContainerHeightPx] = useState(
    () => containerRef.current?.clientHeight ?? (typeof window === 'undefined' ? 800 : window.innerHeight),
  )
  useEffect(() => {
    const el = containerRef.current
    if (el === null || typeof ResizeObserver === 'undefined') return
    const ro = new ResizeObserver((entries) => {
      const h = entries[0]?.contentRect.height
      if (h !== undefined) setContainerHeightPx(h)
    })
    ro.observe(el)
    return () => ro.disconnect()
  }, [containerRef])

  // ---------------------------------------------------------------- detent + drag
  // Non-null only while a handle drag is in progress — tracks the pointer
  // 1:1; once it settles (pointerup), `detent`'s own CSS-transitioned
  // height takes back over.
  const [dragHeightPx, setDragHeightPx] = useState<number | null>(null)
  const dragStartRef = useRef<{ startY: number; startHeightPx: number } | null>(null)

  const handlePointerDown = useCallback((ev: React.PointerEvent<HTMLDivElement>) => {
    // Guarded: jsdom (the unit tests) has no Pointer Capture API at all, so
    // an unconditional call here would throw before a synthetic drag ever
    // got the chance to move the sheet.
    if (typeof ev.currentTarget.setPointerCapture === 'function') {
      ev.currentTarget.setPointerCapture(ev.pointerId)
    }
    const startHeightPx = detentHeightPx(detent, containerHeightPx)
    dragStartRef.current = { startY: ev.clientY, startHeightPx }
    setDragHeightPx(startHeightPx)
  }, [detent, containerHeightPx])

  const handlePointerMove = useCallback((ev: React.PointerEvent<HTMLDivElement>) => {
    const start = dragStartRef.current
    if (start === null) return
    // Dragging UP (clientY decreases) grows the sheet — same sign
    // convention as an iOS sheet's grab handle.
    const delta = start.startY - ev.clientY
    setDragHeightPx(clampDragHeightPx(start.startHeightPx + delta, containerHeightPx))
  }, [containerHeightPx])

  const endDrag = useCallback(() => {
    const start = dragStartRef.current
    if (start === null) return
    dragStartRef.current = null
    // Reads `dragHeightPx` directly rather than through `setDragHeightPx`'s
    // functional-updater form: `onDetentChange` crosses into the PARENT's
    // state, and calling a different component's setter from inside a
    // `setState` updater is the "Cannot update a component while rendering a
    // different component" pattern React's dev mode flags. `endDrag` only
    // ever fires from THIS render's own pointerup/pointercancel handlers, so
    // the closed-over `dragHeightPx` is already current.
    const finalHeightPx = dragHeightPx ?? detentHeightPx(detent, containerHeightPx)
    onDetentChange(nearestDetent(finalHeightPx, containerHeightPx))
    setDragHeightPx(null)
  }, [dragHeightPx, detent, containerHeightPx, onDetentChange])

  const heightPx = dragHeightPx ?? detentHeightPx(detent, containerHeightPx)

  useEffect(() => {
    onHeightChange?.(heightPx)
  }, [heightPx, onHeightChange])

  return (
    <div
      data-testid={testId}
      role={dialogLabel === undefined ? undefined : 'dialog'}
      aria-label={dialogLabel}
      style={
        isLandscape
          ? {
              // Self-positioned (unlike portrait's normal-flow root below,
              // which nests inside ShopApp's fused dock+sheet wrapper) —
              // landscape has no dock for this to fuse with, so this floats
              // on its own, centered and width-capped over the bottom edge.
              position: 'absolute', left: '50%', bottom: 0, transform: 'translateX(-50%)', zIndex: 25,
              // Subtracting the right rail's own clearance
              // (`LANDSCAPE_RAIL_CLEARANCE_CSS`, ShopApp.tsx) from both sides
              // keeps the sheet centered while guaranteeing its right edge
              // never crosses into the rail's reserved space.
              width: `min(${LANDSCAPE_SHEET_MAX_WIDTH_PX}px, calc(100% - (2 * ${LANDSCAPE_RAIL_CLEARANCE_CSS})))`,
              height: `${heightPx}px`,
              display: 'flex',
              flexDirection: 'column',
              background: 'var(--surface-sheet)',
              borderRadius: '18px 18px 0 0',
              boxShadow: '0 -10px 34px -12px rgba(27,26,23,.55)',
              transition: dragHeightPx === null ? 'height 320ms cubic-bezier(.32,.72,.28,1)' : 'none',
              overflow: 'hidden',
            }
          : {
              // A normal-flow flex child of ShopApp's dock+sheet wrapper
              // (that wrapper owns the `position:absolute; bottom:0` anchor
              // and the dock row above this) — NOT self-positioned, so the
              // charcoal dock and this sheet body read as one continuous
              // object with the dock riding above whatever height this
              // settles at. No border/radius of its own — the fused
              // object's only rounded corners are the dock's top corners.
              flex: '0 0 auto',
              width: '100%',
              height: `${heightPx}px`,
              display: 'flex',
              flexDirection: 'column',
              background: 'var(--surface-sheet)',
              // Sheet snap timing: "height 320ms cubic-bezier(.32,.72,.28,1)".
              transition: dragHeightPx === null ? 'height 320ms cubic-bezier(.32,.72,.28,1)' : 'none',
              overflow: 'hidden',
            }
      }
    >
      {/* Header: the drag surface — handle bar + the title row. touchAction
          'none' stops the browser's own scroll/refresh gestures from
          competing with the pointer drag on a real touchscreen. */}
      <div
        data-testid={`${testId}-handle`}
        onPointerDown={handlePointerDown}
        onPointerMove={handlePointerMove}
        onPointerUp={endDrag}
        onPointerCancel={endDrag}
        style={{
          flex: '0 0 auto',
          display: 'flex',
          flexDirection: 'column',
          alignItems: 'center',
          padding: '10px 16px 6px',
          cursor: 'grab',
          touchAction: 'none',
          userSelect: 'none',
        }}
      >
        <div style={{ width: '40px', height: '5px', borderRadius: '3px', background: 'var(--shop-hairline)', marginBottom: '8px' }} />
        <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', width: '100%', gap: '8px' }}>
          {title}
          {actions}
        </div>
      </div>

      {subheader}

      {/* Scroll area. Home indicator always sits on the sheet surface:
          padding-bottom env(safe-area-inset-bottom) + 10px, on the
          scrollable content rather than the sheet root, so the LAST row
          clears the home indicator strip without adding dead space below a
          short list. Only the bottom inset applies, in either orientation. */}
      <div style={{ flex: 1, minHeight: 0, overflowY: 'auto', paddingBottom: 'calc(env(safe-area-inset-bottom) + 10px)' }}>
        {children}
      </div>
    </div>
  )
}
