import { isMac } from './helpers/platform'
import { expect, test, type Frame, type Page } from './helpers/test'
import {
  bootWithPlugins,
  closeLibrary,
  crashInfo,
  installPackage,
  objectCount,
  drawBox,
  openSurface,
  stateHash,
  states,
  surfacePackage,
  surfaceSelector,
  type SurfacePkg,
} from './helpers/pluginRealm'

/**
 * Keys pressed in a plugin's window, through the real boot script, host and
 * keymap (CB-SURFACE-CONTRACT.md 6.2 to 6.4). Every press is the browser's
 * own. A case that expects nothing to happen first moves to a tool the key
 * would leave, and ends by showing that a key from the same window still
 * reaches Hew.
 */

declare global {
  interface Window {
    __hew_test?: import('../src/test/harness').HewTestHarness
  }
}

test.setTimeout(120_000)

/** The command key: Cmd on a Mac, Ctrl elsewhere. */
const MOD = isMac ? 'Meta' : 'Control'

interface Keys {
  seen: { key: string; ctrl: boolean; meta: boolean; prevented: boolean }[]
  pressed: { count: number }
}

interface Hooks {
  surfaceEdit(command: string, clipboardText: string | null): boolean
}

/** How long a key that should do nothing is given to do something. */
const SETTLE_MS = 600

interface Opened {
  pkg: SurfacePkg
  frame: Frame
}

/** A window of a plugin granted `permissions`. */
async function openKeys(page: Page, row: string, permissions: string[]): Promise<Opened> {
  await bootWithPlugins(page)
  const pkg = surfacePackage(row, { scripts: ['keys'], permissions })
  await installPackage(page, pkg)
  await closeLibrary(page)
  return { pkg, frame: await openSurface(page, pkg) }
}

/** Hew's own dialogs that take the keyboard: in a browser, Save and Save As
 *  of a new document begin with one. A plugin's window is not one. */
const modals = (page: Page) => page.locator('[role="dialog"]:not([aria-modal="false"])')

const tool = (page: Page, name: string) => page.getByRole('radio', { name, exact: true }).first()

const expectTool = async (page: Page, name: string): Promise<void> => {
  await expect(tool(page, name)).toBeChecked()
}

/** Puts the focus in the window, on its page and on no control. */
async function focusPage({ frame }: Opened): Promise<void> {
  await frame.locator('#go').click()
  await frame.evaluate(() => (document.activeElement as HTMLElement | null)?.blur())
}

const frameHasFocus = (page: Page, pkg: SurfacePkg): Promise<boolean> =>
  page.evaluate((selector) => document.activeElement === document.querySelector(selector), surfaceSelector(pkg))

const report = (frame: Frame): Promise<Keys> => frame.evaluate(() => (window as unknown as { report: Keys }).report)

/** The window's keys still reach Hew, and nothing stopped the plugin. */
async function expectStillHeard(page: Page, opened: Opened): Promise<void> {
  await focusPage(opened)
  await page.keyboard.press('c')
  await expectTool(page, 'Circle')
  expect((await states(page))[opened.pkg.id]).toBe('activated')
  expect(await crashInfo(page, opened.pkg)).toBeNull()
}

