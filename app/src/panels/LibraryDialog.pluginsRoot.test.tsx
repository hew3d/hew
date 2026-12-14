/* oxlint-disable lingui/no-unlocalized-strings -- test fixtures */
/**
 * The real `pluginsSide` loader root (LIBRARY-PLUGINS-SIDE.md D3, D5, 4.5):
 * absent in a production build, mounted by `LibraryDialog` in a preview one,
 * and marked so that `check-production-artifacts.mjs` can prove it was left
 * out. Only its frame hook is asserted, so this holds once the views replace
 * the placeholder.
 */
import { readFileSync } from 'node:fs'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { LibraryDialog } from './LibraryDialog'
import * as loaderRoots from '../preview/loaderRoots'
import { previewBuild } from '../preview/build'
import { requiresPreview } from '../test/requiresPreview'

vi.mock('../preview', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../preview')>()
  return { ...actual, loaderEnabled: (id: string) => id === 'plugins' || actual.loaderEnabled(id) }
})

const root = () => (loaderRoots as unknown as { pluginsSide?: { label: string; searchPlaceholder: string } | null }).pluginsSide
const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), '../../..')

describe('the pluginsSide loader root', () => {
  it('is null exactly in a production build', () => {
    expect(root()).not.toBeUndefined()
    expect(root() !== null).toBe(previewBuild)
  })

  it('carries the preview copy the frame shows', (ctx) => {
    requiresPreview(ctx, 'plugins')
    expect(root()).toMatchObject({ label: 'Plugins', searchPlaceholder: 'Search plugins…' })
  })

  it('has its marker listed for the plugins feature', () => {
    const { features } = JSON.parse(readFileSync(resolve(ROOT, 'preview-features.json'), 'utf8')) as {
      features: { id: string; loader?: { markers?: string[] } }[]
    }
    expect(features.find((f) => f.id === 'plugins')!.loader!.markers).toContain('data-plugins-side')
  })

  it('is what the Plugins segment mounts', async (ctx) => {
    requiresPreview(ctx, 'plugins')
    const noop = () => {}
    render(<LibraryDialog open onClose={noop} placements={{}} onInsert={noop} onOpenAsDocument={noop} onPaintWith={noop} onAddToPalette={noop} />)
    fireEvent.click(within(screen.getByTestId('library-side-switch')).getByRole('button', { name: 'Plugins' }))
    await waitFor(() => expect(document.querySelector('[data-plugins-side]')).not.toBeNull(), { timeout: 5000 })
  })
})
