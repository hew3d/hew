import { afterEach, describe, expect, it } from 'vitest'
import { coverWindow } from './coverWindow'

const el = (id: string): Element => document.getElementById(id)!
const inert = (id: string): boolean => el(id).closest('[inert]') !== null
const observed = (): Promise<void> => new Promise((r) => setTimeout(r, 0))

let uncover = (): void => {}
function cover(html: string): void {
  document.body.innerHTML = html
  uncover = coverWindow()
}
afterEach(() => {
  uncover()
  document.body.innerHTML = ''
})

describe('coverWindow', () => {
  it('covers what is beside something drawn over the page, not that', () => {
    cover(`<div data-behind-settings><button id="rail"></button>
      <div><button id="canvas"></button><div data-over-settings><button id="toast"></button></div></div></div>
      <button id="elsewhere"></button>`)
    expect([inert('rail'), inert('canvas'), inert('toast'), inert('elsewhere')]).toEqual([true, true, false, false])
    uncover()
    expect(document.querySelector('[inert]')).toBeNull()
  })

  it('leaves a modal dialog a panel opened in reach, and covers its panel again once it goes', async () => {
    cover('<div data-behind-settings><div id="tray"><button id="field"></button></div></div>')
    expect(inert('tray')).toBe(true)
    el('tray').insertAdjacentHTML('beforeend', '<div aria-modal="true" id="dialog"><button id="ok"></button></div>')
    await observed()
    expect([inert('field'), inert('ok')]).toEqual([true, false])
    el('dialog').remove()
    await observed()
    expect(inert('field')).toBe(true)
  })

  it('covers a window that opens under the page', async () => {
    cover('<div data-behind-settings id="body"><div data-over-settings></div></div>')
    el('body').insertAdjacentHTML('beforeend', '<div aria-modal="false" id="window"></div>')
    await observed()
    expect(inert('window')).toBe(true)
  })

  it('keeps an element inert that was so before', () => {
    cover('<div data-behind-settings inert id="own"></div>')
    uncover()
    expect(el('own').hasAttribute('inert')).toBe(true)
  })
})
