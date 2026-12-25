/* oxlint-disable lingui/no-unlocalized-strings -- test fixtures */
import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import { itemFileName } from './fileNaming'
import { SRC, makeEnv, parseFake, parts, uuid, type Env } from './sourcesTestKit'

let env: Env
beforeEach(() => {
  env = makeEnv()
})
afterEach(() => {
  env.assertClean()
})

const FILE = itemFileName('Part 1', uuid(1), 'component')
const enc = new TextEncoder()

/** Part 1 in the Library from SRC, with a newer version published and checked. */
async function withUpdateWaiting(): Promise<void> {
  await env.addSource(SRC, { name: 'Shop Hardware', items: parts(1) })
  await env.sources.addAll(SRC)
  env.server.publish(SRC, { name: 'Shop Hardware', commit: 'c2', items: parts(1, { body: 'v2' }) })
  await env.sources.check(SRC)
}

/** The file as it is after the person saves their own geometry into it. */
function edited(bytes: Uint8Array): Uint8Array {
  const f = parseFake(bytes)
  f.body = 'mine'
  ;(f.lib.remote as { edited: boolean }).edited = true
  return enc.encode(JSON.stringify(f))
}

const bodies = (): string[] => [...env.store.items.values()].map((b) => parseFake(b).body)

describe('library sources keep what the person has', () => {
  // Finding A-11: Update writes over an edit saved while the download ran.
  it('an edit saved while an update downloads survives the update', async () => {
    await withUpdateWaiting()
    const real = env.fetcher.fetchBytes.bind(env.fetcher)
    env.fetcher.fetchBytes = async (url, max) => {
      const got = await real(url, max)
      if (url.includes('/Components/')) env.store.items.set(FILE, edited(env.store.items.get(FILE)!))
      return got
    }
    await env.sources.updateItem(SRC, uuid(1))
    expect(bodies()).toContain('mine')
  })

  // Finding A-18: with two files carrying one id, the edited one is overwritten unasked.
  it('updating an item with a duplicate copy listed first keeps the edited original', async () => {
    await withUpdateWaiting()
    const original = env.store.items.get(FILE)!
    env.store.items = new Map([
      ['Components/part-1-000001 copy.hew', original],
      [FILE, edited(original)],
    ])
    await env.sources.updateItem(SRC, uuid(1))
    expect(bodies()).toContain('mine')
  })

  // Finding A-31: an item this build cannot read is added a second time after a rename at the source.
  // Held: finding A-31.
  it.fails('Add all does not add a second copy of an item written by a newer Hew', async () => {
    await env.addSource(SRC, { name: 'Shop Hardware', items: parts(1) })
    await env.sources.addAll(SRC)
    env.store.items.set(FILE, enc.encode('a newer container version'))
    env.server.publish(SRC, { name: 'Shop Hardware', commit: 'c2', items: [{ id: uuid(1), name: 'Part One', body: 'v2' }] })
    await env.sources.addAll(SRC)
    expect([...env.store.items.keys()]).toEqual([FILE])
  })

  // Finding A-05: a damaged .sources.json surfaces as a "could not save, check the folder" failure.
  // Held: finding A-05.
  it.fails('adding a source over a damaged sources file does not blame saving to the folder', async () => {
    env.store.readSources = async () => enc.encode('{ "hew": 1, "sources": [')
    // As both real stores do: a damaged file is never written over.
    env.store.writeSources = async () => {
      throw new Error('the sources file is not valid JSON')
    }
    env.server.publish(SRC, { name: 'Shop Hardware', items: parts(1) })
    const result = await env.sources.addSource(SRC)
    expect(result).not.toMatchObject({ code: 'write_failed' })
  })
})