test('S19: from a view-only plugin’s window, no key changes or saves the model', async ({ page }) => {
  const opened = await openKeys(page, 'keys-view', ['model.read', 'view'])
  const downloads: string[] = []
  page.on('download', (d) => downloads.push(d.suggestedFilename()))
  const objects = await drawBox(page)
  await page.evaluate(() => window.__hew_test!.selectAll())
  const hash = await stateHash(page)
  await focusPage(opened)
  expect(await frameHasFocus(page, opened.pkg)).toBe(true)
  // One at a time: a redo that got through must not hide an undo that did.
  // Delete, Backspace and Cut are the person's own from the bare page (R55):
  // `plugin-menu-unfocused.spec.ts`.
  for (const chord of ['z', 'Shift+Z', 'y', 's', 'Shift+S', 'v', 'n', 'g'].map((key) => `${MOD}+${key}`)) {
    await page.keyboard.press(chord)
    await page.waitForTimeout(SETTLE_MS)
    expect(await objectCount(page), chord).toBe(objects)
    expect(await stateHash(page), chord).toBe(hash)
    await expect(modals(page), chord).toHaveCount(0)
  }
  expect(downloads).toEqual([])
  await expect(page.locator(surfaceSelector(opened.pkg))).toHaveCount(1)
  // The command chords were still kept from the browser.
  const commands = (await report(opened.frame)).seen.filter((k) => (k.ctrl || k.meta) && k.key !== MOD && k.key !== 'Shift')
  expect(commands.length).toBeGreaterThan(5)
  expect(commands.filter((k) => !k.prevented)).toEqual([])
  await expectStillHeard(page, opened)
})

test('with model.write, Undo and Redo from the window act on the model, Delete does from the bare page, and Save does not', async ({ page }) => {
  const opened = await openKeys(page, 'keys-write', ['model.read', 'model.write'])
  const objects = await drawBox(page)
  await page.evaluate(() => window.__hew_test!.selectAll())
  await focusPage(opened)
  await page.keyboard.press(`${MOD}+s`)
  await page.waitForTimeout(SETTLE_MS)
  expect(await objectCount(page)).toBe(objects)
  await expect(modals(page)).toHaveCount(0)
  await page.keyboard.press('Delete')
  await expect.poll(() => objectCount(page)).toBe(objects - 1)
  await page.keyboard.press(`${MOD}+z`)
  await expect.poll(() => objectCount(page)).toBe(objects)
  await page.keyboard.press(`${MOD}+z`)
  await expect.poll(() => objectCount(page)).toBe(objects - 1)
  await page.keyboard.press(`${MOD}+Shift+Z`)
  await expect.poll(() => objectCount(page)).toBe(objects)
})

test('events and messages the page makes itself reach nothing', async ({ page }) => {
  const opened = await openKeys(page, 'keys-forge', ['model.read', 'model.write'])
  const objects = await drawBox(page)
  await focusPage(opened)
  await page.keyboard.press('l')
  await expectTool(page, 'Line')
  const hash = await stateHash(page)
  await opened.frame.evaluate(() => {
    const press = (key: string, code: string, ctrlKey: boolean): void => {
      document.body.dispatchEvent(new KeyboardEvent('keydown', { key, code, ctrlKey, bubbles: true, composed: true }))
    }
    press('z', 'KeyZ', true)
    press('r', 'KeyR', false)
    // Not on the host port: nothing listens for it on the page.
    const forged = { t: 'key_forward', key: 'z', code: 'KeyZ', keyCode: 90, alt: false, ctrl: true, meta: false, shift: false, repeat: false, isComposing: false }
    window.parent.postMessage(forged, '*')
    window.parent.postMessage({ ...forged, key: 'r', code: 'KeyR', ctrl: false }, '*')
  })
  await page.waitForTimeout(SETTLE_MS)
  expect(await frameHasFocus(page, opened.pkg)).toBe(true)
  await expectTool(page, 'Line')
  expect(await objectCount(page)).toBe(objects)
  expect(await stateHash(page)).toBe(hash)
  await expectStillHeard(page, opened)
})

