// @vitest-environment jsdom
/**
 * Settings ▸ View on the full-window page (Windows, Linux, and the web):
 * each setting is shown from and written to the shared singleton.
 */
import { fireEvent, screen } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { goTo, renderPage } from './pageKit'
import {
  getZoomWheelStop, setZoomWheelStop, getSmoothCamera, setSmoothCamera,
  getShowToolHints, setShowToolHints, getShowToolPointer, setShowToolPointer,
  getMeasurementsPosition, setMeasurementsPosition,
  getRightButtonPan, setRightButtonPan,
  getAnimateViewChanges, setAnimateViewChanges,
  getTrackpadNavigation, setTrackpadNavigation,
} from '../view'

vi.mock('../../updater/updateIpc', () => ({
  updaterAvailable: async () => false,
  updateAutoGet: async () => ({ enabled: false, supported: false }),
  updateAutoSet: async (enabled: boolean) => ({ enabled, supported: false }),
}))

beforeEach(() => {
  localStorage.clear()
  setZoomWheelStop(2)
  setSmoothCamera(false)
  setAnimateViewChanges(true)
  setTrackpadNavigation(false)
  setRightButtonPan(false)
  setShowToolHints(true)
  setShowToolPointer(true)
  setMeasurementsPosition('top-right')
})

const TOGGLES = [
  { label: 'Coast after a drag', get: getSmoothCamera, initial: false, key: 'smoothCamera' },
  { label: 'Animate view changes', get: getAnimateViewChanges, initial: true, key: 'animateViewChanges' },
  { label: 'Pan with the right mouse button', get: getRightButtonPan, initial: false, key: 'rightButtonPan' },
  { label: 'Trackpad navigation', get: getTrackpadNavigation, initial: false, key: 'trackpadNavigation' },
  { label: 'Show tool hints', get: getShowToolHints, initial: true, key: 'showToolHints' },
  { label: 'Show tool pointer', get: getShowToolPointer, initial: true, key: 'showToolPointer' },
]

async function showView(): Promise<void> {
  renderPage()
  await screen.findByRole('button', { name: 'View' })
  goTo('view')
}

describe('SettingsPage: View', () => {
  for (const { label, get, initial, key } of TOGGLES) {
    it(`"${label}" shows the stored value and writes it`, async () => {
      await showView()
      const sw = await screen.findByRole('switch', { name: label })
      expect(sw).toHaveAttribute('aria-checked', String(initial))
      fireEvent.click(sw)
      expect(sw).toHaveAttribute('aria-checked', String(!initial))
      expect(get()).toBe(!initial)
      expect(localStorage.getItem(`hew.settings.${key}`)).toBe(String(!initial))
    })
  }

  it('the zoom wheel speed slider shows the stored stop and writes it', async () => {
    setZoomWheelStop(1)
    await showView()
    const slider = await screen.findByRole('slider', { name: 'Zoom wheel speed' })
    expect(slider).toHaveValue('1')
    fireEvent.change(slider, { target: { value: '4' } })
    expect(getZoomWheelStop()).toBe(4)
  })

  it('the Measurements box position shows the stored choice and writes it', async () => {
    await showView()
    expect(await screen.findByRole('radio', { name: 'Top right' })).toBeChecked()
    fireEvent.click(screen.getByRole('radio', { name: 'Bottom right' }))
    expect(getMeasurementsPosition()).toBe('bottom-right')
  })
})
