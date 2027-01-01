/**
 * The building blocks of the Settings page: cards, controls, popups and
 * messages. Block renderers and the shortcuts page draw with these, inside
 * the page (popups are drawn on the page element, see PageRootContext).
 *
 * Every text is the caller's, already in the current language. A control takes
 * the id of the element that names it (`labelledBy`); a Card gives its title
 * the id passed as `titleId`.
 */

import {
  createContext,
  useContext,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type ButtonHTMLAttributes,
  type CSSProperties,
  type InputHTMLAttributes,
  type KeyboardEvent as ReactKeyboardEvent,
  type ReactNode,
  type Ref,
  type RefObject,
} from 'react'
import { createPortal } from 'react-dom'
import { useLingui } from '@lingui/react/macro'
import { useIsRtl } from '../../i18n/direction'
import { focusAs, isTabKey } from '../../input/keyboard'
import { childPopupOpen } from '../../settingsEscape'
import { Icon, type IconName } from './icons'

/** The page element, where popups are drawn: they stay inside the dialog and
 *  outside every clipping or animated box. */
export const PageRootContext = createContext<HTMLElement | null>(null)

/** Which look the cards are drawn with: the Settings page, or the Mac's own
 *  windows. A Mac provider also sets `data-settings-skin="mac"` for the CSS. */
export type SettingsSkin = 'page' | 'mac'
export const SettingsSkinContext = createContext<SettingsSkin>('page')

const cx = (...names: (string | false | undefined)[]): string => names.filter(Boolean).join(' ')

// ---------------------------------------------------------------------------
// Headings and cards
// ---------------------------------------------------------------------------

export function SectionHeading({ children }: { children: ReactNode }) {
  return <h2 className="hws-section">{children}</h2>
}

export interface RowProps {
  icon?: IconName
  /** Drawn in the icon's place, for a picture of the thing itself. */
  media?: ReactNode
  title: ReactNode
  titleId?: string
  description?: ReactNode
  /** The control, at the row's inline end. */
  control?: ReactNode
  /** Keeps a small control (a switch, a chevron) beside the text when narrow. */
  inline?: boolean
  /** Under the description. */
  children?: ReactNode
}

function RowContent({ icon, media, title, titleId, description, control, children }: RowProps) {
  return (
    <>
      {media !== undefined ? (
        <span className="hws-rowicon">{media}</span>
      ) : (
        icon !== undefined && (
          <span className="hws-rowicon">
            <Icon name={icon} />
          </span>
        )
      )}
      <span className="hws-rowtext">
        <span className="hws-title" id={titleId}>{title}</span>
        {description !== undefined && <span className="hws-desc">{description}</span>}
        {children}
      </span>
      {control !== undefined && <span className="hws-rowctl">{control}</span>}
    </>
  )
}

/** A row of a card or of an expander: `className="hws-sub"` for the latter. */
export function Row({ className, ...props }: RowProps & { className?: string }) {
  return (
    <div className={cx('hws-row', props.inline && 'hws-inline', className)}>
      <RowContent {...props} />
    </div>
  )
}

/** One setting or block part on its own card. `extra` follows the row. */
export function Card({ extra, id, ...row }: RowProps & { extra?: ReactNode; id?: string }) {
  return (
    <div className="hws-card" id={id}>
      <Row {...row} />
      {extra}
    </div>
  )
}

/** A card that is one button: it opens something. The chevron points onward. */
export function ClickCard({
  id,
  onClick,
  icon,
  title,
  description,
  control,
  buttonProps,
}: {
  id?: string
  onClick(): void
  icon?: IconName
  title: ReactNode
  description?: ReactNode
  /** Shown before the chevron. */
  control?: ReactNode
  /** Further attributes of the button, `data-*` among them. */
  buttonProps?: ButtonHTMLAttributes<HTMLButtonElement> & { [data: `data-${string}`]: string | number | undefined }
}) {
  return (
    <button {...buttonProps} type="button" id={id} className="hws-card" onClick={onClick}>
      <span className="hws-row hws-inline">
        <RowContent
          icon={icon}
          title={title}
          description={description}
          control={
            <>
              {control}
              <Icon name="chevronForward" flip />
            </>
          }
        />
      </span>
    </button>
  )
}

