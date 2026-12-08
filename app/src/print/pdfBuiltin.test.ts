/**
 * Oracle for work package F4: `builtin` from the furniture role (decision 9
 * and the F4 row of section 6, docs/design/pdf-fonts.md). The HEW brand mark
 * (role 'title-brand') stays in Helvetica in embedded mode.
 *
 * Contract: `furnitureToPdfItems` in `app/src/print/pdf.ts` sets
 * `builtin: true` on the PdfItem text for a furniture text whose role is
 * 'title-brand', and leaves `builtin` absent or false for every other role.
 * The `PdfItem` text variant gains `builtin?: boolean`. Mask items are the
 * wasm JSON shape of assemblePdf.test.ts.
 */
import { describe, expect, it, vi } from 'vitest'

vi.mock('../wasm/pkg/wasm_api.js', () => ({ build_pdf: vi.fn(), pdf_text_plan: vi.fn() }))

import type { FurnitureItem, FurnitureRole } from './furniture'
import { furnitureToPdfItems } from './pdf'

function t(role: FurnitureRole, text = 'x'): FurnitureItem {
  return { kind: 'text', x: 1, y: 2, sizeMm: 3, text, gray: 0, align: 'left', role }
}

describe('furnitureToPdfItems builtin flag', () => {
  it('marks the brand mark builtin', () => {
    const [it] = furnitureToPdfItems([t('title-brand', 'HEW')])
    expect(it).toMatchObject({ kind: 'text', text: 'HEW', builtin: true })
  })
  it('does not mark any other role', () => {
    const roles: FurnitureRole[] = ['title-doc', 'title-view', 'title-scale', 'trim-caption', 'neighbor-label']
    for (const role of roles) {
      const [it] = furnitureToPdfItems([t(role)])
      expect((it as { builtin?: boolean }).builtin === true).toBe(false)
    }
  })
})
