/**
 * InferenceTooltip — the cursor-anchored snap-kind chip (
 * `07_inference_feedback.md`). Net new: nothing like this existed before
 * this milestone (`Viewport.tsx` rendered no DOM overlay at all).
 *
 * Positioned via `InferenceInfo`'s container-relative `screenX`/`screenY`
 * (from `Viewport.tsx`'s `onInferenceChange`, fired at the same point the
 * existing `onStatusChange` status-bar text is derived).
 */
import { i18n } from '@lingui/core'
import type { MessageDescriptor } from '@lingui/core'
import { msg } from '@lingui/core/macro'
import { useLingui } from '@lingui/react/macro'
import { useEffect, useState } from 'react'
import lockSvg from '@material-symbols/svg-400/outlined/lock.svg?raw'
import { inferenceAxisName, inferenceCssColor, planePipCssColor } from './inferenceColor'
import type { InferenceInfo } from './Viewport'
import { InlineIcon } from '../panels/InlineIcon'
import { getShowToolHints, subscribeShowToolHints } from '../settings/view'
import { useViewSetting } from '../settings/useViewSetting'

const KIND_LABEL: Record<string, MessageDescriptor> = {
  endpoint: msg`Endpoint`,
  center: msg({ context: 'snap point', comment: 'Snap tooltip: the center of a circle or arc', message: 'Center' }),
  quadrant: msg`Quadrant`,
  tangent: msg`Tangent`,
  midpoint: msg`Midpoint`,
  intersection: msg`Intersection`,
  'on-edge': msg`On Edge`,
  /** The line where a face of one object meets a face of another — no
   *  stored edge, since objects never merge, but a line a person sees. */
  'on-intersection-line': msg`On Intersection Line`,
  'on-face': msg`On Face`,
  'on-guide': msg`On Guide`,
  'on-axis': msg`On Axis`,
  ground: msg`Ground`,
  plane: msg`On Plane`,
  /** `DimensionTool`'s dimension-row alignment snap (`have-b`'s
   *  `findAlignmentSnap`) — a tool-local cue kind, never emitted by
   *  SnapService itself (see `DimensionTool.lastSnap`'s doc). */
  aligned: msg`Aligned`,
  /** `LineTool`'s from-point closing inference (module doc,
   *  `_findFromPointCandidate`) — another tool-local cue kind, same
   *  `lastSnap` opt-in as `aligned` above, never emitted by SnapService. */
  'from-point': msg`From Point`,
  /** Along the reference edge a gesture caught (`referenceEdge.ts`). */
  parallel: msg`Parallel to Edge`,
  /** Square to the reference edge, in the drawing plane. */
  perpendicular: msg`Perpendicular to Edge`,
}

/** The human-readable label for a snap `kind` (`'on-edge'` → `'On Edge'`,
 *  an unrecognized kind passed through verbatim) — exported so other
 *  DOM-owning callers that want the SAME vocabulary without the full
 *  positioned chip (the Tape Measure loupe overlay, `Viewport.tsx`'s own
 *  imperative DOM, round-3 playtest finding 4) don't invent a second
 *  kind→label map to drift out of sync with this one. */
export function inferenceKindLabel(kind: string): string {
  const label = KIND_LABEL[kind]
  return label === undefined ? kind : i18n._(label)
}

/** The drawing plane's word on the chip (view-die design §4), appended
 *  after the snap's own text: the plane's axis color, or "face plane" for a
 *  custom plane. */
const PLANE_WORD: Record<'red' | 'green' | 'blue' | 'custom', MessageDescriptor> = {
  red: msg({ comment: 'Snap tooltip suffix naming the drawing plane by its axis color, as in "Endpoint · red"', message: '· red' }),
  green: msg({ comment: 'Snap tooltip suffix naming the drawing plane by its axis color, as in "Endpoint · green"', message: '· green' }),
  blue: msg({ comment: 'Snap tooltip suffix naming the drawing plane by its axis color, as in "Endpoint · blue"', message: '· blue' }),
  custom: msg({ comment: 'Snap tooltip suffix for a drawing plane that lies along no axis (a tilted face\'s plane), as in "Endpoint · face plane"', message: '· face plane' }),
}

/** How long the same object must sit under the cursor before the tip's
 *  second line (what it is, and what it is in) appears. */
export const HOVER_DETAIL_DWELL_MS = 400

