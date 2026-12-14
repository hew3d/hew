/**
 * The tool rail while a plugin command holds the document
 * (docs/design/lost-actions.md D10, D14, D20): blocked tools are disabled,
 * their tooltip the reason alone; the active tool stays marked.
 */
import { act, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { setBusy } from '../api/busyState'
import { busyBlocks } from '../busy/commandClass'
import { RAIL_GROUPS, toolLabel, toolSpec, toolsInGroup } from '../tools/toolRegistry'
import { ToolRail } from './ToolRail'

const REASON = 'Waiting for Cut List to finish'
const hold = () => act(() => setBusy({ plugin: 'com.example.parts', pluginName: 'Parts', label: 'Cut List', startedAt: 0, cancel: () => {} }))
const release = () => act(() => setBusy(null))

afterEach(() => release())

const tools = RAIL_GROUPS.flatMap((g) => toolsInGroup(g))
const handlers = () => ({ onSelectTool: vi.fn(), onOpenPalette: vi.fn(), onOpenLibrary: vi.fn(), onToggleNarrow: vi.fn() })
const radio = (name: string) => screen.getByRole('radio', { name: toolLabel(name) }) as HTMLButtonElement
const state = () => tools.map((t) => ({ name: t.name, disabled: radio(t.name).disabled, title: radio(t.name).title }))

describe.each([false, true])('ToolRail while held (narrow=%s)', (narrow) => {
  it('disables each blocked tool with the reason alone as its tooltip', () => {
    const h = handlers()
    render(<ToolRail activeTool="Select" narrow={narrow} {...h} />)
    expect(tools.filter((t) => busyBlocks(toolSpec(t.name).actionId, true)).length).toBeGreaterThan(10)
    hold()
    for (const tool of tools) {
      const button = radio(tool.name)
      h.onSelectTool.mockClear()
      fireEvent.click(button)
      if (busyBlocks(toolSpec(tool.name).actionId, true)) {
        expect(button, tool.name).toBeDisabled()
        expect(button.title, tool.name).toBe(REASON)
        expect(button.style.pointerEvents, tool.name).not.toBe('none')
        expect(h.onSelectTool, tool.name).not.toHaveBeenCalled()
      } else {
        expect(button, tool.name).toBeEnabled()
        expect(h.onSelectTool, tool.name).toHaveBeenCalledWith(tool.name)
      }
    }
  })

  it('keeps the active tool marked', () => {
    render(<ToolRail activeTool="Push/Pull" narrow={narrow} {...handlers()} />)
    const marks = () => {
      const b = radio('Push/Pull')
      return { checked: b.getAttribute('aria-checked'), shadow: b.style.boxShadow, background: b.style.background, weight: b.style.fontWeight }
    }
    const free = marks()
    hold()
    expect(radio('Push/Pull')).toBeDisabled()
    expect(marks()).toEqual(free)
  })

  it('leaves the palette field, the Library row and the width toggle working', () => {
    const h = handlers()
    render(<ToolRail activeTool="Select" narrow={narrow} {...h} />)
    hold()
    fireEvent.click(screen.getByRole('button', { name: 'Search tools, actions, help' }))
    fireEvent.click(screen.getByRole('button', { name: 'Library' }))
    fireEvent.click(screen.getByRole('button', { name: narrow ? 'Expand tool rail' : 'Compact tool rail' }))
    expect(h.onOpenPalette).toHaveBeenCalled()
    expect(h.onOpenLibrary).toHaveBeenCalled()
    expect(h.onToggleNarrow).toHaveBeenCalled()
  })

  it('updates in place and comes back as it was', () => {
    render(<ToolRail activeTool="Select" narrow={narrow} {...handlers()} />)
    const buttons = tools.map((t) => radio(t.name))
    const free = state()
    hold()
    expect(buttons.every((b) => b.isConnected)).toBe(true)
    expect(state()).not.toEqual(free)
    release()
    expect(state()).toEqual(free)
  })
})
