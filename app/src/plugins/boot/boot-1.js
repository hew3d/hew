"use strict";
(() => {
  // src/focusGate.ts
  var GATED = [
    ["HTMLElement.prototype", "focus"],
    ["SVGElement.prototype", "focus"],
    ["MathMLElement.prototype", "focus"],
    ["window", "focus"],
    ["HTMLInputElement.prototype", "select"],
    ["HTMLInputElement.prototype", "setSelectionRange"],
    ["HTMLTextAreaElement.prototype", "select"],
    ["HTMLTextAreaElement.prototype", "setSelectionRange"],
    ["HTMLDialogElement.prototype", "show"],
    ["HTMLDialogElement.prototype", "showModal"]
  ];
  function gateFocus(w) {
    "use strict";
    const O = w.Object;
    const define = O.defineProperty;
    const gopd = O.getOwnPropertyDescriptor;
    const apply = w.Reflect.apply;
    const listen = w.addEventListener;
    const targetGetter = gopd(w.Event.prototype, "target")?.get;
    const targetOf = (ev) => apply(targetGetter, ev, []);
    const trusted = (ev) => ev.isTrusted === true;
    const failed = [];
    let hostOpen = false;
    let blurred = false;
    let pressed = false;
    const isOpen = () => hostOpen && !blurred || pressed;
    const ownerOf = (path) => {
      if (path === "window") return w;
      const ctor = w[path.slice(0, -".prototype".length)];
      return ctor?.prototype;
    };
    for (const [path, name] of GATED) {
      const owner = ownerOf(path);
      if (owner === void 0) continue;
      let d;
      try {
        d = gopd(owner, name);
      } catch {
        d = void 0;
      }
      if (d === void 0 || typeof d.value !== "function") {
        if (d === void 0) continue;
        failed.push(`${path}.${name}`);
        continue;
      }
      const original = d.value;
      const wrapper = {
        [name](...args) {
          if (!isOpen()) return void 0;
          return apply(original, this, args);
        }
      }[name];
      let pageOwn = null;
      const accessors = {
        get [name]() {
          return pageOwn === null ? wrapper : pageOwn.value;
        },
        set [name](value) {
          const receiver = this;
          if (receiver === owner) {
            pageOwn = { value };
            return;
          }
          define(receiver, name, { value, writable: true, enumerable: true, configurable: true });
        }
      };
      const pair = gopd(accessors, name);
      const get = pair.get;
      const set = pair.set;
      try {
        define(owner, name, { get, set, enumerable: d.enumerable, configurable: false });
      } catch {
      }
      let after;
      try {
        after = gopd(owner, name);
      } catch {
        after = void 0;
      }
      if (after === void 0 || after.configurable !== false || after.get !== get || after.set !== set || "value" in after) failed.push(`${path}.${name}`);
    }
    apply(listen, w, [
      "blur",
      (ev) => {
        if (targetOf(ev) !== w) return;
        blurred = true;
        pressed = false;
      },
      true
    ]);
    for (const type of ["pointerdown", "mousedown"]) {
      apply(listen, w, [
        type,
        (ev) => {
          if (trusted(ev)) pressed = true;
        },
        true
      ]);
    }
    apply(listen, w, [
      "focus",
      (ev) => {
        if (targetOf(ev) === w) blurred = false;
      },
      true
    ]);
    return {
      set(open) {
        hostOpen = open === true;
        blurred = false;
        if (!hostOpen) pressed = false;
      },
      open: isOpen,
      failed
    };
  }

  // src/frameLock.ts
  var BLOCKED = "blocked in a plugin frame";
  var INERT = "hewInert";
  var RTC = ["RTCPeerConnection", "webkitRTCPeerConnection", "RTCDataChannel", "RTCSessionDescription", "RTCIceCandidate"];
  var WORKERS = ["Worker", "SharedWorker"];
  function lockFrame(w) {
    "use strict";
    const O = w.Object;
    const gopd = O.getOwnPropertyDescriptor;
    const failed = [];
    const residual = [];
    const read = (f) => {
      try {
        return f();
      } catch {
        return void 0;
      }
    };
    const isObject = (v) => typeof v === "object" && v !== null || typeof v === "function";
    const bridge = read(() => gopd(w, "__TAURI_INTERNALS__")) !== void 0 || read(() => gopd(w, "isTauri")) !== void 0 || read(() => gopd(w, "ipc")) !== void 0 || read(() => w.chrome?.webview) !== void 0 || read(() => w.webkit?.messageHandlers) !== void 0;
    const inert = (kind) => {
      const f = kind === "poison" ? function blocked() {
        throw new TypeError(BLOCKED);
      } : kind === "noop" ? function noop() {
      } : function no() {
        return false;
      };
      O.defineProperty(f, INERT, { value: kind });
      O.freeze(f.prototype);
      return O.freeze(f);
    };
    const isInert = (kind) => (v) => typeof v === "function" && read(() => gopd(v, INERT)?.value) === kind;
    const isEmpty = (v) => typeof v === "object" && v !== null && O.isFrozen(v) && O.getPrototypeOf(v) === null && Reflect.ownKeys(v).length === 0;
    const lock = (obj, name, value) => {
      try {
        O.defineProperty(obj, name, { value, writable: false, enumerable: false, configurable: false });
      } catch {
      }
    };
    const fixed = (obj, name, test) => {
      const d = read(() => gopd(obj, name));
      return d !== void 0 && d.configurable === false && "value" in d && d.writable === false && test(d.value);
    };
    const ensure = (obj, name, value, test, label = name) => {
      lock(obj, name, value);
      if (!fixed(obj, name, test)) failed.push(label);
    };
    const poison = inert("poison");
    const poisoned = isInert("poison");
    for (const name of ["Headers", "fetch", "XMLHttpRequest"]) ensure(w, name, poison, poisoned);
    const nav = read(() => w.Navigator.prototype);
    if (nav !== void 0) ensure(nav, "sendBeacon", poison, poisoned, "Navigator.prototype.sendBeacon");
    for (const name of RTC) ensure(w, name, poison, poisoned);
    ensure(O.prototype, "__TAURI_TO_IPC_KEY__", void 0, (v) => v === void 0, "Object.prototype.__TAURI_TO_IPC_KEY__");
    const json = w.JSON;
    try {
      O.freeze(json);
    } catch {
    }
    ensure(w, "JSON", json, (v) => v === json && O.isFrozen(v));
    ensure(w, "alert", inert("noop"), isInert("noop"));
    ensure(w, "confirm", inert("false"), isInert("false"));
    const removeMember = (h, member) => {
      let ok = true;
      for (let o = h; o !== null && o !== O.prototype; o = O.getPrototypeOf(o)) {
        const own = read(() => gopd(o, member));
        if (own === void 0) {
          if (o === h) lock(o, member, void 0);
          continue;
        }
        if (own.configurable === true) lock(o, member, void 0);
        if (!fixed(o, member, (v) => v === void 0)) ok = false;
      }
      return ok && read(() => h[member]) === void 0;
    };
    const holder = (name, member) => {
      const empty = O.freeze(O.create(null));
      const h = read(() => w[name]);
      const removed = isObject(h) ? removeMember(h, member) : true;
      const d = read(() => gopd(w, name));
      if (d === void 0 || d.configurable === true) lock(w, name, empty);
      if (fixed(w, name, isEmpty) && removed) return;
      if (!isObject(h)) {
        failed.push(name);
        return;
      }
      if (removed) return;
      const inner = read(() => h[member]);
      if (isObject(inner)) {
        try {
          O.freeze(inner);
        } catch {
        }
        if (O.isFrozen(inner)) {
          residual.push(`${name}.${member} frozen in place`);
          return;
        }
      }
      failed.push(`${name}.${member}`);
    };
    holder("chrome", "webview");
    holder("webkit", "messageHandlers");
    for (const path of [["__TAURI_INTERNALS__"], ["__TAURI_INTERNALS__", "plugins"], ["__TAURI_EVENT_PLUGIN_INTERNALS__"]]) {
      const v = read(() => path.reduce((o, k) => o[k], w));
      if (!isObject(v)) continue;
      try {
        O.freeze(v);
      } catch {
      }
      if (!O.isFrozen(v)) failed.push(path.join("."));
    }
    return { bridge, failed, residual };
  }
  function lockWorkers(w) {
    "use strict";
    const O = w.Object;
    const failed = [];
    const f = function blocked() {
      throw new TypeError(`${BLOCKED}: a window's page cannot start a Worker; the plugin's background can`);
    };
    O.defineProperty(f, INERT, { value: "poison" });
    O.freeze(f.prototype);
    O.freeze(f);
    for (const name of WORKERS) {
      try {
        O.defineProperty(w, name, { value: f, writable: false, enumerable: false, configurable: false });
      } catch {
      }
      let d;
      try {
        d = O.getOwnPropertyDescriptor(w, name);
      } catch {
        d = void 0;
      }
      if (d === void 0 || d.configurable !== false || d.writable !== false || d.value !== f) failed.push(name);
    }
    return failed;
  }

  // src/pressCount.ts
  var PRESS_MS = 1e3;
  function pressCount() {
    let claimAt = -1;
    return {
      pointerdown(at) {
        claimAt = at;
        return true;
      },
      pointerup(touch, at) {
        if (!touch) claimAt = -1;
        else if (at !== void 0 && claimAt >= 0) claimAt = at;
      },
      end() {
        claimAt = -1;
      },
      mousedown(at) {
        const claimed = claimAt >= 0 && at - claimAt <= PRESS_MS;
        claimAt = -1;
        return !claimed;
      }
    };
  }

  // src/kit/index.ts
  var BASE = `
:host { font-family: var(--hew-font); font-size: var(--hew-font-size); }
:host([hidden]) { display: none; }
[hidden] { display: none; }
`;
  var BUTTON_STYLE = `${BASE}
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
`;
  var FIELD_STYLE = `${BASE}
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
`;
  function defineKit(units) {
    const flag = (el, name, on) => {
      if (on) el.setAttribute(name, "");
      else el.removeAttribute(name);
    };
    const text = (el, name, value) => {
      if (value === null || value === void 0) el.removeAttribute(name);
      else el.setAttribute(name, String(value));
    };
    const shadow = (host, style, delegatesFocus) => {
      const root = host.attachShadow({ mode: "open", delegatesFocus });
      const sheet = document.createElement("style");
      sheet.textContent = style;
      root.appendChild(sheet);
      return root;
    };
    class HewButton extends HTMLElement {
      static observedAttributes = ["disabled"];
      /** Space went down here and has not come up: its release clicks. */
      #space = false;
      constructor() {
        super();
        const root = shadow(this, BUTTON_STYLE, false);
        const face = document.createElement("span");
        face.setAttribute("part", "button");
        face.appendChild(document.createElement("slot"));
        root.appendChild(face);
        const block = (e) => {
          if (!this.disabled) return;
          e.preventDefault();
          e.stopImmediatePropagation();
        };
        root.addEventListener("click", block, true);
        this.addEventListener("click", block, true);
        this.addEventListener("keydown", (e) => {
          if (e.composedPath()[0] !== this || this.disabled || e.defaultPrevented) return;
          if (e.key === "Enter") {
            e.preventDefault();
            this.click();
          } else if (e.key === " ") {
            e.preventDefault();
            this.#space = true;
          }
        });
        this.addEventListener("keyup", (e) => {
          if (e.key !== " " || !this.#space) return;
          this.#space = false;
          if (!this.disabled) {
            e.preventDefault();
            this.click();
          }
        });
        this.addEventListener("blur", () => {
          this.#space = false;
        });
      }
      connectedCallback() {
        this.#reflect();
      }
      attributeChangedCallback() {
        if (this.isConnected) this.#reflect();
      }
      #reflect() {
        this.setAttribute("role", "button");
        this.setAttribute("tabindex", this.disabled ? "-1" : "0");
        if (this.disabled) this.setAttribute("aria-disabled", "true");
        else this.removeAttribute("aria-disabled");
      }
      click() {
        if (!this.disabled) super.click();
      }
      get variant() {
        const value = this.getAttribute("variant");
        return value === "primary" || value === "danger" ? value : "default";
      }
      set variant(value) {
        text(this, "variant", value);
      }
      get disabled() {
        return this.hasAttribute("disabled");
      }
      set disabled(value) {
        flag(this, "disabled", value);
      }
    }
    class HewField extends HTMLElement {
      static observedAttributes = ["label", "value", "placeholder", "message", "disabled", "readonly", "invalid"];
      box;
      #label;
      #message;
      focused = false;
      /** The text when the field took focus (what Escape brings back). */
      atFocus = "";
      /** The text at focus or at the last commit: what a commit compares
       *  with. */
      committed = "";
      constructor() {
        super();
        const root = shadow(this, FIELD_STYLE, true);
        this.#label = document.createElement("label");
        this.#label.setAttribute("part", "label");
        this.#label.id = "label";
        this.#label.htmlFor = "input";
        this.#label.hidden = true;
        this.box = document.createElement("input");
        this.box.type = "text";
        this.box.id = "input";
        this.box.setAttribute("part", "input");
        this.box.setAttribute("aria-describedby", "message");
        this.#message = document.createElement("div");
        this.#message.setAttribute("part", "message");
        this.#message.id = "message";
        this.#message.hidden = true;
        root.append(this.#label, this.box, this.#message);
        this.box.addEventListener("focus", () => {
          this.focused = true;
          this.atFocus = this.committed = this.box.value;
          this.onFocus();
        });
        this.box.addEventListener("blur", () => {
          this.focused = false;
          this.commit();
        });
        this.box.addEventListener("keydown", (e) => {
          if (e.isComposing || !this.editable()) return;
          if (e.key === "Enter") this.commit();
          else if (e.key === "Escape") this.revert();
        });
      }
      editable() {
        return !this.disabled && !this.readOnly;
      }
      onFocus() {
      }
      commit() {
        if (!this.editable() || this.box.value === this.committed) return;
        this.committed = this.box.value;
        this.changed();
      }
      revert() {
        this.box.value = this.committed = this.atFocus;
      }
      /** `input` comes from the inner input by itself (it crosses the shadow
       *  root with this element as its target); `change` does not. */
      changed() {
        this.dispatchEvent(new Event("change", { bubbles: true, composed: true }));
      }
      setText(value) {
        this.box.value = value;
        this.committed = this.box.value;
      }
      attributeChangedCallback(name, _old, value) {
        switch (name) {
          case "label":
            this.#label.textContent = value ?? "";
            this.#label.hidden = value === null || value === "";
            return;
          case "message":
            this.#message.textContent = value ?? "";
            this.#message.hidden = value === null || value === "";
            return;
          case "value":
            this.valueAttribute(value);
            return;
          case "placeholder":
            this.box.placeholder = value ?? "";
            return;
          case "disabled":
            this.box.disabled = value !== null;
            return;
          case "readonly":
            this.box.readOnly = value !== null;
            return;
          case "invalid":
            if (value !== null) this.box.setAttribute("aria-invalid", "true");
            else this.box.removeAttribute("aria-invalid");
            return;
        }
      }
      valueAttribute(value) {
        this.setText(value ?? "");
      }
      focus(options) {
        if (!this.disabled) this.box.focus(options);
      }
      select() {
        this.box.select();
      }
      get value() {
        return this.box.value;
      }
      set value(value) {
        this.setText(value === null || value === void 0 ? "" : String(value));
      }
      get label() {
        return this.getAttribute("label");
      }
      set label(value) {
        text(this, "label", value);
      }
      get placeholder() {
        return this.getAttribute("placeholder");
      }
      set placeholder(value) {
        text(this, "placeholder", value);
      }
      get message() {
        return this.getAttribute("message");
      }
      set message(value) {
        text(this, "message", value);
      }
      get disabled() {
        return this.hasAttribute("disabled");
      }
      set disabled(value) {
        flag(this, "disabled", value);
      }
      get readOnly() {
        return this.hasAttribute("readonly");
      }
      set readOnly(value) {
        flag(this, "readonly", value);
      }
      get invalid() {
        return this.hasAttribute("invalid");
      }
      set invalid(value) {
        flag(this, "invalid", value);
      }
    }
    const finite = (value) => typeof value === "number" && Number.isFinite(value) ? value : null;
    const attributeNumber = (value) => value === null || value.trim() === "" ? null : finite(Number(value));
    class HewLengthField extends HewField {
      static observedAttributes = [...HewField.observedAttributes, "meters", "min", "max", "required"];
      #meters = null;
      /** The units changed while the field had focus: it is written again at
       *  its next commit or Escape. */
      #stale = false;
      #unsubscribe = null;
      constructor() {
        super();
        this.box.dir = "ltr";
      }
      connectedCallback() {
        this.#unsubscribe ??= units.onChange(() => {
          if (this.focused) this.#stale = true;
          else if (!this.invalid) this.#show();
        });
        if (!this.invalid) this.#show();
      }
      disconnectedCallback() {
        this.#unsubscribe?.();
        this.#unsubscribe = null;
      }
      attributeChangedCallback(name, old, value) {
        if (name === "meters") {
          this.#set(attributeNumber(value));
          return;
        }
        super.attributeChangedCallback(name, old, value);
      }
      #formatted() {
        return this.#meters === null ? "" : units.format(this.#meters);
      }
      #show() {
        this.#stale = false;
        this.setText(this.#formatted());
      }
      #set(meters) {
        this.#meters = meters;
        this.invalid = false;
        this.#show();
      }
      valueAttribute() {
      }
      onFocus() {
        this.#stale = false;
      }
      /** Takes the typed text, when it was edited and is a length in bounds. */
      commit() {
        if (!this.editable()) return;
        const typed = this.box.value;
        if (typed === this.committed) {
          if (this.#stale && !this.invalid) this.#show();
          return;
        }
        const empty = typed.trim() === "";
        const meters = empty ? null : finite(units.parse(typed));
        const min = this.min;
        const max = this.max;
        if (empty ? this.required : meters === null || min !== null && meters < min || max !== null && meters > max) {
          this.invalid = true;
          return;
        }
        const changed = !empty || this.#meters !== null;
        this.#set(meters);
        if (changed) this.changed();
      }
      revert() {
        this.invalid = false;
        this.#show();
        this.atFocus = this.committed;
      }
      get value() {
        return this.box.value;
      }
      /** The text is read-only for scripts: they set `meters`. */
      set value(_value) {
      }
      get meters() {
        return this.#meters;
      }
      set meters(value) {
        this.#set(finite(value));
      }
      get min() {
        return attributeNumber(this.getAttribute("min"));
      }
      set min(value) {
        text(this, "min", value);
      }
      get max() {
        return attributeNumber(this.getAttribute("max"));
      }
      set max(value) {
        text(this, "max", value);
      }
      get required() {
        return this.hasAttribute("required");
      }
      set required(value) {
        flag(this, "required", value);
      }
    }
    customElements.define("hew-button", HewButton);
    customElements.define("hew-field", HewField);
    customElements.define("hew-length-field", HewLengthField);
  }

  // src/refusal.ts
  var HewRefusal = class extends Error {
    explanation;
    detail;
    constructor(name, explanation, detail) {
      super(explanation);
      if (!/^[a-z][a-z0-9_]{0,63}$/.test(name)) {
        throw new TypeError(`HewRefusal: "${String(name).slice(0, 80)}" is not a snake_case refusal name`);
      }
      this.name = name;
      this.explanation = String(explanation);
      this.detail = detail === void 0 ? null : detail;
    }
  };

  // src/realmState.ts
  function createRealmState(report) {
    let units = { format: "m", precision: 3, locale: "en" };
    let haveUnits = false;
    let theme = null;
    const tokens = /* @__PURE__ */ new Map();
    const unitsListeners = /* @__PURE__ */ new Set();
    const themeListeners = /* @__PURE__ */ new Set();
    const subscribe = (set, fn) => {
      if (typeof fn !== "function") throw new TypeError("a listener is a function");
      set.add(fn);
      return () => {
        set.delete(fn);
      };
    };
    const tell = (what, set, ...args) => {
      for (const fn of [...set]) {
        try {
          fn(...args);
        } catch (e) {
          report(what, e);
        }
      }
    };
    return {
      units: () => ({ ...units }),
      onUnitsChange: (fn) => subscribe(unitsListeners, fn),
      theme: () => theme,
      onThemeChange: (fn) => subscribe(themeListeners, fn),
      receiveUnits(m) {
        const changed = haveUnits && (m.format !== units.format || m.precision !== units.precision || m.locale !== units.locale);
        units = { format: m.format, precision: m.precision, locale: m.locale };
        haveUnits = true;
        if (changed) tell("a units listener", unitsListeners);
      },
      receiveTheme(m) {
        const first = theme === null;
        let changed = m.theme !== theme;
        const given = typeof m.tokens === "object" && m.tokens !== null ? m.tokens : {};
        for (const key of Object.keys(given)) {
          if (tokens.get(key) !== given[key]) {
            tokens.set(key, given[key]);
            changed = true;
          }
        }
        theme = m.theme;
        if (changed && !first) tell("a theme listener", themeListeners, m.theme);
      },
      complete: () => haveUnits && theme !== null
    };
  }

  // ../../app/src/units/numberFormat.ts
  var cache = /* @__PURE__ */ new Map();
  function formatNumberIn(locale, value, opts = {}) {
    const key = `${locale}|${opts.fractionDigits ?? ""}|${opts.maxFractionDigits ?? ""}|${opts.grouping ?? true}`;
    let nf = cache.get(key);
    if (nf === void 0) {
      const init = { useGrouping: opts.grouping ?? true };
      if (opts.fractionDigits !== void 0) {
        init.minimumFractionDigits = opts.fractionDigits;
        init.maximumFractionDigits = opts.fractionDigits;
      } else if (opts.maxFractionDigits !== void 0) {
        init.maximumFractionDigits = opts.maxFractionDigits;
      }
      nf = new Intl.NumberFormat(locale, init);
      cache.set(key, nf);
    }
    return nf.format(value);
  }

  // ../../app/src/units/lengthFormat.ts
  var LENGTH_SYSTEM_OF = {
    m: "metric",
    cm: "metric",
    mm: "metric",
    arch: "imperial",
    frac_in: "imperial",
    dec_in: "imperial"
  };
  var METERS_PER_UNIT = {
    m: 1,
    cm: 0.01,
    mm: 1e-3
  };
  var METERS_PER_INCH = 0.0254;
  var METERS_PER_FOOT = 0.3048;
  var INCHES_PER_FOOT = 12;
  var UNIT_SUFFIX = {
    m: "m",
    cm: "cm",
    mm: "mm",
    arch: "",
    // composite (feet + inches), no single suffix
    frac_in: '"',
    dec_in: '"'
  };
  var DECIMAL_PRECISIONS = ["exact", 0, 1, 2, 3, 4, 5, 6];
  var FRACTION_PRECISIONS = ["exact", "foot", 1, 2, 4, 8, 16, 32, 64];
  var PRECISION_OPTIONS = {
    m: DECIMAL_PRECISIONS,
    cm: DECIMAL_PRECISIONS,
    mm: DECIMAL_PRECISIONS,
    dec_in: DECIMAL_PRECISIONS,
    frac_in: FRACTION_PRECISIONS,
    arch: FRACTION_PRECISIONS
  };
  var DEFAULT_PRECISION = {
    m: 3,
    cm: 2,
    mm: 1,
    dec_in: 3,
    frac_in: 16,
    arch: 16
  };
  var ROUND_TRIP_METERS = 1e-6;
  var EXACT_METRIC_MAX_DECIMALS = 6;
  var EXACT_INCH_MAX_DECIMALS = 5;
  var EXACT_MAX_DENOMINATOR = 64;
  var EXACT_FRACTION_TOLERANCE_IN = 1e-6;
  function isValidPrecision(format, v) {
    return PRECISION_OPTIONS[format].includes(v);
  }
  function gcd(a, b) {
    let x = Math.abs(a);
    let y = Math.abs(b);
    while (y !== 0) {
      ;
      [x, y] = [y, x % y];
    }
    return x === 0 ? 1 : x;
  }
  function shortestDecimals(value, metersPerUnit, maxDecimals) {
    for (let d = 0; d < maxDecimals; d++) {
      const r = Math.round(value * 10 ** d) / 10 ** d;
      if (Math.abs(r - value) * metersPerUnit <= ROUND_TRIP_METERS) return d;
    }
    return maxDecimals;
  }
  function ticksToDecimalText(ticks, decimals, locale) {
    return formatNumberIn(locale, ticks / 10 ** decimals, { maxFractionDigits: decimals, grouping: false });
  }
  function exactDenominator(inches) {
    for (let den = 1; den <= EXACT_MAX_DENOMINATOR; den *= 2) {
      if (Math.abs(inches * den - Math.round(inches * den)) / den <= EXACT_FRACTION_TOLERANCE_IN) return den;
    }
    return null;
  }
  function formatLengthWith(meters, format, precision, locale) {
    const system = LENGTH_SYSTEM_OF[format];
    const p = precision !== void 0 && isValidPrecision(format, precision) ? precision : DEFAULT_PRECISION[format];
    if (system === "metric") {
      const unit = METERS_PER_UNIT[format];
      const converted = meters / unit;
      const decimals = p === "exact" ? shortestDecimals(converted, unit, EXACT_METRIC_MAX_DECIMALS) : p;
      const ticks2 = Math.round(Math.abs(converted) * 10 ** decimals);
      const rounded = ticks2 / 10 ** decimals;
      const changed2 = p !== "exact" && Math.abs(rounded * unit - Math.abs(meters)) > ROUND_TRIP_METERS;
      const sign2 = meters < 0 && ticks2 !== 0 ? "-" : "";
      return `${changed2 ? "~" : ""}${sign2}${ticksToDecimalText(ticks2, decimals, locale)} ${UNIT_SUFFIX[format]}`;
    }
    const absInches = Math.abs(meters) / METERS_PER_INCH;
    let grid;
    if (p === "exact") {
      const den = format === "dec_in" ? null : exactDenominator(absInches);
      if (den !== null) {
        grid = { perInch: EXACT_MAX_DENOMINATOR, decimals: null };
      } else {
        const decimals = shortestDecimals(absInches, METERS_PER_INCH, EXACT_INCH_MAX_DECIMALS);
        grid = { perInch: 10 ** decimals, decimals };
      }
    } else {
      grid = format === "dec_in" ? { perInch: 10 ** p, decimals: p } : { perInch: p === "foot" ? 1 : p, decimals: null };
    }
    const { perInch } = grid;
    const ticks = p === "foot" ? Math.round(absInches / INCHES_PER_FOOT) * INCHES_PER_FOOT : Math.round(absInches * perInch);
    const changed = p !== "exact" && Math.abs(ticks / perInch - absInches) * METERS_PER_INCH > ROUND_TRIP_METERS;
    const sign = meters < 0 && ticks !== 0 ? "-" : "";
    const tilde = changed ? "~" : "";
    const wholeInches = Math.floor(ticks / perInch);
    const rem = ticks - wholeInches * perInch;
    const isDec = grid.decimals !== null;
    let fracText = "";
    if (rem !== 0) {
      if (grid.decimals === null) {
        const g = gcd(rem, perInch);
        fracText = `${rem / g}/${perInch / g}`;
      } else {
        const digits = Math.round(rem * 10 ** grid.decimals / perInch);
        fracText = String(digits).padStart(grid.decimals, "0").replace(/0+$/, "");
      }
    }
    if (format === "dec_in" || format === "frac_in") {
      let body;
      if (isDec) body = formatNumberIn(locale, ticks / perInch, { maxFractionDigits: grid.decimals, grouping: false });
      else if (fracText === "") body = `${wholeInches}`;
      else body = wholeInches === 0 ? fracText : `${wholeInches}-${fracText}`;
      return `${tilde}${sign}${body}"`;
    }
    const feet = Math.floor(wholeInches / INCHES_PER_FOOT);
    const inches = wholeInches - feet * INCHES_PER_FOOT;
    const feetPart = feet > 0 ? `${feet}'` : "";
    if (feet > 0 && inches === 0 && rem === 0) return `${tilde}${sign}${feetPart}`;
    let inchesPart;
    if (isDec) {
      inchesPart = `${formatNumberIn(locale, inches + rem / perInch, { maxFractionDigits: grid.decimals, grouping: false })}"`;
    } else if (rem === 0) {
      inchesPart = `${inches}"`;
    } else if (feet === 0 && inches === 0) {
      inchesPart = `${fracText}"`;
    } else {
      inchesPart = `${inches}-${fracText}"`;
    }
    return feet === 0 ? `${tilde}${sign}${inchesPart}` : `${tilde}${sign}${feetPart} ${inchesPart}`;
  }

  // ../../app/src/units/lengthParse.ts
  var BARE_NUMBER_RE = /^-?(?:\d+\.?\d*|\.\d+)$/;
  var BARE_FRACTION_RE = /^(-)?(?:(\d+)(?:\s+|-))?(\d+)\/(\d+)$/;
  function pointDecimals(text, locale) {
    const separator = formatNumberIn(locale, 1.5, { fractionDigits: 1 }).charAt(1);
    return separator === "." ? text : text.split(separator).join(".");
  }
  function parseBareNumber(text) {
    if (BARE_NUMBER_RE.test(text)) {
      const n = parseFloat(text);
      return isFinite(n) ? n : null;
    }
    const m = BARE_FRACTION_RE.exec(text);
    if (m === null) return null;
    const den = parseFloat(m[4]);
    if (den === 0) return null;
    const value = (m[2] !== void 0 ? parseFloat(m[2]) : 0) + parseFloat(m[3]) / den;
    return m[1] !== void 0 ? -value : value;
  }
  var EXPLICIT_SUFFIX_METERS = {
    km: 1e3,
    cm: 0.01,
    mm: 1e-3,
    m: 1,
    ft: METERS_PER_FOOT,
    in: METERS_PER_INCH
  };
  var EXPLICIT_SUFFIX_RE = /^(-?(?:\d+\.?\d*|\.\d+))\s*(km|cm|mm|m|ft|in)$/i;
  var FEET_INCHES_RE = /^(?:(\d+\.?\d*|\.\d+)\s*'\s*)?(?:(?:(\d+\.?\d*|\.\d+)(?:(?:\s+|-)(\d+)\/(\d+))?|(\d+)\/(\d+))\s*"?)?\s*$/;
  function parseFeetInchesToMeters(input) {
    let trimmed = input.trim();
    let sign = 1;
    if (trimmed.startsWith("-")) {
      sign = -1;
      trimmed = trimmed.slice(1).trimStart();
    }
    const m = FEET_INCHES_RE.exec(trimmed);
    if (m === null) return null;
    const [, feetStr, inchStr, fracNumA, fracDenA, fracNumB, fracDenB] = m;
    const fracNumStr = fracNumA ?? fracNumB;
    const fracDenStr = fracDenA ?? fracDenB;
    if (feetStr === void 0 && inchStr === void 0 && fracNumStr === void 0) return null;
    const feet = feetStr !== void 0 ? parseFloat(feetStr) : 0;
    let inches = inchStr !== void 0 ? parseFloat(inchStr) : 0;
    if (fracNumStr !== void 0 && fracDenStr !== void 0) {
      const den = parseFloat(fracDenStr);
      if (den === 0) return null;
      inches += parseFloat(fracNumStr) / den;
    }
    const totalInches = feet * INCHES_PER_FOOT + inches;
    return sign * totalInches * METERS_PER_INCH;
  }
  function stripApproxPrefix(input) {
    const t = input.trim();
    return t.startsWith("~") ? t.slice(1).trimStart() : t;
  }
  function parseLengthWith(text, format, locale) {
    const trimmed = stripApproxPrefix(pointDecimals(text, locale));
    if (trimmed === "") return null;
    const suffixMatch = EXPLICIT_SUFFIX_RE.exec(trimmed);
    if (suffixMatch !== null) {
      const n = parseFloat(suffixMatch[1]);
      if (!isFinite(n)) return null;
      return n * EXPLICIT_SUFFIX_METERS[suffixMatch[2].toLowerCase()];
    }
    if (trimmed.includes("'") || trimmed.includes('"')) {
      return parseFeetInchesToMeters(trimmed);
    }
    if (format === "m" || format === "cm" || format === "mm") {
      const n = parseBareNumber(trimmed);
      if (n === null) return null;
      return n * METERS_PER_UNIT[format];
    }
    if (/^-?(?:\d+\.?\d*|\.\d+)$/.test(trimmed)) {
      const n = parseFloat(trimmed);
      return n * METERS_PER_INCH;
    }
    return parseFeetInchesToMeters(trimmed);
  }

  // ../../app/src/units/measureFormat.ts
  function areaVolumeDecimals(format, precision) {
    const p = precision !== void 0 && isValidPrecision(format, precision) ? precision : DEFAULT_PRECISION[format];
    if (typeof p === "number" && (LENGTH_SYSTEM_OF[format] === "metric" || format === "dec_in")) return p;
    return 2;
  }
  var ROUND_TRIP_AREA_VOLUME = 1e-6;
  function pickAreaVolumeUnit(locale, small, smallPerLarge, decimals, smallLabel, largeLabel) {
    const rounded = Math.round(small * 10 ** decimals) / 10 ** decimals;
    const useLarge = rounded >= smallPerLarge;
    const n = useLarge ? small / smallPerLarge : small;
    const shown = Math.round(n * 10 ** decimals) / 10 ** decimals;
    const mark = Math.abs(shown - n) > ROUND_TRIP_AREA_VOLUME ? "~" : "";
    return `${mark}${formatNumberIn(locale, n, { maxFractionDigits: decimals, grouping: false })} ${useLarge ? largeLabel : smallLabel}`;
  }
  function formatAreaWith(m2, format, precision, locale) {
    if (!Number.isFinite(m2)) return "\u2014";
    const decimals = areaVolumeDecimals(format, precision);
    if (LENGTH_SYSTEM_OF[format] === "metric") {
      return pickAreaVolumeUnit(locale, m2 * 1e4, 1e4, decimals, "cm\xB2", "m\xB2");
    }
    return pickAreaVolumeUnit(locale, m2 / (METERS_PER_INCH * METERS_PER_INCH), INCHES_PER_FOOT ** 2, decimals, "in\xB2", "ft\xB2");
  }
  function formatVolumeWith(m3, format, precision, locale) {
    if (!Number.isFinite(m3)) return "\u2014";
    const decimals = areaVolumeDecimals(format, precision);
    if (LENGTH_SYSTEM_OF[format] === "metric") {
      return pickAreaVolumeUnit(locale, m3 * 1e6, 1e6, decimals, "cm\xB3", "m\xB3");
    }
    return pickAreaVolumeUnit(locale, m3 / METERS_PER_INCH ** 3, INCHES_PER_FOOT ** 3, decimals, "in\xB3", "ft\xB3");
  }

  // ../../app/src/units/unitsApi.ts
  var NEUTRAL_LOCALE = "en";
  var FORMATTERS = { length: formatLengthWith, area: formatAreaWith, volume: formatVolumeWith };
  function formatUnits(value, state, options = {}) {
    const { kind, precision, plain } = options;
    const format = kind === "area" || kind === "volume" ? FORMATTERS[kind] : FORMATTERS.length;
    const asked = precision !== void 0 && isValidPrecision(state.format, precision) ? precision : state.precision;
    const text = format(value, state.format, asked, plain === true ? NEUTRAL_LOCALE : state.locale);
    return plain === true && text.startsWith("~") ? text.slice(1) : text;
  }
  function parseUnits(text, state) {
    const meters = parseLengthWith(text, state.format, state.locale);
    return meters !== null && Number.isFinite(meters) ? meters : null;
  }

  // src/units.ts
  function createUnits(realm) {
    return {
      format: (meters, options) => formatUnits(meters, realm.units(), options ?? {}),
      parse: (text) => parseUnits(String(text), realm.units()),
      state: () => realm.units(),
      onChange: (fn) => realm.onUnitsChange(fn)
    };
  }

  // src/protocol.ts
  var NAME = /^[A-Za-z0-9_.:-]{1,64}$/;
  var REFUSAL_NAME = /^[a-z][a-z0-9_]{0,63}$/;
  var RUNTIME_LIMITS = {
    /** Characters kept of one console argument. */
    consoleArgChars: 2e3,
    /** Console arguments kept per call. */
    consoleArgs: 16,
    /** Console calls sent per second; the rest are counted and reported once. */
    consolePerSecond: 50,
    /** Characters kept of an error message and of its stack. */
    errorMessageChars: 2e3,
    errorStackChars: 8e3,
    /** Characters kept of a progress label. */
    progressLabelChars: 200,
    /** The longest frame or reply the runtime sends, in characters. */
    frameChars: 1e6,
    /** A storage key, in UTF-8 bytes; longer keys are refused
     *  `storage_key_invalid` before anything is sent. */
    storageKeyBytes: 256,
    /** A stored value's JSON text, in characters; longer values are refused
     *  `storage_value_too_large`. With a key of at most 256 characters a set
     *  stays inside the host's 1 MiB (1,048,576 characters) per message. */
    storageValueChars: 1e6,
    /** Storage requests and file requests open at once; more wait in the
     *  runtime. */
    storageOpen: 32,
    filesOpen: 8,
    /** The longest package path asked for. */
    pathChars: 1024,
    /** Characters kept of a refusal's explanation. */
    refusalExplanationChars: 2e3,
    /** Calls a window may have in flight at once, and how long one waits:
     *  by default, and at most. */
    surfaceCallsOpen: 64,
    surfaceCallTimeoutMs: 3e4,
    surfaceCallTimeoutMaxMs: 6e5,
    /** The longest the realm waits, after `unload`, for its unload
     *  listeners and the storage writes they made before it says
     *  `unloaded`; under the host's 2 s for an idle unload. */
    unloadWaitMs: 1500
  };

  // src/surfaceRuntime.ts
  var STOPPED = "The plugin stopped, so the call has no answer.";
  function createSurfaceRuntime(env) {
    const port = env.port;
    const postToPort = port.postMessage.bind(port);
    const listenToPort = port.addEventListener.bind(port);
    const startPort = port.start.bind(port);
    const apply = Reflect.apply;
    const dataGetter = typeof MessageEvent === "function" ? Object.getOwnPropertyDescriptor(MessageEvent.prototype, "data")?.get : void 0;
    const parse = JSON.parse;
    const dataOf = (ev) => {
      if (dataGetter !== void 0) {
        try {
          return apply(dataGetter, ev, []);
        } catch {
        }
      }
      return ev.data;
    };
    const describe = (e) => {
      try {
        if (e instanceof Error) return { message: `${e.name}: ${e.message}`, stack: e.stack };
        return { message: String(e), stack: void 0 };
      } catch {
        return { message: "a value that could not be read", stack: void 0 };
      }
    };
    const report = (what, e) => {
      const { message, stack } = describe(e);
      env.reportError(`${what} threw: ${message}`, stack);
    };
    const state = createRealmState(report);
    const readParams = (text) => {
      try {
        return parse(text);
      } catch {
        return {};
      }
    };
    let params = readParams(env.window.params);
    const paramsListeners = /* @__PURE__ */ new Set();
    const eventListeners = /* @__PURE__ */ new Map();
    const pending = /* @__PURE__ */ new Map();
    let lastId = 0;
    let stopped = false;
    const settle = (id) => {
      const entry = pending.get(id);
      if (entry !== void 0) {
        pending.delete(id);
        clearTimeout(entry.timer);
      }
      return entry;
    };
    const onPort = (ev) => {
      const m = dataOf(ev);
      if (m === null || typeof m !== "object") return;
      if (m.t === "reply") {
        const entry = typeof m.id === "number" ? settle(m.id) : void 0;
        if (entry === void 0) return;
        if (m.ok === true) {
          entry.resolve(m.value);
          return;
        }
        const error = m.error ?? {};
        const name = typeof error.name === "string" && REFUSAL_NAME.test(error.name) ? error.name : "handler_failed";
        entry.reject(new HewRefusal(name, typeof error.message === "string" ? error.message : "The call failed.", error.detail));
        return;
      }
      if (m.t === "event" && typeof m.name === "string") {
        for (const fn of [...eventListeners.get(m.name) ?? []]) {
          try {
            fn(m.data);
          } catch (e) {
            report(`a listener for ${m.name}`, e);
          }
        }
      }
    };
    const call = (name, callParams, opts) => new Promise((resolve, reject) => {
      const refused = (refusal, explanation) => reject(new HewRefusal(refusal, explanation));
      if (stopped) return refused("background_stopped", STOPPED);
      const timeout = opts?.timeout_ms ?? RUNTIME_LIMITS.surfaceCallTimeoutMs;
      const transfer = opts?.transfer ?? [];
      if (typeof name !== "string" || !NAME.test(name)) return refused("invalid_call", "That is not a call name.");
      if (!Number.isInteger(timeout) || timeout < 1 || timeout > RUNTIME_LIMITS.surfaceCallTimeoutMaxMs) {
        return refused("invalid_call", `timeout_ms is a whole number from 1 to ${RUNTIME_LIMITS.surfaceCallTimeoutMaxMs}.`);
      }
      if (!Array.isArray(transfer)) return refused("invalid_call", "transfer is a list of ArrayBuffers.");
      if (pending.size >= RUNTIME_LIMITS.surfaceCallsOpen) {
        return refused("too_many_calls", `A window may have at most ${RUNTIME_LIMITS.surfaceCallsOpen} calls at once.`);
      }
      const id = ++lastId;
      try {
        postToPort({ t: "call", id, name, params: callParams }, transfer);
      } catch (e) {
        return refused("invalid_call", `The call could not be sent: ${describe(e).message}`);
      }
      const timer = setTimeout(() => {
        if (settle(id) === void 0) return;
        postToPort({ t: "cancel", id }, []);
        refused("timeout", `The plugin did not answer within ${timeout} ms.`);
      }, timeout);
      pending.set(id, { resolve, reject, timer });
    });
    const subscribe = (set, fn) => {
      if (typeof fn !== "function") throw new TypeError("a listener is a function");
      set.add(fn);
      return () => {
        set.delete(fn);
      };
    };
    const hew = {
      plugin: { id: env.plugin.id, version: env.plugin.version },
      window: {
        id: env.window.id,
        get params() {
          return params;
        },
        onParams: (fn) => subscribe(paramsListeners, fn)
      },
      background: {
        call,
        on(event, fn) {
          if (typeof event !== "string" || !NAME.test(event)) throw new TypeError('an event name is 1 to 64 of letters, digits, "_", ".", ":" and "-"');
          let set = eventListeners.get(event);
          if (set === void 0) {
            set = /* @__PURE__ */ new Set();
            eventListeners.set(event, set);
          }
          return subscribe(set, fn);
        }
      },
      units: createUnits(state),
      get theme() {
        return state.theme() ?? "dark";
      },
      onThemeChange: (fn) => state.onThemeChange(fn)
    };
    let started = false;
    return {
      hew,
      receive(message) {
        switch (message.t) {
          case "units":
            state.receiveUnits(message);
            return;
          case "theme":
            state.receiveTheme(message);
            return;
          case "params": {
            if (typeof message.params !== "string") return;
            params = readParams(message.params);
            for (const fn of [...paramsListeners]) {
              try {
                fn(params);
              } catch (e) {
                report("a params listener", e);
              }
            }
            return;
          }
          case "stopped": {
            stopped = true;
            for (const id of [...pending.keys()]) settle(id)?.reject(new HewRefusal("background_stopped", STOPPED));
            return;
          }
        }
      },
      start() {
        if (started) return;
        started = true;
        listenToPort("message", onPort);
        startPort();
      }
    };
  }

  // src/surface.ts
  var MAX_FILES = 256;
  var MAX_BYTES = 64 << 20;
  var PATHS_PER_REQUEST = 16;
  var REQUESTS_OPEN = 8;
  var UNITS_WAIT_MS = 1e3;
  var ERRORS_PER_SECOND = 10;
  var ERROR_MESSAGE_CHARS = 4096;
  var ERROR_STACK_CHARS = 16384;
  var URL_CHARS = 2048;
  var PATH_CHARS = 1024;
  var KEY_CHARS = 32;
  var KEPT_KEYS = ["Shift", "Control", "Alt", "Meta", "AltGraph", "CapsLock", "Enter", "Tab", "ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight"];
  var RTL = ["ar", "fa", "he", "ur"];
  var IMAGE_TYPES = {
    png: "image/png",
    jpg: "image/jpeg",
    jpeg: "image/jpeg",
    gif: "image/gif",
    webp: "image/webp",
    svg: "image/svg+xml",
    woff: "font/woff",
    woff2: "font/woff2",
    ttf: "font/ttf",
    otf: "font/otf"
  };
  var HTML_NS = "http://www.w3.org/1999/xhtml";
  var SVG_NS = "http://www.w3.org/2000/svg";
  var XLINK_NS = "http://www.w3.org/1999/xlink";
  function bootSurface(nonce, refused = null, focusGate = null) {
    const W = window;
    const D = document;
    const O = Object;
    const FP = Function.prototype;
    const uncurry = FP.bind.bind(FP.call);
    const getter = (proto, name) => {
      const d = O.getOwnPropertyDescriptor(proto, name);
      if (d === void 0 || d.get === void 0) throw new Error(`no ${name}`);
      return uncurry(d.get);
    };
    const method = (proto, name) => uncurry(proto[name]);
    const maybeGetter = (proto, name) => {
      try {
        return getter(proto, name);
      } catch {
        return () => null;
      }
    };
    const post = method(MessagePort.prototype, "postMessage");
    const startPort = method(MessagePort.prototype, "start");
    const listen = method(EventTarget.prototype, "addEventListener");
    const unlisten = method(EventTarget.prototype, "removeEventListener");
    const preventDefault = method(Event.prototype, "preventDefault");
    const composedPath = method(Event.prototype, "composedPath");
    const messageData = getter(MessageEvent.prototype, "data");
    const messagePorts = getter(MessageEvent.prototype, "ports");
    const messageSource = getter(MessageEvent.prototype, "source");
    const errorMessage = getter(ErrorEvent.prototype, "message");
    const errorError = getter(ErrorEvent.prototype, "error");
    const rejectionReason = maybeGetter(globalThis.PromiseRejectionEvent?.prototype ?? {}, "reason");
    const relatedTarget = getter(FocusEvent.prototype, "relatedTarget");
    const kb = (name) => getter(KeyboardEvent.prototype, name);
    const keyOf = kb("key");
    const codeOf = kb("code");
    const keyCodeOf = kb("keyCode");
    const altOf = kb("altKey");
    const ctrlOf = kb("ctrlKey");
    const metaOf = kb("metaKey");
    const shiftOf = kb("shiftKey");
    const repeatOf = kb("repeat");
    const composingOf = kb("isComposing");
    const pointerTypeOf = maybeGetter(PointerEvent.prototype, "pointerType");
    const timeStampOf = getter(Event.prototype, "timeStamp");
    const nodeType = getter(Node.prototype, "nodeType");
    const parentNode = getter(Node.prototype, "parentNode");
    const replaceChild = method(Node.prototype, "replaceChild");
    const localName = getter(Element.prototype, "localName");
    const namespaceURI = getter(Element.prototype, "namespaceURI");
    const getAttribute = method(Element.prototype, "getAttribute");
    const getAttributeNS = method(Element.prototype, "getAttributeNS");
    const hasAttribute = method(Element.prototype, "hasAttribute");
    const setAttribute = method(Element.prototype, "setAttribute");
    const scrollIntoView = method(Element.prototype, "scrollIntoView");
    const shadowRoot = getter(Element.prototype, "shadowRoot");
    const isContentEditable = getter(HTMLElement.prototype, "isContentEditable");
    const createElement = method(Document.prototype, "createElement");
    const getElementById = method(Document.prototype, "getElementById");
    const getElementsByName = method(Document.prototype, "getElementsByName");
    const execCommand = method(Document.prototype, "execCommand");
    const activeElement = getter(Document.prototype, "activeElement");
    const shadowActive = maybeGetter(ShadowRoot.prototype, "activeElement");
    const readyState = getter(Document.prototype, "readyState");
    const documentElement = getter(Document.prototype, "documentElement");
    const styleOf = getter(HTMLElement.prototype, "style");
    const setProperty = method(CSSStyleDeclaration.prototype, "setProperty");
    const strSlice = method(String.prototype, "slice");
    const strIndexOf = method(String.prototype, "indexOf");
    const strLower = method(String.prototype, "toLowerCase");
    const charCode = method(String.prototype, "charCodeAt");
    const keysOf = O.keys;
    const hasOwn = method(O.prototype, "hasOwnProperty");
    const toText = String;
    const hasFocus = method(Document.prototype, "hasFocus");
    const attachShadow = method(Element.prototype, "attachShadow");
    const rootsGet = method(WeakMap.prototype, "get");
    const rootsSet = method(WeakMap.prototype, "set");
    const templateContent = getter(HTMLTemplateElement.prototype, "content");
    const setInnerHTML = (() => {
      const d = O.getOwnPropertyDescriptor(Element.prototype, "innerHTML");
      if (d === void 0 || d.set === void 0) throw new Error("no innerHTML");
      return uncurry(d.set);
    })();
    const fragmentQuery = method(DocumentFragment.prototype, "querySelectorAll");
    const listLength = getter(NodeList.prototype, "length");
    const NotSupported = DOMException;
    const Observer = MutationObserver;
    const observe = method(MutationObserver.prototype, "observe");
    const scrollTo = uncurry(W.scrollTo);
    const BlobOf = Blob;
    const createObjectURL = FP.bind.call(URL.createObjectURL, URL);
    const revokeObjectURL = FP.bind.call(URL.revokeObjectURL, URL);
    const now = Date.now;
    const later = FP.bind.call(W.setTimeout, W);
    const decode = decodeURIComponent;
    const parent = W.parent;
    let port = null;
    let started = false;
    let ready = false;
    let runtime = null;
    let waiting = null;
    let haveUnits = false;
    let haveTheme = false;
    let lastFocus = false;
    let nativeMenuChords = false;
    let commandKey = "ctrl";
    const errors = Array.from({ length: ERRORS_PER_SECOND }, () => -Infinity);
    let errorHead = 0;
    let nextFileId = 0;
    const fileWaiters = /* @__PURE__ */ new Map();
    const send = (message) => {
      if (port === null) return;
      try {
        post(port, message);
      } catch {
      }
    };
    const element = (node) => {
      try {
        return node !== null && node !== void 0 && nodeType(node) === 1 ? node : null;
      } catch {
        return null;
      }
    };
    const editable = (node) => {
      const el = element(node);
      if (el === null) return false;
      try {
        const name = localName(el);
        if (namespaceURI(el) === HTML_NS && (name === "input" || name === "textarea" || name === "select")) return true;
        return isContentEditable(el) === true;
      } catch {
        return false;
      }
    };
    const buttonLike = (node) => {
      const el = element(node);
      if (el === null) return false;
      try {
        const name = localName(el);
        if (name === "hew-button") return true;
        if (namespaceURI(el) === HTML_NS && (name === "button" || name === "summary" || name === "a" && hasAttribute(el, "href") === true)) return true;
        return getAttribute(el, "role") === "button";
      } catch {
        return false;
      }
    };
    const roots = /* @__PURE__ */ new WeakMap();
    const rootOf = (el) => {
      try {
        const open = shadowRoot(el);
        if (open !== null) return open;
        return rootsGet(roots, el) ?? null;
      } catch {
        return null;
      }
    };
    const focused = () => {
      let el = element(activeElement(D));
      for (let i = 0; el !== null && i < 32; i++) {
        const root = rootOf(el);
        const inner = root === null ? null : element(shadowActive(root));
        if (inner === null) break;
        el = inner;
      }
      return el;
    };
    const reportFocus = (value) => {
      if (value === lastFocus) return;
      lastFocus = value;
      send({ t: "focus", editable: value });
    };
    const refreshFocus = () => {
      let value = false;
      try {
        value = hasFocus(D) === true && editable(focused());
      } catch {
        value = false;
      }
      reportFocus(value);
    };
    const watching = { childList: true, subtree: true, attributes: true, attributeFilter: ["contenteditable"] };
    const watch = (node) => {
      try {
        observe(new Observer(refreshFocus), node, watching);
      } catch {
      }
    };
    const firstOnPath = (ev) => {
      try {
        const path = composedPath(ev);
        return path.length > 0 ? path[0] : null;
      } catch {
        return null;
      }
    };
    const reportError = (message, stack) => {
      const t = now();
      if (t - errors[errorHead] < 1e3) return;
      errors[errorHead] = t;
      errorHead = (errorHead + 1) % ERRORS_PER_SECOND;
      const text = strSlice(typeof message === "string" ? message : "the page failed", 0, ERROR_MESSAGE_CHARS);
      send(typeof stack === "string" ? { t: "error", message: text, stack: strSlice(stack, 0, ERROR_STACK_CHARS) } : { t: "error", message: text });
    };
    const textOf = (value) => {
      try {
        if (typeof value === "string") return value;
        const text = toText(value);
        return typeof text === "string" ? text : "a value that could not be read";
      } catch {
        return "a value that could not be read";
      }
    };
    const stackOf = (value) => {
      try {
        const stack = value?.stack;
        return typeof stack === "string" ? stack : void 0;
      } catch {
        return void 0;
      }
    };
    const linkOf = (ev) => {
      let path;
      try {
        path = composedPath(ev);
      } catch {
        return null;
      }
      for (let i = 0; i < path.length; i++) {
        const el = element(path[i]);
        if (el === null) continue;
        try {
          const name = localName(el);
          const ns = namespaceURI(el);
          if (ns === HTML_NS && (name === "a" || name === "area") && hasAttribute(el, "href") === true) return getAttribute(el, "href");
          if (ns === SVG_NS && name === "a") {
            if (hasAttribute(el, "href") === true) return getAttribute(el, "href");
            const x = getAttributeNS(el, XLINK_NS, "href");
            if (x !== null) return x;
          }
        } catch {
        }
      }
      return null;
    };
    const webLink = (href) => {
      const head = strLower(strSlice(href, 0, 8));
      return strSlice(head, 0, 7) === "http://" || head === "https://";
    };
    const scrollToFragment = (fragment) => {
      let id = fragment;
      try {
        id = decode(fragment);
      } catch {
      }
      const byId = id === "" ? null : getElementById(D, id);
      if (byId !== null) {
        scrollIntoView(byId);
        return;
      }
      if (id === "" || strLower(id) === "top") {
        scrollTo(W, 0, 0);
        return;
      }
      const named = getElementsByName(D, id);
      for (let i = 0; i < named.length; i++) {
        const el = named[i];
        if (localName(el) === "a") {
          scrollIntoView(el);
          return;
        }
      }
    };
    const capture = { capture: true };
    const watchRoot = (root) => {
      listen(root, "focusin", refreshFocus, capture);
      listen(root, "focusout", refreshFocus, capture);
      watch(root);
    };
    const shadowWrapper = {
      attachShadow(init) {
        const root = attachShadow(this, init);
        rootsSet(roots, this, root);
        watchRoot(root);
        return root;
      }
    }.attachShadow;
    try {
      O.defineProperty(Element.prototype, "attachShadow", { value: shadowWrapper, writable: true, enumerable: true, configurable: true });
    } catch {
    }
    const closedMarkup = (text) => {
      if (strIndexOf(strLower(text), "shadowrootmode") < 0) return false;
      const probe = createElement(D, "template");
      setInnerHTML(probe, text);
      return closedIn(templateContent(probe), 0);
    };
    const closedIn = (fragment, depth) => {
      if (depth > 512) return true;
      const found = fragmentQuery(fragment, "template");
      const count = listLength(found);
      for (let i = 0; i < count; i++) {
        if (namespaceURI(found[i]) !== HTML_NS) continue;
        const mode = getAttribute(found[i], "shadowrootmode");
        if (mode !== null && strLower(mode) === "closed") return true;
        if (closedIn(templateContent(found[i]), depth + 1)) return true;
      }
      return false;
    };
    const guardMarkup = (owner, name) => {
      const d = O.getOwnPropertyDescriptor(owner, name);
      if (d === void 0 || typeof d.value !== "function") return;
      const original = uncurry(d.value);
      const wrapper = {
        [name](html, options) {
          const text = toText(html);
          if (closedMarkup(text)) {
            throw new NotSupported('a closed shadow root made from markup is not available in a Hew window; use attachShadow({ mode: "closed" })', "NotSupportedError");
          }
          return original(this, text, options);
        }
      }[name];
      try {
        O.defineProperty(owner, name, { value: wrapper, writable: d.writable, enumerable: d.enumerable, configurable: d.configurable });
      } catch {
      }
    };
    guardMarkup(Element.prototype, "setHTMLUnsafe");
    guardMarkup(ShadowRoot.prototype, "setHTMLUnsafe");
    guardMarkup(Document, "parseHTMLUnsafe");
    guardMarkup(Element.prototype, "setHTML");
    guardMarkup(ShadowRoot.prototype, "setHTML");
    guardMarkup(Document, "parseHTML");
    watch(D);
    const presses = pressCount();
    listen(W, "pointerdown", (ev) => {
      if (ev.isTrusted && presses.pointerdown(timeStampOf(ev))) send({ t: "user_activation", kind: "pointer" });
    }, capture);
    listen(W, "pointerup", (ev) => {
      if (ev.isTrusted) presses.pointerup(pointerTypeOf(ev) === "touch", timeStampOf(ev));
    }, capture);
    listen(W, "pointercancel", (ev) => {
      if (ev.isTrusted) presses.end();
    }, capture);
    listen(W, "click", (ev) => {
      if (ev.isTrusted) presses.end();
    }, capture);
    listen(W, "mousedown", (ev) => {
      if (ev.isTrusted && presses.mousedown(timeStampOf(ev))) send({ t: "user_activation", kind: "pointer" });
    }, capture);
    listen(W, "keydown", (ev) => {
      if (!ev.isTrusted) return;
      const key = keyOf(ev);
      const code = codeOf(ev);
      const repeat = repeatOf(ev) === true;
      const composing = composingOf(ev) === true;
      if (!repeat) send({ t: "user_activation", kind: "key" });
      if (key === "Escape") {
        if (!composing) send({ t: "escape" });
        return;
      }
      refreshFocus();
      const target = firstOnPath(ev);
      const inner = focused();
      if (editable(target) || editable(inner)) return;
      for (let i = 0; i < KEPT_KEYS.length; i++) if (KEPT_KEYS[i] === key) return;
      if (key.length === 1 && key >= "0" && key <= "9") return;
      if (strSlice(code, 0, 5) === "Digit" || strSlice(code, 0, 6) === "Numpad") return;
      if (key === " " && (buttonLike(target) || buttonLike(inner))) return;
      const ctrl = ctrlOf(ev) === true;
      const meta = metaOf(ev) === true;
      if (commandKey === "meta" ? meta : ctrl) {
        if (nativeMenuChords) return;
        preventDefault(ev);
      }
      if (key.length < 1 || key.length > KEY_CHARS || code.length > KEY_CHARS) return;
      const keyCode = keyCodeOf(ev);
      send({
        t: "key_forward",
        key,
        code,
        keyCode: keyCode >= 0 && keyCode <= 65535 && keyCode % 1 === 0 ? keyCode : 0,
        alt: altOf(ev) === true,
        ctrl,
        meta,
        shift: shiftOf(ev) === true,
        repeat,
        isComposing: composing
      });
    }, capture);
    listen(W, "focusin", refreshFocus, capture);
    listen(W, "focusout", (ev) => {
      let next = null;
      try {
        next = relatedTarget(ev);
      } catch {
      }
      if (next === null) refreshFocus();
    }, capture);
    listen(W, "blur", (ev) => {
      if (firstOnPath(ev) === W) reportFocus(false);
    }, capture);
    listen(W, "focus", (ev) => {
      if (firstOnPath(ev) === W) refreshFocus();
    }, capture);
    for (const type of ["contextmenu", "dragover", "drop"]) listen(W, type, (ev) => preventDefault(ev), capture);
    listen(W, "click", (ev) => {
      const href = linkOf(ev);
      if (href === null) return;
      preventDefault(ev);
      if (strSlice(href, 0, 1) === "#") scrollToFragment(strSlice(href, 1));
      else if (ev.isTrusted && webLink(href) && href.length <= URL_CHARS) send({ t: "open_url", url: href });
    }, capture);
    listen(W, "pagehide", (ev) => {
      if (ev.isTrusted) send({ t: "pagehide" });
    }, capture);
    listen(W, "error", (ev) => {
      if (!ev.isTrusted) return;
      let message = "the page failed";
      let stack;
      try {
        message = textOf(errorMessage(ev)) || message;
        stack = stackOf(errorError(ev));
      } catch {
        return;
      }
      reportError(message, stack);
    }, capture);
    listen(W, "unhandledrejection", (ev) => {
      if (!ev.isTrusted) return;
      let reason;
      try {
        reason = rejectionReason(ev);
      } catch {
        return;
      }
      reportError(`an unhandled promise rejection: ${textOf(reason)}`, stackOf(reason));
    }, capture);
    const applyUnits = (m) => {
      const root = documentElement(D);
      const locale = m.locale;
      setAttribute(root, "lang", locale);
      let end = strIndexOf(locale, "-");
      const underscore = strIndexOf(locale, "_");
      if (end < 0 || underscore >= 0 && underscore < end) end = underscore;
      const primary = strLower(end < 0 ? locale : strSlice(locale, 0, end));
      let rtl = false;
      for (let i = 0; i < RTL.length; i++) if (RTL[i] === primary) rtl = true;
      setAttribute(root, "dir", rtl ? "rtl" : "ltr");
    };
    const tokenName = (key) => {
      if (key.length < 7 || key.length > 70 || strSlice(key, 0, 6) !== "--hew-") return false;
      for (let i = 6; i < key.length; i++) {
        const c = charCode(key, i);
        if (!(c >= 97 && c <= 122 || c >= 48 && c <= 57 || c === 45)) return false;
      }
      return true;
    };
    const applyTheme = (m) => {
      const style = styleOf(documentElement(D));
      const keys = keysOf(m.tokens);
      for (let i = 0; i < keys.length; i++) {
        const key = keys[i];
        const value = m.tokens[key];
        if (tokenName(key) && typeof value === "string") setProperty(style, key, value);
      }
      const theme = m.theme === "light" ? "light" : "dark";
      setProperty(style, "color-scheme", theme);
      setAttribute(documentElement(D), "data-hew-theme", theme);
    };
    const EDIT_COMMANDS = {
      cut: "cut",
      copy: "copy",
      select_all: "selectAll",
      delete: "delete",
      undo: "undo",
      redo: "redo"
    };
    const field = (m, key) => hasOwn(m, key) === true ? m[key] : void 0;
    const applyEdit = (m) => {
      if (!editable(focused())) return;
      const name = field(m, "command");
      if (name === "paste") {
        const text = field(m, "text");
        if (typeof text === "string") execCommand(D, "insertText", false, text);
        return;
      }
      const command = typeof name === "string" && hasOwn(EDIT_COMMANDS, name) === true ? EDIT_COMMANDS[name] : void 0;
      if (command !== void 0) execCommand(D, command, false);
    };
    const onHost = (ev) => {
      const data = messageData(ev);
      if (data === null || typeof data !== "object") return;
      const m = {
        t: field(data, "t"),
        n: field(data, "n"),
        html: field(data, "html"),
        path: field(data, "path"),
        native_menu_chords: field(data, "native_menu_chords"),
        command_key: field(data, "command_key"),
        plugin: field(data, "plugin"),
        version: field(data, "version"),
        window: field(data, "window"),
        params: field(data, "params"),
        locale: field(data, "locale"),
        theme: field(data, "theme"),
        tokens: field(data, "tokens"),
        id: field(data, "id"),
        entries: field(data, "entries"),
        missing: field(data, "missing"),
        open: field(data, "open")
      };
      switch (m.t) {
        case "ping":
          if (typeof m.n === "number") send({ t: "pong", n: m.n });
          return;
        case "input":
          focusGate?.set(m.open === true);
          return;
        case "surface_start": {
          if (started || !(m.html instanceof ArrayBuffer) || typeof m.path !== "string") return;
          const ports = messagePorts(ev);
          if (ports.length !== 1) return;
          started = true;
          nativeMenuChords = m.native_menu_chords === true;
          commandKey = m.command_key === "meta" ? "meta" : "ctrl";
          if (refused !== null) {
            fail(refused);
            return;
          }
          const text = (value) => typeof value === "string" ? value : "";
          runtime = createSurfaceRuntime({
            plugin: { id: text(m.plugin), version: text(m.version) },
            window: { id: text(m.window), params: text(m.params) },
            port: ports[0],
            reportError
          });
          const html = m.html;
          const path = m.path;
          waiting = () => {
            waiting = null;
            start(html, path);
          };
          later(() => waiting?.(), UNITS_WAIT_MS);
          return;
        }
        case "units":
          if (typeof m.locale !== "string") return;
          applyUnits(m);
          runtime?.receive(data);
          haveUnits = true;
          if (haveTheme) waiting?.();
          return;
        case "theme":
          if (m.theme !== "light" && m.theme !== "dark" || typeof m.tokens !== "object" || m.tokens === null) return;
          applyTheme(m);
          runtime?.receive(data);
          haveTheme = true;
          if (haveUnits) waiting?.();
          return;
        case "params":
        case "stopped":
          runtime?.receive(data);
          return;
        case "files": {
          const waiter = typeof m.id === "number" ? fileWaiters.get(m.id) : void 0;
          if (waiter === void 0 || !Array.isArray(m.entries) || !Array.isArray(m.missing)) return;
          fileWaiters.delete(m.id);
          waiter(m.entries, m.missing);
          return;
        }
        case "edit":
          applyEdit(data);
          return;
      }
    };
    const start = (html, path) => {
      const page = runtime;
      try {
        defineKit(page.hew.units);
        const globals = W;
        globals.hew = page.hew;
        globals.HewRefusal = HewRefusal;
      } catch (e) {
        fail(e instanceof Error ? e.message : String(e));
        return;
      }
      build(html, path);
    };
    const fetchFiles = (paths, done) => {
      const got = /* @__PURE__ */ new Map();
      const chunks = [];
      const asked = paths.filter((p) => p.length <= PATH_CHARS);
      for (let i = 0; i < asked.length; i += PATHS_PER_REQUEST) chunks.push(asked.slice(i, i + PATHS_PER_REQUEST));
      let next = 0;
      let open = 0;
      const pump = () => {
        if (next >= chunks.length && open === 0) {
          done(got);
          return;
        }
        while (open < REQUESTS_OPEN && next < chunks.length) {
          const chunk = chunks[next++];
          const id = nextFileId++;
          open++;
          fileWaiters.set(id, (entries) => {
            for (const e of entries) {
              if (typeof e === "object" && e !== null && typeof e.path === "string" && e.bytes instanceof ArrayBuffer) got.set(e.path, e.bytes);
            }
            open--;
            pump();
          });
          send({ t: "files", id, paths: chunk });
        }
      };
      pump();
    };
    const dirOf = (path) => {
      const i = path.lastIndexOf("/");
      return i < 0 ? "" : path.slice(0, i + 1);
    };
    const resolve = (ref, dir) => {
      let r = ref.trim();
      if (r === "" || r.charAt(0) === "#" || r.charAt(0) === "/" || /^[a-z][a-z0-9+.-]*:/i.test(r)) return null;
      const cut = r.search(/[?#]/);
      if (cut >= 0) r = r.slice(0, cut);
      try {
        r = decode(r);
      } catch {
        return null;
      }
      const out = [];
      for (const segment of (dir + r).split("/")) {
        if (segment === "" || segment === ".") continue;
        if (segment === "..") {
          if (out.length === 0) return null;
          out.pop();
        } else out.push(segment);
      }
      if (out.length === 0 || /[\\:\u0000-\u001f]/.test(out.join("/"))) return null;
      return out.join("/");
    };
    const typeOf = (path) => {
      const dot = path.lastIndexOf(".");
      return dot < 0 ? null : IMAGE_TYPES[path.slice(dot + 1).toLowerCase()] ?? null;
    };
    const dataUri = (type, bytes) => {
      const view = new Uint8Array(bytes);
      let binary = "";
      for (let i = 0; i < view.length; i += 32768) binary += String.fromCharCode.apply(null, view.subarray(i, i + 32768));
      return `data:${type};base64,${btoa(binary)}`;
    };
    const CSS_URL = /url\(\s*(['"]?)([^'")]*)\1\s*\)/g;
    const cssRefs = (css, dir, into) => {
      for (const match of css.matchAll(CSS_URL)) {
        const path = resolve(match[2], dir);
        if (path !== null && typeOf(path) !== null) into.add(path);
      }
    };
    const rewriteCss = (css, dir, got) => css.replace(CSS_URL, (whole, _q, ref) => {
      const path = resolve(ref, dir);
      const type = path === null ? null : typeOf(path);
      const bytes = path === null ? void 0 : got.get(path);
      return type === null || bytes === void 0 ? whole : `url("${dataUri(type, bytes)}")`;
    });
    const utf8 = (bytes) => new TextDecoder("utf-8").decode(bytes);
    class StartFailed extends Error {
    }
    const fail = (message) => {
      if (ready) return;
      send({ t: "start_failed", message: strSlice(message, 0, 2e3) });
    };
    function build(html, pagePath) {
      let text;
      try {
        text = new TextDecoder("utf-8", { fatal: true }).decode(html);
      } catch {
        fail(`${pagePath} is not UTF-8 text`);
        return;
      }
      const page = new DOMParser().parseFromString(text, "text/html");
      const dir = dirOf(pagePath);
      const all = (selector) => Array.from(page.querySelectorAll(selector));
      for (const el of all("meta, base, iframe, object, embed, frame, frameset")) el.remove();
      const required = /* @__PURE__ */ new Set();
      const optional = /* @__PURE__ */ new Set();
      const sheets = [];
      for (const link of all("link")) {
        const rel = (link.getAttribute("rel") ?? "").toLowerCase().split(/\s+/);
        const path = rel.includes("stylesheet") ? resolve(link.getAttribute("href") ?? "", dir) : null;
        if (path === null) {
          link.remove();
          continue;
        }
        const style = page.createElement("style");
        const media = link.getAttribute("media");
        if (media !== null) style.setAttribute("media", media);
        link.replaceWith(style);
        sheets.push({ style, path });
        required.add(path);
      }
      const scripts = [];
      for (const el of all("script")) {
        const type = (el.getAttribute("type") ?? "").trim().toLowerCase();
        const module = type === "module";
        if (!module && type !== "" && type !== "text/javascript" && type !== "application/javascript") continue;
        const placeholder = page.createComment("");
        if (el.hasAttribute("src")) {
          const path = resolve(el.getAttribute("src") ?? "", dir);
          if (path === null) {
            el.remove();
            continue;
          }
          required.add(path);
          scripts.push({ placeholder, module, path, text: "" });
        } else {
          scripts.push({ placeholder, module, path: null, text: el.textContent ?? "" });
        }
        el.replaceWith(placeholder);
      }
      const images = [];
      for (const img of all("img[src]")) {
        const src = img.getAttribute("src") ?? "";
        if (/^(data|blob):/i.test(src.trim())) continue;
        const path = resolve(src, dir);
        const keep = path !== null && typeOf(path) !== null;
        if (path === null && /^[a-z][a-z0-9+.-]*:/i.test(src.trim())) continue;
        images.push({ img, path: keep ? path : null });
        if (keep) optional.add(path);
      }
      const styles = all("style").filter((s) => !sheets.some((x) => x.style === s));
      for (const style of styles) cssRefs(style.textContent ?? "", dir, optional);
      let count = 0;
      let bytes = 0;
      const counted = /* @__PURE__ */ new Set();
      const tally = (paths) => {
        for (const p of paths) {
          if (counted.has(p)) continue;
          counted.add(p);
          count++;
        }
        if (count > MAX_FILES) throw new StartFailed(`the page refers to more than ${MAX_FILES} files`);
      };
      const weigh = (got) => {
        for (const b of got.values()) bytes += b.byteLength;
        if (bytes > MAX_BYTES) throw new StartFailed(`the page's files are larger than ${MAX_BYTES >> 20} MiB together`);
      };
      try {
        tally(required);
        tally(optional);
      } catch (e) {
        fail(e instanceof Error ? e.message : String(e));
        return;
      }
      const first = [.../* @__PURE__ */ new Set([...required, ...optional])];
      fetchFiles(first, (got) => {
        try {
          weigh(got);
          for (const path of required) {
            if (!got.has(path)) throw new StartFailed(`${path} is missing from the package`);
          }
          const sheetText = /* @__PURE__ */ new Map();
          const more = /* @__PURE__ */ new Set();
          for (const { path } of sheets) {
            const css = utf8(got.get(path));
            sheetText.set(path, css);
            cssRefs(css, dirOf(path), more);
          }
          for (const p of first) more.delete(p);
          tally(more);
          fetchFiles([...more], (extra) => {
            try {
              weigh(extra);
              for (const [p, b] of extra) got.set(p, b);
              for (const { style, path } of sheets) style.textContent = rewriteCss(sheetText.get(path) ?? "", dirOf(path), got);
              for (const style of styles) style.textContent = rewriteCss(style.textContent ?? "", dir, got);
              for (const { img, path } of images) {
                const type = path === null ? null : typeOf(path);
                const b = path === null ? void 0 : got.get(path);
                if (type === null || b === void 0) img.removeAttribute("src");
                else img.setAttribute("src", dataUri(type, b));
              }
              for (const s of scripts) if (s.path !== null) s.text = utf8(got.get(s.path));
              insert(page, scripts);
            } catch (e) {
              fail(e instanceof Error ? e.message : String(e));
            }
          });
        } catch (e) {
          fail(e instanceof Error ? e.message : String(e));
        }
      });
    }
    function insert(page, scripts) {
      const root = documentElement(D);
      for (const attr of Array.from(page.documentElement.attributes)) {
        if (attr.name !== "lang" && attr.name !== "dir" && !/^on/i.test(attr.name)) root.setAttribute(attr.name, attr.value);
      }
      for (const node of Array.from(page.head.childNodes)) D.head.appendChild(D.adoptNode(node));
      root.replaceChild(D.adoptNode(page.body), D.body);
      const run = () => runScripts(scripts, 0);
      if (readyState(D) === "complete") run();
      else {
        const onLoad = () => {
          unlisten(W, "load", onLoad);
          run();
        };
        listen(W, "load", onLoad);
      }
    }
    function runScripts(scripts, i) {
      if (i >= scripts.length) {
        finish();
        return;
      }
      const s = scripts[i];
      const el = createElement(D, "script");
      if (s.module) setAttribute(el, "type", "module");
      const url = createObjectURL(new BlobOf([s.text], { type: "text/javascript" }));
      let done = false;
      const next = () => {
        if (done) return;
        done = true;
        revokeObjectURL(url);
        runScripts(scripts, i + 1);
      };
      listen(el, "load", next);
      listen(el, "error", next);
      setAttribute(el, "src", url);
      const at = parentNode(s.placeholder);
      if (at === null) next();
      else replaceChild(at, el, s.placeholder);
    }
    function finish() {
      ready = true;
      runtime?.start();
      send({ t: "ready" });
    }
    const nonceMeta = D.querySelector('meta[name="hew-nonce"]');
    nonceMeta?.remove();
    const onHandshake = (ev) => {
      if (messageSource(ev) !== parent) return;
      const d = messageData(ev);
      const ports = messagePorts(ev);
      if (d === null || typeof d !== "object" || d.hew !== "port" || d.nonce !== nonce || ports.length !== 1) return;
      unlisten(W, "message", onHandshake);
      port = ports[0];
      port.onmessage = onHost;
      startPort(port);
    };
    listen(W, "message", onHandshake);
    parent.postMessage({ hew: "ready", nonce }, "*");
  }

  // src/boot.ts
  (() => {
    "use strict";
    const lock = lockFrame(window);
    const meta = (name) => document.querySelector(`meta[name="${name}"]`)?.getAttribute("content") ?? "";
    const kind = meta("hew-realm");
    const workers = kind === "surface" ? lockWorkers(window) : [];
    const focus = kind === "surface" ? gateFocus(window) : null;
    const gated = focus?.failed ?? [];
    const failed = [...lock.failed, ...workers, ...gated];
    const refused = lock.bridge && failed.length > 0 || lock.failed.some((name) => RTC.includes(name)) || workers.length > 0 || gated.length > 0 ? `the plugin frame could not be locked (${failed.join(", ")}), so the plugin did not start` : null;
    const nonce = meta("hew-nonce");
    if (!/^[0-9a-f]{32}$/.test(nonce)) return;
    if (kind === "surface") {
      bootSurface(nonce, refused, focus);
      return;
    }
    if (kind !== "background") return;
    let control = null;
    const fail = (message) => {
      control?.postMessage({ t: "error", message: String(message).slice(0, 2e3) });
    };
    const onBoot = (ev) => {
      const m = ev.data;
      if (control === null || m === null || typeof m !== "object" || m.t !== "boot") return;
      if (!(m.code instanceof ArrayBuffer) || ev.ports.length !== 1) return;
      control.onmessage = null;
      if (refused !== null) {
        fail(refused);
        return;
      }
      let main;
      try {
        main = new TextDecoder("utf-8", { fatal: true }).decode(m.code);
      } catch {
        fail("the plugin's main file is not UTF-8 text");
        return;
      }
      let worker;
      try {
        const url = URL.createObjectURL(new Blob(['"use strict";\n(() => {\n  // ../../app/src/api/hewApi.gen.ts\n  var HewErrorCode = {\n    PARSE_ERROR: -32700,\n    METHOD_NOT_FOUND: -32601,\n    INVALID_PARAMS: -32602,\n    REFUSED: -32e3,\n    NOT_PERMITTED: -32001,\n    NO_DOCUMENT: -32002,\n    INTERNAL_FAULT: -32003,\n    NOT_READY: -32004\n  };\n  var HewApiError = class extends Error {\n    code;\n    data;\n    refusal;\n    constructor(error) {\n      super(error.message);\n      this.name = "HewApiError";\n      this.code = error.code;\n      this.data = error.data;\n      this.refusal = error.code === HewErrorCode.REFUSED ? error.data : void 0;\n    }\n  };\n  var HewApiClient = class {\n    constructor(transport) {\n      this.transport = transport;\n    }\n    transport;\n    nextId = 1;\n    async call(method, params) {\n      const request = {\n        jsonrpc: "2.0",\n        id: this.nextId++,\n        method,\n        params\n      };\n      const response = await this.transport.dispatch(request);\n      if (response.error) {\n        throw new HewApiError(response.error);\n      }\n      return response.result;\n    }\n    // A plain request to a model-mutating command is wrapped by the\n    // dispatcher into a one-command transaction (HEW_API.md section 6) and\n    // answered with {results: [<own result>], label} -- unwrap it so\n    // every method resolves with its own declared result type.\n    async mutate(method, params) {\n      const envelope = await this.call(method, params);\n      return envelope.results[0];\n    }\n    array = {\n      path: (params) => this.mutate("hew.array.path", params)\n    };\n    attr = {\n      delete: (params) => this.mutate("hew.attr.delete", params),\n      get: (params) => this.call("hew.attr.get", params),\n      set: (params) => this.mutate("hew.attr.set", params)\n    };\n    clipboard = {\n      readText: (params) => this.call("hew.clipboard.read_text", params),\n      writeText: (params) => this.call("hew.clipboard.write_text", params)\n    };\n    component = {\n      create: (params) => this.mutate("hew.component.create", params),\n      explode: (params) => this.mutate("hew.component.explode", params),\n      flipInstance: (params) => this.mutate("hew.component.flip_instance", params),\n      importDefinition: (params) => this.call("hew.component.import_definition", params),\n      makeUnique: (params) => this.mutate("hew.component.make_unique", params),\n      place: (params) => this.mutate("hew.component.place", params),\n      promote: (params) => this.mutate("hew.component.promote", params),\n      rebase: (params) => this.mutate("hew.component.rebase", params)\n    };\n    compute = {\n      boolean: (params) => this.call("hew.compute.boolean", params),\n      measure: (params) => this.call("hew.compute.measure", params),\n      offset: (params) => this.call("hew.compute.offset", params),\n      outline: (params) => this.call("hew.compute.outline", params),\n      project: (params) => this.call("hew.compute.project", params),\n      shells: (params) => this.call("hew.compute.shells", params),\n      slice: (params) => this.call("hew.compute.slice", params),\n      stretch: (params) => this.call("hew.compute.stretch", params)\n    };\n    context = {\n      enter: (params) => this.mutate("hew.context.enter", params),\n      exit: (params) => this.mutate("hew.context.exit", params)\n    };\n    doc = {\n      attach: (params) => this.call("hew.doc.attach", params),\n      close: (params) => this.call("hew.doc.close", params),\n      export: (params) => this.call("hew.doc.export", params),\n      focus: (params) => this.call("hew.doc.focus", params),\n      health: (params) => this.call("hew.doc.health", params),\n      import: (params) => this.call("hew.doc.import", params),\n      new: (params) => this.call("hew.doc.new", params),\n      open: (params) => this.call("hew.doc.open", params),\n      purgeUnused: (params) => this.mutate("hew.doc.purge_unused", params),\n      revert: (params) => this.call("hew.doc.revert", params),\n      save: (params) => this.call("hew.doc.save", params),\n      transact: (params) => this.call("hew.doc.transact", params)\n    };\n    entity = {\n      delete: (params) => this.mutate("hew.entity.delete", params),\n      flip: (params) => this.mutate("hew.entity.flip", params),\n      lock: (params) => this.mutate("hew.entity.lock", params),\n      move: (params) => this.mutate("hew.entity.move", params),\n      rename: (params) => this.mutate("hew.entity.rename", params),\n      rotate: (params) => this.mutate("hew.entity.rotate", params),\n      scale: (params) => this.mutate("hew.entity.scale", params),\n      setFrame: (params) => this.mutate("hew.entity.set_frame", params),\n      unlock: (params) => this.mutate("hew.entity.unlock", params)\n    };\n    event = {\n      subscribe: (params) => this.call("hew.event.subscribe", params),\n      unsubscribe: (params) => this.call("hew.event.unsubscribe", params)\n    };\n    files = {\n      open: (params) => this.call("hew.files.open", params),\n      saveTarget: (params) => this.call("hew.files.save_target", params),\n      write: (params) => this.call("hew.files.write", params)\n    };\n    geo = {\n      get: (params) => this.call("hew.geo.get", params),\n      set: (params) => this.mutate("hew.geo.set", params)\n    };\n    group = {\n      create: (params) => this.mutate("hew.group.create", params),\n      explode: (params) => this.mutate("hew.group.explode", params),\n      reparent: (params) => this.mutate("hew.group.reparent", params)\n    };\n    guide = {\n      angular: (params) => this.mutate("hew.guide.angular", params),\n      clear: (params) => this.mutate("hew.guide.clear", params),\n      line: (params) => this.mutate("hew.guide.line", params),\n      point: (params) => this.mutate("hew.guide.point", params)\n    };\n    history = {\n      redo: (params) => this.call("hew.history.redo", params),\n      status: (params) => this.call("hew.history.status", params),\n      undo: (params) => this.call("hew.history.undo", params)\n    };\n    library = {\n      describe: (params) => this.call("hew.library.describe", params),\n      insert: (params) => this.mutate("hew.library.insert", params),\n      list: (params) => this.call("hew.library.list", params),\n      remove: (params) => this.call("hew.library.remove", params),\n      save: (params) => this.call("hew.library.save", params),\n      status: (params) => this.call("hew.library.status", params),\n      update: (params) => this.mutate("hew.library.update", params),\n      updateMeta: (params) => this.call("hew.library.update_meta", params)\n    };\n    material = {\n      create: (params) => this.mutate("hew.material.create", params),\n      paint: (params) => this.mutate("hew.material.paint", params),\n      positionTexture: (params) => this.mutate("hew.material.position_texture", params),\n      replace: (params) => this.mutate("hew.material.replace", params),\n      setDefault: (params) => this.mutate("hew.material.set_default", params),\n      setOpacity: (params) => this.mutate("hew.material.set_opacity", params),\n      setPbr: (params) => this.mutate("hew.material.set_pbr", params)\n    };\n    meta = {\n      capabilities: (params) => this.call("hew.meta.capabilities", params),\n      documents: (params) => this.call("hew.meta.documents", params),\n      hello: (params) => this.call("hew.meta.hello", params)\n    };\n    object = {\n      crease: (params) => this.mutate("hew.object.crease", params),\n      smooth: (params) => this.mutate("hew.object.smooth", params)\n    };\n    permissions = {\n      request: (params) => this.call("hew.permissions.request", params)\n    };\n    plugin = {\n      activity: (params) => this.call("hew.plugin.activity", params),\n      console: (params) => this.call("hew.plugin.console", params),\n      dev: (params) => this.call("hew.plugin.dev", params),\n      list: (params) => this.call("hew.plugin.list", params),\n      reload: (params) => this.call("hew.plugin.reload", params)\n    };\n    print = {\n      pdf: (params) => this.call("hew.print.pdf", params)\n    };\n    query = {\n      changesSince: (params) => this.call("hew.query.changes_since", params),\n      context: (params) => this.call("hew.query.context", params),\n      entity: (params) => this.call("hew.query.entity", params),\n      faces: (params) => this.call("hew.query.faces", params),\n      measure: (params) => this.call("hew.query.measure", params),\n      mesh: (params) => this.call("hew.query.mesh", params),\n      occurrences: (params) => this.call("hew.query.occurrences", params),\n      partFrame: (params) => this.call("hew.query.part_frame", params),\n      raycast: (params) => this.call("hew.query.raycast", params),\n      resolve: (params) => this.call("hew.query.resolve", params),\n      scene: (params) => this.call("hew.query.scene", params),\n      signature: (params) => this.call("hew.query.signature", params),\n      topology: (params) => this.call("hew.query.topology", params)\n    };\n    scenes = {\n      add: (params) => this.mutate("hew.scenes.add", params),\n      apply: (params) => this.mutate("hew.scenes.apply", params),\n      describe: (params) => this.mutate("hew.scenes.describe", params),\n      list: (params) => this.call("hew.scenes.list", params),\n      remove: (params) => this.mutate("hew.scenes.remove", params),\n      rename: (params) => this.mutate("hew.scenes.rename", params),\n      reorder: (params) => this.mutate("hew.scenes.reorder", params),\n      update: (params) => this.mutate("hew.scenes.update", params)\n    };\n    selection = {\n      clear: (params) => this.call("hew.selection.clear", params),\n      get: (params) => this.call("hew.selection.get", params),\n      set: (params) => this.call("hew.selection.set", params)\n    };\n    sketch = {\n      copy: (params) => this.mutate("hew.sketch.copy", params),\n      delete: (params) => this.mutate("hew.sketch.delete", params),\n      drawArc: (params) => this.mutate("hew.sketch.draw_arc", params),\n      drawCircle: (params) => this.mutate("hew.sketch.draw_circle", params),\n      drawLine: (params) => this.mutate("hew.sketch.draw_line", params),\n      drawPolygon: (params) => this.mutate("hew.sketch.draw_polygon", params),\n      drawRect: (params) => this.mutate("hew.sketch.draw_rect", params),\n      move: (params) => this.mutate("hew.sketch.move", params),\n      offset: (params) => this.mutate("hew.sketch.offset", params),\n      rotate: (params) => this.mutate("hew.sketch.rotate", params),\n      scale: (params) => this.mutate("hew.sketch.scale", params),\n      units: (params) => this.call("hew.sketch.units", params)\n    };\n    solid = {\n      bake: (params) => this.mutate("hew.solid.bake", params),\n      cap: (params) => this.mutate("hew.solid.cap", params),\n      chamfer: (params) => this.mutate("hew.solid.chamfer", params),\n      deform: (params) => this.mutate("hew.solid.deform", params),\n      deleteFaces: (params) => this.mutate("hew.solid.delete_faces", params),\n      deleteImprint: (params) => this.mutate("hew.solid.delete_imprint", params),\n      extrude: (params) => this.mutate("hew.solid.extrude", params),\n      fillet: (params) => this.mutate("hew.solid.fillet", params),\n      followMe: (params) => this.mutate("hew.solid.follow_me", params),\n      fromFaces: (params) => this.mutate("hew.solid.from_faces", params),\n      imprints: (params) => this.call("hew.solid.imprints", params),\n      intersect: (params) => this.mutate("hew.solid.intersect", params),\n      loft: (params) => this.mutate("hew.solid.loft", params),\n      markSurface: (params) => this.mutate("hew.solid.mark_surface", params),\n      mend: (params) => this.mutate("hew.solid.mend", params),\n      moveImprint: (params) => this.mutate("hew.solid.move_imprint", params),\n      project: (params) => this.mutate("hew.solid.project", params),\n      pushPull: (params) => this.mutate("hew.solid.push_pull", params),\n      rejoin: (params) => this.mutate("hew.solid.rejoin", params),\n      removeBlend: (params) => this.mutate("hew.solid.remove_blend", params),\n      removeDegenerateFaces: (params) => this.mutate("hew.solid.remove_degenerate_faces", params),\n      resizeBlend: (params) => this.mutate("hew.solid.resize_blend", params),\n      revolve: (params) => this.mutate("hew.solid.revolve", params),\n      rotateImprint: (params) => this.mutate("hew.solid.rotate_imprint", params),\n      scaleImprint: (params) => this.mutate("hew.solid.scale_imprint", params),\n      shell: (params) => this.mutate("hew.solid.shell", params),\n      slice: (params) => this.mutate("hew.solid.slice", params),\n      soften: (params) => this.mutate("hew.solid.soften", params),\n      subtract: (params) => this.mutate("hew.solid.subtract", params),\n      thicken: (params) => this.mutate("hew.solid.thicken", params),\n      union: (params) => this.mutate("hew.solid.union", params)\n    };\n    tag = {\n      assign: (params) => this.mutate("hew.tag.assign", params),\n      create: (params) => this.mutate("hew.tag.create", params),\n      delete: (params) => this.mutate("hew.tag.delete", params),\n      rename: (params) => this.mutate("hew.tag.rename", params),\n      setVisible: (params) => this.mutate("hew.tag.set_visible", params)\n    };\n    ui = {\n      ask: (params) => this.call("hew.ui.ask", params),\n      close: (params) => this.call("hew.ui.close", params),\n      open: (params) => this.call("hew.ui.open", params),\n      openUrl: (params) => this.call("hew.ui.open_url", params),\n      toast: (params) => this.call("hew.ui.toast", params),\n      window: {\n        focus: (params) => this.call("hew.ui.window.focus", params),\n        set: (params) => this.call("hew.ui.window.set", params)\n      }\n    };\n    view = {\n      camera: (params) => this.call("hew.view.camera", params),\n      clearIsolation: (params) => this.call("hew.view.clear_isolation", params),\n      enter: (params) => this.call("hew.view.enter", params),\n      exit: (params) => this.call("hew.view.exit", params),\n      exitAll: (params) => this.call("hew.view.exit_all", params),\n      hidden: (params) => this.call("hew.view.hidden", params),\n      hide: (params) => this.call("hew.view.hide", params),\n      isolate: (params) => this.call("hew.view.isolate", params),\n      lineDrawing: (params) => this.call("hew.view.line_drawing", params),\n      show: (params) => this.call("hew.view.show", params),\n      showAll: (params) => this.call("hew.view.show_all", params),\n      snapshot: (params) => this.call("hew.view.snapshot", params),\n      units: (params) => this.call("hew.view.units", params),\n      zoomExtents: (params) => this.call("hew.view.zoom_extents", params),\n      zoomTo: (params) => this.call("hew.view.zoom_to", params)\n    };\n  };\n\n  // src/protocol.ts\n  var NAME = /^[A-Za-z0-9_.:-]{1,64}$/;\n  var RUNTIME_LIMITS = {\n    /** Characters kept of one console argument. */\n    consoleArgChars: 2e3,\n    /** Console arguments kept per call. */\n    consoleArgs: 16,\n    /** Console calls sent per second; the rest are counted and reported once. */\n    consolePerSecond: 50,\n    /** Characters kept of an error message and of its stack. */\n    errorMessageChars: 2e3,\n    errorStackChars: 8e3,\n    /** Characters kept of a progress label. */\n    progressLabelChars: 200,\n    /** The longest frame or reply the runtime sends, in characters. */\n    frameChars: 1e6,\n    /** A storage key, in UTF-8 bytes; longer keys are refused\n     *  `storage_key_invalid` before anything is sent. */\n    storageKeyBytes: 256,\n    /** A stored value\'s JSON text, in characters; longer values are refused\n     *  `storage_value_too_large`. With a key of at most 256 characters a set\n     *  stays inside the host\'s 1 MiB (1,048,576 characters) per message. */\n    storageValueChars: 1e6,\n    /** Storage requests and file requests open at once; more wait in the\n     *  runtime. */\n    storageOpen: 32,\n    filesOpen: 8,\n    /** The longest package path asked for. */\n    pathChars: 1024,\n    /** Characters kept of a refusal\'s explanation. */\n    refusalExplanationChars: 2e3,\n    /** Calls a window may have in flight at once, and how long one waits:\n     *  by default, and at most. */\n    surfaceCallsOpen: 64,\n    surfaceCallTimeoutMs: 3e4,\n    surfaceCallTimeoutMaxMs: 6e5,\n    /** The longest the realm waits, after `unload`, for its unload\n     *  listeners and the storage writes they made before it says\n     *  `unloaded`; under the host\'s 2 s for an idle unload. */\n    unloadWaitMs: 1500\n  };\n\n  // src/refusal.ts\n  var HewRefusal = class extends Error {\n    explanation;\n    detail;\n    constructor(name, explanation, detail) {\n      super(explanation);\n      if (!/^[a-z][a-z0-9_]{0,63}$/.test(name)) {\n        throw new TypeError(`HewRefusal: "${String(name).slice(0, 80)}" is not a snake_case refusal name`);\n      }\n      this.name = name;\n      this.explanation = String(explanation);\n      this.detail = detail === void 0 ? null : detail;\n    }\n  };\n\n  // src/realmState.ts\n  function createRealmState(report) {\n    let units = { format: "m", precision: 3, locale: "en" };\n    let haveUnits = false;\n    let theme = null;\n    const tokens = /* @__PURE__ */ new Map();\n    const unitsListeners = /* @__PURE__ */ new Set();\n    const themeListeners = /* @__PURE__ */ new Set();\n    const subscribe = (set, fn) => {\n      if (typeof fn !== "function") throw new TypeError("a listener is a function");\n      set.add(fn);\n      return () => {\n        set.delete(fn);\n      };\n    };\n    const tell = (what, set, ...args) => {\n      for (const fn of [...set]) {\n        try {\n          fn(...args);\n        } catch (e) {\n          report(what, e);\n        }\n      }\n    };\n    return {\n      units: () => ({ ...units }),\n      onUnitsChange: (fn) => subscribe(unitsListeners, fn),\n      theme: () => theme,\n      onThemeChange: (fn) => subscribe(themeListeners, fn),\n      receiveUnits(m) {\n        const changed = haveUnits && (m.format !== units.format || m.precision !== units.precision || m.locale !== units.locale);\n        units = { format: m.format, precision: m.precision, locale: m.locale };\n        haveUnits = true;\n        if (changed) tell("a units listener", unitsListeners);\n      },\n      receiveTheme(m) {\n        const first = theme === null;\n        let changed = m.theme !== theme;\n        const given = typeof m.tokens === "object" && m.tokens !== null ? m.tokens : {};\n        for (const key of Object.keys(given)) {\n          if (tokens.get(key) !== given[key]) {\n            tokens.set(key, given[key]);\n            changed = true;\n          }\n        }\n        theme = m.theme;\n        if (changed && !first) tell("a theme listener", themeListeners, m.theme);\n      },\n      complete: () => haveUnits && theme !== null\n    };\n  }\n\n  // ../../app/src/units/numberFormat.ts\n  var cache = /* @__PURE__ */ new Map();\n  function formatNumberIn(locale, value, opts = {}) {\n    const key = `${locale}|${opts.fractionDigits ?? ""}|${opts.maxFractionDigits ?? ""}|${opts.grouping ?? true}`;\n    let nf = cache.get(key);\n    if (nf === void 0) {\n      const init = { useGrouping: opts.grouping ?? true };\n      if (opts.fractionDigits !== void 0) {\n        init.minimumFractionDigits = opts.fractionDigits;\n        init.maximumFractionDigits = opts.fractionDigits;\n      } else if (opts.maxFractionDigits !== void 0) {\n        init.maximumFractionDigits = opts.maxFractionDigits;\n      }\n      nf = new Intl.NumberFormat(locale, init);\n      cache.set(key, nf);\n    }\n    return nf.format(value);\n  }\n\n  // ../../app/src/units/lengthFormat.ts\n  var LENGTH_SYSTEM_OF = {\n    m: "metric",\n    cm: "metric",\n    mm: "metric",\n    arch: "imperial",\n    frac_in: "imperial",\n    dec_in: "imperial"\n  };\n  var METERS_PER_UNIT = {\n    m: 1,\n    cm: 0.01,\n    mm: 1e-3\n  };\n  var METERS_PER_INCH = 0.0254;\n  var METERS_PER_FOOT = 0.3048;\n  var INCHES_PER_FOOT = 12;\n  var UNIT_SUFFIX = {\n    m: "m",\n    cm: "cm",\n    mm: "mm",\n    arch: "",\n    // composite (feet + inches), no single suffix\n    frac_in: \'"\',\n    dec_in: \'"\'\n  };\n  var DECIMAL_PRECISIONS = ["exact", 0, 1, 2, 3, 4, 5, 6];\n  var FRACTION_PRECISIONS = ["exact", "foot", 1, 2, 4, 8, 16, 32, 64];\n  var PRECISION_OPTIONS = {\n    m: DECIMAL_PRECISIONS,\n    cm: DECIMAL_PRECISIONS,\n    mm: DECIMAL_PRECISIONS,\n    dec_in: DECIMAL_PRECISIONS,\n    frac_in: FRACTION_PRECISIONS,\n    arch: FRACTION_PRECISIONS\n  };\n  var DEFAULT_PRECISION = {\n    m: 3,\n    cm: 2,\n    mm: 1,\n    dec_in: 3,\n    frac_in: 16,\n    arch: 16\n  };\n  var ROUND_TRIP_METERS = 1e-6;\n  var EXACT_METRIC_MAX_DECIMALS = 6;\n  var EXACT_INCH_MAX_DECIMALS = 5;\n  var EXACT_MAX_DENOMINATOR = 64;\n  var EXACT_FRACTION_TOLERANCE_IN = 1e-6;\n  function isValidPrecision(format, v) {\n    return PRECISION_OPTIONS[format].includes(v);\n  }\n  function gcd(a, b) {\n    let x = Math.abs(a);\n    let y = Math.abs(b);\n    while (y !== 0) {\n      ;\n      [x, y] = [y, x % y];\n    }\n    return x === 0 ? 1 : x;\n  }\n  function shortestDecimals(value, metersPerUnit, maxDecimals) {\n    for (let d = 0; d < maxDecimals; d++) {\n      const r = Math.round(value * 10 ** d) / 10 ** d;\n      if (Math.abs(r - value) * metersPerUnit <= ROUND_TRIP_METERS) return d;\n    }\n    return maxDecimals;\n  }\n  function ticksToDecimalText(ticks, decimals, locale) {\n    return formatNumberIn(locale, ticks / 10 ** decimals, { maxFractionDigits: decimals, grouping: false });\n  }\n  function exactDenominator(inches) {\n    for (let den = 1; den <= EXACT_MAX_DENOMINATOR; den *= 2) {\n      if (Math.abs(inches * den - Math.round(inches * den)) / den <= EXACT_FRACTION_TOLERANCE_IN) return den;\n    }\n    return null;\n  }\n  function formatLengthWith(meters, format, precision, locale) {\n    const system = LENGTH_SYSTEM_OF[format];\n    const p = precision !== void 0 && isValidPrecision(format, precision) ? precision : DEFAULT_PRECISION[format];\n    if (system === "metric") {\n      const unit = METERS_PER_UNIT[format];\n      const converted = meters / unit;\n      const decimals = p === "exact" ? shortestDecimals(converted, unit, EXACT_METRIC_MAX_DECIMALS) : p;\n      const ticks2 = Math.round(Math.abs(converted) * 10 ** decimals);\n      const rounded = ticks2 / 10 ** decimals;\n      const changed2 = p !== "exact" && Math.abs(rounded * unit - Math.abs(meters)) > ROUND_TRIP_METERS;\n      const sign2 = meters < 0 && ticks2 !== 0 ? "-" : "";\n      return `${changed2 ? "~" : ""}${sign2}${ticksToDecimalText(ticks2, decimals, locale)} ${UNIT_SUFFIX[format]}`;\n    }\n    const absInches = Math.abs(meters) / METERS_PER_INCH;\n    let grid;\n    if (p === "exact") {\n      const den = format === "dec_in" ? null : exactDenominator(absInches);\n      if (den !== null) {\n        grid = { perInch: EXACT_MAX_DENOMINATOR, decimals: null };\n      } else {\n        const decimals = shortestDecimals(absInches, METERS_PER_INCH, EXACT_INCH_MAX_DECIMALS);\n        grid = { perInch: 10 ** decimals, decimals };\n      }\n    } else {\n      grid = format === "dec_in" ? { perInch: 10 ** p, decimals: p } : { perInch: p === "foot" ? 1 : p, decimals: null };\n    }\n    const { perInch } = grid;\n    const ticks = p === "foot" ? Math.round(absInches / INCHES_PER_FOOT) * INCHES_PER_FOOT : Math.round(absInches * perInch);\n    const changed = p !== "exact" && Math.abs(ticks / perInch - absInches) * METERS_PER_INCH > ROUND_TRIP_METERS;\n    const sign = meters < 0 && ticks !== 0 ? "-" : "";\n    const tilde = changed ? "~" : "";\n    const wholeInches = Math.floor(ticks / perInch);\n    const rem = ticks - wholeInches * perInch;\n    const isDec = grid.decimals !== null;\n    let fracText = "";\n    if (rem !== 0) {\n      if (grid.decimals === null) {\n        const g = gcd(rem, perInch);\n        fracText = `${rem / g}/${perInch / g}`;\n      } else {\n        const digits = Math.round(rem * 10 ** grid.decimals / perInch);\n        fracText = String(digits).padStart(grid.decimals, "0").replace(/0+$/, "");\n      }\n    }\n    if (format === "dec_in" || format === "frac_in") {\n      let body;\n      if (isDec) body = formatNumberIn(locale, ticks / perInch, { maxFractionDigits: grid.decimals, grouping: false });\n      else if (fracText === "") body = `${wholeInches}`;\n      else body = wholeInches === 0 ? fracText : `${wholeInches}-${fracText}`;\n      return `${tilde}${sign}${body}"`;\n    }\n    const feet = Math.floor(wholeInches / INCHES_PER_FOOT);\n    const inches = wholeInches - feet * INCHES_PER_FOOT;\n    const feetPart = feet > 0 ? `${feet}\'` : "";\n    if (feet > 0 && inches === 0 && rem === 0) return `${tilde}${sign}${feetPart}`;\n    let inchesPart;\n    if (isDec) {\n      inchesPart = `${formatNumberIn(locale, inches + rem / perInch, { maxFractionDigits: grid.decimals, grouping: false })}"`;\n    } else if (rem === 0) {\n      inchesPart = `${inches}"`;\n    } else if (feet === 0 && inches === 0) {\n      inchesPart = `${fracText}"`;\n    } else {\n      inchesPart = `${inches}-${fracText}"`;\n    }\n    return feet === 0 ? `${tilde}${sign}${inchesPart}` : `${tilde}${sign}${feetPart} ${inchesPart}`;\n  }\n\n  // ../../app/src/units/lengthParse.ts\n  var BARE_NUMBER_RE = /^-?(?:\\d+\\.?\\d*|\\.\\d+)$/;\n  var BARE_FRACTION_RE = /^(-)?(?:(\\d+)(?:\\s+|-))?(\\d+)\\/(\\d+)$/;\n  function pointDecimals(text, locale) {\n    const separator = formatNumberIn(locale, 1.5, { fractionDigits: 1 }).charAt(1);\n    return separator === "." ? text : text.split(separator).join(".");\n  }\n  function parseBareNumber(text) {\n    if (BARE_NUMBER_RE.test(text)) {\n      const n = parseFloat(text);\n      return isFinite(n) ? n : null;\n    }\n    const m = BARE_FRACTION_RE.exec(text);\n    if (m === null) return null;\n    const den = parseFloat(m[4]);\n    if (den === 0) return null;\n    const value = (m[2] !== void 0 ? parseFloat(m[2]) : 0) + parseFloat(m[3]) / den;\n    return m[1] !== void 0 ? -value : value;\n  }\n  var EXPLICIT_SUFFIX_METERS = {\n    km: 1e3,\n    cm: 0.01,\n    mm: 1e-3,\n    m: 1,\n    ft: METERS_PER_FOOT,\n    in: METERS_PER_INCH\n  };\n  var EXPLICIT_SUFFIX_RE = /^(-?(?:\\d+\\.?\\d*|\\.\\d+))\\s*(km|cm|mm|m|ft|in)$/i;\n  var FEET_INCHES_RE = /^(?:(\\d+\\.?\\d*|\\.\\d+)\\s*\'\\s*)?(?:(?:(\\d+\\.?\\d*|\\.\\d+)(?:(?:\\s+|-)(\\d+)\\/(\\d+))?|(\\d+)\\/(\\d+))\\s*"?)?\\s*$/;\n  function parseFeetInchesToMeters(input) {\n    let trimmed = input.trim();\n    let sign = 1;\n    if (trimmed.startsWith("-")) {\n      sign = -1;\n      trimmed = trimmed.slice(1).trimStart();\n    }\n    const m = FEET_INCHES_RE.exec(trimmed);\n    if (m === null) return null;\n    const [, feetStr, inchStr, fracNumA, fracDenA, fracNumB, fracDenB] = m;\n    const fracNumStr = fracNumA ?? fracNumB;\n    const fracDenStr = fracDenA ?? fracDenB;\n    if (feetStr === void 0 && inchStr === void 0 && fracNumStr === void 0) return null;\n    const feet = feetStr !== void 0 ? parseFloat(feetStr) : 0;\n    let inches = inchStr !== void 0 ? parseFloat(inchStr) : 0;\n    if (fracNumStr !== void 0 && fracDenStr !== void 0) {\n      const den = parseFloat(fracDenStr);\n      if (den === 0) return null;\n      inches += parseFloat(fracNumStr) / den;\n    }\n    const totalInches = feet * INCHES_PER_FOOT + inches;\n    return sign * totalInches * METERS_PER_INCH;\n  }\n  function stripApproxPrefix(input) {\n    const t = input.trim();\n    return t.startsWith("~") ? t.slice(1).trimStart() : t;\n  }\n  function parseLengthWith(text, format, locale) {\n    const trimmed = stripApproxPrefix(pointDecimals(text, locale));\n    if (trimmed === "") return null;\n    const suffixMatch = EXPLICIT_SUFFIX_RE.exec(trimmed);\n    if (suffixMatch !== null) {\n      const n = parseFloat(suffixMatch[1]);\n      if (!isFinite(n)) return null;\n      return n * EXPLICIT_SUFFIX_METERS[suffixMatch[2].toLowerCase()];\n    }\n    if (trimmed.includes("\'") || trimmed.includes(\'"\')) {\n      return parseFeetInchesToMeters(trimmed);\n    }\n    if (format === "m" || format === "cm" || format === "mm") {\n      const n = parseBareNumber(trimmed);\n      if (n === null) return null;\n      return n * METERS_PER_UNIT[format];\n    }\n    if (/^-?(?:\\d+\\.?\\d*|\\.\\d+)$/.test(trimmed)) {\n      const n = parseFloat(trimmed);\n      return n * METERS_PER_INCH;\n    }\n    return parseFeetInchesToMeters(trimmed);\n  }\n\n  // ../../app/src/units/measureFormat.ts\n  function areaVolumeDecimals(format, precision) {\n    const p = precision !== void 0 && isValidPrecision(format, precision) ? precision : DEFAULT_PRECISION[format];\n    if (typeof p === "number" && (LENGTH_SYSTEM_OF[format] === "metric" || format === "dec_in")) return p;\n    return 2;\n  }\n  var ROUND_TRIP_AREA_VOLUME = 1e-6;\n  function pickAreaVolumeUnit(locale, small, smallPerLarge, decimals, smallLabel, largeLabel) {\n    const rounded = Math.round(small * 10 ** decimals) / 10 ** decimals;\n    const useLarge = rounded >= smallPerLarge;\n    const n = useLarge ? small / smallPerLarge : small;\n    const shown = Math.round(n * 10 ** decimals) / 10 ** decimals;\n    const mark = Math.abs(shown - n) > ROUND_TRIP_AREA_VOLUME ? "~" : "";\n    return `${mark}${formatNumberIn(locale, n, { maxFractionDigits: decimals, grouping: false })} ${useLarge ? largeLabel : smallLabel}`;\n  }\n  function formatAreaWith(m2, format, precision, locale) {\n    if (!Number.isFinite(m2)) return "\\u2014";\n    const decimals = areaVolumeDecimals(format, precision);\n    if (LENGTH_SYSTEM_OF[format] === "metric") {\n      return pickAreaVolumeUnit(locale, m2 * 1e4, 1e4, decimals, "cm\\xB2", "m\\xB2");\n    }\n    return pickAreaVolumeUnit(locale, m2 / (METERS_PER_INCH * METERS_PER_INCH), INCHES_PER_FOOT ** 2, decimals, "in\\xB2", "ft\\xB2");\n  }\n  function formatVolumeWith(m3, format, precision, locale) {\n    if (!Number.isFinite(m3)) return "\\u2014";\n    const decimals = areaVolumeDecimals(format, precision);\n    if (LENGTH_SYSTEM_OF[format] === "metric") {\n      return pickAreaVolumeUnit(locale, m3 * 1e6, 1e6, decimals, "cm\\xB3", "m\\xB3");\n    }\n    return pickAreaVolumeUnit(locale, m3 / METERS_PER_INCH ** 3, INCHES_PER_FOOT ** 3, decimals, "in\\xB3", "ft\\xB3");\n  }\n\n  // ../../app/src/units/unitsApi.ts\n  var NEUTRAL_LOCALE = "en";\n  var FORMATTERS = { length: formatLengthWith, area: formatAreaWith, volume: formatVolumeWith };\n  function formatUnits(value, state, options = {}) {\n    const { kind, precision, plain } = options;\n    const format = kind === "area" || kind === "volume" ? FORMATTERS[kind] : FORMATTERS.length;\n    const asked = precision !== void 0 && isValidPrecision(state.format, precision) ? precision : state.precision;\n    const text = format(value, state.format, asked, plain === true ? NEUTRAL_LOCALE : state.locale);\n    return plain === true && text.startsWith("~") ? text.slice(1) : text;\n  }\n  function parseUnits(text, state) {\n    const meters = parseLengthWith(text, state.format, state.locale);\n    return meters !== null && Number.isFinite(meters) ? meters : null;\n  }\n\n  // src/units.ts\n  function createUnits(realm) {\n    return {\n      format: (meters, options) => formatUnits(meters, realm.units(), options ?? {}),\n      parse: (text) => parseUnits(String(text), realm.units()),\n      state: () => realm.units(),\n      onChange: (fn) => realm.onUnitsChange(fn)\n    };\n  }\n\n  // src/surfaces.ts\n  var cut = (text, max) => text.length > max ? text.slice(0, max - 1) + "\\u2026" : text;\n  function createSurfaceHub() {\n    const handlers = /* @__PURE__ */ new Map();\n    const pages = /* @__PURE__ */ new Map();\n    const transfers = /* @__PURE__ */ new WeakMap();\n    const close = (page) => {\n      page.closed = true;\n      pages.delete(page.surface);\n      for (const controller of page.calls.values()) controller.abort();\n      page.calls.clear();\n      page.port.onmessage = null;\n      page.port.close();\n    };\n    const answer = (page, message, transfer = []) => {\n      page.port.postMessage(message, transfer);\n    };\n    const refuse = (page, id, name, message, detail = null) => {\n      answer(page, { t: "reply", id, ok: false, error: { name, message: cut(message, RUNTIME_LIMITS.refusalExplanationChars), detail } });\n    };\n    const messageOf = (e) => {\n      try {\n        return e instanceof Error ? e.message : String(e);\n      } catch {\n        return "a value that could not be read";\n      }\n    };\n    const fail = (page, id, e) => {\n      if (e instanceof HewRefusal) {\n        try {\n          refuse(page, id, e.name, e.explanation, e.detail);\n          return;\n        } catch (uncloneable) {\n          e = uncloneable;\n        }\n      }\n      refuse(page, id, "handler_failed", messageOf(e));\n    };\n    const finish = (page, id, controller, then) => {\n      if (page.closed || page.calls.get(id) !== controller) return;\n      page.calls.delete(id);\n      then();\n    };\n    const onCall = (page, data) => {\n      if (typeof data !== "object" || data === null) return;\n      const m = data;\n      const id = m.id;\n      if (typeof id !== "number") return;\n      if (m.t === "cancel") {\n        const controller2 = page.calls.get(id);\n        page.calls.delete(id);\n        controller2?.abort();\n        return;\n      }\n      if (m.t !== "call" || !Number.isSafeInteger(id) || typeof m.name !== "string" || !NAME.test(m.name) || page.calls.has(id)) {\n        refuse(page, id, "invalid_call", "The call was not understood.");\n        return;\n      }\n      if (page.calls.size >= RUNTIME_LIMITS.surfaceCallsOpen) {\n        refuse(page, id, "too_many_calls", `A window may have at most ${RUNTIME_LIMITS.surfaceCallsOpen} calls at once.`);\n        return;\n      }\n      const handler = handlers.get(m.name);\n      if (handler === void 0) {\n        refuse(page, id, "no_handler", `The plugin has no handler "${m.name}".`);\n        return;\n      }\n      const controller = new AbortController();\n      page.calls.set(id, controller);\n      let result;\n      try {\n        result = handler(m.params, { window: page.window, surface: page.surface, signal: controller.signal });\n      } catch (e) {\n        finish(page, id, controller, () => fail(page, id, e));\n        return;\n      }\n      Promise.resolve(result).then(\n        (value) => finish(page, id, controller, () => {\n          const marked = typeof value === "object" && value !== null ? transfers.get(value) : void 0;\n          if (marked !== void 0) transfers.delete(value);\n          try {\n            answer(page, { t: "reply", id, ok: true, value }, marked ?? []);\n          } catch (e) {\n            refuse(page, id, "handler_failed", messageOf(e));\n          }\n        }),\n        (e) => finish(page, id, controller, () => fail(page, id, e))\n      );\n    };\n    const checkName = (name) => {\n      if (typeof name !== "string" || !NAME.test(name)) throw new TypeError(\'a name is 1 to 64 of letters, digits, "_", ".", ":" and "-"\');\n    };\n    return {\n      api: {\n        handle(name, fn) {\n          checkName(name);\n          if (typeof fn !== "function") throw new TypeError("a handler is a function");\n          handlers.set(name, fn);\n        },\n        post(window, event, data, transfer) {\n          checkName(event);\n          let page;\n          for (const p of pages.values()) if (p.window === window) page = p;\n          if (page === void 0) return false;\n          answer(page, { t: "event", name: event, data }, transfer ?? []);\n          return true;\n        },\n        transfer(value, buffers) {\n          if (typeof value === "object" && value !== null) transfers.set(value, [...buffers]);\n          return value;\n        },\n        list: () => [...pages.values()].map((p) => ({ window: p.window, surface: p.surface }))\n      },\n      open(window, surface, port2) {\n        for (const old of [...pages.values()]) if (old.window === window) close(old);\n        const page = { window, surface, port: port2, calls: /* @__PURE__ */ new Map(), closed: false };\n        pages.set(surface, page);\n        port2.onmessage = (e) => onCall(page, e.data);\n        port2.start();\n      },\n      gone(surface) {\n        const page = pages.get(surface);\n        if (page !== void 0) close(page);\n      },\n      closeAll() {\n        for (const page of [...pages.values()]) close(page);\n      }\n    };\n  }\n\n  // src/core.ts\n  var cut2 = (text, max) => text.length > max ? text.slice(0, max - 1) + "\\u2026" : text;\n  function consoleText(value) {\n    if (typeof value === "string") return cut2(value, RUNTIME_LIMITS.consoleArgChars);\n    if (value instanceof Error) return cut2(`${value.name}: ${value.message}`, RUNTIME_LIMITS.consoleArgChars);\n    try {\n      const json = JSON.stringify(value);\n      if (typeof json === "string") return cut2(json, RUNTIME_LIMITS.consoleArgChars);\n    } catch {\n    }\n    try {\n      return cut2(String(value), RUNTIME_LIMITS.consoleArgChars);\n    } catch {\n      return "[unprintable]";\n    }\n  }\n  var STORAGE_TEXT = {\n    storage_quota: "This plugin\'s storage is full.",\n    storage_key_invalid: "A storage key must be text of 1 to 256 bytes.",\n    storage_value_invalid: "A stored value must be well-formed text: no lone surrogate.",\n    storage_value_too_large: `A stored value must be at most ${RUNTIME_LIMITS.storageValueChars} characters of JSON.`,\n    storage_unavailable: "This plugin\'s storage cannot be reached.",\n    document_changed: "The document changed before this call reached Hew, so nothing was read or written. Try again for the document open now."\n  };\n  function wellFormed(text) {\n    for (let i = 0; i < text.length; i++) {\n      const c = text.charCodeAt(i);\n      if (c < 55296 || c > 57343) continue;\n      if (c > 56319 || i + 1 >= text.length || (text.charCodeAt(i + 1) & 64512) !== 56320) return false;\n      i++;\n    }\n    return true;\n  }\n  function utf8Bytes(text, max) {\n    let n = 0;\n    for (let i = 0; i < text.length && n <= max; i++) {\n      const c = text.charCodeAt(i);\n      if (c < 128) n += 1;\n      else if (c < 2048) n += 2;\n      else if (c >= 55296 && c <= 56319 && i + 1 < text.length && (text.charCodeAt(i + 1) & 64512) === 56320) {\n        n += 4;\n        i++;\n      } else n += 3;\n    }\n    return n;\n  }\n  function limiter(limit) {\n    let running = 0;\n    const queue = [];\n    const next = () => {\n      if (running >= limit) return;\n      const go = queue.shift();\n      if (go === void 0) return;\n      running++;\n      go();\n    };\n    return (task) => new Promise((resolve, reject) => {\n      queue.push(() => {\n        task().then(resolve, reject).finally(() => {\n          running--;\n          next();\n        });\n      });\n      next();\n    });\n  }\n  function createRuntime(env) {\n    let info = null;\n    let markReady = () => {\n    };\n    const ready = new Promise((resolve) => {\n      markReady = resolve;\n    });\n    let outbox = [];\n    const post = (message, transfer) => {\n      if (transfer === void 0) env.post(message);\n      else env.post(message, transfer);\n    };\n    const send = (message, transfer) => {\n      if (outbox !== null) outbox.push({ message, transfer });\n      else post(message, transfer);\n    };\n    let consoleWindow = 0;\n    let consoleCount = 0;\n    let consoleDropped = 0;\n    const mirror = (level, args) => {\n      const now = env.now();\n      if (now - consoleWindow >= 1e3) {\n        if (consoleDropped > 0) {\n          send({ t: "console", level: "warn", args: [`${consoleDropped} console messages were dropped`], at: now });\n        }\n        consoleWindow = now;\n        consoleCount = 0;\n        consoleDropped = 0;\n      }\n      if (consoleCount >= RUNTIME_LIMITS.consolePerSecond) {\n        consoleDropped++;\n        return false;\n      }\n      consoleCount++;\n      send({ t: "console", level, args: args.slice(0, RUNTIME_LIMITS.consoleArgs).map(consoleText), at: now });\n      return true;\n    };\n    const reportError = (message, stack) => {\n      const out = { t: "error", message: cut2(message, RUNTIME_LIMITS.errorMessageChars) };\n      if (typeof stack === "string" && stack !== "") out.stack = cut2(stack, RUNTIME_LIMITS.errorStackChars);\n      send(out);\n    };\n    const realmState = createRealmState((what, e) => mirror("error", [`${what} threw`, e]));\n    const surfaces = createSurfaceHub();\n    const markReadyWhenComplete = () => {\n      if (info !== null && realmState.complete()) markReady();\n    };\n    const pendingBus = /* @__PURE__ */ new Map();\n    let lastGeneration;\n    const noteGeneration = (value) => {\n      if (typeof value === "object" && value !== null) {\n        const g = value.generation;\n        if (typeof g === "number" && Number.isSafeInteger(g)) lastGeneration = g;\n      }\n    };\n    const openForwards = /* @__PURE__ */ new Map();\n    let lastEntered;\n    const activeForward = () => {\n      if (openForwards.size === 0) return void 0;\n      if (openForwards.size === 1) return openForwards.keys().next().value;\n      return lastEntered !== void 0 && openForwards.has(lastEntered) ? lastEntered : void 0;\n    };\n    const dispatch = (request, bytes) => {\n      const frame = JSON.stringify(request);\n      if (frame.length > RUNTIME_LIMITS.frameChars) {\n        return Promise.reject(new RangeError(`the request to ${request.method} is too large to send`));\n      }\n      return new Promise((resolve, reject) => {\n        pendingBus.set(request.id, { resolve, reject });\n        const forward = activeForward();\n        const named = forward === void 0 ? {} : { forward };\n        if (bytes === void 0) send({ t: "bus", ...named, frame });\n        else send({ t: "bus_bytes", ...named, frame, bytes }, [bytes]);\n      });\n    };\n    const api = new HewApiClient({ dispatch: (request) => dispatch(request) });\n    let directId = 0;\n    const call = async (method, params) => {\n      const response = await dispatch({ jsonrpc: "2.0", id: `h${++directId}`, method, params });\n      if (response.error) throw new HewApiError(response.error);\n      return response.result;\n    };\n    const wrapped = async (method, params, bytes) => {\n      const response = await dispatch({ jsonrpc: "2.0", id: `h${++directId}`, method, params }, bytes);\n      if (response.error === void 0) return response.result;\n      const data = response.error.data;\n      if (typeof data?.refusal !== "string") throw new HewApiError(response.error);\n      throw new HewRefusal(data.refusal, typeof data.explanation === "string" ? data.explanation : response.error.message, data.detail);\n    };\n    const encode = (text) => new TextEncoder().encode(text).buffer;\n    const fileData = (data) => {\n      if (typeof data === "string") return encode(data);\n      if (Object.prototype.toString.call(data) === "[object ArrayBuffer]") return data;\n      if (ArrayBuffer.isView(data)) return new Uint8Array(new Uint8Array(data.buffer, data.byteOffset, data.byteLength)).buffer;\n      throw new TypeError("file data is an ArrayBuffer, a view of one, or text");\n    };\n    const files = {\n      saveTarget: async (opts) => await wrapped("hew.files.save_target", opts),\n      write: async (token, data) => await wrapped("hew.files.write", { token }, fileData(data)),\n      open: async (opts) => await wrapped("hew.files.open", opts)\n    };\n    const clipboard = {\n      readText: async () => (await wrapped("hew.clipboard.read_text", {})).text,\n      writeText: async (text) => {\n        if (typeof text !== "string") throw new TypeError("clipboard text is a string");\n        await wrapped("hew.clipboard.write_text", {}, encode(text));\n      }\n    };\n    const onBusBytesReply = (frame, buffers) => {\n      let parsed;\n      try {\n        parsed = JSON.parse(frame);\n      } catch {\n        return;\n      }\n      if (typeof parsed.id !== "string" && typeof parsed.id !== "number") return;\n      const waiter = pendingBus.get(parsed.id);\n      if (waiter === void 0) return;\n      pendingBus.delete(parsed.id);\n      const result = {\n        ...parsed.result,\n        files: (parsed.result?.files ?? []).map(({ name, format_id, buffer }) => ({ name, format_id, bytes: buffers[buffer] }))\n      };\n      waiter.resolve({ ...parsed, result });\n    };\n    const eventListeners = /* @__PURE__ */ new Map();\n    const deniedEvents = /* @__PURE__ */ new Set();\n    const subscribeEvent = (name) => {\n      api.event.subscribe({ events: [name] }).then((result) => {\n        const denied = result?.denied;\n        if (Array.isArray(denied) && denied.includes(name) && eventListeners.has(name)) deniedEvents.add(name);\n        else deniedEvents.delete(name);\n      }).catch((e) => mirror("warn", [`could not subscribe to ${name}`, e]));\n    };\n    const onBusFrame = (frame) => {\n      let parsed;\n      try {\n        parsed = JSON.parse(frame);\n      } catch {\n        return;\n      }\n      if (typeof parsed !== "object" || parsed === null) return;\n      const msg = parsed;\n      if (typeof msg.id === "string" || typeof msg.id === "number") {\n        const waiter = pendingBus.get(msg.id);\n        if (waiter === void 0) return;\n        pendingBus.delete(msg.id);\n        noteGeneration(msg.result);\n        waiter.resolve(parsed);\n        return;\n      }\n      if (typeof msg.method === "string" && msg.method.startsWith("hew.event.")) {\n        const name = msg.method.slice("hew.event.".length);\n        if (name === "document_changed") noteGeneration(msg.params);\n        for (const fn of [...eventListeners.get(name) ?? []]) {\n          try {\n            fn(msg.params);\n          } catch (e) {\n            mirror("error", [`a listener for ${name} threw`, e]);\n          }\n        }\n      }\n    };\n    let documentEpoch;\n    let helloEpoch;\n    const readEpoch = (value) => typeof value === "number" && Number.isSafeInteger(value) && value >= 0 ? value : void 0;\n    let nextRequest = 0;\n    const pendingStorage = /* @__PURE__ */ new Map();\n    const storageSlot = limiter(RUNTIME_LIMITS.storageOpen);\n    let storageOpen = 0;\n    let storageIdle = [];\n    const storageSettled = () => {\n      if (--storageOpen > 0) return;\n      const waiting = storageIdle;\n      storageIdle = [];\n      for (const fn of waiting) fn();\n    };\n    const storage = (scope2, op, key, value) => {\n      storageOpen++;\n      const epochAtCall = documentEpoch;\n      const request = storageSlot(\n        () => new Promise((resolve) => {\n          const id = ++nextRequest;\n          pendingStorage.set(id, { resolve });\n          const msg = { t: "storage", id, op, scope: scope2 };\n          if (key !== void 0) msg.key = key;\n          if (value !== void 0) msg.value = value;\n          const epoch = epochAtCall ?? helloEpoch;\n          if (scope2 === "document" && epoch !== void 0) msg.epoch = epoch;\n          send(msg);\n        })\n      );\n      void request.finally(storageSettled);\n      return request;\n    };\n    const storageFailed = (reply) => {\n      if (reply.ok) return null;\n      const name = /^[a-z][a-z0-9_]{0,63}$/.test(reply.error) ? reply.error : "storage_unavailable";\n      return new HewRefusal(name, STORAGE_TEXT[name] ?? STORAGE_TEXT.storage_unavailable);\n    };\n    const checkKey = (key) => {\n      if (typeof key !== "string" || key === "") throw new TypeError("a storage key is a non-empty string");\n      if (!wellFormed(key) || utf8Bytes(key, RUNTIME_LIMITS.storageKeyBytes) > RUNTIME_LIMITS.storageKeyBytes) {\n        throw new HewRefusal("storage_key_invalid", STORAGE_TEXT.storage_key_invalid);\n      }\n      return key;\n    };\n    const storageListeners = { plugin: /* @__PURE__ */ new Set(), document: /* @__PURE__ */ new Set() };\n    const documentListeners = [];\n    function area(scope2) {\n      return {\n        async get(key) {\n          const reply = await storage(scope2, "get", checkKey(key));\n          const failed = storageFailed(reply);\n          if (failed !== null) throw failed;\n          const value = reply.ok ? reply.value : null;\n          return typeof value === "string" ? JSON.parse(value) : void 0;\n        },\n        async set(key, value) {\n          const k = checkKey(key);\n          const text = JSON.stringify(value);\n          if (typeof text !== "string") throw new TypeError("a stored value must be JSON (not undefined or a function)");\n          if (text.length > RUNTIME_LIMITS.storageValueChars) {\n            throw new HewRefusal("storage_value_too_large", STORAGE_TEXT.storage_value_too_large);\n          }\n          const failed = storageFailed(await storage(scope2, "set", k, text));\n          if (failed !== null) throw failed;\n        },\n        async delete(key) {\n          const failed = storageFailed(await storage(scope2, "delete", checkKey(key)));\n          if (failed !== null) throw failed;\n        },\n        async list() {\n          const reply = await storage(scope2, "list");\n          const failed = storageFailed(reply);\n          if (failed !== null) throw failed;\n          return reply.ok ? [...reply.keys ?? []] : [];\n        },\n        onChange(fn) {\n          storageListeners[scope2].add(fn);\n          return () => {\n            storageListeners[scope2].delete(fn);\n          };\n        }\n      };\n    }\n    const pendingFiles = /* @__PURE__ */ new Map();\n    const fileSlot = limiter(RUNTIME_LIMITS.filesOpen);\n    const handlers = /* @__PURE__ */ new Map();\n    const unloadListeners = [];\n    const grantListeners = [];\n    const replyForward = (id, reply) => {\n      const entry = openForwards.get(id);\n      openForwards.delete(id);\n      if (entry?.cancelled === true) return;\n      let text;\n      try {\n        text = JSON.stringify(reply);\n      } catch (e) {\n        reportError(`the result could not be sent: ${e instanceof Error ? e.message : String(e)}`);\n        text = \'{"failed":"crashed"}\';\n      }\n      if (text.length > RUNTIME_LIMITS.frameChars) {\n        reportError("the result is too large to send");\n        text = \'{"failed":"crashed"}\';\n      }\n      send({ t: "forward_reply", id, reply: text });\n    };\n    const onForward = (m) => {\n      const handler = handlers.get(m.local);\n      if (handler === void 0) {\n        send({ t: "forward_reply", id: m.id, reply: \'{"failed":"no_handler"}\' });\n        return;\n      }\n      const controller = new AbortController();\n      openForwards.set(m.id, { controller, cancelled: false });\n      lastEntered = m.id;\n      let params;\n      let caller;\n      try {\n        params = JSON.parse(m.params);\n        caller = JSON.parse(m.caller);\n      } catch {\n        replyForward(m.id, { failed: "crashed" });\n        return;\n      }\n      const ctx = {\n        caller,\n        origin: m.origin === "user" ? "user" : null,\n        signal: controller.signal,\n        progress(fraction, label) {\n          if (!openForwards.has(m.id)) return;\n          const f = typeof fraction === "number" && Number.isFinite(fraction) ? Math.min(1, Math.max(0, fraction)) : null;\n          const msg = { t: "forward_progress", id: m.id, fraction: f };\n          if (typeof label === "string") msg.label = cut2(label, RUNTIME_LIMITS.progressLabelChars);\n          send(msg);\n        },\n        document: info?.plugin.document ?? "",\n        activation: info?.activation ?? null\n      };\n      let result;\n      try {\n        result = handler(params, ctx);\n      } catch (e) {\n        settleThrown(m.id, e);\n        return;\n      }\n      Promise.resolve(result).then(\n        (value) => replyForward(m.id, { ok: value === void 0 ? null : value }),\n        (e) => settleThrown(m.id, e)\n      );\n    };\n    const settleThrown = (id, e) => {\n      if (openForwards.get(id)?.cancelled === true) {\n        openForwards.delete(id);\n        return;\n      }\n      if (e instanceof HewRefusal) {\n        replyForward(id, { refusal: { name: e.name, explanation: cut2(e.explanation, RUNTIME_LIMITS.refusalExplanationChars), detail: e.detail } });\n        return;\n      }\n      replyForward(id, { failed: "crashed" });\n      reportError(e instanceof Error ? `${e.name}: ${e.message}` : `a command handler failed: ${consoleText(e)}`, e instanceof Error ? e.stack : void 0);\n    };\n    let unloading = false;\n    const receive = (message, ports) => {\n      if (typeof message !== "object" || message === null) return;\n      const m = message;\n      switch (m.t) {\n        case "hello": {\n          if (info !== null) return;\n          let grant = null;\n          try {\n            grant = JSON.parse(m.grant);\n          } catch {\n          }\n          info = {\n            plugin: {\n              id: m.plugin,\n              version: m.version,\n              grant,\n              api: 1,\n              document: m.document,\n              documentId: typeof m.document_id === "string" ? m.document_id : null,\n              features: [...m.features]\n            },\n            locale: m.locale,\n            theme: m.theme,\n            activation: m.activation\n          };\n          documentEpoch = readEpoch(m.document_epoch) ?? 0;\n          helloEpoch = documentEpoch;\n          env.post({ t: "hello_ack" });\n          const queued = outbox ?? [];\n          outbox = null;\n          for (const { message: q, transfer } of queued) {\n            if (q.t === "storage" && q.scope === "document" && q.epoch === void 0) q.epoch = documentEpoch;\n            post(q, transfer);\n          }\n          markReadyWhenComplete();\n          return;\n        }\n        case "units":\n          realmState.receiveUnits(m);\n          markReadyWhenComplete();\n          return;\n        case "theme":\n          realmState.receiveTheme(m);\n          markReadyWhenComplete();\n          return;\n        case "surface_open":\n          if (!unloading && ports?.length === 1) surfaces.open(m.window, m.surface, ports[0]);\n          return;\n        case "surface_gone":\n          surfaces.gone(m.surface);\n          return;\n        case "bus":\n          onBusFrame(m.frame);\n          return;\n        case "bus_bytes":\n          onBusBytesReply(m.frame, m.buffers);\n          return;\n        case "forward":\n          onForward(m);\n          return;\n        case "forward_cancel": {\n          const entry = openForwards.get(m.id);\n          if (entry !== void 0) {\n            entry.cancelled = true;\n            entry.controller.abort();\n          }\n          return;\n        }\n        case "storage_reply": {\n          const waiter = pendingStorage.get(m.id);\n          if (waiter === void 0) return;\n          pendingStorage.delete(m.id);\n          waiter.resolve(m);\n          return;\n        }\n        case "storage_changed":\n          for (const fn of [...storageListeners[m.scope === "document" ? "document" : "plugin"]]) {\n            try {\n              fn([...m.keys]);\n            } catch (e) {\n              mirror("error", ["a storage listener threw", e]);\n            }\n          }\n          return;\n        case "files": {\n          const waiter = pendingFiles.get(m.id);\n          if (waiter === void 0) return;\n          pendingFiles.delete(m.id);\n          const entry = m.entries.find((e) => e.path === waiter.path);\n          if (entry !== void 0) waiter.resolve(entry.bytes);\n          else waiter.reject(new HewRefusal("file_missing", `The plugin has no file "${cut2(waiter.path, 200)}".`));\n          return;\n        }\n        case "unload": {\n          if (unloading) return;\n          unloading = true;\n          for (const [, entry] of openForwards) entry.controller.abort();\n          surfaces.closeAll();\n          const waits = [];\n          for (const fn of unloadListeners) {\n            try {\n              const result = fn(m.reason);\n              if (typeof result?.then === "function") {\n                waits.push(Promise.resolve(result).catch((e) => mirror("error", ["an unload listener failed", e])));\n              }\n            } catch (e) {\n              mirror("error", ["an unload listener threw", e]);\n            }\n          }\n          const storageDone = () => storageOpen === 0 ? Promise.resolve() : new Promise((resolve) => storageIdle.push(resolve));\n          if (waits.length === 0 && storageOpen === 0) {\n            env.post({ t: "unloaded" });\n            return;\n          }\n          let timer;\n          const limit = new Promise((resolve) => {\n            timer = setTimeout(resolve, RUNTIME_LIMITS.unloadWaitMs);\n          });\n          void Promise.race([Promise.allSettled(waits).then(storageDone), limit]).then(() => {\n            clearTimeout(timer);\n            env.post({ t: "unloaded" });\n          });\n          return;\n        }\n        case "document": {\n          if (info === null) return;\n          const documentId = typeof m.document_id === "string" ? m.document_id : null;\n          info.plugin.documentId = documentId;\n          documentEpoch = readEpoch(m.epoch) ?? documentEpoch;\n          for (const fn of [...documentListeners]) {\n            try {\n              fn(documentId);\n            } catch (e) {\n              mirror("error", ["a document listener threw", e]);\n            }\n          }\n          return;\n        }\n        case "grant": {\n          if (info === null || typeof m.grant !== "string") return;\n          let grant = null;\n          try {\n            grant = JSON.parse(m.grant);\n          } catch {\n            return;\n          }\n          info.plugin.grant = grant;\n          for (const name of [...deniedEvents]) {\n            if (eventListeners.has(name)) subscribeEvent(name);\n            else deniedEvents.delete(name);\n          }\n          for (const fn of [...grantListeners]) {\n            try {\n              fn(grant);\n            } catch (e) {\n              mirror("error", ["a grant listener threw", e]);\n            }\n          }\n          return;\n        }\n        case "ping":\n          env.post({ t: "pong", n: m.n });\n          return;\n      }\n    };\n    const hew = {\n      ready,\n      get plugin() {\n        return info?.plugin ?? null;\n      },\n      get locale() {\n        return info?.locale ?? null;\n      },\n      get theme() {\n        return realmState.theme() ?? info?.theme ?? null;\n      },\n      onThemeChange: (fn) => realmState.onThemeChange(fn),\n      units: createUnits(realmState),\n      surfaces: surfaces.api,\n      api,\n      transact(commands, opts = {}) {\n        const params = { commands };\n        if (opts.label !== void 0) params.label = opts.label;\n        if (opts.coalesce !== void 0) params.coalesce = opts.coalesce;\n        const expect = opts.expect ?? lastGeneration;\n        if (expect !== void 0) params.expect_generation = expect;\n        return call("hew.doc.transact", params);\n      },\n      async commit(fn, opts = {}) {\n        for (let attempt = 0; ; attempt++) {\n          const doc = await api.query.scene({});\n          const commands = await fn(doc);\n          try {\n            return await hew.transact(commands, { label: opts.label, expect: doc.generation });\n          } catch (e) {\n            if (attempt === 0 && e instanceof HewApiError && e.refusal?.refusal === "generation_moved") continue;\n            throw e;\n          }\n        }\n      },\n      commands: {\n        handle(local, handler) {\n          if (typeof local !== "string" || local === "") throw new TypeError("a command id is a non-empty string");\n          if (typeof handler !== "function") throw new TypeError("a command handler is a function");\n          handlers.set(local, handler);\n        }\n      },\n      events: {\n        on(name, fn) {\n          let set = eventListeners.get(name);\n          if (set === void 0) {\n            set = /* @__PURE__ */ new Set();\n            eventListeners.set(name, set);\n            subscribeEvent(name);\n          }\n          set.add(fn);\n        },\n        off(name, fn) {\n          const set = eventListeners.get(name);\n          if (set === void 0) return;\n          set.delete(fn);\n          if (set.size === 0) {\n            eventListeners.delete(name);\n            deniedEvents.delete(name);\n            api.event.unsubscribe({ events: [name] }).catch(() => {\n            });\n          }\n        }\n      },\n      storage: Object.assign(area("plugin"), { document: area("document") }),\n      assets: {\n        bytes(path) {\n          if (typeof path !== "string" || path === "") return Promise.reject(new TypeError("a path is a non-empty string"));\n          if (path.length > RUNTIME_LIMITS.pathChars) {\n            return Promise.reject(new HewRefusal("file_missing", "The plugin has no file with a path that long."));\n          }\n          return fileSlot(\n            () => new Promise((resolve, reject) => {\n              const id = ++nextRequest;\n              pendingFiles.set(id, { path, resolve, reject });\n              send({ t: "files", id, paths: [path] });\n            })\n          );\n        },\n        async url(path) {\n          const bytes = await hew.assets.bytes(path);\n          return URL.createObjectURL(new Blob([bytes]));\n        }\n      },\n      files,\n      clipboard,\n      lifecycle: {\n        on(event, fn) {\n          if (typeof fn !== "function") return;\n          if (event === "unload") unloadListeners.push(fn);\n          else if (event === "grant") grantListeners.push(fn);\n          else if (event === "document") documentListeners.push(fn);\n        }\n      },\n      supports(name) {\n        return info?.plugin.features.includes(name) ?? false;\n      }\n    };\n    for (const level of ["log", "info", "warn", "error"]) {\n      const original = env.console[level].bind(env.console);\n      env.console[level] = (...args) => {\n        if (mirror(level, args)) original(...args);\n      };\n    }\n    return { hew, receive, reportError };\n  }\n\n  // src/lockdown.ts\n  function lockdown(g) {\n    "use strict";\n    const SOURCE = `(${lockdown.toString()})(self);`;\n    const O = Object;\n    const hasOwn = (o, k) => O.prototype.hasOwnProperty.call(o, k);\n    const GLOBAL = [\n      // Storage that outlives the plugin, or is shared, outside its own store.\n      "caches",\n      "CacheStorage",\n      "Cache",\n      "indexedDB",\n      "IDBFactory",\n      "IDBDatabase",\n      "IDBTransaction",\n      "IDBRequest",\n      "IDBOpenDBRequest",\n      "IDBObjectStore",\n      "IDBIndex",\n      "IDBCursor",\n      "IDBCursorWithValue",\n      "IDBKeyRange",\n      "IDBVersionChangeEvent",\n      "IDBRecord",\n      "StorageManager",\n      "LockManager",\n      "Lock",\n      "CookieStore",\n      "cookieStore",\n      "webkitRequestFileSystem",\n      "webkitRequestFileSystemSync",\n      "webkitResolveLocalFileSystemURL",\n      "webkitResolveLocalFileSystemSyncURL",\n      "requestFileSystem",\n      "FileSystemHandle",\n      "FileSystemFileHandle",\n      "FileSystemDirectoryHandle",\n      "FileSystemSyncAccessHandle",\n      "FileSystemWritableFileStream",\n      // Channels to other code or to the network.\n      "BroadcastChannel",\n      "SharedWorker",\n      "WebSocket",\n      "WebSocketStream",\n      "WebSocketError",\n      "EventSource",\n      "XMLHttpRequest",\n      "XMLHttpRequestEventTarget",\n      "XMLHttpRequestUpload",\n      "fetch",\n      "importScripts",\n      "WebTransport",\n      "WebTransportError",\n      "WebTransportBidirectionalStream",\n      "WebTransportDatagramDuplexStream",\n      "RTCDataChannel",\n      "FontFace",\n      "FontFaceSet",\n      "fonts",\n      // Ambient authority a background script has no use for.\n      "Notification",\n      "PushManager",\n      "PushSubscription",\n      "PushSubscriptionOptions",\n      "ServiceWorker",\n      "ServiceWorkerContainer",\n      "ServiceWorkerRegistration",\n      "NavigationPreloadManager",\n      "BackgroundFetchManager",\n      "BackgroundFetchRecord",\n      "BackgroundFetchRegistration",\n      "SyncManager",\n      "PeriodicSyncManager"\n    ];\n    const NAVIGATOR = ["serviceWorker", "locks", "storage", "storageBuckets", "sendBeacon", "usb", "serial", "hid", "bluetooth"];\n    const strip = (obj, name) => {\n      for (let o = obj; o !== null; o = O.getPrototypeOf(o)) {\n        if (!hasOwn(o, name)) continue;\n        try {\n          delete o[name];\n        } catch {\n        }\n        if (hasOwn(o, name)) {\n          try {\n            ;\n            o[name] = void 0;\n          } catch {\n          }\n        }\n      }\n      try {\n        O.defineProperty(obj, name, { value: void 0, writable: false, enumerable: false, configurable: false });\n      } catch {\n      }\n    };\n    const URL_ = g.URL;\n    const Blob_ = g.Blob;\n    const Worker_ = g.Worker;\n    if (typeof URL_ === "function" && typeof Blob_ === "function") {\n      const create = URL_.createObjectURL;\n      const revoke = URL_.revokeObjectURL;\n      const minted = /* @__PURE__ */ new Map();\n      const createObjectURL = function createObjectURL2(obj) {\n        const url = create.call(URL_, obj);\n        if (obj instanceof Blob_) minted.set(url, obj);\n        return url;\n      };\n      const revokeObjectURL = function revokeObjectURL2(url) {\n        minted.delete(String(url));\n        revoke.call(URL_, url);\n      };\n      O.defineProperty(URL_, "createObjectURL", { value: createObjectURL, writable: false, enumerable: true, configurable: false });\n      O.defineProperty(URL_, "revokeObjectURL", { value: revokeObjectURL, writable: false, enumerable: true, configurable: false });\n      if (typeof Worker_ === "function") {\n        const Locked = function Worker(url, options) {\n          if (new.target === void 0) throw new TypeError("Failed to construct \'Worker\': Please use the \'new\' operator.");\n          if (options != null && options.type === "module") {\n            throw new DOMException("A plugin starts only classic Workers.", "SecurityError");\n          }\n          const blob = minted.get(String(url));\n          if (blob === void 0) throw new DOMException("A plugin starts a Worker only from a blob: URL it made.", "SecurityError");\n          const inner = create.call(URL_, new Blob_([SOURCE, "\\n;\\n", blob], { type: "text/javascript" }));\n          return new Worker_(inner, options);\n        };\n        O.defineProperty(Locked, "prototype", { value: Worker_.prototype, writable: false, enumerable: false, configurable: false });\n        try {\n          O.defineProperty(Worker_.prototype, "constructor", { value: Locked, writable: false, enumerable: false, configurable: false });\n        } catch {\n        }\n        for (let o = g; o !== null; o = O.getPrototypeOf(o)) {\n          if (o !== g && hasOwn(o, "Worker")) strip(o, "Worker");\n        }\n        O.defineProperty(g, "Worker", { value: Locked, writable: false, enumerable: false, configurable: false });\n      }\n    }\n    for (const name of GLOBAL) strip(g, name);\n    const nav = g.navigator;\n    if (nav !== void 0 && nav !== null) for (const name of NAVIGATOR) strip(nav, name);\n  }\n\n  // src/runtime.ts\n  lockdown(globalThis);\n  var scope = globalThis;\n  var port = null;\n  var runtime = createRuntime({\n    post(message, transfer) {\n      port?.postMessage(message, transfer ?? []);\n    },\n    console: scope.console,\n    now: () => Date.now()\n  });\n  var onPort = (ev) => {\n    const data = ev.data;\n    if (port !== null || data === null || typeof data !== "object" || data.t !== "port" || ev.ports.length !== 1) return;\n    scope.removeEventListener("message", onPort);\n    port = ev.ports[0];\n    port.onmessage = (e) => runtime.receive(e.data, e.ports);\n    port.start();\n  };\n  scope.addEventListener("message", onPort);\n  scope.addEventListener("error", (ev) => {\n    const err = ev.error;\n    runtime.reportError(\n      err instanceof Error ? `${err.name}: ${err.message}` : String(ev.message),\n      err instanceof Error ? err.stack : void 0\n    );\n  });\n  scope.addEventListener("unhandledrejection", (ev) => {\n    const reason = ev.reason;\n    scope.console.error("an unhandled promise rejection:", reason instanceof Error ? `${reason.name}: ${reason.message}` : reason);\n  });\n  scope.hew = runtime.hew;\n  scope.HewRefusal = HewRefusal;\n})();\n', "\n;\n", main], { type: "text/javascript" }));
        worker = new Worker(url);
      } catch (e) {
        fail(e instanceof Error ? `${e.name}: ${e.message}` : e);
        return;
      }
      worker.onerror = (e) => fail(e.message || "the plugin stopped with an error");
      worker.onmessageerror = () => fail("the plugin sent a message that could not be read");
      worker.postMessage({ t: "port" }, [ev.ports[0]]);
      control.postMessage({ t: "booted" });
    };
    window.addEventListener("message", function once(ev) {
      if (ev.source !== window.parent) return;
      const d = ev.data;
      if (d === null || typeof d !== "object" || d.hew !== "port" || d.nonce !== nonce || ev.ports.length !== 1) return;
      window.removeEventListener("message", once);
      control = ev.ports[0];
      control.onmessage = onBoot;
      control.start();
    });
    window.parent.postMessage({ hew: "ready", nonce }, "*");
  })();
})();
