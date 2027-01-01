/**
 * ScenesPanel — the fifth tray section (docs/design/design-spec/scenes/
 * design_handoff_scenes/SPEC.md §1). Drives ONLY the `ScenesController`
 * (`scenes/useScenesController.ts`) passed in as a prop; never touches the
 * wasm handle directly. Renders as the body of a `TraySection` with the
 * header's ⊕ Add Scene icon button passed through `headerRight` — App.tsx
 * owns the collapsed/expanded flag and the `TraySection` wrapper itself,
 * matching every other tray section (Tags, Materials, …).
 *
 * Row idiom borrows from `TagsPanel.tsx` (eye/× buttons, per-row hover
 * state) and `LibraryDialog.tsx` (inline rename: autofocused + selected
 * input, Enter commits, Esc/blur reverts, duplicate error surfaced in
 * place). Exactly one Scene's details may be expanded at a time (SPEC.md
 * §1 decision 3).
 */

import { Trans, useLingui } from '@lingui/react/macro'
import { useEffect, useRef, useState, useSyncExternalStore } from 'react'
import {
  PROP_BIT,
  PROP_LABEL,
  SCENE_COPY,
  SCENE_PROPS,
  hasProp,
  nextSceneName,
  parseSecondsInput,
  sceneIndex,
  type SceneEntry,
} from '../scenes/scenesModel'
import type { ScenesController } from '../scenes/useScenesController'
import { isComposingKey } from '../input/keyboard'
import { pulseBusy } from '../api/busyState'
import { isCommandChord } from '../keymap/keymap'
import { isRowActivationKey } from '../keymap/rowActivation'
import { useBusyReason } from './busyReason'
import { effectiveDecimalMark, subscribeEffectiveDecimalMark } from '../settings/decimalMark'
import { INVALID_FIELD_STYLE } from './invalidField'

export interface ScenesPanelProps {
  scenes: ScenesController
  rename: SceneRenameState
}

const ROW_HEIGHT = 30
const HOVER_BG = 'var(--surface-hover)'

/**
 * Inline-rename UI state (SPEC.md §1 "Name" + "Add flow"), shared between
 * the tray section's header ⊕ Add Scene button and its body: `TraySection`
 * renders the header (via `headerRight`) as a SIBLING of the collapsible
 * body, so the Add button and the row list are two separate React trees
 * that both need to read/drive the same "which Scene is being renamed"
 * state — hence a hook App.tsx calls once and threads to both, rather than
 * local state owned by either half alone.
 */
export interface SceneRenameState {
  editingSid: number | null
  editingText: string
  editingError: string | null
  inputRef: React.RefObject<HTMLInputElement | null>
  /** Add Scene: capture, auto-name, activate (`scenes.add`), then open this
   *  row's name for editing with the auto-name selected. */
  add: () => void
  start: (entry: SceneEntry) => void
  change: (text: string) => void
  commit: () => void
  cancel: () => void
}

export function useSceneRenameState(scenes: ScenesController): SceneRenameState {
  const [editingSid, setEditingSid] = useState<number | null>(null)
  const [editingText, setEditingText] = useState('')
  const [editingError, setEditingError] = useState<string | null>(null)
  const inputRef = useRef<HTMLInputElement>(null)
  const busyReason = useBusyReason()

  useEffect(() => {
    if (editingSid === null) return
    inputRef.current?.focus()
    inputRef.current?.select()
  }, [editingSid])

  const start = (entry: SceneEntry) => {
    if (busyReason !== undefined) {
      pulseBusy()
      return
    }
    setEditingSid(entry.sid)
    setEditingText(entry.name)
    setEditingError(null)
  }

  const cancel = () => {
    setEditingSid(null)
    setEditingError(null)
  }

  const commit = () => {
    if (editingSid === null) return
    // A held name keeps its text and commits nothing (D10, D16).
    if (busyReason !== undefined) {
      pulseBusy()
      return
    }
    const err = scenes.rename(editingSid, editingText)
    if (err !== null) {
      setEditingError(err)
      return
    }
    setEditingSid(null)
    setEditingError(null)
  }

  const add = () => {
    if (busyReason !== undefined) {
      pulseBusy()
      return
    }
    // Predicted deterministically (mirrors the kernel's own `next_scene_name`
    // — `nextSceneName`'s own doc comment) so the rename input can open with
    // the right text selected in the SAME tick `add()` returns, rather than
    // waiting a render for `entries` to catch up.
    const predictedName = nextSceneName(scenes.entries)
    const sid = scenes.add()
    if (sid === null) return
    setEditingSid(sid)
    setEditingText(predictedName)
    setEditingError(null)
  }

  return { editingSid, editingText, editingError, inputRef, add, start, change: setEditingText, commit, cancel }
}

