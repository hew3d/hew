// @vitest-environment jsdom
/** The 3D mouse settings: what is read back from storage, and how they
 *  shape the device's reports. */
import { beforeEach, describe, expect, it } from 'vitest'
import type { SixAxisMotion } from '../input/navigationDevice'
import {
  DEFAULT_SPACE_MOUSE_SETTINGS,
  MAX_SENSITIVITY,
  MIN_SENSITIVITY,
  canReadSpaceMouse,
  getSpaceMouseSettings,
  isDefaultSpaceMouseSettings,
  parseSpaceMouseSettings,
  setSpaceMouseSettings,
  shapeMotion,
  snapSensitivity,
  type SpaceMouseAxis,
  type SpaceMouseSettings,
} from './spaceMouse'
import {
  commandForButton,
  getSpaceMouseButtons,
  parseSpaceMouseButtons,
  setSpaceMouseButtons,
} from './spaceMouseButtons'

const DEFAULTS = DEFAULT_SPACE_MOUSE_SETTINGS

function withAxis(i: number, patch: Partial<SpaceMouseAxis>): SpaceMouseSettings {
  return { ...DEFAULTS, axes: DEFAULTS.axes.map((a, k) => (k === i ? { ...a, ...patch } : a)) }
}

beforeEach(() => {
  setSpaceMouseSettings(DEFAULTS)
  setSpaceMouseButtons([])
})

describe('parseSpaceMouseSettings', () => {
  it('reads back what was saved', () => {
    const s: SpaceMouseSettings = { ...withAxis(4, { enabled: false, reversed: true, sensitivity: 2.5 }), lockHorizon: false, showPivot: false }
    setSpaceMouseSettings(s)
    expect(parseSpaceMouseSettings(localStorage.getItem('hew.settings.spaceMouse'))).toEqual(s)
    expect(getSpaceMouseSettings()).toEqual(s)
  })

  it('has nothing to say about a value that is not settings', () => {
    for (const raw of [null, undefined, 'not json', '3', 7]) expect(parseSpaceMouseSettings(raw)).toBeUndefined()
  })

  it('takes the default for each missing or malformed field, and always six axes', () => {
    const s = parseSpaceMouseSettings({
      lockHorizon: 'yes',
      showCrosshair: false,
      axes: [{ reversed: true, sensitivity: Number.NaN }, null, { sensitivity: 99 }, { sensitivity: -1 }],
    })
    expect(s).toEqual({
      ...DEFAULTS,
      showCrosshair: false,
      axes: [
        { enabled: true, reversed: true, sensitivity: 1 },
        DEFAULTS.axes[1],
        { enabled: true, reversed: false, sensitivity: MAX_SENSITIVITY },
        { enabled: true, reversed: false, sensitivity: MIN_SENSITIVITY },
        DEFAULTS.axes[4],
        DEFAULTS.axes[5],
      ],
    })
  })

  it('keeps a sensitivity on its grid', () => {
    expect(snapSensitivity(0.30000000000000004)).toBe(0.3)
    expect(snapSensitivity(1.26)).toBe(1.3)
  })
})

describe('isDefaultSpaceMouseSettings', () => {
  it('sees any change', () => {
    expect(isDefaultSpaceMouseSettings(DEFAULTS)).toBe(true)
    expect(isDefaultSpaceMouseSettings({ ...DEFAULTS, showPivot: false })).toBe(false)
    expect(isDefaultSpaceMouseSettings(withAxis(5, { sensitivity: 1.1 }))).toBe(false)
  })
})

describe('shapeMotion', () => {
  const motion: SixAxisMotion = { t: [10, 20, 30], r: [40, 50, 60] }

  it('leaves the report alone at the defaults', () => {
    expect(shapeMotion(motion, DEFAULTS)).toEqual(motion)
  })

  it('turns off, reverses and scales one axis at a time', () => {
    expect(shapeMotion(motion, withAxis(1, { enabled: false }))).toEqual({ t: [10, 0, 30], r: [40, 50, 60] })
    expect(shapeMotion(motion, withAxis(3, { reversed: true }))).toEqual({ t: [10, 20, 30], r: [-40, 50, 60] })
    expect(shapeMotion(motion, withAxis(5, { reversed: true, sensitivity: 2 }))).toEqual({ t: [10, 20, 30], r: [40, 50, -120] })
  })
})

describe('the button bindings', () => {
  it('are kept sorted, one per button', () => {
    setSpaceMouseButtons([
      { button: 8, command: 'undo' },
      { button: 2, command: '' },
      { button: 8, command: 'redo' },
    ])
    expect(getSpaceMouseButtons()).toEqual([
      { button: 2, command: '' },
      { button: 8, command: 'undo' },
    ])
  })

  it('drop malformed entries', () => {
    expect(parseSpaceMouseButtons('[{"button":1,"command":"undo"},{"button":1.5,"command":"undo"},{"button":2},null]')).toEqual([
      { button: 1, command: 'undo' },
    ])
    expect(parseSpaceMouseButtons('{}')).toBeUndefined()
    expect(parseSpaceMouseButtons('not json')).toBeUndefined()
  })

  it('name no command for a button without one', () => {
    setSpaceMouseButtons([{ button: 1, command: 'undo' }, { button: 2, command: '' }])
    expect(commandForButton(1)).toBe('undo')
    expect(commandForButton(2)).toBeUndefined()
    expect(commandForButton(3)).toBeUndefined()
  })
})

it('a browser cannot read a 3D mouse', () => {
  expect(canReadSpaceMouse()).toBe(false)
})
