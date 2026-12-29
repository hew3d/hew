import type { BrowserContext, Page, Request, Route } from '@playwright/test'
// The generator is plain ESM; these are the options it takes (plugin-list.mjs).
import { generate } from '../../../corpus/plugins/index-fixture/plugin-list.mjs'

export interface ListOptions {
  held?: string[]
  blocks?: string[]
  dropSource?: string | null
  unlist?: string[]
  dropVersions?: string[]
  wrongHash?: string[]
  /** Packages added to a source, beside the fixture's own. */
  extra?: { source: 'core' | 'shop'; manifest: Record<string, unknown>; pkg: Buffer }[]
}

/**
 * The plugin list fixture for the browser suite (INDEX-PLAN section 8,
 * fixtures X12). The list and the two `web:` sources are generated from
 * corpus/plugins/index-fixture by plugin-list.mjs, the same generator the
 * command line uses. Every request the page makes to the list address or a
 * source host is answered here through page.route, and every request that
 * leaves the app's own origin is logged, so a spec can check the privacy
 * lines. `configure()` changes the list in the middle of a test: the next
 * request sees the new list.
 */

export const LIST_URL = 'https://raw.githubusercontent.com/hew3d/catalog/data/plugin-list.json'
export const SOURCE_BASE = 'https://plugins.example.test'
const SOURCE_HOST = /^https:\/\/plugins\.example\.test\//
const APP_ORIGIN = 'http://127.0.0.1'

export interface Reply {
  status?: number
  body: Buffer | string
  type?: string
}

export interface OutsideRequest {
  url: string
  method: string
  resourceType: string
}

export class IndexWeb {
  private listBytes: Buffer = Buffer.alloc(0)
  private files = new Map<string, { bytes: Buffer; type: string }>()
  private readonly overrides = new Map<string, Reply | 'abort'>()
  /** Every request that left the app's origin, as the page made it. */
  readonly outside: OutsideRequest[] = []
  /** Requests answered for the list address. */
  listRequests = 0
  /** Requests answered for a source file, by URL. */
  sourceRequests: string[] = []

  constructor() {
    this.configure({})
  }

  /** Regenerates the list and sources with these options. */
  configure(options: ListOptions): void {
    const out = generate({ base: SOURCE_BASE, ...options })
    this.listBytes = out.listBytes
    this.files = out.files
  }

  /** Answers one URL with something other than the generated file. */
  override(url: string, reply: Reply | 'abort'): void {
    this.overrides.set(url, reply)
  }

  /** The list as the generator wrote it, parsed. */
  get list(): { plugins: Array<Record<string, unknown>>; blocked: Array<Record<string, unknown>> } {
    return JSON.parse(this.listBytes.toString('utf8'))
  }

  /**
   * Routes the list address and the source host, and logs outside requests. Call
   * before the first goto. A second page (Shop, a second tab) is not covered by
   * the first page's routes: install on it, or on the context.
   */
  async install(page: Page | BrowserContext): Promise<void> {
    page.on('request', (req: Request) => {
      const url = req.url()
      if (url.startsWith(APP_ORIGIN) || url.startsWith('blob:') || url.startsWith('data:')) return
      this.outside.push({ url, method: req.method(), resourceType: req.resourceType() })
    })
    await page.route(LIST_URL, (route) => this.handle(route, LIST_URL, true))
    await page.route(SOURCE_HOST, (route) => this.handle(route, route.request().url().split('?')[0]!, false))
  }

  private async handle(route: Route, url: string, isList: boolean): Promise<void> {
    if (isList) this.listRequests++
    else this.sourceRequests.push(url)
    const hit = this.overrides.get(url)
    if (hit === 'abort') return route.abort('failed')
    const reply: Reply = hit ?? this.answer(url, isList)
    await route.fulfill({
      status: reply.status ?? 200,
      contentType: reply.type ?? 'application/json',
      headers: { 'access-control-allow-origin': '*' },
      body: reply.body,
    })
  }

  private answer(url: string, isList: boolean): Reply {
    if (isList) return { body: this.listBytes, type: 'application/json' }
    const file = this.files.get(url)
    if (file === undefined) return { status: 404, body: 'not found', type: 'text/plain' }
    return { body: file.bytes, type: file.type }
  }
}

/**
 * Makes the cached list look `ms` older than it is, by rewriting the
 * `fetchedAt` in plugins/.index/state.json in the page's origin-private files.
 */
export async function ageCache(page: Page, ms: number): Promise<void> {
  await page.evaluate(async (age) => {
    const root = await navigator.storage.getDirectory()
    const cache = await (await root.getDirectoryHandle('plugins')).getDirectoryHandle('.index')
    const handle = await cache.getFileHandle('state.json')
    const state = JSON.parse(await (await handle.getFile()).text()) as Record<string, unknown>
    state.fetchedAt = Date.now() - age
    const w = await handle.createWritable()
    await w.write(JSON.stringify(state))
    await w.close()
  }, ms)
}

/** Reloads the app and waits for it, as a restart does. */
export async function restart(page: Page): Promise<void> {
  await page.reload()
  await page.waitForFunction(() => (window as unknown as { __hew_test?: { isReady(): boolean } }).__hew_test?.isReady() === true, null, {
    timeout: 90_000,
  })
}

export const HOUR = 60 * 60 * 1000
