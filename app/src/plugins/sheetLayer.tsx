/* oxlint-disable lingui/no-unlocalized-strings -- window features; plugin sheet copy is English only until the feature graduates. */
/**
 * Hew's two sheets for running plugins (`HostEnv.sheets`), drawn in a React
 * root of their own, so that the editor and Shop show them the same way and
 * neither names plugin code. The sheets themselves are modal dialogs, which
 * the keymap treats as owning the keyboard.
 */

import { createElement, Fragment, type ReactElement } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { isTauri } from '../io/fileHost'
import { formatLength, getLengthUnit, parseLengthToMeters } from '../settings/units'
import { AskSheet, type AskField, type AskSheetProps } from './AskSheet'
import type { AskAnswer, AskRequest, OpenUrlRequest, PluginSheets } from './hostCore'
import { OpenUrlSheet } from './OpenUrlSheet'

/** The person's length units, read at each use. */
const appLengths: AskSheetProps['lengths'] = {
  format: (meters) => formatLength(meters),
  parse: (text) => parseLengthToMeters(text, getLengthUnit()),
}

/** Opens `url` in the person's browser. On the web it must run inside the
 *  person's click, so nothing is awaited before it. */
export function openAddress(url: string): void {
  if (isTauri) {
    void import('@tauri-apps/plugin-opener')
      .then(({ openUrl }) => openUrl(url))
      .catch(() => {
        /* best effort */
      })
  } else {
    window.open(url, '_blank', 'noopener,noreferrer')
  }
}

export interface SheetLayer {
  sheets: PluginSheets
  dispose(): void
}

export function createPluginSheets(open: (url: string) => void = openAddress): SheetLayer {
  /** The sheets on screen, the last opened last (on top). */
  const shown = new Map<number, ReactElement>()
  let box: HTMLElement | null = null
  let root: Root | null = null
  let count = 0
  const closers = new Set<() => void>()

  const render = (): void => {
    if (root === null) {
      if (shown.size === 0) return
      box = document.createElement('div')
      document.body.appendChild(box)
      root = createRoot(box)
    }
    root.render(createElement(Fragment, null, ...shown.values()))
  }

  /** One sheet, from `draw`, until it settles or `signal` aborts. */
  function show<A>(signal: AbortSignal, fallback: A, draw: (key: number, settle: (answer: A) => void) => ReactElement): Promise<A> {
    if (signal.aborted) return Promise.resolve(fallback)
    return new Promise<A>((resolve) => {
      const key = ++count
      let settled = false
      const settle = (answer: A): void => {
        if (settled) return
        settled = true
        signal.removeEventListener('abort', cancel)
        closers.delete(cancel)
        shown.delete(key)
        render()
        resolve(answer)
      }
      const cancel = (): void => settle(fallback)
      signal.addEventListener('abort', cancel)
      closers.add(cancel)
      shown.set(key, draw(key, settle))
      render()
    })
  }

  return {
    sheets: {
      ask: (request: AskRequest, signal) =>
        show<AskAnswer>(signal, { cancelled: true }, (key, settle) =>
          createElement(AskSheet, {
            key,
            pluginName: request.pluginName,
            title: request.title,
            fields: request.fields as AskField[],
            buttons: request.buttons ?? undefined,
            lengths: appLengths,
            onSubmit: (values) => settle({ values }),
            onCancel: () => settle({ cancelled: true }),
          }),
        ),
      openUrl: (request: OpenUrlRequest, signal) =>
        show<boolean>(signal, false, (key, settle) =>
          createElement(OpenUrlSheet, {
            key,
            pluginName: request.pluginName,
            url: request.url,
            onOpen: () => {
              open(request.url)
              settle(true)
            },
            onCancel: () => settle(false),
          }),
        ),
    },
    dispose() {
      for (const close of [...closers]) close()
      const old = root
      const element = box
      root = null
      box = null
      if (old === null) return
      // Not inside a render of the page's own tree, which may be what is
      // stopping the host.
      queueMicrotask(() => {
        old.unmount()
        element?.remove()
      })
    },
  }
}
