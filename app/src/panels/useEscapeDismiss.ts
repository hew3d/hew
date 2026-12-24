/**
 * useEscapeDismiss — the Escape listener every file-notice card uses
 * (SkpLossNotice, NewerDataBar, OpenNoticeBar), so one Escape clears every
 * card showing.
 *
 * The listener subscribes once per showing and calls the latest onDismiss
 * through a ref. A listener that re-subscribed whenever its parent passed a
 * new closure could be removed mid-dispatch: the browser commits the first
 * card's dismissal between listeners, the re-render swaps the next card's
 * listener, and the removed one never runs for this Escape. It only listens:
 * it never stops or prevents the event, so the tool and selection Escape
 * handlers still see it.
 */

import { useLayoutEffect, useRef } from 'react'
import { isComposingKey } from '../input/keyboard'

export function useEscapeDismiss(onDismiss: () => void, active = true): void {
  const dismissRef = useRef(onDismiss)
  useLayoutEffect(() => {
    dismissRef.current = onDismiss
  }, [onDismiss])
  // A layout effect, so Escape works as soon as the card is shown.
  useLayoutEffect(() => {
    if (!active) return
    const onKeyDown = (e: KeyboardEvent) => {
      if (isComposingKey(e)) return
      if (e.key === 'Escape') dismissRef.current()
    }
    document.addEventListener('keydown', onKeyDown)
    return () => document.removeEventListener('keydown', onKeyDown)
  }, [active])
}
