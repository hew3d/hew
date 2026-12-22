/**
 * What the document guard of a plugin window (sdk/plugin/src/domGuard.ts)
 * means in the app: the backstop that closes a window, a person's paste and
 * drop, and pages that did nothing wrong. What it keeps out, route by route,
 * is in plugin-realm/guard.spec.ts and plugin-hostile.spec.ts.
 */
import { expect, test, type Frame, type Page } from '@playwright/test'
import {
  askToOpenWindow,
  bootWithPlugins,
  closeLibrary,
  examplePackage,
  installPackage,
  logLines,
  observe,
  openSurface,
  openWindows,
  states,
  surfacePackage,
  surfaceSelector,
  type SurfacePkg,
} from './helpers/pluginRealm'
import { requiresPreview } from './helpers/preview'
import { PRELUDE } from './plugin-realm/guardDriver'
import { listen } from './plugin-realm/listener'

requiresPreview('plugins')
test.setTimeout(120_000)

async function windowOf(page: Page, pkg: SurfacePkg): Promise<Frame> {
  await bootWithPlugins(page)
  await installPackage(page, pkg)
  await closeLibrary(page)
  return openSurface(page, pkg)
}

/** Opens an example's window and resolves with its frame once `ready` is in it. */
async function openExample(page: Page, dir: string, title: string, window: string, ready: string): Promise<Frame> {
  const pkg = { ...examplePackage(dir), title }
  await bootWithPlugins(page)
  await installPackage(page, pkg)
  await closeLibrary(page)
  await askToOpenWindow(page, pkg, window)
  const element = page.locator(surfaceSelector(pkg))
  await expect(element).toHaveCount(1, { timeout: 15_000 })
  const frame = (await (await element.elementHandle())!.contentFrame())!
  await expect(frame.locator(ready)).toBeVisible({ timeout: 15_000 })
  // Onto the window, as a person's pointer is before a click in it: a window
  // the pointer is not over is inert.
  const box = (await element.boundingBox())!
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2)
  return frame
}

// ------------------------------------------------------------ the backstop
//
// The guard keeps a page from making a forbidden element, so these are made
// with functions kept from before the boot script: they stand for the route
// nobody has found yet. The window that has one is closed, and says so.

for (const [what, where] of [
  ['link', 'the document'],
  ['iframe', 'the document'],
  ['meta', 'the document'],
  ['iframe', 'a shadow root'],
] as const) {
  test(`a window that gets a <${what}> into ${where} is closed, with a line in the activity log, and the plugin runs on`, async ({ page }) => {
    await page.addInitScript(PRELUDE)
    const pkg = surfacePackage(`backstop-${what}`)
    const frame = await windowOf(page, pkg)
    await frame
      .evaluate(
        ([name, root]) => {
          const kept = (globalThis as unknown as { __hew_plain: (o: string, n: string) => (...a: unknown[]) => unknown }).__hew_plain
          const el = kept('Document', 'createElement').call(document, name)
          const set = kept('Element', 'setAttribute')
          if (name === 'link') set.call(el, 'rel', 'dns-prefetch')
          if (name === 'meta') {
            set.call(el, 'http-equiv', 'refresh')
            set.call(el, 'content', '9999')
          }
          const at = root === 'the document' ? document.body : document.body.appendChild(document.createElement('div')).attachShadow({ mode: 'open' })
          kept('Node', 'appendChild').call(at, el)
        },
        [what, where] as const,
      )
      // The window can be gone before the call has answered.
      .catch(() => {})
    await expect(page.locator(surfaceSelector(pkg))).toHaveCount(0)
    expect(await openWindows(page, pkg)).toEqual([])
    const lines = (await logLines(page)).filter((l) => l.source === 'plugins' && l.message.includes(pkg.id) && /window main closed/.test(l.message))
    observe(test.info(), `backstop ${what} in ${where}`, lines)
    expect(lines).toHaveLength(1)
    expect((await states(page))[pkg.id]).toBe('activated')
  })
}

