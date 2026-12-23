// @vitest-environment jsdom
/* oxlint-disable lingui/no-unlocalized-strings -- test data and the sheet's English copy. */
// A file install in Shop Mode that needs another plugin (D20): a missing one
// that is on the plugin list is a link to its card, as on the editor's
// Plugins side.

import { createRef } from 'react'
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { requiresPreview } from '../test/requiresPreview'
import { indexView, installedRow, listedPlugin } from './indexViewKit'
import { PluginError } from './pluginError'
import { ShopPluginManager } from './ShopPluginManager'
import type { IndexPlugin, Listed, PluginInstaller } from './types'

const scrolled: Element[] = []

beforeEach((ctx) => requiresPreview(ctx, 'plugins'))
beforeEach(() => {
  localStorage.clear()
  scrolled.length = 0
  Element.prototype.scrollIntoView = function (this: Element) {
    scrolled.push(this)
  }
})
afterEach(() => {
  cleanup()
  delete (Element.prototype as { scrollIntoView?: unknown }).scrollIntoView
  localStorage.clear()
})

const DEP = 'com.example.dep'
const OTHER = 'com.example.other'

async function refused(listed: IndexPlugin[], rows: Listed[] = []): Promise<HTMLElement> {
  const view = indexView({ plugins: listed })
  const inst = {
    tier: 'web',
    list: async () => rows,
    stageFile: async () => {
      throw new PluginError('dependency_missing', `This needs other plugins first: ${DEP} ^2.0, ${OTHER} ^1.0.`)
    },
    iconUrl: async () => null,
    onChanged: () => () => undefined,
    indexView: async () => view,
    indexRefresh: async () => view,
    indexIcon: async () => null,
  } as unknown as PluginInstaller
  render(<ShopPluginManager orientation="portrait" containerRef={createRef<HTMLDivElement>()} onClose={() => {}} installer={inst} />)
  // The list is in once a listed or installed card is drawn.
  if (listed.some((p) => p.shop) || rows.length > 0) {
    await waitFor(() => expect(document.querySelector('[data-plugin-listed], [data-plugin-row]')).not.toBeNull())
  }
  fireEvent.change(screen.getByLabelText('Plugin package'), { target: { files: [new File(['x'], 'top.hewplugin')] } })
  return screen.findByRole('alert')
}

async function expectOpens(notice: HTMLElement, selector: string): Promise<void> {
  const link = await within(notice).findByRole('link', { name: 'Dep Tools' })
  scrolled.length = 0
  // fireEvent answers false when the click's default was prevented.
  expect(fireEvent.click(link)).toBe(false)
  await waitFor(() => {
    const card = document.querySelector<HTMLElement>(selector)!
    expect(card).not.toBeNull()
    expect(scrolled.some((el) => el === card || card.contains(el))).toBe(true)
    expect(card === document.activeElement || card.contains(document.activeElement)).toBe(true)
  })
}

describe("Shop Mode's refusal for a missing dependency", () => {
  it('links the one on the plugin list to its card, and names the other', async () => {
    const notice = await refused([listedPlugin(DEP, 'Dep Tools', { shop: true })])
    await expectOpens(notice, `[data-plugin-listed="${DEP}"]`)
    expect(notice).toHaveTextContent(OTHER)
    expect(within(notice).getAllByRole('link')).toHaveLength(1)
  })

  it('links one that is installed at the wrong version to its installed card', async () => {
    const notice = await refused([listedPlugin(DEP, 'Dep Tools', { shop: true })], [installedRow(DEP, 'Dep Tools')])
    await expectOpens(notice, `[data-plugin-row="${DEP}"]`)
  })

  it('has no link that leads nowhere, for a listed plugin Shop shows no card for', async () => {
    const notice = await refused([listedPlugin(DEP, 'Dep Tools', { shop: false }), listedPlugin('com.example.shown', 'Shown', { shop: true })])
    await waitFor(() => expect(notice).toHaveTextContent('Dep Tools'))
    for (const link of within(notice).queryAllByRole('link')) {
      fireEvent.click(link)
      await waitFor(() => expect(document.querySelector(`[data-plugin-listed="${DEP}"]`)).not.toBeNull())
    }
  })

  it('has no link when neither is on the list', async () => {
    const notice = await refused([])
    expect(notice).toHaveTextContent(DEP)
    expect(within(notice).queryByRole('link')).toBeNull()
  })
})
