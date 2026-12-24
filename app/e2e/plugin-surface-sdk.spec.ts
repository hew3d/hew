/**
 * What a plugin window's page is given, in a real browser: `hew` before its
 * first script, the direct port to the background, the kit elements styled by
 * the theme tokens, and the theme following the app. The contract is the
 * surface wire contract (C9, C10, C29) and the kit note (T3 to T6, and the
 * rules of the kit that need real layout, focus and keys).
 */

import { expect, test, type Frame, type Page } from '@playwright/test'
import { requiresPreview } from './helpers/preview'
import { bootWithPlugins, closeLibrary, installPackage, openSurface, surfacePackage, waitForState, type SurfacePkg } from './helpers/pluginRealm'

test.setTimeout(120_000)
test.beforeEach(() => requiresPreview('plugins'))

const PAGE = `<!doctype html>
<html>
<head><style>
  body { margin: 0; padding: 8px }
  #plain { width: 40px; height: 20px; background: var(--hew-surface) }
</style></head>
<body>
<div id="plain"></div>
<hew-button id="primary" variant="primary">Export</hew-button>
<hew-button id="quiet">Cancel</hew-button>
<hew-button id="danger" variant="danger">Delete</hew-button>
<hew-button id="off" disabled>Off</hew-button>
<hew-field id="field" label="Name" value="start" placeholder="Type"></hew-field>
<hew-field id="bad" invalid message="Wrong"></hew-field>
<hew-length-field id="length" label="Width" meters="1.5"></hew-length-field>
<script src="first.js"></script>
<script src="last.js"></script>
</body>
</html>
`

/** The first script: what exists before any package code has run. It then
 *  holds the page back, so the background posts while the page is starting. */
const FIRST = `
window.first = {
  hew: typeof hew,
  refusal: typeof HewRefusal,
  units: typeof hew === 'object' ? hew.units.state() : null,
  theme: typeof hew === 'object' ? hew.theme : null,
  rootTheme: document.documentElement.getAttribute('data-hew-theme'),
  plugin: typeof hew === 'object' ? hew.plugin : null,
  window: typeof hew === 'object' ? hew.window.id : null,
  params: typeof hew === 'object' ? hew.window.params : null,
  kit: ['hew-button', 'hew-field', 'hew-length-field'].map(function (n) { return customElements.get(n) !== undefined }),
}
var fromFirst = 'first'
var until = Date.now() + 700
while (Date.now() < until) {}
`

const LAST = `
window.events = []
window.themes = []
if (typeof hew === 'object') {
  hew.background.on('early', function (d) { window.events.push(d) })
  hew.onThemeChange(function (t) { window.themes.push(t) })
}
window.report = { seesFirst: typeof fromFirst === 'string' ? fromFirst : null }
`

const BACKGROUND = `
var posted = false
var timer = setInterval(function () {
  if (!hew.surfaces || posted) return
  if (hew.surfaces.list().length > 0) posted = hew.surfaces.post('main', 'early', { n: 1 })
}, 5)
if (hew.surfaces) {
  hew.surfaces.handle('reverse', function (p) {
    var bytes = new Uint8Array(p.buffer)
    bytes.reverse()
    var buffer = bytes.buffer
    return hew.surfaces.transfer({ buffer: buffer, sentDetachedBefore: false }, [buffer])
  })
  hew.surfaces.handle('theme', function () { return { theme: hew.theme } })
}
`

const sdkPackage = (row: string): SurfacePkg =>
  surfacePackage(row, {
    files: { 'ui/index.html': PAGE, 'ui/first.js': FIRST, 'ui/last.js': LAST, 'dist/background.js': BACKGROUND },
  })

async function openSdkWindow(page: Page, row: string): Promise<{ pkg: SurfacePkg; frame: Frame }> {
  await bootWithPlugins(page)
  const pkg = sdkPackage(row)
  await installPackage(page, pkg)
  await closeLibrary(page)
  const frame = await openSurface(page, pkg)
  return { pkg, frame }
}

const inFrame = <T>(frame: Frame, name: string): Promise<T> => frame.evaluate((n) => (window as unknown as Record<string, unknown>)[n], name) as Promise<T>

/** A computed style of an element, or of a part inside its shadow root. */
const computed = (frame: Frame, selector: string, property: string, part?: string): Promise<string> =>
  frame.evaluate(
    ([s, p, name]) => {
      const host = document.querySelector(s as string)!
      const el = name === null ? host : host.shadowRoot!.querySelector(`[part~="${name}"]`)!
      return getComputedStyle(el).getPropertyValue(p as string)
    },
    [selector, property, part ?? null] as const,
  )

/** A token's value as a color the browser would compute for it. */
const colorOf = (frame: Frame, token: string): Promise<string> =>
  frame.evaluate((t) => {
    const probe = document.createElement('div')
    probe.style.color = `var(${t})`
    document.body.appendChild(probe)
    const color = getComputedStyle(probe).color
    probe.remove()
    return color
  }, token)

