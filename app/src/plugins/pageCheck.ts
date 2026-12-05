/* oxlint-disable lingui/no-unlocalized-strings -- element names and selectors; nothing here is shown to a person. */
/**
 * What a plugin window's page asks for from outside its package. A window
 * loads nothing from elsewhere, so in developer mode the Plugins pane says
 * what will be missing. This is a help to an author and no boundary: it
 * reads the HTML as written, not what a script does later.
 *
 * The page is parsed by `DOMParser`, whose document runs no script and loads
 * nothing.
 */

/** The most references reported for one page. */
const MAX_REFERENCES = 50

/** An address with a host of its own: a network scheme, or protocol-relative. */
const OUTSIDE = /^(?:(?:https?|wss?|ftp|file):|[/\\]{2})/i

/** The attributes that make a page load something. A link the person follows
 *  (`a`, `area`) is not one. */
const LOADS: readonly (readonly [string, readonly string[]])[] = [
  ['script', ['src', 'href', 'xlink:href']],
  ['link', ['href']],
  ['base', ['href']],
  ['img, source', ['src']],
  ['video', ['src', 'poster']],
  ['audio, track, iframe, frame, embed, input', ['src']],
  ['object', ['data']],
  ['image, use, feImage', ['href', 'xlink:href']],
  ['body, table, td, th', ['background']],
]

/** `rel` words of a `link` that name a page and load nothing. */
const NAMING_RELS = new Set(['alternate', 'author', 'canonical', 'help', 'license', 'me', 'next', 'prev'])

const CSS_COMMENT = /\/\*[\s\S]*?\*\//g
const CSS_URL = /url\(\s*(?:"([^"]*)"|'([^']*)'|([^"')\s]+))\s*\)/gi
const CSS_IMPORT = /@import\s+(?:"([^"]*)"|'([^']*)')/gi

export function checkPluginPage(html: string): string[] {
  const page = new DOMParser().parseFromString(html, 'text/html')
  const found = new Set<string>()
  const see = (raw: string): void => {
    // As the URL parser reads it: no tabs or line breaks, ends trimmed.
    const reference = raw.replace(/[\t\n\r]/g, '').trim()
    if (found.size < MAX_REFERENCES && OUTSIDE.test(reference)) found.add(reference)
  }
  const css = (text: string): void => {
    const bare = text.replace(CSS_COMMENT, ' ')
    for (const pattern of [CSS_IMPORT, CSS_URL]) {
      for (const m of bare.matchAll(pattern)) see(m[1] ?? m[2] ?? m[3] ?? '')
    }
  }
  for (const [selector, attributes] of LOADS) {
    for (const el of page.querySelectorAll(selector)) {
      if (el.localName === 'link') {
        const rels = (el.getAttribute('rel') ?? '').toLowerCase().split(/\s+/).filter(Boolean)
        if (rels.length > 0 && rels.every((r) => NAMING_RELS.has(r))) continue
      }
      for (const name of attributes) {
        const value = el.getAttribute(name)
        if (value !== null) see(value)
      }
    }
  }
  // Each candidate of a `srcset` is an address and perhaps a size. A `data:`
  // address holds commas, so candidates are split at a comma next to space.
  for (const el of page.querySelectorAll('img[srcset], source[srcset]')) {
    for (const candidate of (el.getAttribute('srcset') ?? '').split(/,\s+|\s+,/)) see(candidate.trim().split(/\s+/)[0] ?? '')
  }
  for (const el of page.querySelectorAll('style')) css(el.textContent ?? '')
  for (const el of page.querySelectorAll('[style]')) css(el.getAttribute('style') ?? '')
  return [...found]
}
