/**
 * Native-menu parity — a test-time drift check between the app's tool
 * registry and the Tauri shell's hand-built native menu.
 *
 * The two live in different languages with no shared source of truth: the
 * registry (`tools/toolRegistry.ts`) and `TOOL_MENU_IDS` (App.tsx) are
 * TypeScript, while the macOS menu is built item by item in
 * `shells/tauri/src-tauri/src/main.rs`. Follow Me shipped wired into the
 * dispatcher but missing from the native Tools submenu — exactly the drift
 * this test now catches by scraping the Rust source for each menu id
 * (`check_item(handle, …, "tool-…", …)`) and for the id's dispatch arm.
 *
 * A source scrape is deliberately chosen over nothing: a genuine
 * compile-time check would need the id list shared across the Rust/TS
 * boundary (codegen), which isn't worth the machinery for a short, stable
 * list. If the shell file moves, update MAIN_RS below — the failure message
 * says so.
 */

import { readFileSync } from 'node:fs'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { describe, expect, it } from 'vitest'
import { TOOL_MENU_IDS, DEFORM_MENU_IDS } from './App'
import { TOOLS } from './tools/toolRegistry'
import { dockVerbsFor } from './panels/dockLogic'
import { paletteEntries } from './palette/registry'
import { NATIVE_MENU_LABELS } from './i18n/nativeMenu'
import { PSEUDO_LOCALE, SHIPPED_LOCALES } from './i18n/locales'
import { NATIVE_ALIASES, NATIVE_COMMANDS, JS_FIRST, PINNED_NATIVE_CHORDS } from './keymap/nativeMenu'
import { chordToAccelerator, parseChord } from './keymap/chord'
import { actionOffered } from './curveActions'
import { isClassified } from './busy/commandClass'

const MAIN_RS = resolve(
  dirname(fileURLToPath(import.meta.url)),
  '../../shells/tauri/src-tauri/src/main.rs',
)
const MENU_BAR_TSX = resolve(dirname(fileURLToPath(import.meta.url)), './panels/MenuBar.tsx')

describe('native menu parity', () => {
  const source = readFileSync(MAIN_RS, 'utf8')

  it('TOOL_MENU_IDS covers every registry tool', () => {
    const missing = TOOLS.filter((t) => TOOL_MENU_IDS[t] === undefined)
    expect(missing, 'tools with no native menu id mapping').toEqual([])
  })

  it('every mapped menu id is built as a native menu item', () => {
    // check_item's first string literal is the item id; an id that never
    // appears as a literal was never built into any submenu.
    const missing = Object.entries(TOOL_MENU_IDS)
      .filter(([, id]) => !source.includes(`"${id}"`))
      .map(([tool, id]) => `${tool} (${id})`)
    expect(
      missing,
      `native menu items missing from ${MAIN_RS} — add the check_item + submenu entry (and its dispatch arm)`,
    ).toEqual([])
  })

  it('every mapped menu id has a dispatch arm forwarding to the app', () => {
    // The shell maps native menu ids onto menuActionRef payloads in a match
    // block (`"tool-…" => "tool-…"`). An item without an arm renders but
    // does nothing when clicked.
    const missing = Object.values(TOOL_MENU_IDS).filter(
      (id) => !new RegExp(`"${id}"\\s*=>\\s*"`).test(source),
    )
    expect(missing, 'native menu ids with no dispatch arm').toEqual([])
  })

  it('every built menu item is actually attached to a submenu', () => {
    // Building the item is not showing it: `let tool_x = check_item(…)?;`
    // creates a floating item that only a later `.item(&tool_x)` puts into
    // a SubmenuBuilder chain. Dropping just the attachment line leaves the
    // id string (and the dispatch arm) in the file, so the two scrapes
    // above stay green while the item silently vanishes from the menu —
    // extract each id's binding variable and require its attachment.
    //
    // Most tool ids bind via `check_item` (the active-tool radio group);
    // Zoom Window is the one exception — a plain, non-checkable
    // `MenuItemBuilder::with_id(…)` build, because that mode always springs
    // back to Select right after its drag and a persistent checkmark would
    // be misleading (matches the web MenuBar's plain item for it). Either
    // binding shape is accepted here; both still must be attached.
    const missing: string[] = []
    for (const [tool, id] of Object.entries(TOOL_MENU_IDS)) {
      const binding =
        new RegExp(`let\\s+(\\w+)\\s*=\\s*check_item\\([^;]*?"${id}"`, 's').exec(source) ??
        new RegExp(`let\\s+(\\w+)\\s*=\\s*(?:MenuItemBuilder::with_id\\(\\s*|gated_item\\(\\s*handle,\\s*&mut \\w+,\\s*)"${id}"`, 's').exec(source)
      expect(binding, `no check_item/MenuItemBuilder binding found for ${tool} (${id})`).not.toBeNull()
      const variable = (binding as RegExpExecArray)[1]
      if (!source.includes(`.item(&${variable})`)) {
        missing.push(`${tool} (${id} -> ${variable})`)
      }
    }
    expect(missing, 'menu items built but never attached to a SubmenuBuilder chain').toEqual([])
  })

  it("Deform's four mode entries are each built, attached to the Tools menu, and dispatched", () => {
    // Deform is one tool (`TOOL_MENU_IDS.Deform` is its Twist entry) with a
    // radio item per mode; the other three are not in TOOL_MENU_IDS, so the
    // checks above would never notice one going missing.
    for (const [mode, id] of Object.entries(DEFORM_MENU_IDS)) {
      const binding = new RegExp(`let\\s+(\\w+)\\s*=\\s*check_item\\([^;]*?"${id}"`, 's').exec(source)
      expect(binding, `no check_item binding for Deform ${mode} (${id})`).not.toBeNull()
      expect(source.includes(`.item(&${(binding as RegExpExecArray)[1]})`), `${id} is never attached`).toBe(true)
      expect(new RegExp(`"${id}"\\s*=>\\s*"`).test(source), `${id} has no dispatch arm`).toBe(true)
    }
  })

  it('offers no standalone Field of View item on the native menu (camera-playtest2.md §2 — removed, not hidden)', () => {
    // A positive absence check, not a loosened/dropped assertion — Kurt's
    // playtest call was to remove the item entirely (fov stays reachable
    // only through Zoom's typed entry and Shift-drag/wheel). Checks BOTH
    // the id (`cam-field-of-view`) and the human label, so a re-add under
    // either spelling fails this test.
    expect(source).not.toContain('cam-field-of-view')
    expect(source).not.toContain('Field of View')
  })
})

/**
 * "3D Text…" discoverability (playtest finding 1): it is a one-off dialog
 * action, not a toggleable tool, so it is deliberately outside
 * `TOOL_MENU_IDS`/`TOOLS`/the checks above — those are scoped to the
 * persistent, checkable tool set. It shipped reachable only from the
 * command palette (`registry.ts`); this pins it onto every surface a
 * sibling Draw-menu tool lives on, the same way the tool-parity suite
 * above pins toggleable tools.
 */