test('keys typed in a text field, a shadow root’s included, stay in the page', async ({ page }) => {
  const opened = await openKeys(page, 'keys-fields', ['model.read', 'model.write'])
  const { frame } = opened
  const objects = await drawBox(page)
  await focusPage(opened)
  await page.keyboard.press('l')
  await expectTool(page, 'Line')
  const before = (await report(frame)).seen.length
  for (const id of ['field', 'area', 'editable', 'inner']) {
    await test.step(id, async () => {
      const field = frame.locator(`#${id}`)
      await field.click()
      await page.keyboard.type('r c')
      await expect.poll(() => field.evaluate((el) => (el as HTMLInputElement).value ?? el.textContent)).toContain('r')
      await page.keyboard.press(`${MOD}+a`)
      await page.keyboard.press('Delete')
      await page.keyboard.press(`${MOD}+z`)
      await page.waitForTimeout(SETTLE_MS)
      await expectTool(page, 'Line')
      expect(await objectCount(page)).toBe(objects)
    })
  }
  await test.step('select', async () => {
    await frame.locator('#choose').focus()
    await page.keyboard.press('r')
    await page.waitForTimeout(SETTLE_MS)
    await expectTool(page, 'Line')
  })
  const typed = (await report(frame)).seen
  expect(typed.slice(0, before), 'the key Hew took from the bare page').toContainEqual({ key: 'l', ctrl: false, meta: false, prevented: true })
  expect(typed.slice(before).length).toBeGreaterThan(10)
  expect(typed.slice(before).filter((k) => k.prevented), 'nothing typed in a field is prevented').toEqual([])
  await expectStillHeard(page, opened)
})

/** The form controls that are not text fields (CB-RULINGS R56). */
const KEYLESS: Record<string, string> = {
  checkbox: '<input id="own" type="checkbox">',
  radio: '<input id="own" type="radio" name="r"><input id="other" type="radio" name="r">',
  range: '<input id="own" type="range" min="0" max="10" value="5">',
  color: '<input id="own" type="color">',
  file: '<input id="own" type="file">',
  button: '<input id="own" type="button" value="own">',
  select: '<select id="own"><option>alpha</option><option>beta</option><option>circle</option></select>',
}

for (const [name, html] of Object.entries(KEYLESS)) {
  test(`with a ${name} focused, chords reach Hew and its own keys stay with it`, async ({ page }) => {
    const opened = await openKeys(page, `keys-keyless-${name}`, ['model.read', 'model.write'])
    const { frame } = opened
    await focusPage(opened)
    await page.keyboard.press('l')
    await expectTool(page, 'Line')
    const empty = await objectCount(page)
    const objects = await drawBox(page)
    await page.evaluate(() => window.__hew_test!.selectAll())
    await frame.evaluate((markup) => {
      const holder = document.createElement('div')
      holder.innerHTML = markup
      document.body.append(holder)
      document.getElementById('own')!.focus()
    }, html)
    const own = frame.locator('#own')
    const edit = (command: string): Promise<boolean> =>
      page.evaluate((c) => (window.__hew_test as unknown as { plugins: Hooks }).plugins.surfaceEdit(c, null), command)
    await page.waitForTimeout(SETTLE_MS)
    const before = (await report(frame)).seen.length
    await test.step('Delete, Backspace, Cut and the menu change nothing', async () => {
      for (const key of ['Delete', 'Backspace', `${MOD}+x`]) await page.keyboard.press(key)
      for (const command of ['edit-delete', 'edit-cut']) expect(await edit(command), command).toBe(true)
      await page.waitForTimeout(SETTLE_MS)
      expect(await objectCount(page)).toBe(objects)
    })
    await test.step('its own keys', async () => {
      await page.keyboard.press('5')
      if (name === 'checkbox') {
        await page.keyboard.press('Space')
        await page.waitForTimeout(SETTLE_MS)
        await expect(own).toBeChecked()
      }
      if (name === 'range') {
        await page.keyboard.press('ArrowRight')
        await expect(own).toHaveValue('6')
      }
      if (name === 'radio') {
        await page.keyboard.press('ArrowRight')
        await expect(frame.locator('#other')).toBeChecked()
      }
      // Not on a Mac, where Chromium's arrow opens the list instead.
      if (name === 'select' && !isMac) {
        await page.keyboard.press('ArrowDown')
        await expect(own).toHaveValue('beta')
      }
      await page.waitForTimeout(SETTLE_MS)
      await expectTool(page, 'Line')
      const mine = (await report(frame)).seen.slice(before).filter((k) => ['5', ' ', 'ArrowRight', 'ArrowDown'].includes(k.key))
      expect(mine.filter((k) => k.prevented)).toEqual([])
    })
    await test.step('chords', async () => {
      // The menu's Undo is the model's: the control is no text field.
      expect(await edit('undo')).toBe(false)
      await page.keyboard.press(`${MOD}+z`)
      await expect.poll(() => objectCount(page)).toBe(empty)
      await page.keyboard.press(`${MOD}+Shift+Z`)
      await expect.poll(() => objectCount(page)).toBe(objects)
      await page.keyboard.press(`${MOD}+s`)
      await page.waitForTimeout(SETTLE_MS)
      await expect(modals(page)).toHaveCount(0)
      expect((await report(frame)).seen.filter((k) => (k.ctrl || k.meta) && k.key === 's' && !k.prevented)).toEqual([])
    })
    await test.step('a letter', async () => {
      await page.keyboard.press('c')
      if (name === 'select') {
        await expect(own).toHaveValue('circle')
        await page.waitForTimeout(SETTLE_MS)
        await expectTool(page, 'Line')
      } else {
        await expectTool(page, 'Circle')
      }
    })
    await expectStillHeard(page, opened)
  })
}

