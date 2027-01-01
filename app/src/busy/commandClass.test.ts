/**
 * The busy classification table (`busy/commandClass.ts`): every command id
 * has an explicit class (D3), each family has the class the design gives it
 * (section 5), and `busyBlocks` reads the table (D5).
 */
import { describe, expect, it } from 'vitest'
import { allCommandIds, commandIdSources } from '../test/commandIds'
import { busyBlocks, busyClass, isClassified } from './commandClass'

const CAMERA_TOOLS = [
  'tool-orbit',
  'tool-pan',
  'tool-zoom',
  'tool-position-camera',
  'tool-walk',
  'tool-look-around',
  'tool-zoom-window',
]

/** Section 5, `live`. */
const LIVE = [
  ...CAMERA_TOOLS,
  // Standard views and zoom extents.
  'view-top',
  'view-bottom',
  'view-front',
  'view-back',
  'view-left',
  'view-right',
  'view-iso',
  'view-home',
  'zoom-extents',
  // Projection and Fly.
  'toggle-parallel-projection',
  'toggle-fly',
  // Panel and chrome toggles.
  'toggle-model-info',
  'toggle-object-info',
  'toggle-materials',
  'toggle-components',
  'toggle-tags',
  'toggle-scenes',
  'toggle-changes',
  'toggle-tray',
  'toggle-compact-rail',
  'toggle-dock',
  'toggle-debug-log',
  // Settings, the guide, reports, the palette, the Library, Model Health.
  // Open on Phone is listed live too, but its dialog writes the camera into
  // the document, so D4 decides it (see `byProof` below).
  'open-settings',
  'open-guide',
  'report-bug',
  'sent-reports',
  'open-palette',
  'open-library',
  'open-plugins',
  'toggle-library',
  'model-health',
  'plugin-toolbar:com.example.parts:main',
]

/** Section 5, `blocked`, apart from the tools (derived below). */
const BLOCKED = [
  // Edit and Object verbs.
  'edit-delete',
  'edit-delete-guides',
  'edit-group',
  'edit-ungroup',
  'edit-make-component',
  'edit-place-copy',
  'edit-explode',
  'edit-make-unique',
  'edit-unlink',
  'edit-unlink-all',
  'edit-link-identical-copies',
  'edit-lock',
  'edit-unlock-selected',
  'edit-unlock-all',
  'edit-hide',
  'edit-unhide-last',
  'edit-unhide-all',
  'edit-rename',
  'edit-flip-red',
  'edit-flip-green',
  'edit-flip-blue',
  'edit-union',
  'edit-subtract',
  'edit-intersect',
  'ungroup',
  'make-unique',
  'explode-instance',
  'enter-context',
  'make-solid',
  'smooth-off',
  'smooth-1',
  'smooth-2',
  'smooth-3',
  'bake-smooth',
  'soften-edges',
  'purge-unused',
  // Undo, Redo, the clipboard family.
  'undo',
  'redo',
  'edit-cut',
  'edit-copy',
  'edit-paste',
  'edit-paste-in-place',
  'edit-paste-independent',
  'edit-paste-linked',
  // Selection commands.
  'edit-select-all',
  'edit-select-none',
  'edit-invert-selection',
  'edit-select-all-copies',
  'jump-node:object:1',
  'jump-tag:walls',
  // Scenes and axes.
  'scenes-add',
  'scenes-update',
  'scenes-next',
  'scenes-previous',
  'toggle-axes',
  'reset-axes',
  // Import, 3D Text, library inserts.
  'import',
  'import-image',
  'draw-3d-text',
  'insert-library:chair.hew',
  // The file commands of D23.
  'new',
  'open',
  'revert-to-saved',
  'close',
  'save',
  'save-as',
  'export',
  'print',
  'save-to-library',
  'save-to-library-doc',
  // Plugin items.
  'plugin:com.example.parts:cut-list',
]

