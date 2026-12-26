/**
 * What to record for the rare failures that left nothing to go on
 * (linked-copy notices, the future-files Library reload). Lines are collected
 * on this side of the browser, so they survive a page that hangs or closes, and
 * are attached to the report when the guarded step fails.
 */
import type { Page, Request, TestInfo } from '@playwright/test'

export interface Evidence {
  note(line: string): void
  /** Runs `step`; if it fails, attaches the lines (and `extra`'s) and rethrows. */
  guard<T>(step: () => Promise<T>, extra?: () => Promise<string>): Promise<T>
}

function collect(testInfo: TestInfo, name: string): Evidence {
  const start = Date.now()
  const lines: string[] = []
  const note = (line: string): void => void lines.push(`${String(Date.now() - start).padStart(6)} ms  ${line}`)
  return {
    note,
    async guard(step, extra) {
      try {
        return await step()
      } catch (error) {
        if (extra !== undefined) note(await extra().catch((e: unknown) => `extra failed: ${String(e)}`))
        await testInfo.attach(name, { body: lines.join('\n'), contentType: 'text/plain' })
        throw error
      }
    },
  }
}

const MARK = 'EVIDENCE '

/**
 * Every toast that appears or leaves, with the history depth at that moment,
 * and every stretch over half a second in which the page drew no frame. A
 * toast with a button that leaves about 8 s after it came ran out its timer; one
 * that leaves sooner with none replacing it was closed; a stall shows itself.
 */
export async function watchNotices(page: Page, testInfo: TestInfo): Promise<Evidence> {
  const evidence = collect(testInfo, 'notices.txt')
  page.on('console', (message) => {
    if (message.text().startsWith(MARK)) evidence.note(message.text().slice(MARK.length))
  })
  await page.evaluate((mark) => {
    const say = (line: string): void =>
      console.debug(`${mark}page ${Math.round(performance.now())}: ${line} (undo depth ${window.__hew_test?.getUndoDepth()})`)
    const toasts = (node: Node): Element[] =>
      node instanceof Element
        ? [...(node.matches('[data-testid="toast"]') ? [node] : []), ...node.querySelectorAll('[data-testid="toast"]')]
        : []
    new MutationObserver((records) => {
      for (const record of records) {
        for (const toast of [...record.addedNodes].flatMap(toasts)) say(`toast shown: ${toast.textContent}`)
        for (const toast of [...record.removedNodes].flatMap(toasts)) say(`toast gone: ${toast.textContent}`)
      }
    }).observe(document.body, { childList: true, subtree: true })
    let last = performance.now()
    const tick = (now: number): void => {
      if (now - last > 500) say(`no frame for ${Math.round(now - last)} ms`)
      last = now
      requestAnimationFrame(tick)
    }
    requestAnimationFrame(tick)
  }, MARK)
  return evidence
}

/**
 * The navigation a reload makes: whether it was sent, answered or failed, and
 * how many requests to the server were still open. Accepts the leave-page
 * prompt itself, because listening for dialogs turns Playwright's own accepting
 * off.
 */
export function watchReload(page: Page, testInfo: TestInfo): Evidence {
  const evidence = collect(testInfo, 'reload.txt')
  const open = new Set<Request>()
  const done = (request: Request): void => void open.delete(request)
  page.on('request', (request) => {
    open.add(request)
    if (request.isNavigationRequest()) evidence.note(`navigation requested, ${open.size - 1} other requests open`)
  })
  page.on('requestfinished', done)
  page.on('requestfailed', (request) => {
    done(request)
    evidence.note(`request failed: ${request.url()} ${request.failure()?.errorText ?? ''}`)
  })
  page.on('response', (response) => {
    if (response.request().isNavigationRequest()) evidence.note(`navigation answered ${response.status()}`)
  })
  page.on('load', () => evidence.note('load'))
  page.on('crash', () => evidence.note('page crashed'))
  page.on('dialog', (dialog) => {
    evidence.note(`dialog: ${dialog.type()}`)
    void dialog.accept().then(
      () => evidence.note('dialog accepted'),
      (e: unknown) => evidence.note(`dialog accept failed: ${String(e)}`),
    )
  })
  return evidence
}
