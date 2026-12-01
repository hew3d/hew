// @vitest-environment jsdom
/**
 * The viewer's chrome must not let a select-all (Cmd/Ctrl+A) with the viewer
 * focused pull its own text into a selection. Every viewer element, the part
 * card included, resolves to `user-select: none`. jsdom does not run the
 * cascade for this property, so the check reads the rules the chrome installs.
 */
import { describe, expect, it, vi } from 'vitest'
import { Chrome } from './chrome'

/** The raw text handed to `CSSStyleSheet.replaceSync`. jsdom 31 re-serializes
 *  parsed rules (it folds `-webkit-user-select` into `user-select` and expands
 *  `all: initial`), so reading the sheet back no longer shows the spelling the
 *  chrome actually installs; capture the source text instead. */
const replaceSyncSources: string[] = []
if (typeof CSSStyleSheet === 'function' && 'replaceSync' in CSSStyleSheet.prototype) {
  const original = CSSStyleSheet.prototype.replaceSync
  vi.spyOn(CSSStyleSheet.prototype, 'replaceSync').mockImplementation(function (this: CSSStyleSheet, text: string) {
    replaceSyncSources.push(text)
    return original.call(this, text)
  })
}

function installedCss(chrome: Chrome): string {
  if (replaceSyncSources.length > 0) return replaceSyncSources.join('\n')
  const fromElement = chrome.root.querySelector('style')?.textContent
  if (fromElement) return fromElement
  const sheets = (chrome.root.getRootNode() as Document).adoptedStyleSheets
  return Array.from(sheets).flatMap((s) => Array.from(s.cssRules)).map((r) => r.cssText).join('\n')
}

/** The declarations of the rule whose selector is exactly `selector`. */
function declarationsOf(css: string, selector: string): string {
  const escaped = selector.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')
  const match = new RegExp(`(?:^|\\n|\\})\\s*${escaped}\\s*\\{([^}]*)\\}`).exec(css)
  if (match === null) throw new Error(`no rule for ${selector}`)
  return match[1]
}

describe('viewer chrome text selection', () => {
  const chrome = new Chrome(
    document.body,
    { back() {}, toggleXray() {}, fit() {} },
    { hewLink: true, reducedMotion: false, yieldsToPage: false },
  )
  const css = installedCss(chrome)

  it('the part card is not selectable, in standard and WebKit spelling', () => {
    const card = declarationsOf(css, '.hewv .hewv-card')
    expect(card).toMatch(/(^|;|\s)user-select:\s*none/)
    expect(card).toMatch(/(^|;|\s)-webkit-user-select:\s*none/)
    expect(card).not.toMatch(/user-select:\s*text/)
  })

  it('the viewer root is not selectable', () => {
    const root = declarationsOf(css, '.hewv')
    expect(root).toMatch(/user-select:\s*none/)
    expect(root).toMatch(/-webkit-user-select:\s*none/)
  })

  it('no rule in the viewer style sheet makes anything selectable', () => {
    expect(css).not.toMatch(/user-select:\s*text/)
  })
})
