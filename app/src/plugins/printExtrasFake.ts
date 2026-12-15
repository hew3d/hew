/* oxlint-disable lingui/no-unlocalized-strings -- test support */
/**
 * A hand-driven stand-in for `PluginPrintStore` (M5-PLAN D29) for the dialog
 * and sheet tests: the view is whatever the test sets, and every call the
 * controller makes is recorded. Types only from the store module.
 */
import { vi } from 'vitest'
import type { PluginPage, PluginPrintStore, PluginPrintView } from './printStore'
import type { PrintRow } from '../print/extraRows'

export function extraRow(over: Partial<PrintRow> = {}): PrintRow {
  return { key: 'com.example.labels/sheet', text: 'Labels (Part Labels)', checked: true, disabled: false, title: null, status: '2 pages', spinner: false, note: null, fields: [], ...over }
}

/** A plugin page with one text item (a tag to find it by in the preview). */
export function extraPage(tag: string, area: 'drawing' | 'paper' = 'drawing', images: string[] = [], rgb: Uint8Array[] = []): PluginPage {
  return { area, items: [{ kind: 'text', x: 30, y: 40, sizeMm: 4, text: tag, gray: 0, align: 'left', role: 'plugin' }], images, rgb }
}

export function emptyView(over: Partial<PluginPrintView> = {}): PluginPrintView {
  return { rows: [], pages: [], blocking: null, drawingPagesBox: 'hidden', cutListBox: 'saved', orientation: null, ...over }
}

export interface FakeExtras {
  store: PluginPrintStore
  set(next: Partial<PluginPrintView>): void
  configure: ReturnType<typeof vi.fn>
  setChecked: ReturnType<typeof vi.fn>
  setOption: ReturnType<typeof vi.fn>
  setDrawingPages: ReturnType<typeof vi.fn>
  setCutListPage: ReturnType<typeof vi.fn>
}

export function fakeExtras(initial: Partial<PluginPrintView> = {}): FakeExtras {
  let view = emptyView(initial)
  const subs = new Set<() => void>()
  const configure = vi.fn()
  const setChecked = vi.fn()
  const setOption = vi.fn()
  const setDrawingPages = vi.fn()
  const setCutListPage = vi.fn()
  const store: PluginPrintStore = {
    subscribe: (fn) => {
      subs.add(fn)
      return () => subs.delete(fn)
    },
    snapshot: () => view,
    configure,
    setChecked,
    setOption,
    setDrawingPages,
    setCutListPage,
  }
  return {
    store,
    set(next) {
      view = { ...view, ...next }
      for (const fn of [...subs]) fn()
    },
    configure,
    setChecked,
    setOption,
    setDrawingPages,
    setCutListPage,
  }
}
