import { readFileSync } from 'node:fs'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { expect, test, type Locator, type Page } from './helpers/test'
import { requiresPreview } from './helpers/preview'
import { bootWithPlugins, call, closeLibrary, examplePackage, installPackage, methodOf, openInstalled, openPlugins, openPluginList, waitForState, type Pkg } from './helpers/pluginRealm'
import { IndexWeb, LIST_URL } from './helpers/pluginIndexFixture'

/**
 * Layout of the Library's Plugins side when space is short: list rows and grid
 * tiles cut text and never wrap it, the switch keeps its word on one line, the
 * Install menu stays inside its column, no line starts with a separator dot,
 * and the Library | Plugins switch keeps its update dot beside its word.
 *
 * Widths are the center column's. At 560px and up a list row is one line,
 * from 360px two lines, and under 360px two lines without the version, the
 * source or the switch's "On"/"Off". The names of the classes `.hwplg-center`,
 * `.hwplg-name` and `.hwplg-badge` are what these specs find things by.
 */

requiresPreview('plugins')
test.setTimeout(240_000)

const HERE = dirname(fileURLToPath(import.meta.url))
const PACKAGES = resolve(HERE, '../../corpus/plugins/index-fixture/packages')
const ALPHA = 'com.example.alpha'
const BETA = 'com.example.beta'
const SHEETS = 'com.example.sheets'

const alpha: Pkg = { buffer: readFileSync(join(PACKAGES, 'alpha-1.0.0.hewplugin')), id: ALPHA, name: 'Alpha' }

/** The viewport that gives the center column this width with the default
 *  sidebar (168) and detail (236) widths: the web Library is `min(920px, 92vw)`
 *  wide inside its border, and the two 5px dividers come off too. */
const VIEWPORT: Record<number, { width: number; height: number }> = {
  // The column in the desktop's smallest window, 640px wide.
  226: { width: 696, height: 489 },
  236: { width: 707, height: 489 },
  500: { width: 994, height: 800 },
}

const library = (page: Page): Locator => page.getByRole('dialog', { name: 'Library' })
const center = (page: Page): Locator => library(page).locator('.hwplg-center')
const pane = (page: Page): Locator => library(page).getByRole('complementary', { name: 'Selected plugin' })
const installedRow = (page: Page, id: string): Locator => page.locator(`[data-plugin-row="${id}"]`)
const gridButton = (page: Page): Locator => library(page).getByRole('button', { name: 'Grid view' })
const listButton = (page: Page): Locator => library(page).getByRole('button', { name: 'List view' })

async function start(page: Page, options: Parameters<IndexWeb['configure']>[0] = {}): Promise<IndexWeb> {
  const web = new IndexWeb()
  web.configure(options)
  await web.install(page)
  await page.setViewportSize({ width: 1280, height: 800 })
  await bootWithPlugins(page)
  return web
}

async function resize(page: Page, width: 226 | 236 | 500): Promise<void> {
  await page.setViewportSize(VIEWPORT[width])
  await expect.poll(async () => Math.abs((await center(page).boundingBox())!.width - width)).toBeLessThanOrEqual(2)
}

/** Installs Alpha (the list holds an update for it) and a plugin that has
 *  stopped, whose run status is long. */
async function installedAndStopped(page: Page): Promise<Pkg> {
  await installPackage(page, alpha)
  const lines = examplePackage('console-lines')
  await installPackage(page, lines)
  await call(page, methodOf(lines, 'crash'))
  await waitForState(page, lines.id, 'crashed', 30_000)
  await expect(installedRow(page, lines.id)).toContainText('Stopped')
  await expect(installedRow(page, ALPHA)).toContainText('Update 1.2.0')
  return lines
}

