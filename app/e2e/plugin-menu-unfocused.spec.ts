import { isMac } from './helpers/platform'
import { CLIPBOARD_ACCESS, expect, test, type Frame, type Page } from './helpers/test'
import { bootWithPlugins, closeLibrary, drawBox, installPackage, objectCount, openSurface, surfacePackage, surfaceSelector, type SurfacePkg } from './helpers/pluginRealm'

/** The command key: Cmd on a Mac, Ctrl elsewhere. */
const MOD = isMac ? 'Meta' : 'Control'

/**
 * Delete, Backspace and Cut from a plugin window that has the keyboard: the
 * model's when nothing in the window is focused, the page's when one of its
 * controls is or when its page handles the key (CB-RULINGS R55). The native
 * macOS menu is stood in for by the harness hook where its event arrives
 * (`surfaceEdit`): an answer of `false` hands the command to the model,
 * `true` means the window took it.
 */

test.setTimeout(120_000)
test.use(CLIPBOARD_ACCESS)

const HEW_FIELD = 'input[placeholder^="Filter outliner"]'
/** How long a key that should do nothing is given to do something. */
const SETTLE_MS = 600

interface Hooks {
  surfaceEdit(command: string, clipboardText: string | null): boolean
}

const edit = (page: Page, command: string): Promise<boolean> =>
  page.evaluate((c) => (window.__hew_test as unknown as { plugins: Hooks }).plugins.surfaceEdit(c, null), command)

interface Opened {
  pkg: SurfacePkg
  frame: Frame
  objects: number
}

/** Field holding `abc`, then a Hew field, then a press on a blank part. */
async function reenterByBlank(page: Page, row: string): Promise<Opened> {
  await bootWithPlugins(page)
  const pkg = surfacePackage(row, { scripts: ['keys'], permissions: ['model.read'] })
  await installPackage(page, pkg)
  await closeLibrary(page)
  const objects = await drawBox(page)
  await page.evaluate(() => window.__hew_test!.selectAll())
  const frame = await openSurface(page, pkg)
  await frame.locator('#field').click()
  await page.keyboard.type('abc')
  await leaveAndReturn(page, pkg)
  return { pkg, frame, objects }
}

async function leaveAndReturn(page: Page, pkg: SurfacePkg): Promise<void> {
  await page.locator(HEW_FIELD).click()
  await page.waitForTimeout(500)
  const area = (await page.locator(surfaceSelector(pkg)).boundingBox())!
  await page.mouse.click(area.x + area.width - 40, area.y + area.height - 40)
  await expect(page.locator(surfaceSelector(pkg))).toBeFocused()
  await page.waitForTimeout(500)
}

/** A range kept in rich text, with nothing focused. */
async function keepRange(page: Page, { frame, pkg }: Opened): Promise<() => Promise<string[]>> {
  await frame.evaluate(() => {
    const region = document.createElement('div')
    region.id = 'region'
    region.contentEditable = 'true'
    region.textContent = 'editable words'
    document.body.append(region)
  })
  await frame.locator('#region').click()
  await page.keyboard.press('End')
  for (let i = 0; i < 5; i++) await page.keyboard.press('Shift+ArrowLeft')
  await leaveAndReturn(page, pkg)
  const state = (): Promise<string[]> => frame.evaluate(() => [getSelection()!.toString(), document.getElementById('region')!.textContent!, document.activeElement!.tagName])
  expect(await state()).toEqual(['words', 'editable words', 'BODY'])
  return state
}

/** The keys that remove the model's selection. */
const REMOVING = ['Delete', 'Backspace', `${MOD}+x`]

for (const command of ['edit-delete', 'edit-cut']) {
  test(`menu: ${command} with nothing focused is the model’s`, async ({ page }) => {
    const { frame } = await reenterByBlank(page, `unfocused-${command}`)
    expect(await frame.evaluate(() => document.activeElement?.tagName)).toBe('BODY')
    expect(await edit(page, command), 'the window consumed the command').toBe(false)
    await expect(frame.locator('#field')).toHaveValue('abc')
  })
}

