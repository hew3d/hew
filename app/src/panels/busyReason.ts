/**
 * The one sentence every disabled editing control gives while a plugin
 * command holds the document (ledger row `document_busy`). Controls that
 * would write the document read `useBusyReason()`: a string while the
 * document is held, `undefined` when it is free. The control is disabled
 * and shows the string as its tooltip, so nothing is refused after a click.
 */
import { i18n } from '@lingui/core'
import { msg } from '@lingui/core/macro'
import { useBusy } from '../api/busyState'

export function useBusyReason(): string | undefined {
  const busy = useBusy()
  if (busy === null) return undefined
  return i18n._(msg`A plugin is working on the document. Editing is off until it finishes.`)
}
