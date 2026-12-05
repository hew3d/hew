/* oxlint-disable lingui/no-unlocalized-strings -- plugin sheet copy is English only until the feature graduates, and stays out of the catalogs. */
/**
 * OpenUrlSheet: the question before `hew.ui.open_url` leaves Hew, asked every
 * time. It names the host on a line of its own, as the URL parser writes it
 * (an internationalized name in its `xn--` form), above the whole address,
 * never shortened, in a block of its own and not as a link.
 *
 * `onOpen` is called inside the click on "Open": a browser opens a tab only
 * from the person's own click, so nothing may come between them.
 */

import { useRef, type ReactElement } from 'react'
import { PluginSheet } from './PluginSheet'
import { cleanText } from './pluginText'
import { buttonStyle } from './styles'

export interface OpenUrlSheetProps {
  pluginName: string
  url: string
  onOpen: () => void
  onCancel: () => void
}

/** The address with every character that would hide or reorder part of it
 *  written as its percent code, so that none is left out of what is shown. */
function visibleUrl(url: string): string {
  return Array.from(url, (c) => {
    if (cleanText(c, 4) === c) return c
    try {
      return encodeURIComponent(c)
    } catch {
      // Half of a surrogate pair has no code of its own.
      return '�'
    }
  }).join('')
}

/** The address's host as the URL parser writes it, in ASCII. */
function hostOf(url: string): string {
  try {
    return new URL(url).hostname
  } catch {
    return ''
  }
}

export function OpenUrlSheet({ pluginName, url, onOpen, onCancel }: OpenUrlSheetProps): ReactElement {
  const cancelRef = useRef<HTMLButtonElement>(null)
  const opened = useRef(false)
  const cancel = (): void => {
    if (!opened.current) onCancel()
  }
  return (
    <PluginSheet
      pluginName={pluginName}
      heading="Open this web page?"
      cancelRef={cancelRef}
      onCancel={cancel}
      buttons={
        <>
          <button ref={cancelRef} type="button" style={buttonStyle()} onClick={cancel}>
            Cancel
          </button>
          <button
            type="button"
            style={buttonStyle(false, true)}
            onClick={() => {
              if (opened.current) return
              opened.current = true
              onOpen()
            }}
          >
            Open
          </button>
        </>
      }
    >
      <div style={{ marginTop: '8px' }}>This plugin wants to open a page on this site in your browser:</div>
      <div
        data-url-host=""
        dir="ltr"
        style={{
          marginTop: '6px',
          fontWeight: 600,
          fontSize: '14px',
          overflowWrap: 'anywhere',
          unicodeBidi: 'isolate',
        }}
      >
        {visibleUrl(hostOf(url))}
      </div>
      <div style={{ marginTop: '8px' }}>The whole address:</div>
      <code
        dir="ltr"
        style={{
          display: 'block',
          marginTop: '6px',
          padding: '8px 10px',
          background: 'var(--surface-input, #2a2a2a)',
          color: 'var(--text-primary, #eee)',
          borderRadius: '6px',
          fontFamily: 'ui-monospace, SFMono-Regular, Menlo, Consolas, monospace',
          fontSize: '12px',
          overflowWrap: 'anywhere',
          whiteSpace: 'pre-wrap',
          userSelect: 'text',
          // Every character in the order it will be sent.
          unicodeBidi: 'bidi-override',
        }}
      >
        {visibleUrl(url)}
      </code>
    </PluginSheet>
  )
}