test('Enter, Tab, the arrows, the digits and a bare modifier stay in the page', async ({ page }) => {
  const opened = await openKeys(page, 'keys-kept', ['model.read'])
  await focusPage(opened)
  await page.keyboard.press('l')
  await expectTool(page, 'Line')
  // 1 to 6 are tools' keys in Hew itself.
  for (const k of ['1', '2', '5', 'Digit4', 'Numpad5', 'Control+1', 'Enter', 'ArrowUp', 'ArrowDown', 'ArrowLeft', 'ArrowRight', 'Shift', 'Tab']) {
    await focusPage(opened)
    await page.keyboard.press(k)
  }
  await page.waitForTimeout(SETTLE_MS)
  await expectTool(page, 'Line')
  await expectStillHeard(page, opened)
})

test('Space on a button presses it; Space on the page selects the Select tool', async ({ page }) => {
  const opened = await openKeys(page, 'keys-space', ['model.read'])
  await focusPage(opened)
  await page.keyboard.press('l')
  await expectTool(page, 'Line')
  await opened.frame.locator('#press').focus()
  await page.keyboard.press('Space')
  await expect.poll(async () => (await report(opened.frame)).pressed.count).toBe(1)
  await page.waitForTimeout(SETTLE_MS)
  await expectTool(page, 'Line')
  await focusPage(opened)
  await page.keyboard.press('Space')
  await expectTool(page, 'Select')
})

for (const [where, selector] of [
  ['on the page', null],
  ['in a text field', '#field'],
] as const) {
  test(`Escape ${where} returns the focus to Hew, whose keys then work as ever`, async ({ page }) => {
    const opened = await openKeys(page, `keys-escape-${selector === null ? 'page' : 'field'}`, ['model.read'])
    if (selector === null) await focusPage(opened)
    else await opened.frame.locator(selector).click()
    expect(await frameHasFocus(page, opened.pkg)).toBe(true)
    await page.keyboard.press('Escape')
    await expect.poll(() => frameHasFocus(page, opened.pkg)).toBe(false)
    // A digit stays in a window and acts in Hew: the key is Hew's now.
    await page.keyboard.press('l')
    await expectTool(page, 'Line')
    await page.keyboard.press('1')
    await expectTool(page, 'Select')
    await expect(page.locator(surfaceSelector(opened.pkg))).toHaveCount(1)
  })
}

