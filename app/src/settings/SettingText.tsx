/** A label or description from the settings list, as a layout draws it: some
 *  descriptions carry bold words as `<0>…</0>` tags in their message. */
import { Trans } from '@lingui/react'
import type { Text } from './settingsList'

const BOLD = { 0: <strong />, 1: <strong /> }

export function SettingText({ text }: { text: Text }) {
  if (typeof text === 'string') return <>{text}</>
  return <Trans id={text.id ?? ''} message={text.message} components={BOLD} />
}
