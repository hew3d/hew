/**
 * The notice a plugin command shows (docs/agents/PLUGINS.md "Compounds"): a
 * non-modal strip at the top center naming who is working, with Cancel, up
 * for as long as the command holds the document. While it is up, the input
 * layer ignores the person's gestures, so the strip is the explanation for
 * that; `pulseBusy()` makes it flash to answer a blocked attempt.
 */

import { useEffect, useState, useSyncExternalStore } from 'react'
import { Trans, useLingui } from '@lingui/react/macro'
import { dismissAnnouncedBusy, getAnnouncedBusy, getBusyPulse, subscribeAnnouncedBusy, subscribeBusyPulse, useBusy } from '../api/busyState'
import { useSheetZ } from './sheetZ'

export function BusyNotice() {
  const busy = useBusy()
  const announced = useSyncExternalStore(subscribeAnnouncedBusy, getAnnouncedBusy, getAnnouncedBusy)
  useEffect(() => dismissAnnouncedBusy, [])
  if (busy !== null) return <Notice name={busy.label ?? busy.pluginName} cancel={busy.cancel} />
  // A hold with no command of this window's to name or cancel.
  return announced ? <Notice name={null} /> : null
}

/** The strip itself: one layer above the plugin sheets wherever they are
 *  drawn (over the full-window Settings page too), so a command that is
 *  asking the person something can always be cancelled. It looks for that
 *  page only while the strip is up. */
function Notice({ name, cancel }: { name: string | null; cancel?(): void }) {
  const { t } = useLingui()
  const zIndex = useSheetZ() + 1
  // Pulses from before this notice appeared are not its own.
  const [before] = useState(getBusyPulse)
  const pulses = useSyncExternalStore(subscribeBusyPulse, getBusyPulse, getBusyPulse) - before
  return (
    <div
      role="status"
      data-testid="busy-notice"
      data-pulse={pulses}
      className={pulses > 0 ? `busy-notice-pulse busy-notice-pulse-${pulses % 2 === 0 ? 'b' : 'a'}` : undefined}
      style={{
        position: 'absolute',
        top: '12px',
        left: '50%',
        transform: 'translateX(-50%)',
        display: 'flex',
        alignItems: 'center',
        gap: '12px',
        paddingBlock: '8px',
        paddingInlineStart: '16px',
        paddingInlineEnd: '12px',
        background: 'var(--surface-overlay)',
        color: 'var(--text-primary)',
        border: '1px solid var(--border-strong)',
        borderRadius: '4px',
        boxShadow: '0 2px 8px rgba(0,0,0,0.4)',
        fontSize: '13px',
        zIndex,
      }}
    >
      <span>{name === null ? t`A plugin is working…` : t`${name} is working…`}</span>
      {cancel !== undefined && (
        <button type="button" onClick={() => cancel()}>
          <Trans>Cancel</Trans>
        </button>
      )}
    </div>
  )
}
