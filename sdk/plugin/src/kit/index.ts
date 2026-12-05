// SPDX-License-Identifier: MIT
/**
 * The UI kit of a plugin window's page: `<hew-button>`, `<hew-field>` and
 * `<hew-length-field>`. Each has an open shadow root whose parts are styled
 * only with the public theme tokens (`--hew-*`), so a theme change needs no
 * script, and layout uses logical properties, so `dir` is enough for
 * right-to-left text. The length field reads and writes lengths through the
 * page's `hew.units` and has no other channel to Hew.
 */

/** What the kit reads of the page's `hew.units`. */
export interface KitUnits {
  format(meters: number): string
  parse(text: string): number | null
  onChange(fn: () => void): () => void
}

const BASE = `
:host { font-family: var(--hew-font); font-size: var(--hew-font-size); }
:host([hidden]) { display: none; }
[hidden] { display: none; }
`

const BUTTON_STYLE = `${BASE}
:host { display: inline-block; outline: none; cursor: pointer; }
:host([disabled]) { opacity: 0.5; cursor: default; }
[part~="button"] {
  display: block; padding-block: var(--hew-space-s); padding-inline: var(--hew-space-m);
  border: 1px solid var(--hew-border-strong); border-radius: var(--hew-radius);
  background: transparent; color: var(--hew-text);
  font-family: var(--hew-font); font-size: var(--hew-font-size);
  text-align: center; user-select: none; -webkit-user-select: none; cursor: pointer;
}
:host(:hover) [part~="button"] { background: var(--hew-surface-hover); }
:host([variant="primary"]) [part~="button"] {
  background: var(--hew-accent-strong); border-color: var(--hew-accent-strong); color: var(--hew-on-accent);
}
:host([variant="danger"]) [part~="button"] { color: var(--hew-danger); border-color: var(--hew-danger); }
:host(:focus-visible) [part~="button"] { outline: 2px solid var(--hew-accent); outline-offset: 1px; }
:host([disabled]) [part~="button"] { cursor: default; }
:host([disabled]:hover:not([variant="primary"])) [part~="button"] { background: transparent; }
`

const FIELD_STYLE = `${BASE}
:host { display: block; }
[part~="label"] {
  display: block; margin-block-end: var(--hew-space-s);
  color: var(--hew-text-muted); font-size: var(--hew-font-size-small);
}
[part~="label"][hidden], [part~="message"][hidden] { display: none; }
[part~="input"] {
  box-sizing: border-box; inline-size: 100%;
  padding-block: var(--hew-space-s); padding-inline: var(--hew-space-m);
  border: 1px solid var(--hew-border-strong); border-radius: var(--hew-radius);
  background: var(--hew-surface-input); color: var(--hew-text);
  font-family: var(--hew-font); font-size: var(--hew-font-size); outline: none;
}
[part~="input"]::placeholder { color: var(--hew-text-muted); }
[part~="input"]:focus { border-color: var(--hew-accent); }
:host([disabled]) [part~="input"] { opacity: 0.5; }
[part~="message"] {
  margin-block-start: var(--hew-space-s);
  color: var(--hew-text-muted); font-size: var(--hew-font-size-small);
}
:host([invalid]) [part~="input"] { border-color: var(--hew-danger); }
:host([invalid]) [part~="message"] { color: var(--hew-danger); }
`

