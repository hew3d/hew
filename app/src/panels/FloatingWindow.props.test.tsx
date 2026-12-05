/**
 * FloatingWindow's generic optional props: an icon and a subtitle in the
 * title strip, an accent border, a compact strip for a narrow window, its own
 * minimum and first-open size, an edge-to-edge body, a notice laid over the
 * body (which makes the body inert), stacking, one-shot move and resize
 * requests, and a report of each settled rect. A window that passes none of
 * them behaves as `FloatingWindow.test.tsx` says.
 */
import { readFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { fireEvent, render, screen } from '@testing-library/react'
import type { ComponentProps } from 'react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { FloatingWindow } from './FloatingWindow'

const BOX = { width: 1000, height: 700 }
const KEY = 'hew.test.floatingWindow.props'

beforeEach(() => {
  vi.spyOn(HTMLElement.prototype, 'clientWidth', 'get').mockReturnValue(BOX.width)
  vi.spyOn(HTMLElement.prototype, 'clientHeight', 'get').mockReturnValue(BOX.height)
  localStorage.clear()
})
afterEach(() => vi.restoreAllMocks())

type Props = Partial<ComponentProps<typeof FloatingWindow>>

const ui = (props: Props = {}) => (
  <div>
    <FloatingWindow title="Things" storageKey={KEY} onClose={() => {}} {...props}>
      <button type="button">Inside</button>
    </FloatingWindow>
  </div>
)
const win = (): HTMLElement => screen.getByRole('dialog', { name: /Things/ })
const titleBar = (): HTMLElement => win().querySelector('[data-floating-window-title]') as HTMLElement
const grip = (): HTMLElement => win().querySelector('[data-floating-window-grip]') as HTMLElement
const body = (): HTMLElement => screen.getByText('Inside').parentElement as HTMLElement
const place = (): { x: number; y: number; w: number; h: number } => ({
  x: parseFloat(win().style.left),
  y: parseFloat(win().style.top),
  w: parseFloat(win().style.width),
  h: parseFloat(win().style.height),
})
const stored = (): unknown => JSON.parse(localStorage.getItem(KEY) ?? 'null')
const dragGripBy = (dx: number, dy: number): void => {
  fireEvent.pointerDown(grip(), { clientX: 500, clientY: 500, pointerId: 1 })
  fireEvent.pointerMove(grip(), { clientX: 500 + dx, clientY: 500 + dy, pointerId: 1 })
  fireEvent.pointerUp(grip(), { pointerId: 1 })
}

describe('FloatingWindow: the title strip', () => {
  it('draws an icon before the title and a subtitle after it', () => {
    render(ui({ titleIcon: <img alt="" data-testid="icon" src="data:image/png;base64,AA==" />, subtitle: 'Parts' }))
    const icon = screen.getByTestId('icon')
    const heading = screen.getByRole('heading', { name: /Things/ })
    const sub = screen.getByText('Parts')
    for (const el of [icon, heading, sub]) expect(titleBar()).toContainElement(el)
    expect(icon.compareDocumentPosition(heading) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()
    expect(heading.compareDocumentPosition(sub) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()
    // The subtitle is part of what the window is called.
    expect(screen.getByRole('dialog', { name: /Things.*Parts/ })).toBeInTheDocument()
  })

  it('an accent border uses the accent token; a plain window does not', () => {
    const plain = render(ui())
    expect(win().getAttribute('style')).not.toContain('--accent')
    plain.unmount()
    render(ui({ accent: true }))
    expect(win().style.cssText).toMatch(/border[^;]*var\(--accent/)
  })

  it('goes compact under compactBelow: no subtitle, the title and the close button stay', () => {
    render(ui({ subtitle: 'Parts', compactBelow: 160, minSize: { width: 48, height: 48 } }))
    expect(win()).not.toHaveAttribute('data-compact')
    dragGripBy(-240, 0) // 340 -> 100
    expect(place().w).toBe(100)
    expect(win()).toHaveAttribute('data-compact')
    expect(screen.queryByText('Parts')).toBeNull()
    expect(screen.getByRole('heading', { name: /Things/ })).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Close' })).toBeInTheDocument()
    dragGripBy(60, 0) // 160 is not under 160
    expect(place().w).toBe(160)
    expect(win()).not.toHaveAttribute('data-compact')
    expect(screen.getByText('Parts')).toBeInTheDocument()
  })
})

describe('FloatingWindow: sizes', () => {
  it('minSize is the floor for the grip and for a remembered rect', () => {
    localStorage.setItem(KEY, JSON.stringify({ x: 10, y: 10, width: 5, height: 5 }))
    render(ui({ minSize: { width: 48, height: 48 } }))
    expect(place()).toMatchObject({ w: 48, h: 48 })
    dragGripBy(52, 72)
    expect(place()).toMatchObject({ w: 100, h: 120 })
    dragGripBy(-500, -500)
    expect(place()).toMatchObject({ w: 48, h: 48 })
  })

  it('a minSize above the usual one holds too', () => {
    render(ui({ minSize: { width: 500, height: 300 } }))
    expect(place().w).toBe(500)
    dragGripBy(-400, -900)
    expect(place()).toMatchObject({ w: 500, h: 300 })
  })

  it('defaultSize sizes a first opening, inside the container', () => {
    render(ui({ defaultSize: { width: 420, height: 240 } }))
    expect(place()).toMatchObject({ w: 420, h: 240 })
    expect(place().x + place().w).toBeLessThanOrEqual(BOX.width)
  })

  it('a remembered rect wins over defaultSize', () => {
    localStorage.setItem(KEY, JSON.stringify({ x: 20, y: 30, width: 300, height: 250 }))
    render(ui({ defaultSize: { width: 420, height: 240 } }))
    expect(place()).toEqual({ x: 20, y: 30, w: 300, h: 250 })
  })

  it('reports each settled rect once: at the end of a move and of a resize, not during', () => {
    const onRectSettled = vi.fn()
    render(ui({ onRectSettled }))
    onRectSettled.mockClear()
    fireEvent.pointerDown(titleBar(), { clientX: 700, clientY: 60, pointerId: 1 })
    fireEvent.pointerMove(titleBar(), { clientX: 600, clientY: 100, pointerId: 1 })
    expect(onRectSettled).not.toHaveBeenCalled()
    fireEvent.pointerUp(titleBar(), { pointerId: 1 })
    expect(onRectSettled.mock.calls).toEqual([[{ x: 548, y: 94, width: 340, height: 560 }]])
  })
})

describe('FloatingWindow: move and resize requests', () => {
  const small = { defaultSize: { width: 340, height: 300 } }

  it('applies a size and a position, clamped, and remembers them', () => {
    const view = render(ui(small))
    view.rerender(ui({ ...small, placeRequest: { nonce: 1, size: { width: 400, height: 320 }, position: { x: 30, y: 40 } } }))
    expect(place()).toEqual({ x: 30, y: 40, w: 400, h: 320 })
    expect(stored()).toEqual({ x: 30, y: 40, width: 400, height: 320 })
    view.rerender(ui({ ...small, placeRequest: { nonce: 2, size: { width: 5000, height: 10 }, position: { x: -90, y: 9000 } } }))
    expect(place()).toEqual({ x: 0, y: 500, w: 984, h: 200 })
  })

  it("'center' centers the window in the container", () => {
    const view = render(ui(small))
    view.rerender(ui({ ...small, placeRequest: { nonce: 1, position: 'center' } }))
    expect(place()).toEqual({ x: 330, y: 200, w: 340, h: 300 })
  })

  it('a request is applied once: the same nonce does not undo a later drag', () => {
    const placeRequest = { nonce: 1, position: { x: 30, y: 40 } }
    const view = render(ui(small))
    view.rerender(ui({ ...small, placeRequest }))
    fireEvent.pointerDown(titleBar(), { clientX: 100, clientY: 100, pointerId: 1 })
    fireEvent.pointerMove(titleBar(), { clientX: 200, clientY: 150, pointerId: 1 })
    fireEvent.pointerUp(titleBar(), { pointerId: 1 })
    view.rerender(ui({ ...small, placeRequest: { ...placeRequest } }))
    expect(place()).toMatchObject({ x: 130, y: 90 })
  })
})

describe('FloatingWindow: body and overlay', () => {
  it('the body is padded and scrolls by default; bodyFlush does neither', () => {
    const view = render(ui())
    expect(body().style.overflow).toBe('auto')
    view.unmount()
    render(ui({ bodyFlush: true }))
    expect(body().style.overflow).toBe('hidden')
    expect(['', '0', '0px']).toContain(body().style.padding)
  })

  it('an overlay sits over the body, makes the body inert, and leaves the strip live', () => {
    const onClose = vi.fn()
    const view = render(ui({ onClose }))
    const inside = screen.getByText('Inside')
    expect(inside.closest('[inert]')).toBeNull()
    view.rerender(ui({ onClose, overlay: <button type="button">Again</button> }))
    // The same node: the body is not remounted under the overlay.
    expect(screen.getByText('Inside')).toBe(inside)
    expect(inside.closest('[inert]')).not.toBeNull()
    expect(screen.getByRole('button', { name: 'Again' }).closest('[inert]')).toBeNull()
    expect(titleBar().closest('[inert]')).toBeNull()
    expect(titleBar()).not.toContainElement(screen.getByRole('button', { name: 'Again' }))
    fireEvent.click(screen.getByRole('button', { name: 'Close' }))
    expect(onClose).toHaveBeenCalledTimes(1)
    view.rerender(ui({ onClose }))
    expect(screen.getByText('Inside')).toBe(inside)
    expect(inside.closest('[inert]')).toBeNull()
  })
})

describe('FloatingWindow: stacking', () => {
  it('stacks at 60 unless told otherwise', () => {
    const view = render(ui())
    expect(win().style.zIndex).toBe('60')
    view.rerender(ui({ zIndex: 73 }))
    expect(win().style.zIndex).toBe('73')
  })

  it('a pointer pressed anywhere in the window asks to be raised', () => {
    const onRaise = vi.fn()
    render(ui({ onRaise, overlay: <span>Notice</span> }))
    for (const target of [titleBar(), grip(), screen.getByText('Notice')]) {
      onRaise.mockClear()
      fireEvent.pointerDown(target, { pointerId: 1 })
      fireEvent.pointerUp(target, { pointerId: 1 })
      expect(onRaise).toHaveBeenCalled()
    }
  })
})

it('FloatingWindow stays generic: its source names no plugin', () => {
  const source = readFileSync(join(dirname(fileURLToPath(import.meta.url)), 'FloatingWindow.tsx'), 'utf8')
  expect(source).not.toMatch(/plugin/i)
})
