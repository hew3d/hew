/** OK pressed while a newly picked font is still loading. */
import { act, render, screen, fireEvent, waitFor } from '@testing-library/react'
import { describe, expect, it, vi, beforeEach } from 'vitest'
import type { FontFaceEntry, FontProvider, FontProviderSet } from '../text/fontSources'
import type { LoadedFont } from '../text/fonts'

function entry(
  id: string,
  family: string,
  style: string,
  source: FontFaceEntry['source'],
  extra: Partial<FontFaceEntry> = {},
): FontFaceEntry {
  return { id, family, style, source, locator: {}, ...extra }
}

/** A stand-in `LoadedFont` whose `font` is just a marker object, not a real
 *  opentype.js `Font` — these tests exercise the DIALOG's wiring, never the
 *  actual font's contents, so satisfying the full `Font` interface would
 *  only add noise. Cast at the boundary rather than trying to structurally
 *  extend `LoadedFont` (its `font: Font` is a large real interface). */
function loadedFrom(e: FontFaceEntry): LoadedFont {
  return {
    id: e.id,
    label: e.style === 'Regular' ? e.family : `${e.family} ${e.style}`,
    source: e.source,
    font: { marker: e.id } as unknown as LoadedFont['font'],
  }
}

const slow = vi.hoisted(() => ({ release: null as null | (() => void) }))
const state = vi.hoisted(() => ({
  bundled: [] as FontFaceEntry[],
  systemKind: null as null | 'system-tauri' | 'system-web',
  systemEntries: [] as FontFaceEntry[],
  systemListImpl: null as null | (() => Promise<FontFaceEntry[]>),
  userEntries: [] as FontFaceEntry[],
  lastSelected: null as string | null,
  failNextUserLoad: false,
}))

vi.mock('../text/fontSources', async () => {
  const actual = await vi.importActual<typeof import('../text/fontSources')>('../text/fontSources')
  return {
    LocalFontPermissionDeniedError: actual.LocalFontPermissionDeniedError,
    resolveFontProviders: async (): Promise<FontProviderSet> => ({
      bundled: {
        kind: 'bundled',
        available: async () => true,
        list: async () => state.bundled,
        bytes: async () => new ArrayBuffer(0),
      },
      system:
        state.systemKind !== null
          ? ({
              kind: state.systemKind,
              available: async () => true,
              list: async () => (state.systemListImpl ? state.systemListImpl() : state.systemEntries),
              bytes: async () => new ArrayBuffer(0),
            } satisfies FontProvider)
          : null,
      user: {
        kind: 'user',
        available: async () => true,
        list: async () => state.userEntries,
        bytes: async () => new ArrayBuffer(0),
      },
    }),
    loadUserFontFile: async (file: File) => {
      if (state.failNextUserLoad) {
        state.failNextUserLoad = false
        throw new Error('not a font')
      }
      const fallback = file.name.replace(/\.(ttf|otf)$/i, '')
      const e = entry(`user-${state.userEntries.length}`, fallback, 'Regular', 'user')
      state.userEntries.push(e)
      return { entry: e, loaded: loadedFrom(e) }
    },
  }
})

vi.mock('../text/fonts', async () => {
  const actual = await vi.importActual<typeof import('../text/fonts')>('../text/fonts')
  return {
    ...actual,
    loadFontEntry: (e: FontFaceEntry) =>
      e.id === 'bundled-b' ? new Promise<LoadedFont>((resolve) => { slow.release = () => resolve(loadedFrom(e)) }) : Promise.resolve(loadedFrom(e)),
    lastSelectedFont: () => state.lastSelected,
    rememberSelectedFont: (id: string) => {
      state.lastSelected = id
    },
  }
})

vi.mock('../text/outlineValidation', () => ({
  validateGlyphOutlines: vi.fn(() => []),
}))

// FontFace isn't implemented in jsdom; previews are best-effort and
// swallow failures (see `registerPreviewFontFace`'s doc comment), so a
// minimal stub is enough for these tests to run without it throwing.
class StubFontFace {
  constructor(
    public family: string,
    public source: unknown,
  ) {}
  async load() {
    return this
  }
}
vi.stubGlobal('FontFace', StubFontFace)
if (!('fonts' in document)) {
  Object.defineProperty(document, 'fonts', { value: { add: () => {} }, configurable: true })
}

// vi.mock() above is hoisted before imports, so this must appear after it.
import { TextDialog } from './TextDialog'

async function waitForPickerReady() {
  await waitFor(() => expect(screen.getByText('Alpha')).toBeInTheDocument())
}

describe('TextDialog while the picked font is still loading', () => {
  it('does not place with the previously selected font', async () => {
    state.bundled = [entry('bundled-a', 'Alpha', 'Regular', 'bundled'), entry('bundled-b', 'Beta', 'Regular', 'bundled')]
    state.lastSelected = null
    const onPlace = vi.fn()
    render(<TextDialog onPlace={onPlace} onCancel={vi.fn()} />)
    await waitForPickerReady()
    const ok = screen.getByRole('button', { name: /^(OK|Place)/ })
    await waitFor(() => expect(ok).toBeEnabled())

    fireEvent.click(screen.getByRole('option', { name: 'Beta' }))
    fireEvent.click(ok)
    expect(onPlace).not.toHaveBeenCalled()

    await act(async () => slow.release!())
    fireEvent.click(ok)
    expect(onPlace).toHaveBeenCalledTimes(1)
    expect(onPlace.mock.calls[0][0].font.id).toBe('bundled-b')
  })
})
