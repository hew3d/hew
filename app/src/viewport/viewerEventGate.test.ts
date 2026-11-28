/**
 * D34 (docs/design/model-viewer.md): a key or a press inside a model viewer
 * must not move the main camera, start a main-view tool action or enter the
 * main document's input recording. The viewport's window-level listeners are
 * made inside its mount effect, which jsdom cannot run, so this reads the
 * source: every window listener for a key or a pointer either asks
 * `isViewerEvent` or is named below as one that only lets go of held state.
 * The behavior itself is driven in a browser by the end-to-end specs.
 */
import { readFileSync } from 'node:fs'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { describe, expect, it } from 'vitest'

const SOURCE = readFileSync(resolve(dirname(fileURLToPath(import.meta.url)), 'Viewport.tsx'), 'utf8')

/** Releases only: gating one could leave a modifier or a drag stuck. */
const RELEASE_ONLY = [
  'onCameraPointerUp',
  'onShiftKeyUp',
  'onPreciseModifierKeyUp',
  'onGuideSuppressKeyUp',
  'onAltKeyUp',
  'onFlyKeyUpCapture',
]

/** The text of a handler declared in the file, up to the next line that
 *  closes it at its own indentation. */
function bodyOf(name: string): string {
  const declared = new RegExp(`^( *)(?:function ${name}\\(|const ${name} = ).*$`, 'm').exec(SOURCE)
  if (declared === null) throw new Error(`no declaration of ${name}`)
  const rest = SOURCE.slice(declared.index)
  const end = rest.indexOf(`\n${declared[1]}}`)
  return rest.slice(0, end)
}

const listeners = [...SOURCE.matchAll(/window\.addEventListener\('(keydown|keyup|pointerdown|pointerup|pointercancel)', (\w+)/g)].map(
  (m) => ({ type: m[1], handler: m[2] }),
)

describe('viewport window listeners and events from a model viewer', () => {
  it('finds the listeners it checks', () => {
    expect(listeners.length).toBeGreaterThan(15)
    for (const name of ['onCameraPointerDown', 'onCtrlKeyDown', 'onFlyKeyDownCapture', 'onKeyDownRecord', 'onKeyUpRecord']) {
      expect(listeners.map((l) => l.handler)).toContain(name)
    }
  })

  it.each(listeners.filter((l) => !RELEASE_ONLY.includes(l.handler)))('$handler ($type) leaves a viewer’s events alone', ({ handler }) => {
    // `onPrecisionKey` serves both directions: it gates engaging only.
    expect(bodyOf(handler)).toContain('isViewerEvent(ev)')
  })

  it('releases a registered tool’s hold in a viewer only for a modifier key', () => {
    // A viewer keyup of an ordinary key must not reach the tool's blur hook,
    // which forgets held Ctrl and Alt.
    const body = bodyOf('onRegisteredToolKeyUp')
    expect(body).toMatch(/if \(isViewerEvent\(ev\)\) \{\s*if \(isHeldModifierKey\(ev\.key\)\)/)
  })
})