/** Every public token as the app's root computes its source now, compared
 *  with what the window's root holds. */
async function tokensMatchApp(page: Page, frame: Frame): Promise<string[]> {
  const app = await page.evaluate(async () => {
    const url = '/src/plugins/themeTokens.ts'
    const module = (await import(/* @vite-ignore */ url)) as { readThemeTokens(): Record<string, string> }
    return module.readThemeTokens()
  })
  expect(Object.keys(app)).toHaveLength(27)
  const mine = await frame.evaluate((names) => names.map((n) => [n, document.documentElement.style.getPropertyValue(n).trim()]), Object.keys(app))
  return mine.filter(([name, value]) => value === '' || value !== app[name]).map(([name, value]) => `${name}: ${value} not ${app[name]}`)
}

test('C9: hew, its units and theme, and the kit elements are there before the first package script', async ({ page }) => {
  const { pkg, frame } = await openSdkWindow(page, 'sdk-start')
  const first = await inFrame<Record<string, any>>(frame, 'first')
  expect(first.hew).toBe('object')
  expect(first.refusal).toBe('function')
  expect(first.kit).toEqual([true, true, true])
  expect(first.units).toMatchObject({ format: expect.stringMatching(/^(m|cm|mm|arch|frac_in|dec_in)$/), locale: expect.any(String) })
  expect(first.units.precision).toBeDefined()
  expect(['light', 'dark']).toContain(first.theme)
  expect(first.theme).toBe(first.rootTheme)
  expect(first.plugin).toEqual({ id: pkg.id, version: '0.1.0' })
  expect(first.window).toBe('main')
  expect(first.params).toEqual({})
  expect(await inFrame(frame, 'report')).toEqual({ seesFirst: 'first' })
})

test('C10: what the background posts while the page is starting reaches a listener the page registered at top level', async ({ page }) => {
  const { frame } = await openSdkWindow(page, 'sdk-early')
  await expect.poll(() => inFrame(frame, 'events')).toEqual([{ n: 1 }])
})

test('C29: a call goes to the background and back with a 1 MiB buffer transferred both ways', async ({ page }) => {
  const { frame } = await openSdkWindow(page, 'sdk-bytes')
  const result = await frame.evaluate(async () => {
    const hew = (window as unknown as { hew: any }).hew
    const bytes = new Uint8Array(1 << 20)
    for (let i = 0; i < bytes.length; i += 1) bytes[i] = i % 251
    const buffer = bytes.buffer
    const call = hew.background.call('reverse', { buffer }, { transfer: [buffer] })
    const detached = buffer.byteLength
    const back = new Uint8Array((await call).buffer)
    let wrong = 0
    for (let i = 0; i < back.length; i += 1) if (back[i] !== (back.length - 1 - i) % 251) wrong++
    return { detached, length: back.length, wrong }
  })
  expect(result).toEqual({ detached: 0, length: 1 << 20, wrong: 0 })
})

test('T3: every public token is set on the window root, with the theme and color-scheme', async ({ page }) => {
  const { frame } = await openSdkWindow(page, 'sdk-tokens')
  expect(await tokensMatchApp(page, frame)).toEqual([])
  const root = await frame.evaluate(() => [document.documentElement.getAttribute('data-hew-theme'), document.documentElement.style.colorScheme])
  expect(root[0]).toBe(root[1])
  expect(root[0]).toBe(await page.evaluate(() => document.documentElement.dataset.theme))
})

test('T4, T6 and the kit following the theme: an OS scheme change under auto reaches the window and the background', async ({ page }) => {
  await page.emulateMedia({ colorScheme: 'dark' })
  const { frame } = await openSdkWindow(page, 'sdk-scheme')
  const surfaceDark = await computed(frame, '#plain', 'background-color')
  expect(surfaceDark).toBe(await colorOf(frame, '--hew-surface'))
  const accentDark = await computed(frame, '#primary', 'background-color', 'button')

  await page.emulateMedia({ colorScheme: 'light' })
  await expect.poll(() => frame.evaluate(() => document.documentElement.getAttribute('data-hew-theme'))).toBe('light')
  expect(await tokensMatchApp(page, frame)).toEqual([])
  // T6: styled by the token alone, with no script of its own.
  const surfaceLight = await computed(frame, '#plain', 'background-color')
  expect(surfaceLight).not.toBe(surfaceDark)
  expect(surfaceLight).toBe(await colorOf(frame, '--hew-surface'))
  // Button rule 6 and field rule 9: no attribute changed on the elements.
  expect(await computed(frame, '#primary', 'background-color', 'button')).toBe(await colorOf(frame, '--hew-accent-strong'))
  expect(await computed(frame, '#field', 'background-color', 'input')).toBe(await colorOf(frame, '--hew-surface-input'))
  expect(accentDark).not.toBe('rgba(0, 0, 0, 0)')
  expect(await inFrame(frame, 'themes')).toEqual(['light'])
  const background = await frame.evaluate(() => (window as unknown as { hew: any }).hew.background.call('theme'))
  expect(background).toEqual({ theme: 'light' })
})