// The projection switch is forwarded whatever the grant only while this
// holds. It needs no window: it is about the command itself.
test('the parallel projection switch changes the camera and nothing in the document', async ({ page }) => {
  await page.addInitScript(() => {
    localStorage.setItem('hew.settings.keybindings', JSON.stringify({ 'toggle-parallel-projection': ['J'] }))
  })
  await bootWithPlugins(page)
  await closeLibrary(page)
  await drawBox(page)
  const projection = (): Promise<string> => page.evaluate(() => window.__hew_test!.getProjection())
  const viewStyle = (): Promise<string | null> => page.evaluate(() => window.__hew_test!.getViewStyleJson())
  const hash = await stateHash(page)
  const style = await viewStyle()
  for (const expected of ['parallel', 'perspective']) {
    await page.keyboard.press('j')
    await expect.poll(projection).toBe(expected)
    await page.waitForTimeout(SETTLE_MS)
    expect(await stateHash(page), expected).toBe(hash)
    expect(await viewStyle(), expected).toBe(style)
  }
})

test('R11: a native Edit command given to a focused text field edits the field, not the model', async ({ page }) => {
  // The commands come from the macOS native menu, which no browser has: the
  // hook stands where that menu's event arrives.
  const opened = await openKeys(page, 'keys-edit', ['model.read'])
  const objects = await drawBox(page)
  await page.evaluate(() => window.__hew_test!.selectAll())
  const edit = (command: string, text: string | null = null): Promise<boolean> =>
    page.evaluate(([c, t]) => (window.__hew_test as unknown as { plugins: Hooks }).plugins.surfaceEdit(c as string, t), [command, text] as const)
  const field = opened.frame.locator('#field')
  await field.click()
  await page.keyboard.type('hello')
  await page.waitForTimeout(SETTLE_MS)
  expect(await edit('edit-select-all')).toBe(true)
  expect(await edit('edit-paste', 'bye')).toBe(true)
  await expect(field).toHaveValue('bye')
  expect(await edit('edit-select-all')).toBe(true)
  expect(await edit('edit-delete')).toBe(true)
  await expect(field).toHaveValue('')
  expect(await edit('undo')).toBe(true)
  await expect(field).toHaveValue('bye')
  expect(await objectCount(page)).toBe(objects)
  // Out of the field and off every control, Delete is the model's and Paste
  // is dropped.
  await focusPage(opened)
  await page.waitForTimeout(SETTLE_MS)
  expect(await edit('edit-paste', 'no')).toBe(true)
  expect(await edit('edit-delete')).toBe(false)
  expect(await edit('undo')).toBe(false)
  await page.waitForTimeout(SETTLE_MS)
  await expect(field).toHaveValue('bye')
  expect(await objectCount(page)).toBe(objects)
})

