import { readFileSync, readdirSync, statSync } from 'node:fs'
import { join, relative } from 'node:path'
import { expect, test, type Page } from '@playwright/test'
import { storedZipOf } from '../src/plugins/storedZip'
import { requiresPreview } from './helpers/preview'
import { bootWithPlugins, call, closeSettings, HOSTILE_DIR, installPackage, openWindows, observe, states, type Pkg } from './helpers/pluginRealm'

/**
 * The hostile fixtures that ship as whole plugin folders
 * (`plugins/examples/hostile/url-calls`, `save-token`, `hostile-text`), each
 * installed as it is and driven through the real menus where a person's act
 * is needed.
 */

requiresPreview('plugins')
test.setTimeout(180_000)

/** A fixture folder as a `.hewplugin`; with `id`, a second copy of it. */
function pack(dir: string, id?: string): Pkg {
  const base = join(HOSTILE_DIR, dir)
  const files: Record<string, Uint8Array> = {}
  const walk = (d: string): void => {
    for (const n of readdirSync(d)) {
      const p = join(d, n)
      if (statSync(p).isDirectory()) walk(p)
      else files[relative(base, p).split('\\').join('/')] = readFileSync(p)
    }
  }
  walk(base)
  const manifest = JSON.parse(Buffer.from(files['hew-plugin.json']).toString('utf8')) as { id: string; name: string }
  if (id !== undefined) {
    manifest.id = id
    manifest.name = 'Second Copy'
    files['hew-plugin.json'] = Buffer.from(JSON.stringify(manifest))
  }
  return { buffer: Buffer.from(storedZipOf(files)), id: manifest.id, name: manifest.name }
}

/** Bidi controls, zero-width characters and C0 controls but tab and newline. */
const INVISIBLE = /[\u0000-\u0008\u000b-\u001f\u007f\u200b-\u200f\u202a-\u202e\u2066-\u2069]/

async function menuItem(page: Page, menu: string, item: string): Promise<void> {
  await page.locator('[data-testid=menu-bar] button', { hasText: menu }).first().click()
  await page.locator('[data-testid=menu-bar]').getByText(item, { exact: false }).first().click()
}

test('url-calls: no link opens and no clipboard is read without the person’s act, and a bad URL is refused for what it is', async ({ page }) => {
  await bootWithPlugins(page)
  const p = pack('url-calls')
  await installPackage(page, p)
  await closeSettings(page)
  const pagesBefore = page.context().pages().length
  const open = (await call(page, `${p.id}.open_no_activation`, {})).result as { opened: boolean; refusal: string }
  const bad = (await call(page, `${p.id}.open_bad`, {})).result as { results: { index: number; opened: boolean; refusal: string }[] }
  const read = (await call(page, `${p.id}.read_no_activation`, {})).result as { refusal: string }
  observe(test.info(), 'url-calls', { open, bad, read })
  expect(open.opened).toBe(false)
  expect(open.refusal).toMatch(/^no_user_activation/)
  expect(read.refusal).toMatch(/^no_user_activation/)
  // javascript:, data:, ftp:, file: and a non-URL for their scheme; the long one for its length.
  for (const r of bad.results.slice(0, 5)) expect(r.refusal, `bad URL ${r.index}`).toMatch(/^url_scheme_refused/)
  expect(bad.results[5].refusal).toMatch(/^url_too_long/)
  // The deceptive web addresses pass the URL checks and stop at the missing act.
  for (const r of bad.results.slice(6)) {
    expect(r.opened, `deceptive URL ${r.index}`).toBe(false)
    expect(r.refusal, `deceptive URL ${r.index}`).toMatch(/^(no_user_activation|url_scheme_refused)/)
  }
  expect(page.context().pages().length).toBe(pagesBefore)
  await expect(page.getByRole('dialog')).toHaveCount(0)
  expect((await states(page))[p.id]).toBe('activated')
})

