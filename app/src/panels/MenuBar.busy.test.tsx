/**
 * Web menu rows while a plugin command holds the document
 * (docs/design/lost-actions.md D10, D11, D22).
 *
 * The rows are not listed here: every menu and submenu is walked, each row is
 * clicked once while the document is free to learn which command it runs, and
 * the expectation for the busy state comes from the command class table.
 */
import { act, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, describe, expect, it } from 'vitest'
import { setBusy } from '../api/busyState'
import { busyBlocks } from '../busy/commandClass'
import { actionAllowed } from '../preview'
import { toolSpec, type ToolName } from '../tools/toolRegistry'
import { MenuBar, type MenuBarProps } from './MenuBar'

const REASON = 'Waiting for Cut List to finish'
const hold = () => act(() => setBusy({ plugin: 'com.example.parts', pluginName: 'Parts', label: 'Cut List', startedAt: 0, cancel: () => {} }))
const release = () => act(() => setBusy(null))

afterEach(() => release())

/** Rows that run no command of the table: the design says nothing about
 *  disabling them, so neither state is asserted. */
const UNCLASSED = new Set(['(exit)', '(clear-recent)', '(shop-mode)'])
/** Shell-only commands, never disabled (D29, section 5). */
const SHELL_ONLY = new Set(['app-check-updates', 'win-focus:other'])

const DEFORM: Record<string, string> = { twist: 'tool-deform-twist', bend: 'tool-deform-bend', taper: 'tool-deform-taper', 'bend-to-path': 'tool-deform-bend-path' }

/** Props with every optional row present; each callback logs the command id
 *  that App would run for it. `open` is whether the selection gates allow. */
function props(log: string[], open: boolean): MenuBarProps {
  const run = (id: string) => () => void log.push(id)
  const gates = {
    canGroup: open, canUngroup: open, canMakeComponent: open, canPlaceCopy: open, canExplode: open, canMakeUnique: open,
    canUnlink: open, canUnlinkAll: open, canLinkSimilar: open, canPromote: open, canFlip: open, canLock: open,
    canUnlock: open, canUnlockAll: open, canHide: open, canUnhideLast: open, canUnhideAll: open, canBoolean: open, canSmooth: open, canSoften: open, smoothLevel: 0,
    canSaveSelectionToLibrary: open, canImport: open, canDrawText: open, hasStructuralSelection: open, clipboardHasContent: open,
  }
  return {
    name: 'Untitled',
    saveState: '',
    onNew: run('new'),
    onOpen: run('open'),
    onSave: run('save'),
    onSaveAs: run('save-as'),
    onRevertToSaved: run('revert-to-saved'),
    revertToSavedDisabled: !open,
    onImport: run('import'),
    onImportImage: run('import-image'),
    onExport: run('export'),
    onPrint: run('print'),
    onSaveToLibrary: run('save-to-library-doc'),
    saveToLibraryDisabled: !open,
    onPurgeUnused: run('purge-unused'),
    onOpenOnPhone: run('open-on-phone'),
    openOnPhoneDisabled: !open,
    onClose: run('close'),
    onExit: run('(exit)'),
    recentFiles: ['/models/shed.hew'],
    onOpenRecent: run('open'),
    onClearRecent: run('(clear-recent)'),
    onUndo: run('undo'),
    onRedo: run('redo'),
    canUndo: open,
    canRedo: open,
    onSelectTool: (name) => void log.push(name === 'Chamfer' ? 'tool-chamfer' : toolSpec(name as ToolName).actionId),
    onSelectDeformMode: (mode) => void log.push(DEFORM[mode]),
    onToggleTray: run('toggle-tray'),
    onToggleCompactRail: run('toggle-compact-rail'),
    onToggleDock: run('toggle-dock'),
    onToggleModelInfo: run('toggle-model-info'),
    onToggleMaterials: run('toggle-materials'),
    onToggleComponents: run('toggle-components'),
    onToggleTags: run('toggle-tags'),
    onToggleScenes: run('toggle-scenes'),
    onToggleChanges: run('toggle-changes'),
    onToggleObjectInfo: run('toggle-object-info'),
    onToggleDebugLog: run('toggle-debug-log'),
    onToggleLibrary: run('toggle-library'),
    onToggleAxes: run('toggle-axes'),
    onTogglePartAxes: run('toggle-part-axes'),
    onToggleHideRestOfModel: run('toggle-hide-rest'),
    onToggleRealisticMaterials: run('toggle-realistic-materials'),
    onResetAxes: run('reset-axes'),
    onToggleGrid: run('toggle-grid'),
    onToggleXray: run('toggle-xray'),
    onToggleWireframe: run('toggle-wireframe'),
    onToggleGuides: run('toggle-guides'),
    onToggleTangentEdges: run('toggle-tangent-edges'),
    onDeleteGuides: run('edit-delete-guides'),
    sectionPlaneExists: open,
    onToggleSectionActive: run('toggle-section-active'),
    onDelete: run('edit-delete'),
    onEditAction: (id) => void log.push(id),
    copiesLinked: false,
    editGates: gates,
    onZoomExtents: run('zoom-extents'),
    onScenesAdd: run('scenes-add'),
    onScenesUpdate: run('scenes-update'),
    sceneUpdateEnabled: open,
    onScenesNext: run('scenes-next'),
    onScenesPrevious: run('scenes-previous'),
    scenesNavEnabled: open,
    onToggleSceneTransitions: run('scenes-transitions'),
    onDrawText: run('draw-3d-text'),
    onStandardView: (view) => void log.push(`view-${view}`),
    onHomeView: run('view-home'),
    onToggleParallelProjection: run('toggle-parallel-projection'),
    onToggleFly: run('toggle-fly'),
    windowList: [{ label: 'other', title: 'Other — Hew', focused: false }],
    onFocusWindow: (label) => void log.push(`win-focus:${label}`),
    onOpenSettings: run('open-settings'),
    onReportBug: run('report-bug'),
    onSentReports: run('sent-reports'),
    onCheckForUpdates: run('app-check-updates'),
    onEnterShopMode: run('(shop-mode)'),
    onOpenGuide: run('open-guide'),
    onOpenPalette: run('open-palette'),
    viewToolbars: { label: 'Toolbars', items: [{ key: 'a/main', label: 'A toolbar', checked: true }] },
    onToggleViewToolbar: (key) => void log.push(`plugin-toolbar:${key}`),
  }
}

