import { useSyncExternalStore } from 'react'
import { loaderEnabled } from '.'
import { previewSwitches } from './switches'

/** Hears the switch set here or in another window. */
const subscribe = (onChange: () => void): (() => void) => {
  const stop = previewSwitches?.subscribe(onChange)
  return () => void stop?.()
}
const read = (): boolean => loaderEnabled('plugins')

/** Whether the Plugins switch is on, redrawing the caller when it changes.
 *  Always false in a production build. */
export function usePluginsSwitch(): boolean {
  return useSyncExternalStore(subscribe, read)
}
