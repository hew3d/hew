/**
 * The blocks of the 3D Mouse page. Axes: each of the device's six axes turns
 * on and off, reverses, and has its own sensitivity, with a reset once it
 * differs from its default. Buttons: the command each device button runs.
 *
 * The notice at the top shows only while the shell finds no 3D mouse
 * (`settingsList.ts` decides when).
 *
 * A device cannot be trusted to say which buttons it has, so a button is
 * added by pressing it: while the block listens it takes every press for
 * itself (`capturePresses`) and is Settings' Escape child. A press of a
 * button already listed adds nothing and highlights its card.
 */

import { useEffect, useMemo, useRef, useState } from 'react'
import { Trans, useLingui } from '@lingui/react/macro'
import moveForwardBackIcon from '../../assets/spacemouse/move-forward-back.svg?url'
import moveLeftRightIcon from '../../assets/spacemouse/move-left-right.svg?url'
import moveUpDownIcon from '../../assets/spacemouse/move-up-down.svg?url'
import rollIcon from '../../assets/spacemouse/roll.svg?url'
import spinIcon from '../../assets/spacemouse/spin.svg?url'
import tiltIcon from '../../assets/spacemouse/tilt.svg?url'
import { capturePresses } from '../../input/navigationDevice'
import { isLinux } from '../../platform'
import { isComposingKey } from '../../input/keyboard'
import { SETTINGS_ESCAPE_CHILD } from '../../settingsEscape'
import { listedCommands } from '../shortcuts'
import {
  AXIS_LABELS,
  DEFAULT_AXIS,
  MAX_SENSITIVITY,
  MIN_SENSITIVITY,
  getSpaceMouseSettings,
  setSpaceMouseSettings,
  snapSensitivity,
  subscribeSpaceMouseSettings,
  type SpaceMouseAxis,
} from '../spaceMouse'
import { getSpaceMouseButtons, setSpaceMouseButtons, subscribeSpaceMouseButtons } from '../spaceMouseButtons'
import { useViewSetting } from '../useViewSetting'
import type { BlockProps } from './blocks'
import { Icon } from './icons'
import { Button, Card, Dropdown, IconButton, MessageBar, ResetButton, Slider, Switch } from './primitives'
import './shortcuts.css'
import './spaceMouse.css'

/** In the axes' order (`AXIS_LABELS`). */
const AXIS_ICONS = [moveLeftRightIcon, moveForwardBackIcon, moveUpDownIcon, tiltIcon, rollIcon, spinIcon]

/** The sensitivity's stops: every tenth from the least to the most. */
const SENSITIVITY_STOPS = Array.from(
  { length: Math.round((MAX_SENSITIVITY - MIN_SENSITIVITY) * 10) + 1 },
  (_, i) => {
    const gain = snapSensitivity(MIN_SENSITIVITY + i / 10).toFixed(1)
    return { value: gain, label: `×${gain}` }
  },
)

const sameAxis = (a: SpaceMouseAxis, b: SpaceMouseAxis): boolean =>
  a.enabled === b.enabled && a.reversed === b.reversed && a.sensitivity === b.sensitivity

export function SpaceMouseMissingBlock({ id }: BlockProps) {
  return (
    <div id={id}>
      <MessageBar tone="warn" role="status">
        {isLinux ? (
          <Trans>No 3D mouse found. Hew reads it through spacenavd: check that it is installed and running.</Trans>
        ) : (
          <Trans>No 3D mouse found. Check that it is plugged in.</Trans>
        )}
      </MessageBar>
    </div>
  )
}

export function SpaceMouseAxesBlock({ id }: BlockProps) {
  const { t, i18n } = useLingui()
  const settings = useViewSetting(getSpaceMouseSettings, subscribeSpaceMouseSettings)
  const setAxis = (i: number, patch: Partial<SpaceMouseAxis>): void =>
    setSpaceMouseSettings({ ...settings, axes: settings.axes.map((a, k) => (k === i ? { ...a, ...patch } : a)) })

  return (
    <div className="hws-stack hws-axes" id={id}>
      {AXIS_LABELS.map((label, i) => {
        const axis = settings.axes[i]
        const name = i18n._(label)
        const base = `${id}-${i}`
        return (
          <Card
            key={i}
            id={base}
            media={<img src={AXIS_ICONS[i]} alt="" draggable={false} />}
            title={name}
            titleId={`${base}-label`}
            inline
            control={
              <>
                {!sameAxis(axis, DEFAULT_AXIS) && (
                  <ResetButton settingId={`spacemouse-axis-${i}`} name={name} onClick={() => setAxis(i, DEFAULT_AXIS)} />
                )}
                <Switch
                  id={`${base}-enabled`}
                  data-settings-part={`axis-${i}`}
                  checked={axis.enabled}
                  onChange={(enabled) => setAxis(i, { enabled })}
                  labelledBy={`${base}-label`}
                />
              </>
            }
            extra={
              <div className="hws-axisrow">
                <span className="hws-axisopt">
                  <span id={`${base}-reverse-label`}>{t`Reverse`}</span>
                  <Switch
                    id={`${base}-reverse`}
                    checked={axis.reversed}
                    disabled={!axis.enabled}
                    onChange={(reversed) => setAxis(i, { reversed })}
                    // oxlint-disable-next-line lingui/no-unlocalized-strings -- element ids
                    labelledBy={`${base}-label ${base}-reverse-label`}
                  />
                </span>
                <span className="hws-axisopt">
                  <span id={`${base}-sensitivity-label`}>{t`Sensitivity`}</span>
                  <Slider
                    id={`${base}-sensitivity`}
                    value={axis.sensitivity.toFixed(1)}
                    options={SENSITIVITY_STOPS}
                    disabled={!axis.enabled}
                    onChange={(gain) => setAxis(i, { sensitivity: snapSensitivity(Number(gain)) })}
                    // oxlint-disable-next-line lingui/no-unlocalized-strings -- element ids
                    labelledBy={`${base}-label ${base}-sensitivity-label`}
                  />
                </span>
              </div>
            }
          />
        )
      })}
    </div>
  )
}

