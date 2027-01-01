/**
 * TagsPanel — a closeable pane listing the nestable tag tree built from
 * @@HEWTAG@@-encoded node names (see tools/sketchup/hew_export_tags.rb).
 *
 * Each tag row has a show/hide eye toggle that hides every object/instance
 * tagged at or under that path. Hides compose with manual per-node hides
 * (DocumentTree eye toggles) — a node hidden by either stays hidden; unhiding
 * a tag does not un-hide a node that is also manually hidden.
 *
 * Each row also has a delete (×) button: deleting a tag unassigns it (and
 * its sub-tags) from every node and drops it from the registry — geometry is
 * never deleted, and the action is undoable (Scene.delete_tag).
 *
 * If the model has no encoded tags, the panel renders nothing — an empty
 * list is self-explanatory and boilerplate would just be noise.
 */

import { useIsRtl } from '../i18n/direction'
import { useEffect, useMemo, useRef, useState } from 'react'
import { Trans, useLingui } from '@lingui/react/macro'
import { useBusyReason } from './busyReason'
import type { Scene as WasmScene } from '../wasm/loader'
import { buildTagTree, collectTagDescendantNodes, filterTagKeys, tagPathKey, type TagTreeNode } from './tagModel'
import { knownTagPaths, taggedNodes } from './tagPaths'
import { nodeRefFromJs, nodeKindToNumber, type NodeRef } from './treeModel'
import { isComposingKey } from '../input/keyboard'
import { pulseBusy } from '../api/busyState'
import { isCommandChord } from '../keymap/keymap'
import { isRowActivationKey } from '../keymap/rowActivation'

/** A palette "jump to tag" request: which row to reveal (expand ancestors,
 * scroll into view, briefly highlight). `nonce` distinguishes repeat jumps
 * to the same tag so the scroll/flash re-fires. */
export interface TagReveal {
  key: string
  nonce: number
  /** Also make the row the panel's active (highlighted) one, as if clicked
   *  once — Object Info's tag chips ask for this. The scene selection is
   *  left alone, so Object Info keeps showing what was selected. */
  select?: boolean
}

interface Props {
  scene: WasmScene
  /** Bumped on any document change to trigger a re-query. */
  docRev: number
  /** The set of tag path keys (JSON-serialised path arrays) currently hidden. */
  hiddenTagPaths: Set<string>
  /** Toggle hide/show for a tag (and all its descendants). */
  onToggleTagPath: (path: string[]) => void
  /** Delete a tag (and all its descendants): unassign everywhere, undoable. */
  onDeleteTag: (path: string[]) => void
  /** Reveal request from the command palette (null = none). */
  revealTag?: TagReveal | null
  /** Click a tag row → select every item carrying it (or a nested tag),
   *  the way clicking an Outliner row selects that object. Replaces the
   *  selection. */
  onSelectNodes?: (nodes: NodeRef[]) => void
  /** Rename a tag in place (its LAST segment; parents stay): a second
   *  click on the already-active row, or a double-click, opens the editor
   *  — Finder/Explorer style. Returns inline error text, or null on
   *  success (the kernel refuses a duplicate or empty name). */
  onRenameTag?: (path: string[], newSegment: string) => string | null
}

/** A second click on the ACTIVE row later than this opens rename (Finder's
 *  "click twice" — slower than a double-click, which the browser reports as
 *  `dblclick` and which also opens rename). */
export const RENAME_CLICK_TWICE_MIN_MS = 350

const ROW_BASE: React.CSSProperties = {
  display: 'flex',
  alignItems: 'center',
  gap: '6px',
  padding: '3px 8px',
  fontSize: '12px',
  fontFamily: 'var(--font-family-ui)',
  cursor: 'default',
  borderRadius: '3px',
  userSelect: 'none',
  minWidth: 0,
  color: 'var(--text-secondary, #ccc)',
}