test('the focus is reported where it is: moves inside one shadow root, a closed root’s field, a region that stops being editable, a removed field', async ({ page }) => {
  await bootWithPlugins(page)
  const pkg = surfacePackage('keys-roots', { scripts: ['focus-roots'], permissions: ['model.read', 'model.write'] })
  await installPackage(page, pkg)
  await closeLibrary(page)
  const frame = await openSurface(page, pkg)
  const opened = { pkg, frame }
  const objects = await drawBox(page)
  // Whether a native Undo now would go to the window's field (true) or to
  // the model (false): the host's view of the focus.
  const undoToField = (): Promise<boolean> =>
    page.evaluate(() => (window.__hew_test as unknown as { plugins: Hooks }).plugins.surfaceEdit('undo', null))
  await focusPage(opened)
  await page.keyboard.press('l')
  await expectTool(page, 'Line')

  await test.step('a button, then a field, in one shadow root', async () => {
    await frame.locator('#ob').click()
    await expect.poll(undoToField).toBe(false)
    await frame.locator('#oi').click()
    await expect.poll(undoToField).toBe(true)
    await frame.locator('#ob').click()
    await expect.poll(undoToField).toBe(false)
  })

  await test.step('a region that stops being editable while it has the focus', async () => {
    await frame.locator('#region').click()
    expect(await frame.evaluate(() => document.activeElement?.id)).toBe('region')
    await expect.poll(undoToField).toBe(true)
    await frame.evaluate(() => (window as unknown as { roots: { unedit(): boolean } }).roots.unedit())
    await expect.poll(undoToField).toBe(false)
  })

  await test.step('a field removed while it has the focus', async () => {
    await frame.locator('#gone').click()
    await expect.poll(undoToField).toBe(true)
    await frame.evaluate(() => (window as unknown as { roots: { drop(): boolean } }).roots.drop())
    await expect.poll(undoToField).toBe(false)
  })

  await test.step('no root is made from markup, where the boot script could not see its field: the template stays a template', async () => {
    const declarative = (how: string, mode: string): Promise<string> =>
      frame.evaluate(([h, m]) => (window as unknown as { roots: { declarative(how: string, mode: string): string } }).roots.declarative(h, m), [how, mode] as const)
    // `Document.parseHTMLUnsafe` is not in a window at all.
    for (const mode of ['closed', 'CLOSED', 'open']) {
      for (const how of ['setHTMLUnsafe', 'shadowSetHTMLUnsafe', 'nested']) expect(await declarative(how, mode), how).toBe('made')
      expect(await declarative('parseHTMLUnsafe', mode)).toBe('TypeError')
      const left = await frame.evaluate((m) => {
        const dsd = document.querySelector(`#dsdhost-${m} #dsd`)!
        return { root: dsd.shadowRoot, template: dsd.querySelector('template')?.hasAttribute('shadowrootmode') }
      }, mode)
      expect(left, mode).toEqual({ root: null, template: false })
    }
    for (const how of ['setHTMLUnsafe', 'parseHTMLUnsafe', 'nested']) {
      const svg = await frame.evaluate((h) => (window as unknown as { roots: { svgTemplate(how: string): string } }).roots.svgTemplate(h), how)
      expect(svg, `SVG template, ${how}`).toBe(how === 'parseHTMLUnsafe' ? 'TypeError' : 'made')
    }
  })

  // Last: Chrome may move a focus that has nowhere to go back to a field
  // whose text is selected, as this step's is.
  await test.step('a closed shadow root’s field keeps its keys', async () => {
    await frame.locator('#closedhost').click({ position: { x: 20, y: 10 } })
    await expect.poll(undoToField).toBe(true)
    await page.keyboard.type('r c')
    await page.keyboard.press(`${MOD}+a`)
    await page.waitForTimeout(SETTLE_MS)
    await expectTool(page, 'Line')
    expect(await frame.evaluate(() => (window as unknown as { roots: { closedValue(): string } }).roots.closedValue())).toBe('r c')
    const seen = (await report(frame)).seen.filter((k) => k.key === 'a' && (k.ctrl || k.meta))
    expect(seen.length).toBeGreaterThan(0)
    expect(seen.filter((k) => k.prevented), 'Ctrl+A in the field is the field’s').toEqual([])
  })

  expect(await objectCount(page)).toBe(objects)
  await expectStillHeard(page, opened)
})

test('Select None from the native menu while a window has the focus leaves the model’s selection alone', async ({ page }) => {
  const opened = await openKeys(page, 'keys-select-none', ['model.read'])
  await drawBox(page)
  await page.evaluate(() => window.__hew_test!.selectAll())
  const edit = (command: string): Promise<boolean> =>
    page.evaluate((c) => (window.__hew_test as unknown as { plugins: Hooks }).plugins.surfaceEdit(c, null), command)
  await opened.frame.locator('#field').click()
  await page.waitForTimeout(SETTLE_MS)
  expect(await edit('edit-select-none'), 'in a field').toBe(true)
  await focusPage(opened)
  await page.waitForTimeout(SETTLE_MS)
  expect(await edit('edit-select-none'), 'out of one').toBe(true)
})
