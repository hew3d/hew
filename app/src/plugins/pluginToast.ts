/**
 * A toast shown for a plugin. It starts with the plugin's name, so it cannot
 * pass for Hew speaking, and the only button it can have is Hew's own Reload.
 */

import { i18n } from '@lingui/core'
import { msg } from '@lingui/core/macro'
import type { PluginToastLook, PluginToastOptions } from '../preview/pluginUiTypes'
import type { ToastAction } from '../toastActions'
import { namedToast } from './errorCopy'
import { cleanText, MAX_NAME_CHARS } from './pluginText'

const MAX_TOAST_CHARS = 200

export interface PluginToastInput {
  pluginName: string
  text: string
  kind?: 'info' | 'warning' | 'error'
  /** Given for a plugin that stopped: restarts it. */
  reload?: () => void
}

export interface PluginToast {
  message: string
  isError: boolean
  actions?: ToastAction[]
}

export function pluginToast({ pluginName, text, kind, reload }: PluginToastInput): PluginToast {
  const name = cleanText(pluginName, MAX_NAME_CHARS) || i18n._(msg`A plugin`)
  const toast: PluginToast = { message: namedToast(name, cleanText(text, MAX_TOAST_CHARS)), isError: kind === 'error' }
  if (reload !== undefined) {
    let done = false
    toast.actions = [
      {
        label: i18n._(msg`Reload`),
        run: () => {
          if (done) return
          done = true
          reload()
        },
      },
    ]
  }
  return toast
}

/**
 * A toast the plugin host asks for, as the window shows it. One a plugin
 * wrote (`from`) gets the plugin's name in front here; Hew's own words about
 * a plugin carry the name already. The only button is the host's action,
 * which runs once.
 */
export function hostToast(message: string, options: PluginToastOptions = {}): [string, PluginToastLook] {
  const { from, kind, action, announcement } = options
  if (from !== undefined) {
    const toast = pluginToast({ pluginName: from, text: message, kind, reload: action === undefined ? undefined : () => action.run() })
    return [toast.message, { isError: toast.isError, actions: toast.actions }]
  }
  let done = false
  const once = action === undefined ? undefined : [{ label: action.label, run: () => {
    if (done) return
    done = true
    action.run()
  } }]
  return [message, { isError: kind === 'error', actions: once, ...(announcement === true ? { announcement } : {}) }]
}