export function TagsPanel({ scene, docRev, hiddenTagPaths, onToggleTagPath, onDeleteTag, revealTag, onSelectNodes, onRenameTag }: Props) {
  const { t } = useLingui()
  const busyReason = useBusyReason()
  // The row last clicked (highlighted); a later click on it opens rename.
  const [activeKey, setActiveKey] = useState<string | null>(null)
  const [editingKey, setEditingKey] = useState<string | null>(null)
  const [editingText, setEditingText] = useState('')
  const [editingError, setEditingError] = useState<string | null>(null)
  const lastClickRef = useRef<{ key: string; at: number } | null>(null)
  // The row whose name takes the focus back once its editor has closed.
  const listRef = useRef<HTMLDivElement>(null)
  const refocusKeyRef = useRef<string | null>(null)
  useEffect(() => {
    const key = refocusKeyRef.current
    if (key === null || editingKey !== null) return
    refocusKeyRef.current = null
    const names = listRef.current?.querySelectorAll<HTMLElement>('[data-tag-name]') ?? []
    Array.from(names).find((el) => el.dataset.tagName === key)?.focus()
  })

  // A reveal that asks to select makes its row the active one. Keyed on the
  // nonce so a repeat jump to the same tag re-selects after another click.
  useEffect(() => {
    if (revealTag?.select === true) {
      setActiveKey(revealTag.key)
      lastClickRef.current = null
    }
  }, [revealTag?.nonce, revealTag?.select, revealTag?.key])

  const startRename = (node: TagTreeNode) => {
    if (onRenameTag === undefined || busyReason !== undefined) return
    setEditingKey(tagPathKey(node.path))
    setEditingText(node.segment)
    setEditingError(null)
  }
  const cancelRename = () => {
    setEditingKey(null)
    setEditingText('')
    setEditingError(null)
  }
  // A plugin took the document while a rename was open: cancel it, so no
  // commit is attempted against a busy document.
  useEffect(() => {
    if (busyReason !== undefined && editingKey !== null) {
      setEditingKey(null)
      setEditingText('')
      setEditingError(null)
    }
  }, [busyReason, editingKey])
  // `refocus`: the rename ended from the keyboard (Enter or Escape), so the
  // row's name gets the focus back; a blur leaves the focus where it went.
  const endRename = (key: string, refocus: boolean) => {
    if (refocus) refocusKeyRef.current = key
    cancelRename()
  }
  const commitRename = (node: TagTreeNode, refocus = false) => {
    if (onRenameTag === undefined) return
    const next = editingText.trim()
    // Unchanged as typed: a name with outer spaces is not renamed by a blur.
    if (next.length === 0 || editingText === node.segment || next === node.segment) {
      endRename(tagPathKey(node.path), refocus)
      return
    }
    const err = onRenameTag(node.path, next)
    if (err !== null) {
      setEditingError(err)
      return
    }
    // The renamed row re-keys; keep it active under its new path.
    const nextKey = tagPathKey([...node.path.slice(0, -1), next])
    setActiveKey(nextKey)
    endRename(nextKey, refocus)
  }
  // Enter or Space on a row's name: select, as a click does, without counting
  // toward the second click that opens rename.
  const selectRow = (node: TagTreeNode) => {
    if (busyReason !== undefined) {
      pulseBusy()
      return
    }
    lastClickRef.current = null
    setActiveKey(tagPathKey(node.path))
    onSelectNodes?.(collectTagDescendantNodes(node))
  }
  const clickRow = (node: TagTreeNode) => {
    // Selecting is blocked while a plugin command holds the document (D16).
    if (busyReason !== undefined) {
      pulseBusy()
      return
    }
    const key = tagPathKey(node.path)
    const now = Date.now()
    const last = lastClickRef.current
    lastClickRef.current = { key, at: now }
    if (activeKey === key && last !== null && last.key === key && now - last.at >= RENAME_CLICK_TWICE_MIN_MS) {
      startRename(node)
      return
    }
    setActiveKey(key)
    onSelectNodes?.(collectTagDescendantNodes(node))
  }

  // Re-query the scene on every docRev bump.
  const tagTree = useMemo(() => {
    const tagged = taggedNodes(scene)

    // Union in every KNOWN tag path from the document's tag registry — this
    // includes tags no node currently carries (e.g. an imported .skp layer
    // list survives in full even for empty layers).
    return buildTagTree(tagged, knownTagPaths(scene))
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [scene, docRev])

  // Ancestor keys (every prefix, including the full path) of the reveal
  // target, so collapsed parents pop open on a palette jump.
  const revealExpandKeys = useMemo(() => {
    const keys = new Set<string>()
    if (revealTag == null) return keys
    try {
      const path = JSON.parse(revealTag.key) as unknown
      if (!Array.isArray(path)) return keys
      for (let len = 1; len <= path.length; len++) {
        keys.add(tagPathKey((path as string[]).slice(0, len)))
      }
    } catch {
      /* malformed key — no expansion */
    }
    return keys
  }, [revealTag])

  // Filter — the Outliner's matching rules: a case-insensitive substring on
  // the name each row shows; a parent shows (and opens, dimmed) when only a
  // child matches.
  const [filter, setFilter] = useState('')
  const filterInputRef = useRef<HTMLInputElement>(null)
  const filterResult = useMemo(() => filterTagKeys(tagTree, filter), [tagTree, filter])
  const filterEmpty = filterResult !== null && filterResult.matches.size === 0

  // A reveal for a row the filter hides would otherwise do nothing visible:
  // clear the filter first (MaterialPalette's reveal pattern), so the row
  // mounts and opens/scrolls itself.
  useEffect(() => {
    if (revealTag == null || filterResult === null) return
    const find = (nodes: TagTreeNode[]): TagTreeNode | null => {
      for (const n of nodes) {
        if (tagPathKey(n.path) === revealTag.key) return n
        const hit = find(n.children)
        if (hit !== null) return hit
      }
      return null
    }
    const target = find(tagTree)
    if (target !== null && !isShownByFilter(target, filterResult)) setFilter('')
    // Only a NEW reveal request re-evaluates; typing in the filter must not.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [revealTag?.nonce])

  // No tags → render nothing (no boilerplate empty state).
  if (tagTree.length === 0) return null

  return (
    <div style={{ display: 'flex', flexDirection: 'column', gap: '8px' }}>
      {/* Filter — the Outliner's filter box (⌕ / × clear). */}
      <div style={{ position: 'relative', display: 'flex', alignItems: 'center' }}>
        <span
          aria-hidden="true"
          style={{
            position: 'absolute',
            insetInlineStart: '6px',
            color: 'var(--text-faint, #888)',
            fontSize: '11px',
            pointerEvents: 'none',
          }}
        >
          ⌕
        </span>
        <input
          ref={filterInputRef}
          type="text"
          value={filter}
          onChange={(e) => setFilter(e.target.value)}
          placeholder={t`Filter tags…`}
          aria-label={t`Filter tags`}
          style={{
            flex: 1,
            fontSize: '11px',
            fontFamily: 'monospace',
            background: 'var(--surface-input, #444)',
            color: 'var(--text-primary, #eee)',
            border: 'none',
            borderRadius: '3px',
            padding: '3px 20px',
            boxSizing: 'border-box',
          }}
        />
        {filter !== '' && (
          <button
            type="button"
            onClick={() => {
              setFilter('')
              filterInputRef.current?.focus()
            }}
            aria-label={t`Clear filter`}
            style={{
              position: 'absolute',
              insetInlineEnd: '4px',
              background: 'none',
              border: 'none',
              color: 'var(--text-faint, #888)',
              cursor: 'pointer',
              fontSize: '13px',
              lineHeight: 1,
              padding: '2px',
            }}
          >
            ×
          </button>
        )}
      </div>
      <div ref={listRef} style={{ display: 'flex', flexDirection: 'column', gap: '1px' }}>
        {filterEmpty && (
          <div
            style={{
              padding: '6px 8px',
              fontSize: '12px',
              fontFamily: 'var(--font-family-ui)',
              color: 'var(--text-faint, #888)',
              fontStyle: 'italic',
            }}
          >
            <Trans>No tags match</Trans>
          </div>
        )}
        {tagTree.filter((node) => isShownByFilter(node, filterResult)).map((node) => (
          <TagRow
            filterResult={filterResult}
            key={tagPathKey(node.path)}
            node={node}
            depth={0}
            hiddenTagPaths={hiddenTagPaths}
            onToggleTagPath={onToggleTagPath}
            onDeleteTag={onDeleteTag}
            revealTag={revealTag ?? null}
            revealExpandKeys={revealExpandKeys}
            activeKey={activeKey}
            editingKey={editingKey}
            editingText={editingText}
            editingError={editingError}
            onClickRow={clickRow}
            onStartRename={startRename}
            onEditingTextChange={setEditingText}
            onCommitRename={commitRename}
            onCancelRename={(node) => endRename(tagPathKey(node.path), true)}
            onSelectRow={selectRow}
            canRename={onRenameTag !== undefined && busyReason === undefined}
          />
        ))}
      </div>
    </div>
  )
}

// ---------------------------------------------------------------------------
// TagRow — recursive tree row for a tag node
// ---------------------------------------------------------------------------

interface RowInteraction {
  activeKey: string | null
  editingKey: string | null
  editingText: string
  editingError: string | null
  onClickRow: (node: TagTreeNode) => void
  onStartRename: (node: TagTreeNode) => void
  onEditingTextChange: (text: string) => void
  onCommitRename: (node: TagTreeNode, refocus?: boolean) => void
  onCancelRename: (node: TagTreeNode) => void
  onSelectRow: (node: TagTreeNode) => void
  canRename: boolean
}

function TagRow({
  node,
  depth,
  hiddenTagPaths,
  onToggleTagPath,
  onDeleteTag,
  revealTag,
  revealExpandKeys,
  filterResult,
  ...rowInteraction
}: {
  node: TagTreeNode
  depth: number
  hiddenTagPaths: Set<string>
  onToggleTagPath: (path: string[]) => void
  onDeleteTag: (path: string[]) => void
  revealTag: TagReveal | null
  revealExpandKeys: Set<string>
  filterResult: TagFilterResult
} & RowInteraction) {
  const { t } = useLingui()
  const busyReason = useBusyReason()
  const tagName = node.segment
  const { activeKey, editingKey, editingText, editingError, onClickRow, onStartRename, onEditingTextChange, onCommitRename, onCancelRename, onSelectRow, canRename } = rowInteraction
  const [expandedState, setExpanded] = useState(true)
  const rtl = useIsRtl()
  const key = tagPathKey(node.path)
  // A filter match below forces this row open; it dims when it is only the
  // way to a match (the Outliner's treatment).
  const isFilterAncestor = filterResult?.ancestors.has(key) ?? false
  const expanded = expandedState || isFilterAncestor
  // Held open by the filter: the chevron is inert (as in the Outliner, where
  // a filter-forced row re-opens at once) and says so, rather than flipping
  // hidden state that only shows once the filter is cleared.
  const chevronLocked = isFilterAncestor
  const dimmedByFilter = filterResult !== null && !filterResult.matches.has(key) && isFilterAncestor
  const visibleChildren = node.children.filter((c) => isShownByFilter(c, filterResult))
  const hasChildren = node.children.length > 0
  const hidden = hiddenTagPaths.has(key)
  const isActive = activeKey === key
  const isEditing = editingKey === key

  // Palette jump: pop open when on the reveal path, and scroll the revealed
  // row itself into view. Keyed on the nonce so a repeat jump re-fires.
  const isRevealed = revealTag !== null && revealTag.key === key
  const onRevealPath = revealTag !== null && revealExpandKeys.has(key)
  const rowRef = useRef<HTMLDivElement>(null)
  const nameRef = useRef<HTMLSpanElement>(null)
  const revealNonce = revealTag?.nonce
  useEffect(() => {
    if (onRevealPath) setExpanded(true)
  }, [onRevealPath, revealNonce])
  useEffect(() => {
    if (isRevealed) rowRef.current?.scrollIntoView?.({ block: 'nearest' })
  }, [isRevealed, revealNonce])

  // Compute the count of directly-tagged nodes (not counting descendants).
  const directCount = node.nodes.length

  // A tag row is visually dimmed when it (or an ancestor) is hidden.
  // We check both the exact path and all ancestor paths.
  const isHiddenByAncestorOrSelf = isHiddenByAny(node.path, hiddenTagPaths)

  return (
    <>
      <div
        ref={rowRef}
        data-testid="tag-row"
        data-active={isActive ? 'true' : 'false'}
        aria-current={isActive ? 'true' : undefined}
        aria-disabled={busyReason !== undefined ? 'true' : undefined}
        title={busyReason}
        // A click anywhere in the row, its buttons included, leaves the focus
        // on the name.
        // A button worked from the keyboard (a click with no pointer press,
        // `detail` 0) keeps it.
        onClickCapture={(e) => {
          if (e.detail === 0 && (e.target as Element).closest('button') !== null) return
          if (!isEditing) nameRef.current?.focus()
        }}
        onClick={() => {
          if (!isEditing) onClickRow(node)
        }}
        onKeyDown={(e) => {
          if (isEditing || !isCommandChord(e, 'edit-rename')) return
          e.preventDefault()
          e.stopPropagation()
          if (busyReason !== undefined) pulseBusy()
          else if (canRename) onStartRename(node)
        }}
        onDoubleClick={() => {
          if (!isEditing && canRename) onStartRename(node)
        }}
        style={{
          ...ROW_BASE,
          paddingInlineStart: `${8 + depth * 16}px`,
          paddingInlineEnd: '4px',
          background: isRevealed || isActive ? 'var(--accent-tint-18)' : 'transparent',
          opacity: dimmedByFilter ? 0.6 : undefined,
        }}
      >
        {/* Expand/collapse button for tag folders with children */}
        {hasChildren ? (
          <button
            onClick={(e) => {
              e.stopPropagation()
              if (chevronLocked) return
              setExpanded((v) => !v)
            }}
            onDoubleClick={(e) => e.stopPropagation()}
            aria-disabled={chevronLocked ? 'true' : undefined}
            title={chevronLocked ? t`Held open while filtering` : undefined}
            style={{
              background: 'none',
              border: 'none',
              color: 'var(--text-tertiary, #aaa)',
              cursor: chevronLocked ? 'default' : 'pointer',
              opacity: chevronLocked ? 0.5 : undefined,
              padding: '0 2px',
              fontSize: '10px',
              lineHeight: 1,
            }}
          >
            {expanded ? '▾' : rtl ? '◂' : '▸'}
          </button>
        ) : (
          /* Spacer to keep text aligned when no expand button */
          <span style={{ width: '14px', flexShrink: 0 }} />
        )}

        {/* Tag folder/label icon */}
        <span style={{ fontSize: '11px', color: 'var(--tag-accent)', flexShrink: 0 }}>⬧</span>

        {/* Tag name — or, while renaming, the in-place editor (Enter commits,
            Escape cancels, blur commits a changed name / cancels an unchanged
            one; a kernel refusal shows below the row). */}
        {isEditing ? (
          <input
            autoFocus
            aria-label={t`Tag name`}
            value={editingText}
            onChange={(e) => onEditingTextChange(e.target.value)}
            onFocus={(e) => e.currentTarget.select()}
            onClick={(e) => e.stopPropagation()}
            onDoubleClick={(e) => e.stopPropagation()}
            onKeyDown={(e) => {
              if (isComposingKey(e)) return
              if (e.key === 'Enter') {
                e.preventDefault()
                onCommitRename(node, true)
              } else if (e.key === 'Escape') {
                e.stopPropagation()
                onCancelRename(node)
              }
            }}
            onBlur={() => onCommitRename(node)}
            spellCheck={false}
            style={{
              flex: 1,
              minWidth: 0,
              background: 'var(--surface-input, #111)',
              border: '1px solid var(--accent-border)',
              borderRadius: '3px',
              color: 'var(--text-primary, #eee)',
              fontFamily: 'var(--font-family-ui)',
              fontSize: '12px',
              padding: '1px 4px',
              outline: 'none',
            }}
          />
        ) : (
          <span
            ref={nameRef}
            role="button"
            tabIndex={0}
            data-tag-name={key}
            aria-disabled={busyReason !== undefined ? 'true' : undefined}
            title={busyReason}
            onKeyDown={(e) => {
              if (!isRowActivationKey(e)) return
              e.preventDefault()
              e.stopPropagation()
              onSelectRow(node)
            }}
            style={{
              flex: 1,
              minWidth: 0,
              overflow: 'hidden',
              textOverflow: 'ellipsis',
              whiteSpace: 'nowrap',
              color: isHiddenByAncestorOrSelf ? 'var(--text-faint, #555)' : 'var(--text-secondary, #ccc)',
              fontSize: '12px',
            }}
          >
            {node.segment}
          </span>
        )}

        {/* Direct node count badge */}
        {directCount > 0 && (
          <span
            style={{
              fontSize: '10px',
              color: 'var(--text-faint, #666)',
              minWidth: '16px',
              // The count badge sits at the row's trailing edge.
              textAlign: 'end',
              flexShrink: 0,
            }}
          >
            {directCount}
          </span>
        )}

        {/* Eye toggle */}
        <button
          onClick={(e) => {
            e.stopPropagation()
            onToggleTagPath(node.path)
          }}
          onDoubleClick={(e) => e.stopPropagation()}
          disabled={busyReason !== undefined}
          title={busyReason ?? (hidden ? t`Show tagged objects` : t`Hide tagged objects`)}
          style={{
            background: 'none',
            border: 'none',
            color: hidden ? 'var(--text-faint, #555)' : 'var(--text-tertiary, #888)',
            cursor: 'pointer',
            padding: '0 2px',
            fontSize: '11px',
            lineHeight: 1,
            flexShrink: 0,
          }}
        >
          {hidden ? '○' : '●'}
        </button>

        {/* Delete tag — unassigns everywhere (undoable); never deletes geometry */}
        <button
          onClick={(e) => {
            e.stopPropagation()
            onDeleteTag(node.path)
          }}
          onDoubleClick={(e) => e.stopPropagation()}
          disabled={busyReason !== undefined}
          title={busyReason ?? (hasChildren ? t`Delete tag and sub-tags (objects are kept)` : t`Delete tag (objects are kept)`)}
          aria-label={t`Delete tag ${tagName}`}
          style={{
            background: 'none',
            border: 'none',
            color: 'var(--text-faint, #666)',
            cursor: 'pointer',
            padding: '0 2px',
            fontSize: '12px',
            lineHeight: 1,
            flexShrink: 0,
          }}
        >
          ×
        </button>
      </div>
      {isEditing && editingError !== null && (
        <div style={{ padding: `2px 8px 4px ${8 + depth * 16 + 20}px`, fontSize: '11px', color: 'var(--scene-delete-text)' }}>
          {editingError}
        </div>
      )}

      {/* Children — shown when expanded */}
      {hasChildren && expanded && visibleChildren.map((child) => (
        <TagRow
          key={tagPathKey(child.path)}
          node={child}
          depth={depth + 1}
          hiddenTagPaths={hiddenTagPaths}
          onToggleTagPath={onToggleTagPath}
          onDeleteTag={onDeleteTag}
          revealTag={revealTag}
          revealExpandKeys={revealExpandKeys}
          filterResult={filterResult}
          {...rowInteraction}
        />
      ))}
    </>
  )
}

type TagFilterResult = ReturnType<typeof filterTagKeys>

/** Whether a tag row shows under the active filter (no filter shows all). */
function isShownByFilter(node: TagTreeNode, filterResult: TagFilterResult): boolean {
  if (filterResult === null) return true
  const key = tagPathKey(node.path)
  return filterResult.matches.has(key) || filterResult.ancestors.has(key)
}

/**
 * Return true if the given path is itself hidden OR if any ancestor path is
 * hidden (which also covers this tag's descendants in the renderer).
 */
function isHiddenByAny(path: string[], hiddenTagPaths: Set<string>): boolean {
  for (let len = 1; len <= path.length; len++) {
    if (hiddenTagPaths.has(tagPathKey(path.slice(0, len)))) return true
  }
  return false
}