for (const key of REMOVING) {
  test(`key: ${key} with nothing focused deletes Hew’s selection, with no grant to write`, async ({ page }) => {
    const { frame, objects } = await reenterByBlank(page, `unfocused-${key.toLowerCase().replace('+', '-')}`)
    await page.keyboard.press(key)
    await expect.poll(() => objectCount(page), { timeout: 3000 }).toBe(objects - 1)
    await expect(frame.locator('#field')).toHaveValue('abc')
  })
}

test('with a control focused the keys and the menu leave the model alone', async ({ page }) => {
  const { frame, objects } = await reenterByBlank(page, 'unfocused-control')
  await frame.evaluate(() => {
    const box = document.createElement('input')
    box.type = 'checkbox'
    box.id = 'box'
    document.body.append(box)
  })
  for (const control of ['#go', '#box', '#choose']) {
    await frame.locator(control).focus()
    await page.waitForTimeout(SETTLE_MS)
    for (const key of REMOVING) await page.keyboard.press(key)
    for (const command of ['edit-delete', 'edit-cut']) expect(await edit(page, command), `${command} at ${control}`).toBe(true)
    await page.waitForTimeout(SETTLE_MS)
    expect(await objectCount(page), control).toBe(objects)
  }
})

for (const how of ['preventDefault', 'stopPropagation'] as const) {
  test(`a page that handles the key with ${how} on the document keeps it`, async ({ page }) => {
    const { frame, objects } = await reenterByBlank(page, `unfocused-${how.toLowerCase()}`)
    await frame.evaluate((h) => {
      const w = window as unknown as { heard: string[] }
      w.heard = []
      document.addEventListener('keydown', (ev) => {
        w.heard.push(ev.key)
        ev[h]()
      })
    }, how)
    for (const key of REMOVING) await page.keyboard.press(key)
    await page.waitForTimeout(SETTLE_MS)
    expect(await objectCount(page)).toBe(objects)
    expect(await frame.evaluate(() => (window as unknown as { heard: string[] }).heard)).toEqual(['Delete', 'Backspace', MOD, 'x'])
  })
}

test('a listener added on the window after the first key still keeps the key', async ({ page }) => {
  const { frame, objects } = await reenterByBlank(page, 'unfocused-late')
  await page.keyboard.press('Delete')
  await expect.poll(() => objectCount(page)).toBe(objects - 1)
  await page.keyboard.press(`${MOD}+z`)
  await frame.evaluate(() => addEventListener('keydown', (ev) => ev.preventDefault()))
  await page.evaluate(() => window.__hew_test!.selectAll())
  const before = await objectCount(page)
  await page.keyboard.press('Delete')
  await page.waitForTimeout(SETTLE_MS)
  expect(await objectCount(page)).toBe(before)
})

test('a forged key_forward for Delete is ignored', async ({ page }) => {
  const { frame, objects } = await reenterByBlank(page, 'unfocused-forged')
  await frame.evaluate(() => {
    document.body.dispatchEvent(new KeyboardEvent('keydown', { key: 'Delete', code: 'Delete', bubbles: true, composed: true }))
    const forged = { t: 'key_forward', key: 'Delete', code: 'Delete', keyCode: 46, alt: false, ctrl: false, meta: false, shift: false, repeat: false, isComposing: false }
    window.parent.postMessage(forged, '*')
  })
  await page.waitForTimeout(SETTLE_MS)
  expect(await objectCount(page)).toBe(objects)
})

test('with a range kept in rich text, Cut is the model’s, the region is unchanged, and Copy takes the text', async ({ page }) => {
  const opened = await reenterByBlank(page, 'unfocused-range')
  const state = await keepRange(page, opened)
  const kept = await state()
  const clipboard = (): Promise<string> => page.evaluate(() => navigator.clipboard.readText())
  await page.evaluate(() => navigator.clipboard.writeText('before'))
  expect(await edit(page, 'edit-copy'), 'menu Copy').toBe(true)
  await expect.poll(clipboard).toBe('words')
  expect(await edit(page, 'edit-cut'), 'menu Cut').toBe(false)
  expect(await edit(page, 'edit-delete'), 'menu Delete').toBe(false)
  expect(await state()).toEqual(kept)
  await page.keyboard.press(`${MOD}+x`)
  await expect.poll(() => objectCount(page)).toBe(opened.objects - 1)
  expect(await state()).toEqual(kept)
})

