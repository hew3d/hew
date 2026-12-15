/**
 *  — component tests for MenuBar.
 *
 * MenuBar is the in-app web menu bar (rendered when nativeMenuBar=false).
 * Tests assert real interaction: menu items invoke callbacks, tool checkmarks
 * update on activeTool, and the native-menu guard returns null.
 */

import { render, screen, fireEvent } from '@testing-library/react'
import { describe, expect, it, vi, beforeEach } from 'vitest'
import { MenuBar, type MenuBarProps } from './MenuBar'
import { TOOLS } from '../tools/toolRegistry'
import { requiresPreview } from '../test/requiresPreview'
import { toolAllowed } from '../preview'
import { actionOffered } from '../curveActions'

const defaultProps: MenuBarProps = {
  name: 'Untitled',
  saveState: '',
  nativeMenuBar: false,
  onNew: vi.fn(),
  onOpen: vi.fn(),
  onSave: vi.fn(),
  onSaveAs: vi.fn(),
  onImport: vi.fn(),
  onExport: vi.fn(),
  onPrint: vi.fn(),
  onUndo: vi.fn(),
  onRedo: vi.fn(),
  canUndo: false,
  canRedo: false,
}

/** Hover a submenu row open (Shape, Deform, Smooth, …) in the open dropdown. */
function openSubmenu(label: string): void {
  fireEvent.mouseEnter(screen.getByText(label))
}

/** Opens a submenu only where the Preview wall leaves it (a production
 *  build has no Shape or Deform submenu). */
function openSubmenuIfPresent(label: string): void {
  if (screen.queryByText(label) !== null) openSubmenu(label)
}

