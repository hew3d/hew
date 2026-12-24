/**
 * LibraryDetailPane — the right-hand pane of the Library browser (frames
 * 1a/1b detail, 1f manage). Reads the manifest only — it never touches
 * geometry buffers, matching the design's "detail pane reads the manifest
 * only" note.
 *
 * Every `⋯` menu action also has a home here (settled decision: nothing
 * requires the menu). Name and keywords are edit-in-place — no separate
 * "edit mode" toggle, matching the mock's always-editable name field and
 * always-visible keyword chip remove/add affordances.
 */

import { useEffect, useLayoutEffect, useRef, useState, type Ref } from 'react'
import { isBuiltInItem, materialSubline, metadataLine, type CollectionNode, normalizeCollectionPath, savedLine } from '../../library/libraryModel'
import type { LibraryCategory, LibraryItem } from '../../library/types'
import { markTooltip, type MarkedState } from '../../library/libraryUpdates'
import type { LocalSourceInfo } from '../../library/sourceModel'
import { CubeGlyph, RerenderGlyph, View3DGlyph, WarningGlyph } from './icons'
import { i18n } from '@lingui/core'
import { plural, t as tCore } from '@lingui/core/macro'
import { Trans, useLingui } from '@lingui/react/macro'
import { revealLabel } from './LibraryMenu'
import { isComposingKey } from '../../input/keyboard'
import { friendlyErrorText } from '../../kernelErrors'
import { useBusyReason } from '../busyReason'

/** Sentinel `<option>` value for "New collection…" — a leading NUL makes it
 * impossible to collide with a real collection path (`normalizeCollectionPath`
 * only ever joins trimmed, printable segments with `/`). */
// oxlint-disable-next-line lingui/no-unlocalized-strings -- sentinel option value, never displayed
const NEW_COLLECTION_VALUE = '\u0000__new__'

function actionLabels(category: LibraryCategory): { primary: string; secondary: string } {
  if (category === 'profile') return { primary: tCore`Use`, secondary: tCore`Open for editing` }
  if (category === 'component') return { primary: tCore`Insert`, secondary: tCore`Open as document` }
  if (category === 'model') return { primary: tCore`Open as document`, secondary: tCore`Insert` }
  return { primary: tCore`Paint`, secondary: tCore`Add to palette` }
}

export interface LibraryDetailPaneProps {
  item: LibraryItem | null
  thumbUrl: string | null
  textureUrl: string | null
  /** The pane's user-resizable width in px (playtest round-4 finding #1),
   * owned and persisted by `LibraryDialog`. Applied as an inline style
   * override of `.hwlib__detail`'s CSS default — same convention as
   * `LibraryListHead`'s column widths. */
  width: number
  /** `true` in the desktop `'window'` variant: render the primary/secondary
   * action buttons and the manage-row (Reveal/Delete) buttons as unstyled
   * system `<button>`s instead of the custom-painted ones, so WKWebView's
   * native push-button chrome shows through (playtest round-3 finding #5).
   * The web/modal variant keeps the custom styling — there's no native look
   * worth chasing there. */
  native: boolean
  /** The full collection tree (existing paths + synthesized parents), in
   * pre-order with `depth` for indentation — see `collectionTreeFromPaths`. */
  collections: CollectionNode[]
  placementCount: number
  /** Where the model's copies stand against this item, when they differ. */
  linkState?: MarkedState | undefined
  /** Open Review for the parts that differ; absent where it cannot. */
  onReview?: (() => void) | undefined
  /** Where this item came from, when it carries a note (design 7.5). */
  sourceInfo?: LocalSourceInfo | undefined
  onUpdateFromSource?: (() => void) | undefined
  onUnlinkFromSource?: (() => void) | undefined
  canReveal: boolean
  /** Web: browser storage has no Reveal — offer a plain file download of
   * the item's `.hew` bytes instead (the data's escape hatch). */
  canDownload: boolean
  inPalette: boolean
  nowMs: number
  /** One-line message from the last failed manage mutation (rename/keyword/
   * collection/re-render/reveal/delete), or null. Cleared by the dialog on
   * the next successful mutation or selection change. */
  actionError: string | null
  /** True while this item is mid-delete-confirmation (armed by either the
   * bottom-row "Delete…" button or the tile's ⋯ menu). */
  deleteArmed: boolean
  onRename: (name: string) => void
  onAddKeyword: (keyword: string) => void
  onRemoveKeyword: (keyword: string) => void
  onChangeCollection: (collection: string | null) => void
  /** Scrubs `meta.sourceDoc` (the "Remove Source Info" action) — only ever
   * called while `item.meta.sourceDoc` is set (the row that calls it is
   * itself conditional on that). */
  onRemoveSourceInfo: () => void
  onPrimaryAction: () => void
  onSecondaryAction: () => void
  onOpenAsDocument: () => void
  /** Components and models can be opened in place for editing. */
  canEdit: boolean
  onEdit: () => void
  onReRenderThumbnail: () => void
  onReveal: () => void
  onDownload: () => void
  onRequestDelete: () => void
  /** "View in 3D": components and models whose bytes are in hand. */
  canView3D: boolean
  onView3D: () => void
  /** The dialog returns focus here when the viewer closes. */
  view3DButtonRef: Ref<HTMLButtonElement>
  onConfirmDelete: () => void
  onCancelDelete: () => void
}