describe('3D Text one-off action parity (not a TOOL_REGISTRY tool)', () => {
  const mainRsSource = readFileSync(MAIN_RS, 'utf8')
  const menuBarSource = readFileSync(MENU_BAR_TSX, 'utf8')
  const id = 'draw-3d-text'

  it('is built as a native menu item, attached to a submenu, with a dispatch arm', () => {
    // Built via `gated_item` (not a bare MenuItemBuilder): 3D Text refuses
    // while an explode session is open (ExplodeSessionScope), so the native
    // item registers in the gated map for sync_menu_state to disable —
    // matching the web MenuBar/palette gating.
    const binding = new RegExp(
      // A plain, gated, or macOS-aware (`edit_item`) binding — Paste's is a
      // platform `if` that picks the native item on macOS.
      `let\\s+(\\w+)[^=]*=\\s*(?:if[^{]*\\{[^}]*\\}\\s*else\\s*\\{\\s*)?(?:MenuItemBuilder::with_id\\(\\s*"${id}"|(?:gated_item|edit_item)\\(\\s*handle,\\s*&mut \\w+,\\s*"${id}")`,
    ).exec(mainRsSource)
    expect(binding, `no menu-item binding (with_id or gated_item) found for ${id}`).not.toBeNull()
    const variable = (binding as RegExpExecArray)[1]
    expect(
      mainRsSource.includes(`.item(&${variable})`),
      `${id} (-> ${variable}) is built but never attached to a SubmenuBuilder chain`,
    ).toBe(true)
    expect(
      new RegExp(`"${id}"\\s*=>\\s*"`).test(mainRsSource),
      `${id} has no dispatch arm forwarding it to the app`,
    ).toBe(true)
  })

  it('is offered from the web MenuBar\'s Draw menu', () => {
    expect(menuBarSource.includes('3D Text…')).toBe(true)
    expect(menuBarSource.includes('onDrawText')).toBe(true)
  })

  it('is offered from the empty-selection dock\'s DRAW verb row', () => {
    const ids = dockVerbsFor('empty').map((v) => v.id)
    expect(ids).toContain(id)
  })

  it('is offered from the command palette', () => {
    const ids = paletteEntries().map((e) => e.id)
    expect(ids).toContain(id)
  })
})

describe('native menu parity — non-tool commands', () => {
  // Reset Axes (tool-parity §4) shipped as a web-only MenuBar item with a
  // direct callback prop — unreachable on macOS, which renders the native
  // menu exclusively and never falls back to the in-app MenuBar. Not a
  // TOOL_MENU_IDS entry (it isn't a tool radio-group member), so it needs
  // its own drift check, mirroring the three checks above: built as a
  // native item, attached to its submenu, and given a dispatch arm.
  const source = readFileSync(MAIN_RS, 'utf8')
  const NON_TOOL_MENU_ACTIONS: Record<string, string> = {
    'reset-axes': 'view-reset-axes',
    // File ▸ Print… (docs/design/printing.md §11) — ⌘P native accelerator.
    print: 'file-print',
    // Help ▸ Hew Help — opens the online user guide via the opener plugin.
    'open-guide': 'help-guide',
  }

  it('every mapped id is built as a native menu item (plain MenuItemBuilder — not checkable)', () => {
    const missing = Object.entries(NON_TOOL_MENU_ACTIONS)
      .filter(([, id]) => !source.includes(`"${id}"`))
      .map(([action, id]) => `${action} (${id})`)
    expect(missing, `native menu items missing from ${MAIN_RS}`).toEqual([])
  })

  it('every mapped id has a dispatch arm forwarding to the app', () => {
    const missing = Object.entries(NON_TOOL_MENU_ACTIONS).filter(
      ([action, id]) => !new RegExp(`"${id}"\\s*=>\\s*"${action}"`).test(source),
    )
    expect(missing, 'native menu ids with no dispatch arm to their action').toEqual([])
  })

  it('every built item is attached to a submenu', () => {
    const missing: string[] = []
    for (const [action, id] of Object.entries(NON_TOOL_MENU_ACTIONS)) {
      const binding = new RegExp(
        `let\\s+(\\w+)\\s*=\\s*(?:MenuItemBuilder::with_id\\(\\s*|gated_item\\(\\s*handle,\\s*&mut \\w+,\\s*)"${id}"`,
        's',
      ).exec(source)
      expect(binding, `no MenuItemBuilder binding found for ${action} (${id})`).not.toBeNull()
      const variable = (binding as RegExpExecArray)[1]
      if (!source.includes(`.item(&${variable})`)) {
        missing.push(`${action} (${id} -> ${variable})`)
      }
    }
    expect(missing, 'menu items built but never attached to a SubmenuBuilder chain').toEqual([])
  })
})

/**
 * File ▸ Revert to Saved: a GATED native item (enabled only with a file and
 * unsaved changes, pushed by sync_menu_state) beside Save As, mirrored by the
 * web MenuBar's item and handled by App's menu-action switch.
 */
