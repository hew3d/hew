/**
 * What a change of Library folder did not copy (web only): the items are
 * still in the old folder, and without this they would look deleted.
 */

import { Trans, useLingui } from '@lingui/react/macro'
import { Fragment, useEffect, useState } from 'react'
import { libraryStore, type NotCopied } from '../../io/libraryStore'

/** An item's file name as a person knows it. */
const itemLabel = (file: string): string => file.replace(/^.*\//, '').replace(/\.hew$/i, '')

export function LibraryNotCopied() {
  const { t } = useLingui()
  const [notCopied, setNotCopied] = useState<NotCopied | null>(null)
  const [busy, setBusy] = useState(false)
  // Why the last Try again left the notice as it was.
  const [retryNote, setRetryNote] = useState<string | null>(null)

  useEffect(() => {
    const store = libraryStore()
    if (!store.available() || store.notCopied === undefined) return
    let cancelled = false
    const refresh = (): void => {
      store.notCopied?.().then(
        (n) => {
          if (!cancelled) setNotCopied(n)
        },
        () => {},
      )
    }
    refresh()
    const unsubscribe = store.subscribe(refresh)
    return () => {
      cancelled = true
      unsubscribe()
    }
  }, [])

  if (notCopied === null) return null
  const groups = [notCopied, ...(notCopied.earlier ?? [])]

  async function retry(): Promise<void> {
    setBusy(true)
    setRetryNote(null)
    const before = JSON.stringify(notCopied)
    try {
      await libraryStore().retryCopy?.()
      const after = (await libraryStore().notCopied?.()) ?? null
      if (JSON.stringify(after) === before) setRetryNote(t`Nothing more could be copied.`)
    } catch (err) {
      // What is still not copied stays listed.
      setRetryNote(err instanceof Error ? err.message : String(err))
    } finally {
      setBusy(false)
    }
  }

  return (
    <div className="hwlib__action-error" role="alert" data-testid="library-not-copied">
      {groups.map(({ from: folder, names }, i) => {
        const from = folder ?? t`Browser storage`
        return (
          <Fragment key={i}>
            <div>
              {names === null
                ? t`Hew could not read “${from}”, so nothing was copied to the new folder. Your items are still there.`
                : t`These items were not copied to the new folder. They are still in “${from}”.`}
            </div>
            {names !== null && (
              <ul style={{ margin: '4px 0', maxHeight: '96px', overflowY: 'auto' }}>
                {names.map((n) => (
                  <li key={n}>{itemLabel(n)}</li>
                ))}
              </ul>
            )}
          </Fragment>
        )
      })}
      {retryNote !== null && <div role="status">{retryNote}</div>}
      <div style={{ display: 'flex', gap: '8px' }}>
        <button type="button" className="hwlib__btn-secondary" disabled={busy} onClick={() => void retry()}>
          <Trans>Try again</Trans>
        </button>
        <button type="button" className="hwlib__btn-secondary" onClick={() => void libraryStore().dismissNotCopied?.()}>
          <Trans>Dismiss</Trans>
        </button>
      </div>
    </div>
  )
}
