/**
 * ContextualDock — the bottom-center contextual verb bar (
 * `05_contextual_dock.md`, rescoped — see `dockLogic.ts`'s doc comment for
 * why Face/Edge/Component became Object/Group/Instance/Empty/Multi).
 *
 * Reuses the exact same `menuActionRef.current(id)` dispatch the command
 * palette and every menu item already go through — this component
 * owns no execution logic, only layout + the context->verbs derivation in
 * `dockLogic.ts`.
 *
 * Still deferred from the spec (M24 scope decision, not silently dropped):
 * the trailing "more actions" overflow affordance (would open the right-click
 * context menu, which isn't a reusable component yet). The two
 * deferrals M24 landed: context swaps cross-fade (the container is
 * keyed on the context, so a swap remounts it and replays the `.hew-dock`
 * animation, ~140ms, spec's "quick cross-fade... rather than a hard cut"),
 * and the dock fades out while the camera is being pointer-dragged (a
 * `hidden` prop, fed by Viewport.tsx's onCameraDragChange, riding the same
 * `.hew-dock` opacity transition). Reduced motion drops both (index.css).
 */

import { useState, type ReactNode } from 'react'
import { TOOL_ICON_SVG } from '../tools/toolIcons'
import { InlineIcon } from './InlineIcon'
import inkEraserSvg from '@material-symbols/svg-400/outlined/ink_eraser.svg?raw'
import editSvg from '@material-symbols/svg-400/outlined/edit.svg?raw'
import groupOffSvg from '@material-symbols/svg-400/outlined/group_off.svg?raw'
import groupWorkSvg from '@material-symbols/svg-400/outlined/group_work.svg?raw'
import deployedCodeSvg from '@material-symbols/svg-400/outlined/deployed_code.svg?raw'
import contentCopySvg from '@material-symbols/svg-400/outlined/content_copy.svg?raw'
import callSplitSvg from '@material-symbols/svg-400/outlined/call_split.svg?raw'
import linkOffSvg from '@material-symbols/svg-400/outlined/link_off.svg?raw'
import layersClearSvg from '@material-symbols/svg-400/outlined/layers_clear.svg?raw'
import lockSvg from '@material-symbols/svg-400/outlined/lock.svg?raw'
import lockOpenSvg from '@material-symbols/svg-400/outlined/lock_open.svg?raw'
import textFieldsSvg from '@material-symbols/svg-400/outlined/text_fields.svg?raw'
import bookmarkAddSvg from '@material-symbols/svg-400/outlined/bookmark_add.svg?raw'
import joinSvg from '@material-symbols/svg-400/outlined/join.svg?raw'
import joinLeftSvg from '@material-symbols/svg-400/outlined/join_left.svg?raw'
import joinInnerSvg from '@material-symbols/svg-400/outlined/join_inner.svg?raw'
import { deriveDockContext, dockVerbsFor, dockChipLabel, dockVerbLabel, isDockVerbEnabled, type DockContext, type DockGates, type DockVerb } from './dockLogic'
import { ExtraIcon } from './ExtraIcon'
import { extraTip, type ExtraItem } from './extraItems'
import type { NodeRef } from './treeModel'
import { busyBlocks } from '../busy/commandClass'
import { useBusyReason } from './busyReason'

const NON_TOOL_ICON_SVG: Record<string, string> = {
  'edit-delete': inkEraserSvg,
  'enter-context': editSvg,
  'ungroup': groupOffSvg,
  'edit-group': groupWorkSvg,
  'edit-make-component': deployedCodeSvg,
  'make-unique': contentCopySvg,
  'edit-unlink': linkOffSvg,
  'edit-unlink-all': layersClearSvg,
  'explode-instance': callSplitSvg,
  'edit-lock': lockSvg,
  'edit-unlock-selected': lockOpenSvg,
  'draw-3d-text': textFieldsSvg,
  'save-to-library': bookmarkAddSvg,
  // Two overlapping circles: the whole, the left-only part, the shared lens.
  'edit-union': joinSvg,
  'edit-subtract': joinLeftSvg,
  'edit-intersect': joinInnerSvg,
}

const CHIP_COLOR: Record<DockContext, string> = {
  empty: 'var(--text-section)',
  object: 'var(--axis-blue)',
  group: 'var(--axis-green)',
  instance: 'var(--axis-green)',
  multi: 'var(--text-section)',
  sketch: 'var(--axis-blue)',
}

