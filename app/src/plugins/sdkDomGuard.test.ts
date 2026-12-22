// @vitest-environment jsdom
/**
 * The window's document guard (`sdk/plugin/src/domGuard.ts`): what it keeps
 * out, and that markup naming a forbidden element still lands where the
 * engine would have put the rest of it. That nothing reaches the network is
 * for the hostile specs in a real engine; this holds the DOM behaviour.
 */
import { beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'
import { requiresPreview } from '../test/requiresPreview'
import { guardDom, type DomGuard } from '../../../sdk/plugin/src/domGuard'

beforeEach((ctx) => requiresPreview(ctx, 'plugins'))

let guard: DomGuard
const warn = vi.fn()
const report = vi.fn()
/** The engine's own, for an element the guard would not make. */
const plain = { create: document.createElement, append: Node.prototype.appendChild, set: Element.prototype.setAttribute }

beforeAll(() => {
  console.warn = warn
  guard = guardDom(window, report)
})

beforeEach(() => {
  document.body.textContent = ''
  warn.mockClear()
  report.mockClear()
})

const box = (): HTMLElement => document.body.appendChild(document.createElement('div'))
const HINT = '<link rel="preconnect" href="http://example.invalid/">'

describe('a plugin window’s document', () => {
  it('has everything it needs to guard', () => {
    expect(guard.failed).toEqual([])
  })

  it('keeps the rest of markup that names a forbidden element, at every position', () => {
    const at = box()
    at.innerHTML = `<b>one</b>${HINT}<iframe></iframe><i>two</i>`
    expect(at.innerHTML).toBe('<b>one</b><i>two</i>')

    at.insertAdjacentHTML('beforebegin', `<u>before</u>${HINT}`)
    at.insertAdjacentHTML('afterbegin', `<u>first</u>${HINT}`)
    at.insertAdjacentHTML('beforeend', `${HINT}<u>last</u>`)
    at.insertAdjacentHTML('afterend', `<u>after</u><embed>`)
    expect(document.body.innerHTML).toBe('<u>before</u><div><u>first</u><b>one</b><i>two</i><u>last</u></div><u>after</u>')

    at.querySelector('i')!.outerHTML = `<s>new</s>${HINT}`
    expect(at.innerHTML).toBe('<u>first</u><b>one</b><s>new</s><u>last</u>')
    expect(warn).toHaveBeenCalled()
  })

  it('parses table rows and template content as their context does', () => {
    const body = box().appendChild(document.createElement('table')).appendChild(document.createElement('tbody'))
    body.innerHTML = '<tr><td><object></object>a</td></tr>'
    expect(body.innerHTML).toBe('<tr><td>a</td></tr>')
    const template = document.createElement('template')
    template.innerHTML = `${HINT}<p>kept</p>`
    expect(template.innerHTML).toBe('<p>kept</p>')
  })

  it('cleans what is written into a shadow root and an XML document', () => {
    const root = box().attachShadow({ mode: 'open' })
    root.innerHTML = `<b>kept</b>${HINT}`
    expect(root.innerHTML).toBe('<b>kept</b>')
    const page = new DOMParser().parseFromString('<div xmlns="http://www.w3.org/1999/xhtml"/>', 'application/xhtml+xml')
    page.documentElement.innerHTML = `<b>kept</b>${HINT.replace('>', '/>')}`
    expect(page.documentElement.children).toHaveLength(1)
    expect(page.documentElement.textContent).toBe('kept')
  })

  it('makes no frame element and lets no element extend one', () => {
    for (const name of ['iframe', 'IFRAME', 'frame', 'frameset', 'object', 'embed']) {
      expect(document.createElement(name).localName).toBe('hew-removed')
      expect(document.createElementNS('http://www.w3.org/1999/xhtml', name.toLowerCase()).localName).toBe('hew-removed')
    }
    expect(() => customElements.define('x-frame', class extends HTMLElement {}, { extends: 'iframe' })).toThrow(/no frames/)
  })

  it('gives a link no other rel, and lets a stylesheet link be', () => {
    const link = document.createElement('link')
    link.rel = 'stylesheet'
    link.href = 'blob:x'
    document.head.appendChild(link)
    expect(link.isConnected).toBe(true)
    link.relList.add('preconnect')
    expect(link.getAttribute('rel')).toBe('stylesheet')
    expect(link.isConnected).toBe(false)
    link.setAttribute('REL', 'dns-prefetch')
    link.attributes.getNamedItem('rel')!.value = 'preload'
    expect(link.getAttribute('rel')).toBe('stylesheet')
    expect(warn).toHaveBeenCalledTimes(1)
  })

  it('removes a link that has no rel', async () => {
    document.head.appendChild(document.createElement('link'))
    await Promise.resolve()
    expect(document.querySelectorAll('link')).toHaveLength(0)
  })

  it('gives no meta an http-equiv', () => {
    const meta = document.createElement('meta')
    meta.httpEquiv = 'refresh'
    meta.setAttribute('http-equiv', 'refresh')
    meta.toggleAttribute('http-equiv')
    expect(meta.hasAttribute('http-equiv')).toBe(false)
  })

  it('empties templates at any depth an XML parser keeps', () => {
    const xhtml = 'http://www.w3.org/1999/xhtml'
    const deep = 600
    const page = new DOMParser().parseFromString(`<div xmlns="${xhtml}">${'<template>'.repeat(deep)}<link rel="preconnect"/>${'</template>'.repeat(deep)}</div>`, 'application/xhtml+xml')
    let at: ParentNode = page.documentElement
    for (let i = 0; i < deep; i++) at = (at.firstElementChild as HTMLTemplateElement).content
    expect(at.childNodes).toHaveLength(0)
  })

  it('reads a link’s rel as the engine does, whatever other attribute goes by that name', () => {
    const link = plain.create.call(document, 'link')
    link.setAttributeNS('urn:x', 'rel', 'stylesheet')
    plain.set.call(link, 'x', '')
    document.body.append(link)
    expect(link.isConnected).toBe(false)
  })

  it('reads an attribute’s new value before it asks whose attribute it is', () => {
    for (const how of ['value', 'nodeValue', 'textContent'] as const) {
      const link = document.createElement('link')
      const rel = document.createAttribute('rel')
      rel.value = 'stylesheet'
      const late = {
        toString: () => {
          link.setAttributeNode(rel)
          return 'preconnect'
        },
      }
      rel[how] = late as unknown as string
      expect(link.getAttribute('rel'), how).toBe('stylesheet')
    }
  })

  it('puts no forbidden element anywhere, however deep it is held', () => {
    const at = box()
    const held = document.createElement('div')
    const template = held.appendChild(document.createElement('template'))
    plain.append.call(template.content, plain.create.call(document, 'iframe'))
    at.append('a', held)
    at.appendChild(held)
    at.insertAdjacentElement('beforeend', held)
    expect(at.childNodes).toHaveLength(0)
    const object = plain.create.call(document, 'object')
    at.append(object)
    expect(object.isConnected).toBe(false)
    at.append('a', document.createElement('b'))
    expect(at.innerHTML).toBe('a<b></b>')
  })

  it('takes out and reports what got in all the same, even when it is gone again', async () => {
    const at = box()
    const link = plain.create.call(document, 'link')
    plain.set.call(link, 'rel', 'dns-prefetch')
    plain.append.call(at, link)
    link.remove()
    plain.append.call(at, plain.create.call(document, 'iframe'))
    await Promise.resolve()
    expect(at.childNodes).toHaveLength(0)
    expect(report.mock.calls.flat()).toEqual(expect.arrayContaining(['link', 'iframe']))
  })

  it('does nothing on document.write', () => {
    box().textContent = 'still here'
    document.write('<p>gone</p>')
    expect(document.body.textContent).toBe('still here')
  })
})
