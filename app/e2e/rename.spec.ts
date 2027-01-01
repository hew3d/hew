import { test, expect, type Locator, type Page } from '@playwright/test'
import { outlinerEditingChips } from './helpers/outliner'

/**
 * Rename (F2), driven with real keys and clicks
 * (docs/design/v16/working-in-a-model.md, section 8 lines 20 to 25).
 */

declare global {
  interface Window {
    __hew_test?: import('../src/test/harness').HewTestHarness
  }
}

async function boot(page: Page, layout: Record<string, boolean> = {}, collapsed = false): Promise<void> {
  await page.addInitScript(
    ({ layout, collapsed }) => {
      localStorage.setItem(
        'hew.settings.trayLayout',
        JSON.stringify({ modelInfo: false, objectInfo: true, materials: false, tags: false, scenes: false, ...layout }),
      )
      localStorage.setItem('hew.settings.sceneTransitions', 'false')
      localStorage.setItem('hew:shellMode', 'editor')
      localStorage.setItem('hew.trayCollapsed', collapsed ? '1' : '0')
    },
    { layout, collapsed },
  )
  await page.goto('/')
  await page.waitForFunction(() => window.__hew_test?.isReady() === true, null, { timeout: 15_000 })
}

const box = (page: Page, x: number) =>
  page.evaluate((x0) => window.__hew_test!.drawBox([x0, 0, 0], [x0 + 1, 1, 0], 1), x)

const select = (page: Page, nodes: { kind: string; id: string }[]) =>
  page.evaluate((n) => window.__hew_test!.selectNodes(n), nodes)

const nameField = (page: Page): Locator => page.locator('div:text-is("Name") + input')
const nodeName = (page: Page, id: string) => page.evaluate((i) => window.__hew_test!.getNodeName('object', i), id)

/** The focused field's whole text is selected. */
const allSelected = (field: Locator) =>
  field.evaluate((el: HTMLInputElement) => el.selectionStart === 0 && el.selectionEnd === el.value.length)

/** The palette's Rename row. Escape closes the palette again. */
async function paletteRename(page: Page): Promise<{ greyed: boolean }> {
  await page.keyboard.press('ControlOrMeta+/')
  const dialog = page.getByRole('dialog', { name: 'Command palette' })
  const search = dialog.getByRole('textbox', { name: 'Search' })
  await expect(search).toBeFocused()
  await search.fill('Rename')
  const option = dialog.getByRole('option').filter({ has: page.getByText('Rename', { exact: true }) })
  await expect(option).toBeVisible()
  const greyed = (await option.getAttribute('aria-disabled')) === 'true'
  await page.keyboard.press('Escape')
  await expect(dialog).not.toBeVisible()
  return { greyed }
}

test('line 20: F2 with the tray collapsed opens it and renames', async ({ page }) => {
  await boot(page, { objectInfo: false }, true)
  const a = await box(page, 0)
  await select(page, [{ kind: 'object', id: a }])
  await expect(nameField(page)).toHaveCount(0)
  await page.keyboard.press('F2')
  await expect(nameField(page)).toBeFocused()
  expect(await allSelected(nameField(page))).toBe(true)
  await page.keyboard.type('Shelf')
  await page.keyboard.press('Enter')
  await expect.poll(() => nodeName(page, a)).toBe('Shelf')
})

test('line 21: Escape in a group keeps the name and leaves the group open', async ({ page }) => {
  // boot() closes the Outliner section (tray layout key modelInfo); open it.
  await boot(page, { modelInfo: true })
  const a = await box(page, 0)
  const b = await box(page, 3)
  await page.evaluate(
    ([x, y]) => window.__hew_test!.groupNodes([{ kind: 'object', id: x }, { kind: 'object', id: y }]),
    [a, b],
  )
  // Enter the group through the Outliner, as a person does.
  await page.locator('[data-drop-target^="group:"]').dblclick()
  await expect(outlinerEditingChips(page)).toHaveCount(1)
  await select(page, [{ kind: 'object', id: a }])
  const before = await nodeName(page, a)
  await page.keyboard.press('F2')
  await expect(nameField(page)).toBeFocused()
  await page.keyboard.type('Nope')
  await page.keyboard.press('Escape')
  await expect(nameField(page)).not.toBeFocused()
  await expect(nameField(page)).toHaveValue('')
  expect(await nodeName(page, a)).toBe(before)
  await expect(outlinerEditingChips(page)).toHaveCount(1)
})