function VerbIcon({ verb }: { verb: DockVerb }) {
  const raw = (verb.toolName === undefined ? undefined : TOOL_ICON_SVG[verb.toolName]) ?? NON_TOOL_ICON_SVG[verb.id]
  if (raw === undefined) return null
  return <InlineIcon svg={raw} size={21} />
}

/**
 * `selected` is the ONLY thing that drives the accent styling — it's true
 * iff this verb is the actual active tool (`activeToolId` matched, from
 * `ContextualDock`'s prop). Being first in the verbs array (formerly styled
 * as "primary") no longer renders any different from the rest: a dock
 * showing Rectangle/Line/Circle/Arc must never look like Rectangle is
 * selected just because it's first — only Arc lights up while Arc is the
 * live tool.
 */
interface DockItemProps {
  id: string
  label: string
  /** Drawn before the label. */
  icon: ReactNode
  /** The tooltip. */
  title: string
  /** A line under the label, when there is one. */
  note?: string
  /** Whether it is the active tool; absent for an extra verb, which is not one. */
  selected?: boolean
  disabled?: boolean
  /** The document is held: the tooltip says so, so the pointer must reach
   *  the disabled button. */
  held?: boolean
  onRun: (id: string) => void
}

function DockItem({ id, label, icon, title, note, selected, disabled, held, onRun }: DockItemProps) {
  const [hovered, setHovered] = useState(false)
  const isDisabled = disabled === true
  const isSelected = selected === true
  return (
    <button
      type="button"
      data-dock-verb={id}
      aria-pressed={selected}
      aria-disabled={isDisabled}
      disabled={isDisabled}
      onClick={isDisabled ? undefined : () => onRun(id)}
      onMouseEnter={isDisabled ? undefined : () => setHovered(true)}
      onMouseLeave={() => setHovered(false)}
      title={title}
      style={{
        display: 'flex',
        flexDirection: 'column',
        alignItems: 'center',
        gap: '4px',
        padding: '8px var(--space-6, 13px)',
        minWidth: '60px',
        border: selected ? '1px solid var(--accent-border)' : '1px solid transparent',
        borderRadius: 'var(--radius-panel-item, 11px)',
        background: isSelected ? 'var(--accent-tint-18)' : hovered && !isDisabled ? 'var(--surface-hover)' : 'transparent',
        color: isSelected ? 'var(--accent-text-strong)' : 'var(--text-secondary)',
        opacity: isDisabled ? 0.4 : 1,
        pointerEvents: isDisabled && held !== true ? 'none' : undefined,
        cursor: isDisabled ? 'default' : 'pointer',
        fontFamily: 'var(--font-family-ui)',
      }}
    >
      {icon}
      <span
        style={{
          fontSize: 'var(--font-size-dock-label, 11px)',
          fontWeight: isSelected ? 600 : 400,
          whiteSpace: 'nowrap',
        }}
      >
        {label}
      </span>
      {note !== undefined && (
        <span style={{ fontSize: 'var(--font-size-dock-chip, 9.5px)', color: 'var(--text-tertiary)', whiteSpace: 'nowrap' }}>{note}</span>
      )}
    </button>
  )
}

/** A first-party verb, as a dock item. `blocked` is why the held document
 *  blocks it, shown in place of its name. */
function VerbItem({ verb, selected, disabled, blocked, onRun }: { verb: DockVerb; selected: boolean; disabled: boolean; blocked: string | undefined; onRun: (id: string) => void }) {
  return (
    <DockItem
      id={verb.id}
      label={dockVerbLabel(verb)}
      icon={<VerbIcon verb={verb} />}
      title={blocked ?? dockVerbLabel(verb)}
      selected={selected}
      disabled={disabled || blocked !== undefined}
      held={blocked !== undefined}
      onRun={onRun}
    />
  )
}

/** An extra verb, as a dock item: named, with its note and its state. Only
 *  its own `enabled` greys it. */
function ExtraVerbItem({ item, held, onRun }: { item: ExtraItem; held: boolean; onRun: (id: string) => void }) {
  return (
    <DockItem
      id={item.id}
      label={item.label}
      icon={<ExtraIcon icon={item.icon} size={21} />}
      title={extraTip(item)}
      note={item.note}
      disabled={!item.enabled}
      held={held}
      onRun={onRun}
    />
  )
}

