/* oxlint-disable lingui/no-unlocalized-strings -- test fixtures */
import { render } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'
import { ImportReportDialog } from './ImportReportDialog'
import type { ImportReport } from '../io/fileHost'

// The kernel's own sentence for a left-out part must never be hover-only
// (a tooltip does not exist on touch or for a keyboard). It lives in the
// report's existing Details disclosure, one line per left-out part: the part
// name, then the kernel's sentence. The disclosure is the same in the app and
// in Shop Mode (ShopApp renders this dialog with `opened`).
// Coverage note: jsdom does not toggle a <summary> on Enter/Space, so the
// keyboard test proves Tab reachability, native <summary> structure and that
// no handler prevents the default; a click (tap) test proves the toggle.

const health = {
  objects: 1, solids: 1, flat_sheets: 0, bent_sheets: 0, cappable: 0, holes: 0, mixed: 0, non_manifold: 0, seam_families: 0,
}

const RAW = 'directed edge 5 -> 3 is traversed by more than one face (non-manifold or inconsistent winding)'
const RAW_2 = 'face 4 is not planar'

function report(extra: Partial<ImportReport> = {}): ImportReport {
  return {
    objects_created: 1, lines_added: 0, watertight: 1, leaky: 0, health,
    skipped: [{ name: 'Gasket', reason: RAW, code: 'non_manifold_edge' }],
    textures_missing: [], warnings: [], ...extra,
  } as ImportReport
}

function detailsEl(): HTMLDetailsElement {
  const all = [...document.querySelectorAll('details')]
  expect(all.length, 'a <details> disclosure exists').toBeGreaterThan(0)
  return all[0] as HTMLDetailsElement
}

const MODES: Array<[string, boolean]> = [
  ['the app', false],
  ['Shop Mode (opened)', true],
]

describe.each(MODES)('left-out parts in the Details section, %s', (_label, opened) => {
  it('lists the kernel sentence under Details even with no warnings', () => {
    render(<ImportReportDialog report={report()} opened={opened} onClose={vi.fn()} />)
    const d = detailsEl()
    expect(d.querySelector('summary')).not.toBeNull()
    expect(d.open).toBe(false)
    const lines = [...d.querySelectorAll('li')].map((li) => li.textContent ?? '')
    const line = lines.find((l) => l.includes(RAW))
    expect(line, 'a Details line carries the raw sentence').toBeDefined()
    expect(line!.indexOf('Gasket')).toBeGreaterThanOrEqual(0)
    expect(line!.indexOf('Gasket')).toBeLessThan(line!.indexOf(RAW))
  })

  it('has one line per left-out part, with its own name and sentence', () => {
    const skipped = [
      { name: 'Gasket', reason: RAW, code: 'non_manifold_edge' },
      { name: 'Bracket', reason: RAW_2, code: 'non_planar_face' },
      { name: 'Guide 7', reason: 'degenerate guide point (non-finite position)' },
    ]
    render(<ImportReportDialog report={report({ skipped } as Partial<ImportReport>)} opened={opened} onClose={vi.fn()} />)
    const lines = [...detailsEl().querySelectorAll('li')].map((li) => li.textContent ?? '')
    for (const s of skipped) {
      const mine = lines.filter((l) => l.includes(s.name) && l.includes(s.reason))
      expect(mine, s.name).toHaveLength(1)
    }
  })

  it('keeps the importer warnings in the same section beside the parts', () => {
    render(
      <ImportReportDialog
        report={report({ warnings: ['skipped a damaged section'] })}
        opened={opened}
        onClose={vi.fn()}
      />,
    )
    const text = detailsEl().textContent ?? ''
    expect(text).toContain('skipped a damaged section')
    expect(text).toContain(RAW)
    expect(document.querySelectorAll('details')).toHaveLength(1)
  })

  it('shows no Details section when nothing was left out and there are no warnings', () => {
    render(<ImportReportDialog report={report({ skipped: [] })} opened={opened} onClose={vi.fn()} />)
    expect(document.querySelector('details')).toBeNull()
  })

  it('is reachable by Tab alone, and is a native summary that no handler stops from opening on Enter or Space', async () => {
    const user = userEvent.setup()
    render(<ImportReportDialog report={report()} opened={opened} onClose={vi.fn()} />)
    const d = detailsEl()
    const summary = d.querySelector('summary') as HTMLElement
    // Native disclosure: a <summary> that is the first child of its <details>
    // opens on Enter and Space in every browser. jsdom does not simulate that
    // toggle, so the activation itself is NOT exercised here; what is checked
    // is everything that could stop it.
    expect(summary.parentElement).toBe(d)
    expect(d.firstElementChild).toBe(summary)
    expect(summary.getAttribute('tabindex'), 'not removed from the Tab order').not.toBe('-1')
    // OK holds the initial focus; the summary comes earlier in the page, so
    // Shift+Tab finds it. Real key events, no .focus() call.
    let reached = false
    for (let i = 0; i < 6 && !reached; i++) {
      await user.tab({ shift: true })
      reached = document.activeElement === summary
    }
    for (let i = 0; i < 6 && !reached; i++) {
      await user.tab()
      reached = document.activeElement === summary
    }
    expect(reached, 'the Details summary takes focus by Tab').toBe(true)
    // No key handler (the dialog's included) may suppress the browser default.
    for (const key of ['Enter', ' ']) {
      for (const type of ['keydown', 'keyup']) {
        const ev = new KeyboardEvent(type, { key, bubbles: true, cancelable: true })
        summary.dispatchEvent(ev)
        expect(ev.defaultPrevented, `${type} ${JSON.stringify(key)} is left to the browser`).toBe(false)
      }
    }
  })

  it('opens on a tap (click on the summary)', async () => {
    const user = userEvent.setup()
    render(<ImportReportDialog report={report()} opened={opened} onClose={vi.fn()} />)
    const d = detailsEl()
    await user.click(d.querySelector('summary') as HTMLElement)
    expect(d.open).toBe(true)
  })

  it('does not depend on the tooltip: the sentence is element text, not only a title attribute', () => {
    render(<ImportReportDialog report={report()} opened={opened} onClose={vi.fn()} />)
    const holders = [...document.querySelectorAll('details *')].filter(
      (el) => el.children.length === 0 && (el.textContent ?? '').includes(RAW),
    )
    expect(holders.length).toBeGreaterThan(0)
  })
})