/** Every way the list rows break the narrow rule, one line each. */
async function rowFaults(page: Page, width: number, hidden: string[]): Promise<string[]> {
  return center(page).evaluate(
    (column, { width, hidden }) => {
      const faults: string[] = []
      const box = column.getBoundingClientRect()
      const rows = [...column.querySelectorAll<HTMLElement>('[data-plugin-row], [data-plugin-listed]')]
      if (rows.length === 0) faults.push('no rows')
      if (column.scrollWidth > column.clientWidth) faults.push(`the column scrolls sideways (${column.scrollWidth} > ${column.clientWidth})`)
      for (const row of rows) {
        const id = row.dataset.pluginRow ?? row.dataset.pluginListed
        const r = row.getBoundingClientRect()
        if (r.height > 60) faults.push(`${id}: row ${Math.round(r.height)}px high`)
        if (row.scrollWidth > row.clientWidth) faults.push(`${id}: row scrolls sideways`)
        const name = row.querySelector<HTMLElement>('.hwplg-name')!
        const style = getComputedStyle(name)
        const high = name.getBoundingClientRect().height
        if (high > 20) faults.push(`${id}: name ${Math.round(high)}px high`)
        if (style.textOverflow !== 'ellipsis') faults.push(`${id}: name text-overflow is ${style.textOverflow}`)
        if (style.whiteSpace !== 'nowrap') faults.push(`${id}: name white-space is ${style.whiteSpace}`)
        if (name.title !== name.textContent) faults.push(`${id}: name has no title with the full name`)
        for (const badge of row.querySelectorAll<HTMLElement>('.hwplg-badge')) {
          const h = badge.getBoundingClientRect().height
          if (h > 22) faults.push(`${id}: badge ${Math.round(h)}px high`)
        }
        for (const control of row.querySelectorAll<HTMLElement>('[role="switch"]')) {
          const s = control.getBoundingClientRect()
          const inside = (o: DOMRect): boolean => s.left >= o.left - 0.5 && s.right <= o.right + 0.5 && s.top >= o.top - 0.5 && s.bottom <= o.bottom + 0.5
          if (s.width === 0 || !inside(r) || !inside(box)) faults.push(`${id}: the switch is not wholly inside its row and the column`)
        }
        // What is on screen: innerText leaves out what is not rendered.
        const shown = row.innerText
        if (width < 360) {
          // An update badge names the version on offer, at every width.
          let outsideBadges = shown
          for (const badge of row.querySelectorAll<HTMLElement>('.hwplg-badge')) {
            if (badge.innerText !== '') outsideBadges = outsideBadges.replace(badge.innerText, '\n')
          }
          for (const text of hidden) if (outsideBadges.includes(text)) faults.push(`${id}: shows "${text}"`)
          if (/^(On|Off)$/m.test(shown)) faults.push(`${id}: the switch shows its On/Off word`)
        }
      }
      return faults
    },
    { width, hidden },
  )
}

/** Every way the grid tiles break the narrow rule. */
async function tileFaults(page: Page, columns: number, descriptions: string[]): Promise<string[]> {
  return center(page).evaluate(
    (column, { columns, descriptions }) => {
      const faults: string[] = []
      const tiles = [...column.querySelectorAll<HTMLElement>('[data-plugin-row], [data-plugin-listed]')]
      if (tiles.length < 2) faults.push('fewer than two tiles')
      const lefts = new Set(tiles.map((t) => Math.round(t.getBoundingClientRect().left)))
      if (lefts.size !== columns) faults.push(`${lefts.size} columns, not ${columns}`)
      if (column.scrollWidth > column.clientWidth) faults.push('the column scrolls sideways')
      for (const tile of tiles) {
        const id = tile.dataset.pluginRow ?? tile.dataset.pluginListed
        const t = tile.getBoundingClientRect()
        if (t.width > column.clientWidth) faults.push(`${id}: tile wider than the column`)
        if (tile.scrollWidth > tile.clientWidth) faults.push(`${id}: tile scrolls sideways`)
        const name = tile.querySelector<HTMLElement>('.hwplg-name')!
        const high = name.getBoundingClientRect().height
        if (high > 20) faults.push(`${id}: name ${Math.round(high)}px high`)
        if (getComputedStyle(name).textOverflow !== 'ellipsis') faults.push(`${id}: name has no ellipsis`)
        if (name.title !== name.textContent) faults.push(`${id}: name has no title with the full name`)
        for (const el of tile.querySelectorAll<HTMLElement>('*')) {
          if (!descriptions.includes(el.textContent ?? '')) continue
          const h = el.getBoundingClientRect().height
          if (h > 36) faults.push(`${id}: description ${Math.round(h)}px high`)
        }
      }
      return faults
    },
    { columns, descriptions },
  )
}