/** Defines the three elements. Call once in a page. */
export function defineKit(units: KitUnits): void {
  const flag = (el: Element, name: string, on: unknown): void => {
    if (on) el.setAttribute(name, '')
    else el.removeAttribute(name)
  }
  const text = (el: Element, name: string, value: unknown): void => {
    if (value === null || value === undefined) el.removeAttribute(name)
    else el.setAttribute(name, String(value))
  }
  const shadow = (host: HTMLElement, style: string, delegatesFocus: boolean): ShadowRoot => {
    const root = host.attachShadow({ mode: 'open', delegatesFocus })
    const sheet = document.createElement('style')
    sheet.textContent = style
    root.appendChild(sheet)
    return root
  }

  // ------------------------------------------------------------- button
  class HewButton extends HTMLElement {
    static observedAttributes = ['disabled']
    /** Space went down here and has not come up: its release clicks. */
    #space = false

    constructor() {
      super()
      const root = shadow(this, BUTTON_STYLE, false)
      const face = document.createElement('span')
      face.setAttribute('part', 'button')
      face.appendChild(document.createElement('slot'))
      root.appendChild(face)
      // While disabled no click gets past the element: one on its face is
      // stopped inside the shadow root, one on the element itself by the
      // first listener it has.
      const block = (e: Event): void => {
        if (!this.disabled) return
        e.preventDefault()
        e.stopImmediatePropagation()
      }
      root.addEventListener('click', block, true)
      this.addEventListener('click', block, true)
      this.addEventListener('keydown', (e) => {
        if (e.composedPath()[0] !== this || this.disabled || e.defaultPrevented) return
        if (e.key === 'Enter') {
          e.preventDefault()
          this.click()
        } else if (e.key === ' ') {
          // Keeps the page from scrolling.
          e.preventDefault()
          this.#space = true
        }
      })
      this.addEventListener('keyup', (e) => {
        if (e.key !== ' ' || !this.#space) return
        this.#space = false
        if (!this.disabled) {
          e.preventDefault()
          this.click()
        }
      })
      this.addEventListener('blur', () => {
        this.#space = false
      })
    }

    connectedCallback(): void {
      this.#reflect()
    }

    attributeChangedCallback(): void {
      if (this.isConnected) this.#reflect()
    }

    #reflect(): void {
      this.setAttribute('role', 'button')
      this.setAttribute('tabindex', this.disabled ? '-1' : '0')
      if (this.disabled) this.setAttribute('aria-disabled', 'true')
      else this.removeAttribute('aria-disabled')
    }

    override click(): void {
      if (!this.disabled) super.click()
    }

    get variant(): string {
      const value = this.getAttribute('variant')
      return value === 'primary' || value === 'danger' ? value : 'default'
    }
    set variant(value: string) {
      text(this, 'variant', value)
    }
    get disabled(): boolean {
      return this.hasAttribute('disabled')
    }
    set disabled(value: boolean) {
      flag(this, 'disabled', value)
    }
  }

  // -------------------------------------------------------------- field
  class HewField extends HTMLElement {
    static observedAttributes = ['label', 'value', 'placeholder', 'message', 'disabled', 'readonly', 'invalid']
    protected readonly box: HTMLInputElement
    readonly #label: HTMLLabelElement
    readonly #message: HTMLDivElement
    protected focused = false
    /** The text when the field took focus (what Escape brings back). */
    protected atFocus = ''
    /** The text at focus or at the last commit: what a commit compares
     *  with. */
    protected committed = ''

    constructor() {
      super()
      const root = shadow(this, FIELD_STYLE, true)
      this.#label = document.createElement('label')
      this.#label.setAttribute('part', 'label')
      this.#label.id = 'label'
      this.#label.htmlFor = 'input'
      this.#label.hidden = true
      this.box = document.createElement('input')
      this.box.type = 'text'
      this.box.id = 'input'
      this.box.setAttribute('part', 'input')
      this.box.setAttribute('aria-describedby', 'message')
      this.#message = document.createElement('div')
      this.#message.setAttribute('part', 'message')
      this.#message.id = 'message'
      this.#message.hidden = true
      root.append(this.#label, this.box, this.#message)
      this.box.addEventListener('focus', () => {
        this.focused = true
        this.atFocus = this.committed = this.box.value
        this.onFocus()
      })
      this.box.addEventListener('blur', () => {
        this.focused = false
        this.commit()
      })
      this.box.addEventListener('keydown', (e) => {
        if (e.isComposing || !this.editable()) return
        if (e.key === 'Enter') this.commit()
        else if (e.key === 'Escape') this.revert()
      })
    }

    protected editable(): boolean {
      return !this.disabled && !this.readOnly
    }

    protected onFocus(): void {}

    protected commit(): void {
      if (!this.editable() || this.box.value === this.committed) return
      this.committed = this.box.value
      this.changed()
    }

    protected revert(): void {
      this.box.value = this.committed = this.atFocus
    }

    /** `input` comes from the inner input by itself (it crosses the shadow
     *  root with this element as its target); `change` does not. */
    protected changed(): void {
      this.dispatchEvent(new Event('change', { bubbles: true, composed: true }))
    }

    protected setText(value: string): void {
      this.box.value = value
      this.committed = this.box.value
    }

    attributeChangedCallback(name: string, _old: string | null, value: string | null): void {
      switch (name) {
        case 'label':
          this.#label.textContent = value ?? ''
          this.#label.hidden = value === null || value === ''
          return
        case 'message':
          this.#message.textContent = value ?? ''
          this.#message.hidden = value === null || value === ''
          return
        case 'value':
          this.valueAttribute(value)
          return
        case 'placeholder':
          this.box.placeholder = value ?? ''
          return
        case 'disabled':
          this.box.disabled = value !== null
          return
        case 'readonly':
          this.box.readOnly = value !== null
          return
        case 'invalid':
          if (value !== null) this.box.setAttribute('aria-invalid', 'true')
          else this.box.removeAttribute('aria-invalid')
          return
      }
    }

    protected valueAttribute(value: string | null): void {
      this.setText(value ?? '')
    }

    override focus(options?: FocusOptions): void {
      if (!this.disabled) this.box.focus(options)
    }
    select(): void {
      this.box.select()
    }

    get value(): string {
      return this.box.value
    }
    set value(value: string) {
      this.setText(value === null || value === undefined ? '' : String(value))
    }
    get label(): string | null {
      return this.getAttribute('label')
    }
    set label(value: string | null) {
      text(this, 'label', value)
    }
    get placeholder(): string | null {
      return this.getAttribute('placeholder')
    }
    set placeholder(value: string | null) {
      text(this, 'placeholder', value)
    }
    get message(): string | null {
      return this.getAttribute('message')
    }
    set message(value: string | null) {
      text(this, 'message', value)
    }
    get disabled(): boolean {
      return this.hasAttribute('disabled')
    }
    set disabled(value: boolean) {
      flag(this, 'disabled', value)
    }
    get readOnly(): boolean {
      return this.hasAttribute('readonly')
    }
    set readOnly(value: boolean) {
      flag(this, 'readonly', value)
    }
    get invalid(): boolean {
      return this.hasAttribute('invalid')
    }
    set invalid(value: boolean) {
      flag(this, 'invalid', value)
    }
  }

  // ------------------------------------------------------- length field
  const finite = (value: unknown): number | null => (typeof value === 'number' && Number.isFinite(value) ? value : null)
  const attributeNumber = (value: string | null): number | null => (value === null || value.trim() === '' ? null : finite(Number(value)))

  class HewLengthField extends HewField {
    static override observedAttributes = [...HewField.observedAttributes, 'meters', 'min', 'max', 'required']
    #meters: number | null = null
    /** The units changed while the field had focus: it is written again at
     *  its next commit or Escape. */
    #stale = false
    #unsubscribe: (() => void) | null = null

    constructor() {
      super()
      // A number and its unit read left to right in every language: in a
      // right-to-left page 3' 6" or -1.5 m would otherwise be reordered.
      this.box.dir = 'ltr'
    }

    connectedCallback(): void {
      this.#unsubscribe ??= units.onChange(() => {
        if (this.focused) this.#stale = true
        // Text that was refused stays for the person to mend.
        else if (!this.invalid) this.#show()
      })
      if (!this.invalid) this.#show()
    }

    disconnectedCallback(): void {
      this.#unsubscribe?.()
      this.#unsubscribe = null
    }

    override attributeChangedCallback(name: string, old: string | null, value: string | null): void {
      if (name === 'meters') {
        this.#set(attributeNumber(value))
        return
      }
      super.attributeChangedCallback(name, old, value)
    }

    #formatted(): string {
      return this.#meters === null ? '' : units.format(this.#meters)
    }

    #show(): void {
      this.#stale = false
      this.setText(this.#formatted())
    }

    #set(meters: number | null): void {
      this.#meters = meters
      this.invalid = false
      this.#show()
    }

    protected override valueAttribute(): void {
      // The text is the length's, whatever a `value` attribute says.
    }

    protected override onFocus(): void {
      this.#stale = false
    }

    /** Takes the typed text, when it was edited and is a length in bounds. */
    protected override commit(): void {
      if (!this.editable()) return
      const typed = this.box.value
      if (typed === this.committed) {
        if (this.#stale && !this.invalid) this.#show()
        return
      }
      const empty = typed.trim() === ''
      const meters = empty ? null : finite(units.parse(typed))
      const min = this.min
      const max = this.max
      if (empty ? this.required : meters === null || (min !== null && meters < min) || (max !== null && meters > max)) {
        this.invalid = true
        return
      }
      const changed = !empty || this.#meters !== null
      this.#set(meters)
      if (changed) this.changed()
    }

    protected override revert(): void {
      this.invalid = false
      this.#show()
      this.atFocus = this.committed
    }

    override get value(): string {
      return this.box.value
    }
    /** The text is read-only for scripts: they set `meters`. */
    override set value(_value: string) {}

    get meters(): number | null {
      return this.#meters
    }
    set meters(value: unknown) {
      this.#set(finite(value))
    }
    get min(): number | null {
      return attributeNumber(this.getAttribute('min'))
    }
    set min(value: number | null) {
      text(this, 'min', value)
    }
    get max(): number | null {
      return attributeNumber(this.getAttribute('max'))
    }
    set max(value: number | null) {
      text(this, 'max', value)
    }
    get required(): boolean {
      return this.hasAttribute('required')
    }
    set required(value: boolean) {
      flag(this, 'required', value)
    }
  }

  customElements.define('hew-button', HewButton)
  customElements.define('hew-field', HewField)
  customElements.define('hew-length-field', HewLengthField)
}
