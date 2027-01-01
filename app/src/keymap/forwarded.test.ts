// @vitest-environment jsdom
/**
 * Keys that did not happen in this document: the keymap's second entry point,
 * for a key another frame reports by its raw fields. A closed table says
 * which commands such a key may run (everything it does not name is refused),
 * and every guard a real key passes applies to it too.
 */

import { readFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { renderHook } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { TOOL_ACTIONS } from '../tools/toolActions'
import { parseChord } from './chord'
import { defaultBindings, type KeymapPlatform } from './defaults'
import { dispatchForwardedKey, forwardClassOf, type ForwardClass, type ForwardedKey } from './forwarded'
import { currentKeymap, resetAllChords, setChords } from './keymap'
import { useKeymapDispatch, type KeymapDispatchOptions } from './useKeymap'

const PLATFORMS: KeymapPlatform[] = [
  { isMac: false, isDesktop: false },
  { isMac: false, isDesktop: true },
  { isMac: true, isDesktop: false },
  { isMac: true, isDesktop: true },
]

/** Every command that has a default key, and what a forwarded key may do
 *  with it. A new default binding fails here until it is classified. */
const DEFAULT_CLASSES: Record<string, ForwardClass> = {
  'tool-select': 'always',
  'tool-line': 'always',
  'tool-rectangle': 'always',
  'tool-circle': 'always',
  'tool-arc': 'always',
  'tool-pushpull': 'always',
  'tool-offset': 'always',
  'tool-fillet': 'always',
  'tool-eraser': 'always',
  'tool-move': 'always',
  'tool-rotate': 'always',
  'tool-scale': 'always',
  'tool-tape-measure': 'always',
  'tool-paint': 'always',
  'tool-orbit': 'always',
  'tool-pan': 'always',
  'tool-zoom': 'always',
  // Applying a Scene writes hidden tags and nodes, the section plane and the
  // view style into the document: it needs what a write needs.
  'scenes-next': 'history',
  'scenes-previous': 'history',

  'undo': 'history',
  'redo': 'history',

  'new': 'never',
  'open': 'never',
  'save': 'never',
  'save-as': 'never',
  'print': 'never',
  'close': 'never',
  // The model's with nothing in the reporting frame focused (R55).
  'edit-cut': 'unfocused',
  'edit-copy': 'never',
  'edit-paste': 'never',
  'edit-paste-in-place': 'never',
  'edit-delete': 'unfocused',
  'edit-select-all': 'never',
  'edit-select-none': 'never',
  'edit-group': 'never',
  'edit-ungroup': 'never',
  'edit-rename': 'never',
  'toggle-model-info': 'never',
  'toggle-object-info': 'never',
  'toggle-materials': 'never',
  'toggle-components': 'never',
  'toggle-tags': 'never',
  'open-library': 'never',
  'open-settings': 'never',
  'open-palette': 'never',
}

/** Camera commands with no default key: each moves the camera and writes
 *  nothing into the document. */
const NAVIGATION = ['zoom-extents', 'view-top', 'view-bottom', 'view-front', 'view-back', 'view-left', 'view-right', 'view-iso', 'view-home', 'toggle-parallel-projection']
/** What writes Scene or view state into the document with no undo entry, as a
 *  mutating command on the bus does too: gated like Undo and Redo. */
const SCENE_WRITES = ['scenes-next', 'scenes-previous', 'scenes-add', 'scenes-update']

describe('the table of what a forwarded key may run', () => {
  it('classifies every default binding, on every platform', () => {
    const seen = new Set<string>()
    for (const platform of PLATFORMS) {
      for (const id of Object.keys(defaultBindings(platform))) {
        seen.add(id)
        expect(Object.hasOwn(DEFAULT_CLASSES, id), `"${id}" has a default key and no class in this test`).toBe(true)
        expect(forwardClassOf(id), id).toBe(DEFAULT_CLASSES[id])
      }
    }
    expect(seen.size).toBeGreaterThan(40)
  })

  it('lets every tool command through, bound or not', () => {
    expect(TOOL_ACTIONS.length).toBeGreaterThan(20)
    for (const { id } of TOOL_ACTIONS) expect(forwardClassOf(id), id).toBe('always')
  })

  it('lets the camera commands through', () => {
    for (const id of NAVIGATION) expect(forwardClassOf(id), id).toBe('always')
  })

  it('asks for what a write needs before a Scene is applied, added or updated', () => {
    for (const id of SCENE_WRITES) expect(forwardClassOf(id), id).toBe('history')
  })

  // The condition on forwarding the projection switch whatever the grant: it
  // changes the camera and nothing in the document. The end-to-end spec
  // holds the document's hash to the same.
  it('lets the parallel projection switch through, which writes nothing into the document', () => {
    expect(forwardClassOf('toggle-parallel-projection')).toBe('always')
    const here = dirname(fileURLToPath(import.meta.url))
    const app = readFileSync(join(here, '../App.tsx'), 'utf8')
    expect(app).toContain("case 'toggle-parallel-projection': viewportApi.current?.toggleProjection(); break")
    expect(app).toContain("onProjectionChange={(projection) => setParallelProjection(projection === 'parallel')}")
    const viewport = readFileSync(join(here, '../viewport/Viewport.tsx'), 'utf8')
    for (const name of ['toggleProjection', 'rebindControlsForProjectionChange']) {
      const body = new RegExp(`\\n    function ${name}\\(\\): void \\{\\n([\\s\\S]*?)\\n    \\}`).exec(viewport)?.[1]
      expect(body, name).toBeDefined()
      expect(body, name).not.toMatch(/wasmScene|sceneRef|\.set_[a-z_]+\(|onDocumentChanged|onSectionChanged|sectionManager|setViewStyle/)
    }
  })

  it('never lets through saving, files, printing or export', () => {
    for (const id of ['save', 'save-as', 'revert-to-saved', 'new', 'open', 'close', 'import', 'import-image', 'export', 'print', 'open-on-phone', 'edit-delete-guides', 'purge-unused', 'make-solid', 'bake-smooth', 'save-to-library', 'toggle-axes', 'toggle-section-active', 'toggle-fly', 'report-bug']) {
      expect(forwardClassOf(id), id).toBe('never')
    }
  })

  it('refuses whatever it does not name', () => {
    for (const id of ['', 'no-such-command', 'tool-no-such-tool', 'view-no-such-view', 'scenes-no-such-step', 'undo ', 'Undo', 'redo-all', 'constructor', '__proto__', 'toString', 'hasOwnProperty', 'jump-node:1', 'insert-library:x', 'plugin:com.example.a:save', 'win-focus:main', 'app-settings']) {
      expect(forwardClassOf(id), JSON.stringify(id)).toBe('never')
    }
  })

  it('takes nothing else from the commands the editor dispatches', () => {
    const app = readFileSync(join(dirname(fileURLToPath(import.meta.url)), '../App.tsx'), 'utf8')
    const from = app.indexOf('menuActionRef.current = (payload: string) => {')
    expect(from).toBeGreaterThan(0)
    const labels = [...new Set([...app.slice(from).matchAll(/\bcase '([a-z0-9-]+)':/g)].map((m) => m[1]))]
    expect(labels.length).toBeGreaterThan(100)
    const allowed = new Set([...TOOL_ACTIONS.map((a) => a.id), ...NAVIGATION])
    const history = new Set(['undo', 'redo', ...SCENE_WRITES])
    for (const id of labels) {
      const cls = forwardClassOf(id)
      if (history.has(id)) expect(cls, id).toBe('history')
      else if (id === 'edit-delete' || id === 'edit-cut') expect(cls, id).toBe('unfocused')
      else if (!allowed.has(id)) expect(cls, id).toBe('never')
    }
  })
})

// -------------------------------------------------------------- the entry point

/** The raw fields of a key press, as another frame reports them. */
function key(over: Partial<ForwardedKey> & { key: string }): ForwardedKey {
  const k = over.key
  const code = /^[a-z]$/i.test(k) ? `Key${k.toUpperCase()}` : k === ' ' ? 'Space' : /^[0-9]$/.test(k) ? `Digit${k}` : k
  return { code, keyCode: 0, alt: false, ctrl: false, meta: false, shift: false, repeat: false, isComposing: false, ...over }
}

/** The fields a key press of `chord` has (not on a Mac). */
function pressOf(chord: string): ForwardedKey {
  const c = parseChord(chord, false)!
  const mods = { ctrl: c.ctrl, alt: c.alt, shift: c.shift, meta: c.meta }
  if (c.key === 'Space') return key({ key: ' ', ...mods })
  if (/^[A-Z]$/.test(c.key)) return key({ key: c.shift ? c.key : c.key.toLowerCase(), ...mods })
  return key({ key: c.key, ...mods })
}

const unmounts: (() => void)[] = []

/** The page's keymap dispatcher, as the app mounts it. */
function mount(over: Partial<KeymapDispatchOptions> = {}) {
  const run = vi.fn<(id: string) => void>()
  const rendered = renderHook(() => useKeymapDispatch({ isMac: false, nativeMenu: false, run, ...over }))
  unmounts.push(rendered.unmount)
  return { run, unmount: rendered.unmount }
}

const VIEW_ONLY = { allowHistory: false }
const WRITER = { allowHistory: true }

afterEach(() => {
  for (const unmount of unmounts.splice(0)) unmount()
  resetAllChords()
  document.body.innerHTML = ''
})

describe('dispatchForwardedKey', () => {
  it("runs a tool's command through the mounted dispatcher's run, and names it", () => {
    const { run } = mount()
    expect(dispatchForwardedKey(key({ key: 'r' }), VIEW_ONLY)).toBe('tool-rectangle')
    expect(dispatchForwardedKey(key({ key: ' ' }), VIEW_ONLY)).toBe('tool-select')
    expect(dispatchForwardedKey(key({ key: 'o' }), VIEW_ONLY)).toBe('tool-orbit')
    expect(run.mock.calls).toEqual([['tool-rectangle'], ['tool-select'], ['tool-orbit']])
  })

  it("builds the chord with the keymap's own rules: the produced letter, else the physical key", () => {
    const { run } = mount()
    // A layout where the key labelled R sits on another key.
    expect(dispatchForwardedKey(key({ key: 'r', code: 'KeyP' }), VIEW_ONLY)).toBe('tool-rectangle')
    // A layout with no Latin letters.
    expect(dispatchForwardedKey(key({ key: 'к', code: 'KeyR' }), VIEW_ONLY)).toBe('tool-rectangle')
    expect(run).toHaveBeenCalledTimes(2)
  })

  it('runs undo and redo only when history is allowed, asked at each key', () => {
    const { run } = mount()
    const undo = key({ key: 'z', ctrl: true })
    const redo = key({ key: 'Z', ctrl: true, shift: true })
    expect(dispatchForwardedKey(undo, VIEW_ONLY)).toBeNull()
    expect(dispatchForwardedKey(redo, VIEW_ONLY)).toBeNull()
    expect(dispatchForwardedKey(key({ key: 'y', ctrl: true }), VIEW_ONLY)).toBeNull()
    expect(run).not.toHaveBeenCalled()
    expect(dispatchForwardedKey(undo, WRITER)).toBe('undo')
    expect(dispatchForwardedKey(redo, WRITER)).toBe('redo')
    expect(dispatchForwardedKey(key({ key: 'y', ctrl: true }), WRITER)).toBe('redo')
    expect(dispatchForwardedKey(undo, VIEW_ONLY)).toBeNull()
    expect(run.mock.calls).toEqual([['undo'], ['redo'], ['redo']])
  })

  it('steps through the Scenes only when history is allowed', () => {
    const { run } = mount()
    const next = key({ key: 'PageDown' })
    const previous = key({ key: 'PageUp' })
    expect(dispatchForwardedKey(next, VIEW_ONLY)).toBeNull()
    expect(dispatchForwardedKey(previous, VIEW_ONLY)).toBeNull()
    expect(run).not.toHaveBeenCalled()
    expect(dispatchForwardedKey(next, WRITER)).toBe('scenes-next')
    expect(dispatchForwardedKey(previous, WRITER)).toBe('scenes-previous')
    expect(run.mock.calls).toEqual([['scenes-next'], ['scenes-previous']])
  })

  it('takes the Windows or Super key as Ctrl off the Mac, with the same rule', () => {
    const { run } = mount()
    expect(dispatchForwardedKey(key({ key: 'z', meta: true }), VIEW_ONLY)).toBeNull()
    expect(dispatchForwardedKey(key({ key: 's', meta: true }), WRITER)).toBeNull()
    expect(run).not.toHaveBeenCalled()
  })

  it('of every default chord, runs exactly those the table allows', () => {
    const { run } = mount()
    const bindings = currentKeymap().bindings
    let chords = 0
    for (const allowHistory of [false, true]) {
      for (const [id, list] of Object.entries(bindings)) {
        for (const chord of list) {
          chords++
          run.mockClear()
          const cls = DEFAULT_CLASSES[id]
          const runs = cls === 'always' || (cls === 'history' && allowHistory)
          expect(dispatchForwardedKey(pressOf(chord), { allowHistory }), `${chord} (${id})`).toBe(runs ? id : null)
          expect(run.mock.calls, `${chord} (${id})`).toEqual(runs ? [[id]] : [])
        }
      }
    }
    expect(chords).toBeGreaterThan(80)
  })

  it('refuses the keys that save, delete or cut even where history is allowed', () => {
    const { run } = mount()
    const refused = [
      key({ key: 's', ctrl: true }),
      key({ key: 'S', ctrl: true, shift: true }),
      key({ key: 'Delete' }),
      key({ key: 'Backspace' }),
      key({ key: 'x', ctrl: true }),
      key({ key: 'v', ctrl: true }),
      key({ key: 'n', ctrl: true }),
      key({ key: 'o', ctrl: true }),
      key({ key: 'p', ctrl: true }),
    ]
    for (const press of refused) expect(dispatchForwardedKey(press, WRITER), JSON.stringify(press)).toBeNull()
    expect(run).not.toHaveBeenCalled()
  })

  it('deletes and cuts only when the frame says nothing in it has the focus', () => {
    const { run } = mount()
    const presses = [key({ key: 'Delete' }), key({ key: 'Backspace' }), key({ key: 'x', ctrl: true })]
    for (const press of presses) {
      expect(dispatchForwardedKey(press, { allowHistory: true, nothingFocused: false }), press.key).toBeNull()
    }
    expect(run).not.toHaveBeenCalled()
    // No grant is needed: the key is the person's own.
    for (const press of presses) dispatchForwardedKey(press, { allowHistory: false, nothingFocused: true })
    expect(run.mock.calls).toEqual([['edit-delete'], ['edit-delete'], ['edit-cut']])
    expect(dispatchForwardedKey(key({ key: 's', ctrl: true }), { allowHistory: true, nothingFocused: true })).toBeNull()
  })

  describe('a rebound key obeys the table by its command, not its chord', () => {
    it('a tool letter given to a refused command runs nothing', () => {
      const { run } = mount()
      setChords('save', ['R'])
      setChords('edit-delete', ['L'])
      expect(dispatchForwardedKey(key({ key: 'r' }), WRITER)).toBeNull()
      expect(dispatchForwardedKey(key({ key: 'l' }), WRITER)).toBeNull()
      expect(run).not.toHaveBeenCalled()
    })

    it('the Save and Delete keys given to a tool run the tool', () => {
      const { run } = mount()
      setChords('tool-rectangle', ['Ctrl+S'])
      setChords('tool-line', ['Delete'])
      expect(dispatchForwardedKey(key({ key: 's', ctrl: true }), VIEW_ONLY)).toBe('tool-rectangle')
      expect(dispatchForwardedKey(key({ key: 'Delete' }), VIEW_ONLY)).toBe('tool-line')
      expect(run.mock.calls).toEqual([['tool-rectangle'], ['tool-line']])
    })

    it('undo on a bare letter still needs history allowed', () => {
      const { run } = mount()
      setChords('undo', ['U'])
      expect(dispatchForwardedKey(key({ key: 'u' }), VIEW_ONLY)).toBeNull()
      expect(dispatchForwardedKey(key({ key: 'u' }), WRITER)).toBe('undo')
      // And its old chord runs nothing.
      expect(dispatchForwardedKey(key({ key: 'z', ctrl: true }), WRITER)).toBeNull()
      expect(run.mock.calls).toEqual([['undo']])
    })

    it('a command with no default key follows its class once bound', () => {
      const { run } = mount()
      setChords('zoom-extents', ['X'])
      setChords('toggle-axes', ['J'])
      setChords('export', ['K'])
      expect(dispatchForwardedKey(key({ key: 'x' }), VIEW_ONLY)).toBe('zoom-extents')
      expect(dispatchForwardedKey(key({ key: 'j' }), WRITER)).toBeNull()
      expect(dispatchForwardedKey(key({ key: 'k' }), WRITER)).toBeNull()
      expect(run.mock.calls).toEqual([['zoom-extents']])
    })
  })

  describe("passes the keymap's own guards", () => {
    it('an input-method composition owns the key, however it shows', () => {
      const { run } = mount()
      expect(dispatchForwardedKey(key({ key: 'r', isComposing: true }), WRITER)).toBeNull()
      expect(dispatchForwardedKey(key({ key: 'r', keyCode: 229 }), WRITER)).toBeNull()
      expect(dispatchForwardedKey(key({ key: 'Process', code: 'KeyR' }), WRITER)).toBeNull()
      expect(dispatchForwardedKey(key({ key: 'z', ctrl: true, isComposing: true }), WRITER)).toBeNull()
      expect(run).not.toHaveBeenCalled()
    })

    it('a dialog that owns the keyboard stops a bare key, and a command chord passes as a real one does', () => {
      const { run } = mount()
      const dialog = document.createElement('div')
      dialog.setAttribute('role', 'dialog')
      dialog.setAttribute('aria-modal', 'true')
      document.body.appendChild(dialog)
      expect(dispatchForwardedKey(key({ key: 'r' }), WRITER)).toBeNull()
      expect(run).not.toHaveBeenCalled()
      expect(dispatchForwardedKey(key({ key: 'z', ctrl: true }), WRITER)).toBe('undo')
      dialog.remove()
      expect(dispatchForwardedKey(key({ key: 'r' }), WRITER)).toBe('tool-rectangle')
    })

    it('a floating window that is not modal stops nothing', () => {
      mount()
      const floating = document.createElement('div')
      floating.setAttribute('role', 'dialog')
      floating.setAttribute('aria-modal', 'false')
      document.body.appendChild(floating)
      expect(dispatchForwardedKey(key({ key: 'r' }), VIEW_ONLY)).toBe('tool-rectangle')
    })

    it('a tool taking a typed measurement keeps the keys it claims, asked with the raw key', () => {
      const toolCapturesKey = vi.fn((k: string) => k === 'm' || k === 'M')
      const { run } = mount({ toolCapturesKey })
      expect(dispatchForwardedKey(key({ key: 'm' }), WRITER)).toBeNull()
      expect(toolCapturesKey).toHaveBeenCalledWith('m')
      expect(dispatchForwardedKey(key({ key: ' ' }), WRITER)).toBe('tool-select')
      expect(toolCapturesKey).toHaveBeenCalledWith(' ')
      expect(dispatchForwardedKey(key({ key: 'z', ctrl: true }), WRITER)).toBe('undo')
      expect(run.mock.calls).toEqual([['tool-select'], ['undo']])
    })

    it('nothing runs behind the welcome screen', () => {
      const { run } = mount({ welcomeOpen: () => true })
      expect(dispatchForwardedKey(key({ key: 'r' }), WRITER)).toBeNull()
      expect(dispatchForwardedKey(key({ key: 'z', ctrl: true }), WRITER)).toBeNull()
      expect(run).not.toHaveBeenCalled()
    })

    it("a surface that runs only some commands (Shop's tools) still runs only those", () => {
      const { run } = mount({ allow: (id) => id === 'tool-orbit' })
      expect(dispatchForwardedKey(key({ key: 'r' }), WRITER)).toBeNull()
      expect(dispatchForwardedKey(key({ key: 'o' }), WRITER)).toBe('tool-orbit')
      expect(run.mock.calls).toEqual([['tool-orbit']])
    })

    it("reads the dispatcher's options at each key", () => {
      let welcome = true
      mount({ welcomeOpen: () => welcome })
      expect(dispatchForwardedKey(key({ key: 'r' }), VIEW_ONLY)).toBeNull()
      welcome = false
      expect(dispatchForwardedKey(key({ key: 'r' }), VIEW_ONLY)).toBe('tool-rectangle')
    })
  })

  it('makes and dispatches no keyboard event', () => {
    const { run } = mount()
    const heard: string[] = []
    const listen = (ev: Event): void => void heard.push(ev.type)
    for (const type of ['keydown', 'keypress', 'keyup']) {
      window.addEventListener(type, listen, true)
      document.addEventListener(type, listen, true)
    }
    const Real = window.KeyboardEvent
    const made: unknown[] = []
    vi.stubGlobal(
      'KeyboardEvent',
      class extends Real {
        constructor(type: string, init?: KeyboardEventInit) {
          super(type, init)
          made.push(type)
        }
      },
    )
    try {
      expect(dispatchForwardedKey(key({ key: 'r' }), VIEW_ONLY)).toBe('tool-rectangle')
      expect(dispatchForwardedKey(key({ key: 'z', ctrl: true }), WRITER)).toBe('undo')
    } finally {
      vi.unstubAllGlobals()
      for (const type of ['keydown', 'keypress', 'keyup']) {
        window.removeEventListener(type, listen, true)
        document.removeEventListener(type, listen, true)
      }
    }
    expect(run).toHaveBeenCalledTimes(2)
    expect(made).toEqual([])
    expect(heard).toEqual([])
  })

  it('does nothing where no dispatcher is mounted, before or after one', () => {
    expect(dispatchForwardedKey(key({ key: 'r' }), WRITER)).toBeNull()
    const { run, unmount } = mount()
    unmount()
    expect(dispatchForwardedKey(key({ key: 'r' }), WRITER)).toBeNull()
    expect(run).not.toHaveBeenCalled()
  })
})