/** The Add Scene header icon button — rendered by App.tsx as `TraySection`'s
 *  `headerRight`, alongside (not inside) the collapse-toggle button. */
export function ScenesAddButton({ rename }: { rename: SceneRenameState }) {
  const { t } = useLingui()
  const busyReason = useBusyReason()
  const [hovered, setHovered] = useState(false)
  return (
    <button
      type="button"
      aria-label={t`Add Scene`}
      disabled={busyReason !== undefined}
      title={busyReason ?? t`Add Scene`}
      onMouseEnter={() => setHovered(true)}
      onMouseLeave={() => setHovered(false)}
      onClick={(e) => {
        e.stopPropagation()
        rename.add()
      }}
      style={{
        width: 22,
        height: 22,
        borderRadius: 6,
        border: 'none',
        background: hovered ? HOVER_BG : 'transparent',
        color: 'var(--text-secondary)',
        cursor: 'pointer',
        display: 'flex',
        alignItems: 'center',
        justifyContent: 'center',
        fontSize: 15,
        lineHeight: 1,
        padding: 0,
      }}
    >
      ⊕
    </button>
  )
}

export function ScenesPanel({ scenes, rename }: ScenesPanelProps) {
  const { entries, activeSid, drift, activeDrifted, thumbnails } = scenes
  const { editingSid, editingText, editingError, inputRef: renameInputRef } = rename

  const [expandedSid, setExpandedSid] = useState<number | null>(null)
  const [confirmDeleteSid, setConfirmDeleteSid] = useState<number | null>(null)
  const [descDraft, setDescDraft] = useState('')

  // Seed the description textarea's draft whenever a DIFFERENT Scene's
  // details expand — not on every `entries` change (an in-progress edit
  // must never be stomped by an unrelated docRev bump).
  const expandedForDescRef = useRef<number | null>(null)
  useEffect(() => {
    if (expandedSid !== expandedForDescRef.current) {
      expandedForDescRef.current = expandedSid
      const entry = expandedSid === null ? undefined : entries.find((e) => e.sid === expandedSid)
      setDescDraft(entry?.description ?? '')
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [expandedSid])

  // The Scene the delete confirmation targets vanished from under it
  // (deleted elsewhere, or the document changed) — dismiss rather than
  // confirm against a stale sid.
  useEffect(() => {
    if (confirmDeleteSid !== null && sceneIndex(entries, confirmDeleteSid) < 0) {
      setConfirmDeleteSid(null)
    }
  }, [entries, confirmDeleteSid])

  const confirmDeleteEntry = confirmDeleteSid === null ? null : entries.find((e) => e.sid === confirmDeleteSid) ?? null
  const busyReason = useBusyReason()

  if (entries.length === 0) {
    return (
      <div style={{ padding: '14px 11px', display: 'flex', flexDirection: 'column', gap: '10px' }}>
        <p style={{ margin: 0, fontSize: 12, color: 'var(--text-muted)', lineHeight: 1.4 }}>
          {SCENE_COPY.emptyState}
        </p>
        <button
          type="button"
          onClick={rename.add}
          disabled={busyReason !== undefined}
          title={busyReason}
          style={{
            height: 26,
            padding: '0 12px',
            alignSelf: 'flex-start',
            borderRadius: 7,
            border: '1px solid var(--border-panel)',
            background: 'transparent',
            color: 'var(--text-primary)',
            fontSize: 12,
            fontFamily: 'var(--font-family-ui)',
            cursor: 'pointer',
          }}
        >
          <Trans>Add Scene</Trans>
        </button>
      </div>
    )
  }

  return (
    <div style={{ display: 'flex', flexDirection: 'column' }}>
      {entries.map((entry, index) => {
        const isActive = entry.sid === activeSid
        const isDrifted = isActive && activeDrifted
        const isExpanded = expandedSid === entry.sid
        const isEditing = editingSid === entry.sid
        return (
          <SceneRow
            key={entry.sid}
            entry={entry}
            index={index}
            count={entries.length}
            isActive={isActive}
            isDrifted={isDrifted}
            isExpanded={isExpanded}
            isEditing={isEditing}
            editingText={editingText}
            editingError={editingError}
            renameInputRef={renameInputRef}
            thumbnail={thumbnails.get(entry.sid)}
            drift={isActive ? drift : null}
            descDraft={isExpanded ? descDraft : ''}
            onSetDescDraft={setDescDraft}
            onActivate={() => scenes.activate(entry.sid)}
            onUpdate={() => scenes.update(entry.sid)}
            onToggleExpand={() => setExpandedSid((cur) => (cur === entry.sid ? null : entry.sid))}
            onStartRename={() => rename.start(entry)}
            onEditingTextChange={rename.change}
            onCommitRename={rename.commit}
            onCancelRename={rename.cancel}
            onCommitDescription={() => {
              if (busyReason !== undefined) {
                pulseBusy()
                return
              }
              scenes.setDescription(entry.sid, descDraft)
            }}
            onCommitTransition={(seconds) => scenes.setTransition(entry.sid, seconds)}
            onCommitDelay={(seconds) => scenes.setDelay(entry.sid, seconds)}
            onToggleProp={(prop) => {
              if (busyReason !== undefined) {
                pulseBusy()
                return
              }
              const bit = PROP_BIT[prop]
              const next = hasProp(entry, prop) ? entry.props & ~bit : entry.props | bit
              scenes.setProps(entry.sid, next)
            }}
            onMoveUp={() => scenes.moveUp(entry.sid)}
            onMoveDown={() => scenes.moveDown(entry.sid)}
            onRefreshThumbnail={() => scenes.refreshThumbnail(entry.sid)}
            onRequestDelete={() => setConfirmDeleteSid(entry.sid)}
          />
        )
      })}
      {confirmDeleteEntry !== null && (
        <SceneDeleteDialog
          name={confirmDeleteEntry.name}
          onCancel={() => setConfirmDeleteSid(null)}
          onConfirm={() => {
            if (busyReason !== undefined) {
              pulseBusy()
              return
            }
            const sid = confirmDeleteEntry.sid
            scenes.remove(sid)
            setConfirmDeleteSid(null)
            setExpandedSid((cur) => (cur === sid ? null : cur))
            if (editingSid === sid) rename.cancel()
          }}
        />
      )}
    </div>
  )
}

// ---------------------------------------------------------------------------
// SceneRow
// ---------------------------------------------------------------------------

interface SceneRowProps {
  entry: SceneEntry
  index: number
  count: number
  isActive: boolean
  isDrifted: boolean
  isExpanded: boolean
  isEditing: boolean
  editingText: string
  editingError: string | null
  renameInputRef: React.RefObject<HTMLInputElement | null>
  thumbnail: string | undefined
  drift: import('../scenes/scenesModel').SceneDrift | null
  descDraft: string
  onSetDescDraft: (text: string) => void
  onActivate: () => void
  onUpdate: () => void
  onToggleExpand: () => void
  onStartRename: () => void
  onEditingTextChange: (text: string) => void
  onCommitRename: () => void
  onCancelRename: () => void
  onCommitDescription: () => void
  onCommitTransition: (seconds: number | null) => void
  onCommitDelay: (seconds: number | null) => void
  onToggleProp: (prop: (typeof SCENE_PROPS)[number]) => void
  onMoveUp: () => void
  onMoveDown: () => void
  onRefreshThumbnail: () => void
  onRequestDelete: () => void
}

function SceneRow({
  entry,
  index,
  count,
  isActive,
  isDrifted,
  isExpanded,
  isEditing,
  editingText,
  editingError,
  renameInputRef,
  thumbnail,
  drift,
  descDraft,
  onSetDescDraft,
  onActivate,
  onUpdate,
  onToggleExpand,
  onStartRename,
  onEditingTextChange,
  onCommitRename,
  onCancelRename,
  onCommitDescription,
  onCommitTransition,
  onCommitDelay,
  onToggleProp,
  onMoveUp,
  onMoveDown,
  onRefreshThumbnail,
  onRequestDelete,
}: SceneRowProps) {
  const { t } = useLingui()
  const sceneName = entry.name
  const [hovered, setHovered] = useState(false)
  const [chevronHovered, setChevronHovered] = useState(false)
  const [updateHovered, setUpdateHovered] = useState(false)
  const busyReason = useBusyReason()
  const busy = busyReason !== undefined

  const rowBg = isActive ? 'var(--accent-tint-15)' : hovered ? HOVER_BG : 'transparent'

  return (
    <div style={{ display: 'flex', flexDirection: 'column' }}>
      <div
        data-testid="scene-row"
        data-sid={entry.sid}
        data-active={isActive ? 'true' : 'false'}
        data-drifted={isDrifted ? 'true' : 'false'}
        aria-current={isActive ? 'true' : undefined}
        aria-disabled={busy ? 'true' : undefined}
        title={busyReason}
        role="button"
        tabIndex={isEditing ? -1 : 0}
        aria-label={t`Scene ${sceneName}`}
        onKeyDown={(e) => {
          if (isEditing) return
          if (isRowActivationKey(e)) {
            e.preventDefault()
            e.stopPropagation()
            if (busy) pulseBusy()
            else onActivate()
          } else if (isCommandChord(e, 'edit-rename')) {
            e.preventDefault()
            e.stopPropagation()
            if (busy) pulseBusy()
            else onStartRename()
          }
        }}
        onMouseEnter={() => setHovered(true)}
        onMouseLeave={() => setHovered(false)}
        onClick={() => {
          if (isEditing) return
          if (busy) pulseBusy()
          else onActivate()
        }}
        style={{
          display: 'flex',
          alignItems: 'center',
          gap: 8,
          height: ROW_HEIGHT,
          padding: '0 8px',
          margin: '0 3px',
          borderRadius: 9,
          background: rowBg,
          cursor: 'default',
        }}
      >
        {/* Thumbnail: 24x17 r4, 1px border-panel; camera glyph placeholder. */}
        <div
          style={{
            width: 24,
            height: 17,
            borderRadius: 4,
            border: '1px solid var(--border-panel)',
            flexShrink: 0,
            overflow: 'hidden',
            display: 'flex',
            alignItems: 'center',
            justifyContent: 'center',
            backgroundImage: thumbnail !== undefined ? `url(${thumbnail})` : undefined,
            backgroundSize: 'cover',
            backgroundPosition: 'center',
          }}
        >
          {thumbnail === undefined && (
            <span aria-hidden="true" style={{ fontSize: 9, color: 'var(--text-muted)', opacity: 0.6 }}>
              ⛶
            </span>
          )}
        </div>

        {/* Name / inline rename */}
        {isEditing ? (
          <input
            ref={renameInputRef}
            value={editingText}
            aria-label={t`Scene name`}
            readOnly={busy}
            onChange={(e) => onEditingTextChange(e.target.value)}
            onClick={(e) => e.stopPropagation()}
            onBlur={() => {
              // A held name stays up with its text: losing focus to the
              // notice's Cancel does not discard it (D16).
              if (!busy) onCancelRename()
            }}
            onKeyDown={(e) => {
              if (isComposingKey(e)) return
              if (e.key === 'Enter') {
                e.preventDefault()
                onCommitRename()
              } else if (e.key === 'Escape') {
                e.preventDefault()
                e.stopPropagation()
                onCancelRename()
              }
            }}
            style={{
              flex: 1,
              minWidth: 0,
              fontSize: 13,
              fontFamily: 'var(--font-family-ui)',
              color: 'var(--text-primary)',
              background: 'var(--surface-input)',
              border: '1px solid var(--accent-border)',
              borderRadius: 4,
              padding: '1px 4px',
            }}
          />
        ) : (
          <span
            onDoubleClick={(e) => {
              e.stopPropagation()
              if (busy) pulseBusy()
              else onStartRename()
            }}
            style={{
              flex: 1,
              minWidth: 0,
              overflow: 'hidden',
              textOverflow: 'ellipsis',
              whiteSpace: 'nowrap',
              fontSize: 13,
              fontWeight: isActive ? 600 : 400,
              color: 'var(--text-primary)',
            }}
          >
            {entry.name}
          </span>
        )}

        {/* State dot: filled when active; hollow ring when active + drifted. */}
        <span
          aria-hidden="true"
          style={{
            width: 7,
            height: 7,
            borderRadius: '50%',
            flexShrink: 0,
            background: isActive && !isDrifted ? 'var(--accent-base)' : 'transparent',
            border: isDrifted ? '1.5px solid var(--accent-base)' : 'none',
            boxSizing: 'border-box',
          }}
        />

        {/* Update — drifted only. */}
        {isDrifted && (
          <button
            type="button"
            aria-label={SCENE_COPY.updateTooltip}
            title={busyReason ?? SCENE_COPY.updateTooltip}
            disabled={busy}
            onMouseEnter={() => setUpdateHovered(true)}
            onMouseLeave={() => setUpdateHovered(false)}
            onClick={(e) => {
              e.stopPropagation()
              onUpdate()
            }}
            style={{
              flexShrink: 0,
              width: 18,
              height: 18,
              borderRadius: 4,
              border: 'none',
              background: updateHovered ? HOVER_BG : 'transparent',
              color: 'var(--accent-base)',
              fontSize: 12,
              lineHeight: 1,
              cursor: 'pointer',
              display: 'flex',
              alignItems: 'center',
              justifyContent: 'center',
              padding: 0,
            }}
          >
            ↻
          </button>
        )}

        {/* Disclosure chevron — a real stroked caret (playtest: the 10px
            glyph at 35% opacity read as a dot, not a control). Points right
            when collapsed, rotates down when expanded; 60% idle, full on
            hover/expanded. */}
        <button
          type="button"
          aria-label={isExpanded ? t`Collapse Scene details` : t`Expand Scene details`}
          aria-expanded={isExpanded}
          onMouseEnter={() => setChevronHovered(true)}
          onMouseLeave={() => setChevronHovered(false)}
          onClick={(e) => {
            e.stopPropagation()
            onToggleExpand()
          }}
          style={{
            flexShrink: 0,
            width: 20,
            height: 20,
            border: 'none',
            borderRadius: 5,
            background: chevronHovered ? HOVER_BG : 'transparent',
            color: 'var(--text-secondary)',
            cursor: 'pointer',
            opacity: isExpanded || chevronHovered || hovered ? 1 : 0.6,
            display: 'flex',
            alignItems: 'center',
            justifyContent: 'center',
            padding: 0,
          }}
        >
          {/* The wrapper mirrors in right-to-left (index.css `.hew-flip-icon`)
              so a collapsed row points toward the inline end; the inner
              rotation still turns it down when expanded. */}
          <span className="hew-flip-icon" style={{ display: 'flex' }}>
            <svg
              width="12"
              height="12"
              viewBox="0 0 12 12"
              aria-hidden="true"
              style={{
                transform: isExpanded ? 'rotate(90deg)' : 'none',
                transition: 'transform 120ms ease-out',
              }}
            >
              <path d="M4 2.5 L8 6 L4 9.5" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" />
            </svg>
          </span>
        </button>
      </div>

      {isEditing && editingError !== null && (
        <div
          style={{
            padding: '2px 11px 4px',
            fontSize: 11.5,
            color: 'var(--scene-delete-text)',
          }}
        >
          {editingError}
        </div>
      )}

      {isExpanded && (
        <SceneDetails
          entry={entry}
          index={index}
          count={count}
          descDraft={descDraft}
          onSetDescDraft={onSetDescDraft}
          onCommitDescription={onCommitDescription}
          onCommitTransition={onCommitTransition}
          onCommitDelay={onCommitDelay}
          onToggleProp={onToggleProp}
          staleRefs={isActive ? drift?.staleRefs ?? 0 : 0}
          onMoveUp={onMoveUp}
          onMoveDown={onMoveDown}
          onRefreshThumbnail={onRefreshThumbnail}
          onRequestDelete={onRequestDelete}
        />
      )}
    </div>
  )
}

// ---------------------------------------------------------------------------
// SceneDetails — inline expansion under a row.
// ---------------------------------------------------------------------------

function SceneDetails({
  entry,
  index,
  count,
  descDraft,
  onSetDescDraft,
  onCommitDescription,
  onCommitTransition,
  onCommitDelay,
  onToggleProp,
  staleRefs,
  onMoveUp,
  onMoveDown,
  onRefreshThumbnail,
  onRequestDelete,
}: {
  entry: SceneEntry
  index: number
  count: number
  descDraft: string
  onSetDescDraft: (text: string) => void
  onCommitDescription: () => void
  onCommitTransition: (seconds: number | null) => void
  onCommitDelay: (seconds: number | null) => void
  onToggleProp: (prop: (typeof SCENE_PROPS)[number]) => void
  staleRefs: number
  onMoveUp: () => void
  onMoveDown: () => void
  onRefreshThumbnail: () => void
  onRequestDelete: () => void
}) {
  const { t } = useLingui()
  const busyReason = useBusyReason()
  const busy = busyReason !== undefined
  return (
    <div
      style={{
        padding: '8px 11px 13px',
        margin: '0 3px',
        borderTop: '1px solid var(--border-panel)',
        display: 'flex',
        flexDirection: 'column',
        gap: 8,
      }}
    >
      <textarea
        value={descDraft}
        placeholder={SCENE_COPY.descriptionPlaceholder}
        aria-label={t`Scene description`}
        readOnly={busy}
        onChange={(e) => onSetDescDraft(e.target.value)}
        onBlur={onCommitDescription}
        rows={2}
        style={{
          resize: 'vertical',
          border: 'none',
          background: 'transparent',
          color: 'var(--text-secondary)',
          fontSize: 12,
          fontFamily: 'var(--font-family-ui)',
          padding: 0,
          outline: 'none',
        }}
      />

      <div style={{ display: 'flex', gap: 10 }}>
        <SecondsField label={t`Transition (s)`} value={entry.transitionS ?? null} onCommit={onCommitTransition} />
        <SecondsField label={t`Delay (s)`} value={entry.delayS ?? null} onCommit={onCommitDelay} />
      </div>

      <div>
        <div
          style={{
            fontSize: 9.5,
            textTransform: 'uppercase',
            letterSpacing: '0.08em',
            color: 'var(--text-muted)',
            marginBottom: 2,
          }}
        >
          <Trans>Captured Properties</Trans>
        </div>
        {SCENE_PROPS.map((prop) => (
          <label
            key={prop}
            title={busyReason}
            style={{
              display: 'flex',
              alignItems: 'center',
              gap: 8,
              height: 24,
              fontSize: 12,
              color: 'var(--text-secondary)',
              cursor: 'pointer',
            }}
          >
            <input
              type="checkbox"
              checked={hasProp(entry, prop)}
              disabled={busy}
              onChange={() => onToggleProp(prop)}
            />
            {PROP_LABEL[prop]}
          </label>
        ))}
      </div>

      {staleRefs > 0 && (
        <div style={{ fontSize: 11.5, color: 'var(--scene-stale-text)' }}>{SCENE_COPY.staleRefs(staleRefs)}</div>
      )}

      <div style={{ display: 'flex', alignItems: 'center', gap: 6 }}>
        <DetailButton
          ariaLabel={t`Move Up`}
          disabled={index === 0 || busy}
          title={busyReason}
          onClick={onMoveUp}
        >
          ↑
        </DetailButton>
        <DetailButton
          ariaLabel={t`Move Down`}
          disabled={index === count - 1 || busy}
          title={busyReason}
          onClick={onMoveDown}
        >
          ↓
        </DetailButton>
        <div style={{ flex: 1 }} />
        <DetailButton ariaLabel={t`Refresh thumbnail`} onClick={onRefreshThumbnail}>
          <Trans>Refresh thumbnail</Trans>
        </DetailButton>
        <DetailButton
          ariaLabel={t`Delete`}
          disabled={busy}
          title={busyReason}
          onClick={onRequestDelete}
          colorVar="--scene-delete-text"
        >
          <Trans>Delete</Trans>
        </DetailButton>
      </div>
    </div>
  )
}

/**
 * One Scene timing, in seconds, shown with the decimal mark. Blank = the
 * document's own; commits on blur or Enter, Escape reverts. Text that cannot
 * be read at a commit is kept, in red, until it is edited.
 */
function SecondsField({
  label,
  value,
  onCommit,
}: {
  label: string
  value: number | null
  onCommit: (seconds: number | null) => void
}) {
  const { t } = useLingui()
  const busyReason = useBusyReason()
  const busy = busyReason !== undefined
  // Read by the effect below, which must not re-run when busy changes: a
  // held draft survives both the held period and the release (D16).
  const busyRef = useRef(busy)
  busyRef.current = busy
  const mark = useSyncExternalStore(subscribeEffectiveDecimalMark, effectiveDecimalMark)
  const shown = value === null ? '' : String(value).replace('.', mark)
  const [draft, setDraft] = useState(shown)
  const [unreadable, setUnreadable] = useState(false)
  const unreadableRef = useRef(unreadable)
  unreadableRef.current = unreadable
  // Follow the Scene when it changes underneath (another field commit, a
  // document load) without stomping a draft being typed.
  const [focused, setFocused] = useState(false)
  const followed = useRef(shown)
  useEffect(() => {
    if (focused || busyRef.current) return
    // Unreadable text stays until the Scene's own value changes.
    if (unreadableRef.current && followed.current === shown) return
    followed.current = shown
    setDraft(shown)
    setUnreadable(false)
  }, [shown, focused])

  const edit = (text: string): void => {
    setDraft(text)
    setUnreadable(false)
  }

  const commit = () => {
    if (busy) {
      pulseBusy()
      return
    }
    const parsed = parseSecondsInput(draft)
    if (parsed === undefined) setUnreadable(true)
    else onCommit(parsed)
  }

  return (
    <label
      title={busyReason}
      style={{ display: 'flex', flexDirection: 'column', gap: 3, flex: 1, fontSize: 11.5, color: 'var(--text-secondary)' }}
    >
      {label}
      <input
        type="text"
        inputMode="decimal"
        value={draft}
        readOnly={busy}
        placeholder={t`Default`}
        aria-invalid={unreadable ? true : undefined}
        onChange={(e) => edit(e.target.value)}
        onFocus={() => setFocused(true)}
        onBlur={() => {
          setFocused(false)
          commit()
        }}
        onKeyDown={(e) => {
          if (isComposingKey(e)) return
          if (e.key === 'Enter') {
            e.preventDefault()
            commit()
          } else if (e.key === 'Escape') {
            e.preventDefault()
            e.stopPropagation()
            edit(shown)
          }
        }}
        style={{
          minWidth: 0,
          height: 24,
          boxSizing: 'border-box',
          fontSize: 12,
          fontFamily: 'var(--font-family-ui)',
          color: 'var(--text-primary)',
          background: 'var(--surface-input)',
          border: '1px solid var(--border-panel)',
          borderRadius: 5,
          padding: '1px 6px',
          ...(unreadable ? INVALID_FIELD_STYLE : null),
        }}
      />
    </label>
  )
}

function DetailButton({
  ariaLabel,
  onClick,
  disabled,
  title,
  colorVar,
  children,
}: {
  ariaLabel: string
  onClick: () => void
  disabled?: boolean
  title?: string
  colorVar?: string
  children: React.ReactNode
}) {
  const [hovered, setHovered] = useState(false)
  return (
    <button
      type="button"
      aria-label={ariaLabel}
      disabled={disabled === true}
      title={title}
      onMouseEnter={() => setHovered(true)}
      onMouseLeave={() => setHovered(false)}
      onClick={(e) => {
        e.stopPropagation()
        onClick()
      }}
      style={{
        height: 24,
        padding: '0 8px',
        borderRadius: 7,
        border: '1px solid var(--border-panel)',
        background: hovered && disabled !== true ? HOVER_BG : 'transparent',
        color: colorVar !== undefined ? `var(${colorVar})` : 'var(--text-secondary)',
        fontSize: 12,
        fontFamily: 'var(--font-family-ui)',
        whiteSpace: 'nowrap',
        cursor: disabled === true ? 'default' : 'pointer',
        opacity: disabled === true ? 0.3 : 1,
      }}
    >
      {children}
    </button>
  )
}

// ---------------------------------------------------------------------------
// SceneDeleteDialog — SPEC.md §1 "Delete confirmation".
// ---------------------------------------------------------------------------

function SceneDeleteDialog({
  name,
  onCancel,
  onConfirm,
}: {
  name: string
  onCancel: () => void
  onConfirm: () => void
}) {
  const busyReason = useBusyReason()
  const busy = busyReason !== undefined
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (isComposingKey(e)) return
      if (e.key === 'Escape') {
        e.preventDefault()
        e.stopPropagation()
        onCancel()
      } else if (e.key === 'Enter') {
        e.preventDefault()
        e.stopPropagation()
        onCancel()
      } else if (e.key === 'Delete' && (e.metaKey || e.ctrlKey)) {
        e.preventDefault()
        e.stopPropagation()
        if (busy) pulseBusy()
        else onConfirm()
      }
    }
    document.addEventListener('keydown', onKeyDown)
    return () => document.removeEventListener('keydown', onKeyDown)
  }, [onCancel, onConfirm, busy])

  return (
    <div
      onClick={onCancel}
      style={{
        position: 'fixed',
        inset: 0,
        background: 'var(--backdrop-dim)',
        display: 'flex',
        alignItems: 'center',
        justifyContent: 'center',
        zIndex: 2000,
      }}
    >
      <div
        role="dialog"
        aria-modal="true"
        aria-label={SCENE_COPY.deleteTitle(name)}
        onClick={(e) => e.stopPropagation()}
        style={{
          width: 300,
          borderRadius: 14,
          background: 'var(--surface-overlay)',
          border: '1px solid var(--border-strong)',
          boxShadow: 'var(--shadow-palette)',
          padding: '18px 20px',
          fontFamily: 'var(--font-family-ui)',
        }}
      >
        <div style={{ fontSize: 13, fontWeight: 600, color: 'var(--text-primary)', marginBottom: 8 }}>
          {SCENE_COPY.deleteTitle(name)}
        </div>
        <div style={{ fontSize: 12, color: 'var(--text-muted)', marginBottom: 16, lineHeight: 1.4 }}>
          {SCENE_COPY.deleteBody}
        </div>
        <div style={{ display: 'flex', justifyContent: 'flex-end', gap: 10 }}>
          <button
            type="button"
            autoFocus
            onClick={onCancel}
            style={{
              padding: '6px 16px',
              borderRadius: 7,
              border: '1px solid var(--border-panel)',
              background: 'transparent',
              color: 'var(--text-primary)',
              fontSize: 12.5,
              fontFamily: 'var(--font-family-ui)',
              cursor: 'pointer',
            }}
          >
            <Trans>Cancel</Trans>
          </button>
          <button
            type="button"
            onClick={onConfirm}
            disabled={busy}
            title={busyReason}
            style={{
              padding: '6px 16px',
              borderRadius: 7,
              border: 'none',
              background: 'var(--scene-delete-fill)',
              color: '#ffffff',
              fontSize: 12.5,
              fontFamily: 'var(--font-family-ui)',
              cursor: 'pointer',
            }}
          >
            <Trans>Delete</Trans>
          </button>
        </div>
      </div>
    </div>
  )
}