describe('MenuBar', () => {
  beforeEach(() => {
    vi.clearAllMocks()
  })

  it('renders nothing when nativeMenuBar=true', () => {
    const { container } = render(<MenuBar {...defaultProps} nativeMenuBar />)
    expect(container.firstChild).toBeNull()
  })

  it('shows a passive BETA chip with the full version only in a beta build', () => {
    vi.stubGlobal('__HEW_BETA__', true)
    vi.stubGlobal('__HEW_VERSION__', '1.6.0-pre.4.dev.1.gdeadbeef')
    try {
      render(<MenuBar {...defaultProps} />)
      const chip = screen.getByTestId('beta-chip')
      expect(chip).toHaveTextContent('BETA')
      expect(chip).toHaveAttribute('title', '1.6.0-pre.4.dev.1.gdeadbeef')
      expect(chip.tagName).toBe('SPAN')
      expect(chip).not.toHaveAttribute('tabindex')
      expect(chip).not.toHaveAttribute('role')
    } finally {
      vi.unstubAllGlobals()
    }
  })

  it('renders no BETA chip in a normal build', () => {
    vi.stubGlobal('__HEW_BETA__', false)
    try {
      render(<MenuBar {...defaultProps} />)
      expect(screen.queryByTestId('beta-chip')).toBeNull()
    } finally {
      vi.unstubAllGlobals()
    }
  })

  it('renders the bar element when nativeMenuBar=false', () => {
    render(<MenuBar {...defaultProps} />)
    expect(screen.getByTestId('menu-bar')).toBeInTheDocument()
  })

  it('shows the document name in the bar', () => {
    render(<MenuBar {...defaultProps} name="myfile.hew" />)
    expect(screen.getByText('myfile.hew')).toBeInTheDocument()
  })

  it('shows the save-state indicator when non-empty', () => {
    render(<MenuBar {...defaultProps} name="myfile.hew" saveState="Saved 2 minutes ago" />)
    expect(screen.getByText('Saved 2 minutes ago')).toBeInTheDocument()
  })

  it('omits the save-state indicator when empty', () => {
    render(<MenuBar {...defaultProps} name="myfile.hew" saveState="" />)
    expect(screen.queryByText(/edited|saved/i)).not.toBeInTheDocument()
  })

  // --- Command palette resting field: moved to ToolRail ---

  it('never renders a palette search field (it lives in ToolRail since)', () => {
    render(<MenuBar {...defaultProps} />)
    expect(screen.queryByText(/search/i)).not.toBeInTheDocument()
  })

  // --- File menu ---

  it('opens the File dropdown when File is clicked', () => {
    render(<MenuBar {...defaultProps} />)
    expect(screen.queryByText('New')).not.toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: /file/i }))
    expect(screen.getByText('New')).toBeInTheDocument()
  })

  it('calls onNew when File > New is mousedown-clicked', () => {
    const onNew = vi.fn()
    render(<MenuBar {...defaultProps} onNew={onNew} />)
    fireEvent.click(screen.getByRole('button', { name: /file/i }))
    fireEvent.mouseDown(screen.getByText('New'))
    expect(onNew).toHaveBeenCalledOnce()
  })

  it('calls onSave when File > Save is mousedown-clicked', () => {
    const onSave = vi.fn()
    render(<MenuBar {...defaultProps} onSave={onSave} />)
    fireEvent.click(screen.getByRole('button', { name: /file/i }))
    fireEvent.mouseDown(screen.getByText('Save'))
    expect(onSave).toHaveBeenCalledOnce()
  })

  it('calls onOpen when File > Open… is mousedown-clicked', () => {
    const onOpen = vi.fn()
    render(<MenuBar {...defaultProps} onOpen={onOpen} />)
    fireEvent.click(screen.getByRole('button', { name: /file/i }))
    fireEvent.mouseDown(screen.getByText('Open…'))
    expect(onOpen).toHaveBeenCalledOnce()
  })

  // --- File menu: Open on Phone… (docs/design/shop-mode.md §4) ---

  it('omits Open on Phone… when onOpenOnPhone is undefined (web / no Tauri)', () => {
    render(<MenuBar {...defaultProps} />)
    fireEvent.click(screen.getByRole('button', { name: /file/i }))
    expect(screen.queryByText('Open on Phone…')).not.toBeInTheDocument()
  })

  it('shows Open on Phone… when onOpenOnPhone is provided (Tauri)', () => {
    render(<MenuBar {...defaultProps} onOpenOnPhone={vi.fn()} />)
    fireEvent.click(screen.getByRole('button', { name: /file/i }))
    expect(screen.getByText('Open on Phone…')).toBeInTheDocument()
  })

  it('calls onOpenOnPhone when File > Open on Phone… is mousedown-clicked', () => {
    const onOpenOnPhone = vi.fn()
    render(<MenuBar {...defaultProps} onOpenOnPhone={onOpenOnPhone} />)
    fireEvent.click(screen.getByRole('button', { name: /file/i }))
    fireEvent.mouseDown(screen.getByText('Open on Phone…'))
    expect(onOpenOnPhone).toHaveBeenCalledOnce()
  })

  it('does NOT call onOpenOnPhone when disabled', () => {
    const onOpenOnPhone = vi.fn()
    render(<MenuBar {...defaultProps} onOpenOnPhone={onOpenOnPhone} openOnPhoneDisabled />)
    fireEvent.click(screen.getByRole('button', { name: /file/i }))
    fireEvent.mouseDown(screen.getByText('Open on Phone…'))
    expect(onOpenOnPhone).not.toHaveBeenCalled()
  })

  // --- Edit menu ---

  it('shows Undo disabled when canUndo=false', () => {
    render(<MenuBar {...defaultProps} canUndo={false} />)
    fireEvent.click(screen.getByRole('button', { name: /edit/i }))
    // Disabled menu items have grey color (opacity check is harder, but they exist)
    expect(screen.getByText('Undo')).toBeInTheDocument()
  })

  it('calls onUndo when Edit > Undo is mousedown-clicked and canUndo=true', () => {
    const onUndo = vi.fn()
    render(<MenuBar {...defaultProps} canUndo={true} onUndo={onUndo} />)
    fireEvent.click(screen.getByRole('button', { name: /edit/i }))
    fireEvent.mouseDown(screen.getByText('Undo'))
    expect(onUndo).toHaveBeenCalledOnce()
  })

  it('does NOT call onUndo when Edit > Undo is clicked but canUndo=false', () => {
    const onUndo = vi.fn()
    render(<MenuBar {...defaultProps} canUndo={false} onUndo={onUndo} />)
    fireEvent.click(screen.getByRole('button', { name: /edit/i }))
    fireEvent.mouseDown(screen.getByText('Undo'))
    expect(onUndo).not.toHaveBeenCalled()
  })

  // Lane C (docs/design/v1.1-cycle.md): the Edit menu names the specific
  // step, not just the bare verb — "Undo Push/Pull" / "Redo Move".
  it('shows the specific undo/redo entry label when canUndo/canRedo', () => {
    render(<MenuBar {...defaultProps} canUndo canRedo undoLabel="Undo Push/Pull" redoLabel="Redo Move" />)
    fireEvent.click(screen.getByRole('button', { name: /edit/i }))
    expect(screen.getByText('Undo Push/Pull')).toBeInTheDocument()
    expect(screen.getByText('Redo Move')).toBeInTheDocument()
  })

  it('falls back to the bare verb when disabled, even if a stale label is passed', () => {
    render(<MenuBar {...defaultProps} canUndo={false} canRedo={false} undoLabel="Undo Push/Pull" redoLabel="Redo Move" />)
    fireEvent.click(screen.getByRole('button', { name: /edit/i }))
    expect(screen.getByText('Undo')).toBeInTheDocument()
    expect(screen.getByText('Redo')).toBeInTheDocument()
  })

  it('defaults to the bare verb when no label prop is given', () => {
    render(<MenuBar {...defaultProps} canUndo canRedo />)
    fireEvent.click(screen.getByRole('button', { name: /edit/i }))
    expect(screen.getByText('Undo')).toBeInTheDocument()
    expect(screen.getByText('Redo')).toBeInTheDocument()
  })

  // --- Object menu: object commands (originally the Outliner's per-object
  // buttons, then Edit-menu items; now split into their own Object menu) ---

  const openGates = {
    canGroup: true,
    canUngroup: true,
    canMakeComponent: true,
    canPlaceCopy: true,
    canExplode: true,
    canMakeUnique: true,
    canBoolean: true,
    canSaveSelectionToLibrary: true,
  }

  it('dispatches every object command id through onEditAction when its gate is open', () => {
    const onEditAction = vi.fn()
    render(<MenuBar {...defaultProps} editGates={openGates} onEditAction={onEditAction} />)
    const commands: Array<[string, string]> = [
      ['Group', 'edit-group'],
      ['Ungroup', 'edit-ungroup'],
      ['Make Component', 'edit-make-component'],
      ['Place Copy', 'edit-place-copy'],
      ['Explode', 'edit-explode'],
      ['Make Unique', 'edit-make-unique'],
      ['Save Selection to Library…', 'save-to-library'],
      ['Union', 'edit-union'],
      ['Subtract', 'edit-subtract'],
      ['Intersect', 'edit-intersect'],
      ['Make Solid…', 'make-solid'],
      ['Model Health…', 'model-health'],
    ]
    for (const [label, action] of commands) {
      // Each dispatch closes the dropdown (withClose), so re-open per item.
      fireEvent.click(screen.getByRole('button', { name: /^object$/i }))
      fireEvent.mouseDown(screen.getByText(label))
      expect(onEditAction).toHaveBeenLastCalledWith(action)
    }
    expect(onEditAction).toHaveBeenCalledTimes(commands.length)
  })

  it('Model Health lives under Object, not View', () => {
    render(<MenuBar {...defaultProps} />)
    fireEvent.click(screen.getByRole('button', { name: /^view$/i }))
    expect(screen.queryByText(/^Model Health/)).toBeNull()
  })

  it('does NOT dispatch a gated-off object command (Group with canGroup=false)', () => {
    const onEditAction = vi.fn()
    render(
      <MenuBar
        {...defaultProps}
        editGates={{ ...openGates, canGroup: false }}
        onEditAction={onEditAction}
      />,
    )
    fireEvent.click(screen.getByRole('button', { name: /^object$/i }))
    fireEvent.mouseDown(screen.getByText('Group'))
    expect(onEditAction).not.toHaveBeenCalled()
  })

  it('Save Selection to Library… stays disabled when the gate is omitted', () => {
    const onEditAction = vi.fn()
    const { canSaveSelectionToLibrary: _omitted, ...gates } = openGates
    render(<MenuBar {...defaultProps} editGates={gates} onEditAction={onEditAction} />)
    fireEvent.click(screen.getByRole('button', { name: /^object$/i }))
    fireEvent.mouseDown(screen.getByText('Save Selection to Library…'))
    expect(onEditAction).not.toHaveBeenCalled()
  })

  // --- Edit menu: Cut/Copy/Paste/Paste In Place (Lane D) ---

  it('dispatches Cut/Copy/Paste/Paste In Place through onEditAction when their gates are open', () => {
    const onEditAction = vi.fn()
    render(
      <MenuBar
        {...defaultProps}
        editGates={{ ...openGates, hasStructuralSelection: true, clipboardHasContent: true }}
        onEditAction={onEditAction}
      />,
    )
    const commands: Array<[string, string]> = [
      ['Cut', 'edit-cut'],
      ['Copy', 'edit-copy'],
      ['Paste', 'edit-paste'],
      ['Paste In Place', 'edit-paste-in-place'],
    ]
    for (const [label, action] of commands) {
      fireEvent.click(screen.getByRole('button', { name: /^edit$/i }))
      fireEvent.mouseDown(screen.getByText(label))
      expect(onEditAction).toHaveBeenLastCalledWith(action)
    }
    expect(onEditAction).toHaveBeenCalledTimes(commands.length)
  })

  it('does NOT dispatch Cut/Copy without a structural selection, or Paste/Paste In Place with an empty clipboard', () => {
    const onEditAction = vi.fn()
    render(
      <MenuBar
        {...defaultProps}
        editGates={{ ...openGates, hasStructuralSelection: false, clipboardHasContent: false }}
        onEditAction={onEditAction}
      />,
    )
    // A disabled MenuItem's mousedown never calls withClose (MenuItem's own
    // `if (!disabled) onClick()`), so the menu stays open across every
    // disabled click below — opening it once is correct, not an oversight.
    fireEvent.click(screen.getByRole('button', { name: /^edit$/i }))
    for (const label of ['Cut', 'Copy', 'Paste', 'Paste In Place']) {
      fireEvent.mouseDown(screen.getByText(label))
    }
    expect(onEditAction).not.toHaveBeenCalled()
  })

  // --- Linked copies: Unlink / Unlink all / Select all copies, Paste independent / linked ---

  it('edit_menu_gates_unlink_and_make_component_by_selection', () => {
    const onEditAction = vi.fn()
    const closed = { ...openGates, canMakeComponent: false, canMakeUnique: false, canUnlink: false, canUnlinkAll: false, canPromote: false }
    const { rerender } = render(<MenuBar {...defaultProps} editGates={closed} onEditAction={onEditAction} />)
    fireEvent.click(screen.getByRole('button', { name: /^object$/i }))
    for (const label of ['Unlink', 'Unlink all', 'Select all copies', 'Make Component']) {
      fireEvent.mouseDown(screen.getByText(label))
    }
    expect(onEditAction).not.toHaveBeenCalled()

    // One linked copy among several: every copy action lights up, and Make
    // Component is the promote even though a plain Make Component is off.
    rerender(
      <MenuBar {...defaultProps} editGates={{ ...closed, canUnlink: true, canUnlinkAll: true, canPromote: true }} onEditAction={onEditAction} />,
    )
    const commands: Array<[string, string]> = [
      ['Unlink', 'edit-unlink'],
      ['Unlink all', 'edit-unlink-all'],
      ['Select all copies', 'edit-select-all-copies'],
      ['Make Component', 'edit-make-component'],
    ]
    for (const [label, action] of commands) {
      // The disabled clicks above left the menu open (see the note below).
      if (screen.queryByText(label) === null) fireEvent.click(screen.getByRole('button', { name: /^object$/i }))
      fireEvent.mouseDown(screen.getByText(label))
      expect(onEditAction).toHaveBeenLastCalledWith(action)
    }
    // A set of one: Unlink works, Unlink all and Select all copies do not.
    onEditAction.mockClear()
    rerender(<MenuBar {...defaultProps} editGates={{ ...closed, canUnlink: true, canPromote: true }} onEditAction={onEditAction} />)
    if (screen.queryByText('Unlink all') === null) fireEvent.click(screen.getByRole('button', { name: /^object$/i }))
    fireEvent.mouseDown(screen.getByText('Unlink all'))
    fireEvent.mouseDown(screen.getByText('Select all copies'))
    expect(onEditAction).not.toHaveBeenCalled()
  })

  it('flip_along_items_are_gated_by_selection', () => {
    const onEditAction = vi.fn()
    const { rerender } = render(<MenuBar {...defaultProps} editGates={{ ...openGates, canFlip: false }} onEditAction={onEditAction} />)
    const openFlipAlong = () => {
      if (screen.queryByText('Flip Along') === null) fireEvent.click(screen.getByRole('button', { name: /^object$/i }))
      fireEvent.mouseEnter(screen.getByText('Flip Along'))
    }
    openFlipAlong()
    for (const label of ['Red', 'Green', 'Blue']) fireEvent.mouseDown(screen.getByText(label))
    expect(onEditAction).not.toHaveBeenCalled()

    rerender(<MenuBar {...defaultProps} editGates={{ ...openGates, canFlip: true }} onEditAction={onEditAction} />)
    const commands: Array<[string, string]> = [
      ['Red', 'edit-flip-red'],
      ['Green', 'edit-flip-green'],
      ['Blue', 'edit-flip-blue'],
    ]
    for (const [label, action] of commands) {
      if (screen.queryByText(label) === null) openFlipAlong()
      fireEvent.mouseDown(screen.getByText(label))
      expect(onEditAction).toHaveBeenLastCalledWith(action)
    }
  })

  it('Paste independent is always offered; Paste linked joins it only while copies default to independent', () => {
    const onEditAction = vi.fn()
    const gates = { ...openGates, clipboardHasContent: true }
    const { rerender } = render(<MenuBar {...defaultProps} editGates={gates} onEditAction={onEditAction} />)
    fireEvent.click(screen.getByRole('button', { name: /^edit$/i }))
    expect(screen.getByText('Paste independent')).toBeInTheDocument()
    expect(screen.queryByText('Paste linked')).toBeNull()
    fireEvent.mouseDown(screen.getByText('Paste independent'))
    expect(onEditAction).toHaveBeenLastCalledWith('edit-paste-independent')

    rerender(<MenuBar {...defaultProps} editGates={gates} onEditAction={onEditAction} copiesLinked={false} />)
    fireEvent.click(screen.getByRole('button', { name: /^edit$/i }))
    fireEvent.mouseDown(screen.getByText('Paste linked'))
    expect(onEditAction).toHaveBeenLastCalledWith('edit-paste-linked')
  })

  // --- Tools menu: active tool checkmark ---

  it('shows a checkmark next to the active tool in the Tools menu', () => {
    render(<MenuBar {...defaultProps} activeTool="Move" onSelectTool={vi.fn()} />)
    fireEvent.click(screen.getByRole('button', { name: /tools/i }))
    // The checked item has a ✓ prefix rendered as text
    // Find the Move item's parent span that contains the checkmark span
    const moveItem = screen.getByText('Move').closest('div')
    expect(moveItem?.textContent).toContain('✓')
  })

  it('shows no checkmark next to inactive tools', () => {
    render(<MenuBar {...defaultProps} activeTool="Move" onSelectTool={vi.fn()} />)
    fireEvent.click(screen.getByRole('button', { name: /tools/i }))
    // Rotate is in the list but not active — its container should not have ✓
    const rotateEl = screen.getByText('Rotate')
    // The rotate item div's full text should not contain ✓
    expect(rotateEl.closest('div')?.textContent).not.toContain('✓')
  })

  it('calls onSelectTool with "Push/Pull" when that menu item is mousedown-clicked', () => {
    const onSelectTool = vi.fn()
    render(<MenuBar {...defaultProps} activeTool="Select" onSelectTool={onSelectTool} />)
    fireEvent.click(screen.getByRole('button', { name: /tools/i }))
    fireEvent.mouseDown(screen.getByText('Push/Pull'))
    expect(onSelectTool).toHaveBeenCalledWith('Push/Pull')
  })

  it('offers no standalone Field of View entry in the Camera menu (camera-playtest2.md §2 — removed, not hidden)', () => {
    render(<MenuBar {...defaultProps} activeTool="Select" onSelectTool={vi.fn()} />)
    fireEvent.click(screen.getByRole('button', { name: /camera/i }))
    // The Camera dropdown IS open at this point (Zoom Window/Zoom Extents,
    // its siblings in the same group, prove that) — this isn't a false
    // negative from querying a closed menu.
    expect(screen.getByText('Zoom Window')).toBeInTheDocument()
    expect(screen.queryByText('Field of View')).not.toBeInTheDocument()
    expect(screen.queryByText(/field of view/i)).not.toBeInTheDocument()
  })

  // --- Rail ↔ menu parity ---

  it('every registry tool is reachable from the Draw/Tools/Camera dropdowns (no rail↔menu drift)', () => {
    // This menu bar is the ONLY menu on the web build and Windows/Linux
    // Tauri, and its items are hand-written — a tool added to the registry
    // (rail, palette, shortcuts) but not here would be invisible in the
    // menus on those platforms. Same drift-pinning spirit as the palette's
    // registry test.
    render(<MenuBar {...defaultProps} activeTool="Select" onSelectTool={vi.fn()} />)
    const seen = new Set<string>()
    for (const menu of [/draw/i, /^tools$/i, /camera/i]) {
      fireEvent.click(screen.getByRole('button', { name: menu }))
      // The Tools menu keeps the Shape and Deform families in submenus.
      if (menu.source === '^tools$') {
        openSubmenuIfPresent('Shape')
        openSubmenuIfPresent('Deform')
      }
      for (const tool of TOOLS) {
        if (screen.queryByText(tool) !== null) seen.add(tool)
      }
      // Deform is one tool with a menu entry per mode.
      if (['Twist', 'Bend', 'Taper', 'Bend to Path'].every((m) => screen.queryByText(m) !== null)) {
        seen.add('Deform')
      }
    }
    for (const tool of TOOLS) {
      expect(seen.has(tool), `tool "${tool}" is missing from the web menu bar`).toBe(true)
    }
  })

  // --- View menu: panel toggles ---

  it('Edit no longer offers the object commands (they live in the Object menu)', () => {
    render(<MenuBar {...defaultProps} editGates={openGates} />)
    fireEvent.click(screen.getByRole('button', { name: /^edit$/i }))
    expect(screen.queryByText('Group')).toBeNull()
    expect(screen.queryByText('Union')).toBeNull()
    expect(screen.getByText('Undo')).toBeInTheDocument()
  })

  it('shows a checkmark next to Model Info when showModelInfo=true', () => {
    render(<MenuBar {...defaultProps} showModelInfo={true} onToggleModelInfo={vi.fn()} />)
    fireEvent.click(screen.getByRole('button', { name: /^view$/i }))
    const modelInfoEl = screen.getByText('Model Info')
    expect(modelInfoEl.closest('div')?.textContent).toContain('✓')
  })

  it('calls onToggleModelInfo when View > Model Info is mousedown-clicked', () => {
    const onToggleModelInfo = vi.fn()
    render(<MenuBar {...defaultProps} showModelInfo={true} onToggleModelInfo={onToggleModelInfo} />)
    fireEvent.click(screen.getByRole('button', { name: /^view$/i }))
    fireEvent.mouseDown(screen.getByText('Model Info'))
    expect(onToggleModelInfo).toHaveBeenCalledOnce()
  })

  it('calls onToggleMaterials when View > Materials is mousedown-clicked', () => {
    const onToggleMaterials = vi.fn()
    render(<MenuBar {...defaultProps} showMaterials={false} onToggleMaterials={onToggleMaterials} />)
    fireEvent.click(screen.getByRole('button', { name: /^view$/i }))
    fireEvent.mouseDown(screen.getByText('Materials'))
    expect(onToggleMaterials).toHaveBeenCalledOnce()
  })

  it('calls onToggleComponents when View > Components is mousedown-clicked', () => {
    const onToggleComponents = vi.fn()
    render(<MenuBar {...defaultProps} showComponents={false} onToggleComponents={onToggleComponents} />)
    fireEvent.click(screen.getByRole('button', { name: /^view$/i }))
    fireEvent.mouseDown(screen.getByText('Components'))
    expect(onToggleComponents).toHaveBeenCalledOnce()
  })

  it('omits Purge Unused… from the File menu when onPurgeUnused is not provided', () => {
    render(<MenuBar {...defaultProps} />)
    fireEvent.click(screen.getByRole('button', { name: /file/i }))
    expect(screen.queryByText('Purge Unused…')).toBeNull()
  })

  it('calls onPurgeUnused when File > Purge Unused… is mousedown-clicked', () => {
    const onPurgeUnused = vi.fn()
    render(<MenuBar {...defaultProps} onPurgeUnused={onPurgeUnused} />)
    fireEvent.click(screen.getByRole('button', { name: /file/i }))
    fireEvent.mouseDown(screen.getByText('Purge Unused…'))
    expect(onPurgeUnused).toHaveBeenCalledOnce()
  })

  it('omits Shop Mode from the View menu when onEnterShopMode is not provided', () => {
    render(<MenuBar {...defaultProps} />)
    fireEvent.click(screen.getByRole('button', { name: /^view$/i }))
    expect(screen.queryByText('Shop Mode')).toBeNull()
  })

  it('calls onEnterShopMode when View > Shop Mode is mousedown-clicked', () => {
    const onEnterShopMode = vi.fn()
    render(<MenuBar {...defaultProps} onEnterShopMode={onEnterShopMode} />)
    fireEvent.click(screen.getByRole('button', { name: /^view$/i }))
    fireEvent.mouseDown(screen.getByText('Shop Mode'))
    expect(onEnterShopMode).toHaveBeenCalledOnce()
  })

  // --- Close on outside click ---

  it('closes an open dropdown when the user clicks outside the bar', () => {
    render(
      <div>
        <MenuBar {...defaultProps} />
        <div data-testid="outside">Outside</div>
      </div>,
    )
    fireEvent.click(screen.getByRole('button', { name: /file/i }))
    expect(screen.getByText('New')).toBeInTheDocument()
    fireEvent.mouseDown(screen.getByTestId('outside'))
    expect(screen.queryByText('New')).not.toBeInTheDocument()
  })

  // --- View menu ---

  it('shows a checkmark for Axes when showAxes=true', () => {
    render(<MenuBar {...defaultProps} showAxes={true} onToggleAxes={vi.fn()} />)
    fireEvent.click(screen.getByRole('button', { name: /^view$/i }))
    const axesEl = screen.getByText('Axes')
    expect(axesEl.closest('div')?.textContent).toContain('✓')
  })

  it('calls onToggleAxes when View > Axes is mousedown-clicked', () => {
    const onToggleAxes = vi.fn()
    render(<MenuBar {...defaultProps} showAxes={true} onToggleAxes={onToggleAxes} />)
    fireEvent.click(screen.getByRole('button', { name: /^view$/i }))
    fireEvent.mouseDown(screen.getByText('Axes'))
    expect(onToggleAxes).toHaveBeenCalledOnce()
  })

  it('lists Tangent Edges after Guides, unchecked by default, and toggles it', () => {
    const onToggleTangentEdges = vi.fn()
    render(<MenuBar {...defaultProps} onToggleTangentEdges={onToggleTangentEdges} />)
    fireEvent.click(screen.getByRole('button', { name: /^view$/i }))
    const guides = screen.getByText('Guides')
    const tangent = screen.getByText('Tangent Edges')
    expect(guides.compareDocumentPosition(tangent) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()
    expect(tangent.closest('div')?.textContent).not.toContain('✓')
    fireEvent.mouseDown(tangent)
    expect(onToggleTangentEdges).toHaveBeenCalledOnce()
  })

  it('shows a checkmark for Tangent Edges when showTangentEdges=true', () => {
    render(<MenuBar {...defaultProps} showTangentEdges={true} />)
    fireEvent.click(screen.getByRole('button', { name: /^view$/i }))
    expect(screen.getByText('Tangent Edges').closest('div')?.textContent).toContain('✓')
  })

  it('view_menu_has_a_part_axes_check_item', () => {
    const onTogglePartAxes = vi.fn()
    const { rerender } = render(<MenuBar {...defaultProps} showPartAxes={false} onTogglePartAxes={onTogglePartAxes} />)
    fireEvent.click(screen.getByRole('button', { name: /^view$/i }))
    expect(screen.getByText('Part Axes').closest('div')?.textContent).not.toContain('✓')
    fireEvent.mouseDown(screen.getByText('Part Axes'))
    expect(onTogglePartAxes).toHaveBeenCalledOnce()
    rerender(<MenuBar {...defaultProps} showPartAxes={true} onTogglePartAxes={onTogglePartAxes} />)
    fireEvent.click(screen.getByRole('button', { name: /^view$/i }))
    expect(screen.getByText('Part Axes').closest('div')?.textContent).toContain('✓')
  })

  it('calls onResetAxes when View > Reset Drawing Axes is mousedown-clicked', () => {
    // Reset Axes shipped as a web-only MenuBar item with no native-menu
    // counterpart, making it unreachable on macOS (finding 1, tool-parity
    // §4) — App.tsx now routes this prop through the same menuActionRef
    // dispatch the native menu uses; this test only proves the MenuBar
    // click still reaches the prop, which the App.tsx-level wiring depends on.
    const onResetAxes = vi.fn()
    render(<MenuBar {...defaultProps} onResetAxes={onResetAxes} />)
    fireEvent.click(screen.getByRole('button', { name: /^view$/i }))
    fireEvent.mouseDown(screen.getByText('Reset Drawing Axes'))
    expect(onResetAxes).toHaveBeenCalledOnce()
  })

  it('shows a checkmark for Grid when showGrid=true', () => {
    render(<MenuBar {...defaultProps} showGrid={true} onToggleGrid={vi.fn()} />)
    fireEvent.click(screen.getByRole('button', { name: /^view$/i }))
    const gridEl = screen.getByText('Grid')
    expect(gridEl.closest('div')?.textContent).toContain('✓')
  })

  it('calls onToggleGrid when View > Grid is mousedown-clicked', () => {
    const onToggleGrid = vi.fn()
    render(<MenuBar {...defaultProps} showGrid={false} onToggleGrid={onToggleGrid} />)
    fireEvent.click(screen.getByRole('button', { name: /^view$/i }))
    const gridEl = screen.getByText('Grid')
    expect(gridEl.closest('div')?.textContent).not.toContain('✓')
    fireEvent.mouseDown(gridEl)
    expect(onToggleGrid).toHaveBeenCalledOnce()
  })

  it('shows checkmarks for X-ray and Wireframe independently', () => {
    render(<MenuBar {...defaultProps} xray={true} wireframe={false} />)
    fireEvent.click(screen.getByRole('button', { name: /^view$/i }))
    expect(screen.getByText('X-ray').closest('div')?.textContent).toContain('✓')
    expect(screen.getByText('Wireframe').closest('div')?.textContent).not.toContain('✓')
  })

  it('calls onToggleXray / onToggleWireframe from the View menu', () => {
    const onToggleXray = vi.fn()
    const onToggleWireframe = vi.fn()
    render(<MenuBar {...defaultProps} onToggleXray={onToggleXray} onToggleWireframe={onToggleWireframe} />)
    fireEvent.click(screen.getByRole('button', { name: /^view$/i }))
    fireEvent.mouseDown(screen.getByText('X-ray'))
    expect(onToggleXray).toHaveBeenCalledOnce()
    expect(onToggleWireframe).not.toHaveBeenCalled()
    fireEvent.click(screen.getByRole('button', { name: /^view$/i }))
    fireEvent.mouseDown(screen.getByText('Wireframe'))
    expect(onToggleWireframe).toHaveBeenCalledOnce()
  })

  // --- View > Section Cut (D3, section-plane-polish) ---

  it('shows no checkmark for Section Cut when no section is placed (sectionPlaneChecked=false)', () => {
    render(<MenuBar {...defaultProps} sectionPlaneChecked={false} sectionPlaneExists={false} />)
    fireEvent.click(screen.getByRole('button', { name: /^view$/i }))
    const el = screen.getByText('Section Cut')
    expect(el.closest('div')?.textContent).not.toContain('✓')
  })

  it('shows a checkmark for Section Cut only when a section is placed AND active', () => {
    render(<MenuBar {...defaultProps} sectionPlaneChecked={true} sectionPlaneExists={true} />)
    fireEvent.click(screen.getByRole('button', { name: /^view$/i }))
    const el = screen.getByText('Section Cut')
    expect(el.closest('div')?.textContent).toContain('✓')
  })

  it('a section placed but INACTIVE (dashed widget) shows unchecked, not checked', () => {
    render(<MenuBar {...defaultProps} sectionPlaneChecked={false} sectionPlaneExists={true} />)
    fireEvent.click(screen.getByRole('button', { name: /^view$/i }))
    const el = screen.getByText('Section Cut')
    expect(el.closest('div')?.textContent).not.toContain('✓')
  })

  it('calls onToggleSectionActive when View > Section Cut is mousedown-clicked while a section exists', () => {
    const onToggleSectionActive = vi.fn()
    render(
      <MenuBar
        {...defaultProps}
        sectionPlaneChecked={true}
        sectionPlaneExists={true}
        onToggleSectionActive={onToggleSectionActive}
      />,
    )
    fireEvent.click(screen.getByRole('button', { name: /^view$/i }))
    fireEvent.mouseDown(screen.getByText('Section Cut'))
    expect(onToggleSectionActive).toHaveBeenCalledOnce()
  })

  it('View > Section Cut is disabled and swallows clicks when no section is placed', () => {
    const onToggleSectionActive = vi.fn()
    render(
      <MenuBar
        {...defaultProps}
        sectionPlaneChecked={false}
        sectionPlaneExists={false}
        onToggleSectionActive={onToggleSectionActive}
      />,
    )
    fireEvent.click(screen.getByRole('button', { name: /^view$/i }))
    fireEvent.mouseDown(screen.getByText('Section Cut'))
    expect(onToggleSectionActive).not.toHaveBeenCalled()
  })

  it('Tools menu no longer has a standalone "Toggle Section Active" command (moved to View)', () => {
    render(<MenuBar {...defaultProps} />)
    fireEvent.click(screen.getByRole('button', { name: /tools/i }))
    expect(screen.queryByText('Toggle Section Active')).not.toBeInTheDocument()
    // The Section Plane TOOL selector itself is untouched.
    expect(screen.getByText('Section Plane')).toBeInTheDocument()
  })

  // --- Help menu ---

  it('calls onReportBug when Help > Report Bug… is mousedown-clicked', () => {
    const onReportBug = vi.fn()
    render(<MenuBar {...defaultProps} onReportBug={onReportBug} />)
    fireEvent.click(screen.getByRole('button', { name: /help/i }))
    fireEvent.mouseDown(screen.getByText('Report Bug…'))
    expect(onReportBug).toHaveBeenCalledOnce()
  })

  it('Help > Sent Reports… calls onSentReports and carries the (n new) suffix', () => {
    const onSentReports = vi.fn()
    const { unmount } = render(<MenuBar {...defaultProps} onSentReports={onSentReports} />)
    fireEvent.click(screen.getByRole('button', { name: /help/i }))
    fireEvent.mouseDown(screen.getByText('Sent Reports…'))
    expect(onSentReports).toHaveBeenCalledOnce()
    unmount()

    render(<MenuBar {...defaultProps} onSentReports={onSentReports} sentReportsNew={2} />)
    fireEvent.click(screen.getByRole('button', { name: /help/i }))
    expect(screen.getByText('Sent Reports (2 new)…')).toBeInTheDocument()
    expect(screen.queryByText('Sent Reports…')).not.toBeInTheDocument()
  })

  // --- Native menu-mode semantics ---

  it('hovering another trigger while a menu is open switches to it (menu mode)', () => {
    render(<MenuBar {...defaultProps} />)
    fireEvent.click(screen.getByRole('button', { name: /file/i }))
    expect(screen.getByText('New')).toBeInTheDocument()
    // Hover Edit — no click — and the Edit menu replaces the File menu.
    fireEvent.mouseEnter(screen.getByRole('button', { name: /edit/i }))
    expect(screen.queryByText('New')).not.toBeInTheDocument()
    expect(screen.getByText('Undo')).toBeInTheDocument()
  })

  it('hovering a trigger with no menu open does NOT open one', () => {
    render(<MenuBar {...defaultProps} />)
    fireEvent.mouseEnter(screen.getByRole('button', { name: /file/i }))
    expect(screen.queryByText('New')).not.toBeInTheDocument()
  })

  it('clicking the empty part of the bar leaves menu mode', () => {
    render(<MenuBar {...defaultProps} />)
    fireEvent.click(screen.getByRole('button', { name: /file/i }))
    expect(screen.getByText('New')).toBeInTheDocument()
    // Dead-space clicks have the bar itself as target.
    fireEvent.mouseDown(screen.getByTestId('menu-bar'))
    expect(screen.queryByText('New')).not.toBeInTheDocument()
  })

  it('clicking outside the bar leaves menu mode', () => {
    render(<MenuBar {...defaultProps} />)
    fireEvent.click(screen.getByRole('button', { name: /file/i }))
    expect(screen.getByText('New')).toBeInTheDocument()
    fireEvent.mouseDown(document.body)
    expect(screen.queryByText('New')).not.toBeInTheDocument()
  })

  it('Escape leaves menu mode', () => {
    render(<MenuBar {...defaultProps} />)
    fireEvent.click(screen.getByRole('button', { name: /file/i }))
    expect(screen.getByText('New')).toBeInTheDocument()
    fireEvent.keyDown(document, { key: 'Escape' })
    expect(screen.queryByText('New')).not.toBeInTheDocument()
  })

  it('stops Escape from bubbling to window while a menu is open (so it does not also fire the Viewport handler)', () => {
    render(<MenuBar {...defaultProps} />)
    fireEvent.click(screen.getByRole('button', { name: /file/i }))
    expect(screen.getByText('New')).toBeInTheDocument()
    const windowKeyDown = vi.fn()
    window.addEventListener('keydown', windowKeyDown)
    try {
      fireEvent.keyDown(document, { key: 'Escape' })
      expect(windowKeyDown).not.toHaveBeenCalled()
    } finally {
      window.removeEventListener('keydown', windowKeyDown)
    }
  })

  // --- Settings gear ---

  it('shows the settings gear when onOpenSettings is provided, and it opens settings', () => {
    const onOpenSettings = vi.fn()
    render(<MenuBar {...defaultProps} onOpenSettings={onOpenSettings} />)
    fireEvent.click(screen.getByRole('button', { name: /^settings$/i }))
    expect(onOpenSettings).toHaveBeenCalledOnce()
  })

  it('omits the settings gear when onOpenSettings is not provided', () => {
    render(<MenuBar {...defaultProps} />)
    expect(screen.queryByRole('button', { name: /^settings$/i })).not.toBeInTheDocument()
  })

  it('offers no Settings… menu row anywhere (the gear is the only in-bar surface)', () => {
    render(<MenuBar {...defaultProps} onOpenSettings={vi.fn()} />)
    for (const menu of ['file', 'edit', 'object', 'view', 'camera', 'draw', 'tools', 'help']) {
      fireEvent.click(screen.getByRole('button', { name: new RegExp(`^${menu}$`, 'i') }))
      expect(screen.queryByText('Settings…')).not.toBeInTheDocument()
    }
  })

  // --- Window menu: window management only ---

  it('hides the Window menu entirely with no Library and no windowList', () => {
    render(<MenuBar {...defaultProps} />)
    expect(screen.queryByRole('button', { name: /^window$/i })).toBeNull()
  })

  it('Window menu shows Library above the open-windows list, and focuses a window on click', () => {
    const onFocusWindow = vi.fn()
    render(
      <MenuBar
        {...defaultProps}
        windowList={[
          { label: 'main', title: 'Bench — Hew', focused: true },
          { label: 'w2', title: 'Table — Hew', focused: false },
        ]}
        onFocusWindow={onFocusWindow}
        onToggleLibrary={vi.fn()}
      />,
    )
    fireEvent.click(screen.getByRole('button', { name: /^window$/i }))
    expect(screen.queryByText('Model Info')).toBeNull()
    expect(screen.getByText('Library')).toBeInTheDocument()
    fireEvent.mouseDown(screen.getByText('Table'))
    expect(onFocusWindow).toHaveBeenCalledWith('w2')
  })

  it('Window menu appears with only a Library (the web build) and toggles it', () => {
    const onToggleLibrary = vi.fn()
    render(<MenuBar {...defaultProps} onToggleLibrary={onToggleLibrary} />)
    fireEvent.click(screen.getByRole('button', { name: /^window$/i }))
    fireEvent.mouseDown(screen.getByText('Library'))
    expect(onToggleLibrary).toHaveBeenCalledOnce()
  })

  // --- Help / View one-off actions ---

  it('Help > Search hands typed text to onHelpSearch and closes the menu', () => {
    const onHelpSearch = vi.fn()
    render(<MenuBar {...defaultProps} onHelpSearch={onHelpSearch} />)
    fireEvent.click(screen.getByRole('button', { name: /^help$/i }))
    const input = screen.getByLabelText('Search commands and help')
    fireEvent.change(input, { target: { value: 'g' } })
    expect(onHelpSearch).toHaveBeenCalledWith('g')
    // The handoff closed the menu (the search field unmounts with it).
    expect(screen.queryByLabelText('Search commands and help')).toBeNull()
  })

  it('Help > Search stays quiet during IME composition and hands off the composed text', () => {
    const onHelpSearch = vi.fn()
    render(<MenuBar {...defaultProps} onHelpSearch={onHelpSearch} />)
    fireEvent.click(screen.getByRole('button', { name: /^help$/i }))
    const input = screen.getByLabelText('Search commands and help')
    fireEvent.compositionStart(input)
    fireEvent.change(input, { target: { value: 'く' } })
    fireEvent.change(input, { target: { value: '組' } })
    expect(onHelpSearch).not.toHaveBeenCalled()
    fireEvent.compositionEnd(input, { target: { value: '組' } })
    expect(onHelpSearch).toHaveBeenCalledExactlyOnceWith('組')
  })

  it('omits the Help search field when onHelpSearch is not provided', () => {
    render(<MenuBar {...defaultProps} />)
    fireEvent.click(screen.getByRole('button', { name: /^help$/i }))
    expect(screen.queryByLabelText('Search commands and help')).toBeNull()
  })

  it('calls onOpenGuide when Help > Hew Help is mousedown-clicked', () => {
    const onOpenGuide = vi.fn()
    render(<MenuBar {...defaultProps} onOpenGuide={onOpenGuide} />)
    fireEvent.click(screen.getByRole('button', { name: /^help$/i }))
    fireEvent.mouseDown(screen.getByText('Hew Help'))
    expect(onOpenGuide).toHaveBeenCalledOnce()
  })

  it('calls onOpenPalette when View > Command Palette… is mousedown-clicked', () => {
    const onOpenPalette = vi.fn()
    render(<MenuBar {...defaultProps} onOpenPalette={onOpenPalette} />)
    fireEvent.click(screen.getByRole('button', { name: /^view$/i }))
    fireEvent.mouseDown(screen.getByText('Command Palette…'))
    expect(onOpenPalette).toHaveBeenCalledOnce()
  })

  // --- Rail <-> menu parity ---

  it('menu parity: every TOOL_REGISTRY tool is selectable from the Draw/Tools/Camera menus', () => {
    // The tool registry is the single source of truth for which tools
    // exist; this hand-written menu must never silently fall behind it
    // (Follow Me shipped wired into the dispatcher but missing from both
    // menu surfaces — this pins the web one).
    const onSelectTool = vi.fn()
    const onSelectDeformMode = vi.fn()
    render(
      <MenuBar
        {...defaultProps}
        activeTool="Select"
        onSelectTool={onSelectTool}
        onSelectDeformMode={onSelectDeformMode}
      />,
    )
    for (const tool of TOOLS) {
      if (tool === 'Deform') {
        // Deform is one tool with four menu entries, one per mode (Twist,
        // Bend, Taper, Bend to Path); each must be present and open it.
        for (const [label, mode] of [
          ['Twist', 'twist'], ['Bend', 'bend'], ['Taper', 'taper'], ['Bend to Path', 'bend-to-path'],
        ]) {
          fireEvent.click(screen.getByRole('button', { name: /^tools$/i }))
          openSubmenu('Deform')
          // "Deform" is also the row label; the mode entries are the leaves.
          const entry = screen.queryByText(label)
          expect(entry, `Deform mode "${label}" is missing from the Tools menu`).not.toBeNull()
          fireEvent.mouseDown(entry as HTMLElement)
          expect(onSelectDeformMode).toHaveBeenLastCalledWith(mode)
        }
        continue
      }
      let item: HTMLElement | null = null
      for (const menu of ['draw', 'tools', 'camera']) {
        fireEvent.click(screen.getByRole('button', { name: new RegExp(`^${menu}$`, 'i') }))
        if (menu === 'tools') openSubmenuIfPresent('Shape')
        item = screen.queryByText(tool)
        if (item !== null) break
      }
      expect(item, `tool "${tool}" is missing from every menu`).not.toBeNull()
      fireEvent.mouseDown(item as HTMLElement)
      expect(onSelectTool).toHaveBeenLastCalledWith(tool)
    }
  }, 20_000) // renders every menu; the 5 s default is tight under a loaded full-suite run

  describe('File > Revert to Saved', () => {
    const openFile = () => fireEvent.click(screen.getByRole('button', { name: /^file$/i }))

    it('sits right after Save As and runs its handler when enabled', () => {
      const onRevertToSaved = vi.fn()
      render(<MenuBar {...defaultProps} onRevertToSaved={onRevertToSaved} />)
      openFile()
      const labels = screen
        .getAllByText(/^(Save As…|Revert to Saved|Save to Library…|Save)$/)
        .map((e) => e.textContent)
      expect(labels.indexOf('Revert to Saved')).toBe(labels.indexOf('Save As…') + 1)
      fireEvent.mouseDown(screen.getByText('Revert to Saved'))
      expect(onRevertToSaved).toHaveBeenCalledTimes(1)
    })

    it('swallows the click while disabled', () => {
      const onRevertToSaved = vi.fn()
      render(<MenuBar {...defaultProps} onRevertToSaved={onRevertToSaved} revertToSavedDisabled />)
      openFile()
      fireEvent.mouseDown(screen.getByText('Revert to Saved'))
      expect(onRevertToSaved).not.toHaveBeenCalled()
    })

    it('is absent when the host gives no handler', () => {
      render(<MenuBar {...defaultProps} />)
      openFile()
      expect(screen.queryByText('Revert to Saved')).not.toBeInTheDocument()
    })
  })

  // --- True Curves organization (docs/design/true-curves-ui-organization.md) ---

  /** The row labels of the open Tools dropdown, top to bottom, with '' for
   *  a separator (submenu contents are absent until hovered). */
  function toolsMenuRows(): string[] {
    const dropdown = screen.getByText('Select').parentElement?.parentElement
    if (dropdown === null || dropdown === undefined) return []
    return Array.from(dropdown.children).map((c) =>
      (c.firstElementChild?.textContent ?? '').replace(/[✓▸]/g, ''),
    )
  }

  it('Tools menu: flat list in SketchUp order with Shape and Deform submenus', () => {
    render(<MenuBar {...defaultProps} activeTool="Select" />)
    fireEvent.click(screen.getByRole('button', { name: /^tools$/i }))
    const rows = toolsMenuRows()
    // Top to bottom; '' marks a separator.
    // The preview-build layout; a production build drops what the Preview
    // wall withholds (a submenu with nothing left goes too), then any
    // separator that is doubled or at an edge.
    const full = [
      'Select', 'Eraser', 'Paint', 'Position Texture', '',
      'Move', 'Rotate', 'Scale', 'Flip', '',
      'Push/Pull', 'Follow Me', 'Offset', 'Fillet', 'Chamfer', '',
      'Shape', 'Deform', '',
      'Slice', 'Edit Vertex', '',
      'Tape Measure', 'Protractor', 'Dimension', 'Text', '',
      'Drawing Axes', 'Section Plane',
    ]
    const shapeTools = ['Revolve', 'Loft', 'Shell', 'Project', 'Array along Path']
    const offered = (row: string): boolean =>
      row === 'Chamfer' ? actionOffered('tool-chamfer')
        : row === 'Shape' ? shapeTools.some(toolAllowed)
          : toolAllowed(row)
    const expected = full.filter((r) => r === '' || offered(r)).filter((r, i, a) => r !== '' || (i > 0 && a[i - 1] !== '' && i < a.length - 1))
    expect(rows).toEqual(expected)
  })

  it('Tools menu: Shape holds Revolve, Loft, Shell, Project, then Array along Path', (ctx) => {
    requiresPreview(ctx, 'revolve', 'loft', 'shell', 'project', 'path-array')
    const onSelectTool = vi.fn()
    render(<MenuBar {...defaultProps} activeTool="Select" onSelectTool={onSelectTool} />)
    fireEvent.click(screen.getByRole('button', { name: /^tools$/i }))
    // Nothing from the family is on the flat list.
    for (const name of ['Revolve', 'Loft', 'Shell', 'Project', 'Array along Path']) {
      expect(screen.queryByText(name)).toBeNull()
    }
    openSubmenu('Shape')
    const order = ['Revolve', 'Loft', 'Shell', 'Project', 'Array along Path']
    const positions = order.map((n) => screen.getByText(n))
    for (let i = 1; i < positions.length; i++) {
      expect(positions[i - 1].compareDocumentPosition(positions[i]) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()
    }
    fireEvent.mouseDown(screen.getByText('Revolve'))
    expect(onSelectTool).toHaveBeenLastCalledWith('Revolve')
  })

  it('Tools menu: Deform holds Twist, Bend, Taper, Bend to Path and checks the running mode', (ctx) => {
    requiresPreview(ctx, 'deform')
    const onSelectDeformMode = vi.fn()
    render(
      <MenuBar {...defaultProps} activeTool="Deform" deformMode="taper" onSelectDeformMode={onSelectDeformMode} />,
    )
    fireEvent.click(screen.getByRole('button', { name: /^tools$/i }))
    expect(screen.queryByText('Twist')).toBeNull()
    openSubmenu('Deform')
    expect(screen.getByText('Taper').textContent).toBe('✓Taper')
    expect(screen.getByText('Twist').textContent).toBe('Twist')
    fireEvent.mouseDown(screen.getByText('Bend to Path'))
    expect(onSelectDeformMode).toHaveBeenLastCalledWith('bend-to-path')
  })

  // The accelerator chip is the row's second child; reading the whole row
  // would match the label itself ("Eraser" contains E, "Push/Pull" contains P).
  const accelChip = (label: string) => screen.getByText(label).parentElement?.children[1]?.textContent ?? ''

  it('Tools menu keeps the Push/Pull accelerator P', () => {
    render(<MenuBar {...defaultProps} activeTool="Select" />)
    fireEvent.click(screen.getByRole('button', { name: /^tools$/i }))
    expect(accelChip('Push/Pull')).toBe('P')
  })

  it('Tools menu keeps the Eraser accelerator E in every build', () => {
    render(<MenuBar {...defaultProps} activeTool="Select" />)
    fireEvent.click(screen.getByRole('button', { name: /^tools$/i }))
    expect(accelChip('Eraser')).toBe('E')
  })

  it('Tools menu keeps the Preview accelerator Fillet Shift+F', (ctx) => {
    requiresPreview(ctx, 'fillet')
    render(<MenuBar {...defaultProps} activeTool="Select" />)
    fireEvent.click(screen.getByRole('button', { name: /^tools$/i }))
    expect(accelChip('Fillet')).toMatch(/^(Shift\+F|⇧F)$/)
  })

  it('Object menu: Smooth submenu (Off, 1, 2, 3, Bake Smooth) and Soften Edges… dispatch the palette action ids', (ctx) => {
    requiresPreview(ctx, 'soften')
    const onEditAction = vi.fn()
    render(
      <MenuBar
        {...defaultProps}
        editGates={{ ...openGates, canSmooth: true, canSoften: true, smoothLevel: 2 }}
        onEditAction={onEditAction}
      />,
    )
    const cases: Array<[string, string]> = [
      ['Off', 'smooth-off'], ['1', 'smooth-1'], ['2', 'smooth-2'], ['3', 'smooth-3'],
      ['Bake Smooth', 'bake-smooth'],
    ]
    for (const [label, action] of cases) {
      fireEvent.click(screen.getByRole('button', { name: /^object$/i }))
      openSubmenu('Smooth')
      fireEvent.mouseDown(screen.getByText(label))
      expect(onEditAction).toHaveBeenLastCalledWith(action)
    }
    fireEvent.click(screen.getByRole('button', { name: /^object$/i }))
    fireEvent.mouseDown(screen.getByText('Soften Edges…'))
    expect(onEditAction).toHaveBeenLastCalledWith('soften-edges')
  })

  it("Object ▸ Smooth checks the selection's level and is greyed out without a solid", (ctx) => {
    requiresPreview(ctx, 'smooth', 'soften')
    const onEditAction = vi.fn()
    const { unmount } = render(
      <MenuBar {...defaultProps} editGates={{ ...openGates, canSmooth: true, smoothLevel: 2 }} onEditAction={onEditAction} />,
    )
    fireEvent.click(screen.getByRole('button', { name: /^object$/i }))
    openSubmenu('Smooth')
    expect(screen.getByText('2').textContent).toBe('✓2')
    expect(screen.getByText('Off').textContent).toBe('Off')
    unmount()

    render(<MenuBar {...defaultProps} editGates={{ ...openGates, canSmooth: false }} onEditAction={onEditAction} />)
    fireEvent.click(screen.getByRole('button', { name: /^object$/i }))
    openSubmenu('Smooth')
    fireEvent.mouseDown(screen.getByText('Off'))
    fireEvent.mouseDown(screen.getByText('Bake Smooth'))
    fireEvent.mouseDown(screen.getByText('Soften Edges…'))
    expect(onEditAction).not.toHaveBeenCalled()
  })

  it('Object ▸ Soften Edges… follows canSoften, not canSmooth', (ctx) => {
    requiresPreview(ctx, 'soften')
    const onEditAction = vi.fn()
    render(<MenuBar {...defaultProps} editGates={{ ...openGates, canSmooth: true, canSoften: false }} onEditAction={onEditAction} />)
    fireEvent.click(screen.getByRole('button', { name: /^object$/i }))
    fireEvent.mouseDown(screen.getByText('Soften Edges…'))
    expect(onEditAction).not.toHaveBeenCalled()
  })

  it('Object menu: Smooth and Soften Edges… sit before Make Solid…', (ctx) => {
    requiresPreview(ctx, 'soften')
    render(<MenuBar {...defaultProps} editGates={openGates} />)
    fireEvent.click(screen.getByRole('button', { name: /^object$/i }))
    const soften = screen.getByText('Soften Edges…')
    const smooth = screen.getByText('Smooth')
    const solid = screen.getByText('Make Solid…')
    expect(smooth.compareDocumentPosition(soften) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()
    expect(soften.compareDocumentPosition(solid) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()
  })
})

describe('MenuBar: Edit ▸ Lock and Unlock (OW-1)', () => {
  const closed = { canGroup: false, canUngroup: false, canMakeComponent: false, canPlaceCopy: false, canExplode: false, canMakeUnique: false, canBoolean: false }

  function openEdit(): void {
    fireEvent.click(screen.getByRole('button', { name: /^edit$/i }))
  }

  it('Lock and Unlock ▸ Selected / All follow their gates', () => {
    const onEditAction = vi.fn()
    const { rerender } = render(<MenuBar {...defaultProps} editGates={closed} onEditAction={onEditAction} />)
    openEdit()
    fireEvent.mouseDown(screen.getByText('Lock'))
    expect(onEditAction).not.toHaveBeenCalled()
    rerender(<MenuBar {...defaultProps} editGates={{ ...closed, canLock: true, canUnlock: true, canUnlockAll: true }} onEditAction={onEditAction} />)
    if (screen.queryByText('Lock') === null) openEdit()
    fireEvent.mouseDown(screen.getByText('Lock'))
    expect(onEditAction).toHaveBeenLastCalledWith('edit-lock')
    if (screen.queryByText('Unlock') === null) openEdit()
    openSubmenu('Unlock')
    fireEvent.mouseDown(screen.getByText('Selected'))
    expect(onEditAction).toHaveBeenLastCalledWith('edit-unlock-selected')
    if (screen.queryByText('Unlock') === null) openEdit()
    openSubmenu('Unlock')
    fireEvent.mouseDown(screen.getByText('All'))
    expect(onEditAction).toHaveBeenLastCalledWith('edit-unlock-all')
  })

  it('Unlock stays off when nothing is locked', () => {
    const onEditAction = vi.fn()
    render(<MenuBar {...defaultProps} editGates={{ ...closed, canLock: true, canUnlock: false, canUnlockAll: false }} onEditAction={onEditAction} />)
    openEdit()
    openSubmenu('Unlock')
    fireEvent.mouseDown(screen.getByText('All'))
    fireEvent.mouseDown(screen.getByText('Selected'))
    expect(onEditAction).not.toHaveBeenCalled()
  })
})