/** Separator dots that start a line, as text or as generated content. */
async function strayDots(page: Page): Promise<string[]> {
  return center(page).evaluate((column) => {
    const faults: string[] = []
    for (const row of column.querySelectorAll<HTMLElement>('[data-plugin-row], [data-plugin-listed]')) {
      const id = row.dataset.pluginRow ?? row.dataset.pluginListed
      const texts: DOMRect[] = []
      const dots: DOMRect[] = []
      const walker = document.createTreeWalker(row, NodeFilter.SHOW_TEXT)
      for (let node = walker.nextNode(); node !== null; node = walker.nextNode()) {
        const text = node.textContent ?? ''
        for (let i = 0; i < text.length; i++) {
          if (text[i].trim() === '') continue
          const range = document.createRange()
          range.setStart(node, i)
          range.setEnd(node, i + 1)
          const rect = range.getBoundingClientRect()
          if (rect.width === 0) continue
          ;(text[i] === '·' ? dots : texts).push(rect)
        }
      }
      for (const el of row.querySelectorAll<HTMLElement>('*')) {
        if (!getComputedStyle(el, '::before').content.includes('·')) continue
        const first = el.getClientRects()[0]
        const before = el.previousElementSibling?.getClientRects()
        const last = before?.[before.length - 1]
        if (first !== undefined && (last === undefined || last.bottom <= first.top + 4)) {
          faults.push(`${id}: a line starts "· ${el.textContent}"`)
        }
      }
      for (const dot of dots) {
        const led = texts.some((t) => t.right <= dot.left + 0.5 && t.top < dot.bottom && t.bottom > dot.top)
        if (!led) faults.push(`${id}: a line starts with "·"`)
      }
    }
    return faults
  })
}

for (const width of [236, 500] as const) {
  test(`installed plugins at a ${width}px column: rows stay two lines and tiles cut their text`, async ({ page }) => {
    const web = await start(page)
    await installedAndStopped(page)
    await resize(page, width)
    // Version and source are left out under 360px; at 500px the version stays.
    expect.soft(await rowFaults(page, width, ['1.0.0', '0.1.0', 'From file']), 'list rows').toEqual([])
    if (width === 500) {
      await expect.soft(installedRow(page, ALPHA)).toContainText('1.0.0', { useInnerText: true })
    }
    await gridButton(page).click()
    const descriptions = web.list.plugins.map((p) => p.description as string)
    expect.soft(await tileFaults(page, width === 236 ? 1 : 2, descriptions), 'grid tiles').toEqual([])
    if (width === 236) {
      await resize(page, 226)
      expect.soft(await tileFaults(page, 1, descriptions), 'grid tiles at 226px').toEqual([])
      await listButton(page).click()
      expect.soft(await rowFaults(page, 226, ['1.0.0', '0.1.0', 'From file']), 'list rows at 226px').toEqual([])
    }
  })

  test(`the plugin list at a ${width}px column: rows stay two lines and tiles cut their text`, async ({ page }) => {
    const web = await start(page, { blocks: [BETA] })
    await installPackage(page, alpha)
    await openPluginList(page)
    await expect(page.locator(`[data-plugin-listed="${BETA}"]`)).toContainText(/blocked/i)
    await listButton(page).click()
    await resize(page, width)
    expect.soft(await rowFaults(page, width, ['1.0.0', '1.2.0', 'Hew fixtures']), 'list rows').toEqual([])
    if (width === 500) {
      await expect.soft(page.locator(`[data-plugin-listed="${BETA}"]`)).toContainText('1.0.0', { useInnerText: true })
    }
    await gridButton(page).click()
    const descriptions = web.list.plugins.map((p) => p.description as string)
    expect.soft(await tileFaults(page, width === 236 ? 1 : 2, descriptions), 'grid tiles').toEqual([])
    if (width === 236) {
      await resize(page, 226)
      expect.soft(await tileFaults(page, 1, descriptions), 'grid tiles at 226px').toEqual([])
      await listButton(page).click()
      expect.soft(await rowFaults(page, 226, ['1.0.0', '1.2.0', 'Hew fixtures']), 'list rows at 226px').toEqual([])
    }
  })

  test(`no line in a row starts with a separator dot at a ${width}px column`, async ({ page }) => {
    await start(page)
    await installedAndStopped(page)
    await resize(page, width)
    expect(await strayDots(page)).toEqual([])
  })
}

/** One word with nowhere to break, as a long address has none. */
const TOKEN = 'x'.repeat(180)

/** How the element that holds TOKEN, in this row or tile, spills out. */
async function reasonFaults(page: Page, tile: string): Promise<string[]> {
  await expect(page.locator(tile)).toContainText(TOKEN)
  return center(page).evaluate(
    (column, { tile, token }) => {
      const faults: string[] = []
      const item = column.querySelector<HTMLElement>(tile)!
      const holders = [...item.querySelectorAll<HTMLElement>('*')].filter((el) =>
        [...el.childNodes].some((n) => n.nodeType === Node.TEXT_NODE && n.textContent!.includes(token)),
      )
      if (holders.length === 0) faults.push('no element holds the reason')
      for (const el of holders) {
        if (el.scrollWidth > el.clientWidth) faults.push(`the reason overflows (${el.scrollWidth} > ${el.clientWidth})`)
        if (el.getBoundingClientRect().right > item.getBoundingClientRect().right + 0.5) faults.push('the reason sticks out of its tile')
      }
      if (column.scrollWidth > column.clientWidth) faults.push(`the column scrolls sideways (${column.scrollWidth} > ${column.clientWidth})`)
      return faults
    },
    { tile, token: TOKEN },
  )
}

