/**
 * Text direction hooks. The state and the pure helpers live in
 * `./directionCore` (React-free, so the embeddable viewer can import them);
 * this module re-exports them and adds the React bindings.
 */

import { useSyncExternalStore } from 'react'

import { textDirection, subscribe, type TextDirection } from './directionCore'

export * from './directionCore'

/** React binding for the current direction. Re-renders on a language switch. */
export function useTextDirection(): TextDirection {
  return useSyncExternalStore(subscribe, textDirection, textDirection)
}

/** True while the app is mirrored; the React reading of `isRtl()`. */
export function useIsRtl(): boolean {
  return useTextDirection() === 'rtl'
}