/** A card with rows under it that open and close. Children are `Row`s with
 *  `className="hws-sub"`. A click anywhere on the header toggles it. */
export function Expander({
  id,
  open,
  onToggle,
  icon,
  title,
  titleId,
  description,
  control,
  children,
}: {
  id?: string
  open: boolean
  onToggle(open: boolean): void
  icon?: IconName
  title: ReactNode
  titleId: string
  description?: ReactNode
  control?: ReactNode
  children?: ReactNode
}) {
  return (
    <div className="hws-card" id={id}>
      {/* The chevron button is the keyboard's way in; the row takes clicks. */}
      <div
        className="hws-row hws-inline hws-expanderhead"
        onClick={(e) => {
          if ((e.target as Element).closest('button, input, select, a') === null) onToggle(!open)
        }}
      >
        <RowContent
          icon={icon}
          title={title}
          titleId={titleId}
          description={description}
          control={
            <>
              {control}
              <button
                type="button"
                className="hws-iconbtn"
                aria-expanded={open}
                aria-labelledby={titleId}
                onClick={() => onToggle(!open)}
              >
                <Icon name="chevronDown" className="hws-chevron" />
              </button>
            </>
          }
        />
      </div>
      {open && children}
    </div>
  )
}

// ---------------------------------------------------------------------------
// Buttons and messages
// ---------------------------------------------------------------------------

export function Button({
  variant = 'standard',
  className,
  ref,
  ...props
}: ButtonHTMLAttributes<HTMLButtonElement> & { variant?: 'standard' | 'accent' | 'link'; ref?: Ref<HTMLButtonElement> }) {
  const style = variant === 'link' ? 'hws-btn-link' : cx('hws-btn', variant === 'accent' && 'hws-btn-accent')
  return <button type="button" ref={ref} className={cx(style, className)} {...props} />
}

/** A button that is only an icon; `label` names it and is its tooltip. */
export function IconButton({
  icon,
  label,
  flip,
  className,
  ...props
}: ButtonHTMLAttributes<HTMLButtonElement> & { icon: IconName; label: string; flip?: boolean }) {
  return (
    <button type="button" className={cx('hws-iconbtn', className)} aria-label={label} title={label} {...props}>
      <Icon name={icon} flip={flip} />
    </button>
  )
}

/** Shown beside a setting while it differs from its default (D24). */
export function ResetButton({ settingId, name, onClick }: { settingId: string; name: string; onClick(): void }) {
  const { t } = useLingui()
  return (
    <button
      type="button"
      className="hws-iconbtn hws-reset"
      data-settings-reset={settingId}
      aria-label={t`Reset ${name} to default`}
      title={t`Reset to default`}
      onClick={onClick}
    >
      <Icon name="reset" />
    </button>
  )
}

export function MessageBar({
  tone,
  role,
  children,
  ...props
}: {
  tone: 'ok' | 'error' | 'warn'
  role?: 'status' | 'alert'
  children: ReactNode
  'data-testid'?: string
}) {
  return (
    <div className={`hws-message hws-message-${tone}`} role={role ?? (tone === 'ok' ? 'status' : 'alert')} {...props}>
      {children}
    </div>
  )
}

// ---------------------------------------------------------------------------
// Popups
// ---------------------------------------------------------------------------

/** Keeps a popup under its anchor (above it where there is no room), inside
 *  the window, and closes it on an outside press, a scroll or a resize. */