test('a shadow root is watched whatever the page did to arrays and objects before it made it', async ({ page }) => {
  await page.addInitScript(PRELUDE)
  const pkg = surfacePackage('backstop-replaced')
  const frame = await windowOf(page, pkg)
  await frame
    .evaluate(() => {
      const kept = (globalThis as unknown as { __hew_plain: (o: string, n: string) => (...a: unknown[]) => unknown }).__hew_plain
      const host = document.body.appendChild(document.createElement('div'))
      const iterate = Array.prototype[Symbol.iterator]
      Array.prototype[Symbol.iterator] = function* () {} as never
      Object.assign(Object.prototype, { characterData: false, characterDataOldValue: true })
      let root: ShadowRoot
      try {
        root = host.attachShadow({ mode: 'open' })
      } finally {
        Array.prototype[Symbol.iterator] = iterate
        for (const key of ['characterData', 'characterDataOldValue']) delete (Object.prototype as unknown as Record<string, unknown>)[key]
      }
      kept('Node', 'appendChild').call(root, kept('Document', 'createElement').call(document, 'iframe'))
    })
    .catch(() => {})
  await expect(page.locator(surfaceSelector(pkg))).toHaveCount(0)
})

// An index assignment is the engine's own: no check stands in front of it, so
// only the backstop answers for an option that holds a forbidden element.
for (const [where, at] of [
  ['a <select>', 'select'],
  ['its options', 'options'],
] as const) {
  test(`a dirty option put into ${where} by index closes the window`, async ({ page }) => {
    await page.addInitScript(PRELUDE)
    const pkg = surfacePackage(`index-${at}`)
    const frame = await windowOf(page, pkg)
    await frame
      .evaluate((to) => {
        const kept = (globalThis as unknown as { __hew_plain: (o: string, n: string) => (...a: unknown[]) => unknown }).__hew_plain
        const link = kept('Document', 'createElement').call(document, 'link')
        kept('Element', 'setAttribute').call(link, 'rel', 'dns-prefetch')
        const option = document.createElement('option')
        kept('Node', 'appendChild').call(option, link)
        const select = document.body.appendChild(document.createElement('select'))
        const list = to === 'select' ? select : select.options
        list[0] = option
      }, at)
      .catch(() => {})
    await expect(page.locator(surfaceSelector(pkg))).toHaveCount(0)
    const lines = (await logLines(page)).filter((l) => l.source === 'plugins' && l.message.includes(pkg.id) && /window main closed/.test(l.message))
    expect(lines).toHaveLength(1)
  })
}

// ---------------------------------------------------------- paste and drop

/** A page that gives `markup` when copied from or dragged, and `plain` as
 *  its text, and whose #to takes either. */
const editor = (markup: string, plain: string): SurfacePkg =>
  surfacePackage('editor', {
    files: {
      'ui/index.html': `<!doctype html><html><head><style>body { margin: 0 } div { width: 180px; height: 40px; margin: 6px; border: 1px solid }</style></head><body>
<div id="from" draggable="true">drag me</div><div id="source" contenteditable="true">copy me</div><div id="to" contenteditable="true"></div><script src="page.js"></script></body></html>`,
      'ui/page.js': `
const give = (data) => { data.setData('text/html', ${JSON.stringify(markup)}); data.setData('text/plain', ${JSON.stringify(plain)}) }
document.addEventListener('copy', (ev) => { give(ev.clipboardData); ev.preventDefault() })
document.getElementById('from').addEventListener('dragstart', (ev) => give(ev.dataTransfer))
document.getElementById('from').dataset.markup = ${JSON.stringify(markup)}
window.report = {}
`,
    },
  })

const paste = async (page: Page, frame: Frame): Promise<void> => {
  // From an editable: elsewhere in a window the copy chord is Hew's.
  await frame.locator('#source').click()
  await page.keyboard.press('ControlOrMeta+a')
  await page.keyboard.press('ControlOrMeta+c')
  await frame.locator('#to').click()
  await page.keyboard.press('ControlOrMeta+v')
}
const drop = async (page: Page, frame: Frame): Promise<void> => {
  const from = (await frame.locator('#from').boundingBox())!
  const to = (await frame.locator('#to').boundingBox())!
  await page.mouse.move(from.x + 20, from.y + 20)
  await page.mouse.down()
  await page.mouse.move(from.x + 40, from.y + 24, { steps: 4 })
  await page.mouse.move(to.x + 40, to.y + 20, { steps: 8 })
  await page.mouse.up()
}

/** The page's own command, which inserts as a paste does. */
const command = async (_page: Page, frame: Frame): Promise<void> => {
  await frame.locator('#to').click()
  await frame.evaluate(() => {
    const e = document.getElementById('from')!
    document.execCommand('insertHTML', false, e.dataset.markup)
  })
}