export function LibraryDetailPane({
  item,
  thumbUrl,
  textureUrl,
  width,
  native,
  collections,
  placementCount,
  linkState,
  onReview,
  sourceInfo,
  onUpdateFromSource,
  onUnlinkFromSource,
  canReveal,
  canDownload,
  inPalette,
  nowMs,
  actionError,
  deleteArmed,
  onRename,
  onAddKeyword,
  onRemoveKeyword,
  onChangeCollection,
  onRemoveSourceInfo,
  onPrimaryAction,
  onSecondaryAction,
  onOpenAsDocument,
  canEdit,
  onEdit,
  onReRenderThumbnail,
  onReveal,
  onDownload,
  onRequestDelete,
  canView3D,
  onView3D,
  view3DButtonRef,
  onConfirmDelete,
  onCancelDelete,
}: LibraryDetailPaneProps) {
  const { t } = useLingui()
  const busyReason = useBusyReason()
  const [nameDraft, setNameDraft] = useState(item?.displayName ?? '')
  const [addingKeyword, setAddingKeyword] = useState(false)
  const [keywordDraft, setKeywordDraft] = useState('')
  const [creatingCollection, setCreatingCollection] = useState(false)
  const [collectionDraft, setCollectionDraft] = useState('')
  const nameFieldRef = useRef<HTMLTextAreaElement>(null)
  // True while Enter gives up the name field, having committed it already.
  const nameEnteredRef = useRef(false)

  /** Swaps a custom-painted button class for the unstyled native one in the
   * `'window'` variant (playtest round-3 finding #5). `.hwlib__native-btn`
   * still picks up its parent's layout (`.hwlib__manage-row
   * .hwlib__native-btn { flex: 1 1 0 }`, etc. — see LIBRARY_CSS) — only the
   * paint (background/border/radius/color) is gone, letting WKWebView's own
   * push-button chrome show through. */
  function btnClass(styled: string): string {
    return native ? 'hwlib__native-btn' : styled
  }

  // The name field follows the committed name: a different selection, or a
  // fresh reload after a rename was saved.
  useEffect(() => {
    setNameDraft(item?.displayName ?? '')
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [item?.file.fileName, item?.displayName])

  // The other drafts close only for a different item. A rename saves in the
  // background, so its new name can land while one of these is being typed.
  useEffect(() => {
    setAddingKeyword(false)
    setKeywordDraft('')
    setCreatingCollection(false)
    setCollectionDraft('')
  }, [item?.file.fileName])

  // Auto-grow the name textarea to fit its (possibly multi-line) content —
  // the maintainer explicitly wants the FULL name visible, wrapped, never
  // truncated. Re-measured on every draft change, including the reset
  // above; layout-effect so the height lands BEFORE paint (no one-frame
  // clipped flash on selection change).
  useLayoutEffect(() => {
    const el = nameFieldRef.current
    if (!el) return
    el.style.height = 'auto'
    el.style.height = `${el.scrollHeight}px`
  }, [nameDraft])

  // Inline width override for `.hwlib__detail`'s resizable state (finding
  // #1) — `flex` too, so the flex-basis stays in lockstep with the plain
  // `width` (matching `LibraryListHead`'s own `widths[col.id]` styling).
  const widthStyle: React.CSSProperties = { flex: `0 0 ${width}px`, width }

  /** Overlaid on the thumbnail's bottom-left corner, opposite Re-render.
   * Custom-painted in both variants, as Re-render is. */
  function view3DButton() {
    return (
      <button
        type="button"
        ref={view3DButtonRef}
        className="hwlib__detail-view3d"
        data-testid="library-view-3d"
        aria-label={t`View in 3D`}
        title={t`View in 3D`}
        onClick={onView3D}
      >
        <View3DGlyph />
        {/* oxlint-disable-next-line lingui/no-unlocalized-strings -- the same two characters in every language; the name is aria-label */}
        <span aria-hidden="true">3D</span>
      </button>
    )
  }

  if (item === null) {
    return (
      <div className="hwlib__detail hwlib__detail--empty" style={widthStyle}>
        <p><Trans>Select an item to see its details.</Trans></p>
      </div>
    )
  }

  if (item.error) {
    return (
      <div className="hwlib__detail" style={widthStyle}>
        <div className="hwlib__detail-thumb hwlib__detail-thumb--error">
          <WarningGlyph />
          {canView3D && view3DButton()}
        </div>
        <div className="hwlib__detail-name">{item.displayName}</div>
        <p className="hwlib__detail-error">{friendlyErrorText(item.error)}</p>
        {actionError !== null && <div className="hwlib__action-error">{actionError}</div>}
        <div className="hwlib__manage-row">
          <button type="button" className={btnClass('hwlib__btn-danger')} onClick={onRequestDelete}>
            <Trans>Delete from library…</Trans>
          </button>
        </div>
        {deleteArmed && (
          <DeleteConfirm onConfirm={onConfirmDelete} onCancel={onCancelDelete} name={item.displayName} />
        )}
      </div>
    )
  }

  if (isBuiltInItem(item)) {
    // A built-in profile is bundled with the app: read-only, usable and
    // copyable, with nothing to rename, collect or delete.
    return (
      <div className="hwlib__detail" style={widthStyle}>
        <div className="hwlib__detail-thumb">
          {thumbUrl ? <img src={thumbUrl} alt="" className="hwlib__detail-thumb-img" /> : <CubeGlyph />}
        </div>
        <div className="hwlib__detail-name">{item.displayName}</div>
        <p className="hwlib__detail-error" style={{ color: 'var(--text-faint)' }}>
          <Trans>Built-in profile. Use it in the Fillet tool, or save a copy to edit.</Trans>
        </p>
        <div className="hwlib__manage-row">
          <button
            type="button"
            className={btnClass('hwlib__btn-primary')}
            disabled={busyReason !== undefined}
            title={busyReason}
            onClick={onPrimaryAction}
          >
            <Trans>Use</Trans>
          </button>
          <button type="button" className={btnClass('hwlib__btn-secondary')} onClick={onSecondaryAction}>
            <Trans>Save a copy</Trans>
          </button>
        </div>
      </div>
    )
  }

  const labels = actionLabels(item.category)
  const isMaterial = item.category === 'material'
  const materialEntry = item.summary.material_entries[0]
  const sourceDoc = item.meta.sourceDoc

  /** Names are single-line by contract: pasted newlines (the one way the
   * wrapping textarea can still receive them) collapse to single spaces. */
  function singleLine(raw: string): string {
    return raw.replace(/\s*[\r\n]+\s*/g, ' ')
  }

  function commitName() {
    const trimmed = singleLine(nameDraft).trim()
    if (trimmed !== '' && item !== null && trimmed !== item.displayName) onRename(trimmed)
    else setNameDraft(item?.displayName ?? '')
  }

  function commitKeyword() {
    const trimmed = keywordDraft.trim()
    if (trimmed !== '') onAddKeyword(trimmed)
    setKeywordDraft('')
    setAddingKeyword(false)
  }

  function commitNewCollection() {
    const normalized = normalizeCollectionPath(collectionDraft)
    if (normalized !== '') onChangeCollection(normalized)
    setCreatingCollection(false)
    setCollectionDraft('')
  }

  return (
    <div className="hwlib__detail" style={widthStyle}>
      <div className="hwlib__detail-thumb">
        {isMaterial ? (
          <div className="hwlib__detail-swatch hwlib__checker">
            {materialEntry && materialEntry.texture_asset !== null && textureUrl !== null ? (
              <div
                className="hwlib__detail-swatch-fill"
                style={{
                  backgroundImage: `url(${textureUrl})`,
                  backgroundSize: 'cover',
                  opacity: materialEntry.color[3] / 255,
                }}
              />
            ) : materialEntry ? (
              <div
                className="hwlib__detail-swatch-fill"
                style={{
                  background: `rgba(${materialEntry.color[0]}, ${materialEntry.color[1]}, ${materialEntry.color[2]}, ${materialEntry.color[3] / 255})`,
                }}
              />
            ) : null}
          </div>
        ) : thumbUrl ? (
          <img src={thumbUrl} alt="" className="hwlib__detail-thumb-img" />
        ) : (
          <CubeGlyph />
        )}
        {canView3D && view3DButton()}
        {!isMaterial && (
          <button
            type="button"
            className="hwlib__detail-rerender"
            onClick={onReRenderThumbnail}
            aria-label={t`Re-render thumbnail`}
          >
            <RerenderGlyph /> <Trans>Re-render</Trans>
          </button>
        )}
      </div>

      <textarea
        ref={nameFieldRef}
        className="hwlib__name-input"
        value={nameDraft}
        aria-label={t`Item name`}
        rows={1}
        onChange={(e) => setNameDraft(singleLine(e.target.value))}
        onBlur={() => {
          if (!nameEnteredRef.current) commitName()
        }}
        onKeyDown={(e) => {
          if (isComposingKey(e)) return
          // Enter commits (matches the old single-line input's behavior) —
          // it must never insert a newline into the name. Enter DURING IME
          // composition belongs to the composer, not to us.
          if (e.key === 'Enter') {
            e.preventDefault()
            commitName()
            nameEnteredRef.current = true
            ;(e.target as HTMLTextAreaElement).blur()
            nameEnteredRef.current = false
          }
        }}
      />

      <div className="hwlib__keywords" aria-label={t`Keywords`}>
        {(item.meta.keywords ?? []).map((kw) => (
          <span key={kw} className="hwlib__keyword-chip">
            {kw}
            <button type="button" aria-label={t`Remove keyword ${kw}`} onClick={() => onRemoveKeyword(kw)}>
              ×
            </button>
          </span>
        ))}
        {addingKeyword ? (
          <input
            className="hwlib__keyword-input"
            autoFocus
            value={keywordDraft}
            aria-label={t`New keyword`}
            onChange={(e) => setKeywordDraft(e.target.value)}
            onBlur={commitKeyword}
            onKeyDown={(e) => {
              if (isComposingKey(e)) return
              if (e.key === 'Enter') {
                e.preventDefault()
                commitKeyword()
              } else if (e.key === 'Escape') {
                e.preventDefault()
                e.stopPropagation()
                setKeywordDraft('')
                setAddingKeyword(false)
              }
            }}
          />
        ) : (
          <button type="button" className="hwlib__keyword-add" onClick={() => setAddingKeyword(true)}>
            <Trans>+ keyword</Trans>
          </button>
        )}
      </div>

      <label className="hwlib__field-row">
        <span><Trans>Collection</Trans></span>
        {creatingCollection ? (
          <input
            className="hwlib__select"
            autoFocus
            aria-label={t`New collection path`}
            placeholder={t({ comment: 'Example collection path shown as placeholder text', message: 'Hardware/Fasteners' })}
            value={collectionDraft}
            onChange={(e) => setCollectionDraft(e.target.value)}
            onBlur={commitNewCollection}
            onKeyDown={(e) => {
              if (isComposingKey(e)) return
              if (e.key === 'Enter') {
                e.preventDefault()
                commitNewCollection()
              } else if (e.key === 'Escape') {
                e.preventDefault()
                e.stopPropagation()
                setCreatingCollection(false)
                setCollectionDraft('')
              }
            }}
          />
        ) : (
          <select
            className="hwlib__select"
            // Normalize for comparison: a hand-edited or legacy item may
            // store "Hardware/" or "//Fasteners"; the option values are
            // normalized paths, and an unnormalized stored value must
            // still select its own collection rather than reading "None".
            value={normalizeCollectionPath(item.meta.collection ?? '')}
            onChange={(e) => {
              if (e.target.value === NEW_COLLECTION_VALUE) {
                setCreatingCollection(true)
                setCollectionDraft('')
                return
              }
              onChangeCollection(e.target.value === '' ? null : e.target.value)
            }}
          >
            <option value=""><Trans>None</Trans></option>
            {collections.map((c) => (
              <option key={c.path} value={c.path}>
                {'  '.repeat(c.depth)}
                {c.label}
              </option>
            ))}
            <option value={NEW_COLLECTION_VALUE}><Trans>+ New collection…</Trans></option>
          </select>
        )}
      </label>

      <div className="hwlib__meta">
        <div>{metadataLine(item)}</div>
        {isMaterial && materialEntry && <div>{materialSubline(materialEntry)}</div>}
        <div>{savedLine(item, nowMs)}</div>
        {/* Models are their own source, never extracted from another
            model — Source Info only ever applies to components/materials
            saved out of a document. */}
        {item.category !== 'model' && item.meta.sourceDoc !== undefined && (
          <div className="hwlib__source-row">
            <span><Trans>from {sourceDoc}</Trans></span>
            <button type="button" className="hwlib__btn-link" onClick={onRemoveSourceInfo}>
              <Trans>Remove Source Info</Trans>
            </button>
          </div>
        )}
      </div>

      {placementCount > 0 && (
        <div className="hwlib__inmodel">
          {plural(placementCount, { one: '# instance in this model', other: '# instances in this model' })}
        </div>
      )}
      {linkState !== undefined && (
        <div className="hwlib__inmodel" data-testid="library-item-state" data-state={linkState}>
          <div>{markTooltip(linkState)}</div>
          {linkState === 'edited_here' && <div><Trans>To put your version in the Library, select the part and choose Save to Library.</Trans></div>}
          {linkState !== 'edited_here' && onReview !== undefined && (
            <button type="button" className="hwlib__btn-link" onClick={onReview}>
              <Trans>Review…</Trans>
            </button>
          )}
        </div>
      )}
      {sourceInfo !== undefined && (
        <div className="hwlib__inmodel" data-testid="library-item-source" data-state={sourceInfo.state}>
          <div className="hwlib__src-from">{sourceInfo.fromLine}</div>
          {sourceInfo.stateLines.map((line) => (
            <div key={line} className={`hwlib__src-state${sourceInfo.state === 'gone' || sourceInfo.state === 'orphan' ? ' hwlib__src-state--warn' : ''}`}>
              {line}
            </div>
          ))}
          {sourceInfo.canUpdate && onUpdateFromSource !== undefined && (
            <button type="button" className="hwlib__btn-link" onClick={onUpdateFromSource}>
              <Trans>Update from source</Trans>
            </button>
          )}
          {onUnlinkFromSource !== undefined && (
            <button type="button" className="hwlib__btn-link" onClick={onUnlinkFromSource}>
              {sourceUnlinkLabel(sourceInfo.sourceName)}
            </button>
          )}
        </div>
      )}
      {/* Materials aren't "placed" as instances, so there's no count — same
          "in this model" wording as components, just without one. */}
      {isMaterial && inPalette && <div className="hwlib__inmodel"><Trans>In this model</Trans></div>}
      {actionError !== null && <div className="hwlib__action-error">{actionError}</div>}

      <div className="hwlib__actions">
        <button
          type="button"
          className={btnClass('hwlib__btn-primary')}
          disabled={busyReason !== undefined}
          title={busyReason}
          onClick={onPrimaryAction}
        >
          {labels.primary}
        </button>
        <button
          type="button"
          className={btnClass('hwlib__btn-secondary')}
          disabled={busyReason !== undefined}
          title={busyReason}
          onClick={onSecondaryAction}
        >
          {labels.secondary}
        </button>
        {isMaterial && (
          <button
            type="button"
            className={btnClass('hwlib__btn-secondary')}
            disabled={busyReason !== undefined}
            title={busyReason}
            onClick={onOpenAsDocument}
          >
            <Trans>Open as document</Trans>
          </button>
        )}
        {canEdit && (
          <button
            type="button"
            className={btnClass('hwlib__btn-secondary')}
            data-testid="library-edit"
            disabled={busyReason !== undefined}
            title={busyReason ?? t`Open this item to change it. Saving updates the Library.`}
            onClick={onEdit}
          >
            <Trans>Edit</Trans>
          </button>
        )}
      </div>

      <div className="hwlib__manage-row">
        {canReveal && (
          <button type="button" className={btnClass('hwlib__btn-secondary')} onClick={onReveal}>
            {i18n._(revealLabel)}
          </button>
        )}
        {canDownload && (
          <button type="button" className={btnClass('hwlib__btn-secondary')} onClick={onDownload}>
            <Trans>Download…</Trans>
          </button>
        )}
        <button type="button" className={btnClass('hwlib__btn-danger')} onClick={onRequestDelete}>
          <Trans>Delete from library…</Trans>
        </button>
      </div>
      {deleteArmed && <DeleteConfirm onConfirm={onConfirmDelete} onCancel={onCancelDelete} name={item.displayName} />}
    </div>
  )
}

function sourceUnlinkLabel(name: string): string {
  return tCore`Unlink from ${name}`
}

function DeleteConfirm({ onConfirm, onCancel, name }: { onConfirm: () => void; onCancel: () => void; name: string }) {
  const { t } = useLingui()
  return (
    <div className="hwlib__delete-confirm" role="alertdialog" aria-label={t`Delete ${name} from the library?`}>
      <p><Trans>Delete &ldquo;{name}&rdquo; from the library? This can&rsquo;t be undone.</Trans></p>
      <div className="hwlib__delete-confirm-actions">
        <button type="button" className="hwlib__btn-secondary" onClick={onCancel}>
          <Trans>Cancel</Trans>
        </button>
        <button type="button" className="hwlib__btn-danger" onClick={onConfirm} autoFocus>
          <Trans>Delete</Trans>
        </button>
      </div>
    </div>
  )
}
