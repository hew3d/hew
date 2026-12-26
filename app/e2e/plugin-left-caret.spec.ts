import { expect, test, type Frame, type Page } from './helpers/test'
import { requiresPreview } from './helpers/preview'
import { bootWithPlugins, closeLibrary, installPackage, openSurface, surfacePackage, surfaceSelector, type SurfacePkg } from './helpers/pluginRealm'

/**
 * WebKit keeps the caret in a plugin window's field after Hew takes the
 * keyboard, and types the next key there as well as running Hew's shortcut.
 * Chromium does not, so these cases assert the mechanism against that, not
 * the double action itself: the caret leaves the window's field when the
 * window closes to input, a selection over ordinary text stays, and a caret
 * the page puts back costs the first key its default only. A key Hew takes
 * writes nothing in the page, and with the keyboard never given to Hew the
 * page's own keys on its buttons and radios work at the first press.
 */

requiresPreview('plugins')
test.setTimeout(120_000)

const HEW_FIELD = 'input[placeholder^="Filter outliner"]'

interface Opened {
  pkg: SurfacePkg
  frame: Frame
}

async function open(page: Page, row: string): Promise<Opened> {
  await bootWithPlugins(page)
  const pkg = surfacePackage(row, { scripts: ['keys'] })
  await installPackage(page, pkg)
  await closeLibrary(page)
  const frame = await openSurface(page, pkg)
  await frame.evaluate(() => {
    const add = (tag: string, id: string): HTMLElement => {
      const el = document.createElement(tag)
      el.id = id
      document.body.append(el)
      return el
    }
    add('p', 'words').textContent = 'ordinary words on the page'
    const region = add('div', 'region')
    region.contentEditable = 'true'
    region.textContent = 'editable words'
    add('div', 'host').attachShadow({ mode: 'open' }).innerHTML = '<p>words inside a root</p>'
  })
  return { pkg, frame }
}

/** Where the page's selection is: nowhere, or the id beside or around it. */
const where = (frame: Frame): Promise<string> =>
  frame.evaluate(() => {
    const s = getSelection()!
    if (s.rangeCount === 0) return 'none'
    const node = s.anchorNode!
    const el = node.nodeType === 1 ? (node as Element) : node.parentElement!
    const beside = node.nodeType === 1 ? (node.childNodes[s.anchorOffset] as Element | undefined) : undefined
    return beside?.id || el.id || el.tagName
  })

for (const id of ['field', 'region']) {
  test(`the caret leaves the page's ${id} when a Hew field takes the keyboard`, async ({ page }) => {
    const { frame } = await open(page, `caret-${id}`)
    await frame.locator(`#${id}`).click()
    await page.keyboard.type('abc')
    await expect.poll(() => where(frame)).not.toBe('none')
    await page.locator(HEW_FIELD).click()
    await expect.poll(() => where(frame)).toBe('none')
  })
}

test('a selection dragged over ordinary text survives a Hew field taking the keyboard', async ({ page }) => {
  const { frame } = await open(page, 'caret-range')
  const box = (await frame.locator('#words').boundingBox())!
  await page.mouse.move(box.x + 2, box.y + box.height / 2)
  await page.mouse.down()
  await page.mouse.move(box.x + 90, box.y + box.height / 2, { steps: 5 })
  await page.mouse.up()
  const selected = await frame.evaluate(() => getSelection()!.toString())
  expect(selected).not.toBe('')
  await page.locator(HEW_FIELD).click()
  await page.waitForTimeout(500)
  expect(await frame.evaluate(() => getSelection()!.toString())).toBe(selected)
})

test('a selection over ordinary text inside an open shadow root survives it too', async ({ page }) => {
  const { frame } = await open(page, 'caret-root')
  await frame.locator('#words').click()
  await frame.evaluate(() => {
    const text = document.getElementById('host')!.shadowRoot!.querySelector('p')!.firstChild!
    getSelection()!.setBaseAndExtent(text, 0, text, 12)
  })
  const selected = (): Promise<string> =>
    frame.evaluate(() => {
      const root = document.getElementById('host')!.shadowRoot! as ShadowRoot & { getSelection?: () => Selection }
      return (root.getSelection?.() ?? getSelection()!).toString()
    })
  expect(await selected()).toBe('words inside')
  await page.locator(HEW_FIELD).click()
  await page.waitForTimeout(500)
  expect(await selected()).toBe('words inside')
})