test('line 22: an unlinked instance gets Definition Name, an ordinary copy gets Name', async ({ page }) => {
  await boot(page)
  const made = await page.evaluate(() => {
    const h = window.__hew_test!
    return h.makeComponent([h.drawBox([0, 0, 0], [1, 1, 0], 1)])
  })
  await select(page, [{ kind: 'instance', id: made.instance }])
  // Wait for the selection to reach the UI before pressing a key on it.
  await expect(page.getByRole('textbox', { name: 'Definition Name' })).toBeVisible()
  await page.keyboard.press('F2')
  await expect(page.getByRole('textbox', { name: 'Definition Name' })).toBeFocused()
  await page.keyboard.press('Escape')

  // An ordinary copy: copy and paste a box with the keys.
  const a = await box(page, 4)
  await select(page, [{ kind: 'object', id: a }])
  // The copy key reads the selection React has committed, not the harness call:
  // wait for Object Info to show the box before pressing it.
  await expect(page.getByRole('textbox', { name: 'Definition Name' })).toHaveCount(0)
  await expect(nameField(page)).toHaveCount(1)
  await page.keyboard.press('ControlOrMeta+c')
  await page.keyboard.press('ControlOrMeta+Shift+v')
  await expect
    .poll(() => page.evaluate(() => window.__hew_test!.getSelection().map((n) => n.kind)))
    .toEqual(['instance'])
  // The pasted copy is the box's, not another placement of the component.
  expect(await page.evaluate(() => window.__hew_test!.getSelection()[0].id)).not.toBe(made.instance)
  await page.keyboard.press('F2')
  await expect(nameField(page)).toBeFocused()
  await expect(page.getByRole('textbox', { name: 'Definition Name' })).toHaveCount(0)
})

test('line 23: Rename is greyed and F2 does nothing when there is nothing to rename', async ({ page }) => {
  await boot(page)
  const a = await box(page, 0)
  const b = await box(page, 3)
  const line = await page.evaluate(() => window.__hew_test!.drawLineChain([[0, 5, 0], [1, 5, 0]]).sketch)

  const check = async (what: string) => {
    expect((await paletteRename(page)).greyed, what).toBe(true)
    await page.keyboard.press('F2')
    expect(await page.evaluate(() => document.activeElement?.tagName), what).not.toBe('INPUT')
  }

  await select(page, [])
  await check('nothing selected')
  await select(page, [{ kind: 'object', id: a }, { kind: 'object', id: b }])
  await check('two boxes')
  await select(page, [{ kind: 'sketch', id: line }])
  await check('a drawn line')

  await select(page, [{ kind: 'object', id: a }])
  await page.getByRole('checkbox', { name: 'Locked' }).check()
  await expect.poll(() => page.evaluate((i) => window.__hew_test!.isNodeLocked('object', i), a)).toBe(true)
  await page.locator('canvas').first().focus()
  await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur())
  await check('a locked box')
})

/** A box tagged 'Roof', a component, a material and a Scene, with their panels open. */
async function rows(page: Page): Promise<string> {
  await boot(page, { materials: true, tags: true, scenes: true, components: true })
  const a = await box(page, 0)
  await page.evaluate((id) => {
    const h = window.__hew_test!
    h.addNodeTag('object', id, ['Roof'])
    h.addMaterial('Oak', 160, 120, 80, 255)
    h.makeComponent([h.drawBox([3, 0, 0], [4, 1, 0], 1)])
    h.addScene('Front')
  }, a)
  await select(page, [{ kind: 'object', id: a }])
  return a
}

const sceneRow = (page: Page) => page.getByRole('button', { name: 'Scene Front' })

test('line 24: F2 renames the focused row, once, and follows a rebound key', async ({ page }) => {
  const a = await rows(page)

  await sceneRow(page).click()
  // Applying a Scene deselects. Select the box again, without moving focus off
  // the row, so Object Info has a Name field that could take it.
  await select(page, [{ kind: 'object', id: a }])
  await expect(nameField(page)).toHaveCount(1)
  await expect(sceneRow(page)).toBeFocused()
  await page.keyboard.press('F2')
  await expect(page.getByRole('textbox', { name: 'Scene name' })).toBeFocused()
  await expect(nameField(page)).not.toBeFocused()
  await page.keyboard.press('Escape')

  // The Components section opens from its toggle command.
  const componentName = page.getByTestId('components-row-name')
  if ((await componentName.count()) === 0) await page.keyboard.press('ControlOrMeta+Shift+M')
  await componentName.focus()
  await page.keyboard.press('F2')
  await expect(page.getByRole('textbox', { name: /^Rename component / })).toBeFocused()
  await page.keyboard.press('Escape')

  await page.getByTestId('tag-row').filter({ hasText: 'Roof' }).click()
  await page.keyboard.press('F2')
  await expect(page.getByRole('textbox', { name: 'Tag name' })).toBeFocused()
  await page.keyboard.press('Escape')

  await page.getByTitle('Oak', { exact: true }).click()
  await page.keyboard.press('F2')
  await expect(page.getByRole('textbox', { name: 'Rename material Oak' })).toBeFocused()
  await page.keyboard.press('Escape')

  // Rebind Rename to J in Settings ▸ Keyboard shortcuts ▸ Edit.
  await page.keyboard.press('ControlOrMeta+,')
  const settings = page.getByRole('dialog', { name: 'Settings' })
  await page.locator('#settings-nav-shortcuts').click()
  await page.locator('[data-settings-category="edit"]').click()
  const row = page.locator('[data-settings-command="edit-rename"]')
  await row.locator('button[aria-expanded]').click()
  await row.locator('[data-settings-remove]').click()
  await expect(row.locator('[data-settings-remove]')).toHaveCount(0)
  await row.locator('[data-settings-add]').click()
  await page.keyboard.press('j')
  await expect(row.locator('[data-settings-remove]')).toHaveCount(1)
  await settings.locator('[data-settings-back]').click()
  await expect(settings).toBeHidden()

  await sceneRow(page).focus()
  await page.keyboard.press('F2')
  await expect(page.getByRole('textbox', { name: 'Scene name' })).toHaveCount(0)
  await page.keyboard.press('j')
  await expect(page.getByRole('textbox', { name: 'Scene name' })).toBeFocused()
})

