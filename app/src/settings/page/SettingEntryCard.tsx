/**
 * One plain setting from the list, as a card with its control and, while it
 * differs from its default, a reset button. Key it by the entry's id: the
 * binding is a hook.
 */

import { useContext } from 'react'
import { useLingui } from '@lingui/react'
import { resolveText, settingDomId, type SettingEntry, type SettingId } from '../settingsList'
import { SettingText } from '../SettingText'
import type { IconName } from './icons'
import { Card, Dropdown, RadioGroup, ResetButton, SettingsSkinContext, Slider, Switch } from './primitives'

const ICONS: Record<SettingId, IconName> = {
  language: 'globe',
  'show-welcome': 'welcome',
  'auto-update': 'download',
  'units-system': 'system',
  'units-format': 'format',
  'units-decimal-mark': 'mark',
  'units-precision': 'decimal',
  'view-zoom-speed': 'wheel',
  'view-smooth-camera': 'camera',
  'view-animate-views': 'eye',
  'view-right-button-pan': 'wheel',
  'view-trackpad-navigation': 'trackpad',
  'view-tool-hints': 'hint',
  'view-tool-pointer': 'pointer',
  'view-measurements-position': 'measure',
  'editing-copies-linked': 'link',
  'editing-linked-notices': 'bell',
  'spacemouse-lock-horizon': 'horizon',
  'spacemouse-show-pivot': 'pivot',
  'spacemouse-show-crosshair': 'crosshair',
  theme: 'appearance',
  'library-check-updates': 'newer',
  'library-check-sources': 'update',
  'debug-mode': 'bug',
}

/** Puts focus on a control: the element itself, or a radio group's tab stop. */
function focusControl(domId: string): void {
  const el = document.getElementById(domId)
  const target = el?.matches('button, input, select') ? el : el?.querySelector<HTMLElement>('[tabindex="0"]')
  target?.focus({ preventScroll: true })
}

export function SettingEntryCard({ entry }: { entry: SettingEntry }) {
  // Redraws the labels when the language changes.
  useLingui()
  // The Mac skin draws plain settings without an icon.
  const mac = useContext(SettingsSkinContext) === 'mac'
  const { value, write } = entry.binding.useValue()
  const domId = settingDomId(entry.id)
  const labelId = `${domId}-label`
  const options = entry.options()
  const choices = options.map((o) => ({ value: String(o.value), label: o.label }))
  const pick = (next: string): void => {
    const option = options.find((o) => String(o.value) === next)
    if (option !== undefined) write(option.value)
  }
  const shared = { id: domId, value: String(value), options: choices, onChange: pick, labelledBy: labelId }

  const control = {
    switch: () => <Switch id={domId} checked={value === true} onChange={write} labelledBy={labelId} />,
    dropdown: () => <Dropdown {...shared} />,
    slider: () => <Slider {...shared} />,
    radio: () => <RadioGroup {...shared} />,
  }[entry.control]

  const { defaultValue } = entry
  return (
    <Card
      icon={mac ? undefined : ICONS[entry.id]}
      title={<SettingText text={entry.label} />}
      titleId={labelId}
      description={entry.description === undefined ? undefined : <SettingText text={entry.description} />}
      inline={entry.control === 'switch'}
      control={
        <>
          {defaultValue !== undefined && value !== defaultValue() && (
            <ResetButton
              settingId={entry.id}
              name={resolveText(entry.label)}
              onClick={() => {
                write(defaultValue())
                focusControl(domId)
              }}
            />
          )}
          {control()}
        </>
      }
    />
  )
}