test('T5: a language change sends the window the tokens again, with the fonts of that language', async ({ page }) => {
  const { frame } = await openSdkWindow(page, 'sdk-language')
  const font = (): Promise<string> => frame.evaluate(() => document.documentElement.style.getPropertyValue('--hew-font'))
  const before = await font()
  await page.evaluate(() => {
    localStorage.setItem('hew.settings.language', 'ar')
    window.dispatchEvent(new StorageEvent('storage', { key: 'hew.settings.language', newValue: 'ar' }))
  })
  await expect.poll(font, { timeout: 15_000 }).not.toBe(before)
  expect(await tokensMatchApp(page, frame)).toEqual([])
  await expect.poll(() => frame.evaluate(() => [document.documentElement.lang.slice(0, 2), document.documentElement.dir])).toEqual(['ar', 'rtl'])
})

test('button rule 5: each variant is styled by its tokens, and disabled is faded', async ({ page }) => {
  const { frame } = await openSdkWindow(page, 'sdk-buttons')
  const css = (id: string, property: string): Promise<string> => computed(frame, id, property, 'button')
  expect(await css('#quiet', 'background-color')).toBe('rgba(0, 0, 0, 0)')
  expect(await css('#quiet', 'color')).toBe(await colorOf(frame, '--hew-text'))
  expect(await css('#quiet', 'border-top-width')).toBe('1px')
  expect(await css('#quiet', 'border-top-color')).toBe(await colorOf(frame, '--hew-border-strong'))
  expect(await css('#primary', 'background-color')).toBe(await colorOf(frame, '--hew-accent-strong'))
  expect(await css('#primary', 'color')).toBe(await colorOf(frame, '--hew-on-accent'))
  expect(await css('#danger', 'color')).toBe(await colorOf(frame, '--hew-danger'))
  expect(await css('#danger', 'border-top-color')).toBe(await colorOf(frame, '--hew-danger'))
  const radius = await frame.evaluate(() => document.documentElement.style.getPropertyValue('--hew-radius'))
  expect(await css('#quiet', 'border-top-left-radius')).toBe(radius)
  const size = await frame.evaluate(() => document.documentElement.style.getPropertyValue('--hew-font-size'))
  expect(await css('#quiet', 'font-size')).toBe(size)
  // The faded look and cursor may sit on the host or on the part.
  const faded = Number(await computed(frame, '#off', 'opacity')) * Number(await css('#off', 'opacity'))
  expect(faded).toBeCloseTo(0.5, 2)
  expect(await css('#off', 'cursor')).toBe('default')

  await frame.locator('#quiet').hover()
  await expect.poll(() => css('#quiet', 'background-color')).toBe(await colorOf(frame, '--hew-surface-hover'))

  // Keyboard focus: a 2px accent outline, on the host or on the part.
  await frame.locator('#primary').click()
  await page.keyboard.press('Tab')
  const outline = await frame.evaluate(() => {
    const host = document.activeElement as HTMLElement
    const part = host.shadowRoot!.querySelector('[part~="button"]')!
    return [host, part].map((el) => {
      const s = getComputedStyle(el)
      return [s.outlineStyle, s.outlineWidth, s.outlineColor]
    })
  })
  const accent = await colorOf(frame, '--hew-accent')
  expect(outline.some(([style, width, color]) => style !== 'none' && width === '2px' && color === accent), JSON.stringify(outline)).toBe(true)
})

test('field rule 8: the field is styled by its tokens, with focus and invalid borders', async ({ page }) => {
  const { frame } = await openSdkWindow(page, 'sdk-fields')
  const box = (id: string, property: string): Promise<string> => computed(frame, id, property, 'input')
  expect(await box('#field', 'background-color')).toBe(await colorOf(frame, '--hew-surface-input'))
  expect(await box('#field', 'color')).toBe(await colorOf(frame, '--hew-text'))
  expect(await box('#field', 'border-top-color')).toBe(await colorOf(frame, '--hew-border-strong'))
  expect(await computed(frame, '#field', 'color', 'label')).toBe(await colorOf(frame, '--hew-text-muted'))
  const placeholder = await frame.evaluate(() => getComputedStyle(document.querySelector('#field')!.shadowRoot!.querySelector('input')!, '::placeholder').color)
  expect(placeholder).toBe(await colorOf(frame, '--hew-text-muted'))
  expect(await box('#bad', 'border-top-color')).toBe(await colorOf(frame, '--hew-danger'))
  expect(await computed(frame, '#bad', 'color', 'message')).toBe(await colorOf(frame, '--hew-danger'))
  await frame.locator('#field input').click()
  await expect.poll(() => box('#field', 'border-top-color')).toBe(await colorOf(frame, '--hew-accent'))
})

