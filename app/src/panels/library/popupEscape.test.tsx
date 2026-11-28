/**
 * The pop-ups over the Library take Escape in the capture phase so the dialog
 * underneath stays open. They must let go of the key in the same step that
 * takes them off the page: an Escape pressed right after one closes belongs to
 * the Library.
 */
import type { ReactElement } from 'react'
import { createRoot } from 'react-dom/client'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { SourcesBinding } from '../../library/sourcesDeps'
import { I18nTestProvider } from '../../test/i18nTestProvider'
import { SourceUpdateReview } from '../SourceUpdateReview'
import { AddSourceDialog } from './AddSourceDialog'
import { SourceConfirm } from './SourceConfirm'

const popups: Array<[string, () => ReactElement]> = [
  [
    'Add a source',
    () => (
      <AddSourceDialog
        binding={{} as SourcesBinding}
        catalogEnabled={false}
        onDone={vi.fn()}
        onClose={vi.fn()}
        onChanged={vi.fn()}
      />
    ),
  ],
  ['a source question', () => <SourceConfirm confirm={{ kind: 'remove_source', name: 'Shop', confirm: vi.fn(), cancel: vi.fn() }} />],
  [
    'Source updates',
    () => (
      <SourceUpdateReview
        review={{ items: [], results: {}, busy: false }}
        onUpdateSelected={vi.fn()}
        onDecide={vi.fn()}
        onClose={vi.fn()}
      />
    ),
  ],
]

const env = globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }
const nextTask = (): Promise<void> => new Promise((r) => setTimeout(r, 0))

describe('a closed Library pop-up', () => {
  let actEnvironment: boolean | undefined
  // Outside `act`, which would run every effect before the test could look:
  // React then commits and cleans up on its own schedule, as in the app.
  beforeEach(() => {
    actEnvironment = env.IS_REACT_ACT_ENVIRONMENT
    env.IS_REACT_ACT_ENVIRONMENT = false
  })
  afterEach(() => {
    env.IS_REACT_ACT_ENVIRONMENT = actEnvironment
  })

  it.each(popups)('%s leaves Escape alone as soon as it is off the page', async (_name, popup) => {
    const box = document.createElement('div')
    document.body.appendChild(box)
    const root = createRoot(box)
    const underneath = vi.fn()
    document.addEventListener('keydown', underneath)
    try {
      root.render(<I18nTestProvider>{popup()}</I18nTestProvider>)
      await vi.waitFor(() => expect(box.childElementCount).toBeGreaterThan(0))
      await nextTask()
      // While it is up, the pop-up keeps the key.
      fireKey()
      expect(underneath).not.toHaveBeenCalled()

      const gone = new Promise<void>((resolve) => {
        new MutationObserver((_records, observer) => {
          if (box.childElementCount > 0) return
          observer.disconnect()
          fireKey()
          resolve()
        }).observe(box, { childList: true })
      })
      root.render(null)
      await gone
      expect(underneath).toHaveBeenCalledTimes(1)
    } finally {
      document.removeEventListener('keydown', underneath)
      root.unmount()
      box.remove()
    }
  })
})

function fireKey(): void {
  document.body.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }))
}