export interface ContextualDockProps {
  selectedIds: NodeRef[]
  /** How many guides and annotations the selection also holds. */
  others?: number
  onRun: (id: string) => void
  /** Fade the dock out (opacity 0 + click-through) while the camera is being
   * dragged (spec: "Hidden during pure camera navigation... reappears
   * on release"). Kept mounted so the fade can transition both ways. */
  hidden?: boolean
  /** The dock-verb id of the ACTUAL active tool (e.g. `'tool-arc'`), or
   * undefined/no-match if the active tool has no dock verb. Drives the one
   * accent-highlighted item  — replaces the old
   * "first verb always looks selected" behavior. */
  activeToolId?: string
  /** True when the cursor is hovering a live sketch's extrudable region AND
   * nothing is selected (throttled/edge-detected in Viewport.tsx via
   * `SketchHoverGate`). Only consulted when the derived context is 'empty'
   * — an explicit selection's dock always wins, so this is ignored entirely
   * the moment the selection yields anything else. Swaps the
   * empty-selection draw-tool row for the 'sketch' verb set (Push/Pull
   * primary) as a preview of what a click there would do. */
  hoveringSketchRegion?: boolean
  /** Selection-dependent applicability for the structural verbs (Group /
   * Make Component) and the booleans — derived in App.tsx from the same
   * `menuGates` memo the Object menu uses. Omitted (tests, storybook-style mounts) = ungated. */
  gates?: DockGates
  /** Extra verbs, drawn after the first-party ones and run through `onRun`. */
  extraVerbs?: ExtraItem[]
}

export function ContextualDock({
  selectedIds,
  others = 0,
  onRun,
  hidden = false,
  activeToolId,
  hoveringSketchRegion = false,
  gates,
  extraVerbs = [],
}: ContextualDockProps) {
  const busyReason = useBusyReason()
  const baseContext = deriveDockContext(selectedIds, others)
  // Hover only ever promotes 'empty' -> 'sketch' — any other context (an
  // actual selection, or null for guides or annotations alone) is left untouched.
  const hoverPreviewOnly = baseContext === 'empty' && hoveringSketchRegion
  const context = hoverPreviewOnly ? 'sketch' : baseContext
  if (context === null) return null

  const verbs = dockVerbsFor(context, gates)

  return (
    <div
      key={context}
      className="hew-dock"
      data-testid="contextual-dock"
      data-dock-context={context}
      data-hidden={hidden || undefined}
      style={{
        opacity: hidden ? 0 : 1,
        pointerEvents: hidden ? 'none' : undefined,
        position: 'absolute',
        bottom: '18px',
        left: '50%',
        transform: 'translateX(-50%)',
        display: 'flex',
        alignItems: 'stretch',
        gap: '3px',
        padding: '8px 10px',
        background: 'var(--surface-overlay)',
        border: '1px solid var(--border-strong)',
        borderRadius: 'var(--radius-dock, 15px)',
        boxShadow: 'var(--shadow-dock)',
        backdropFilter: 'blur(12px)',
      }}
    >
      {/* Context chip */}
      <div
        style={{
          display: 'flex',
          flexDirection: 'column',
          alignItems: 'center',
          justifyContent: 'center',
          gap: '4px',
          // Asymmetric padding: generous on the inline end (toward the verb
          // row), tight on the inline start. Written as logical sides so the
          // chip keeps the same shape when the dock mirrors.
          paddingBlock: 0,
          paddingInline: 'var(--space-3, 8px) var(--space-5, 11px)',
          borderInlineEnd: '1px solid var(--border-hairline)',
          marginInlineEnd: '3px',
        }}
      >
        <span
          aria-hidden="true"
          style={{ width: '9px', height: '9px', borderRadius: '2px', background: CHIP_COLOR[context] }}
        />
        <span
          style={{
            fontFamily: 'var(--font-family-mono)',
            fontSize: 'var(--font-size-dock-chip, 9.5px)',
            fontWeight: 600,
            color: 'var(--text-section)',
            whiteSpace: 'nowrap',
          }}
        >
          {dockChipLabel(context, gates?.presentedKind ?? (gates?.canUnlink === true ? (gates.linkedKind ?? 'object') : null))}
        </span>
      </div>

      {verbs.map((verb) => (
        <VerbItem
          key={verb.id}
          verb={verb}
          selected={verb.id === activeToolId}
          disabled={!isDockVerbEnabled(verb, hoverPreviewOnly)}
          blocked={busyBlocks(verb.id, busyReason !== undefined) ? busyReason : undefined}
          onRun={onRun}
        />
      ))}
      {extraVerbs.map((item) => (
        <ExtraVerbItem key={`extra:${item.id}`} item={item} held={busyReason !== undefined} onRun={onRun} />
      ))}
    </div>
  )
}