describe('Revert to Saved menu item parity', () => {
  const source = readFileSync(MAIN_RS, 'utf8')
  const menuBarSource = readFileSync(MENU_BAR_TSX, 'utf8')
  const appSource = readFileSync(resolve(dirname(fileURLToPath(import.meta.url)), './App.tsx'), 'utf8')

  it('file-revert is a gated native item, attached right after Save As, dispatching to revert-to-saved', () => {
    const binding = /let\s+(\w+)\s*=\s*gated_item\(\s*handle,\s*&mut \w+,\s*"file-revert",\s*lbl!\("file-revert"\)/.exec(source)
    expect(binding, 'no gated_item binding found for file-revert').not.toBeNull()
    const variable = (binding as RegExpExecArray)[1]
    expect(
      new RegExp(`\\.item\\(&file_save_as\\)\\s*\\.item\\(&${variable}\\)`).test(source),
      'file-revert is not attached right after Save As',
    ).toBe(true)
    expect(/"file-revert"\s*=>\s*"revert-to-saved"/.test(source)).toBe(true)
  })

  it('is offered from the web MenuBar and handled by the app', () => {
    expect(menuBarSource.includes('Revert to Saved')).toBe(true)
    expect(appSource.includes("case 'revert-to-saved'")).toBe(true)
    expect(appSource.includes("'file-revert'")).toBe(true)
  })
})

/**

 * True Curves organization (docs/design/true-curves-ui-organization.md): the
 * Tools menu's Shape and Deform submenus and the Object menu's Smooth
 * submenu and Soften Edges… must exist on the native menu exactly as on the
 * web one — same members, same order, every item attached and dispatched.
 */
describe('native menu parity — Tools and Object menu organization', () => {
  const source = readFileSync(MAIN_RS, 'utf8')

  /** The `.item(&x)` / `.separator()` chain of the SubmenuBuilder bound to
   *  `let <name> = SubmenuBuilder::with_id(handle, "<id>", ...)`, as variable names
   *  with '-' for separators. */
  function chainOf(variable: string): string[] {
    const start = new RegExp(`let ${variable} =\\s*SubmenuBuilder::with_id\\(`).exec(source)?.index ?? -1
    expect(start, `no SubmenuBuilder bound to ${variable}`).toBeGreaterThanOrEqual(0)
    const end = source.indexOf('.build()?', start)
    const chain = source.slice(start, end)
    return [...chain.matchAll(/\.item\(&(\w+)\)|\.separator\(\)/g)].map((m) => m[1] ?? '-')
  }

  it('Tools menu: SketchUp order, with Shape and Deform as submenus', () => {
    expect(chainOf('tools_menu')).toEqual([
      'tool_select', 'tool_eraser', 'tool_paint', 'tool_position_texture', '-',
      'tool_move', 'tool_rotate', 'tool_scale', 'tool_flip', '-',
      'tool_pushpull', 'tool_follow_me', 'tool_offset', 'tool_fillet', 'tool_chamfer', '-',
      'shape_menu', 'deform_menu', '-',
      'tool_slice', 'tool_edit_vertex', '-',
      'tool_tape_measure', 'tool_protractor', 'tool_dimension', 'tool_text', '-',
      'tool_axes', 'tool_section_plane',
    ])
    expect(chainOf('shape_menu')).toEqual([
      'tool_revolve', 'tool_loft', 'tool_shell', 'tool_project', '-', 'tool_path_array',
    ])
    expect(chainOf('deform_menu')).toEqual([
      'tool_deform_twist', 'tool_deform_bend', 'tool_deform_taper', 'tool_deform_bend_path',
    ])
    expect(source).toContain('"submenu:shape"')
    expect(source).toContain('"submenu:deform"')
  })

  it('Object menu: Smooth submenu and Soften Edges… come before Make Solid…', () => {
    const object = chainOf('object_menu')
    expect(object.slice(object.indexOf('edit_intersect'))).toEqual([
      'edit_intersect', '-', 'object_smooth_menu', 'object_soften_edges', '-', 'object_make_solid', 'object_model_health',
    ])
    expect(chainOf('object_smooth_menu')).toEqual([
      'object_smooth_off', 'object_smooth_1', 'object_smooth_2', 'object_smooth_3', '-', 'object_bake_smooth',
    ])
  })

  it("the Smooth entries are check items (so the selection's level syncs) and dispatch the palette's action ids", () => {
    const arms: Array<[string, string]> = [
      ['object-smooth-off', 'smooth-off'],
      ['object-smooth-1', 'smooth-1'],
      ['object-smooth-2', 'smooth-2'],
      ['object-smooth-3', 'smooth-3'],
      ['object-bake-smooth', 'bake-smooth'],
      ['object-soften-edges', 'soften-edges'],
    ]
    for (const [id, action] of arms) {
      expect(new RegExp(`"${id}"\\s*=>\\s*"${action}"`).test(source), `${id} has no dispatch arm to ${action}`).toBe(true)
    }
    for (const id of ['object-smooth-off', 'object-smooth-1', 'object-smooth-2', 'object-smooth-3']) {
      expect(new RegExp(`check_item\\([^;]*?"${id}"`, 's').test(source), `${id} is not a check item`).toBe(true)
    }
  })

  it('App syncs the Smooth check marks and enabled state for those native ids', () => {
    const appSource = readFileSync(resolve(dirname(fileURLToPath(import.meta.url)), './App.tsx'), 'utf8')
    // The ids must be KEYS of the `enabled` map literal (a mention anywhere
    // else in App.tsx, such as a comment or a dispatch case, must not count).
    const enabledBody = /const enabled: Record<string, boolean> = \{([\s\S]*?)\n    \}\n/.exec(appSource)?.[1]
    expect(enabledBody, 'App.tsx has no `enabled` map literal for sync_menu_state').toBeDefined()
    for (const id of [
      'object-smooth-off', 'object-smooth-1', 'object-smooth-2', 'object-smooth-3',
      'object-bake-smooth', 'object-soften-edges',
    ]) {
      expect(
        new RegExp(`^\\s*'${id}':\\s*menuGates\\?\\.\\w+`, 'm').test(enabledBody as string),
        `${id} is not a key of the enabled map pushed by sync_menu_state`,
      ).toBe(true)
    }
    // The four level ids are written to the `checked` map by one loop over
    // exactly [0, 1, 2, 3]; dropping a level from the list drops its check.
    expect(
      /for \(const level of \[0, 1, 2, 3\]\) \{\s*checked\[`object-smooth-\$\{level === 0 \? 'off' : level\}`\]\s*=/.test(appSource),
      'the Smooth levels (off, 1, 2, 3) are not all written into the checked map',
    ).toBe(true)
  })
})

/**
 * Library effort: Window ▸ Library (a CHECKABLE item — the dialog's open/
 * closed state, like the other panes on that menu) and File ▸ Save to
 * Library… (a plain item) — two different binding shapes, so this gets its
 * own block rather than folding into `NON_TOOL_MENU_ACTIONS` above (which
 * hardcodes the plain-`MenuItemBuilder` shape and would false-negative on
 * win-library's `check_item` binding).
 */
describe('Library menu items parity (Window ▸ Library, File ▸ Save to Library…)', () => {
  const source = readFileSync(MAIN_RS, 'utf8')
  const menuBarSource = readFileSync(MENU_BAR_TSX, 'utf8')

  it('win-library is built via check_item, attached to a submenu, and dispatches to toggle-library', () => {
    const binding = new RegExp(`let\\s+(\\w+)\\s*=\\s*check_item\\([^;]*?"win-library"`, 's').exec(source)
    expect(binding, 'no check_item binding found for win-library').not.toBeNull()
    const variable = (binding as RegExpExecArray)[1]
    expect(
      source.includes(`.item(&${variable})`),
      'win-library is built but never attached to a SubmenuBuilder chain',
    ).toBe(true)
    expect(
      /"win-library"\s*=>\s*"toggle-library"/.test(source),
      'win-library has no dispatch arm to toggle-library',
    ).toBe(true)
  })

  it('file-save-to-library is built as a plain item, attached to a submenu, and dispatches to save-to-library-doc', () => {
    const binding = new RegExp(
      `let\\s+(\\w+)\\s*=\\s*(?:MenuItemBuilder::with_id\\(\\s*|gated_item\\(\\s*handle,\\s*&mut \\w+,\\s*)"file-save-to-library"`,
      's',
    ).exec(source)
    expect(binding, 'no MenuItemBuilder binding found for file-save-to-library').not.toBeNull()
    const variable = (binding as RegExpExecArray)[1]
    expect(
      source.includes(`.item(&${variable})`),
      'file-save-to-library is built but never attached to a SubmenuBuilder chain',
    ).toBe(true)
    expect(
      /"file-save-to-library"\s*=>\s*"save-to-library-doc"/.test(source),
      'file-save-to-library has no dispatch arm to save-to-library-doc',
    ).toBe(true)
  })

  it('is offered from the web MenuBar (File ▸ Save to Library…, Window ▸ Library)', () => {
    expect(menuBarSource.includes('Save to Library…')).toBe(true)
    expect(menuBarSource.includes('onSaveToLibrary')).toBe(true)
    expect(menuBarSource.includes('onToggleLibrary')).toBe(true)
  })
})

/**
 * v1.1 assets lane: the Components panel toggle (View ▸ Components, a
 * checkable pane toggle like win-materials/win-tags) and File ▸ Purge
 * Unused… (a plain item like file-save-to-library) — same two binding
 * shapes as the Library block above, pinned separately since they're a
 * different feature.
 */
describe('Components/Purge Unused menu items parity (v1.1 assets lane)', () => {
  const source = readFileSync(MAIN_RS, 'utf8')
  const menuBarSource = readFileSync(MENU_BAR_TSX, 'utf8')

  it('win-components is built via check_item, attached to a submenu, and dispatches to toggle-components', () => {
    const binding = new RegExp(`let\\s+(\\w+)\\s*=\\s*check_item\\([^;]*?"win-components"`, 's').exec(source)
    expect(binding, 'no check_item binding found for win-components').not.toBeNull()
    const variable = (binding as RegExpExecArray)[1]
    expect(
      source.includes(`.item(&${variable})`),
      'win-components is built but never attached to a SubmenuBuilder chain',
    ).toBe(true)
    expect(
      /"win-components"\s*=>\s*"toggle-components"/.test(source),
      'win-components has no dispatch arm to toggle-components',
    ).toBe(true)
  })

  it('file-purge-unused is built as a plain item, attached to a submenu, and dispatches to purge-unused', () => {
    const binding = new RegExp(
      `let\\s+(\\w+)\\s*=\\s*(?:MenuItemBuilder::with_id\\(\\s*|gated_item\\(\\s*handle,\\s*&mut \\w+,\\s*)"file-purge-unused"`,
      's',
    ).exec(source)
    expect(binding, 'no MenuItemBuilder binding found for file-purge-unused').not.toBeNull()
    const variable = (binding as RegExpExecArray)[1]
    expect(
      source.includes(`.item(&${variable})`),
      'file-purge-unused is built but never attached to a SubmenuBuilder chain',
    ).toBe(true)
    expect(
      /"file-purge-unused"\s*=>\s*"purge-unused"/.test(source),
      'file-purge-unused has no dispatch arm to purge-unused',
    ).toBe(true)
  })

  it('is offered from the web MenuBar (View ▸ Components, File ▸ Purge Unused…)', () => {
    expect(menuBarSource.includes('Components')).toBe(true)
    expect(menuBarSource.includes('onToggleComponents')).toBe(true)
    expect(menuBarSource.includes('Purge Unused…')).toBe(true)
    expect(menuBarSource.includes('onPurgeUnused')).toBe(true)
  })
})

/**
 * Copy/Cut/Paste/Paste In Place (v1.1-cycle.md Lane D) — gated `MenuItemBuilder`
 * items (macOS-only accelerators; App.tsx's keydown effect owns the keyboard
 * path on both platforms — see the comment beside `edit_delete` in main.rs), each
 * built, attached, dispatched, and offered from the web MenuBar's Edit menu.
 */
describe('Copy/Cut/Paste/Paste In Place menu parity', () => {
  const source = readFileSync(MAIN_RS, 'utf8')
  const menuBarSource = readFileSync(MENU_BAR_TSX, 'utf8')
  const IDS: Record<string, string> = {
    'edit-cut': 'edit-cut',
    'edit-copy': 'edit-copy',
    'edit-paste': 'edit-paste',
    'edit-paste-in-place': 'edit-paste-in-place',
  }

  it('every id is built via gated_item, attached to a submenu, and has a dispatch arm', () => {
    for (const [action, id] of Object.entries(IDS)) {
      // A `gated_item` binding, the macOS-aware `edit_item` one, or (Paste)
      // the platform `if` that picks the native item on macOS.
      const binding = new RegExp(
        `let\\s+(\\w+)[^=]*=\\s*(?:if[^{]*\\{[^}]*\\}\\s*else\\s*\\{\\s*)?(?:gated_item|edit_item)\\([^;]*?"${id}"`,
        's',
      ).exec(source)
      expect(binding, `no gated_item/edit_item binding found for ${action} (${id})`).not.toBeNull()
      const variable = (binding as RegExpExecArray)[1]
      expect(
        source.includes(`.item(&${variable})`),
        `${action} (${id} -> ${variable}) is built but never attached to a SubmenuBuilder chain`,
      ).toBe(true)
      expect(
        new RegExp(`"${id}"\\s*=>\\s*"${action}"`).test(source),
        `${action} (${id}) has no dispatch arm forwarding it to the app`,
      ).toBe(true)
    }
  })

  it('is offered from the web MenuBar\'s Edit menu with the right gates', () => {
    expect(menuBarSource).toContain('label={t`Cut`}')
    expect(menuBarSource).toContain('label={t`Copy`}')
    expect(menuBarSource).toContain('label={t`Paste`}')
    expect(menuBarSource).toContain('label={t`Paste In Place`}')
    expect(menuBarSource).toContain('hasStructuralSelection')
    expect(menuBarSource).toContain('clipboardHasContent')
  })

  it('is offered from the command palette with the matching gates', () => {
    const entries = paletteEntries()
    const byId = new Map(entries.map((e) => [e.id, e]))
    expect(byId.get('edit-cut')?.gate).toBe('hasStructuralSelection')
    expect(byId.get('edit-copy')?.gate).toBe('hasStructuralSelection')
    expect(byId.get('edit-paste')?.gate).toBe('clipboardHasContent')
    expect(byId.get('edit-paste-in-place')?.gate).toBe('clipboardHasContent')
  })
})

/**
 * View ▸ Compact Tool Rail, Tray, and Contextual Dock: checkable items like
 * the pane toggles, placed ahead of them, with no accelerators (layout
 * choices, not worth a reserved chord), and check marks pushed through
 * sync_menu_state by App.tsx.
 */
describe('Compact Tool Rail / Tray / Contextual Dock menu items parity', () => {
  const source = readFileSync(MAIN_RS, 'utf8')
  const menuBarSource = readFileSync(MENU_BAR_TSX, 'utf8')
  const appSource = readFileSync(resolve(dirname(fileURLToPath(import.meta.url)), './App.tsx'), 'utf8')

  it.each([
    ['view-compact-rail', 'toggle-compact-rail'],
    ['view-tray', 'toggle-tray'],
    ['view-dock', 'toggle-dock'],
  ])('%s is built via check_item, attached to a submenu, dispatches to %s, and is synced', (id, action) => {
    const binding = new RegExp(`let\\s+(\\w+)\\s*=\\s*check_item\\([^;]*?"${id}"`, 's').exec(source)
    expect(binding, `no check_item binding found for ${id}`).not.toBeNull()
    const variable = (binding as RegExpExecArray)[1]
    expect(source.includes(`.item(&${variable})`), `${id} is built but never attached to a SubmenuBuilder chain`).toBe(true)
    expect(new RegExp(`"${id}"\\s*=>\\s*"${action}"`).test(source), `${id} has no dispatch arm to ${action}`).toBe(true)
    expect(appSource.includes(`'${id}':`), `App.tsx never pushes ${id}'s check mark through sync_menu_state`).toBe(true)
  })

  it.each(['view-compact-rail', 'view-tray', 'view-dock'])('%s takes no accelerator', (id) => {
    expect(new RegExp(`check_item\\([^;]*?"${id}",[^;]*?None,\\s*None,?\\s*\\)`, 's').test(source)).toBe(true)
  })

  it('is offered from the web MenuBar', () => {
    expect(menuBarSource.includes('label={t`Compact Tool Rail`}')).toBe(true)
    expect(menuBarSource.includes('label={t`Tray`}')).toBe(true)
    expect(menuBarSource.includes('label={t`Contextual Dock`}')).toBe(true)
  })
})

/**
 * Object ▸ Save Selection to Library…: the contextual dock's Save to Library
 * verb, mirrored into the menus so it stays reachable with the dock turned
 * off. A gated plain item like Make Component, enabled through
 * sync_menu_state.
 */
describe('Save Selection to Library menu item parity', () => {
  const source = readFileSync(MAIN_RS, 'utf8')
  const appSource = readFileSync(resolve(dirname(fileURLToPath(import.meta.url)), './App.tsx'), 'utf8')

  it('is built via gated_item, attached to a submenu, dispatches to save-to-library, and is gated', () => {
    const binding = new RegExp(`let\\s+(\\w+)\\s*=\\s*gated_item\\([^;]*?"edit-save-selection-to-library"`, 's').exec(source)
    expect(binding, 'no gated_item binding found for edit-save-selection-to-library').not.toBeNull()
    const variable = (binding as RegExpExecArray)[1]
    expect(source.includes(`.item(&${variable})`)).toBe(true)
    expect(/"edit-save-selection-to-library"\s*=>\s*"save-to-library"/.test(source)).toBe(true)
    expect(appSource.includes("'edit-save-selection-to-library':")).toBe(true)
  })
})

/**
 * Camera ▸ Fly (docs/design/fly-navigation.md §10): the LATCHED fly mode
 * for trackpads — a checkable item like Parallel Projection, no accelerator
 * (its keys are live only while flying), synced from the webview's fly
 * state through sync_menu_state, mirrored in the web MenuBar and the
 * palette. The right-button hold needs no menu at all.
 */
describe('Camera ▸ Fly menu item parity', () => {
  const source = readFileSync(MAIN_RS, 'utf8')
  const menuBarSource = readFileSync(MENU_BAR_TSX, 'utf8')
  const appSource = readFileSync(resolve(dirname(fileURLToPath(import.meta.url)), './App.tsx'), 'utf8')

  it('cam-fly is built via check_item, attached to the Camera submenu, dispatches to toggle-fly, and is synced', () => {
    const binding = /let\s+(\w+)\s*=\s*check_item\([^;]*?"cam-fly"/s.exec(source)
    expect(binding, 'no check_item binding found for cam-fly').not.toBeNull()
    const variable = (binding as RegExpExecArray)[1]
    expect(source.includes(`.item(&${variable})`), 'cam-fly is built but never attached to a SubmenuBuilder chain').toBe(true)
    expect(/"cam-fly"\s*=>\s*"toggle-fly"/.test(source), 'cam-fly has no dispatch arm to toggle-fly').toBe(true)
    expect(appSource.includes(`'cam-fly':`), "App.tsx never pushes cam-fly's check mark through sync_menu_state").toBe(true)
    expect(/case 'toggle-fly':/.test(appSource), 'App.tsx has no toggle-fly dispatch case').toBe(true)
  })

  it('cam-fly takes no accelerator', () => {
    expect(/check_item\([^;]*?"cam-fly",[^;]*?None,\s*None,?\s*\)/s.test(source)).toBe(true)
  })

  it('is offered from the web MenuBar and the command palette', () => {
    expect(menuBarSource.includes('label={t`Fly`}')).toBe(true)
    expect(paletteEntries().some((e) => e.id === 'toggle-fly')).toBe(true)
  })
})

describe('native menu labels come from the one table (docs/LOCALIZATION.md "Native menus")', () => {
  // The shell builds every item with `lbl("<key>")`, a lookup into the
  // per-locale JSON that scripts/i18n-menus.mjs generates from
  // src/i18n/nativeMenu.ts. A key used in Rust but missing from the table
  // would show its raw key; a table entry no Rust site uses is dead copy a
  // translator would still be asked for. Both directions are checked, and
  // the committed English JSON must be what the generator produces now.
  const source = readFileSync(MAIN_RS, 'utf8')
  // `lbl!("…")` during construction; `labels.get("…")` or `current_menu_labels(…).get("…")` where
  // part of the menu is rebuilt at runtime (the Open Recent submenu) or a
  // shell-built window or dialog is titled.
  // The update message boxes that stay native are built in updater.rs.
  const labelSource = source + '\n' + readFileSync(resolve(dirname(MAIN_RS), 'updater.rs'), 'utf8')
  const rustKeys = new Set(
    Array.from(labelSource.matchAll(/(?:\blbl!|\b(?:labels|current_menu_labels\([^)]*\))\s*\.\s*get)\(\s*"([^"]+)"\s*\)/g), (m) => m[1]),
  )
  const tableKeys = new Set(Object.keys(NATIVE_MENU_LABELS))

  it('every lbl() key in main.rs has a table entry', () => {
    const missing = [...rustKeys].filter((k) => !tableKeys.has(k))
    expect(missing, 'add these to NATIVE_MENU_LABELS').toEqual([])
  })

  it('every table entry is used by main.rs or updater.rs', () => {
    const unused = [...tableKeys].filter((k) => !rustKeys.has(k))
    expect(unused, 'remove these from NATIVE_MENU_LABELS or use them in main.rs').toEqual([])
  })

  it('no menu item is still built from a literal label', () => {
    // Every id-bearing builder must take its label through lbl().
    const literal = Array.from(
      source.matchAll(/(?:with_id\(\s*"[^"]+"|check_item\(\s*handle,\s*&mut \w+,\s*"[^"]+"|gated_item\(\s*handle,\s*&mut \w+,\s*"[^"]+"|edit_item\(\s*handle,\s*&mut \w+,\s*"[^"]+")\s*,\s*"([^"]+)"/g),
      (m) => m[1],
    )
    expect(literal, 'labels still hard-coded in main.rs').toEqual([])
  })

  it('the shell embeds a menu file for every shipped locale, and only those', () => {
    // menu_labels.rs's MENU_LOCALES is a hand-kept list of include_str!
    // lines; SHIPPED_LOCALES (src/i18n/locales.ts) is the app's. A shipped
    // locale missing here would show English menus; an extra one would
    // embed a file the generator no longer maintains.
    const rs = readFileSync(
      resolve(dirname(fileURLToPath(import.meta.url)), '../../shells/tauri/src-tauri/src/menu_labels.rs'),
      'utf8',
    )
    const embedded = Array.from(rs.matchAll(/\(\s*"([a-zA-Z-]+)",\s*include_str!\("\.\.\/locales\/menu\.([a-zA-Z-]+)\.json"\),?\s*\)/g), (m) => {
      expect(m[1], 'locale tag and file name disagree in MENU_LOCALES').toBe(m[2])
      return m[1]
    })
    // The pseudo-locale's file is embedded as a debug aid, never shipped.
    expect([...embedded].sort()).toEqual([...SHIPPED_LOCALES, PSEUDO_LOCALE].sort())
  })

  it('the committed menu.en.json is what the generator produces', async () => {
    const { menuFileFor, readTableRows, MENU_LOCALES_DIR } = await import('../scripts/i18n-menus-lib.mjs')
    const rows = readTableRows()
    expect(rows.length).toBe(tableKeys.size)
    const committed = readFileSync(resolve(MENU_LOCALES_DIR, 'menu.en.json'), 'utf8')
    expect(committed, 'run `pnpm --dir app i18n:menus`').toBe(menuFileFor(rows, 'en'))
  })
})

describe('native dialog text comes from a second table through the same generator', () => {
  // The shell words every plugin dialog from locales/dialog.<locale>.json,
  // which scripts/i18n-menus.mjs generates from src/i18n/dialogText.ts, so
  // the page can never put words in a native question.
  it('every dialog file is what the generator produces now', async () => {
    const { menuFileFor, readTableRows, MENU_LOCALES_DIR } = await import('../scripts/i18n-menus-lib.mjs')
    const read = readTableRows as unknown as (table: string) => ReturnType<typeof readTableRows>
    const rows = read('dialogText')
    expect(rows.length).toBeGreaterThan(0)
    // It is another table, not the menu's read twice.
    expect(rows.map((r) => r.key)).not.toEqual(readTableRows().map((r) => r.key))
    for (const locale of [...SHIPPED_LOCALES, PSEUDO_LOCALE]) {
      const committed = readFileSync(resolve(MENU_LOCALES_DIR, `dialog.${locale}.json`), 'utf8')
      expect(committed, `${locale}: run \`pnpm --dir app i18n:menus\``).toBe(menuFileFor(rows, locale))
    }
  })

  it('counts "and N more" as a plural', async () => {
    const { readTableRows } = await import('../scripts/i18n-menus-lib.mjs')
    const read = readTableRows as unknown as (table: string) => ReturnType<typeof readTableRows>
    expect(read('dialogText').filter((r) => r.message.includes(', plural,') && r.message.includes('more'))).toHaveLength(1)
  })

  it('the preview shell embeds a dialog file for every locale the menus have, and no production file does', () => {
    const shell = resolve(dirname(fileURLToPath(import.meta.url)), '../../shells/tauri/src-tauri/src')
    const rs = readFileSync(resolve(shell, 'preview_only/dialog_labels.rs'), 'utf8')
    const embedded = Array.from(rs.matchAll(/include_str!\("\.\.\/\.\.\/locales\/dialog\.([a-zA-Z-]+)\.json"\)/g), (m) => m[1])
    expect([...embedded].sort()).toEqual([...SHIPPED_LOCALES, PSEUDO_LOCALE].sort())
    for (const file of ['main.rs', 'menu_labels.rs']) expect(readFileSync(resolve(shell, file), 'utf8'), file).not.toContain('locales/dialog.')
  })
})

describe('native menu labels with line breaks', () => {
  // The generator reads the label table from source, where a template
  // literal's `\n` is still two characters. Left undecoded it reached the
  // native updater dialog as a literal backslash and "n" ("…installed.\n\n…").
  it('decodes the escapes a template literal would', async () => {
    const { decodeTemplateEscapes } = await import('../scripts/i18n-menus-lib.mjs')
    expect(decodeTemplateEscapes('a\\nb\\n\\nc')).toBe('a\nb\n\nc')
    expect(decodeTemplateEscapes('tab\\there \\u00e9 \\u{1F600} \\x41 \\` \\\\')).toBe('tab\there \u00e9 \u{1F600} A ` \\')
  })

  it('every committed label holds real newlines, never the escape text', async () => {
    const { MENU_LOCALES_DIR } = await import('../scripts/i18n-menus-lib.mjs')
    const labels: Record<string, string> = JSON.parse(
      readFileSync(resolve(MENU_LOCALES_DIR, 'menu.en.json'), 'utf8'),
    )
    const escaped = Object.entries(labels).filter(([, v]) => /\\[nrt]/.test(v)).map(([k]) => k)
    expect(escaped, 'labels still carrying a literal backslash escape').toEqual([])
    expect(labels['updater:check-failed-body']).toContain('\n\n{error}')
    expect(labels['updater:start-failed-body']).toContain('\n\n{error}')
  })
})

/**
 * File ▸ Import Image… (Place Image): a GATED native item (disabled while a
 * component is open, pushed by sync_menu_state like Import…) right after
 * Import…, mirrored by the web MenuBar's item, the command palette, and
 * App's menu-action switch.
 */
describe('Import Image menu item parity', () => {
  const source = readFileSync(MAIN_RS, 'utf8')
  const menuBarSource = readFileSync(MENU_BAR_TSX, 'utf8')
  const appSource = readFileSync(resolve(dirname(fileURLToPath(import.meta.url)), './App.tsx'), 'utf8')

  it('file-import-image is a gated native item, attached right after Import…, dispatching to import-image', () => {
    const binding = /let\s+(\w+)\s*=\s*gated_item\(\s*handle,\s*&mut \w+,\s*"file-import-image",\s*lbl!\("file-import-image"\)/.exec(source)
    expect(binding, 'no gated_item binding found for file-import-image').not.toBeNull()
    const variable = (binding as RegExpExecArray)[1]
    expect(
      new RegExp(`\\.item\\(&file_import\\)\\s*\\.item\\(&${variable}\\)`).test(source),
      'file-import-image is not attached right after Import…',
    ).toBe(true)
    expect(/"file-import-image"\s*=>\s*"import-image"/.test(source)).toBe(true)
  })

  it('is offered from the web MenuBar and the palette, and handled and gated by the app', () => {
    expect(menuBarSource.includes('label={t`Import Image…`}')).toBe(true)
    expect(paletteEntries().map((e) => e.id)).toContain('import-image')
    expect(appSource.includes("case 'import-image'")).toBe(true)
    expect(appSource.includes("'file-import-image': !componentFrameOpen")).toBe(true)
  })
})

/**
 * Linked copies: Unlink, Unlink all, Select all copies (Object menu) and
 * Paste independent / Paste linked (Edit menu) are gated native items, each
 * attached to a submenu and dispatching to the same action id the web menu,
 * the palette, and (for the first three) the contextual dock use.
 */
describe('linked copy menu items parity', () => {
  const source = readFileSync(MAIN_RS, 'utf8')
  const menuBarSource = readFileSync(MENU_BAR_TSX, 'utf8')
  const ids = [
    'edit-unlink',
    'edit-unlink-all',
    'edit-select-all-copies',
    'edit-link-identical-copies',
    'edit-paste-independent',
    'edit-paste-linked',
  ]

  it.each(ids)('%s is a gated native item, attached to a submenu, with a dispatch arm', (id) => {
    const binding = new RegExp(`let\\s+(\\w+)\\s*=\\s*gated_item\\(\\s*handle,\\s*&mut \\w+,\\s*"${id}"`).exec(source)
    expect(binding, `no gated_item binding found for ${id}`).not.toBeNull()
    const variable = (binding as RegExpExecArray)[1]
    expect(source.includes(`.item(&${variable})`), `${id} is built but never attached to a submenu`).toBe(true)
    expect(new RegExp(`"${id}"\\s*=>\\s*"${id}"`).test(source), `${id} has no dispatch arm`).toBe(true)
    // Disabled until the app's selection says otherwise.
    expect(source.includes(`&${variable},`), `${id} is not in the initial disable list`).toBe(true)
  })

  it('the web menu and the palette offer the same actions', () => {
    for (const id of ids) {
      expect(menuBarSource.includes(`'${id}'`), `MenuBar lacks ${id}`).toBe(true)
      expect(paletteEntries().map((e) => e.id)).toContain(id)
      expect(NATIVE_MENU_LABELS[id], `no native label for ${id}`).toBeDefined()
    }
  })

  it('the contextual dock offers Unlink and Unlink all for a linked copy', () => {
    const verbs = dockVerbsFor('instance', { canGroup: false, canMakeComponent: true, canUnlink: true, canUnlinkAll: true }).map((v) => v.id)
    expect(verbs).toEqual(expect.arrayContaining(['edit-unlink', 'edit-unlink-all']))
  })
})

/**
 * Lock (OW-1): Edit ▸ Lock and Edit ▸ Unlock ▸ Selected / All are gated
 * native items (the Unlock pair in their own submenu), each dispatching to
 * the action id the web menu, the palette and the contextual dock use. No
 * accelerator and nothing in the status bar, by design.
 */
describe('Lock menu items parity', () => {
  const source = readFileSync(MAIN_RS, 'utf8')
  const menuBarSource = readFileSync(MENU_BAR_TSX, 'utf8')
  const ids = ['edit-lock', 'edit-unlock-selected', 'edit-unlock-all']

  it.each(ids)('%s is a gated native item, attached to a submenu, with a dispatch arm', (id) => {
    const binding = new RegExp(`let\\s+(\\w+)\\s*=\\s*gated_item\\(\\s*handle,\\s*&mut \\w+,\\s*"${id}"`).exec(source)
    expect(binding, `no gated_item binding found for ${id}`).not.toBeNull()
    const variable = (binding as RegExpExecArray)[1]
    expect(source.includes(`.item(&${variable})`), `${id} is built but never attached to a submenu`).toBe(true)
    expect(new RegExp(`"${id}"\\s*=>\\s*"${id}"`).test(source), `${id} has no dispatch arm`).toBe(true)
    expect(source.includes(`&${variable},`), `${id} is not in the initial disable list`).toBe(true)
    // The shortcut policy: locking is deliberate, so no key.
    expect(new RegExp(`"${id}",\\s*lbl!\\("${id}"\\),\\s*None,\\s*None`).test(source), `${id} carries an accelerator`).toBe(true)
  })

  it('the Unlock submenu holds Selected and All and sits in the Edit menu', () => {
    expect(source).toMatch(/let\s+unlock_menu\s*=\s*SubmenuBuilder::with_id\(handle,\s*"submenu:unlock"/)
    expect(source.includes('.item(&unlock_menu)')).toBe(true)
    expect(NATIVE_MENU_LABELS['submenu:unlock']).toBeDefined()
    const edit = source.slice(source.indexOf('let edit_menu = SubmenuBuilder'), source.indexOf('.build()?', source.indexOf('let edit_menu = SubmenuBuilder')))
    expect(edit).toContain('.item(&edit_lock)')
    expect(edit).toContain('.item(&unlock_menu)')
  })

  it('the web menu and the palette offer the same actions', () => {
    for (const id of ids) {
      expect(menuBarSource.includes(`'${id}'`), `MenuBar lacks ${id}`).toBe(true)
      expect(paletteEntries().map((e) => e.id)).toContain(id)
      expect(NATIVE_MENU_LABELS[id], `no native label for ${id}`).toBeDefined()
      expect(NATIVE_COMMANDS.has(id), `${id} is not a native command`).toBe(true)
    }
  })

  it('the app syncs the enabled state of every Lock item', () => {
    const appSource = readFileSync(resolve(dirname(fileURLToPath(import.meta.url)), 'App.tsx'), 'utf8')
    for (const id of ids) expect(appSource.includes(`'${id}':`), `App does not sync ${id}`).toBe(true)
  })

  it('the contextual dock offers Lock, or Unlock when everything selected is locked', () => {
    const gates = { canGroup: false, canMakeComponent: false }
    expect(dockVerbsFor('object', { ...gates, canLock: true }).map((v) => v.id)).toContain('edit-lock')
    const locked = dockVerbsFor('object', { ...gates, canUnlock: true }).map((v) => v.id)
    expect(locked[0]).toBe('edit-unlock-selected')
    expect(locked).not.toContain('tool-pushpull')
  })
})

/**
 * Flip: the tool sits in the Tools menu beside Scale (covered by the tool
 * parity checks above through TOOL_MENU_IDS), and Object ▸ Flip Along ▸
 * Red / Green / Blue are gated native items in their own submenu, each
 * dispatching to the action id the web menu and the palette use.
 */
describe('Flip Along menu items parity', () => {
  const source = readFileSync(MAIN_RS, 'utf8')
  const menuBarSource = readFileSync(MENU_BAR_TSX, 'utf8')
  const ids = ['edit-flip-red', 'edit-flip-green', 'edit-flip-blue']

  it.each(ids)('%s is a gated native item, attached to a submenu, with a dispatch arm', (id) => {
    const binding = new RegExp(`let\\s+(\\w+)\\s*=\\s*gated_item\\(\\s*handle,\\s*&mut \\w+,\\s*"${id}"`).exec(source)
    expect(binding, `no gated_item binding found for ${id}`).not.toBeNull()
    const variable = (binding as RegExpExecArray)[1]
    expect(source.includes(`.item(&${variable})`), `${id} is built but never attached to a submenu`).toBe(true)
    expect(new RegExp(`"${id}"\\s*=>\\s*"${id}"`).test(source), `${id} has no dispatch arm`).toBe(true)
    expect(source.includes(`&${variable},`), `${id} is not in the initial disable list`).toBe(true)
  })

  it('the Flip Along submenu is attached to the Object menu', () => {
    expect(source).toMatch(/let\s+flip_along_menu\s*=\s*SubmenuBuilder::with_id\(handle,\s*"submenu:flip-along"/)
    expect(source.includes('.item(&flip_along_menu)')).toBe(true)
    expect(NATIVE_MENU_LABELS['submenu:flip-along']).toBeDefined()
  })

  it('the web menu and the palette offer the same actions', () => {
    for (const id of ids) {
      expect(menuBarSource.includes(`'${id}'`), `MenuBar lacks ${id}`).toBe(true)
      expect(paletteEntries().map((e) => e.id)).toContain(id)
      expect(NATIVE_MENU_LABELS[id], `no native label for ${id}`).toBeDefined()
    }
  })

  it('the Flip tool has its native Tools item', () => {
    expect(TOOL_MENU_IDS['Flip']).toBe('tool-flip')
    expect(source).toMatch(/let\s+tool_flip\s*=\s*check_item\(/)
    expect(source.includes('.item(&tool_flip)')).toBe(true)
  })
})

describe('native menu ↔ keymap', () => {
  const source = readFileSync(MAIN_RS, 'utf8')
  const fnStart = source.indexOf('fn menu_action_for(')
  const fnBody = source.slice(fnStart, source.indexOf('_ => return None', fnStart))
  const arms = new Set([...fnBody.matchAll(/"[^"]+"\s*=>\s*"([^"]+)"/g)].map((m) => m[1]))

  it('found menu_action_for (guards the extraction against a refactor)', () => {
    expect(fnStart).toBeGreaterThan(0)
    expect(arms.size).toBeGreaterThan(80)
  })

  it('NATIVE_COMMANDS is exactly the set of commands the native menu dispatches, less the Preview wall\'s', () => {
    // The keymap leaves a chord to the native menu only for these commands;
    // a drift either way would run a chord twice or not at all on macOS.
    expect([...NATIVE_COMMANDS].sort()).toEqual([...arms].filter(actionOffered).sort())
  })

  it('every native alias names a command the menu dispatches', () => {
    for (const nativeId of Object.values(NATIVE_ALIASES)) expect(arms).toContain(nativeId)
  })

  it('PINNED_NATIVE_CHORDS matches the fixed accelerators the shell builds for the JS_FIRST items', () => {
    // The accelerator is the first string after the item's label, whether
    // the item is built by gated_item, edit_item or accel(MenuItemBuilder…).
    for (const id of JS_FIRST) {
      const nativeId = /"([a-z-]+)" => "([a-z-]+)"/g
      let native: string | undefined
      for (const m of source.matchAll(nativeId)) if (m[2] === id) native = m[1]
      expect(native, `no menu id dispatches ${id}`).toBeDefined()
      const built = new RegExp(`lbl!\\("${native}"\\)\\)?,\\s*(?:Some\\()?"([^"]+)"`).exec(source)
      const pinned = PINNED_NATIVE_CHORDS[id]
      if (built === null) {
        expect(pinned, `${id} has no fixed accelerator, so no pinned chord`).toBeUndefined()
      } else {
        expect(pinned, `${id} carries ${built[1]}`).toBeDefined()
        const accel = chordToAccelerator(parseChord(pinned, true)!)
        expect(accel).toBe(built[1])
      }
    }
    for (const id of Object.keys(PINNED_NATIVE_CHORDS)) expect(JS_FIRST.has(id), id).toBe(true)
  })

  it('on_menu_event and set_menu_accelerators both go through menu_action_for', () => {
    expect(/let Some\(action\) = menu_action_for\(id\) else/.test(source)).toBe(true)
    expect(/fn set_menu_accelerators\(/.test(source)).toBe(true)
    expect(/generate_handler!\[[\s\S]*?\bset_menu_accelerators\b/.test(source)).toBe(true)
  })
})

/**
 * Plugin items are not part of the parity table: they are made at run time
 * from what a window pushes (`plugin_set_menus`), so no static chain,
 * dispatch arm, keymap command or label table may name one. One arm of
 * `on_menu_event` forwards them all, by prefix, ahead of the guard that
 * drops unlisted ids while an auxiliary window has focus.
 */
describe('native menu parity \u2014 plugin items stay outside the table', () => {
  const source = readFileSync(MAIN_RS, 'utf8')
  const isPluginId = (id: string): boolean => id.startsWith('plugin:') || id.startsWith('plugin-toolbar:') || id.startsWith('plugin-menu:')

  it('main.rs builds no plugin item and maps none by name', () => {
    expect(/"plugin(-toolbar|-menu)?:[^"]*"\s*=>/.test(source)).toBe(false)
    expect(/(check_item|gated_item|edit_item|with_id)\(\s*(handle,\s*(&mut \w+,\s*)?)?"plugin(-toolbar|-menu)?:/.test(source)).toBe(false)
  })

  it('the keymap and label tables name no plugin item', () => {
    const named = [
      ...NATIVE_COMMANDS,
      ...Object.keys(NATIVE_ALIASES),
      ...Object.keys(NATIVE_MENU_LABELS),
      ...Object.values(TOOL_MENU_IDS),
    ].filter((v): v is string => typeof v === 'string')
    expect(named.length).toBeGreaterThan(0)
    expect(named.filter(isPluginId)).toEqual([])
  })

  it('one prefix arm forwards plugin events, before the auxiliary-window guard', () => {
    const start = source.indexOf('.on_menu_event(')
    expect(start, 'no on_menu_event in main.rs').toBeGreaterThan(-1)
    const handler = source.slice(start)
    const arm = handler.indexOf('preview_menu::plugin_event(id, preview_menu::WALL_ON)')
    const guard = handler.indexOf('!is_document_window_label(focused.label())')
    expect(arm, 'no plugin arm in on_menu_event').toBeGreaterThan(-1)
    expect(guard).toBeGreaterThan(-1)
    expect(arm).toBeLessThan(guard)
  })
})

/**
 * Lost actions D29: the shell greys a blocked command's native item, so App
 * has to name each item by the command it runs. `NATIVE_MENU_COMMANDS`
 * (`i18n/nativeMenuCommands.ts`, native item id -> command id) is that table;
 * it is held here to `menu_action_for` and to the items main.rs builds.
 */
describe('native item to command map (lost actions D29)', () => {
  const source = readFileSync(MAIN_RS, 'utf8')
    .split('\n')
    .filter((line) => !line.trim().startsWith('//'))
    .join('\n')
    // The one item built under a constant (follow.rs).
    .replaceAll('follow::MENU_ID,', '"help-sent-reports",')

  // A glob, not an import: a missing module fails these tests, not the file.
  const modules = import.meta.glob<{ NATIVE_MENU_COMMANDS: Readonly<Record<string, string>> }>(
    './i18n/nativeMenuCommands.ts',
    { eager: true },
  )
  const map = (): Readonly<Record<string, string>> => {
    const found = Object.values(modules)[0]?.NATIVE_MENU_COMMANDS
    expect(found, 'app/src/i18n/nativeMenuCommands.ts must export NATIVE_MENU_COMMANDS').toBeDefined()
    return found!
  }

  /** `menu_action_for`'s arms. */
  const arms = (): Record<string, string> => {
    const start = source.indexOf('fn menu_action_for(')
    const body = source.slice(start, source.indexOf('_ => return None', start))
    return Object.fromEntries([...body.matchAll(/"([^"]+)"\s*=>\s*"([^"]+)"/g)].map((m) => [m[1], m[2]]))
  }

  /** Every item id the shell builds into its own menu. */
  const builtIds = (): string[] => [
    ...new Set(
      [
        ...source.matchAll(/MenuItemBuilder::with_id\(\s*(?:format!\(\s*)?"([^"]+)"/g),
        ...source.matchAll(/\b(?:gated_item|check_item|edit_item)\(\s*handle,\s*&mut \w+,\s*"([^"]+)"/g),
      ].map((m) => m[1]),
    ),
  ]

  /** First-party items that run no app command: the updater's, and the
   *  Recent submenu's (disabled whole, D22) and the window list. */
  const noCommand = (id: string) =>
    id === 'app-check-updates' || id === 'recent-clear' || id.startsWith('recent:') || id.startsWith('win-focus:')

  it('reads the shell (so the checks below are not vacuous)', () => {
    expect(Object.keys(arms()).length).toBeGreaterThan(100)
    expect(builtIds().length).toBeGreaterThan(100)
    expect(Object.keys(arms()).filter((id) => !builtIds().includes(id))).toEqual([])
  })

  it('names exactly the command each dispatch arm runs', () => {
    expect({ ...map() }).toEqual(arms())
  })

  it('covers every item the shell builds that runs a command', () => {
    const table = map()
    expect(builtIds().filter((id) => !noCommand(id) && table[id] === undefined)).toEqual([])
  })

  it('maps only to classified command ids', () => {
    expect(Object.values(map()).filter((command) => !isClassified(command))).toEqual([])
  })
})

/**
 * Cut is greyed while a plugin window's control has the keyboard, on macOS
 * too, where the clipboard items are otherwise built outside the gated map:
 * without a handle there, the pushed state reaches nothing.
 */
describe('Cut has a handle for sync_menu_state on every platform', () => {
  it('is put in the gated map after `edit_item` builds it', () => {
    const source = readFileSync(MAIN_RS, 'utf8')
    expect(source).toMatch(/let edit_cut = edit_item\([^;]*;\s*(?:\/\/[^\n]*\n\s*)*gated\.insert\("edit-cut"\.to_string\(\), edit_cut\.clone\(\)\);/)
  })
})