export function SpaceMouseButtonsBlock({ id }: BlockProps) {
  const { t, i18n } = useLingui()
  const bindings = useViewSetting(getSpaceMouseButtons, subscribeSpaceMouseButtons)
  const [listening, setListening] = useState(false)
  const [flash, setFlash] = useState<number | null>(null)
  const add = useRef<HTMLButtonElement>(null)
  const prompt = useRef<HTMLSpanElement>(null)

  const commands = useMemo(
    () => listedCommands((d) => i18n._(d)),
    // `i18n.locale`: the entries carry resolved text.
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [i18n.locale],
  )

  // While listening, the next press on the device is the new button. Every
  // window hears it; only the one with the focus takes it.
  useEffect(() => {
    if (!listening) return
    prompt.current?.focus()
    const release = capturePresses((button) => {
      if (!document.hasFocus()) return
      const list = getSpaceMouseButtons()
      if (!list.some((b) => b.button === button)) setSpaceMouseButtons([...list, { button, command: '' }])
      setFlash(button)
      setListening(false)
    })
    const onKeyDown = (ev: KeyboardEvent): void => {
      // oxlint-disable-next-line lingui/no-unlocalized-strings -- KeyboardEvent.key identifier
      if (ev.key !== 'Escape' || ev.defaultPrevented || isComposingKey(ev)) return
      ev.preventDefault()
      ev.stopPropagation()
      setListening(false)
    }
    document.addEventListener('keydown', onKeyDown)
    return () => {
      release()
      document.removeEventListener('keydown', onKeyDown)
    }
  }, [listening])

  // Focus goes back to the button that started the listening.
  const wasListening = useRef(false)
  useEffect(() => {
    if (!listening && wasListening.current) add.current?.focus()
    wasListening.current = listening
  }, [listening])

  useEffect(() => {
    if (flash === null) return
    const timer = setTimeout(() => setFlash(null), 1200)
    return () => clearTimeout(timer)
  }, [flash])

  const setCommand = (button: number, command: string): void =>
    setSpaceMouseButtons(bindings.map((b) => (b.button === button ? { button, command } : b)))

  return (
    <div className="hws-stack" id={id}>
      {bindings.map(({ button, command }) => {
        const name = t`Button ${button}`
        const base = `${id}-${button}`
        const options = [
          { value: '', label: t`Choose a command…` },
          // A command this build does not list (a plugin's, a newer Hew's) stays as it is.
          ...(command !== '' && !commands.some((c) => c.id === command) ? [{ value: command, label: command }] : []),
          ...commands.map((c) => ({ value: c.id, label: c.label })),
        ]
        return (
          <div key={button} className={flash === button ? 'hws-flash' : undefined} data-settings-button={button}>
            <Card
              title={name}
              titleId={`${base}-label`}
              control={
                <>
                  <Dropdown
                    id={`${base}-command`}
                    value={command}
                    options={options}
                    onChange={(next) => setCommand(button, next)}
                    labelledBy={`${base}-label`}
                  />
                  <IconButton
                    icon="close"
                    label={t`Remove ${name}`}
                    onClick={() => {
                      setSpaceMouseButtons(bindings.filter((b) => b.button !== button))
                      add.current?.focus()
                    }}
                  />
                </>
              }
            />
          </div>
        )
      })}
      <Card
        title={t`Add a button`}
        description={t`Press it on the 3D mouse, then choose the command it runs.`}
        control={
          listening ? (
            <>
              <span ref={prompt} className="hws-rec" role="status" tabIndex={-1} {...{ [SETTINGS_ESCAPE_CHILD]: '' }}>
                <Trans>Press a button on the 3D mouse…</Trans>
              </span>
              <Button onClick={() => setListening(false)}>
                <Trans>Cancel</Trans>
              </Button>
            </>
          ) : (
            <Button ref={add} data-settings-part="add" onClick={() => setListening(true)}>
              <Icon name="plus" />
              <Trans>Add a button</Trans>
            </Button>
          )
        }
      />
    </div>
  )
}