test('a caret the page puts back costs the first key its default, and no later one', async ({ page }) => {
  const { pkg, frame } = await open(page, 'caret-back')
  await frame.locator('#field').click()
  await page.keyboard.type('abc')
  await page.locator(HEW_FIELD).click()
  await expect.poll(() => where(frame)).toBe('none')
  await frame.evaluate(() => {
    const w = window as unknown as { prevented: boolean[] }
    w.prevented = []
    addEventListener('keydown', (ev) => w.prevented.push(ev.defaultPrevented))
    getSelection()!.collapse(document.getElementById('region')!.firstChild, 3)
  })
  const area = (await page.locator(surfaceSelector(pkg)).boundingBox())!
  await page.mouse.click(area.x + area.width - 40, area.y + area.height - 40)
  await expect(page.locator(surfaceSelector(pkg))).toBeFocused()
  await page.keyboard.press('5')
  await page.keyboard.press('5')
  expect(await frame.evaluate(() => (window as unknown as { prevented: boolean[] }).prevented)).toEqual([true, false])
  expect(await where(frame)).toBe('none')
  expect(await frame.locator('#field').inputValue()).toBe('abc')
})

test('the first Tab after a click on plain text moves to the control after it', async ({ page }) => {
  const { frame } = await open(page, 'caret-tab')
  await frame.evaluate(() => {
    const after = document.createElement('button')
    after.id = 'after'
    after.textContent = 'after the words'
    document.getElementById('words')!.after(after)
  })
  await frame.locator('#words').click()
  await page.keyboard.press('Tab')
  await expect.poll(() => frame.evaluate(() => document.activeElement?.id)).toBe('after')
})

test('the first PageDown after a click on plain text scrolls the window', async ({ page }) => {
  const { frame } = await open(page, 'caret-page')
  await frame.evaluate(() => {
    const tall = document.createElement('div')
    tall.style.height = '4000px'
    document.body.append(tall)
  })
  await frame.locator('#words').click()
  await page.keyboard.press('PageDown')
  await expect.poll(() => frame.evaluate(() => scrollY)).toBeGreaterThan(0)
})

test('the pointer leaving a window that has the keyboard and coming back keeps the caret', async ({ page }) => {
  const { frame } = await open(page, 'caret-stays')
  const field = frame.locator('#field')
  await field.click()
  await page.keyboard.type('abc')
  await page.mouse.move(300, 100, { steps: 5 })
  await page.waitForTimeout(500)
  const box = (await field.boundingBox())!
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2, { steps: 5 })
  await page.keyboard.type('def')
  await expect.poll(() => field.inputValue()).toBe('abcdef')
})

/** The page as `start`, two buttons and a radio group, in tab order. */
const controls = (frame: Frame, start: 'input' | 'textarea' | 'region'): Promise<void> =>
  frame.evaluate((start) => {
    document.body.innerHTML =
      (start === 'region' ? '<div id="start" contenteditable="true"></div>' : `<${start} id="start"></${start}>`) +
      '<br><button id="b1">one</button><button id="b2">two</button><input type="radio" name="g" id="r1" checked><input type="radio" name="g" id="r2">'
    const w = window as unknown as { pressed: number }
    w.pressed = 0
    document.getElementById('b1')!.addEventListener('click', () => w.pressed++)
  }, start)
const active = (frame: Frame): Promise<string | undefined> => frame.evaluate(() => document.activeElement?.id)
const pressed = (frame: Frame): Promise<number> => frame.evaluate(() => (window as unknown as { pressed: number }).pressed)

for (const start of ['input', 'textarea', 'region'] as const) {
  test(`Tab from the ${start} to a button: its own keys work at the first press`, async ({ page }) => {
    const { frame } = await open(page, `tab-${start}`)
    const tabbed = async (times: number, to: string): Promise<void> => {
      await controls(frame, start)
      await frame.locator('#start').click()
      await page.keyboard.type('abc')
      for (let i = 0; i < times; i++) await page.keyboard.press('Tab')
      await expect.poll(() => active(frame)).toBe(to)
    }
    for (const key of ['Enter', 'Space']) {
      await tabbed(1, 'b1')
      await page.keyboard.press(key)
      await expect.poll(() => pressed(frame), key).toBe(1)
    }
    await tabbed(1, 'b1')
    await page.keyboard.press('Tab')
    await expect.poll(() => active(frame)).toBe('b2')
    await tabbed(3, 'r1')
    await page.keyboard.press('ArrowDown')
    await expect.poll(() => frame.locator('#r2').isChecked()).toBe(true)
  })
}