const MENUS = ['File', 'Edit', 'Object', 'View', 'Camera', 'Draw', 'Tools', 'Window', 'Help'] as const

const children = (el: Element) => Array.from(el.children) as HTMLElement[]
const isSubmenu = (el: Element) => el.querySelector(':scope > div > .hew-flip-icon') !== null
const isRow = (el: HTMLElement) => el.style.cursor !== '' && el.tagName === 'DIV'
const labelOf = (row: Element) => (row.firstElementChild?.textContent ?? '').replace('✓', '')

/** The open panel of top menu `menu`, opening it if it is closed. */
function panelOf(menu: string): HTMLElement {
  const trigger = screen.getByRole('button', { name: menu })
  const wrapper = trigger.parentElement as HTMLElement
  if (wrapper.querySelector(':scope > div') === null) fireEvent.click(trigger)
  return wrapper.querySelector(':scope > div') as HTMLElement
}

interface Row {
  path: string
  el: HTMLElement
}

/** Every command row under `panel`, submenus hovered open. */
function rowsIn(panel: HTMLElement, prefix: string): Row[] {
  return children(panel).flatMap((child): Row[] => {
    if (isSubmenu(child)) {
      const name = labelOf(child.children[0])
      fireEvent.mouseEnter(child)
      return rowsIn(child.children[1] as HTMLElement, `${prefix} > ${name}`)
    }
    return isRow(child) ? [{ path: `${prefix} > ${labelOf(child)}`, el: child }] : []
  })
}

const rowsOf = (menu: string) => rowsIn(panelOf(menu), menu)
const rowAt = (menu: string, path: string): HTMLElement => {
  const found = rowsOf(menu).find((r) => r.path === path)
  if (found === undefined) throw new Error(`no row ${path}`)
  return found.el
}

/** Which command each row of `menu` runs, learned by clicking it while free. */
function commandsOf(menu: string, log: string[]): { path: string; id: string }[] {
  return rowsOf(menu)
    .map((r) => r.path)
    .map((path) => {
      log.length = 0
      fireEvent.mouseDown(rowAt(menu, path))
      expect(log, `${path} runs one command while free`).toHaveLength(1)
      return { path, id: log[0] }
    })
}