function usePopup(
  anchor: RefObject<HTMLElement | null>,
  popup: RefObject<HTMLDivElement | null>,
  open: boolean,
  close: () => void,
  matchWidth: boolean,
) {
  const rtl = useIsRtl()
  const closeRef = useRef(close)
  closeRef.current = close

  useLayoutEffect(() => {
    const el = popup.current
    const at = anchor.current?.getBoundingClientRect()
    if (!open || el === null || at === undefined) return
    if (matchWidth) el.style.minWidth = `${at.width}px`
    // Its inline ends line up with the anchor's; rects are physical.
    const start = rtl ? at.left : at.right - el.offsetWidth
    el.style.left = `${Math.max(8, Math.min(start, window.innerWidth - el.offsetWidth - 8))}px`
    let top = at.bottom + 4
    if (top + el.offsetHeight > window.innerHeight - 8) top = Math.max(8, at.top - el.offsetHeight - 4)
    el.style.top = `${top}px`
  })

  useEffect(() => {
    if (!open) return
    const outside = (e: Event): void => {
      const target = e.target as Node
      if (popup.current?.contains(target) || anchor.current?.contains(target)) return
      closeRef.current()
    }
    const resize = (): void => closeRef.current()
    document.addEventListener('pointerdown', outside, true)
    document.addEventListener('scroll', outside, true)
    window.addEventListener('resize', resize)
    return () => {
      document.removeEventListener('pointerdown', outside, true)
      document.removeEventListener('scroll', outside, true)
      window.removeEventListener('resize', resize)
    }
  }, [open, anchor, popup])
}

/** A small dialog anchored to the button that opened it. Escape, or a press
 *  outside, closes it and Escape returns focus to the anchor. Focus starts on
 *  its `[data-autofocus]` element, else its first button. */
export function Flyout({
  anchor,
  open,
  onClose,
  label,
  children,
}: {
  anchor: RefObject<HTMLElement | null>
  open: boolean
  onClose(): void
  /** The flyout's accessible name, usually its heading. */
  label: string
  children: ReactNode
}) {
  const root = useContext(PageRootContext)
  const ref = useRef<HTMLDivElement>(null)
  usePopup(anchor, ref, open, onClose, false)
  useEffect(() => {
    if (!open) return
    const el = ref.current
    ;(el?.querySelector<HTMLElement>('[data-autofocus]') ?? el?.querySelector('button'))?.focus()
  }, [open])
  const closeRef = useRef(onClose)
  closeRef.current = onClose
  // Heard on the document: focus can Tab out and leave the flyout open. Stands
  // down while the focus is in a dialog above the page, which takes the key.
  useEffect(() => {
    if (!open) return
    const escape = (e: KeyboardEvent): void => {
      if (e.key !== 'Escape' || e.defaultPrevented) return
      const at = document.activeElement
      const inPage = at === null || at === document.body || (ref.current?.contains(at) ?? false) || (root?.contains(at) ?? false)
      if (!inPage && childPopupOpen(root, document, ref.current)) return
      e.preventDefault()
      e.stopPropagation()
      closeRef.current()
      anchor.current?.focus()
    }
    document.addEventListener('keydown', escape, true)
    return () => document.removeEventListener('keydown', escape, true)
  }, [open, anchor, root])
  if (!open) return null
  return createPortal(
    <div
      ref={ref}
      className="hws-popup hws-flyout"
      role="dialog"
      aria-label={label}
    >
      {children}
    </div>,
    root ?? document.body,
  )
}

// ---------------------------------------------------------------------------
// Controls
// ---------------------------------------------------------------------------

export interface Choice {
  value: string
  label: string
}

export function Switch({
  id,
  checked,
  onChange,
  labelledBy,
  disabled,
  ...props
}: {
  id?: string
  checked: boolean
  onChange(next: boolean): void
  labelledBy: string
  disabled?: boolean
  [data: `data-${string}`]: string | undefined
}) {
  const { t } = useLingui()
  return (
    <span className="hws-toggle">
      <span className="hws-togglecap" aria-hidden="true">{checked ? t`On` : t`Off`}</span>
      <button
        {...props}
        type="button"
        role="switch"
        id={id}
        className="hws-switch"
        aria-checked={checked}
        aria-labelledby={labelledBy}
        disabled={disabled}
        onClick={() => onChange(!checked)}
      />
    </span>
  )
}