test('a button focused by the page’s own call or by a click answers at the first press', async ({ page }) => {
  const { frame } = await open(page, 'tab-focus')
  for (const how of ['focus', 'click'] as const) {
    await controls(frame, 'region')
    await frame.locator('#start').click()
    await page.keyboard.type('abc')
    if (how === 'focus') await frame.evaluate(() => document.getElementById('b1')!.focus())
    else await frame.locator('#b1').click()
    const before = await pressed(frame)
    await page.keyboard.press('Enter')
    if (how === 'focus') await expect.poll(() => pressed(frame)).toBe(before + 1)
    // Chromium focuses a clicked button, so Enter presses it again.
    else await expect.poll(() => pressed(frame)).toBeGreaterThan(before)
  }
})

/** What the page's keydown events had prevented, by key. */
const listen = (frame: Frame): Promise<void> =>
  frame.evaluate(() => {
    const w = window as unknown as { keys: [string, boolean][] }
    w.keys = []
    addEventListener('keydown', (ev) => w.keys.push([ev.key, ev.defaultPrevented]))
  })
const keys = (frame: Frame): Promise<[string, boolean][]> => frame.evaluate(() => (window as unknown as { keys: [string, boolean][] }).keys)

test('a key Hew takes writes nothing in the page, and the page’s own keys are not touched', async ({ page }) => {
  const { frame } = await open(page, 'tab-mechanism')
  await controls(frame, 'input')
  await listen(frame)
  await frame.locator('#start').click()
  await page.keyboard.press('Tab')
  for (const key of ['q', 'Alt+q', 'Backspace', 'Delete', 'Enter', 'Space', 'ArrowDown', 'Tab']) await page.keyboard.press(key)
  expect((await keys(frame)).slice(1)).toEqual([
    ['q', true],
    ['Alt', false],
    ['q', true],
    ['Backspace', true],
    ['Delete', true],
    ['Enter', false],
    [' ', false],
    ['ArrowDown', false],
    ['Tab', false],
  ])
})

test('a Space sent to Hew is prevented only with a caret in a field that is not focused', async ({ page }) => {
  const { frame } = await open(page, 'tab-space')
  await frame.locator('#words').click()
  await listen(frame)
  await page.keyboard.press('Space')
  // Chromium focuses a region a script puts the caret in; blurred, the
  // caret stays where WebKit would leave one.
  await frame.evaluate(() => {
    getSelection()!.collapse(document.getElementById('region')!.firstChild, 2)
    document.getElementById('region')!.blur()
  })
  expect(await frame.evaluate(() => [document.activeElement?.tagName, getSelection()!.anchorNode?.textContent])).toEqual(['BODY', 'editable words'])
  await page.keyboard.press('Space')
  expect(await keys(frame)).toEqual([
    [' ', false],
    [' ', true],
  ])
})

// What an engine does on its own, with no Hew in the page, differs: WebKit
// types a key pressed on a button into the range still selected in rich text,
// and its Tab from a range that lost the focus starts at the first control.
test('a range selected in rich text survives Tab to a button and a key', async ({ page, browserName }) => {
  const { frame } = await open(page, 'tab-range')
  await controls(frame, 'region')
  await frame.locator('#start').click()
  await page.keyboard.type('abcdef')
  await page.keyboard.press('Shift+ArrowLeft')
  await page.keyboard.press('Shift+ArrowLeft')
  await page.keyboard.press('Tab')
  await expect.poll(() => active(frame)).toBe('b1')
  const state = () => frame.evaluate(() => [getSelection()!.toString(), document.getElementById('start')!.textContent])
  expect(await state()).toEqual(['ef', 'abcdef'])
  await listen(frame)
  await page.keyboard.press('5')
  expect(await keys(frame)).toEqual([['5', false]])
  expect(await state()).toEqual(browserName === 'webkit' ? ['', 'abcd5'] : ['ef', 'abcdef'])
})

