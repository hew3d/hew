/**
 * How a section of the shared settings list is drawn, in the Settings page
 * and in the Mac window: a heading, then one wrapper per item. A plain
 * setting is a `SettingEntryCard`, a block its `BLOCK_RENDERERS` entry.
 */

import type { HTMLAttributes, ReactNode } from 'react'
import { isSettingEntry, settingDomId, type SettingsItem } from '../settingsList'
import { BLOCK_RENDERERS, type BlockProps } from './blocks'
import { SectionHeading } from './primitives'
import { SettingEntryCard } from './SettingEntryCard'

/** Fragments keep one flat column of headings and cards. */
export function SectionGroup({ heading, children }: { heading: ReactNode; children: ReactNode }) {
  return (
    <>
      {heading !== undefined && <SectionHeading>{heading}</SectionHeading>}
      {children}
    </>
  )
}

/** One item in its `data-settings-item` wrapper. Key it by the item's id.
 *  `blockProps` is what a block gets besides itself and its id; the other
 *  props go to the wrapper. */
export function SettingsItemView({
  item,
  blockProps,
  ...wrapper
}: HTMLAttributes<HTMLDivElement> & {
  item: SettingsItem
  blockProps: Omit<BlockProps, 'block' | 'id'>
  [data: `data-${string}`]: string | undefined
}) {
  let drawn: ReactNode
  if (isSettingEntry(item)) {
    drawn = <SettingEntryCard entry={item} />
  } else {
    const Block = BLOCK_RENDERERS[item.id]
    drawn = <Block {...blockProps} block={item} id={settingDomId(item.id)} />
  }
  return (
    <div data-settings-item={item.id} {...wrapper}>
      {drawn}
    </div>
  )
}