interface DropdownProps {
  id: string
  value: string
  options: readonly Choice[]
  onChange(value: string): void
  labelledBy: string
  disabled?: boolean
  /** The block part this control is, for search to land on. */
  part?: string
}

/** A choice from a list. Under the Mac skin it is the system's pop-up button,
 *  whose menu a short window cannot clip; else a combo box. */
export function Dropdown(props: DropdownProps) {
  return useContext(SettingsSkinContext) === 'mac' ? <SystemDropdown {...props} /> : <ComboBox {...props} />
}

function SystemDropdown({ id, value, options, onChange, labelledBy, disabled, part }: DropdownProps) {
  return (
    <select
      id={id}
      className="hws-btn hws-select"
      value={value}
      data-value={value}
      data-settings-part={part}
      aria-labelledby={labelledBy}
      disabled={disabled}
      onChange={(e) => onChange(e.target.value)}
    >
      {options.map((o) => (
        <option key={o.value} value={o.value}>
          {o.label}
        </option>
      ))}
    </select>
  )
}

/** A button showing the choice, and a list that opens under it. */
function ComboBox({ id, value, options, onChange, labelledBy, disabled, part }: DropdownProps) {
  const root = useContext(PageRootContext)
  const [open, setOpen] = useState(false)
  const button = useRef<HTMLButtonElement>(null)
  const list = useRef<HTMLDivElement>(null)
  usePopup(button, list, open, () => setOpen(false), true)

  useEffect(() => {
    if (!open) return
    const el = list.current
    ;(el?.querySelector<HTMLElement>('[aria-selected="true"]') ?? el?.querySelector('button'))?.focus()
  }, [open])

  const close = (): void => {
    setOpen(false)
    button.current?.focus()
  }

  const onKeyDown = (e: ReactKeyboardEvent): void => {
    if (!open) {
      // The arrows open the list; they never change the choice from here,
      // since a setting applies at once.
      if ((e.key === 'ArrowDown' || e.key === 'ArrowUp') && !e.altKey && !e.ctrlKey && !e.metaKey) {
        e.preventDefault()
        setOpen(true)
      }
      return
    }
    if (e.key === 'Escape') {
      e.preventDefault()
      e.stopPropagation()
      close()
      return
    }
    if (isTabKey(e)) {
      close()
      return
    }
    const items = [...(list.current?.querySelectorAll<HTMLElement>('[role="option"]') ?? [])]
    const at = items.indexOf(document.activeElement as HTMLElement)
    /** The next option after this one that starts with the typed letter. */
    const typed = (letter: string): number => {
      if (letter.length !== 1 || letter === ' ' || e.altKey || e.ctrlKey || e.metaKey) return -1
      const wanted = letter.toLocaleLowerCase()
      const order = items.map((_, i) => (at + 1 + i) % items.length)
      return order.find((i) => items[i]?.textContent?.trim().toLocaleLowerCase().startsWith(wanted)) ?? -1
    }
    const next =
      e.key === 'Home' ? 0
        : e.key === 'End' ? items.length - 1
          : e.key === 'ArrowDown' ? (at + 1) % items.length
            : e.key === 'ArrowUp' ? (at - 1 + items.length) % items.length
              : typed(e.key)
    if (next < 0) return
    e.preventDefault()
    e.stopPropagation()
    focusAs(items[next], true)
  }

  return (
    <>
      <button
        ref={button}
        type="button"
        role="combobox"
        id={id}
        className="hws-btn hws-combo"
        data-value={value}
        data-settings-part={part}
        aria-haspopup="listbox"
        aria-expanded={open}
        aria-labelledby={`${labelledBy} ${id}`}
        disabled={disabled}
        onClick={() => setOpen((o) => !o)}
        onKeyDown={onKeyDown}
      >
        <span>{options.find((o) => o.value === value)?.label}</span>
        <Icon name="chevronDown" />
      </button>
      {open &&
        createPortal(
          <div ref={list} className="hws-popup hws-listbox" role="listbox" aria-labelledby={labelledBy} onKeyDown={onKeyDown}>
            {options.map((o) => (
              <button
                key={o.value}
                type="button"
                role="option"
                tabIndex={-1}
                className="hws-option"
                data-value={o.value}
                aria-selected={o.value === value}
                onClick={() => {
                  close()
                  onChange(o.value)
                }}
              >
                {o.label}
              </button>
            ))}
          </div>,
          root ?? document.body,
        )}
    </>
  )
}

