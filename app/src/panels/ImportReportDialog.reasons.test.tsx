/* oxlint-disable lingui/no-unlocalized-strings -- test fixtures */
import { render } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { ImportReportDialog } from './ImportReportDialog'
import type { ImportReport } from '../io/fileHost'

// The Parts-left-out list says why a mesh was skipped in plain words, chosen
// by the stable `code` the kernel report carries beside its own sentence
// (`SkippedMesh::code`, the typed error's variant name). The kernel's raw
// sentence is for the Report Bug detail and the log, not the list.

const health = {
  objects: 0, solids: 0, flat_sheets: 0, bent_sheets: 0, cappable: 0, holes: 0, mixed: 0, non_manifold: 0, seam_families: 0,
}

function reportSkipping(code: string | undefined, reason: string): ImportReport {
  return {
    objects_created: 0, lines_added: 0, watertight: 0, leaky: 0, health,
    skipped: [{ name: 'Gasket', reason, ...(code === undefined ? {} : { code }) }],
    textures_missing: [], warnings: [],
  } as ImportReport
}

function listText(report: ImportReport): string {
  render(<ImportReportDialog report={report} onClose={vi.fn()} />)
  const li = document.querySelector('li')
  expect(li).not.toBeNull()
  return li?.textContent ?? ''
}

const RAW_NON_MANIFOLD = 'directed edge 5 -> 3 is traversed by more than one face (non-manifold or inconsistent winding)'

describe('ImportReportDialog skip reasons in plain words', () => {
  it('a mesh whose faces do not close up says so', () => {
    const text = listText(reportSkipping('non_manifold_edge', RAW_NON_MANIFOLD))
    expect(text).toContain('Gasket')
    expect(text).toContain('Its faces don’t close up into a solid.')
    expect(text).not.toContain('directed edge')
    expect(text).not.toContain('non-manifold')
  })

  it('a split that ran out of work budget says the face is too complex', () => {
    const text = listText(reportSkipping('split_too_complex', 'face 0 is too complex to split into flat pieces'))
    expect(text).toContain('One of its faces is too complex to split into flat pieces.')
    expect(text).not.toContain('not planar')
  })

  it('a face that is truly not flat says "isn’t flat"', () => {
    const text = listText(reportSkipping('non_planar_face', 'face 0 is not planar'))
    expect(text).toContain('One of its faces isn’t flat.')
    expect(text).not.toContain('not planar')
  })

  it('an entry with no code (a guide, a sketch, an older report) keeps its own sentence', () => {
    const text = listText(reportSkipping(undefined, 'degenerate guide point (non-finite position)'))
    expect(text).toContain('degenerate guide point (non-finite position)')
  })
})
