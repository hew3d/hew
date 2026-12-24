// @vitest-environment jsdom
/* oxlint-disable lingui/no-unlocalized-strings -- test data. */
import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import { cleanup, render, screen } from '@testing-library/react'
import { activateLocale } from '../i18n/activate'
import { requiresPreview } from '../test/requiresPreview'
import { LastChecked, ListNotes, timeText } from './GetPlugins'
import { indexView } from './indexViewKit'

beforeEach((ctx) => requiresPreview(ctx, 'plugins'))
beforeEach(async () => {
  await activateLocale('de')
})
afterEach(async () => {
  cleanup()
  await activateLocale('en')
})

const AT = Date.UTC(2026, 11, 23, 14, 11, 30)

describe('Get plugins reads its times in the app language (T2)', () => {
  it('timeText formats the time in German', () => {
    expect(timeText(AT)).toBe(new Date(AT).toLocaleString('de'))
  })

  it('"Last checked" shows the time in German', () => {
    const { container } = render(<LastChecked at={AT} />)
    expect(container.querySelector('time')).toHaveTextContent(new Date(AT).toLocaleString('de'))
  })

  it('the stale notice shows the list\'s time in German', () => {
    render(<ListNotes view={indexView({ fetchedAt: AT, stale: true })} fetching={false} error={null} />)
    expect(screen.getByRole('status')).toHaveTextContent(new Date(AT).toLocaleString('de'))
  })
})