test('a range selected in rich text is still there when Hew has had the keyboard, and keys leave it alone', async ({ page, browserName }) => {
  // What the window sends Hew, heard beside the host's own listener.
  await page.addInitScript(() => {
    if (window !== window.top) return
    const w = window as unknown as { toHew: string[]; MessageChannel: typeof MessageChannel }
    w.toHew = []
    const Channel = w.MessageChannel
    w.MessageChannel = class extends Channel {
      constructor() {
        super()
        this.port1.addEventListener('message', (e) => {
          if (e.data?.t === 'key_forward') w.toHew.push(e.data.key)
        })
      }
    }
  })
  const { pkg, frame } = await open(page, 'range-kept')
  const region = frame.locator('#region')
  const state = () => frame.evaluate(() => [getSelection()!.toString(), document.getElementById('region')!.textContent])
  await frame.evaluate(() => {
    const after = document.createElement('button')
    after.id = 'after'
    after.textContent = 'after the region'
    const w = window as unknown as { pressed: number }
    w.pressed = 0
    for (const button of [after, document.getElementById('go')!]) button.addEventListener('click', () => w.pressed++)
    document.getElementById('region')!.after(after)
  })
  await region.click()
  await page.keyboard.press('End')
  await page.keyboard.press('Shift+ArrowLeft')
  await page.keyboard.press('Shift+ArrowLeft')
  const before = await state()
  expect(before).toEqual(['ds', 'editable words'])
  await page.locator(HEW_FIELD).click()
  await page.waitForTimeout(500)
  expect(await state()).toEqual(before)
  await listen(frame)
  const area = (await page.locator(surfaceSelector(pkg)).boundingBox())!
  await page.mouse.click(area.x + area.width - 40, area.y + area.height - 40)
  await expect(page.locator(surfaceSelector(pkg))).toBeFocused()
  await page.keyboard.press('Backspace')
  await page.keyboard.press('Backspace')
  expect(await state()).toEqual(before)
  expect(await keys(frame)).toEqual([
    ['Backspace', true],
    ['Backspace', true],
  ])
  await expect.poll(() => page.evaluate(() => (window as unknown as { toHew: string[] }).toHew)).toEqual(['Backspace', 'Backspace'])
  // Tab and a button's own keys still work, and the range stays.
  // The control Tab reaches: the one after the range, and in WebKit the first
  // of the window's page.
  const next = browserName === 'webkit' ? 'go' : 'after'
  await page.keyboard.press('Tab')
  await expect.poll(() => active(frame)).toBe(next)
  await page.keyboard.press('Enter')
  await expect.poll(() => pressed(frame)).toBe(1)
  await page.keyboard.press('5')
  expect(await state()).toEqual(before)
  expect((await keys(frame)).slice(2)).toEqual([
    ['Tab', false],
    ['Enter', false],
    ['5', true],
  ])
  await region.click()
  await page.keyboard.press('End')
  await page.keyboard.type('!')
  await expect.poll(() => region.textContent()).toBe('editable words!')
})