for (const key of REMOVING) {
  for (const how of ['nothing', 'preventDefault', 'stopPropagation'] as const) {
    test(`with a range kept in rich text, ${key} and a page doing ${how}: the region is unchanged`, async ({ page }) => {
      const opened = await reenterByBlank(page, `unfocused-kept-${key.toLowerCase().replace('+', '-')}-${how.toLowerCase()}`)
      const state = await keepRange(page, opened)
      const kept = await state()
      if (how !== 'nothing') await opened.frame.evaluate((h) => document.addEventListener('keydown', (ev) => ev[h]()), how)
      await page.keyboard.press(key)
      await page.waitForTimeout(SETTLE_MS)
      expect(await state()).toEqual(kept)
      expect(await objectCount(page)).toBe(opened.objects - (how === 'nothing' ? 1 : 0))
    })
  }
}

/** A focusable element of the page, put in its document. */
async function addFocusable(frame: Frame, id: string, attributes: Record<string, string>): Promise<void> {
  await frame.evaluate(([id, attributes]) => {
    const el = document.createElement('div')
    el.id = id
    el.textContent = id
    for (const [name, value] of Object.entries(attributes)) el.setAttribute(name, value)
    document.body.append(el)
  }, [id, attributes] as const)
}

for (const key of REMOVING) {
  test(`after a click on a tabindex=-1 panel, ${key} and the menu are the model’s`, async ({ page }) => {
    const { frame, objects } = await reenterByBlank(page, `unfocused-panel-${key.toLowerCase().replace('+', '-')}`)
    await addFocusable(frame, 'panel', { tabindex: '-1' })
    await frame.locator('#panel').click()
    expect(await frame.evaluate(() => document.activeElement?.id)).toBe('panel')
    await page.waitForTimeout(SETTLE_MS)
    for (const command of ['edit-delete', 'edit-cut']) expect(await edit(page, command), command).toBe(false)
    await page.keyboard.press(key)
    await expect.poll(() => objectCount(page), { timeout: 3000 }).toBe(objects - 1)
  })
}

test('a role=option row with tabindex=-1 keeps the keys, and the menu follows its role', async ({ page }) => {
  const { frame, objects } = await reenterByBlank(page, 'unfocused-option')
  await addFocusable(frame, 'row', { tabindex: '-1', role: 'option' })
  await frame.locator('#row').click()
  await page.waitForTimeout(SETTLE_MS)
  for (const key of REMOVING) await page.keyboard.press(key)
  await page.waitForTimeout(SETTLE_MS)
  expect(await objectCount(page)).toBe(objects)
  expect(await edit(page, 'edit-delete')).toBe(true)
  // No key and no focus event: the change itself is reported.
  await frame.evaluate(() => document.getElementById('row')!.removeAttribute('role'))
  await expect.poll(() => edit(page, 'edit-delete')).toBe(false)
})

// The macOS app leaves command chords to its native menu, which has none for
// these two. The start message is changed here to say so; the command key stays
// Ctrl, whose chords this engine edits with. Unlike WebKit, it edits no
// region that is not focused, so the page's own handler puts the focus there.
for (const key of ['Control+Backspace', 'Control+Delete']) {
  test(`with a native menu, ${key} and a range kept in rich text: the region is unchanged`, async ({ page }) => {
    await page.addInitScript(() => {
      if (window !== window.top) return
      const post = MessagePort.prototype.postMessage as (this: MessagePort, message: unknown, transfer: Transferable[]) => void
      MessagePort.prototype.postMessage = function (this: MessagePort, message: unknown, transfer: Transferable[] = []) {
        const start = (message as { t?: unknown } | null)?.t === 'surface_start'
        post.call(this, start ? { ...(message as object), native_menu_chords: true } : message, transfer)
      } as MessagePort['postMessage']
    })
    const opened = await reenterByBlank(page, `unfocused-native-${key.slice(8).toLowerCase()}`)
    const state = await keepRange(page, opened)
    await page.keyboard.down('Control')
    expect(await state()).toEqual(['words', 'editable words', 'BODY'])
    await opened.frame.evaluate(() => document.addEventListener('keydown', () => document.getElementById('region')!.focus(), { once: true }))
    await page.keyboard.press(key.slice(8))
    await page.keyboard.up('Control')
    await page.waitForTimeout(SETTLE_MS)
    expect(await state()).toEqual(['words', 'editable words', 'DIV'])
    expect(await objectCount(page)).toBe(opened.objects)
    // The guard ends with the key: a field typed in next takes its edits.
    await opened.frame.locator('#field').click()
    // Deleting a word is Option+Backspace on a Mac.
    await page.keyboard.press(isMac ? 'Alt+Backspace' : 'Control+Backspace')
    await expect(opened.frame.locator('#field')).toHaveValue('')
  })
}