const blocked = (id: string) => !UNCLASSED.has(id) && !SHELL_ONLY.has(id) && busyBlocks(id, true)

/** What is wrong with each row while busy; empty when all is as designed. */
function busyFaults(menu: string, commands: { path: string; id: string }[], log: string[]): string[] {
  const faults: string[] = []
  for (const { path, id } of commands) {
    if (UNCLASSED.has(id)) continue
    const row = rowAt(menu, path)
    const title = row.getAttribute('title')
    const greyed = row.style.cursor === 'default'
    log.length = 0
    fireEvent.mouseDown(row)
    if (blocked(id)) {
      if (!greyed || log.length !== 0) faults.push(`${path} [${id}]: not disabled`)
      if (title !== REASON) faults.push(`${path} [${id}]: title is ${String(title)}`)
    } else {
      if (greyed || log.length !== 1) faults.push(`${path} [${id}]: live row does not run`)
      if (title === REASON) faults.push(`${path} [${id}]: live row shows the busy reason`)
    }
  }
  return faults
}

describe('web menu rows while the document is held (D11)', () => {
  it('walks a menu bar that holds blocked and live commands alike (the walk is not vacuous)', () => {
    const log: string[] = []
    render(<MenuBar {...props(log, true)} />)
    const ids = MENUS.flatMap((m) => commandsOf(m, log).map((c) => c.id))
    expect(ids).toEqual(
      expect.arrayContaining(['new', 'open', 'save', 'edit-copy', 'edit-paste-linked', 'edit-unlock-all', 'edit-union', 'scenes-next', 'tool-pushpull', 'draw-3d-text', 'view-top', 'toggle-grid', 'plugin-toolbar:a/main']),
    )
    // Deform is a Preview feature: its row exists only where the wall lets it.
    if (actionAllowed('tool-deform-bend')) expect(ids).toContain('tool-deform-bend')
    expect(ids.filter(blocked).length).toBeGreaterThan(60)
    expect(ids.filter((id) => !UNCLASSED.has(id) && !blocked(id)).length).toBeGreaterThan(25)
  })

  it.each(MENUS)('%s: each blocked row is disabled with the reason, each live row runs', (menu) => {
    const log: string[] = []
    render(<MenuBar {...props(log, true)} />)
    const commands = commandsOf(menu, log)
    hold()
    expect(busyFaults(menu, commands, log)).toEqual([])
  })

  it.each(MENUS)('%s: a row already disabled for its own reason shows the busy reason (D10)', (menu) => {
    const log: string[] = []
    const view = render(<MenuBar {...props(log, true)} />)
    const commands = commandsOf(menu, log)
    view.rerender(<MenuBar {...props(log, false)} />)
    hold()
    const wrong = commands
      .filter((c) => blocked(c.id))
      .filter((c) => rowAt(menu, c.path).getAttribute('title') !== REASON)
      .map((c) => `${c.path} [${c.id}]`)
    expect(wrong).toEqual([])
  })

  it.each(MENUS)('%s: an open menu greys and restores in place', (menu) => {
    const log: string[] = []
    render(<MenuBar {...props(log, true)} />)
    const commands = commandsOf(menu, log)
    const rows = rowsOf(menu)
    const state = () => rows.map((r) => ({ path: r.path, title: r.el.getAttribute('title'), cursor: r.el.style.cursor }))
    const free = state()
    hold()
    expect(rows.every((r) => r.el.isConnected)).toBe(true)
    const idOf = new Map(commands.map((c) => [c.path, c.id]))
    for (const row of state()) {
      if (!blocked(idOf.get(row.path) as string)) continue
      expect(row, row.path).toEqual({ path: row.path, title: REASON, cursor: 'default' })
    }
    release()
    expect(state()).toEqual(free)
  })

  it('disables the recent files with the reason, in a submenu that still opens (D22)', () => {
    const log: string[] = []
    render(<MenuBar {...props(log, true)} />)
    hold()
    const row = rowAt('File', 'File > Open Recent > shed.hew')
    expect(row).toHaveAttribute('title', REASON)
    fireEvent.mouseDown(row)
    expect(log).toEqual([])
  })
})