test('a reason with a long unbroken word stays inside its grid tile, listed and unreadable', async ({ page }) => {
  const web = new IndexWeb()
  web.configure({ blocks: [BETA] })
  const list = web.list
  for (const block of list.blocked) block.reason = `See ${TOKEN}`
  web.override(LIST_URL, { body: JSON.stringify(list) })
  await web.install(page)
  await page.setViewportSize({ width: 1280, height: 800 })
  await bootWithPlugins(page)
  await installPackage(page, alpha)

  await openPluginList(page)
  await gridButton(page).click()
  await resize(page, 226)
  expect.soft(await reasonFaults(page, `[data-plugin-listed="${BETA}"]`), 'blocked, on the plugin list').toEqual([])

  // A record that names another plugin cannot be read, and the reason quotes the name.
  await page.setViewportSize({ width: 1280, height: 800 })
  await closeLibrary(page)
  await page.evaluate(
    async ([id, token]) => {
      const root = await navigator.storage.getDirectory()
      const folder = await (await root.getDirectoryHandle('plugins')).getDirectoryHandle(id)
      const file = await folder.getFileHandle('installed.json')
      const record = JSON.parse(await (await file.getFile()).text()) as { id: string }
      record.id = token
      const writer = await file.createWritable()
      await writer.write(JSON.stringify(record))
      await writer.close()
    },
    [ALPHA, TOKEN] as const,
  )
  await openPlugins(page)
  await gridButton(page).click()
  await resize(page, 226)
  expect.soft(await reasonFaults(page, `[data-plugin-row="${ALPHA}"]`), 'unreadable, on Installed').toEqual([])
})

/**
 * How `target`, in a list row, is cut: nothing when it is wholly visible, or
 * when the element that cuts it draws an ellipsis and it or something inside
 * it carries a title. A flex or grid box draws no ellipsis for its children.
 */
async function cutFaults(target: Locator): Promise<string[]> {
  await target.scrollIntoViewIfNeeded()
  return target.evaluate((el) => {
    const faults: string[] = []
    const box = el.getBoundingClientRect()
    if (box.width === 0) return ['not rendered']
    const titles: string[] = []
    for (let at: HTMLElement | null = el as HTMLElement; at !== null; at = at.parentElement) {
      if (at.title !== '') titles.push(at.title)
      const style = getComputedStyle(at)
      if (style.overflowX !== 'visible') {
        const r = at.getBoundingClientRect()
        const cut = box.left < r.left - 0.5 || box.right > r.right + 0.5 || (at === el && at.scrollWidth > at.clientWidth)
        if (cut) {
          const ellipsis = style.textOverflow === 'ellipsis' && !/flex|grid/.test(style.display)
          if (!ellipsis) faults.push(`cut with no ellipsis by ${at.className} (${Math.round(box.right - r.right)}px over)`)
          else if (titles.length === 0) faults.push(`ellipsis but no title, at ${at.className}`)
          break
        }
      }
      if (at.matches('.hwplg-center')) break
    }
    return faults
  })
}

// 236 is the narrow column; a 640x420 browser page makes the web dialog, and
// with it the column, narrower still (about 175px).
for (const size of ['236px column', '640x420 page'] as const) {
  test(`a blocked row's link and status are whole or cut with an ellipsis, at a ${size}`, async ({ page }) => {
    const web = await start(page)
    await installPackage(page, { buffer: readFileSync(join(PACKAGES, 'sheets-1.0.0.hewplugin')), id: SHEETS, name: 'Sheets' })
    web.configure({ blocks: [BETA, SHEETS] })
    await openPluginList(page)
    await library(page).getByRole('region', { name: 'Get plugins' }).getByRole('button', { name: 'Refresh' }).click()
    await listButton(page).click()
    const listed = page.locator(`[data-plugin-listed="${BETA}"]`)
    const link = listed.getByRole('link', { name: 'Why it was blocked' })
    await expect(link).toHaveCount(1)
    const narrow = async (): Promise<void> => {
      if (size === '236px column') await resize(page, 236)
      else await page.setViewportSize({ width: 640, height: 420 })
    }
    await narrow()
    expect.soft(await cutFaults(link), 'the link, on the plugin list').toEqual([])
    await link.click({ trial: true, timeout: 5_000 })

    await page.setViewportSize({ width: 1280, height: 800 })
    await openInstalled(page)
    await listButton(page).click()
    const row = installedRow(page, SHEETS)
    await expect(row.locator('.hwplg-state')).toContainText('blocked')
    await narrow()
    expect.soft(await cutFaults(row.locator('.hwplg-state')), 'the status, on Installed').toEqual([])
    for (const installedLink of await row.getByRole('link').all()) {
      expect.soft(await cutFaults(installedLink), 'a link, on Installed').toEqual([])
      await installedLink.click({ trial: true, timeout: 5_000 })
    }
  })
}