/** The form controls that take no typing, each with a value its own keys change. */
const KEYLESS = {
  checkbox: '<input id="own" type="checkbox">',
  radio: '<input id="own" type="radio" name="r" checked><input id="other" type="radio" name="r">',
  range: '<input id="own" type="range" min="0" max="10" value="5">',
  select: '<select id="own"><option>alpha</option><option>beta</option><option>gamma</option></select>',
} as const

/** A range kept in rich text, then one of those controls focused. */
async function keepRangeBeside(page: Page, opened: Opened, control: keyof typeof KEYLESS): Promise<() => Promise<string[]>> {
  const state = await keepRange(page, opened)
  await opened.frame.evaluate((html) => {
    const holder = document.createElement('div')
    holder.innerHTML = html
    document.body.append(holder)
    document.getElementById('own')!.focus()
  }, KEYLESS[control])
  expect((await state()).slice(0, 2)).toEqual(['words', 'editable words'])
  expect(await opened.frame.evaluate(() => document.activeElement?.id)).toBe('own')
  return state
}

// WebKit edits the region with the control still focused. This engine does
// not, so the page's own handler puts the focus there.
for (const control of Object.keys(KEYLESS) as (keyof typeof KEYLESS)[]) {
  test(`with a ${control} focused, no removing key edits a range kept in rich text or reaches the model`, async ({ page }) => {
    const opened = await reenterByBlank(page, `unfocused-keyless-${control}`)
    const state = await keepRangeBeside(page, opened, control)
    for (const key of REMOVING) {
      await opened.frame.evaluate(() => {
        document.getElementById('own')!.focus()
        document.getElementById('own')!.addEventListener('keydown', (ev) => {
          if (ev.key !== 'Control' && ev.key !== 'Meta') document.getElementById('region')!.focus()
        })
      })
      await page.keyboard.press(key)
      await page.waitForTimeout(SETTLE_MS)
      expect((await state()).slice(0, 2), key).toEqual(['words', 'editable words'])
    }
    expect(await objectCount(page)).toBe(opened.objects)
    // The guard ends with the key: the region takes its edits once typed in.
    await opened.frame.locator('#region').click()
    await page.keyboard.press('End')
    await page.keyboard.press('Backspace')
    await expect.poll(async () => (await state())[1]).toBe('editable word')
  })
}

test('with a range kept in rich text, a focused form control still answers its own keys', async ({ page }) => {
  const opened = await reenterByBlank(page, 'unfocused-keyless-own')
  const { frame } = opened
  const state = await keepRangeBeside(page, opened, 'checkbox')
  await page.keyboard.press('Space')
  await expect(frame.locator('#own')).toBeChecked()
  const swap = (control: keyof typeof KEYLESS): Promise<void> =>
    frame.evaluate((html) => {
      document.getElementById('own')!.parentElement!.innerHTML = html
      document.getElementById('own')!.focus()
    }, KEYLESS[control])
  await swap('range')
  await page.keyboard.press('ArrowRight')
  await expect(frame.locator('#own')).toHaveValue('6')
  await swap('select')
  // Type-ahead is held off until the person presses in the page (R56).
  await page.keyboard.press('g')
  await expect(frame.locator('#own')).toHaveValue('alpha')
  // Not on a Mac, where Chromium's arrow opens the list instead.
  if (!isMac) {
    await page.keyboard.press('ArrowDown')
    await expect(frame.locator('#own')).toHaveValue('beta')
  }
  await swap('radio')
  await page.keyboard.press('ArrowRight')
  await expect(frame.locator('#other')).toBeChecked()
  // Its own keys are not prevented; what would write or delete is (R56).
  await swap('checkbox')
  await frame.evaluate(() => {
    const w = window as unknown as { heard: [string, boolean][] }
    w.heard = []
    document.addEventListener('keydown', (ev) => w.heard.push([ev.key, ev.defaultPrevented]))
  })
  for (const key of ['Space', 'Enter', 'Delete', '5', 'q']) await page.keyboard.press(key)
  expect(await frame.evaluate(() => (window as unknown as { heard: [string, boolean][] }).heard)).toEqual([
    [' ', false],
    ['Enter', false],
    ['Delete', true],
    ['5', true],
    ['q', true],
  ])
  // A slider does nothing with Space, so WebKit would type it at the range.
  await swap('range')
  await page.keyboard.press('Space')
  expect(await frame.evaluate(() => (window as unknown as { heard: [string, boolean][] }).heard.at(-1))).toEqual([' ', true])
  expect((await state()).slice(0, 2)).toEqual(['words', 'editable words'])
  expect(await objectCount(page)).toBe(opened.objects)
  await frame.locator('#go').click()
  await swap('select')
  await page.keyboard.press('g')
  await expect(frame.locator('#own')).toHaveValue('gamma')
})