// macOS binds Ctrl to editing (delete, kill, transpose, yank). Chromium on
// Linux has none of those bindings, so the key's lost default is what shows.
test('on macOS a Ctrl binding does not edit a kept range or a caret in an unfocused region, and reaches Hew', async ({ page }) => {
  await page.addInitScript(() => {
    if (window !== window.top) return
    Object.defineProperty(Navigator.prototype, 'platform', { configurable: true, get: () => 'MacIntel' })
    const w = window as unknown as { toHew: string[]; MessageChannel: typeof MessageChannel }
    w.toHew = []
    const Channel = w.MessageChannel
    w.MessageChannel = class extends Channel {
      constructor() {
        super()
        this.port1.addEventListener('message', (e) => {
          if (e.data?.t === 'key_forward') w.toHew.push(`${e.data.ctrl ? 'Ctrl+' : ''}${e.data.key}`)
        })
      }
    }
  })
  const { pkg, frame } = await open(page, 'range-mac')
  const region = frame.locator('#region')
  const state = () => frame.evaluate(() => [getSelection()!.toString(), document.getElementById('region')!.textContent])
  await frame.evaluate(() => {
    const after = document.createElement('button')
    after.id = 'after'
    after.textContent = 'after the region'
    document.getElementById('region')!.after(after)
  })
  await region.click()
  await page.keyboard.press('End')
  await page.keyboard.press('Shift+ArrowLeft')
  await page.keyboard.press('Shift+ArrowLeft')
  const before = await state()
  expect(before).toEqual(['ds', 'editable words'])
  await page.locator(HEW_FIELD).click()
  await page.waitForTimeout(500)
  await listen(frame)
  const area = (await page.locator(surfaceSelector(pkg)).boundingBox())!
  await page.mouse.click(area.x + area.width - 40, area.y + area.height - 40)
  await expect(page.locator(surfaceSelector(pkg))).toBeFocused()
  const pressed = async (): Promise<[string, boolean][]> => (await keys(frame)).filter(([key]) => key !== 'Control')
  const chords = ['Control+d', 'Control+h', 'Control+k', 'Control+Backspace']
  for (const chord of chords) await page.keyboard.press(chord)
  expect(await state()).toEqual(before)
  expect(await pressed()).toEqual([
    ['d', true],
    ['h', true],
    ['k', true],
    ['Backspace', true],
  ])
  await expect.poll(() => page.evaluate(() => (window as unknown as { toHew: string[] }).toHew)).toEqual(['Ctrl+d', 'Ctrl+h', 'Ctrl+k', 'Ctrl+Backspace'])
  // A press in the page stands the backstop down; a caret the page then has
  // in the region, with a button focused, is still not written at.
  await frame.locator('#words').click()
  // In this order: placing a caret in the region gives it the focus.
  await frame.evaluate(() => {
    getSelection()!.collapse(document.getElementById('region')!.firstChild, 3)
    document.getElementById('after')!.focus()
  })
  await expect.poll(() => active(frame)).toBe('after')
  expect(await where(frame)).toBe('region')
  await page.keyboard.press('Control+k')
  expect((await pressed()).slice(chords.length)).toEqual([['k', true]])
})

test('with a kept range and a checkbox focused, an edit command from Hew leaves the range’s text alone', async ({ page }) => {
  // The host's end of the window's port, known by the first key it is sent.
  await page.addInitScript(() => {
    if (window !== window.top) return
    const w = window as unknown as { toWindow?: MessagePort; MessageChannel: typeof MessageChannel }
    const Channel = w.MessageChannel
    w.MessageChannel = class extends Channel {
      constructor() {
        super()
        this.port1.addEventListener('message', (e) => {
          if (e.data?.t === 'key_forward') w.toWindow = this.port1
        })
      }
    }
  })
  const { pkg, frame } = await open(page, 'range-edit')
  const region = frame.locator('#region')
  const state = () => frame.evaluate(() => [getSelection()!.toString(), document.getElementById('region')!.textContent])
  await frame.evaluate(() => {
    const box = document.createElement('input')
    box.type = 'checkbox'
    box.id = 'box'
    document.getElementById('region')!.after(box)
  })
  await region.click()
  await page.keyboard.press('End')
  await page.keyboard.type('!')
  await page.keyboard.press('Shift+ArrowLeft')
  await page.keyboard.press('Shift+ArrowLeft')
  const before = await state()
  expect(before).toEqual(['s!', 'editable words!'])
  await page.locator(HEW_FIELD).click()
  await page.waitForTimeout(500)
  const area = (await page.locator(surfaceSelector(pkg)).boundingBox())!
  await page.mouse.click(area.x + area.width - 40, area.y + area.height - 40)
  await expect(page.locator(surfaceSelector(pkg))).toBeFocused()
  await page.keyboard.press('q')
  await expect.poll(() => page.evaluate(() => (window as unknown as { toWindow?: MessagePort }).toWindow !== undefined)).toBe(true)
  await frame.evaluate(() => document.getElementById('box')!.focus())
  expect(await active(frame)).toBe('box')
  expect(await state()).toEqual(before)
  for (const command of ['delete', 'paste', 'undo', 'redo', 'cut']) {
    // Cut comes to the frame's window, the rest over the port.
    if (command === 'cut') await page.locator(surfaceSelector(pkg)).evaluate((el) => (el as HTMLIFrameElement).contentWindow!.postMessage({ t: 'edit', command: 'cut' }, '*'))
    else await page.evaluate((command) => (window as unknown as { toWindow: MessagePort }).toWindow.postMessage({ t: 'edit', command, text: 'X' }), command)
    await page.waitForTimeout(300)
    expect(await state(), command).toEqual(before)
  }
})