/** A stepped slider over `options`, in order. The input's value is the stop's
 *  index; the current stop's name sits between the two end names. */
export function Slider({
  id,
  value,
  options,
  onChange,
  labelledBy,
  disabled,
}: {
  id: string
  value: string
  options: readonly Choice[]
  onChange(value: string): void
  labelledBy: string
  disabled?: boolean
}) {
  const index = Math.max(0, options.findIndex((o) => o.value === value))
  const last = options.length - 1
  return (
    <span className="hws-slider">
      <input
        type="range"
        id={id}
        min={0}
        max={last}
        step={1}
        value={index}
        disabled={disabled}
        aria-labelledby={labelledBy}
        aria-valuetext={options[index]?.label}
        style={{ '--p': `${(index / Math.max(1, last)) * 100}%` } as CSSProperties}
        onChange={(e) => {
          const next = options[Number(e.target.value)]
          if (next !== undefined) onChange(next.value)
        }}
      />
      <span className="hws-scale" aria-hidden="true">
        <span>{options[0]?.label}</span>
        {index > 0 && index < last && <span>{options[index]?.label}</span>}
        <span>{options[last]?.label}</span>
      </span>
    </span>
  )
}

export function RadioGroup({
  id,
  value,
  options,
  onChange,
  labelledBy,
  disabled,
}: {
  id: string
  value: string
  options: readonly Choice[]
  onChange(value: string): void
  labelledBy: string
  disabled?: boolean
}) {
  const rtl = useIsRtl()
  const tabStop = options.some((o) => o.value === value) ? value : options[0]?.value
  return (
    <span
      id={id}
      className="hws-radios"
      role="radiogroup"
      aria-labelledby={labelledBy}
      onKeyDown={(e) => {
        const forward = e.key === 'ArrowDown' || e.key === (rtl ? 'ArrowLeft' : 'ArrowRight')
        const back = e.key === 'ArrowUp' || e.key === (rtl ? 'ArrowRight' : 'ArrowLeft')
        const end = e.key === 'Home' ? 0 : e.key === 'End' ? options.length - 1 : -1
        if (!forward && !back && end < 0) return
        e.preventDefault()
        const at = options.findIndex((o) => o.value === tabStop)
        const next = options[end >= 0 ? end : (at + (forward ? 1 : -1) + options.length) % options.length]
        if (next === undefined) return
        onChange(next.value)
        focusAs(e.currentTarget.querySelector<HTMLElement>(`[data-value="${next.value}"]`), true)
      }}
    >
      {options.map((o) => (
        <button
          key={o.value}
          type="button"
          role="radio"
          className="hws-radio"
          data-value={o.value}
          aria-checked={o.value === value}
          tabIndex={o.value === tabStop ? 0 : -1}
          disabled={disabled}
          onClick={() => onChange(o.value)}
        >
          <i />
          {o.label}
        </button>
      ))}
    </span>
  )
}

type InputProps = InputHTMLAttributes<HTMLInputElement> & { ref?: Ref<HTMLInputElement> }

export function TextBox({ className, ref, type = 'text', ...props }: InputProps) {
  return <input ref={ref} type={type} className={cx('hws-textbox', className)} spellCheck={false} autoComplete="off" {...props} />
}

export function PasswordBox(props: Omit<InputProps, 'type'>) {
  return <TextBox type="password" {...props} />
}