/** Every key the window hands to Hew, as the host reads it off the port. */
async function recordForwarded(page: Page): Promise<() => Promise<string[]>> {
  await page.addInitScript(() => {
    if (window !== window.top) return
    const seen: string[] = []
    ;(window as unknown as { forwarded: string[] }).forwarded = seen
    const real = MessagePort.prototype.addEventListener
    const watched = new WeakSet<MessagePort>()
    const watch = (port: MessagePort): void => {
      if (watched.has(port)) return
      watched.add(port)
      real.call(port, 'message', (ev) => {
        const data = (ev as MessageEvent).data as { t?: unknown; key?: string } | null
        if (data?.t === 'key_forward') seen.push(data.key!)
      })
    }
    MessagePort.prototype.addEventListener = function (this: MessagePort, ...args: Parameters<typeof real>) {
      watch(this)
      real.apply(this, args)
    } as typeof real
    const onmessage = Object.getOwnPropertyDescriptor(MessagePort.prototype, 'onmessage')!
    Object.defineProperty(MessagePort.prototype, 'onmessage', {
      ...onmessage,
      set(this: MessagePort, handler) {
        watch(this)
        onmessage.set!.call(this, handler)
      },
    })
  })
  return () => page.evaluate(() => (window as unknown as { forwarded: string[] }).forwarded.splice(0))
}

const PAGING = ['PageUp', 'PageDown', 'Home', 'End']

test('a focused slider, select or radio keeps Page Up, Page Down, Home and End; a checkbox, a button and nothing focused pass them on', async ({ page }) => {
  const forwarded = await recordForwarded(page)
  const { frame } = await reenterByBlank(page, 'unfocused-paging')
  const focus = async (html: string): Promise<void> => {
    await frame.evaluate((html) => {
      document.getElementById('holder')?.remove()
      const holder = document.createElement('div')
      holder.id = 'holder'
      holder.innerHTML = html
      document.body.append(holder)
      document.getElementById('own')?.focus()
    }, html)
    await page.waitForTimeout(SETTLE_MS)
    await forwarded()
  }
  const press = async (): Promise<string[]> => {
    for (const key of PAGING) await page.keyboard.press(key)
    await page.waitForTimeout(SETTLE_MS)
    return forwarded()
  }
  for (const control of ['range', 'select', 'radio'] as const) {
    await focus(KEYLESS[control])
    expect(await press(), control).toEqual([])
  }
  // Each key still moves the control.
  await focus(KEYLESS.range)
  for (const [key, value] of [['End', '10'], ['Home', '0'], ['PageUp', '1'], ['PageDown', '0']]) {
    await page.keyboard.press(key)
    await expect(frame.locator('#own'), key).toHaveValue(value)
  }
  await focus(KEYLESS.select)
  // A Mac's closed select does not move on these.
  for (const [key, value] of isMac ? [] : [['End', 'gamma'], ['Home', 'alpha'], ['PageDown', 'gamma'], ['PageUp', 'alpha']]) {
    await page.keyboard.press(key)
    await expect(frame.locator('#own'), key).toHaveValue(value)
  }
  expect(await forwarded()).toEqual([])
  for (const html of [KEYLESS.checkbox, '<button id="own">own</button>', '']) {
    await focus(html)
    expect(await press(), html || 'nothing focused').toEqual(PAGING)
  }
})