test('line 25: a tag row keeps the focus through rename; a swatch gives F2; Space selects', async ({ page }) => {
  const a = await rows(page)
  await select(page, [])
  const name = (tag: string) => page.getByTestId('tag-row').getByRole('button', { name: tag, exact: true })
  const editor = page.getByRole('textbox', { name: 'Tag name' })

  await page.getByTestId('tag-row').filter({ hasText: 'Roof' }).click()
  await page.keyboard.press('F2')
  await expect(editor).toBeFocused()
  await page.keyboard.type('Gable')
  await page.keyboard.press('Enter')
  await expect(name('Gable')).toBeFocused()

  await page.keyboard.press('F2')
  await expect(editor).toHaveValue('Gable')
  await page.keyboard.type('Nope')
  await page.keyboard.press('Escape')
  await expect(editor).toHaveCount(0)
  await expect(name('Gable')).toBeFocused()

  await page.getByTitle('Oak', { exact: true }).click()
  await page.keyboard.press('F2')
  await expect(page.getByRole('textbox', { name: 'Rename material Oak' })).toBeFocused()
  await page.keyboard.press('Escape')

  // Reach the tag's name by Tab from the filter box above the list.
  await select(page, [])
  await page.keyboard.press('m')
  await page.getByRole('textbox', { name: 'Filter tags' }).focus()
  for (let i = 0; i < 6; i++) {
    await page.keyboard.press('Tab')
    if (await name('Gable').evaluate((el) => el === document.activeElement)) break
  }
  await expect(name('Gable')).toBeFocused()
  const tools = page.getByRole('radiogroup', { name: 'Tools' })
  const moveTool = tools.getByRole('radio', { name: /^Move\b/ })
  await expect(moveTool).toHaveAttribute('aria-checked', 'true')
  await page.keyboard.press('Space')
  await expect
    .poll(() => page.evaluate(() => window.__hew_test!.getSelection().map((n) => n.id)))
    .toEqual([a])
  await expect(moveTool).toHaveAttribute('aria-checked', 'true')
})

test('a click-focused row leaves Enter and Space to the viewport', async ({ page }) => {
  await rows(page)
  await select(page, [])
  // Whether the last keydown's default was prevented: an unprevented Space
  // would scroll the tray.
  await page.evaluate(() => {
    window.addEventListener('keydown', (e) => {
      setTimeout(() => document.body.setAttribute('data-prevented', String(e.defaultPrevented)))
    })
  })
  const tools = page.getByRole('radiogroup', { name: 'Tools' })
  const selectTool = tools.getByRole('radio', { name: /^Select\b/ })

  await page.keyboard.press('r')
  const count = () => page.evaluate(() => window.__hew_test!.getSketchIds().length)
  const before = await count()
  const canvas = page.locator('canvas').first()
  const bounds = (await canvas.boundingBox())!
  await canvas.click({ position: { x: bounds.width * 0.3, y: bounds.height * 0.75 } })
  // A press on the canvas takes the focus off a row, so a row is clicked
  // with the corner already placed: the typed size and its Enter are then read
  // with a row focused. A Tag row, as picking a swatch switches to Paint.
  await page.getByTestId('tag-row').filter({ hasText: 'Roof' }).click()
  const roof = page.getByTestId('tag-row').getByRole('button', { name: 'Roof', exact: true })
  await expect(roof).toBeFocused()
  await page.mouse.move(bounds.x + bounds.width * 0.4, bounds.y + bounds.height * 0.8)
  await page.keyboard.type('1,1')
  await page.keyboard.press('Enter')
  await expect.poll(count).toBe(before + 1)

  await expect(roof).toBeFocused()
  await page.keyboard.press('Space')
  await expect(selectTool).toHaveAttribute('aria-checked', 'true')
  await expect(page.locator('body')).toHaveAttribute('data-prevented', 'true')

  // A swatch picks Paint, and Space goes back to Select from it.
  await page.getByTitle('Oak', { exact: true }).click()
  await expect(selectTool).toHaveAttribute('aria-checked', 'false')
  await expect(page.getByRole('button', { name: 'Oak', exact: true })).toBeFocused()
  await page.keyboard.press('Space')
  await expect(selectTool).toHaveAttribute('aria-checked', 'true')
})
