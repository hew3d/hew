/**
 * The words-free shapes the print dialogs draw extra page rows from
 * (docs/design/plugins/impl/M5-PLAN.md D29). Shared components import these
 * and nothing of plugins; the store that fills them lives under
 * `app/src/plugins/`.
 */
import type { FurnitureItem } from './furniture'

export type OptionKind = 'check' | 'text' | 'number' | 'length' | 'select'

export interface PrintField {
  id: string
  kind: OptionKind
  label: string
  value: boolean | string | number
  /** The range in force now, which another field's choice may narrow. */
  min?: number
  max?: number
  step?: number
  choices?: { value: string; label: string }[]
}

export interface PrintRow {
  key: string
  text: string
  checked: boolean
  disabled: boolean
  title: string | null
  status: string
  spinner: boolean
  /** Why this row's pages do not print the way its set asks, or null. */
  note: string | null
  fields: PrintField[]
}

/** One extra page: its furniture, the object URLs of its images and the PNG bytes they came from. */
export interface ExtraPage {
  area: 'drawing' | 'paper'
  items: FurnitureItem[]
  /** Object URLs, indexed as `image` items index them. */
  images: string[]
  /** The PNG bytes behind `images` (what the PDF embeds). */
  rgb: Uint8Array[]
}

export interface ExtraPagesView {
  /** Every row, in order. */
  rows: PrintRow[]
  /** Pages of the sets that are ready, in order. */
  pages: ExtraPage[]
  /** The reason Print and Save PDF wait, or null. */
  blocking: string | null
  drawingPagesBox: 'hidden' | 'on' | 'off'
  /** 'saved' while no whole-paper set is live; else the per-job choice. */
  cutListBox: 'saved' | 'on' | 'off'
  /** The orientation a checked set imposes on the whole job, and that set's
   *  row text; null when the person's preference applies. */
  orientation: { value: 'portrait' | 'landscape'; by: string } | null
}

export interface RectMm {
  x: number
  y: number
  w: number
  h: number
}

/** What the print controller needs from whatever supplies extra pages. */
export interface ExtraPagesStore {
  subscribe(fn: () => void): () => void
  snapshot(): ExtraPagesView
  configure(input: { open: boolean; paper: { w: number; h: number }; drawing: RectMm; titleBlock: boolean }): void
  setChecked(key: string, on: boolean): void
  setOption(key: string, field: string, value: boolean | string | number): void
  setDrawingPages(on: boolean): void
  setCutListPage(on: boolean): void
  /** Keeps the object URLs of the pages handed out so far alive until the
   *  returned release is called (a Print in progress uses them). */
  hold?(): () => void
}
