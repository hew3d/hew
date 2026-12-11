// @vitest-environment jsdom
//
// Cancel in the hidden <input type=file> chooser (browsers without File System
// Access pickers). The input fires a `cancel` event and never `change`; the
// host promise must settle as a cancel (null) so callers' in-flight flags
// clear and a second Open works.

import { afterEach, describe, expect, it } from 'vitest'
import { WebFileHost } from './webFileHost'

const HUNG = Symbol('hung')

/** Race a promise against a short timer so a hang is an assertion failure. */
async function settleOrHang<T>(p: Promise<T>, ms = 150): Promise<T | typeof HUNG> {
  let timer: ReturnType<typeof setTimeout> | undefined
  const hung = new Promise<typeof HUNG>((r) => { timer = setTimeout(() => r(HUNG), ms) })
  try {
    return await Promise.race([p, hung])
  } finally {
    clearTimeout(timer)
  }
}

function lastInput(): HTMLInputElement {
  const all = document.querySelectorAll('input[type=file]')
  return all[all.length - 1] as HTMLInputElement
}

function pick(input: HTMLInputElement, name: string): void {
  const file = { name, arrayBuffer: () => Promise.resolve(new Uint8Array([1, 2, 3]).buffer) }
  Object.defineProperty(input, 'files', { value: [file], configurable: true })
  input.dispatchEvent(new Event('change'))
}

afterEach(() => {
  document.body.innerHTML = ''
})

interface Case {
  name: string
  fn: string
  file: string
  call: (h: WebFileHost) => Promise<unknown>
}

const cases: Case[] = [
  { name: 'open()', fn: 'open', file: 'a.hew', call: (h) => h.open() },
  { name: 'openAny()', fn: 'openAny', file: 'a.hew', call: (h) => h.openAny() },
  { name: 'openForImport()', fn: 'openForImport', file: 'a.stl', call: (h) => h.openForImport() },
  { name: 'openImage()', fn: 'openImage', file: 'a.png', call: (h) => h.openImage() },
]

describe('hidden file input cancel event', () => {
  for (const c of cases) {
    it(`${c.name}: a cancel event settles the promise as a cancel (null)`, async () => {
      const host = new WebFileHost()
      const p = c.call(host)
      lastInput().dispatchEvent(new Event('cancel'))
      expect(await settleOrHang(p)).toBeNull()
    })

    it(`${c.name}: a second call works after a cancel`, async () => {
      const host = new WebFileHost()
      const first = c.call(host)
      lastInput().dispatchEvent(new Event('cancel'))
      expect(await settleOrHang(first)).toBeNull()

      const second = c.call(host)
      pick(lastInput(), c.file)
      const r = await settleOrHang(second)
      expect(r).not.toBe(HUNG)
      expect(r).not.toBeNull()
    })
  }
})