test('the pane of a stopped plugin keeps the switch word on one line', async ({ page }) => {
  await start(page)
  const lines = await installedAndStopped(page)
  await resize(page, 500)
  await installedRow(page, lines.id).locator('.hwplg-name').click()
  const word = pane(page).locator('label').filter({ has: page.getByRole('switch') }).locator('span')
  await expect(word).toHaveText('On')
  // One rect per line of text.
  const rects = await word.evaluate((el) => {
    const range = document.createRange()
    range.selectNodeContents(el)
    return new Set([...range.getClientRects()].map((r) => Math.round(r.top))).size
  })
  expect(rects, 'lines the word "On" takes').toBe(1)
})

test('the Install menu lies inside the column when its button has wrapped', async ({ page }) => {
  // The button opens a menu only where there is a second way to install. On
  // the web that takes a folder picker, which WebKit does not have.
  await page.addInitScript(() => {
    ;(window as unknown as { showDirectoryPicker: () => Promise<never> }).showDirectoryPicker = () => new Promise<never>(() => {})
  })
  await start(page)
  await installPackage(page, alpha)
  await resize(page, 236)
  await library(page).getByRole('button', { name: 'Install…' }).click()
  const menu = library(page).locator('.hwplg-menu')
  await expect(menu).toBeVisible()
  const m = (await menu.boundingBox())!
  const c = (await center(page).boundingBox())!
  expect(m.x, "the menu's left edge").toBeGreaterThanOrEqual(c.x)
  expect(m.x + m.width, "the menu's right edge").toBeLessThanOrEqual(c.x + c.width)
})

// The switch sits in the sidebar, which is where it is short of room, only in
// the Library's own window (`#library`), the desktop's layout.
test('in German, the Plugins segment keeps its update dot on the line with its word', async ({ page }) => {
  await start(page)
  await installPackage(page, alpha)
  await expect(installedRow(page, ALPHA)).toContainText('Update 1.2.0')
  await page.addInitScript(() => localStorage.setItem('hew.settings.language', 'de'))
  await page.setViewportSize({ width: 920, height: 632 })
  await page.goto('about:blank')
  await page.goto('/#library/plugins')
  const segment = page.getByTestId('library-side-switch').getByRole('button', { name: 'Plugins' })
  await expect(page.getByTestId('library-side-switch').getByRole('button', { name: 'Bibliothek' })).toBeVisible({ timeout: 90_000 })
  const dot = segment.locator('[data-plugin-update-dot]')
  await expect(dot).toBeVisible()
  const text = await segment.evaluate((button) => {
    const range = document.createRange()
    range.selectNodeContents(button.firstChild!)
    const r = range.getBoundingClientRect()
    return { top: r.top, bottom: r.bottom }
  })
  // Both segments stay inside the sidebar with their words whole.
  const spills = await page.getByTestId('library-side-switch').evaluate((box) => {
    const faults: string[] = []
    const side = box.parentElement!.getBoundingClientRect()
    if (box.getBoundingClientRect().right > side.right + 0.5) faults.push('the switch is wider than the sidebar')
    for (const button of box.querySelectorAll('button')) {
      if (button.getBoundingClientRect().right > box.getBoundingClientRect().right + 0.5) faults.push(`${button.textContent} sticks out of the switch`)
      if (button.scrollWidth > button.clientWidth) faults.push(`${button.textContent} is cut`)
    }
    if (box.parentElement!.scrollWidth > box.parentElement!.clientWidth) faults.push('the sidebar scrolls sideways')
    return faults
  })
  expect(spills).toEqual([])
  const d = (await dot.boundingBox())!
  const middle = d.y + d.height / 2
  expect(middle, "the dot's middle, against the word's line").toBeGreaterThan(text.top)
  expect(middle, "the dot's middle, against the word's line").toBeLessThan(text.bottom)
})
