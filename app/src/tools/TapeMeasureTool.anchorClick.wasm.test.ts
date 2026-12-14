/**
 * S37 r10 oracle (D1): a Tape click with the pointer ray OVER THE ANCHOR under
 * a held arrow lock.
 *
 * Decision (Guiding Light plus the standing rulings): Tape's blocked state is
 * the shared predicate (lockEndOn.ts), which excludes a ray over the anchor,
 * so that click is NOT shown red. A click at p0 measures a zero length, so it
 * is ignored without a toast: no guide (line or point), no history entry, no
 * toast, and the blocked cue stays off (nothing is refused, there is nothing to
 * explain). Whether the measurement then stays open or ends is left to the
 * implementation; this file does not assert it.
 *
 * Real kernel, real SnapService; the kernel answers the anchor itself for a
 * ray over p0 under the lock. Red before the fix: the answer is classed as
 * empty space and `_commitMeasure(p0, p0, false)` drops a stray point guide.
 */

import { beforeAll, describe, expect, it } from 'vitest'
import { TapeMeasureTool } from './TapeMeasureTool'
import { cueColors } from './FollowMeTool'
import {
  END_ON_REASON, TAPE_VIEWS, hasColor, initKernel, key, makeBox, makeRig, type V3,
} from './endOnScaleTape.kit'

beforeAll(initKernel)

describe.each(TAPE_VIEWS)('Tape Measure, a click on the anchor under a lock: $name', (view) => {
  function run(arrow: string) {
    const rig = makeRig(view.kind, view.camera())
    makeBox(rig.scene, 0, 0, 1, 1, 0.5)
    const guideCreated: number[] = []
    const tool = new TapeMeasureTool(
      rig.scene as never, rig.preview, () => { guideCreated.push(1) }, (m: string) => rig.toasts.push(m), () => {},
    )
    const hover = (w: V3): void => { const { snap, ray } = rig.resolveAt(tool, w); tool.onPointerMove(snap, ray) }
    const down = (w: V3): void => { const { snap, ray } = rig.resolveAt(tool, w); tool.onPointerDown(snap, ray) }
    hover(view.p0)
    down(view.p0)
    key(tool, arrow)
    return { rig, tool, guideCreated, hover, down }
  }

  it.each([['end-on lock', view.endOnKey], ['side lock', view.sideKey]] as const)(
    '%s: the click over the anchor creates no guide, no history entry, no toast, and shows no red',
    (_n, arrow) => {
      const r = run(arrow)
      r.hover(view.p0)
      r.hover(view.p0)
      expect(r.tool.blockedReason?.() ?? null).toBeNull() // the shared predicate excludes a ray over the anchor
      const depth = r.rig.scene.undo_depth()
      const hash = r.rig.scene.state_hash()
      r.down(view.p0)
      expect(r.rig.scene.guide_ids().length).toBe(0)
      expect(r.guideCreated).toHaveLength(0)
      expect(r.rig.scene.undo_depth()).toBe(depth)
      expect(r.rig.scene.state_hash()).toBe(hash)
      expect(r.rig.toasts).toEqual([])
      expect(r.tool.statusHint()).not.toContain(END_ON_REASON)
      expect(hasColor(r.rig.preview, cueColors().blocked)).toBe(false)
      r.rig.free()
    },
  )

  it('a click on the anchor without hovering it first does the same', () => {
    const r = run(view.endOnKey)
    const depth = r.rig.scene.undo_depth()
    r.down(view.p0)
    expect(r.rig.scene.guide_ids().length).toBe(0)
    expect(r.rig.scene.undo_depth()).toBe(depth)
    expect(r.rig.toasts).toEqual([])
    r.rig.free()
  })
})
