/**
 * Shop Mode's two menus take generic extra rows: `extraRows`
 * (`{ id, label, note, icon, enabled, title }[]`) and `onRunExtra(id)`,
 * drawn after the menu's own rows. With rows added a menu can scroll in
 * either orientation.
 */

import { fireEvent, render, screen } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { DocumentMenu } from './DocumentMenu'
import { SettingsMenu } from './SettingsMenu'

const ICON = 'data:image/svg+xml;base64,PHN2Zy8+'
const item = (id: string, over: Record<string, unknown> = {}) => ({
  id,
  label: `Label ${id}`,
  note: `Note ${id}`,
  icon: null as string | null,
  enabled: true,
  title: null as string | null,
  ...over,
})
const rows = [item('r1', { icon: ICON }), item('r2', { enabled: false, title: 'Cannot now' })]

const docProps = {
  open: true,
  docName: 'A.hew' as string | null,
  orientation: 'portrait' as const,
  onClose: vi.fn(),
  onOpen: vi.fn(),
  onOpenScanner: vi.fn(),
  onOpenRecents: vi.fn(),
  onSaveCopy: vi.fn(),
  onPrint: vi.fn(),
  showViewInAr: false,
  arBusy: false,
  onViewInAr: vi.fn(),
  onUseFullEditor: vi.fn(),
}
const setProps = { open: true, orientation: 'portrait' as const, onClose: vi.fn(), onOpenUnitPicker: vi.fn() }

const follows = (a: Node, b: Node) => (a.compareDocumentPosition(b) & Node.DOCUMENT_POSITION_FOLLOWING) !== 0
const rowOf = (id: string) => screen.getByText(`Label ${id}`).closest('button')!

const menus = [
  {
    name: 'DocumentMenu',
    panel: 'shop-document-panel',
    draw: (extra: { extraRows?: ReturnType<typeof item>[]; onRunExtra?: (id: string) => void }, orientation: 'portrait' | 'landscape' = 'portrait') =>
      render(<DocumentMenu {...docProps} orientation={orientation} {...extra} />),
    last: () => screen.getByText('Use full editor'),
  },
  {
    name: 'SettingsMenu',
    panel: 'shop-settings-panel',
    draw: (extra: { extraRows?: ReturnType<typeof item>[]; onRunExtra?: (id: string) => void }, orientation: 'portrait' | 'landscape' = 'portrait') =>
      render(<SettingsMenu {...setProps} orientation={orientation} {...extra} />),
    last: () => screen.getByText('GESTURES'),
  },
]

describe.each(menus)('$name extra rows', ({ panel, draw, last }) => {
  it('draws them after its own rows, with note and icon', () => {
    draw({ extraRows: rows })
    expect(follows(last(), rowOf('r1'))).toBe(true)
    expect(follows(rowOf('r1'), rowOf('r2'))).toBe(true)
    expect(rowOf('r1')).toHaveTextContent('Note r1')
    expect(rowOf('r1').querySelector('img')).toHaveAttribute('src', ICON)
    expect(rowOf('r2').querySelector('svg, img')).not.toBeNull()
  })

  it('runs an enabled row; a disabled one is at half opacity, titled, and does nothing', () => {
    const onRunExtra = vi.fn()
    draw({ extraRows: rows, onRunExtra })
    expect(rowOf('r2')).toBeDisabled()
    expect(rowOf('r2').style.opacity).toBe('0.5')
    expect(rowOf('r2')).toHaveAttribute('title', 'Cannot now')
    fireEvent.click(rowOf('r2'))
    expect(onRunExtra).not.toHaveBeenCalled()
    fireEvent.click(rowOf('r1'))
    expect(onRunExtra.mock.calls).toEqual([['r1']])
  })

  it.each(['portrait', 'landscape'] as const)('can scroll in %s when it has extra rows', (orientation) => {
    draw({ extraRows: Array.from({ length: 30 }, (_, i) => item(`n${i}`)) }, orientation)
    const style = screen.getByTestId(panel).style
    expect(style.overflowY).toBe('auto')
    expect(style.maxHeight).not.toBe('')
  })

  it('is unchanged by an empty list', () => {
    const a = draw({})
    const html = a.container.innerHTML
    a.unmount()
    expect(draw({ extraRows: [] }).container.innerHTML).toBe(html)
  })

  it('shows hostile text as text', () => {
    const text = '<img src=x onerror=alert(1)>'
    const { container } = draw({ extraRows: [item('h', { label: text, note: `${text}n` })] })
    expect(screen.getByText(text)).toBeInTheDocument()
    expect(container.querySelector('img[src="x"]')).toBeNull()
  })
})
