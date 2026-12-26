import type { Page } from '@playwright/test'

/**
 * The other half of a stubbed Open picker. The app takes the File System
 * Access path only where the browser has a save picker of its own, so a
 * stubbed `showOpenFilePicker` is never called in WebKit (or Firefox): there
 * File ▸ Open… and Import… click a real `<input type=file>`. This answers
 * that file chooser with the same file the stub hands out.
 */
export function answerFileInput(page: Page, name: string, bytes: number[]): void {
  page.on('filechooser', (chooser) => {
    void chooser.setFiles({ name, mimeType: 'application/octet-stream', buffer: Buffer.from(bytes) })
  })
}

/**
 * For specs about a file the app keeps a handle to (Save in place, Revert to
 * Saved) beside a stubbed `showOpenFilePicker`. Without a save picker the app
 * never asks for that handle, so give the browser one where it has none. It
 * answers as a canceled pick: these specs save through the handle.
 *
 * Safari has neither picker and never holds a handle, so what these specs
 * exercise there is the handle path, not Safari's.
 */
export async function offerSavePicker(page: Page): Promise<void> {
  await page.addInitScript(() => {
    const w = window as { showSaveFilePicker?: unknown }
    w.showSaveFilePicker ??= async () => {
      throw new DOMException('canceled', 'AbortError')
    }
  })
}
