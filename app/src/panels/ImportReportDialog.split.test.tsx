import { render } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { ImportReportDialog } from './ImportReportDialog'
import type { ImportReport } from '../io/fileHost'

const health = {
  objects: 1,
  solids: 1,
  flat_sheets: 0,
  bent_sheets: 0,
  cappable: 0,
  holes: 0,
  mixed: 0,
  non_manifold: 0,
  seam_families: 0,
}

const base: ImportReport = {
  objects_created: 1,
  lines_added: 0,
  watertight: 1,
  leaky: 0,
  health,
  skipped: [],
  textures_missing: [],
  warnings: [],
}

describe('ImportReportDialog split faces', () => {
  it('says how many faces were split', () => {
    const { container } = render(<ImportReportDialog report={{ ...base, faces_split: 7 }} onClose={vi.fn()} />)
    const el = container.ownerDocument.querySelector('[data-import-split]')
    expect(el).not.toBeNull()
    expect(el?.textContent).toContain('7')
  })

  it.each([0, undefined])('shows nothing for faces_split = %s', (n) => {
    render(<ImportReportDialog report={{ ...base, faces_split: n }} onClose={vi.fn()} />)
    expect(document.querySelector('[data-import-split]')).toBeNull()
  })
})