test('field rules 3 to 6 with real keys: one input an edit, one change a commit, Escape restores, and no tool changes', async ({ page }) => {
  const { pkg, frame } = await openSdkWindow(page, 'sdk-typing')
  await frame.evaluate(() => {
    const seen: string[] = []
    ;(window as unknown as { seen: string[] }).seen = seen
    for (const type of ['input', 'change']) {
      document.addEventListener(type, (e) => {
        const target = e.target as HTMLElement & { value: string }
        seen.push(`${type}:${target.id}:${target.value}`)
      })
    }
  })
  const seen = (): Promise<string[]> => frame.evaluate(() => (window as unknown as { seen: string[] }).seen.splice(0))
  const tool = (): Promise<string[]> => page.getByRole('radio', { checked: true }).allInnerTexts()
  const before = await tool()

  await expect(frame.locator('#field input')).toHaveCount(1)
  await frame.locator('#field input').click()
  await page.keyboard.press('End')
  await page.keyboard.type('r')
  await page.keyboard.press('Enter')
  expect(await seen()).toEqual(['input:field:startr', 'change:field:startr'])
  expect(await tool()).toEqual(before)

  await page.keyboard.type('x')
  await page.keyboard.press('Escape')
  await expect.poll(() => frame.evaluate(() => (document.getElementById('field') as unknown as { value: string }).value)).toBe('start')
  expect(await seen()).toEqual(['input:field:startrx'])
  // Escape gives the keyboard back to Hew.
  await expect.poll(() => page.evaluate(() => document.activeElement?.tagName)).not.toBe('IFRAME')
  expect(await seen()).toEqual([])
  await waitForState(page, pkg.id, 'activated')
})

// Copy and cut reach the boot script on the frame's window. Playwright's
// `evaluate` in the frame leaves it under a user gesture, so a cut the boot
// script accepts empties the field. The boot script cuts only from a field
// that has the keyboard, and Hew takes it back from a page that moved it in
// with `focus()`, so the field is clicked, and each step checks that it still
// had the keyboard: an unchanged value proves nothing without it.
test("takes the Edit menu's copy and cut from the parent's trusted message alone, and its page never hears them", async ({ page }) => {
  const { frame } = await openSdkWindow(page, 'edit-message')
  await frame.evaluate(() => {
    const field = document.createElement('input')
    field.id = 'edited'
    document.body.appendChild(field)
    const w = window as unknown as { heard: unknown[] }
    w.heard = []
    window.addEventListener('message', (ev) => w.heard.push(ev.data), true)
  })
  await frame.locator('#edited').click()
  const hasKeyboard = (): Promise<boolean> => frame.evaluate(() => document.hasFocus() && document.activeElement?.id === 'edited')
  await expect.poll(hasKeyboard).toBe(true)
  const reset = (): Promise<void> =>
    frame.evaluate(() => {
      const field = document.querySelector<HTMLInputElement>('#edited')!
      field.value = 'abc'
      field.select()
    })
  const value = (): Promise<string> => frame.evaluate(() => document.querySelector<HTMLInputElement>('#edited')!.value)
  // A message queued behind the one under test: once it is heard, that one has been too.
  const settled = async (): Promise<void> => {
    await frame.evaluate(
      () =>
        new Promise<void>((done) => {
          window.addEventListener('message', (ev) => ev.data === 'settled' && done())
          window.postMessage('settled', '*')
        }),
    )
  }
  const cut = { t: 'edit', command: 'cut' }

  // The page's own message: its source is the frame itself.
  await reset()
  await frame.evaluate((m) => window.postMessage(m, '*'), cut)
  await settled()
  expect(await value()).toBe('abc')
  expect(await hasKeyboard()).toBe(true)

  // One the page dispatches naming the parent as its source is not trusted.
  await reset()
  await frame.evaluate((m) => window.dispatchEvent(new MessageEvent('message', { data: m, source: window.parent })), cut)
  expect(await value()).toBe('abc')
  expect(await hasKeyboard()).toBe(true)

  await reset()
  await frame.evaluate(() => ((window as unknown as { heard: unknown[] }).heard.length = 0))
  const element = await frame.frameElement()
  await element.evaluate((el, m) => (el as HTMLIFrameElement).contentWindow!.postMessage(m, '*'), cut)
  await expect.poll(value).toBe('')
  expect(await hasKeyboard()).toBe(true)
  await settled()
  expect(await frame.evaluate(() => (window as unknown as { heard: unknown[] }).heard)).toEqual(['settled'])
})