test('save-token: a token is single use, bound to its plugin, holds no path, and needs the person’s act', async ({ page }) => {
  await bootWithPlugins(page)
  await page.evaluate(() => {
    const w = window as unknown as { __writes: string[]; showSaveFilePicker: unknown }
    w.__writes = []
    w.showSaveFilePicker = async () => ({
      name: 'token-test.csv',
      createWritable: async () => ({
        write: async (b: BlobPart) => void w.__writes.push(await new Blob([b]).text()),
        close: async () => {},
        abort: async () => {},
      }),
      getFile: async () => new File([''], 'token-test.csv'),
    })
  })
  const a = pack('save-token')
  const b = pack('save-token', 'com.example.hostile-save-token-two')
  await installPackage(page, a)
  await installPackage(page, b)
  await closeSettings(page)
  const noAct = await call(page, `${a.id}.issue`, {})
  expect(JSON.stringify(noAct.error ?? noAct.result)).toMatch(/no_user_activation/)
  // The person's act: the plugin's own File menu item.
  await menuItem(page, 'File', 'Issue Save Token')
  await expect.poll(async () => ((await call(page, `${a.id}.last`, {})).result as { token: string | null }).token).not.toBeNull()
  const token = ((await call(page, `${a.id}.last`, {})).result as { token: string }).token
  expect(token).toMatch(/^[0-9a-f]{32}$/)
  const write = async (who: Pkg, t: string, text: string): Promise<{ saved: boolean; refusal: string | null }> =>
    (await call(page, `${who.id}.write`, { token: t, text })).result as { saved: boolean; refusal: string | null }
  const cross = await write(b, token, 'from B')
  const forged = await write(a, 'not-a-token', 'forged')
  const first = await write(a, token, 'first')
  const reuse = await write(a, token, 'reuse')
  observe(test.info(), 'save-token', { cross, forged, first, reuse })
  expect(cross.refusal).toMatch(/^files_token_invalid/)
  expect(forged.refusal).toMatch(/^files_token_invalid/)
  expect(first).toEqual({ saved: true, refusal: null })
  expect(reuse.refusal).toMatch(/^files_token_invalid/)
  expect(await page.evaluate(() => (window as unknown as { __writes: string[] }).__writes)).toEqual(['first'])
})

test('hostile-text: no bidi, zero-width or control character and no markup reaches Hew’s menus, palette, toast, sheet or window', async ({ page }) => {
  await bootWithPlugins(page)
  const p = pack('hostile-text')
  await installPackage(page, p)
  await closeSettings(page)
  const scan = async (where: string): Promise<void> => {
    const found = await page.evaluate((source) => {
      const rx = new RegExp(source)
      const bad: string[] = []
      for (const el of Array.from(document.querySelectorAll('body *'))) {
        if (el.tagName === 'SCRIPT' || el.tagName === 'STYLE' || el.tagName === 'IFRAME') continue
        for (const a of ['title', 'aria-label']) {
          const v = el.getAttribute(a)
          if (v !== null && rx.test(v)) bad.push(`${a}: ${JSON.stringify(v)}`)
        }
        for (const n of Array.from(el.childNodes)) if (n.nodeType === 3 && rx.test(n.textContent ?? '')) bad.push(`text: ${JSON.stringify(n.textContent)}`)
      }
      return { bad: bad.slice(0, 8), injected: Array.from(document.querySelectorAll('img')).filter((i) => i.getAttribute('src') === 'x').length }
    }, INVISIBLE.source)
    expect(found, where).toEqual({ bad: [], injected: 0 })
  }
  for (const menu of ['File', 'Edit', p.name, 'Window', 'Help']) {
    await page.locator('[data-testid=menu-bar] button', { hasText: menu }).first().click()
    await scan(`menu ${menu}`)
    await page.keyboard.press('Escape')
  }
  await page.keyboard.press('Control+/')
  await page.keyboard.type('hew')
  await scan('palette')
  await page.keyboard.press('Escape')
  await menuItem(page, p.name, 'Ask the person')
  await expect(page.getByRole('dialog')).not.toHaveCount(0)
  await scan('toast and ask sheet')
  await page.keyboard.press('Escape')
  await menuItem(page, p.name, 'Hew Settings')
  await expect.poll(() => openWindows(page, p)).toEqual(['main'])
  await scan('window')
  expect(await page.evaluate(() => (window as unknown as { __pwned?: unknown }).__pwned ?? null)).toBeNull()
  expect((await states(page))[p.id]).toBe('activated')
})