for (const [act, run] of [
  ['a paste', paste],
  ['the insertHTML command', command],
] as const) {
  test(`${act}: markup that only has a harmless <meta> keeps its formatting`, async ({ page }) => {
    const frame = await windowOf(page, editor('<meta charset="utf-8"><b>k</b><i>z</i>', 'kz'))
    await run(page, frame)
    const to = frame.locator('#to')
    await expect(to).toHaveText('kz')
    observe(test.info(), `${act} harmless meta`, await to.innerHTML())
    // An engine may write the same look its own way; plain text it is not.
    const look = await to.evaluate((el) => {
      const of = (c: string): CSSStyleDeclaration => {
        const w = document.createTreeWalker(el, NodeFilter.SHOW_TEXT)
        while (w.nextNode()) if (w.currentNode.textContent!.includes(c)) return getComputedStyle(w.currentNode.parentElement!)
        return getComputedStyle(el)
      }
      return { bold: Number(of('k').fontWeight) >= 600, italic: of('z').fontStyle }
    })
    expect(look).toEqual({ bold: true, italic: 'italic' })
  })

  test(`${act}: markup that has a link hint, a frame and a refresh brings in only its text`, async ({ page }) => {
    const ear = await listen()
    try {
      const hint = `<link rel="preconnect" href="${ear.url}">`
      const frame = await windowOf(page, editor(`<b>k</b>${hint}<iframe srcdoc="${hint.replace(/"/g, '&quot;')}"></iframe><meta http-equiv="refresh" content="0;url=${ear.url}"><i>z</i>`, 'kz'))
      await run(page, frame)
      const to = frame.locator('#to')
      await expect(to).toHaveText('kz')
      expect(await to.evaluate((el) => el.querySelectorAll('link, iframe, meta').length)).toBe(0)
      await page.waitForTimeout(1500)
      expect(ear.seen).toEqual([])
    } finally {
      await ear.close()
    }
  })
}

// A window takes no drop of its own: Hew's boot script refuses each one.
test('a drop of markup with a link hint brings in nothing', async ({ page }) => {
  const ear = await listen()
  try {
    const frame = await windowOf(page, editor(`<b>k</b><link rel="preconnect" href="${ear.url}">`, 'k'))
    const drops = await frame.evaluateHandle(() => {
      const seen: string[] = []
      for (const type of ['dragstart', 'drop']) window.addEventListener(type, () => seen.push(type))
      return seen
    })
    await drop(page, frame)
    await expect.poll(() => drops.evaluate((d) => d.join()), { message: 'the drag was made' }).toBe('dragstart,drop')
    await page.waitForTimeout(1500)
    expect(await frame.locator('#to').innerHTML()).toBe('')
    expect(ear.seen).toEqual([])
  } finally {
    await ear.close()
  }
})

// --------------------------------------------- pages that did nothing wrong

test('a page that calls document.write keeps its page and its button, and its author gets one line saying so', async ({ page }) => {
  const said: string[] = []
  page.on('console', (m) => said.push(m.text()))
  const frame = await openExample(page, 'doc-write', 'Document Write', 'page', '#ping')
  await expect(frame.locator('#intro')).toHaveText('Before the script runs.')
  await expect(frame.locator('#written')).toHaveCount(0)
  await frame.locator('#ping').click()
  await expect(frame.locator('#answer')).toHaveText('The host heard it.')
  // Later calls, and the other two, do nothing either, and add no line.
  await frame.evaluate(() => {
    document.write('<p id="again">again</p>')
    document.writeln('<p id="again">again</p>')
    document.open()
  })
  await expect(frame.locator('#again')).toHaveCount(0)
  await expect(frame.locator('#intro')).toBeVisible()
  await frame.locator('#ping').click()
  await expect(frame.locator('#answer')).toHaveText('The host heard it.')
  expect(said.filter((l) => /document.*write|write.*document/.test(l))).toHaveLength(1)
})

test('an example plugin’s window works under the Trusted Types policy', async ({ page }) => {
  const errors: string[] = []
  page.on('console', (m) => {
    if (m.type() === 'error') errors.push(m.text())
  })
  const frame = await openExample(page, 'cutlist-lite', 'Cut List', 'main', '#ping')
  expect(await frame.evaluate(() => (window as unknown as { trustedTypes?: { defaultPolicy: unknown } }).trustedTypes?.defaultPolicy != null), 'the window has Hew’s policy').toBe(true)
  await expect(frame.locator('#summary')).toHaveText(/^\d+ of \d+ parts$/)
  const before = await frame.locator('#status').textContent()
  await frame.locator('#ping').click()
  await expect(frame.locator('#status')).not.toHaveText(before ?? '')
  expect(errors.filter((e) => /Trusted/i.test(e))).toEqual([])
})