describe('the command id scan finds what it claims to', () => {
  it('reads ids from every source', () => {
    const found = new Map(commandIdSources().map((s) => [s.name, s]))
    const least: Array<[source: string, count: number, known: string]> = [
      ['funnel', 140, 'edit-union'],
      ['tools/toolActions.ts', 5, 'tool-chamfer'],
      ['tools/toolRegistry.ts', 35, 'tool-pushpull'],
      ['keymap/defaults.ts', 40, 'edit-delete'],
      ['palette/registry.ts', 70, 'toggle-xray'],
      ['palette/curveEntries.ts', 10, 'bake-smooth'],
      ['i18n/nativeMenu.ts', 100, 'toggle-fly'],
      ['panels/dockLogic.ts', 20, 'edit-unlock-selected'],
    ]
    for (const [name, count, known] of least) {
      const s = found.get(name)
      expect(s, name).toBeDefined()
      expect(s?.ids, name).toContain(known)
      expect(s?.ids.length, name).toBeGreaterThanOrEqual(count)
    }
    expect(found.size).toBe(least.length)
  })

  it('reads the funnel prefix families', () => {
    const prefixes = commandIdSources().find((s) => s.name === 'funnel')?.prefixes
    expect(prefixes?.sort()).toEqual(['insert-library:', 'jump-node:', 'jump-tag:', 'plugin-toolbar:', 'plugin:'])
  })

  it('leaves the shell-only ids out', () => {
    const ids = allCommandIds()
    expect(ids).not.toContain('app-check-updates')
    expect(ids.filter((id) => id.startsWith('win-focus'))).toEqual([])
  })
})

describe('every command id is classified (D3)', () => {
  it('has no id that only falls back to blocked', () => {
    expect(allCommandIds().filter((id) => !isClassified(id))).toEqual([])
  })

  it('answers blocked for an unknown id, and says it is not classified', () => {
    for (const id of ['no-such-command', 'tool-no-such-tool', 'toggle-no-such-thing', 'nofamily:x']) {
      expect(busyClass(id), id).toBe('blocked')
      expect(isClassified(id), id).toBe(false)
    }
  })

  it('classifies a whole prefix family, whatever follows the prefix', () => {
    for (const id of ['plugin:a', 'plugin-toolbar:a:b', 'jump-node:group:7', 'jump-tag:a/b', 'insert-library:x.hew']) {
      expect(isClassified(id), id).toBe(true)
    }
  })
})

describe('class by family (section 5)', () => {
  it.each(LIVE)('%s is live', (id) => {
    expect(isClassified(id)).toBe(true)
    expect(busyClass(id)).toBe('live')
  })

  it.each(BLOCKED)('%s is blocked', (id) => {
    expect(isClassified(id)).toBe(true)
    expect(busyClass(id)).toBe('blocked')
  })

  it('blocks every tool command that is not a camera tool', () => {
    const tools = allCommandIds().filter((id) => id.startsWith('tool-'))
    expect(tools).toEqual(expect.arrayContaining([...CAMERA_TOOLS, 'tool-select', 'tool-axes', 'tool-text']))
    for (const id of tools) {
      expect(busyClass(id), id).toBe(CAMERA_TOOLS.includes(id) ? 'live' : 'blocked')
    }
  })

  it('has no live id outside the families the design names', () => {
    // The display toggles, and Open on Phone, are decided by the live proof
    // (D4), not here.
    const byProof = [
      'open-on-phone',
      'toggle-grid',
      'toggle-guides',
      'toggle-xray',
      'toggle-wireframe',
      'toggle-tangent-edges',
      'toggle-part-axes',
      'toggle-hide-rest',
      'toggle-realistic-materials',
      'toggle-section-active',
      'scenes-transitions',
    ]
    const allowed = new Set([...LIVE, ...byProof])
    const extra = allCommandIds().filter(
      (id) => busyClass(id) === 'live' && !allowed.has(id) && !id.startsWith('plugin-toolbar:'),
    )
    expect(extra).toEqual([])
  })
})

describe('busyBlocks (D5)', () => {
  it('blocks a blocked command only while busy', () => {
    expect(busyBlocks('edit-delete', true)).toBe(true)
    expect(busyBlocks('edit-delete', false)).toBe(false)
  })

  it('never blocks a live command', () => {
    expect(busyBlocks('view-top', true)).toBe(false)
    expect(busyBlocks('view-top', false)).toBe(false)
  })

  it('blocks an unknown command while busy', () => {
    expect(busyBlocks('no-such-command', true)).toBe(true)
    expect(busyBlocks('no-such-command', false)).toBe(false)
  })
})
