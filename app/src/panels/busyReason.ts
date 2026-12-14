/**
 * The one sentence every disabled editing control gives while a plugin
 * command holds the document (ledger row `document_busy`). Controls that
 * would write the document read `useBusyReason()`: a string while the
 * document is held, `undefined` when it is free. The control is disabled
 * and shows the string as its tooltip, so nothing is refused after a click.
 */
import { createContext, useContext } from 'react'
import { i18n } from '@lingui/core'
import { msg } from '@lingui/core/macro'
import { useBusy } from '../api/busyState'

/** The reason as another window sent it. The desktop Library window holds no
 *  document, so its own busy state never fills: it provides what the document
 *  window told it. */
export const SentBusyReason = createContext<string | undefined>(undefined)

export function useBusyReason(): string | undefined {
  const sent = useContext(SentBusyReason)
  const busy = useBusy()
  if (sent !== undefined) return sent
  if (busy === null) return undefined
  const name = busy.label ?? busy.pluginName
  return name === null ? i18n._(msg`Waiting for a plugin to finish`) : i18n._(msg`Waiting for ${name} to finish`)
}
