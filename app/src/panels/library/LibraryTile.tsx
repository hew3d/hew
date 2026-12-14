/**
 * LibraryTile — one grid cell of the Library browser (frames 1a/1b).
 *
 * Two visual shapes share one component: a rendered-thumbnail card for
 * components/models, and a flat swatch card for materials (the material
 * itself IS the thumbnail — color fill or texture image, translucent
 * entries composited over a checkerboard so partial opacity reads at a
 * glance). Both shapes share selection/hover/focus chrome, the in-model dot
 * badge, and the hover-revealed action row (Insert/Open/Paint button + ⋯).
 */

import { useLingui } from '@lingui/react/macro'
import { isBuiltInItem, materialSubline } from '../../library/libraryModel'
import type { LibraryItem } from '../../library/types'
import type { MarkedState } from '../../library/libraryUpdates'
import { pulseBusy } from '../../api/busyState'
import { useBusyReason } from '../busyReason'
import { LibraryMark } from '../LibraryMark'
import { SourceMark } from '../SourceMark'
import { CubeGlyph, WarningGlyph } from './icons'

/** Stable DOM id for a tile, shared with the grid's `aria-activedescendant`
 * (S21) so the two sites can't drift. `encodeURIComponent` keeps the id a
 * valid HTML id token (no whitespace) regardless of what characters the
 * underlying file name contains. */
export function tileElementId(fileName: string): string {
  return `hwlib-tile-${encodeURIComponent(fileName)}`
}

export interface LibraryTileProps {
  item: LibraryItem
  thumbUrl: string | null
  textureUrl: string | null
  selected: boolean
  /** Live placement count in the open document (0 = not placed). */
  placementCount: number
  /** Materials only: whether this item's material already exists in the
   * document's palette. */
  inPalette: boolean
  /** Where the model's copies of this item stand against it, when they differ. */
  linkState?: MarkedState | undefined
  /** Label for the hover-revealed primary action button (category default). */
  defaultActionLabel: string
  /** A newer version of this item exists at the source it came from. */
  sourceNewer?: boolean | undefined
  /** Replaces the line under the name (a source view's state label). */
  subText?: string | undefined
  /** No hover action row and no menu: a source view's tile, whose actions
   * live in the detail pane. */
  noActions?: boolean | undefined
  onSelect: () => void
  onActivateDefault: () => void
  onOpenMenu: (anchor: HTMLElement) => void
}

export function LibraryTile({
  item,
  thumbUrl,
  textureUrl,
  selected,
  placementCount,
  inPalette,
  linkState,
  defaultActionLabel,
  sourceNewer = false,
  subText,
  noActions = false,
  onSelect,
  onActivateDefault,
  onOpenMenu,
}: LibraryTileProps) {
  const { t } = useLingui()
  const busyReason = useBusyReason()
  const displayName = item.displayName
  const failure = item.error
  const isMaterial = item.category === 'material'
  const title = item.error ? t`${displayName} — ${failure}` : item.displayName

  return (
    <div
      id={tileElementId(item.file.fileName)}
      className={`hwlib__tile${isMaterial ? ' hwlib__tile--material' : ''}${selected ? ' hwlib__tile--selected' : ''}${item.error ? ' hwlib__tile--error' : ''}`}
      role="option"
      aria-selected={selected}
      tabIndex={-1}
      title={title}
      data-filename={item.file.fileName}
      onClick={onSelect}
      onDoubleClick={() => {
        if (busyReason !== undefined) {
          pulseBusy()
          return
        }
        if (!item.error) onActivateDefault()
      }}
      onContextMenu={(e) => {
        // Right-click opens the same item menu the ⋯ button does (native in
        // the desktop Library window, DOM popover on the web) — additional
        // to the button, never the only path (settled design decision #5).
        e.preventDefault()
        onSelect()
        onOpenMenu(e.currentTarget)
      }}
    >
      {/* The blue "in this model" dot: a placement count for components/
          models, or palette membership for materials (which aren't
          "placed" as instances — same treatment as Components, not a
          separate green pill). */}
      {(placementCount > 0 || (isMaterial && inPalette)) && <span className="hwlib__tile-dot" aria-hidden="true" />}

      {isMaterial ? (
        <div className="hwlib__tile-swatch hwlib__checker">
          {item.error ? (
            <div className="hwlib__tile-error-fill">
              <WarningGlyph />
            </div>
          ) : (
            <MaterialFill item={item} textureUrl={textureUrl} />
          )}
        </div>
      ) : (
        <div className="hwlib__tile-thumb">
          {item.error ? (
            <WarningGlyph />
          ) : thumbUrl ? (
            <img src={thumbUrl} alt="" className="hwlib__tile-thumb-img" />
          ) : (
            <CubeGlyph />
          )}
        </div>
      )}

      {!item.error && !noActions && (
        <div className="hwlib__tile-actions">
          <button
            type="button"
            className="hwlib__tile-action-btn"
            disabled={busyReason !== undefined}
            title={busyReason}
            onClick={(e) => {
              e.stopPropagation()
              onActivateDefault()
            }}
          >
            {defaultActionLabel}
          </button>
          {!isBuiltInItem(item) && (
            <button
              type="button"
              className="hwlib__tile-menu-btn"
              aria-label={t`${displayName} actions`}
              onClick={(e) => {
                e.stopPropagation()
                onSelect()
                onOpenMenu(e.currentTarget)
              }}
            >
              ⋯
            </button>
          )}
        </div>
      )}

      <div className="hwlib__tile-name">
        {item.displayName}
        {linkState !== undefined && <span style={{ marginInlineStart: 4 }}><LibraryMark state={linkState} /></span>}
        {sourceNewer && <span style={{ marginInlineStart: 4 }}><SourceMark /></span>}
      </div>
      <div className="hwlib__tile-sub">
        {subText !== undefined
          ? subText
          : item.error
          ? t`Failed to load`
          : isBuiltInItem(item)
            ? t`Built-in`
            : isMaterial
            ? materialSubline(item.summary.material_entries[0] ?? emptyMaterial())
            : placementCount > 0
              ? t`${placementCount} in this model`
              : ''}
      </div>
    </div>
  )
}

/** A neutral placeholder material row for a category-material item whose
 * summary has no entries at all — shared with `LibraryListRow`, whose rows
 * hit the same edge case. */
export function emptyMaterial() {
  return { name: '', color: [200, 200, 200, 255] as [number, number, number, number], texture_asset: null, texture_format: null, texture_world_size: null }
}

/** The color/texture layer painted over the checkerboard base — a plain
 * rgba fill for a flat color, or the fetched texture image at the
 * material's own opacity for a textured entry. Exported for `LibraryListRow`
 * so the two views render an identical swatch rather than duplicating this
 * logic. */
export function MaterialFill({ item, textureUrl }: { item: LibraryItem; textureUrl: string | null }) {
  const entry = item.summary.material_entries[0]
  if (!entry) return null
  const [r, g, b, a] = entry.color
  const alpha = a / 255
  if (entry.texture_asset !== null && textureUrl !== null) {
    return (
      <div
        className="hwlib__tile-swatch-fill"
        style={{ backgroundImage: `url(${textureUrl})`, backgroundSize: 'cover', opacity: alpha }}
      />
    )
  }
  return <div className="hwlib__tile-swatch-fill" style={{ background: `rgba(${r}, ${g}, ${b}, ${alpha})` }} />
}
