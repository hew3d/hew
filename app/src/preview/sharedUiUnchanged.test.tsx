/**
 * The production half of the shared components that draw contributed menus
 * and toolbars: with none of the new props, each renders exactly the markup
 * recorded before the props existed (`__snapshots__`).
 *
 * The snapshots are the oracle for "every build draws what it drew before".
 * Do not update them to make a change to these components pass. Update them
 * (`vitest -u` on this file) only for an intended first-party change to a
 * menu, the rail, the dock or one of these panels.
 */

import { cleanup, fireEvent, render, screen, within } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { MenuBar } from '../panels/MenuBar'
import { ToolRail } from '../panels/ToolRail'
import { ContextualDock } from '../panels/ContextualDock'
import { ChangesPanel } from '../panels/ChangesPanel'
import { CommandPalette } from '../palette/CommandPalette'
import { DocumentMenu } from '../shop/DocumentMenu'
import { SettingsMenu } from '../shop/SettingsMenu'
import type { Scene } from '../wasm/loader'

vi.mock('./build', () => ({ previewBuild: false }))

/** The markup, one tag to a line, with icon path data left out. */
const markup = (el: Element): string =>
  el.innerHTML.replace(/<svg([^>]*)>[\s\S]*?<\/svg>/g, '<svg$1></svg>').replace(/></g, '>\n<')

const noop = () => {}

afterEach(cleanup)

describe('with no contributed props', () => {
  const menuProps = {
    name: 'Untitled', saveState: '', nativeMenuBar: false,
    onNew: noop, onOpen: noop, onSave: noop, onSaveAs: noop, onImport: noop, onExport: noop,
    onPrint: noop, onUndo: noop, onRedo: noop, canUndo: false, canRedo: false,
  }

  it.each(['File', 'Edit', 'Object', 'View', 'Draw', 'Tools', 'Camera', 'Help'])('the menu bar with %s open', (name) => {
    const { container } = render(<MenuBar {...menuProps} onToggleDebugLog={noop} />)
    fireEvent.click(within(screen.getByTestId('menu-bar')).getByRole('button', { name }))
    expect(markup(container)).toMatchSnapshot()
  })

  it('the menu bar with a Window menu open', () => {
    const { container } = render(<MenuBar {...menuProps} onToggleLibrary={noop} />)
    fireEvent.click(screen.getByRole('button', { name: 'Window' }))
    expect(markup(container)).toMatchSnapshot()
  })

  it.each([false, true])('the tool rail (narrow=%s)', (narrow) => {
    const { container } = render(<ToolRail activeTool="Select" onSelectTool={noop} onOpenPalette={noop} onOpenLibrary={noop} onToggleNarrow={noop} narrow={narrow} />)
    expect(markup(container)).toMatchSnapshot()
  })

  it.each([
    ['nothing selected', [], false],
    ['an object', [{ kind: 'object' as const, id: 1n }], false],
    ['a hovered region', [], true],
  ])('the contextual dock with %s', (_n, selectedIds, hover) => {
    const { container } = render(<ContextualDock selectedIds={selectedIds} hoveringSketchRegion={hover} onRun={noop} />)
    expect(markup(container)).toMatchSnapshot()
  })

  it('the Changes list', () => {
    const scene = {
      history_entries_json: () =>
        JSON.stringify({
          undo: [{ label: 'Mine', origin: 'user', bookkeeping: false }, { label: 'Theirs', origin: { connection: 'live:3' }, bookkeeping: false }],
          redo: [],
          savedDepth: 1,
        }),
    } as unknown as Scene
    const { container } = render(<ChangesPanel scene={scene} docRev={0} reasons={new Set<string>()} />)
    expect(markup(container)).toMatchSnapshot()
  })

  // Only the caller's own entry matches the query, so the registry's size
  // does not reach the snapshot.
  it('the command palette', () => {
    localStorage.clear()
    const { container } = render(
      <CommandPalette open onClose={noop} onRun={noop} initialQuery="zzqx" extraEntries={[{ id: 'jump-node:object:1', label: 'Zzqx', description: 'one', group: 'Model' }]} />,
    )
    expect(markup(container)).toMatchSnapshot()
  })

  it.each(['portrait', 'landscape'] as const)('the Shop document menu (%s)', (orientation) => {
    const { container } = render(
      <DocumentMenu open docName="A.hew" orientation={orientation} onClose={noop} onOpen={noop} onOpenScanner={noop} onOpenRecents={noop} onSaveCopy={noop} onPrint={noop} showViewInAr arBusy={false} onViewInAr={noop} onUseFullEditor={noop} />,
    )
    expect(markup(container)).toMatchSnapshot()
  })

  it.each(['portrait', 'landscape'] as const)('the Shop settings menu (%s)', (orientation) => {
    const { container } = render(<SettingsMenu open orientation={orientation} onClose={noop} onOpenUnitPicker={noop} />)
    expect(markup(container)).toMatchSnapshot()
  })
})