/**
 * `detail` is the app-resolved second line for the hit object in
 * `info.object`/`info.instance` (docs/design/selection-path.md, "The hover
 * line"). It appears only after the same subject has stayed under the cursor
 * for `HOVER_DETAIL_DWELL_MS`; moving onto another object, or off geometry,
 * restarts the dwell. The first line is never delayed.
 */
export function InferenceTooltip({ info, detail = null }: { info: InferenceInfo | null; detail?: string | null }) {
  // The thing under the cursor: an object (and the instance carrying it), or
  // an instance alone when a line drawn inside a component is under it.
  const subject = info !== null && (info.object !== undefined || info.instance !== undefined)
    ? `${info.object ?? ''}/${info.instance ?? ''}`
    : null
  const { t } = useLingui()
  const [settled, setSettled] = useState<string | null>(null)
  const showHints = useViewSetting(getShowToolHints, subscribeShowToolHints)
  useEffect(() => {
    setSettled(null)
    if (subject === null) return
    const timer = setTimeout(() => setSettled(subject), HOVER_DETAIL_DWELL_MS)
    return () => clearTimeout(timer)
  }, [subject])

  if (info === null || !showHints) return null

  const label = inferenceKindLabel(info.kind)
  const axisName = inferenceAxisName(info)
  const chipColor = inferenceCssColor(info)
  const showDetail = detail !== null && subject !== null && settled === subject

  return (
    <div
      data-testid="inference-tip"
      style={{
        position: 'absolute',
        left: `${info.screenX + 16}px`,
        top: `${info.screenY + 16}px`,
        pointerEvents: 'none',
        display: 'flex',
        flexDirection: 'column',
        alignItems: 'flex-start',
        gap: '1px',
        padding: '4px 8px',
        background: 'var(--surface-overlay)',
        border: `1px solid ${chipColor}`,
        borderRadius: '7px',
        fontFamily: 'var(--font-family-ui)',
        fontSize: '12px',
        color: 'var(--text-primary)',
        whiteSpace: 'nowrap',
        zIndex: 20,
      }}
    >
      {info.bare !== true && (
      <div style={{ display: 'flex', alignItems: 'center', gap: '5px' }}>
        <span>{label}</span>
        {/* The point named above is a REFERENCE the gesture takes its x/y from,
            not where the geometry lands: a shape has to be planar on the plane
            it is drawn on, so a snap sitting above that plane has its height
            dropped. Saying so is the difference between an alignment aid and a
            chip claiming a snap the commit did not honour. */}
        {info.projected === true && (
          <span style={{ color: 'var(--text-secondary)' }}>{t({ comment: 'Snap tooltip suffix: the snap point sits above the drawing plane, so its height is dropped', message: 'projected' })}</span>
        )}
        {axisName !== null && info.kind !== 'on-axis' && (
          <span style={{ color: `var(--axis-${axisName})` }}>{t({ comment: 'Snap tooltip; the placeholder is the axis letter x, y, or z', message: `on ${axisName} axis` })}</span>
        )}
        {/* The drawing plane, tinted, with a padlock when a lock or a Shift
            pin holds it (view-die design §4). */}
        {info.plane !== undefined && (
          <span
            data-testid="inference-tip-plane"
            style={{ color: planePipCssColor(info.plane.pip), display: 'inline-flex', alignItems: 'center', gap: '3px' }}
          >
            {i18n._(PLANE_WORD[info.plane.pip])}
            {(info.plane.hold === 'locked' || info.plane.hold === 'pinned') && (
              <span data-testid="inference-tip-padlock" style={{ display: 'inline-flex' }}>
                <InlineIcon svg={lockSvg} size={12} />
              </span>
            )}
          </span>
        )}
      </div>
      )}
      {showDetail && (
        <div data-testid="inference-tip-detail" style={{ color: 'var(--text-secondary)' }}>
          {detail}
        </div>
      )}
      {/* The tool's own guidance for a face it cannot act on
          (`InferenceInfo.hint`): shown at once, never behind the dwell —
          the whole point is to say "double-click it to edit the component"
          BEFORE the click is refused. Accent-colored so it reads as
          guidance, not as another snap label. */}
      {info.hint !== undefined && (
        <div data-testid="inference-tip-hint" style={{ color: 'var(--accent-text-on-tint)', fontWeight: 600, whiteSpace: 'pre-line' }}>
          {info.hint}
        </div>
      )}
    </div>
  )
}
