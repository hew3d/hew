"use strict";
(() => {
  var __create = Object.create;
  var __defProp = Object.defineProperty;
  var __getOwnPropDesc = Object.getOwnPropertyDescriptor;
  var __getOwnPropNames = Object.getOwnPropertyNames;
  var __getProtoOf = Object.getPrototypeOf;
  var __hasOwnProp = Object.prototype.hasOwnProperty;
  var __commonJS = (cb, mod) => function __require() {
    try {
      return mod || (0, cb[__getOwnPropNames(cb)[0]])((mod = { exports: {} }).exports, mod), mod.exports;
    } catch (e) {
      throw mod = 0, e;
    }
  };
  var __copyProps = (to, from, except, desc) => {
    if (from && typeof from === "object" || typeof from === "function") {
      for (let key of __getOwnPropNames(from))
        if (!__hasOwnProp.call(to, key) && key !== except)
          __defProp(to, key, { get: () => from[key], enumerable: !(desc = __getOwnPropDesc(from, key)) || desc.enumerable });
    }
    return to;
  };
  var __toESM = (mod, isNodeMode, target) => (target = mod != null ? __create(__getProtoOf(mod)) : {}, __copyProps(
    // If the importer is in node compatibility mode or this is not an ESM
    // file that has been converted to a CommonJS file using a Babel-
    // compatible transform (i.e. "__esModule" has not been set), then set
    // "default" to the CommonJS "module.exports" for node compatibility.
    isNodeMode || !mod || !mod.__esModule ? __defProp(target, "default", { value: mod, enumerable: true }) : target,
    mod
  ));

  // ../../node_modules/.pnpm/moo@0.5.3/node_modules/moo/moo.js
  var require_moo = __commonJS({
    "../../node_modules/.pnpm/moo@0.5.3/node_modules/moo/moo.js"(exports, module) {
      (function(root, factory) {
        if (typeof define === "function" && define.amd) {
          define([], factory);
        } else if (typeof module === "object" && module.exports) {
          module.exports = factory();
        } else {
          root.moo = factory();
        }
      })(exports, function() {
        "use strict";
        var hasOwnProperty = Object.prototype.hasOwnProperty;
        var toString = Object.prototype.toString;
        var hasSticky = typeof new RegExp().sticky === "boolean";
        function isRegExp(o) {
          return o && toString.call(o) === "[object RegExp]";
        }
        function isObject(o) {
          return o && typeof o === "object" && !isRegExp(o) && !Array.isArray(o);
        }
        function reEscape(s) {
          return s.replace(/[-\/\\^$*+?.()|[\]{}]/g, function(x) {
            if (x === "-") return "\\x2d";
            return "\\" + x;
          });
        }
        function reGroups(s) {
          var re = new RegExp("|" + s);
          return re.exec("").length - 1;
        }
        function reCapture(s) {
          return "(" + s + ")";
        }
        function reUnion(regexps) {
          if (!regexps.length) return "(?!)";
          var source = regexps.map(function(s) {
            return "(?:" + s + ")";
          }).join("|");
          return "(?:" + source + ")";
        }
        function regexpOrLiteral(obj) {
          if (typeof obj === "string") {
            return "(?:" + reEscape(obj) + ")";
          } else if (isRegExp(obj)) {
            if (obj.ignoreCase) throw new Error("RegExp /i flag not allowed");
            if (obj.global) throw new Error("RegExp /g flag is implied");
            if (obj.sticky) throw new Error("RegExp /y flag is implied");
            if (obj.multiline) throw new Error("RegExp /m flag is implied");
            return obj.source;
          } else {
            throw new Error("Not a pattern: " + obj);
          }
        }
        function pad(s, length) {
          if (s.length > length) {
            return s;
          }
          return Array(length - s.length + 1).join(" ") + s;
        }
        function lastNLines(string, numLines) {
          var position = string.length;
          var lineBreaks = 0;
          while (true) {
            var idx = string.lastIndexOf("\n", position - 1);
            if (idx === -1) {
              break;
            } else {
              lineBreaks++;
            }
            position = idx;
            if (lineBreaks === numLines) {
              break;
            }
            if (position === 0) {
              break;
            }
          }
          var startPosition = lineBreaks < numLines ? 0 : position + 1;
          return string.substring(startPosition).split("\n");
        }
        function objectToRules(object) {
          var keys = Object.getOwnPropertyNames(object);
          var result = [];
          for (var i = 0; i < keys.length; i++) {
            var key = keys[i];
            var thing = object[key];
            var rules = [].concat(thing);
            if (key === "include") {
              for (var j = 0; j < rules.length; j++) {
                result.push({ include: rules[j] });
              }
              continue;
            }
            var match = [];
            rules.forEach(function(rule) {
              if (isObject(rule)) {
                if (match.length) result.push(ruleOptions(key, match));
                result.push(ruleOptions(key, rule));
                match = [];
              } else {
                match.push(rule);
              }
            });
            if (match.length) result.push(ruleOptions(key, match));
          }
          return result;
        }
        function arrayToRules(array) {
          var result = [];
          for (var i = 0; i < array.length; i++) {
            var obj = array[i];
            if (obj.include) {
              var include = [].concat(obj.include);
              for (var j = 0; j < include.length; j++) {
                result.push({ include: include[j] });
              }
              continue;
            }
            if (!obj.type) {
              throw new Error("Rule has no type: " + JSON.stringify(obj));
            }
            result.push(ruleOptions(obj.type, obj));
          }
          return result;
        }
        function ruleOptions(type, obj) {
          if (!isObject(obj)) {
            obj = { match: obj };
          }
          if (obj.include) {
            throw new Error("Matching rules cannot also include states");
          }
          var options = {
            defaultType: type,
            lineBreaks: !!obj.error || !!obj.fallback,
            pop: false,
            next: null,
            push: null,
            error: false,
            fallback: false,
            value: null,
            type: null,
            shouldThrow: false
          };
          for (var key in obj) {
            if (hasOwnProperty.call(obj, key)) {
              options[key] = obj[key];
            }
          }
          if (typeof options.type === "string" && type !== options.type) {
            throw new Error("Type transform cannot be a string (type '" + options.type + "' for token '" + type + "')");
          }
          var match = options.match;
          options.match = Array.isArray(match) ? match : match ? [match] : [];
          options.match.sort(function(a, b) {
            return isRegExp(a) && isRegExp(b) ? 0 : isRegExp(b) ? -1 : isRegExp(a) ? 1 : b.length - a.length;
          });
          return options;
        }
        function toRules(spec) {
          return Array.isArray(spec) ? arrayToRules(spec) : objectToRules(spec);
        }
        var defaultErrorRule = ruleOptions("error", { lineBreaks: true, shouldThrow: true });
        function compileRules(rules, hasStates) {
          var errorRule = null;
          var fast = /* @__PURE__ */ Object.create(null);
          var fastAllowed = true;
          var unicodeFlag = null;
          var groups = [];
          var parts = [];
          for (var i = 0; i < rules.length; i++) {
            if (rules[i].fallback) {
              fastAllowed = false;
            }
          }
          for (var i = 0; i < rules.length; i++) {
            var options = rules[i];
            if (options.include) {
              throw new Error("Inheritance is not allowed in stateless lexers");
            }
            if (options.error || options.fallback) {
              if (errorRule) {
                if (!options.fallback === !errorRule.fallback) {
                  throw new Error("Multiple " + (options.fallback ? "fallback" : "error") + " rules not allowed (for token '" + options.defaultType + "')");
                } else {
                  throw new Error("fallback and error are mutually exclusive (for token '" + options.defaultType + "')");
                }
              }
              errorRule = options;
            }
            var match = options.match.slice();
            if (fastAllowed) {
              while (match.length && typeof match[0] === "string" && match[0].length === 1) {
                var word = match.shift();
                fast[word.charCodeAt(0)] = options;
              }
            }
            if (options.pop || options.push || options.next) {
              if (!hasStates) {
                throw new Error("State-switching options are not allowed in stateless lexers (for token '" + options.defaultType + "')");
              }
              if (options.fallback) {
                throw new Error("State-switching options are not allowed on fallback tokens (for token '" + options.defaultType + "')");
              }
            }
            if (match.length === 0) {
              continue;
            }
            fastAllowed = false;
            groups.push(options);
            for (var j = 0; j < match.length; j++) {
              var obj = match[j];
              if (!isRegExp(obj)) {
                continue;
              }
              if (unicodeFlag === null) {
                unicodeFlag = obj.unicode;
              } else if (unicodeFlag !== obj.unicode && options.fallback === false) {
                throw new Error("If one rule is /u then all must be");
              }
            }
            var pat = reUnion(match.map(regexpOrLiteral));
            var regexp = new RegExp(pat);
            if (regexp.test("")) {
              throw new Error("RegExp matches empty string: " + regexp);
            }
            var groupCount = reGroups(pat);
            if (groupCount > 0) {
              throw new Error("RegExp has capture groups: " + regexp + "\nUse (?: \u2026 ) instead");
            }
            if (!options.lineBreaks && regexp.test("\n")) {
              throw new Error("Rule should declare lineBreaks: " + regexp);
            }
            parts.push(reCapture(pat));
          }
          var fallbackRule = errorRule && errorRule.fallback;
          var flags = hasSticky && !fallbackRule ? "ym" : "gm";
          var suffix = hasSticky || fallbackRule ? "" : "|";
          if (unicodeFlag === true) flags += "u";
          var combined = new RegExp(reUnion(parts) + suffix, flags);
          return { regexp: combined, groups, fast, error: errorRule || defaultErrorRule };
        }
        function compile(rules) {
          var result = compileRules(toRules(rules));
          return new Lexer({ start: result }, "start");
        }
        function checkStateGroup(g, name, map) {
          var state = g && (g.push || g.next);
          if (state && !map[state]) {
            throw new Error("Missing state '" + state + "' (in token '" + g.defaultType + "' of state '" + name + "')");
          }
          if (g && g.pop && +g.pop !== 1) {
            throw new Error("pop must be 1 (in token '" + g.defaultType + "' of state '" + name + "')");
          }
        }
        function compileStates(states2, start) {
          var all = states2.$all ? toRules(states2.$all) : [];
          delete states2.$all;
          var keys = Object.getOwnPropertyNames(states2);
          if (!start) start = keys[0];
          var ruleMap = /* @__PURE__ */ Object.create(null);
          for (var i = 0; i < keys.length; i++) {
            var key = keys[i];
            ruleMap[key] = toRules(states2[key]).concat(all);
          }
          for (var i = 0; i < keys.length; i++) {
            var key = keys[i];
            var rules = ruleMap[key];
            var included = /* @__PURE__ */ Object.create(null);
            for (var j = 0; j < rules.length; j++) {
              var rule = rules[j];
              if (!rule.include) continue;
              var splice = [j, 1];
              if (rule.include !== key && !included[rule.include]) {
                included[rule.include] = true;
                var newRules = ruleMap[rule.include];
                if (!newRules) {
                  throw new Error("Cannot include nonexistent state '" + rule.include + "' (in state '" + key + "')");
                }
                for (var k = 0; k < newRules.length; k++) {
                  var newRule = newRules[k];
                  if (rules.indexOf(newRule) !== -1) continue;
                  splice.push(newRule);
                }
              }
              rules.splice.apply(rules, splice);
              j--;
            }
          }
          var map = /* @__PURE__ */ Object.create(null);
          for (var i = 0; i < keys.length; i++) {
            var key = keys[i];
            map[key] = compileRules(ruleMap[key], true);
          }
          for (var i = 0; i < keys.length; i++) {
            var name = keys[i];
            var state = map[name];
            var groups = state.groups;
            for (var j = 0; j < groups.length; j++) {
              checkStateGroup(groups[j], name, map);
            }
            var fastKeys = Object.getOwnPropertyNames(state.fast);
            for (var j = 0; j < fastKeys.length; j++) {
              checkStateGroup(state.fast[fastKeys[j]], name, map);
            }
          }
          return new Lexer(map, start);
        }
        function keywordTransform(map) {
          var isMap = typeof Map !== "undefined";
          var reverseMap = isMap ? /* @__PURE__ */ new Map() : /* @__PURE__ */ Object.create(null);
          var types = Object.getOwnPropertyNames(map);
          for (var i = 0; i < types.length; i++) {
            var tokenType = types[i];
            var item = map[tokenType];
            var keywordList = Array.isArray(item) ? item : [item];
            keywordList.forEach(function(keyword) {
              if (typeof keyword !== "string") {
                throw new Error("keyword must be string (in keyword '" + tokenType + "')");
              }
              if (isMap) {
                reverseMap.set(keyword, tokenType);
              } else {
                reverseMap[keyword] = tokenType;
              }
            });
          }
          return function(k) {
            return isMap ? reverseMap.get(k) : reverseMap[k];
          };
        }
        var Lexer = function(states2, state) {
          this.startState = state;
          this.states = states2;
          this.buffer = "";
          this.stack = [];
          this.reset();
        };
        Lexer.prototype.reset = function(data, info) {
          this.buffer = data || "";
          this.index = 0;
          this.line = info ? info.line : 1;
          this.col = info ? info.col : 1;
          this.queuedToken = info ? info.queuedToken : null;
          this.queuedText = info ? info.queuedText : "";
          this.queuedThrow = info ? info.queuedThrow : null;
          this.setState(info ? info.state : this.startState);
          this.stack = info && info.stack ? info.stack.slice() : [];
          return this;
        };
        Lexer.prototype.save = function() {
          return {
            line: this.line,
            col: this.col,
            state: this.state,
            stack: this.stack.slice(),
            queuedToken: this.queuedToken,
            queuedText: this.queuedText,
            queuedThrow: this.queuedThrow
          };
        };
        Lexer.prototype.setState = function(state) {
          if (!state || this.state === state) return;
          this.state = state;
          var info = this.states[state];
          this.groups = info.groups;
          this.error = info.error;
          this.re = info.regexp;
          this.fast = info.fast;
        };
        Lexer.prototype.popState = function() {
          this.setState(this.stack.pop());
        };
        Lexer.prototype.pushState = function(state) {
          this.stack.push(this.state);
          this.setState(state);
        };
        var eat = hasSticky ? function(re, buffer) {
          return re.exec(buffer);
        } : function(re, buffer) {
          var match = re.exec(buffer);
          if (match[0].length === 0) {
            return null;
          }
          return match;
        };
        Lexer.prototype._getGroup = function(match) {
          var groupCount = this.groups.length;
          for (var i = 0; i < groupCount; i++) {
            if (match[i + 1] !== void 0) {
              return this.groups[i];
            }
          }
          throw new Error("Cannot find token type for matched text");
        };
        function tokenToString() {
          return this.value;
        }
        Lexer.prototype.next = function() {
          var index = this.index;
          if (this.queuedGroup) {
            var token = this._token(this.queuedGroup, this.queuedText, index);
            this.queuedGroup = null;
            this.queuedText = "";
            return token;
          }
          var buffer = this.buffer;
          if (index === buffer.length) {
            return;
          }
          var group = this.fast[buffer.charCodeAt(index)];
          if (group) {
            return this._token(group, buffer.charAt(index), index);
          }
          var re = this.re;
          re.lastIndex = index;
          var match = eat(re, buffer);
          var error = this.error;
          if (match == null) {
            return this._token(error, buffer.slice(index, buffer.length), index);
          }
          var group = this._getGroup(match);
          var text = match[0];
          if (error.fallback && match.index !== index) {
            this.queuedGroup = group;
            this.queuedText = text;
            return this._token(error, buffer.slice(index, match.index), index);
          }
          return this._token(group, text, index);
        };
        Lexer.prototype._token = function(group, text, offset) {
          var lineBreaks = 0;
          if (group.lineBreaks) {
            var matchNL = /\n/g;
            var nl = 1;
            if (text === "\n") {
              lineBreaks = 1;
            } else {
              while (matchNL.exec(text)) {
                lineBreaks++;
                nl = matchNL.lastIndex;
              }
            }
          }
          var token = {
            type: typeof group.type === "function" && group.type(text) || group.defaultType,
            value: typeof group.value === "function" ? group.value(text) : text,
            text,
            toString: tokenToString,
            offset,
            lineBreaks,
            line: this.line,
            col: this.col
          };
          var size = text.length;
          this.index += size;
          this.line += lineBreaks;
          if (lineBreaks !== 0) {
            this.col = size - nl + 1;
          } else {
            this.col += size;
          }
          if (group.shouldThrow) {
            var err = new Error(this.formatError(token, "invalid syntax"));
            throw err;
          }
          if (group.pop) this.popState();
          else if (group.push) this.pushState(group.push);
          else if (group.next) this.setState(group.next);
          return token;
        };
        if (typeof Symbol !== "undefined" && Symbol.iterator) {
          var LexerIterator = function(lexer2) {
            this.lexer = lexer2;
          };
          LexerIterator.prototype.next = function() {
            var token = this.lexer.next();
            return { value: token, done: !token };
          };
          LexerIterator.prototype[Symbol.iterator] = function() {
            return this;
          };
          Lexer.prototype[Symbol.iterator] = function() {
            return new LexerIterator(this);
          };
        }
        Lexer.prototype.formatError = function(token, message) {
          if (token == null) {
            var text = this.buffer.slice(this.index);
            var token = {
              text,
              offset: this.index,
              lineBreaks: text.indexOf("\n") === -1 ? 0 : 1,
              line: this.line,
              col: this.col
            };
          }
          var numLinesAround = 2;
          var firstDisplayedLine = Math.max(token.line - numLinesAround, 1);
          var lastDisplayedLine = token.line + numLinesAround;
          var lastLineDigits = String(lastDisplayedLine).length;
          var displayedLines = lastNLines(
            this.buffer,
            this.line - token.line + numLinesAround + 1
          ).slice(0, 5);
          var errorLines = [];
          errorLines.push(message + " at line " + token.line + " col " + token.col + ":");
          errorLines.push("");
          for (var i = 0; i < displayedLines.length; i++) {
            var line = displayedLines[i];
            var lineNo = firstDisplayedLine + i;
            errorLines.push(pad(String(lineNo), lastLineDigits) + "  " + line);
            if (lineNo === token.line) {
              errorLines.push(pad("", lastLineDigits + token.col + 1) + "^");
            }
          }
          return errorLines.join("\n");
        };
        Lexer.prototype.clone = function() {
          return new Lexer(this.states, this.state);
        };
        Lexer.prototype.has = function(tokenType) {
          return true;
        };
        return {
          compile,
          states: compileStates,
          error: Object.freeze({ error: true }),
          fallback: Object.freeze({ fallback: true }),
          keywords: keywordTransform
        };
      });
    }
  });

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
    const define2 = O.defineProperty;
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
          define2(receiver, name, { value, writable: true, enumerable: true, configurable: true });
        }
      };
      const pair = gopd(accessors, name);
      const get = pair.get;
      const set = pair.set;
      try {
        define2(owner, name, { get, set, enumerable: d.enumerable, configurable: false });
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

  // src/domGuard.ts
  var HTML_NS = "http://www.w3.org/1999/xhtml";
  var REMOVED = "hew-removed";
  var LINES = 50;
  var NAMED = /<(?:[^\t\n\f\r /<>]*:)?(?:link|iframe|frame|frameset|fencedframe|portal|object|embed|meta)(?![^\t\n\f\r />])/i;
  var ROOTED = /shadowrootmode/i;
  var DECLARES = /<!(?:ENTITY|ATTLIST)/i;
  var TEMPLATE = /<(?:[^\t\n\f\r /<>]*:)?template/i;
  var STOPS = "link,meta,iframe,frame,frameset,object,embed,fencedframe,portal,template";
  function guardDom(w, report) {
    "use strict";
    const O = w.Object;
    const D = w.document;
    const apply = w.Reflect.apply;
    const ownKeys = w.Reflect.ownKeys;
    const gopd = O.getOwnPropertyDescriptor;
    const define2 = O.defineProperty;
    const Str = w.String;
    const DomError = w.DOMException;
    const Weak = w.WeakMap;
    const failed = [];
    const proto = (name) => w[name]?.prototype;
    const taken = (owner, name, part = "value") => {
      let d;
      for (let o = owner ?? null; o !== null && d === void 0; o = O.getPrototypeOf(o)) d = gopd(o, name);
      const f = d?.[part];
      return typeof f === "function" ? f : void 0;
    };
    const call = (f, self, args) => apply(f, self, args);
    const Node_ = proto("Node");
    const Element_ = proto("Element");
    const Document_ = proto("Document");
    const Fragment_ = proto("DocumentFragment");
    const exec = w.RegExp.prototype.exec;
    const trim = w.String.prototype.trim;
    const lower = w.String.prototype.toLowerCase;
    const indexOf = w.String.prototype.indexOf;
    const slice = w.String.prototype.slice;
    const low = (s) => call(lower, s, []);
    const has = (re, s) => call(exec, re, [s]) !== null;
    const suspect = (s) => has(NAMED, s) || has(ROOTED, s);
    const nodeType = taken(Node_, "nodeType", "get");
    const ownerDocument = taken(Node_, "ownerDocument", "get");
    const parentNode = taken(Node_, "parentNode", "get");
    const firstChild = taken(Node_, "firstChild", "get");
    const nextSibling = taken(Node_, "nextSibling", "get");
    const appendChild = taken(Node_, "appendChild");
    const insertBefore = taken(Node_, "insertBefore");
    const removeChild = taken(Node_, "removeChild");
    const localName = taken(Element_, "localName", "get");
    const prefixOf = taken(Element_, "prefix", "get");
    const namespaceURI = taken(Element_, "namespaceURI", "get");
    const getAttributeNS = taken(Element_, "getAttributeNS");
    const removeAttribute = taken(Element_, "removeAttribute");
    const setAttribute = taken(Element_, "setAttribute");
    const queryElement = taken(Element_, "querySelectorAll");
    const queryDocument = taken(Document_, "querySelectorAll");
    const queryFragment = taken(Fragment_, "querySelectorAll");
    const fillElement = taken(Element_, "replaceChildren");
    const fillFragment = taken(Fragment_, "replaceChildren");
    const listLength = taken(proto("NodeList"), "length", "get");
    const attrName = taken(proto("Attr"), "localName", "get") ?? taken(Node_, "localName", "get");
    const attrNS = taken(proto("Attr"), "namespaceURI", "get") ?? taken(Node_, "namespaceURI", "get");
    const attrValue = taken(proto("Attr"), "value", "get");
    const attrOwner = taken(proto("Attr"), "ownerElement", "get");
    const templateContent = taken(proto("HTMLTemplateElement"), "content", "get");
    const createElementOf = taken(Document_, "createElement");
    const createElementNSOf = taken(Document_, "createElementNS");
    const createFragmentOf = taken(Document_, "createDocumentFragment");
    const createRangeOf = taken(Document_, "createRange");
    const createWalkerOf = taken(Document_, "createTreeWalker");
    const adoptNode = taken(Document_, "adoptNode");
    const bodyOf = taken(Document_, "body", "get");
    const nextNode = taken(proto("TreeWalker"), "nextNode");
    const selectContents = taken(proto("Range"), "selectNodeContents");
    const rangeStart = taken(proto("Range"), "startContainer", "get");
    const contextual = taken(proto("Range"), "createContextualFragment");
    const parseFromString = taken(proto("DOMParser"), "parseFromString");
    const innerHTMLSet = taken(Element_, "innerHTML", "set");
    const innerHTMLGet = taken(Element_, "innerHTML", "get");
    const implementation = D.implementation;
    const htmlDocument = taken(proto("DOMImplementation"), "createHTMLDocument");
    const xmlDocument = taken(proto("DOMImplementation"), "createDocument");
    const weakGet = w.WeakMap.prototype.get;
    const weakSet = w.WeakMap.prototype.set;
    const weakHas = w.WeakMap.prototype.has;
    const warn = w.console.warn;
    const console_ = w.console;
    const Observer = w.MutationObserver;
    const observe = w.MutationObserver.prototype.observe;
    const Parser2 = w.DOMParser;
    const TypeErr = w.TypeError;
    const needed = {
      nodeType,
      ownerDocument,
      parentNode,
      firstChild,
      nextSibling,
      appendChild,
      insertBefore,
      removeChild,
      localName,
      prefixOf,
      namespaceURI,
      getAttributeNS,
      removeAttribute,
      setAttribute,
      queryElement,
      queryDocument,
      queryFragment,
      fillElement,
      fillFragment,
      listLength,
      attrName,
      attrNS,
      attrValue,
      attrOwner,
      templateContent,
      createElementOf,
      createElementNSOf,
      createFragmentOf,
      createRangeOf,
      createWalkerOf,
      adoptNode,
      bodyOf,
      nextNode,
      selectContents,
      rangeStart,
      contextual,
      parseFromString,
      innerHTMLSet,
      innerHTMLGet,
      htmlDocument,
      xmlDocument
    };
    for (const name of O.keys(needed)) if (needed[name] === void 0) failed.push(name);
    const framing = (name) => name === "iframe" || name === "frame" || name === "frameset" || name === "object" || name === "embed" || name === "fencedframe" || name === "portal";
    const reported = new Weak();
    let lines = 0;
    const say = (about, name) => {
      if (call(weakHas, reported, [about]) === true) return;
      call(weakSet, reported, [about, true]);
      if (lines >= LINES) return;
      lines++;
      const why = name === "link" ? 'a <link>: a plugin window allows only rel="stylesheet"' : name === "meta" ? "a <meta http-equiv>: a plugin window allows none" : name === "write" ? "a write to the document: write, writeln and open do nothing in a plugin window" : name === "paste" ? "the markup of a paste, and pasted its text: it held a frame, a <link> or a <meta http-equiv>" : name === "markup" ? "markup that could not be made safe: it named a frame, a <link> or a <meta> inside a comment, a style or an attribute" : `an <${name}>: a plugin window has no frames`;
      call(warn, console_, [`Hew removed ${why}.`]);
    };
    const htmlName = (el) => call(namespaceURI, el, []) === HTML_NS ? call(localName, el, []) : "";
    const detach = (node) => {
      const parent = call(parentNode, node, []);
      if (parent !== null) call(removeChild, parent, [node]);
    };
    const banned = (el) => {
      const name = htmlName(el);
      if (framing(name)) return name;
      if (name === "link") return call(getAttributeNS, el, [null, "rel"]) === "stylesheet" ? "" : name;
      if (name === "meta") return call(getAttributeNS, el, [null, "http-equiv"]) === null ? "" : name;
      return "";
    };
    const walk = (root, see2) => {
      let todo = { root, next: null };
      while (todo !== null) {
        const at = todo.root;
        todo = todo.next;
        const type = call(nodeType, at, []);
        const list = call(type === 9 ? queryDocument : type === 11 ? queryFragment : queryElement, at, [STOPS]);
        const count = call(listLength, list, []);
        for (let i = 0; i < count; i++) {
          const el = list[i];
          if (see2(el, banned(el))) return true;
          if (htmlName(el) === "template") todo = { root: call(templateContent, el, []), next: todo };
        }
      }
      return false;
    };
    const dirty = (node) => {
      const type = call(nodeType, node, []);
      if (type !== 1 && type !== 9 && type !== 11) return "";
      let found = type === 1 ? banned(node) : "";
      if (found !== "") return found;
      const see2 = (_, name) => {
        found = name;
        return name !== "";
      };
      if (type === 1 && htmlName(node) === "template") walk(call(templateContent, node, []), see2);
      if (found === "") walk(node, see2);
      return found;
    };
    const scrub = (root) => {
      walk(root, (el, name) => {
        if (name !== "") {
          say(el, name);
          detach(el);
        } else if (htmlName(el) === "template") call(removeAttribute, el, ["shadowrootmode"]);
        return false;
      });
    };
    const recordType = taken(proto("MutationRecord"), "type", "get");
    const recordTarget = taken(proto("MutationRecord"), "target", "get");
    const recordAdded = taken(proto("MutationRecord"), "addedNodes", "get");
    const recordOld = taken(proto("MutationRecord"), "oldValue", "get");
    const recordAttr = taken(proto("MutationRecord"), "attributeName", "get");
    const evict = (el, name) => {
      const rel = name === "link" ? call(getAttributeNS, el, [null, "rel"]) : "x";
      say(el, name);
      detach(el);
      if (rel !== null && call(trim, rel, []) !== "") report?.(name);
    };
    const see = (el, name) => {
      if (name !== "") evict(el, name);
      return false;
    };
    const sweep = (root, records) => {
      try {
        for (let i = 0; i < records.length; i++) {
          const target = call(recordTarget, records[i], []);
          if (call(recordType, records[i], []) === "attributes") {
            const name = htmlName(target);
            const old = call(recordOld, records[i], []);
            const attr = call(recordAttr, records[i], []);
            if (old !== null && (name === "link" && attr === "rel" && old !== "stylesheet" && call(trim, old, []) !== "" || name === "meta" && attr === "http-equiv")) report?.(name);
            see(target, banned(target));
            continue;
          }
          const added = call(recordAdded, records[i], []);
          const count = call(listLength, added, []);
          for (let j = 0; j < count; j++) {
            if (call(nodeType, added[j], []) !== 1) continue;
            see(added[j], banned(added[j]));
            walk(added[j], see);
          }
        }
        walk(root, see);
      } catch {
        report?.("unknown");
      }
    };
    const watched = {
      [w.Symbol.iterator]: () => {
        let i = 0;
        return { __proto__: null, next: () => ({ __proto__: null, done: i === 2, value: i++ === 0 ? "rel" : "http-equiv" }) };
      }
    };
    const options = { __proto__: null, childList: true, subtree: true, attributes: true, attributeOldValue: true, attributeFilter: watched };
    const watch = (root) => {
      call(observe, new Observer((records) => sweep(root, records)), [root, options]);
    };
    let letting = null;
    const letThrough = (parse2, self, args, html) => {
      letting = html;
      try {
        return call(parse2, self, args);
      } finally {
        letting = null;
      }
    };
    const newHtml = () => call(htmlDocument, implementation, [""]);
    const newParser = () => new Parser2();
    const isXml = (doc) => call(localName, call(createElementOf, doc, ["A"]), []) !== "a";
    const documentOf = (node) => call(nodeType, node, []) === 9 ? node : call(ownerDocument, node, []);
    const strict = (s, whole, lost) => {
      if (!suspect(s) && !has(DECLARES, s)) return s;
      let root;
      let from;
      if (whole === true) {
        root = letThrough(parseFromString, newParser(), [s, "text/html"], s);
        from = call(bodyOf, root, []);
        if (from === null) return "";
      } else {
        from = call(createElementOf, newHtml(), ["template"]);
        letThrough(innerHTMLSet, from, [s], s);
        root = call(templateContent, from, []);
      }
      const uncomment = (at) => {
        const walker = call(createWalkerOf, documentOf(at), [at, 192]);
        for (let node = call(nextNode, walker, []); node !== null; ) {
          const next = call(nextNode, walker, []);
          detach(node);
          node = next;
        }
      };
      uncomment(root);
      walk(root, (el, name) => {
        const local = htmlName(el);
        if (local === "template") {
          call(removeAttribute, el, ["shadowrootmode"]);
          uncomment(call(templateContent, el, []));
          return false;
        }
        if (name === "" && local !== "link" && local !== "meta") return false;
        if (name !== "") {
          const said = name === "meta" ? call(getAttributeNS, el, [null, "http-equiv"]) : "";
          if (low(said) !== "content-type") {
            say(el, name);
            lost?.();
          }
        }
        detach(el);
        return false;
      });
      const out = call(innerHTMLGet, from, []);
      if (!has(NAMED, out) && !has(DECLARES, out) && !(has(ROOTED, out) && has(TEMPLATE, out))) return out;
      say({}, "markup");
      lost?.();
      return "";
    };
    const types = w.trustedTypes;
    if (types !== void 0) {
      try {
        types.createPolicy("default", {
          createHTML: (s) => letting !== null && s === letting ? s : strict(Str(s)),
          createScript: (s) => s,
          createScriptURL: (s) => s
        });
        if (types.defaultPolicy === null) failed.push("trustedTypes");
      } catch {
        failed.push("trustedTypes");
      }
    }
    {
      const list = call(queryDocument, D, ["meta[http-equiv]"]);
      for (let i = 0; i < call(listLength, list, []); i++) detach(list[i]);
    }
    const ours = new Weak();
    const wrap = (start, name, part, make, required = false) => {
      let owner = start ?? null;
      let d;
      for (; owner !== null; owner = O.getPrototypeOf(owner)) {
        d = gopd(owner, name);
        if (d !== void 0) break;
      }
      const original = d?.[part];
      if (owner === null || d === void 0 || typeof original !== "function") {
        if (required) failed.push(name);
        return;
      }
      if (call(weakHas, ours, [original]) === true) return;
      const next = { configurable: d.configurable, enumerable: d.enumerable };
      if (part === "value") {
        next.value = make(original);
        call(weakSet, ours, [next.value, true]);
        next.writable = d.writable;
      } else {
        next.get = d.get;
        next.set = d.set;
        next[part] = make(original);
        call(weakSet, ours, [next[part], true]);
      }
      try {
        define2(owner, name, next);
      } catch {
        failed.push(name);
      }
    };
    const method = (name, f) => ({
      [name]() {
        return f(this, arguments);
      }
    })[name];
    const copy = (args) => {
      const out = [];
      for (let i = 0; i < args.length; i++) define2(out, i, { value: args[i], writable: true, enumerable: true, configurable: true });
      return out;
    };
    const withArg = (args, i, value) => {
      const out = copy(args);
      out[i] = value;
      return out;
    };
    const after = (s) => call(slice, s, [call(indexOf, s, [":"]) + 1]);
    wrap(
      Document_,
      "createElement",
      "value",
      (original) => method("createElement", (self, args) => {
        if (args.length === 0) return call(original, self, []);
        const name = Str(args[0]);
        const made = framing(low(name)) ? null : call(original, self, withArg(args, 0, name));
        if (made !== null && !framing(htmlName(made))) return made;
        const el = call(original, self, [REMOVED]);
        say(el, low(name));
        return el;
      }),
      true
    );
    wrap(
      Document_,
      "createElementNS",
      "value",
      (original) => method("createElementNS", (self, args) => {
        if (args.length < 2) return call(original, self, copy(args));
        const ns = args[0] === null || args[0] === void 0 ? null : Str(args[0]);
        const name = Str(args[1]);
        const local = after(name);
        const sent = withArg(args, 1, name);
        sent[0] = ns;
        const made = ns === HTML_NS && framing(local) ? null : call(original, self, sent);
        if (made !== null && !framing(htmlName(made))) return made;
        const el = call(original, self, [ns, REMOVED]);
        say(el, local);
        return el;
      }),
      true
    );
    wrap(
      proto("DOMImplementation"),
      "createDocument",
      "value",
      (original) => method("createDocument", (self, args) => {
        if (args.length < 2) return call(original, self, copy(args));
        const ns = args[0] === null || args[0] === void 0 ? null : Str(args[0]);
        const name = args[1] === null ? "" : Str(args[1]);
        const sent = withArg(args, 1, ns === HTML_NS && framing(after(name)) ? REMOVED : name);
        sent[0] = ns;
        const made = call(original, self, sent);
        scrub(made);
        return made;
      })
    );
    wrap(
      proto("CustomElementRegistry"),
      "define",
      "value",
      (original) => method("define", (self, args) => {
        const options2 = args[2];
        const base = options2 === null || options2 === void 0 ? void 0 : options2.extends;
        if (base === void 0) return call(original, self, [args[0], args[1]]);
        const name = Str(base);
        if (framing(low(name))) throw new DomError(`a plugin window has no frames, so no element extends ${name}`, "NotSupportedError");
        return call(original, self, [args[0], args[1], { extends: name }]);
      })
    );
    const refused = (el, name, value) => {
      const tag = htmlName(el);
      const attr = low(name);
      if (tag === "link" && attr === "rel") {
        if (value === "" || value === "stylesheet") return false;
      } else if (!(tag === "meta" && attr === "http-equiv") && !framing(tag)) return false;
      say(el, tag);
      detach(el);
      return true;
    };
    const guarded = (el) => {
      const tag = htmlName(el);
      return tag === "link" || tag === "meta" || framing(tag);
    };
    wrap(
      Element_,
      "setAttribute",
      "value",
      (original) => method("setAttribute", (self, args) => {
        if (args.length < 2 || !guarded(self)) return call(original, self, copy(args));
        const name = Str(args[0]);
        const value = Str(args[1]);
        if (refused(self, name, value)) return void 0;
        return call(original, self, [name, value]);
      }),
      true
    );
    wrap(
      Element_,
      "setAttributeNS",
      "value",
      (original) => method("setAttributeNS", (self, args) => {
        if (args.length < 3 || !guarded(self)) return call(original, self, copy(args));
        const ns = args[0] === null || args[0] === void 0 ? "" : Str(args[0]);
        const name = Str(args[1]);
        const value = Str(args[2]);
        if (ns === "" && refused(self, name, value)) return void 0;
        return call(original, self, [ns, name, value]);
      }),
      true
    );
    wrap(
      Element_,
      "toggleAttribute",
      "value",
      (original) => method("toggleAttribute", (self, args) => {
        if (args.length < 1 || !guarded(self)) return call(original, self, copy(args));
        const name = Str(args[0]);
        if (refused(self, name, "")) return false;
        return call(original, self, withArg(args, 0, name));
      })
    );
    const attrRefused = (el, attr) => call(attrNS, attr, []) === null && refused(el, call(attrName, attr, []), call(attrValue, attr, []));
    for (const name of ["setAttributeNode", "setAttributeNodeNS"]) {
      wrap(Element_, name, "value", (original) => method(name, (self, args) => attrRefused(self, args[0]) ? null : call(original, self, copy(args))), true);
    }
    const maps = new Weak();
    const relLists = new Weak();
    wrap(
      Element_,
      "attributes",
      "get",
      (original) => method("attributes", (self) => {
        const map = call(original, self, []);
        call(weakSet, maps, [map, self]);
        return map;
      })
    );
    for (const name of ["setNamedItem", "setNamedItemNS"]) {
      wrap(
        proto("NamedNodeMap"),
        name,
        "value",
        (original) => method(name, (self, args) => {
          const el = call(weakGet, maps, [self]);
          if (el === void 0) throw new TypeErr("a plugin window sets attributes through their element");
          return attrRefused(el, args[0]) ? null : call(original, self, copy(args));
        })
      );
    }
    const attrWrite = (name, owner, nullable) => {
      wrap(
        owner,
        name,
        "set",
        (original) => method(name, (self, args) => {
          const value = nullable && (args[0] === null || args[0] === void 0) ? null : Str(args[0]);
          const el = call(nodeType, self, []) === 2 ? call(attrOwner, self, []) : null;
          if (el === null || !guarded(el) || call(attrNS, self, []) !== null) return call(original, self, [value]);
          if (refused(el, call(attrName, self, []), value ?? "")) return void 0;
          return call(original, self, [value]);
        })
      );
    };
    attrWrite("value", proto("Attr"), false);
    attrWrite("nodeValue", Node_, true);
    attrWrite("textContent", Node_, true);
    const property = (owner, prop, attr) => {
      wrap(
        owner,
        prop,
        "set",
        (original) => method(prop, (self, args) => {
          const value = Str(args[0]);
          if (refused(self, attr, value)) return void 0;
          return call(original, self, [value]);
        })
      );
    };
    const Link_ = proto("HTMLLinkElement");
    property(Link_, "rel", "rel");
    property(Link_, "relList", "rel");
    property(proto("HTMLMetaElement"), "httpEquiv", "http-equiv");
    for (const name of ["HTMLIFrameElement", "HTMLFrameElement", "HTMLFrameSetElement", "HTMLObjectElement", "HTMLEmbedElement", "HTMLFencedFrameElement", "HTMLPortalElement"]) {
      const owner = proto(name);
      if (owner === void 0) continue;
      for (const key of ownKeys(owner)) {
        if (typeof key !== "string" || gopd(owner, key)?.set === void 0) continue;
        wrap(owner, key, "set", () => method(key, (self) => void refused(self, key, "")));
      }
    }
    wrap(
      Link_,
      "relList",
      "get",
      (original) => method("relList", (self) => {
        const list = call(original, self, []);
        call(weakSet, relLists, [list, self]);
        return list;
      }),
      true
    );
    const Tokens_ = proto("DOMTokenList");
    const tokenRefused = (list, token) => {
      const el = call(weakGet, relLists, [list]);
      return el !== void 0 && refused(el, "rel", token);
    };
    wrap(
      Tokens_,
      "add",
      "value",
      (original) => method("add", (self, args) => {
        if (call(weakHas, relLists, [self]) !== true) return call(original, self, copy(args));
        const out = copy(args);
        for (let i = 0; i < out.length; i++) {
          out[i] = Str(out[i]);
          if (tokenRefused(self, out[i])) return void 0;
        }
        return call(original, self, out);
      })
    );
    wrap(
      Tokens_,
      "toggle",
      "value",
      (original) => method("toggle", (self, args) => {
        if (args.length < 1 || call(weakHas, relLists, [self]) !== true) return call(original, self, copy(args));
        const token = Str(args[0]);
        if ((args.length < 2 || args[1]) && tokenRefused(self, token)) return false;
        return call(original, self, withArg(args, 0, token));
      })
    );
    wrap(
      Tokens_,
      "replace",
      "value",
      (original) => method("replace", (self, args) => {
        if (args.length < 2 || call(weakHas, relLists, [self]) !== true) return call(original, self, copy(args));
        const from = Str(args[0]);
        const to = Str(args[1]);
        if (tokenRefused(self, to)) return false;
        return call(original, self, [from, to]);
      })
    );
    wrap(
      Tokens_,
      "value",
      "set",
      (original) => method("value", (self, args) => {
        const value = Str(args[0]);
        if (tokenRefused(self, value)) return void 0;
        return call(original, self, [value]);
      })
    );
    const aside = (context, xml) => {
      const doc = xml ? call(xmlDocument, implementation, [null, "r", null]) : newHtml();
      const prefix = call(prefixOf, context, []);
      const name = call(localName, context, []);
      return call(createElementNSOf, doc, [call(namespaceURI, context, []), prefix === null ? name : prefix + ":" + name]);
    };
    const childrenOf = (el) => call(nodeType, el, []) === 1 && htmlName(el) === "template" ? call(templateContent, el, []) : el;
    const fragment = (context, xml, html) => {
      const into = aside(context, xml);
      letThrough(innerHTMLSet, into, [html], html);
      const from = childrenOf(into);
      scrub(from);
      const out = call(createFragmentOf, documentOf(into), []);
      for (let child = call(firstChild, from, []); child !== null; child = call(firstChild, from, [])) call(appendChild, out, [child]);
      return out;
    };
    const replaceContents = (self, made) => {
      const to = childrenOf(self);
      call(call(nodeType, to, []) === 1 ? fillElement : fillFragment, to, [made]);
    };
    const contextOf = (node) => call(nodeType, node, []) === 1 ? node : call(createElementOf, newHtml(), ["body"]);
    const text = (value) => value === null ? "" : Str(value);
    const Shadow_ = proto("ShadowRoot");
    const shadowHost = taken(Shadow_, "host", "get");
    for (const owner of [Element_, Shadow_]) {
      const context = (self) => owner === Shadow_ ? call(shadowHost, self, []) : self;
      wrap(
        owner,
        "innerHTML",
        "set",
        (original) => method("innerHTML", (self, args) => {
          const html = text(args[0]);
          const xml = isXml(documentOf(self));
          if (!xml && !suspect(html)) return call(original, self, [html]);
          return replaceContents(self, fragment(context(self), xml, html));
        }),
        owner === Element_
      );
      wrap(
        owner,
        "setHTMLUnsafe",
        "value",
        (original) => method("setHTMLUnsafe", (self, args) => {
          if (args.length === 0) return call(original, self, []);
          const html = Str(args[0]);
          if (args.length > 1 && args[1] !== void 0 && args[1] !== null) throw new TypeErr("setHTMLUnsafe takes no options in a plugin window");
          if (!suspect(html)) return call(original, self, [html]);
          return replaceContents(self, fragment(context(self), false, html));
        })
      );
    }
    wrap(
      Element_,
      "outerHTML",
      "set",
      (original) => method("outerHTML", (self, args) => {
        const html = text(args[0]);
        const xml = isXml(documentOf(self));
        if (!xml && !suspect(html)) return call(original, self, [html]);
        const parent = call(parentNode, self, []);
        if (parent === null || call(nodeType, parent, []) === 9) return call(original, self, [""]);
        const made = fragment(contextOf(parent), xml, html);
        call(insertBefore, parent, [made, self]);
        detach(self);
        return void 0;
      }),
      true
    );
    const bodyFor = (context, xml) => !xml && htmlName(context) === "html" ? call(createElementOf, newHtml(), ["body"]) : context;
    wrap(
      Element_,
      "insertAdjacentHTML",
      "value",
      (original) => method("insertAdjacentHTML", (self, args) => {
        if (args.length < 2) return call(original, self, copy(args));
        const where = Str(args[0]);
        const html = Str(args[1]);
        const xml = isXml(documentOf(self));
        if (!xml && !suspect(html)) return call(original, self, [where, html]);
        const at = low(where);
        const outside = at === "beforebegin" || at === "afterend";
        if (!outside && at !== "afterbegin" && at !== "beforeend") return call(original, self, [where, ""]);
        const parent = outside ? call(parentNode, self, []) : self;
        if (parent === null || call(nodeType, parent, []) === 9) return call(original, self, [where, ""]);
        const made = fragment(bodyFor(contextOf(parent), xml), xml, html);
        if (at === "beforeend") call(appendChild, self, [made]);
        else call(insertBefore, parent, [made, at === "beforebegin" ? self : at === "afterbegin" ? call(firstChild, self, []) : call(nextSibling, self, [])]);
        return void 0;
      }),
      true
    );
    wrap(
      proto("Range"),
      "createContextualFragment",
      "value",
      (original) => method("createContextualFragment", (self, args) => {
        if (args.length === 0) return call(original, self, []);
        const html = Str(args[0]);
        const start = call(rangeStart, self, []);
        const doc = documentOf(start);
        const xml = isXml(doc);
        if (!xml && !suspect(html)) return call(original, self, [html]);
        const type = call(nodeType, start, []);
        const at = type === 1 || type === 9 || type === 11 ? start : call(parentNode, start, []);
        const into = aside(bodyFor(at === null ? contextOf(doc) : contextOf(at), xml), xml);
        const range = call(createRangeOf, documentOf(into), []);
        call(selectContents, range, [into]);
        const made = letThrough(original, range, [html], html);
        scrub(made);
        return call(adoptNode, doc, [made]);
      }),
      true
    );
    wrap(
      proto("DOMParser"),
      "parseFromString",
      "value",
      (original) => method("parseFromString", (self, args) => {
        if (args.length < 2) return call(original, self, copy(args));
        const html = Str(args[0]);
        const type = Str(args[1]);
        const made = letThrough(original, self, [html, type], html);
        scrub(made);
        return made;
      }),
      true
    );
    for (const owner of [Document_, proto("HTMLDocument")]) {
      for (const name of ["write", "writeln", "open"]) {
        wrap(
          owner,
          name,
          "value",
          () => method(name, (self) => {
            say(self, "write");
            return name === "open" ? self : void 0;
          })
        );
      }
      wrap(
        owner,
        "execCommand",
        "value",
        (original) => method("execCommand", (self, args) => {
          if (args.length === 0) return call(original, self, []);
          const command = Str(args[0]);
          if (low(command) !== "inserthtml") return call(original, self, withArg(args, 0, command));
          const value = text(args[2]);
          const clean = strict(value);
          return clean === "" && value !== "" ? false : call(original, self, [command, args[1], clean]);
        })
      );
    }
    const inputType = taken(proto("InputEvent"), "inputType", "get");
    const dataTransfer = taken(proto("InputEvent"), "dataTransfer", "get");
    const getData = taken(proto("DataTransfer"), "getData");
    const preventDefault = taken(proto("Event"), "preventDefault");
    const execCommand = taken(Document_, "execCommand") ?? taken(proto("HTMLDocument"), "execCommand");
    if (inputType !== void 0 && dataTransfer !== void 0) {
      w.addEventListener(
        "beforeinput",
        (ev) => {
          if (!ev.isTrusted || call(indexOf, call(inputType, ev, []), ["insert"]) !== 0) return;
          const data = call(dataTransfer, ev, []);
          if (data === null) return;
          const html = call(getData, data, ["text/html"]);
          if (!suspect(html) && !has(DECLARES, html)) return;
          call(preventDefault, ev, []);
          let went = false;
          const clean = call(trim, strict(html, true, () => void (went = true)), []);
          if (!went && clean !== "" && call(execCommand, D, ["insertHTML", false, clean]) === true) return;
          say(ev, "paste");
          call(execCommand, D, ["insertText", false, call(getData, data, ["text/plain"])]);
        },
        { capture: true }
      );
    }
    const nodeKinds = [];
    for (const name of O.getOwnPropertyNames(w)) {
      if (!/^[A-Z]/.test(name)) continue;
      let cls;
      try {
        cls = w[name];
      } catch {
      }
      if (typeof cls !== "function") continue;
      const owner = cls.prototype;
      for (let up = owner ?? null; up !== null; up = O.getPrototypeOf(up)) {
        if (up !== Node_) continue;
        nodeKinds.push({ cls, owner });
        break;
      }
    }
    const remove = (owner, name) => {
      try {
        delete owner[name];
      } catch {
      }
      if (gopd(owner, name) !== void 0) failed.push(name);
    };
    const kept = (name) => /^(?:innerHTML|outerHTML|insertAdjacentHTML|getHTML)$/.test(name) || /HTMLUnsafe$/.test(name) && !/^stream/.test(name);
    for (const { cls, owner } of nodeKinds) {
      for (const name of O.getOwnPropertyNames(cls)) if (/html/i.test(name)) remove(cls, name);
      for (const name of O.getOwnPropertyNames(owner)) {
        if (!/html/i.test(name)) continue;
        if (!kept(name)) remove(owner, name);
        else if (/HTMLUnsafe$/.test(name) && name !== "setHTMLUnsafe") {
          wrap(
            owner,
            name,
            "value",
            (original) => method(name, (self, args) => {
              if (args.length === 0) return call(original, self, []);
              const html = Str(args[0]);
              if (args.length > 1 && args[1] !== void 0 && args[1] !== null) throw new TypeErr(`${name} takes no options in a plugin window`);
              return call(original, self, [strict(html)]);
            })
          );
        }
      }
    }
    try {
      define2(w, "XSLTProcessor", { value: void 0, writable: false, enumerable: false, configurable: false });
    } catch {
      failed.push("XSLTProcessor");
    }
    const incoming = (value) => {
      if (value === null || value === void 0 || typeof value === "string" || typeof value === "number" || typeof value === "boolean" || typeof value === "symbol") return value;
      try {
        call(nodeType, value, []);
        return value;
      } catch {
        return Str(value);
      }
    };
    const place = (owner, name, part, first, last, answer) => {
      wrap(
        owner,
        name,
        part,
        (original) => method(name, (self, args) => {
          const sent = copy(args);
          for (let i = 0; i < sent.length; i++) sent[i] = incoming(sent[i]);
          for (let i = first; i <= last && i < sent.length; i++) {
            const value = sent[i];
            if (value === null || typeof value !== "object" && typeof value !== "function") continue;
            const found = dirty(value);
            if (found === "") continue;
            say(value, found);
            return answer(sent);
          }
          return call(original, self, sent);
        })
      );
    };
    const nothing = () => void 0;
    const same = (sent) => sent[0];
    const ALL = 4294967295;
    for (const { owner } of nodeKinds) {
      for (const name of ["append", "prepend", "replaceChildren", "before", "after", "replaceWith"]) place(owner, name, "value", 0, ALL, nothing);
      for (const name of ["appendChild", "insertBefore"]) place(owner, name, "value", 0, 0, same);
      place(owner, "replaceChild", "value", 0, 0, (sent) => sent[1]);
      place(owner, "moveBefore", "value", 0, 0, nothing);
      place(owner, "insertAdjacentElement", "value", 1, 1, () => null);
      for (const name of ["body", "caption", "tHead", "tFoot"]) place(owner, name, "set", 0, 0, nothing);
    }
    for (const name of ["insertNode", "surroundContents"]) place(proto("Range"), name, "value", 0, 0, nothing);
    for (const name of ["HTMLSelectElement", "HTMLOptionsCollection"]) place(proto(name), "add", "value", 0, 0, nothing);
    if (gopd(Element_, "setAttribute")?.value === setAttribute) failed.push("setAttribute");
    if (gopd(Node_, "appendChild")?.value === appendChild) failed.push("appendChild");
    try {
      watch(D);
    } catch {
      failed.push("MutationObserver");
    }
    const parsePage = (html) => letThrough(parseFromString, newParser(), [html, "text/html"], html);
    return { failed, parsePage, scrub, watch };
  }

  // src/pageEdits.ts
  function commandChord(held, commandKey) {
    return held.meta || held.ctrl && commandKey === "ctrl";
  }
  function forwardedWrites(key, held, inUnfocusedField, commandKey) {
    if (commandChord(held, commandKey)) return false;
    return key === " " ? inUnfocusedField() : key.length === 1 || key === "Backspace" || key === "Delete";
  }
  function copyChordKey(key, alt) {
    return !alt && (key === "c" || key === "C");
  }
  function cutChordKey(key, alt, shift) {
    return !alt && !shift && (key === "x" || key === "X");
  }
  function editCommand(exec, inField, inUnfocusedField, inRange) {
    return (name, text) => {
      if (name === "copy") {
        if (inField() || inRange()) exec("copy");
        return;
      }
      if (!inField() || inUnfocusedField()) return;
      if (name === "paste") {
        const value = text();
        if (typeof value === "string") exec("insertText", value);
      } else if (name === "cut") exec("cut");
      else if (name === "select_all") exec("selectAll");
      else if (name === "delete") exec("delete");
      else if (name === "undo") exec("undo");
      else if (name === "redo") exec("redo");
    };
  }

  // src/leftCaret.ts
  var UP = 512;
  var DEPTH = 32;
  function leftCaret(w, editable, focused, buttonLike, trusted = (ev) => ev.isTrusted === true) {
    const FP = w.Function.prototype;
    const uncurry = FP.bind.bind(FP.call);
    const gopd = w.Object.getOwnPropertyDescriptor;
    const getter = (proto, name) => {
      const get = proto === void 0 ? void 0 : gopd(proto, name)?.get;
      return get === void 0 ? null : uncurry(get);
    };
    const method = (proto, name) => {
      const fn = proto[name];
      return typeof fn === "function" ? uncurry(fn) : null;
    };
    const D = w.document;
    const S = w.Selection.prototype;
    const selectionOf = method(w.Document.prototype, "getSelection");
    const removeAll = method(S, "removeAllRanges");
    const composed = method(S, "getComposedRanges");
    const rangeCount = getter(S, "rangeCount");
    const anchorNode = getter(S, "anchorNode");
    const anchorOffset = getter(S, "anchorOffset");
    const isCollapsed = getter(S, "isCollapsed");
    const type = getter(S, "type");
    const startContainer = getter(w.AbstractRange?.prototype, "startContainer");
    const startOffset = getter(w.AbstractRange?.prototype, "startOffset");
    const endContainer = getter(w.AbstractRange?.prototype, "endContainer");
    const endOffset = getter(w.AbstractRange?.prototype, "endOffset");
    const nodeType = getter(w.Node.prototype, "nodeType");
    const parentNode = getter(w.Node.prototype, "parentNode");
    const childNodes = getter(w.Node.prototype, "childNodes");
    const item = method(w.NodeList.prototype, "item");
    const shadowRoot = getter(w.Element.prototype, "shadowRoot");
    const hostOf = getter(w.ShadowRoot.prototype, "host");
    const preventDefault = method(w.Event.prototype, "preventDefault");
    const iterator = w.Symbol.iterator;
    const listen = uncurry(w.addEventListener);
    const composedPath = method(w.Event.prototype, "composedPath");
    const keyOf = getter(w.KeyboardEvent.prototype, "key");
    const ctrlOf = getter(w.KeyboardEvent.prototype, "ctrlKey");
    const metaOf = getter(w.KeyboardEvent.prototype, "metaKey");
    const bodyOf = getter(w.Document.prototype, "body");
    const localName = getter(w.Element.prototype, "localName");
    const namespaceURI = getter(w.Element.prototype, "namespaceURI");
    const iterable = (from, length) => ({
      __proto__: null,
      [iterator]: () => {
        let i = 0;
        return { __proto__: null, next: () => i < length ? { __proto__: null, done: false, value: from[i++] } : { __proto__: null, done: true, value: void 0 } };
      }
    });
    const formField = (node) => {
      const name = localName(node);
      return namespaceURI(node) === "http://www.w3.org/1999/xhtml" && (name === "input" || name === "textarea" || name === "select");
    };
    const child = (node, i) => item(childNodes(node), i);
    const spans = (selection, caret) => {
      try {
        const ranges = composed(selection);
        return startContainer(ranges[0]) !== endContainer(ranges[0]) || startOffset(ranges[0]) !== endOffset(ranges[0]);
      } catch {
        return !caret || editable(child(anchorNode(selection), anchorOffset(selection)));
      }
    };
    const anchored = (selection, caret) => {
      const anchor = anchorNode(selection);
      if (isCollapsed(selection) !== true || !spans(selection, caret)) return anchor;
      let at = child(anchor, anchorOffset(selection));
      const roots = { __proto__: null };
      for (let n = 0; at !== null && nodeType(at) === 1 && n < DEPTH; n++) {
        const root = shadowRoot(at);
        if (root === null || composed === null || startContainer === null || startOffset === null) break;
        roots[n] = root;
        let start;
        let offset;
        try {
          const ranges = composed(selection, { __proto__: null, shadowRoots: iterable(roots, n + 1) });
          if (ranges.length === 0) break;
          start = startContainer(ranges[0]);
          offset = startOffset(ranges[0]);
        } catch {
          break;
        }
        const next = nodeType(start) === 3 ? null : child(start, offset);
        if (next === null || nodeType(next) !== 1 || shadowRoot(next) === null && !editable(next)) return start;
        at = next;
      }
      return at ?? anchor;
    };
    const look = () => {
      try {
        const selection = selectionOf(D);
        if (selection === null || rangeCount(selection) === 0 || anchorNode(selection) === null) return null;
        const active = focused();
        const caret = type === null ? isCollapsed(selection) === true : type(selection) === "Caret";
        let at = "none";
        let node = anchored(selection, caret);
        for (let i = 0; node !== null && i < UP; i++) {
          if (editable(node)) {
            if (node === active) {
              at = "focused";
              break;
            }
            if (at === "none") at = formField(node) ? "form" : "rich";
          }
          const parent = parentNode(node);
          node = parent !== null && nodeType(parent) === 11 ? hostOf(parent) : parent;
        }
        return { selection, caret, inField: editable(active), at };
      } catch {
        return null;
      }
    };
    const remove = (selection) => {
      try {
        removeAll(selection);
      } catch {
      }
    };
    const unfocused = (found) => found !== null && (found.at === "form" || found.at === "rich");
    const reaches = (ev) => {
      const key = keyOf(ev);
      if (key === "Tab") return false;
      const active = focused();
      if (active === null || active === bodyOf(D)) return true;
      if (key === "Backspace" || key === "Delete") return true;
      return key.length === 1 && !(key === " " && buttonLike(active));
    };
    let armed = false;
    listen(w, "mousedown", (ev) => {
      if (trusted(ev)) armed = false;
    }, true);
    listen(w, "focusin", (ev) => {
      if (!armed || !trusted(ev)) return;
      try {
        const path = composedPath(ev);
        if (editable(path.length > 0 ? path[0] : null) || editable(focused())) armed = false;
      } catch {
      }
    }, true);
    return {
      atClose() {
        armed = true;
        const found = look();
        if (found === null) return;
        if (found.caret ? !found.inField || unfocused(found) : found.at === "form") remove(found.selection);
      },
      atKey(ev, commandKey) {
        if (!armed) return;
        const found = look();
        if (found !== null && found.at === "rich" && !found.caret) {
          if (!commandChord({ ctrl: ctrlOf(ev) === true, meta: metaOf(ev) === true }, commandKey) && reaches(ev)) preventDefault(ev);
          return;
        }
        armed = false;
        if (!unfocused(found)) return;
        remove(found.selection);
        preventDefault(ev);
      },
      inUnfocusedField: () => unfocused(look()),
      inRange: () => {
        const found = look();
        return found !== null && !found.caret;
      }
    };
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

  // src/pressFocus.ts
  var HTML_NS2 = "http://www.w3.org/1999/xhtml";
  var KEYLESS_INPUTS = ["button", "checkbox", "radio", "range", "color", "file", "submit", "reset", "image", "hidden"];
  var DEPTH2 = 32;
  function textTaker(w, editable) {
    const FP = w.Function.prototype;
    const uncurry = FP.bind.bind(FP.call);
    const gopd = w.Object.getOwnPropertyDescriptor;
    const getter = (proto, name) => uncurry(gopd(proto, name)?.get);
    const localName = getter(w.Element.prototype, "localName");
    const namespaceURI = getter(w.Element.prototype, "namespaceURI");
    const inputType = getter(w.HTMLInputElement.prototype, "type");
    return (el) => {
      if (!editable(el)) return false;
      if (namespaceURI(el) !== HTML_NS2) return true;
      const name = localName(el);
      if (name === "select") return false;
      if (name !== "input") return true;
      const type = inputType(el);
      for (let i = 0; i < KEYLESS_INPUTS.length; i++) if (KEYLESS_INPUTS[i] === type) return false;
      return true;
    };
  }
  function pressFocus(w, gate, editable, buttonLike) {
    const FP = w.Function.prototype;
    const uncurry = FP.bind.bind(FP.call);
    const gopd = w.Object.getOwnPropertyDescriptor;
    const getter = (proto, name) => uncurry(gopd(proto, name)?.get);
    const D = w.document;
    const hitDocument = uncurry(w.Document.prototype.elementFromPoint);
    const hitRoot = uncurry(w.ShadowRoot.prototype.elementFromPoint);
    const shadowRoot = getter(w.Element.prototype, "shadowRoot");
    const hostOf = getter(w.ShadowRoot.prototype, "host");
    const localName = getter(w.Element.prototype, "localName");
    const namespaceURI = getter(w.Element.prototype, "namespaceURI");
    const nodeType = getter(w.Node.prototype, "nodeType");
    const parentNode = getter(w.Node.prototype, "parentNode");
    const control = getter(w.HTMLLabelElement.prototype, "control");
    const takesText = textTaker(w, editable);
    const hasAttribute = uncurry(w.Element.prototype.hasAttribute);
    const focus = uncurry(w.HTMLElement.prototype.focus);
    const under = (x, y) => {
      let el = hitDocument(D, x, y);
      for (let i = 0; el !== null && i < DEPTH2; i++) {
        const root = shadowRoot(el);
        if (root === null) break;
        const inner = hitRoot(root, x, y);
        if (inner === null || inner === el) break;
        el = inner;
      }
      return el;
    };
    const up = (node) => {
      const parent = parentNode(node);
      return parent !== null && nodeType(parent) === 11 ? hostOf(parent) : parent;
    };
    const formField = (el) => {
      const name = localName(el);
      return namespaceURI(el) === HTML_NS2 && (name === "input" || name === "textarea" || name === "select");
    };
    const acts = (el) => buttonLike(el) || formField(el) || namespaceURI(el) === HTML_NS2 && localName(el) === "a" && hasAttribute(el, "href") === true;
    const fieldAt = (hit) => {
      if (takesText(hit)) {
        let el = hit;
        while (!formField(el)) {
          const parent = parentNode(el);
          if (parent === null || !editable(parent) || formField(parent)) break;
          el = parent;
        }
        return el;
      }
      for (let node = hit; node !== null; node = up(node)) {
        if (nodeType(node) !== 1) continue;
        if (localName(node) !== "label" || namespaceURI(node) !== HTML_NS2) {
          if (acts(node)) return null;
          continue;
        }
        const target = control(node);
        if (target !== null && takesText(target)) return target;
      }
      return null;
    };
    return (x, y) => {
      if (gate === null || !gate.open()) return;
      if (typeof x !== "number" || typeof y !== "number") return;
      try {
        const hit = under(x, y);
        const target = hit === null ? null : fieldAt(hit);
        if (target !== null) focus(target, { __proto__: null, preventScroll: true });
      } catch {
      }
    };
  }

  // src/control.ts
  var HTML_NS3 = "http://www.w3.org/1999/xhtml";
  var SVG_NS = "http://www.w3.org/2000/svg";
  var XLINK_NS = "http://www.w3.org/1999/xlink";
  var ROLES = [
    "button",
    "link",
    "checkbox",
    "radio",
    "switch",
    "slider",
    "spinbutton",
    "combobox",
    "listbox",
    "option",
    "menu",
    "menubar",
    "menuitem",
    "menuitemcheckbox",
    "menuitemradio",
    "tab",
    "tablist",
    "tree",
    "treeitem",
    "grid",
    "gridcell",
    "row"
  ];
  var CONTROL_ATTRIBUTES = ["role", "tabindex", "href", "type"];
  function controls(w, editable) {
    const FP = w.Function.prototype;
    const uncurry = FP.bind.bind(FP.call);
    const gopd = w.Object.getOwnPropertyDescriptor;
    const getter = (proto, name) => uncurry(gopd(proto, name)?.get);
    const D = w.document;
    const bodyOf = getter(w.Document.prototype, "body");
    const documentElement = getter(w.Document.prototype, "documentElement");
    const localName = getter(w.Element.prototype, "localName");
    const namespaceURI = getter(w.Element.prototype, "namespaceURI");
    const getAttribute = uncurry(w.Element.prototype.getAttribute);
    const getAttributeNS = uncurry(w.Element.prototype.getAttributeNS);
    const strLower = uncurry(w.String.prototype.toLowerCase);
    const strSlice = uncurry(w.String.prototype.slice);
    const charCode = uncurry(w.String.prototype.charCodeAt);
    const toInt = w.parseInt;
    const takesText = textTaker(w, editable);
    const space = (c) => c === 32 || c >= 9 && c <= 13 && c !== 11;
    const firstRole = (role) => {
      let from = 0;
      while (from < role.length && space(charCode(role, from))) from++;
      let to = from;
      while (to < role.length && !space(charCode(role, to))) to++;
      return strLower(strSlice(role, from, to));
    };
    return (el) => {
      if (el === null || el === bodyOf(D) || el === documentElement(D) || takesText(el)) return false;
      const name = localName(el);
      const ns = namespaceURI(el);
      if (name === "hew-button") return true;
      if (ns === HTML_NS3 && (name === "button" || name === "summary" || name === "select" || name === "input")) return true;
      if ((ns === HTML_NS3 && (name === "a" || name === "area") || ns === SVG_NS && name === "a") && getAttribute(el, "href") !== null) return true;
      if (ns === SVG_NS && name === "a" && getAttributeNS(el, XLINK_NS, "href") !== null) return true;
      const role = getAttribute(el, "role");
      if (role !== null) {
        const first = firstRole(role);
        for (let i = 0; i < ROLES.length; i++) if (ROLES[i] === first) return true;
      }
      const order = getAttribute(el, "tabindex");
      return order !== null && toInt(order, 10) >= 0;
    };
  }
  function focusStates(w, editable) {
    const takesText = textTaker(w, editable);
    const isControl = controls(w, editable);
    return (el) => ({ editable: takesText(el), control: isControl(el) });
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
    return text.split(separator).join(".").split(",").join(".");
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
    const meters = readLength(text, format, locale);
    return meters === null || isFinite(meters) ? meters : null;
  }
  function readLength(text, format, locale) {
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

  // ../../node_modules/.pnpm/@messageformat+parser@5.2.0/node_modules/@messageformat/parser/esm/lexer.js
  var import_moo = __toESM(require_moo(), 1);
  var states = {
    body: {
      doubleapos: { match: "''", value: () => "'" },
      quoted: {
        lineBreaks: true,
        match: /'[{}#](?:[^']|'')*'(?!')/u,
        value: (src) => src.slice(1, -1).replace(/''/g, "'")
      },
      argument: {
        lineBreaks: true,
        match: /\{\s*[^\p{Pat_Syn}\p{Pat_WS}]+\s*/u,
        push: "arg",
        value: (src) => src.substring(1).trim()
      },
      octothorpe: "#",
      end: { match: "}", pop: 1 },
      content: { lineBreaks: true, match: /[^][^{}#']*/u }
    },
    arg: {
      select: {
        lineBreaks: true,
        match: /,\s*(?:plural|select|selectordinal)\s*,\s*/u,
        next: "select",
        value: (src) => src.split(",")[1].trim()
      },
      "func-args": {
        lineBreaks: true,
        match: /,\s*[^\p{Pat_Syn}\p{Pat_WS}]+\s*,/u,
        next: "body",
        value: (src) => src.split(",")[1].trim()
      },
      "func-simple": {
        lineBreaks: true,
        match: /,\s*[^\p{Pat_Syn}\p{Pat_WS}]+\s*/u,
        value: (src) => src.substring(1).trim()
      },
      end: { match: "}", pop: 1 }
    },
    select: {
      offset: {
        lineBreaks: true,
        match: /\s*offset\s*:\s*\d+\s*/u,
        value: (src) => src.split(":")[1].trim()
      },
      case: {
        lineBreaks: true,
        match: /\s*(?:=\d+|[^\p{Pat_Syn}\p{Pat_WS}]+)\s*\{/u,
        push: "body",
        value: (src) => src.substring(0, src.indexOf("{")).trim()
      },
      end: { match: /\s*\}/u, pop: 1 }
    }
  };
  var lexer = import_moo.default.states(states);

  // ../../node_modules/.pnpm/@messageformat+parser@5.2.0/node_modules/@messageformat/parser/esm/parser.js
  var getContext = (lt) => ({
    offset: lt.offset,
    line: lt.line,
    col: lt.col,
    text: lt.text,
    lineBreaks: lt.lineBreaks
  });
  var isSelectType = (type) => type === "plural" || type === "select" || type === "selectordinal";
  function strictArgStyleParam(lt, param) {
    let value = "";
    let text = "";
    for (const p of param) {
      const pText = p.ctx.text;
      text += pText;
      switch (p.type) {
        case "content":
          value += p.value;
          break;
        case "argument":
        case "function":
        case "octothorpe":
          value += pText;
          break;
        default:
          throw new ParseError(lt, `Unsupported part in strict mode function arg style: ${pText}`);
      }
    }
    const c = {
      type: "content",
      value: value.trim(),
      ctx: Object.assign({}, param[0].ctx, { text })
    };
    return [c];
  }
  var strictArgTypes = [
    "number",
    "date",
    "time",
    "spellout",
    "ordinal",
    "duration"
  ];
  var defaultPluralKeys = ["zero", "one", "two", "few", "many", "other"];
  var ParseError = class extends Error {
    /** @internal */
    constructor(lt, msg) {
      super(lexer.formatError(lt, msg));
    }
  };
  var Parser = class {
    lexer;
    strict;
    cardinalKeys;
    ordinalKeys;
    strictPluralKeys;
    constructor(src, opt) {
      this.lexer = lexer.reset(src);
      this.cardinalKeys = opt?.cardinal ?? defaultPluralKeys;
      this.ordinalKeys = opt?.ordinal ?? defaultPluralKeys;
      this.strict = opt?.strict ?? false;
      this.strictPluralKeys = opt?.strictPluralKeys ?? true;
    }
    parse() {
      return this.parseBody(false, true);
    }
    checkSelectKey(lt, type, key) {
      if (key[0] === "=") {
        if (type === "select") {
          throw new ParseError(lt, `The case ${key} is not valid with select`);
        }
      } else if (type !== "select") {
        const keys = type === "plural" ? this.cardinalKeys : this.ordinalKeys;
        if (this.strictPluralKeys && keys.length > 0 && !keys.includes(key)) {
          const msg = `The ${type} case ${key} is not valid in this locale`;
          throw new ParseError(lt, msg);
        }
      }
    }
    parseSelect({ value: arg }, inPlural, ctx, type) {
      const sel = { type, arg, cases: [], ctx };
      if (type === "plural" || type === "selectordinal")
        inPlural = true;
      else if (this.strict)
        inPlural = false;
      for (const lt of this.lexer) {
        switch (lt.type) {
          case "offset":
            if (type === "select") {
              throw new ParseError(lt, "Unexpected plural offset for select");
            }
            if (sel.cases.length > 0) {
              throw new ParseError(lt, "Plural offset must be set before cases");
            }
            sel.pluralOffset = Number(lt.value);
            ctx.text += lt.text;
            ctx.lineBreaks += lt.lineBreaks;
            break;
          case "case": {
            this.checkSelectKey(lt, type, lt.value);
            sel.cases.push({
              key: lt.value,
              tokens: this.parseBody(inPlural),
              ctx: getContext(lt)
            });
            break;
          }
          case "end":
            return sel;
          /* istanbul ignore next: never happens */
          default:
            throw new ParseError(lt, `Unexpected lexer token: ${lt.type}`);
        }
      }
      throw new ParseError(null, "Unexpected message end");
    }
    parseArgToken(lt, inPlural) {
      const ctx = getContext(lt);
      const argType = this.lexer.next();
      if (!argType)
        throw new ParseError(null, "Unexpected message end");
      ctx.text += argType.text;
      ctx.lineBreaks += argType.lineBreaks;
      if (this.strict && (argType.type === "func-simple" || argType.type === "func-args") && !strictArgTypes.includes(argType.value)) {
        const msg = `Invalid strict mode function arg type: ${argType.value}`;
        throw new ParseError(lt, msg);
      }
      switch (argType.type) {
        case "end":
          return { type: "argument", arg: lt.value, ctx };
        case "func-simple": {
          const end = this.lexer.next();
          if (!end)
            throw new ParseError(null, "Unexpected message end");
          if (end.type !== "end") {
            throw new ParseError(end, `Unexpected lexer token: ${end.type}`);
          }
          ctx.text += end.text;
          if (isSelectType(argType.value.toLowerCase())) {
            throw new ParseError(argType, `Invalid type identifier: ${argType.value}`);
          }
          return {
            type: "function",
            arg: lt.value,
            key: argType.value,
            ctx
          };
        }
        case "func-args": {
          if (isSelectType(argType.value.toLowerCase())) {
            const msg = `Invalid type identifier: ${argType.value}`;
            throw new ParseError(argType, msg);
          }
          let param = this.parseBody(this.strict ? false : inPlural);
          if (this.strict && param.length > 0) {
            param = strictArgStyleParam(lt, param);
          }
          return {
            type: "function",
            arg: lt.value,
            key: argType.value,
            param,
            ctx
          };
        }
        case "select":
          if (isSelectType(argType.value)) {
            return this.parseSelect(lt, inPlural, ctx, argType.value);
          } else {
            throw new ParseError(argType, `Unexpected select type ${argType.value}`);
          }
        /* istanbul ignore next: never happens */
        default:
          throw new ParseError(argType, `Unexpected lexer token: ${argType.type}`);
      }
    }
    parseBody(inPlural, atRoot) {
      const tokens = [];
      let content = null;
      for (const lt of this.lexer) {
        if (lt.type === "argument") {
          if (content)
            content = null;
          tokens.push(this.parseArgToken(lt, inPlural));
        } else if (lt.type === "octothorpe" && inPlural) {
          if (content)
            content = null;
          tokens.push({ type: "octothorpe", ctx: getContext(lt) });
        } else if (lt.type === "end" && !atRoot) {
          return tokens;
        } else {
          let value = lt.value;
          if (!inPlural && lt.type === "quoted" && value[0] === "#") {
            if (value.includes("{")) {
              const errMsg = `Unsupported escape pattern: ${value}`;
              throw new ParseError(lt, errMsg);
            }
            value = lt.text;
          }
          if (content) {
            content.value += value;
            content.ctx.text += lt.text;
            content.ctx.lineBreaks += lt.lineBreaks;
          } else {
            content = { type: "content", value, ctx: getContext(lt) };
            tokens.push(content);
          }
        }
      }
      if (atRoot)
        return tokens;
      throw new ParseError(null, "Unexpected message end");
    }
  };
  function parse(src, options = {}) {
    const parser = new Parser(src, options);
    return parser.parse();
  }

  // ../../node_modules/.pnpm/@messageformat+date-skeleton@1.1.0/node_modules/@messageformat/date-skeleton/lib/options.js
  var DateFormatError = class extends Error {
    /** @internal */
    constructor(msg, token, type) {
      super(msg);
      this.token = token;
      this.type = type || "error";
    }
  };
  var alpha = (width) => width < 4 ? "short" : width === 4 ? "long" : "narrow";
  var numeric = (width) => width % 2 === 0 ? "2-digit" : "numeric";
  function yearOptions(token, onError) {
    switch (token.char) {
      case "y":
        return { year: numeric(token.width) };
      case "r":
        return { calendar: "gregory", year: "numeric" };
      case "u":
      case "U":
      case "Y":
      default:
        onError(`${token.desc} is not supported; falling back to year:numeric`, DateFormatError.WARNING);
        return { year: "numeric" };
    }
  }
  function monthStyle(token, onError) {
    switch (token.width) {
      case 1:
        return "numeric";
      case 2:
        return "2-digit";
      case 3:
        return "short";
      case 4:
        return "long";
      case 5:
        return "narrow";
      default:
        onError(`${token.desc} is not supported with width ${token.width}`);
        return void 0;
    }
  }
  function dayStyle(token, onError) {
    const { char, desc, width } = token;
    if (char === "d") {
      return numeric(width);
    } else {
      onError(`${desc} is not supported`);
      return void 0;
    }
  }
  function weekdayStyle(token, onError) {
    const { char, desc, width } = token;
    if ((char === "c" || char === "e") && width < 3) {
      const msg = `Numeric value is not supported for ${desc}; falling back to weekday:short`;
      onError(msg, DateFormatError.WARNING);
    }
    return alpha(width);
  }
  function hourOptions(token) {
    const hour = numeric(token.width);
    let hourCycle;
    switch (token.char) {
      case "h":
        hourCycle = "h12";
        break;
      case "H":
        hourCycle = "h23";
        break;
      case "k":
        hourCycle = "h24";
        break;
      case "K":
        hourCycle = "h11";
        break;
    }
    return hourCycle ? { hour, hourCycle } : { hour };
  }
  function timeZoneNameStyle(token, onError) {
    const { char, desc, width } = token;
    switch (char) {
      case "v":
      case "z":
        return width === 4 ? "long" : "short";
      case "V":
        if (width === 4)
          return "long";
        onError(`${desc} is not supported with width ${width}`);
        return void 0;
      case "X":
        onError(`${desc} is not supported`);
        return void 0;
    }
    return "short";
  }
  function compileOptions(token, onError) {
    switch (token.field) {
      case "era":
        return { era: alpha(token.width) };
      case "year":
        return yearOptions(token, onError);
      case "month":
        return { month: monthStyle(token, onError) };
      case "day":
        return { day: dayStyle(token, onError) };
      case "weekday":
        return { weekday: weekdayStyle(token, onError) };
      case "period":
        return void 0;
      case "hour":
        return hourOptions(token);
      case "min":
        return { minute: numeric(token.width) };
      case "sec":
        return { second: numeric(token.width) };
      case "tz":
        return { timeZoneName: timeZoneNameStyle(token, onError) };
      case "quarter":
      case "week":
      case "sec-frac":
      case "ms":
        onError(`${token.desc} is not supported`);
    }
    return void 0;
  }
  function getDateFormatOptions(tokens, timeZone, onError = (error) => {
    throw error;
  }) {
    const options = {
      timeZone
    };
    const fields2 = [];
    for (const token of tokens) {
      const { error, field, str } = token;
      if (error) {
        const dte = new DateFormatError(error.message, token);
        dte.stack = error.stack;
        onError(dte);
      }
      if (str) {
        const msg = `Ignoring string part: ${str}`;
        onError(new DateFormatError(msg, token, DateFormatError.WARNING));
      }
      if (field) {
        if (fields2.indexOf(field) === -1)
          fields2.push(field);
        else
          onError(new DateFormatError(`Duplicate ${field} token`, token));
      }
      const opt = compileOptions(token, (msg, isWarning) => onError(new DateFormatError(msg, token, isWarning)));
      if (opt)
        Object.assign(options, opt);
    }
    return options;
  }

  // ../../node_modules/.pnpm/@messageformat+date-skeleton@1.1.0/node_modules/@messageformat/date-skeleton/lib/tokens.js
  var fields = {
    G: { field: "era", desc: "Era" },
    y: { field: "year", desc: "Year" },
    Y: { field: "year", desc: 'Year of "Week of Year"' },
    u: { field: "year", desc: "Extended year" },
    U: { field: "year", desc: "Cyclic year name" },
    r: { field: "year", desc: "Related Gregorian year" },
    Q: { field: "quarter", desc: "Quarter" },
    q: { field: "quarter", desc: "Stand-alone quarter" },
    M: { field: "month", desc: "Month in year" },
    L: { field: "month", desc: "Stand-alone month in year" },
    w: { field: "week", desc: "Week of year" },
    W: { field: "week", desc: "Week of month" },
    d: { field: "day", desc: "Day in month" },
    D: { field: "day", desc: "Day of year" },
    F: { field: "day", desc: "Day of week in month" },
    g: { field: "day", desc: "Modified julian day" },
    E: { field: "weekday", desc: "Day of week" },
    e: { field: "weekday", desc: "Local day of week" },
    c: { field: "weekday", desc: "Stand-alone local day of week" },
    a: { field: "period", desc: "AM/PM marker" },
    b: { field: "period", desc: "AM/PM/noon/midnight marker" },
    B: { field: "period", desc: "Flexible day period" },
    h: { field: "hour", desc: "Hour in AM/PM (1~12)" },
    H: { field: "hour", desc: "Hour in day (0~23)" },
    k: { field: "hour", desc: "Hour in day (1~24)" },
    K: { field: "hour", desc: "Hour in AM/PM (0~11)" },
    j: { field: "hour", desc: "Hour in preferred cycle" },
    J: { field: "hour", desc: "Hour in preferred cycle without marker" },
    C: { field: "hour", desc: "Hour in preferred cycle with flexible marker" },
    m: { field: "min", desc: "Minute in hour" },
    s: { field: "sec", desc: "Second in minute" },
    S: { field: "sec-frac", desc: "Fractional second" },
    A: { field: "ms", desc: "Milliseconds in day" },
    z: { field: "tz", desc: "Time Zone: specific non-location" },
    Z: { field: "tz", desc: "Time Zone" },
    O: { field: "tz", desc: "Time Zone: localized" },
    v: { field: "tz", desc: "Time Zone: generic non-location" },
    V: { field: "tz", desc: "Time Zone: ID" },
    X: { field: "tz", desc: "Time Zone: ISO8601 with Z" },
    x: { field: "tz", desc: "Time Zone: ISO8601" }
  };
  var isLetter = (char) => char >= "A" && char <= "Z" || char >= "a" && char <= "z";
  function readFieldToken(src, pos) {
    const char = src[pos];
    let width = 1;
    while (src[++pos] === char)
      ++width;
    const field = fields[char];
    if (!field) {
      const msg = `The letter ${char} is not a valid field identifier`;
      return { char, error: new Error(msg), width };
    }
    return { char, field: field.field, desc: field.desc, width };
  }
  function readQuotedToken(src, pos) {
    let str = src[++pos];
    let width = 2;
    if (str === "'")
      return { char: "'", str, width };
    while (true) {
      const next = src[++pos];
      ++width;
      if (next === void 0) {
        const msg = `Unterminated quoted literal in pattern: ${str || src}`;
        return { char: "'", error: new Error(msg), str, width };
      } else if (next === "'") {
        if (src[++pos] !== "'")
          return { char: "'", str, width };
        else
          ++width;
      }
      str += next;
    }
  }
  function readToken(src, pos) {
    const char = src[pos];
    if (!char)
      return null;
    if (isLetter(char))
      return readFieldToken(src, pos);
    if (char === "'")
      return readQuotedToken(src, pos);
    let str = char;
    let width = 1;
    while (true) {
      const next = src[++pos];
      if (!next || isLetter(next) || next === "'")
        return { char, str, width };
      str += next;
      width += 1;
    }
  }
  function parseDateTokens(src) {
    const tokens = [];
    let pos = 0;
    while (true) {
      const token = readToken(src, pos);
      if (!token)
        return tokens;
      tokens.push(token);
      pos += token.width;
    }
  }

  // ../../node_modules/.pnpm/@lingui+message-utils@6.13.0/node_modules/@lingui/message-utils/dist/compileMessage.mjs
  function processTokens(tokens, mapText) {
    if (!tokens.filter((token) => token.type !== "content").length) {
      return tokens.map((token) => mapText(token.value));
    }
    return tokens.map((token) => {
      if (token.type === "content") {
        return mapText(token.value);
      } else if (token.type === "octothorpe") {
        return "#";
      } else if (token.type === "argument") {
        return [token.arg];
      } else if (token.type === "function") {
        const _param = token?.param?.[0];
        if (token.key === "date" && _param) {
          const opts = compileDateExpression(_param.value.trim(), (e) => {
            throw new Error(`Unable to compile date expression: ${e.message}`);
          });
          return [token.arg, token.key, opts];
        }
        if (_param) {
          return [token.arg, token.key, _param.value.trim()];
        } else {
          return [token.arg, token.key];
        }
      }
      const offset = token.pluralOffset;
      const formatProps = {};
      token.cases.forEach(({ key, tokens: tokens2 }) => {
        const prop = key[0] === "=" ? key.slice(1) : key;
        formatProps[prop] = processTokens(tokens2, mapText);
      });
      return [
        token.arg,
        token.type,
        {
          offset,
          ...formatProps
        }
      ];
    });
  }
  function compileDateExpression(format, onError) {
    if (/^::/.test(format)) {
      const tokens = parseDateTokens(format.substring(2));
      return getDateFormatOptions(tokens, void 0, onError);
    }
    return format;
  }
  function compileMessageOrThrow(message, mapText = (v) => v) {
    return processTokens(parse(message), mapText);
  }

  // ../../node_modules/.pnpm/@lingui+core@6.13.0_@babel+core@7.29.21_supports-color@8.1.1_/node_modules/@lingui/core/dist/index.mjs
  var isString = (s) => typeof s === "string";
  var isFunction = (f) => typeof f === "function";
  var cache2 = /* @__PURE__ */ new Map();
  var defaultLocale = "en";
  function normalizeLocales(locales) {
    const out = Array.isArray(locales) ? locales : [locales];
    return [...out, defaultLocale];
  }
  function date(locales, value, format) {
    const _locales = normalizeLocales(locales);
    if (!format) {
      format = "default";
    }
    let o;
    if (typeof format === "string") {
      o = {
        day: "numeric",
        month: "short",
        year: "numeric"
      };
      switch (format) {
        case "full":
          o.weekday = "long";
        case "long":
          o.month = "long";
          break;
        case "short":
          o.month = "numeric";
          break;
      }
    } else {
      o = format;
    }
    const formatter = getMemoized(
      () => cacheKey("date", _locales, format),
      () => new Intl.DateTimeFormat(_locales, o)
    );
    return formatter.format(isString(value) ? new Date(value) : value);
  }
  function time(locales, value, format) {
    let o;
    if (!format) {
      format = "default";
    }
    if (typeof format === "string") {
      o = {
        second: "numeric",
        minute: "numeric",
        hour: "numeric"
      };
      switch (format) {
        case "full":
        case "long":
          o.timeZoneName = "short";
          break;
        case "short":
          delete o.second;
      }
    } else {
      o = format;
    }
    return date(locales, value, o);
  }
  function number(locales, value, format) {
    const _locales = normalizeLocales(locales);
    const formatter = getMemoized(
      () => cacheKey("number", _locales, format),
      () => new Intl.NumberFormat(_locales, format)
    );
    return formatter.format(value);
  }
  function plural(locales, ordinal, value, { offset = 0, ...rules }) {
    const _locales = normalizeLocales(locales);
    const plurals = ordinal ? getMemoized(
      () => cacheKey("plural-ordinal", _locales),
      () => new Intl.PluralRules(_locales, { type: "ordinal" })
    ) : getMemoized(
      () => cacheKey("plural-cardinal", _locales),
      () => new Intl.PluralRules(_locales, { type: "cardinal" })
    );
    return rules[value] ?? rules[plurals.select(value - offset)] ?? rules.other;
  }
  function getMemoized(getKey, construct) {
    const key = getKey();
    let formatter = cache2.get(key);
    if (!formatter) {
      formatter = construct();
      cache2.set(key, formatter);
    }
    return formatter;
  }
  function cacheKey(type, locales, options) {
    const localeKey = locales.join("-");
    return `${type}-${localeKey}-${JSON.stringify(options)}`;
  }
  var ESCAPE_SEQUENCE_REGEX = /\\u[a-fA-F0-9]{4}|\\x[a-fA-F0-9]{2}/;
  var decodeEscapeSequences = (str) => {
    return str.replace(
      // Same pattern but with capturing groups for extracting values during replacement
      /\\u([a-fA-F0-9]{4})|\\x([a-fA-F0-9]{2})/g,
      (_, unicode, hex) => {
        if (unicode) {
          const codePoint = parseInt(unicode, 16);
          return String.fromCharCode(codePoint);
        } else {
          const codePoint = parseInt(hex, 16);
          return String.fromCharCode(codePoint);
        }
      }
    );
  };
  var OCTOTHORPE_PH = "%__lingui_octothorpe__%";
  var decodeMessageText = (text) => ESCAPE_SEQUENCE_REGEX.test(text) ? decodeEscapeSequences(text) : text;
  var BUILT_IN_FORMATTERS = [
    "plural",
    "selectordinal",
    "select",
    "number",
    "date",
    "time"
  ];
  var getDefaultFormats = (locale, passedLocales, formats = {}) => {
    const locales = passedLocales || locale;
    const style = (format) => {
      if (typeof format === "object") return format;
      return formats[format];
    };
    const replaceOctothorpe = (value, message) => {
      const numberFormat = Object.keys(formats).length ? style("number") : void 0;
      const valueStr = number(locales, value, numberFormat);
      return message.replace(new RegExp(OCTOTHORPE_PH, "g"), valueStr);
    };
    return {
      plural: (value, cases) => {
        const { offset = 0 } = cases;
        const message = plural(locales, false, value, cases);
        return replaceOctothorpe(value - offset, message);
      },
      selectordinal: (value, cases) => {
        const { offset = 0 } = cases;
        const message = plural(locales, true, value, cases);
        return replaceOctothorpe(value - offset, message);
      },
      select: selectFormatter,
      number: (value, format) => number(
        locales,
        value,
        style(format) || { style: format }
      ),
      date: (value, format) => date(locales, value, style(format) || format),
      time: (value, format) => time(locales, value, style(format) || format)
    };
  };
  var getOwnProperty = (object, key) => object && Object.prototype.hasOwnProperty.call(object, key) ? object[key] : void 0;
  var selectFormatter = (value, rules) => (
    // Own-property check so a runtime value like "constructor" or "toString"
    // falls back to the `other` branch instead of resolving to a member
    // inherited from Object.prototype.
    (Object.prototype.hasOwnProperty.call(rules, value) ? rules[value] : void 0) ?? rules.other
  );
  function interpolate(translation, locale, locales, customFormatters = {}) {
    return (values = {}, formats, variables) => {
      const formatters = getDefaultFormats(locale, locales, formats);
      const getValue = (name) => {
        const variable = getOwnProperty(variables, name);
        return getOwnProperty(values, name) ?? (isFunction(variable) ? variable() : variable);
      };
      const formatMessage = (tokens, replaceOctothorpe = false) => {
        if (!Array.isArray(tokens)) {
          return isString(tokens) ? decodeMessageText(tokens) : tokens;
        }
        return tokens.reduce((message, token) => {
          if (token === "#" && replaceOctothorpe) {
            return message + OCTOTHORPE_PH;
          }
          if (isString(token)) {
            return message + decodeMessageText(token);
          }
          const [name, type, format] = token;
          let interpolatedFormat = {};
          if (type === "plural" || type === "selectordinal" || type === "select") {
            Object.entries(format).forEach(
              ([key, value2]) => {
                interpolatedFormat[key] = formatMessage(
                  value2,
                  type === "plural" || type === "selectordinal"
                );
              }
            );
          } else {
            interpolatedFormat = format;
          }
          let value;
          const builtInFormatter = type && getOwnProperty(
            formatters,
            type
          );
          const customFormatter = type && getOwnProperty(customFormatters, type);
          if (!type) {
            value = getValue(name);
          } else if (builtInFormatter) {
            value = builtInFormatter(getValue(name), interpolatedFormat);
          } else if (customFormatter) {
            value = customFormatter(getValue(name), {
              locale,
              locales,
              param: format
            });
          } else {
            if (false) {
              console.warn(
                `Lingui: Unknown formatter "${type}" used in "{${name}, ${type}}". The value is rendered without formatting. Register custom formatters with \`i18n.setFormatters()\`.`
              );
            }
            value = getValue(name);
          }
          if (value == null) {
            return message;
          }
          return message + value;
        }, "");
      };
      const result = formatMessage(translation);
      if (isString(result)) return result;
      return result ? String(result) : "";
    };
  }
  var EventEmitter = class {
    _events = {};
    on(event, listener) {
      this._events[event] ??= /* @__PURE__ */ new Set();
      this._events[event].add(listener);
      return () => this.removeListener(event, listener);
    }
    removeListener(event, listener) {
      const listeners = this._events[event];
      listeners?.delete(listener);
      if (listeners?.size === 0) {
        delete this._events[event];
      }
    }
    emit(event, ...args) {
      const listeners = this._events[event];
      if (!listeners) return;
      for (const listener of [...listeners]) {
        listener.apply(this, args);
      }
    }
  };
  var I18n = class extends EventEmitter {
    _locale = "";
    _locales;
    _messages = /* @__PURE__ */ Object.create(null);
    _variables = {};
    _formatters = {};
    _missing;
    _messageCompiler;
    _changeCount = 0;
    constructor(params) {
      super();
      if (false) {
        this.setMessagesCompiler(compileMessage);
      }
      if (params.missing != null) this._missing = params.missing;
      if (params.messages != null) this.load(params.messages);
      if (params.variables != null) this._variables = { ...params.variables };
      if (params.formatters != null) {
        assertNoReservedFormatters(params.formatters);
        this._formatters = { ...params.formatters };
      }
      if (typeof params.locale === "string" || params.locales) {
        this.activate(params.locale ?? defaultLocale, params.locales);
      }
    }
    get locale() {
      return this._locale;
    }
    get locales() {
      return this._locales;
    }
    get messages() {
      return this._messages[this._locale] ?? {};
    }
    get variables() {
      return this._variables;
    }
    /**
     * Number of "change" events emitted, so a late subscriber can tell it missed one even when the locale is unchanged.
     */
    get changeCount() {
      return this._changeCount;
    }
    emit(event, ...args) {
      if (event === "change") this._changeCount++;
      super.emit(event, ...args);
    }
    setVariable(name, value) {
      if (value === void 0) {
        delete this._variables[name];
      } else {
        this._variables[name] = value;
      }
      this.emit("change");
      return this;
    }
    setVariables(variables) {
      this._variables = {
        ...isFunction(variables) ? variables(this._variables) : variables
      };
      this.emit("change");
      return this;
    }
    get formatters() {
      return this._formatters;
    }
    setFormatter(name, formatter) {
      if (formatter === void 0) {
        delete this._formatters[name];
      } else {
        assertNoReservedFormatters({ [name]: formatter });
        this._formatters[name] = formatter;
      }
      this.emit("change");
      return this;
    }
    setFormatters(formatters) {
      const next = isFunction(formatters) ? formatters(this._formatters) : formatters;
      assertNoReservedFormatters(next);
      this._formatters = { ...next };
      this.emit("change");
      return this;
    }
    /**
     * Registers a `MessageCompiler` to enable the use of uncompiled catalogs at runtime.
     *
     * In production builds, the `MessageCompiler` is typically excluded to reduce bundle size.
     * By default, message catalogs should be precompiled during the build process. However,
     * if you need to compile catalogs at runtime, you can use this method to set a message compiler.
     *
     * Example usage:
     *
     * ```ts
     * import { compileMessage } from "@lingui/message-utils/compileMessage";
     *
     * i18n.setMessagesCompiler(compileMessage);
     * ```
     */
    setMessagesCompiler(compiler) {
      this._messageCompiler = compiler;
      return this;
    }
    _load(locale, messages) {
      const maybeMessages = Object.prototype.hasOwnProperty.call(
        this._messages,
        locale
      ) ? this._messages[locale] : void 0;
      if (!maybeMessages) {
        this._messages[locale] = messages;
      } else {
        Object.assign(maybeMessages, messages);
      }
    }
    load(localeOrMessages, messages) {
      if (typeof localeOrMessages == "string" && typeof messages === "object") {
        this._load(localeOrMessages, messages);
      } else {
        Object.entries(localeOrMessages).forEach(
          ([locale, messages2]) => this._load(locale, messages2)
        );
      }
      this.emit("change");
    }
    /**
     * @param options {@link LoadAndActivateOptions}
     */
    loadAndActivate({ locale, locales, messages }) {
      this._locale = locale;
      this._locales = locales || void 0;
      this._messages[this._locale] = messages;
      this.emit("change");
    }
    activate(locale, locales) {
      if (false) {
        if (!this._messages[locale]) {
          console.warn(`Messages for locale "${locale}" not loaded.`);
        }
      }
      this._locale = locale;
      this._locales = locales;
      this.emit("change");
    }
    _(id, values, options) {
      if (!this.locale) {
        throw new Error(
          "Lingui: Attempted to call a translation function without setting a locale.\nMake sure to call `i18n.activate(locale)` before using Lingui functions.\nThis issue may also occur due to a race condition in your initialization logic."
        );
      }
      let message = options?.message;
      if (id && !isString(id)) {
        values = id.values || values;
        message = id.message;
        id = id.id;
      }
      if (!id) {
        id = "";
      }
      const messages = this.messages;
      const messageForId = Object.prototype.hasOwnProperty.call(messages, id) ? messages[id] : void 0;
      const messageMissing = messageForId === void 0;
      const missing = this._missing;
      if (missing && messageMissing) {
        return isFunction(missing) ? missing(this._locale, id) : missing;
      }
      if (messageMissing) {
        this.emit("missing", { id, locale: this._locale });
      }
      let translation = messageForId || message || id;
      if (isString(translation)) {
        if (this._messageCompiler) {
          translation = this._messageCompiler(translation);
        } else {
          console.warn(`Uncompiled message detected! Message:

> ${translation}

That means you use raw catalog or your catalog doesn't have a translation for the message and fallback was used.
ICU features such as interpolation and plurals will not work properly for that message.

Please compile your catalog first.
`);
        }
      }
      if (isString(translation) && ESCAPE_SEQUENCE_REGEX.test(translation))
        return decodeEscapeSequences(translation);
      if (isString(translation)) return translation;
      return interpolate(
        translation,
        this._locale,
        this._locales,
        this._formatters
      )(values, options?.formats, this._variables);
    }
    /**
     * Alias for {@see I18n._}
     */
    t = this._.bind(this);
    /**
     * @deprecated Use `Intl.DateTimeFormat` directly. This helper will be removed.
     */
    date(value, format) {
      return date(this._locales || this._locale, value, format);
    }
    /**
     * @deprecated Use `Intl.NumberFormat` directly. This helper will be removed.
     */
    number(value, format) {
      return number(this._locales || this._locale, value, format);
    }
  };
  function assertNoReservedFormatters(formatters) {
    const reserved = Object.keys(formatters).filter(
      (name) => BUILT_IN_FORMATTERS.includes(name)
    );
    if (reserved.length) {
      throw new Error(
        `Lingui: Formatter names ${reserved.map((name) => `"${name}"`).join(", ")} are reserved for built-in ICU formatters.`
      );
    }
  }
  function setupI18n(params = {}) {
    return new I18n(params);
  }
  var i18n = setupI18n();

  // src/i18n.ts
  var MAX_TAGS = 4;
  var MAX_TAG_CHARS = 35;
  var MAX_MESSAGES = 5e3;
  var MAX_MERGED_MESSAGES = MAX_TAGS * MAX_MESSAGES;
  var MAX_KEY_CHARS = 128;
  var MAX_MESSAGE_CHARS = 4e3;
  function charCount(text, max) {
    if (text.length <= max) return text.length;
    if (text.length > max * 2) return max + 1;
    let n = 0;
    for (const _ of text) if (++n > max) break;
    return n;
  }
  function intlTag(chain) {
    for (const tag of chain) {
      try {
        Intl.getCanonicalLocales(tag);
        new Intl.NumberFormat(tag);
        return tag;
      } catch {
      }
    }
    return "en";
  }
  function createI18n(env) {
    const i18n2 = setupI18n({});
    i18n2.setMessagesCompiler(compileMessageOrThrow);
    let chain = [];
    let messages = /* @__PURE__ */ Object.create(null);
    const listeners = /* @__PURE__ */ new Set();
    const t = (key, vars) => {
      if (typeof key !== "string") return "";
      try {
        if (chain.length === 0 || !Object.prototype.hasOwnProperty.call(messages, key)) return key;
        const message = messages[key];
        if (message === "") return "";
        const values = typeof vars === "object" && vars !== null ? vars : void 0;
        const out = i18n2._(key, values);
        return typeof out === "string" ? out : key;
      } catch {
        return key;
      }
    };
    const api = {
      get locale() {
        return chain[0] ?? null;
      },
      get chain() {
        return [...chain];
      },
      t,
      setLocale(tag) {
        if (tag !== null && typeof tag !== "string") return Promise.reject(new TypeError("a language tag is a string, or null"));
        return env.setLocale(tag).then(() => void 0);
      },
      onChange(fn) {
        if (typeof fn !== "function") throw new TypeError("a listener is a function");
        listeners.add(fn);
        return () => {
          listeners.delete(fn);
        };
      }
    };
    return {
      api,
      receive(message) {
        const tags = message.chain;
        const given = message.messages;
        if (!Array.isArray(tags) || typeof given !== "object" || given === null) return;
        const nextChain = [];
        for (const tag of tags) {
          if (typeof tag !== "string" || tag.length === 0 || tag.length > MAX_TAG_CHARS || nextChain.length >= MAX_TAGS) return;
          nextChain.push(tag);
        }
        const next = /* @__PURE__ */ Object.create(null);
        let count = 0;
        for (const key of Object.keys(given)) {
          if (count >= MAX_MERGED_MESSAGES) break;
          const value = given[key];
          if (typeof value !== "string" || key.length === 0 || charCount(key, MAX_KEY_CHARS) > MAX_KEY_CHARS || charCount(value, MAX_MESSAGE_CHARS) > MAX_MESSAGE_CHARS) continue;
          next[key] = value;
          count++;
        }
        chain = nextChain;
        messages = next;
        try {
          const tag = intlTag(chain);
          i18n2.loadAndActivate({ locale: tag, messages: next });
        } catch (e) {
          env.report("the language could not be set; hew.i18n.t answers keys", e);
          chain = [];
        }
        for (const fn of [...listeners]) {
          try {
            fn();
          } catch (e) {
            env.report("a language listener", e);
          }
        }
      }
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
    const parse2 = JSON.parse;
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
        return parse2(text);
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
    const i18n2 = createI18n({
      setLocale: (tag) => call("hew.i18n.set_locale", { locale: tag }),
      report
    });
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
      i18n: i18n2.api,
      t: i18n2.api.t,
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
          case "locale":
            i18n2.receive(message);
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
  var PAGING_KEYS = ["PageUp", "PageDown", "Home", "End"];
  var RTL = ["ar", "fa", "he", "ur"];
  var SHADOW_OPTIONS = ["mode", "delegatesFocus", "slotAssignment", "serializable", "customElementRegistry", "referenceTarget"];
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
  var HTML_NS4 = "http://www.w3.org/1999/xhtml";
  var SVG_NS2 = "http://www.w3.org/2000/svg";
  var XLINK_NS2 = "http://www.w3.org/1999/xlink";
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
    const defaultPrevented = getter(Event.prototype, "defaultPrevented");
    const cancelBubble = getter(Event.prototype, "cancelBubble");
    const define2 = O.defineProperty;
    const preventDefault = method(Event.prototype, "preventDefault");
    const stopImmediate = method(Event.prototype, "stopImmediatePropagation");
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
    const inputType = getter(HTMLInputElement.prototype, "type");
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
    const Observer = MutationObserver;
    const observe = method(MutationObserver.prototype, "observe");
    const scrollTo = uncurry(W.scrollTo);
    const BlobOf = Blob;
    const createObjectURL = FP.bind.call(URL.createObjectURL, URL);
    const now = Date.now;
    const later = FP.bind.call(W.setTimeout, W);
    const decode = decodeURIComponent;
    const parent = W.parent;
    const guard = guardDom(W, (name) => send({ t: "forbidden", name }));
    let port = null;
    let started = false;
    let ready = false;
    let runtime = null;
    let waiting = null;
    let haveUnits = false;
    let haveTheme = false;
    let lastFocus = false;
    let lastControl = false;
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
        if (namespaceURI(el) === HTML_NS4 && (name === "input" || name === "textarea" || name === "select")) return true;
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
        if (namespaceURI(el) === HTML_NS4 && (name === "button" || name === "summary" || name === "a" && hasAttribute(el, "href") === true)) return true;
        return getAttribute(el, "role") === "button";
      } catch {
        return false;
      }
    };
    const takesText = textTaker(W, editable);
    const isSelect = (el) => el !== null && namespaceURI(el) === HTML_NS4 && localName(el) === "select";
    const keepsSpace = (node) => {
      if (buttonLike(node)) return true;
      const el = element(node);
      return el !== null && namespaceURI(el) === HTML_NS4 && (localName(el) === "input" || localName(el) === "select") && !takesText(el);
    };
    const answersSpace = (node) => {
      if (!keepsSpace(node)) return false;
      const el = node;
      return !(namespaceURI(el) === HTML_NS4 && localName(el) === "input" && inputType(el) === "range");
    };
    const answersPaging = (el) => {
      if (isSelect(el)) return true;
      if (el === null || namespaceURI(el) !== HTML_NS4 || localName(el) !== "input") return false;
      const type = inputType(el);
      return type === "range" || type === "radio";
    };
    const focusPressed = pressFocus(W, focusGate, editable, buttonLike);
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
    const leftover = leftCaret(W, takesText, focused, answersSpace);
    const stateOf = focusStates(W, editable);
    const reportFocus = (value, control) => {
      if (value === lastFocus && control === lastControl) return;
      lastFocus = value;
      lastControl = control;
      send(control ? { t: "focus", editable: value, control: true } : { t: "focus", editable: value });
    };
    const refreshFocus = () => {
      let value = false;
      let control = false;
      try {
        if (hasFocus(D) === true) {
          const state = stateOf(focused());
          value = state.editable;
          control = state.control;
        }
      } catch {
        value = false;
        control = false;
      }
      reportFocus(value, control);
    };
    const watching = { childList: true, subtree: true, attributes: true, attributeFilter: ["contenteditable", ...CONTROL_ATTRIBUTES] };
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
          if (ns === HTML_NS4 && (name === "a" || name === "area") && hasAttribute(el, "href") === true) return getAttribute(el, "href");
          if (ns === SVG_NS2 && name === "a") {
            if (hasAttribute(el, "href") === true) return getAttribute(el, "href");
            const x = getAttributeNS(el, XLINK_NS2, "href");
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
    let pending = null;
    let swallow = false;
    const decide = (ev) => {
      const held = pending;
      if (held === null || held.ev !== ev) return;
      pending = null;
      if (cancelBubble(ev) !== true) held.run();
    };
    const watchPrevent = (ev) => {
      let called = false;
      try {
        define2(ev, "preventDefault", { __proto__: null, value: () => {
          called = true;
        } });
        define2(ev, "returnValue", { __proto__: null, get: () => false, set: (v) => {
          if (!v) called = true;
        } });
      } catch {
      }
      return () => called;
    };
    listen(W, "beforeinput", (ev) => {
      if (swallow && ev.isTrusted) preventDefault(ev);
    }, capture);
    for (const type of ["keyup", "mousedown", "blur"]) listen(W, type, (ev) => {
      if (ev.isTrusted && (type !== "blur" || firstOnPath(ev) === W)) swallow = false;
    }, capture);
    const watchRoot = (root) => {
      guard.watch(root);
      listen(root, "focusin", refreshFocus, capture);
      listen(root, "focusout", refreshFocus, capture);
      watch(root);
    };
    const headroom = (n) => n === 0 ? 0 : 1 + headroom(n - 1);
    const shadowWrapper = {
      attachShadow(init) {
        headroom(200);
        const wanted = { __proto__: null, clonable: false };
        if (init !== null && init !== void 0) {
          for (let i = 0; i < SHADOW_OPTIONS.length; i++) {
            const value = init[SHADOW_OPTIONS[i]];
            if (value !== void 0) wanted[SHADOW_OPTIONS[i]] = value;
          }
        }
        const root = attachShadow(this, wanted);
        rootsSet(roots, this, root);
        watchRoot(root);
        return root;
      }
    }.attachShadow;
    try {
      O.defineProperty(Element.prototype, "attachShadow", { value: shadowWrapper, writable: true, enumerable: true, configurable: true });
    } catch {
      guard.failed.push("attachShadow");
    }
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
      pending = null;
      swallow = false;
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
      const ctrl = ctrlOf(ev) === true;
      const meta = metaOf(ev) === true;
      const chord = commandKey === "meta" ? meta : ctrl;
      const removes = key === "Delete" || key === "Backspace" || chord && cutChordKey(key, altOf(ev) === true, shiftOf(ev) === true);
      if (takesText(target) || takesText(inner)) return;
      leftover.atKey(ev, commandKey);
      for (let i = 0; i < KEPT_KEYS.length; i++) if (KEPT_KEYS[i] === key) return;
      for (let i = 0; i < PAGING_KEYS.length; i++) if (PAGING_KEYS[i] === key && answersPaging(inner)) return;
      if (key.length === 1 && key >= "0" && key <= "9") return;
      if (!removes && (strSlice(code, 0, 5) === "Digit" || strSlice(code, 0, 6) === "Numpad")) return;
      if (key === " " && (keepsSpace(target) || keepsSpace(inner))) return;
      if (key.length === 1 && !ctrl && !meta && isSelect(inner)) return;
      if (chord) {
        if (nativeMenuChords) {
          swallow = removes;
          return;
        }
        if (copyChordKey(key, altOf(ev) === true) && leftover.inRange()) return;
        if (!removes) preventDefault(ev);
      }
      if (key.length < 1 || key.length > KEY_CHARS || code.length > KEY_CHARS) return;
      const writes = chord || forwardedWrites(key, { ctrl, meta, alt: altOf(ev) === true }, leftover.inUnfocusedField, commandKey);
      const keyCode = keyCodeOf(ev);
      const message = {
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
      };
      if (!removes) {
        if (!chord && writes) preventDefault(ev);
        send(message);
        return;
      }
      swallow = true;
      if (stateOf(inner).control) {
        if (writes) preventDefault(ev);
        return;
      }
      const held = defaultPrevented(ev) === true;
      const handled = held ? watchPrevent(ev) : () => defaultPrevented(ev) === true;
      pending = {
        ev,
        run: () => {
          if (handled()) return;
          if (!held && writes) preventDefault(ev);
          send(message);
        }
      };
      unlisten(W, "keydown", decide);
      listen(W, "keydown", decide);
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
      if (firstOnPath(ev) === W) reportFocus(false, false);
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
    const field = (m, key) => hasOwn(m, key) === true ? m[key] : void 0;
    const runEdit = editCommand(
      (command, value) => execCommand(D, command, false, value),
      () => takesText(focused()),
      leftover.inUnfocusedField,
      leftover.inRange
    );
    const applyEdit = (m) => runEdit(field(m, "command"), () => field(m, "text"));
    listen(W, "message", (ev) => {
      if (!ev.isTrusted || messageSource(ev) !== parent) return;
      const data = messageData(ev);
      if (data === null || typeof data !== "object" || field(data, "t") !== "edit") return;
      const command = field(data, "command");
      if (command !== "copy" && command !== "cut") return;
      stopImmediate(ev);
      applyEdit(data);
    }, { capture: true });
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
        chain: field(data, "chain"),
        messages: field(data, "messages"),
        id: field(data, "id"),
        entries: field(data, "entries"),
        missing: field(data, "missing"),
        open: field(data, "open"),
        x: field(data, "x"),
        y: field(data, "y")
      };
      switch (m.t) {
        case "ping":
          if (typeof m.n === "number") send({ t: "pong", n: m.n });
          return;
        case "input":
          focusGate?.set(m.open === true);
          if (m.open !== true) leftover.atClose();
          return;
        case "press_at":
          focusPressed(m.x, m.y);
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
          if (guard.failed.length > 0) {
            fail(`the plugin frame could not be guarded (${guard.failed.join(", ")}), so the plugin did not start`);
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
        case "locale":
          if (Array.isArray(m.chain) && typeof m.messages === "object" && m.messages !== null) runtime?.receive(data);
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
      const page = guard.parsePage(text);
      const dir = dirOf(pagePath);
      const all = (selector) => Array.from(page.querySelectorAll(selector));
      for (const el of all("meta, base, iframe, object, embed, frame, frameset, fencedframe, portal")) el.remove();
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
      guard.scrub(page);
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
        const url = URL.createObjectURL(new Blob(['"use strict";\n(() => {\n  var __create = Object.create;\n  var __defProp = Object.defineProperty;\n  var __getOwnPropDesc = Object.getOwnPropertyDescriptor;\n  var __getOwnPropNames = Object.getOwnPropertyNames;\n  var __getProtoOf = Object.getPrototypeOf;\n  var __hasOwnProp = Object.prototype.hasOwnProperty;\n  var __commonJS = (cb, mod) => function __require() {\n    try {\n      return mod || (0, cb[__getOwnPropNames(cb)[0]])((mod = { exports: {} }).exports, mod), mod.exports;\n    } catch (e) {\n      throw mod = 0, e;\n    }\n  };\n  var __copyProps = (to, from, except, desc) => {\n    if (from && typeof from === "object" || typeof from === "function") {\n      for (let key of __getOwnPropNames(from))\n        if (!__hasOwnProp.call(to, key) && key !== except)\n          __defProp(to, key, { get: () => from[key], enumerable: !(desc = __getOwnPropDesc(from, key)) || desc.enumerable });\n    }\n    return to;\n  };\n  var __toESM = (mod, isNodeMode, target) => (target = mod != null ? __create(__getProtoOf(mod)) : {}, __copyProps(\n    // If the importer is in node compatibility mode or this is not an ESM\n    // file that has been converted to a CommonJS file using a Babel-\n    // compatible transform (i.e. "__esModule" has not been set), then set\n    // "default" to the CommonJS "module.exports" for node compatibility.\n    isNodeMode || !mod || !mod.__esModule ? __defProp(target, "default", { value: mod, enumerable: true }) : target,\n    mod\n  ));\n\n  // ../../node_modules/.pnpm/moo@0.5.3/node_modules/moo/moo.js\n  var require_moo = __commonJS({\n    "../../node_modules/.pnpm/moo@0.5.3/node_modules/moo/moo.js"(exports, module) {\n      (function(root, factory) {\n        if (typeof define === "function" && define.amd) {\n          define([], factory);\n        } else if (typeof module === "object" && module.exports) {\n          module.exports = factory();\n        } else {\n          root.moo = factory();\n        }\n      })(exports, function() {\n        "use strict";\n        var hasOwnProperty = Object.prototype.hasOwnProperty;\n        var toString = Object.prototype.toString;\n        var hasSticky = typeof new RegExp().sticky === "boolean";\n        function isRegExp(o) {\n          return o && toString.call(o) === "[object RegExp]";\n        }\n        function isObject(o) {\n          return o && typeof o === "object" && !isRegExp(o) && !Array.isArray(o);\n        }\n        function reEscape(s) {\n          return s.replace(/[-\\/\\\\^$*+?.()|[\\]{}]/g, function(x) {\n            if (x === "-") return "\\\\x2d";\n            return "\\\\" + x;\n          });\n        }\n        function reGroups(s) {\n          var re = new RegExp("|" + s);\n          return re.exec("").length - 1;\n        }\n        function reCapture(s) {\n          return "(" + s + ")";\n        }\n        function reUnion(regexps) {\n          if (!regexps.length) return "(?!)";\n          var source = regexps.map(function(s) {\n            return "(?:" + s + ")";\n          }).join("|");\n          return "(?:" + source + ")";\n        }\n        function regexpOrLiteral(obj) {\n          if (typeof obj === "string") {\n            return "(?:" + reEscape(obj) + ")";\n          } else if (isRegExp(obj)) {\n            if (obj.ignoreCase) throw new Error("RegExp /i flag not allowed");\n            if (obj.global) throw new Error("RegExp /g flag is implied");\n            if (obj.sticky) throw new Error("RegExp /y flag is implied");\n            if (obj.multiline) throw new Error("RegExp /m flag is implied");\n            return obj.source;\n          } else {\n            throw new Error("Not a pattern: " + obj);\n          }\n        }\n        function pad(s, length) {\n          if (s.length > length) {\n            return s;\n          }\n          return Array(length - s.length + 1).join(" ") + s;\n        }\n        function lastNLines(string, numLines) {\n          var position = string.length;\n          var lineBreaks = 0;\n          while (true) {\n            var idx = string.lastIndexOf("\\n", position - 1);\n            if (idx === -1) {\n              break;\n            } else {\n              lineBreaks++;\n            }\n            position = idx;\n            if (lineBreaks === numLines) {\n              break;\n            }\n            if (position === 0) {\n              break;\n            }\n          }\n          var startPosition = lineBreaks < numLines ? 0 : position + 1;\n          return string.substring(startPosition).split("\\n");\n        }\n        function objectToRules(object) {\n          var keys = Object.getOwnPropertyNames(object);\n          var result = [];\n          for (var i = 0; i < keys.length; i++) {\n            var key = keys[i];\n            var thing = object[key];\n            var rules = [].concat(thing);\n            if (key === "include") {\n              for (var j = 0; j < rules.length; j++) {\n                result.push({ include: rules[j] });\n              }\n              continue;\n            }\n            var match = [];\n            rules.forEach(function(rule) {\n              if (isObject(rule)) {\n                if (match.length) result.push(ruleOptions(key, match));\n                result.push(ruleOptions(key, rule));\n                match = [];\n              } else {\n                match.push(rule);\n              }\n            });\n            if (match.length) result.push(ruleOptions(key, match));\n          }\n          return result;\n        }\n        function arrayToRules(array) {\n          var result = [];\n          for (var i = 0; i < array.length; i++) {\n            var obj = array[i];\n            if (obj.include) {\n              var include = [].concat(obj.include);\n              for (var j = 0; j < include.length; j++) {\n                result.push({ include: include[j] });\n              }\n              continue;\n            }\n            if (!obj.type) {\n              throw new Error("Rule has no type: " + JSON.stringify(obj));\n            }\n            result.push(ruleOptions(obj.type, obj));\n          }\n          return result;\n        }\n        function ruleOptions(type, obj) {\n          if (!isObject(obj)) {\n            obj = { match: obj };\n          }\n          if (obj.include) {\n            throw new Error("Matching rules cannot also include states");\n          }\n          var options = {\n            defaultType: type,\n            lineBreaks: !!obj.error || !!obj.fallback,\n            pop: false,\n            next: null,\n            push: null,\n            error: false,\n            fallback: false,\n            value: null,\n            type: null,\n            shouldThrow: false\n          };\n          for (var key in obj) {\n            if (hasOwnProperty.call(obj, key)) {\n              options[key] = obj[key];\n            }\n          }\n          if (typeof options.type === "string" && type !== options.type) {\n            throw new Error("Type transform cannot be a string (type \'" + options.type + "\' for token \'" + type + "\')");\n          }\n          var match = options.match;\n          options.match = Array.isArray(match) ? match : match ? [match] : [];\n          options.match.sort(function(a, b) {\n            return isRegExp(a) && isRegExp(b) ? 0 : isRegExp(b) ? -1 : isRegExp(a) ? 1 : b.length - a.length;\n          });\n          return options;\n        }\n        function toRules(spec) {\n          return Array.isArray(spec) ? arrayToRules(spec) : objectToRules(spec);\n        }\n        var defaultErrorRule = ruleOptions("error", { lineBreaks: true, shouldThrow: true });\n        function compileRules(rules, hasStates) {\n          var errorRule = null;\n          var fast = /* @__PURE__ */ Object.create(null);\n          var fastAllowed = true;\n          var unicodeFlag = null;\n          var groups = [];\n          var parts = [];\n          for (var i = 0; i < rules.length; i++) {\n            if (rules[i].fallback) {\n              fastAllowed = false;\n            }\n          }\n          for (var i = 0; i < rules.length; i++) {\n            var options = rules[i];\n            if (options.include) {\n              throw new Error("Inheritance is not allowed in stateless lexers");\n            }\n            if (options.error || options.fallback) {\n              if (errorRule) {\n                if (!options.fallback === !errorRule.fallback) {\n                  throw new Error("Multiple " + (options.fallback ? "fallback" : "error") + " rules not allowed (for token \'" + options.defaultType + "\')");\n                } else {\n                  throw new Error("fallback and error are mutually exclusive (for token \'" + options.defaultType + "\')");\n                }\n              }\n              errorRule = options;\n            }\n            var match = options.match.slice();\n            if (fastAllowed) {\n              while (match.length && typeof match[0] === "string" && match[0].length === 1) {\n                var word = match.shift();\n                fast[word.charCodeAt(0)] = options;\n              }\n            }\n            if (options.pop || options.push || options.next) {\n              if (!hasStates) {\n                throw new Error("State-switching options are not allowed in stateless lexers (for token \'" + options.defaultType + "\')");\n              }\n              if (options.fallback) {\n                throw new Error("State-switching options are not allowed on fallback tokens (for token \'" + options.defaultType + "\')");\n              }\n            }\n            if (match.length === 0) {\n              continue;\n            }\n            fastAllowed = false;\n            groups.push(options);\n            for (var j = 0; j < match.length; j++) {\n              var obj = match[j];\n              if (!isRegExp(obj)) {\n                continue;\n              }\n              if (unicodeFlag === null) {\n                unicodeFlag = obj.unicode;\n              } else if (unicodeFlag !== obj.unicode && options.fallback === false) {\n                throw new Error("If one rule is /u then all must be");\n              }\n            }\n            var pat = reUnion(match.map(regexpOrLiteral));\n            var regexp = new RegExp(pat);\n            if (regexp.test("")) {\n              throw new Error("RegExp matches empty string: " + regexp);\n            }\n            var groupCount = reGroups(pat);\n            if (groupCount > 0) {\n              throw new Error("RegExp has capture groups: " + regexp + "\\nUse (?: \\u2026 ) instead");\n            }\n            if (!options.lineBreaks && regexp.test("\\n")) {\n              throw new Error("Rule should declare lineBreaks: " + regexp);\n            }\n            parts.push(reCapture(pat));\n          }\n          var fallbackRule = errorRule && errorRule.fallback;\n          var flags = hasSticky && !fallbackRule ? "ym" : "gm";\n          var suffix = hasSticky || fallbackRule ? "" : "|";\n          if (unicodeFlag === true) flags += "u";\n          var combined = new RegExp(reUnion(parts) + suffix, flags);\n          return { regexp: combined, groups, fast, error: errorRule || defaultErrorRule };\n        }\n        function compile(rules) {\n          var result = compileRules(toRules(rules));\n          return new Lexer({ start: result }, "start");\n        }\n        function checkStateGroup(g, name, map) {\n          var state = g && (g.push || g.next);\n          if (state && !map[state]) {\n            throw new Error("Missing state \'" + state + "\' (in token \'" + g.defaultType + "\' of state \'" + name + "\')");\n          }\n          if (g && g.pop && +g.pop !== 1) {\n            throw new Error("pop must be 1 (in token \'" + g.defaultType + "\' of state \'" + name + "\')");\n          }\n        }\n        function compileStates(states2, start) {\n          var all = states2.$all ? toRules(states2.$all) : [];\n          delete states2.$all;\n          var keys = Object.getOwnPropertyNames(states2);\n          if (!start) start = keys[0];\n          var ruleMap = /* @__PURE__ */ Object.create(null);\n          for (var i = 0; i < keys.length; i++) {\n            var key = keys[i];\n            ruleMap[key] = toRules(states2[key]).concat(all);\n          }\n          for (var i = 0; i < keys.length; i++) {\n            var key = keys[i];\n            var rules = ruleMap[key];\n            var included = /* @__PURE__ */ Object.create(null);\n            for (var j = 0; j < rules.length; j++) {\n              var rule = rules[j];\n              if (!rule.include) continue;\n              var splice = [j, 1];\n              if (rule.include !== key && !included[rule.include]) {\n                included[rule.include] = true;\n                var newRules = ruleMap[rule.include];\n                if (!newRules) {\n                  throw new Error("Cannot include nonexistent state \'" + rule.include + "\' (in state \'" + key + "\')");\n                }\n                for (var k = 0; k < newRules.length; k++) {\n                  var newRule = newRules[k];\n                  if (rules.indexOf(newRule) !== -1) continue;\n                  splice.push(newRule);\n                }\n              }\n              rules.splice.apply(rules, splice);\n              j--;\n            }\n          }\n          var map = /* @__PURE__ */ Object.create(null);\n          for (var i = 0; i < keys.length; i++) {\n            var key = keys[i];\n            map[key] = compileRules(ruleMap[key], true);\n          }\n          for (var i = 0; i < keys.length; i++) {\n            var name = keys[i];\n            var state = map[name];\n            var groups = state.groups;\n            for (var j = 0; j < groups.length; j++) {\n              checkStateGroup(groups[j], name, map);\n            }\n            var fastKeys = Object.getOwnPropertyNames(state.fast);\n            for (var j = 0; j < fastKeys.length; j++) {\n              checkStateGroup(state.fast[fastKeys[j]], name, map);\n            }\n          }\n          return new Lexer(map, start);\n        }\n        function keywordTransform(map) {\n          var isMap = typeof Map !== "undefined";\n          var reverseMap = isMap ? /* @__PURE__ */ new Map() : /* @__PURE__ */ Object.create(null);\n          var types = Object.getOwnPropertyNames(map);\n          for (var i = 0; i < types.length; i++) {\n            var tokenType = types[i];\n            var item = map[tokenType];\n            var keywordList = Array.isArray(item) ? item : [item];\n            keywordList.forEach(function(keyword) {\n              if (typeof keyword !== "string") {\n                throw new Error("keyword must be string (in keyword \'" + tokenType + "\')");\n              }\n              if (isMap) {\n                reverseMap.set(keyword, tokenType);\n              } else {\n                reverseMap[keyword] = tokenType;\n              }\n            });\n          }\n          return function(k) {\n            return isMap ? reverseMap.get(k) : reverseMap[k];\n          };\n        }\n        var Lexer = function(states2, state) {\n          this.startState = state;\n          this.states = states2;\n          this.buffer = "";\n          this.stack = [];\n          this.reset();\n        };\n        Lexer.prototype.reset = function(data, info) {\n          this.buffer = data || "";\n          this.index = 0;\n          this.line = info ? info.line : 1;\n          this.col = info ? info.col : 1;\n          this.queuedToken = info ? info.queuedToken : null;\n          this.queuedText = info ? info.queuedText : "";\n          this.queuedThrow = info ? info.queuedThrow : null;\n          this.setState(info ? info.state : this.startState);\n          this.stack = info && info.stack ? info.stack.slice() : [];\n          return this;\n        };\n        Lexer.prototype.save = function() {\n          return {\n            line: this.line,\n            col: this.col,\n            state: this.state,\n            stack: this.stack.slice(),\n            queuedToken: this.queuedToken,\n            queuedText: this.queuedText,\n            queuedThrow: this.queuedThrow\n          };\n        };\n        Lexer.prototype.setState = function(state) {\n          if (!state || this.state === state) return;\n          this.state = state;\n          var info = this.states[state];\n          this.groups = info.groups;\n          this.error = info.error;\n          this.re = info.regexp;\n          this.fast = info.fast;\n        };\n        Lexer.prototype.popState = function() {\n          this.setState(this.stack.pop());\n        };\n        Lexer.prototype.pushState = function(state) {\n          this.stack.push(this.state);\n          this.setState(state);\n        };\n        var eat = hasSticky ? function(re, buffer) {\n          return re.exec(buffer);\n        } : function(re, buffer) {\n          var match = re.exec(buffer);\n          if (match[0].length === 0) {\n            return null;\n          }\n          return match;\n        };\n        Lexer.prototype._getGroup = function(match) {\n          var groupCount = this.groups.length;\n          for (var i = 0; i < groupCount; i++) {\n            if (match[i + 1] !== void 0) {\n              return this.groups[i];\n            }\n          }\n          throw new Error("Cannot find token type for matched text");\n        };\n        function tokenToString() {\n          return this.value;\n        }\n        Lexer.prototype.next = function() {\n          var index = this.index;\n          if (this.queuedGroup) {\n            var token = this._token(this.queuedGroup, this.queuedText, index);\n            this.queuedGroup = null;\n            this.queuedText = "";\n            return token;\n          }\n          var buffer = this.buffer;\n          if (index === buffer.length) {\n            return;\n          }\n          var group = this.fast[buffer.charCodeAt(index)];\n          if (group) {\n            return this._token(group, buffer.charAt(index), index);\n          }\n          var re = this.re;\n          re.lastIndex = index;\n          var match = eat(re, buffer);\n          var error = this.error;\n          if (match == null) {\n            return this._token(error, buffer.slice(index, buffer.length), index);\n          }\n          var group = this._getGroup(match);\n          var text = match[0];\n          if (error.fallback && match.index !== index) {\n            this.queuedGroup = group;\n            this.queuedText = text;\n            return this._token(error, buffer.slice(index, match.index), index);\n          }\n          return this._token(group, text, index);\n        };\n        Lexer.prototype._token = function(group, text, offset) {\n          var lineBreaks = 0;\n          if (group.lineBreaks) {\n            var matchNL = /\\n/g;\n            var nl = 1;\n            if (text === "\\n") {\n              lineBreaks = 1;\n            } else {\n              while (matchNL.exec(text)) {\n                lineBreaks++;\n                nl = matchNL.lastIndex;\n              }\n            }\n          }\n          var token = {\n            type: typeof group.type === "function" && group.type(text) || group.defaultType,\n            value: typeof group.value === "function" ? group.value(text) : text,\n            text,\n            toString: tokenToString,\n            offset,\n            lineBreaks,\n            line: this.line,\n            col: this.col\n          };\n          var size = text.length;\n          this.index += size;\n          this.line += lineBreaks;\n          if (lineBreaks !== 0) {\n            this.col = size - nl + 1;\n          } else {\n            this.col += size;\n          }\n          if (group.shouldThrow) {\n            var err = new Error(this.formatError(token, "invalid syntax"));\n            throw err;\n          }\n          if (group.pop) this.popState();\n          else if (group.push) this.pushState(group.push);\n          else if (group.next) this.setState(group.next);\n          return token;\n        };\n        if (typeof Symbol !== "undefined" && Symbol.iterator) {\n          var LexerIterator = function(lexer2) {\n            this.lexer = lexer2;\n          };\n          LexerIterator.prototype.next = function() {\n            var token = this.lexer.next();\n            return { value: token, done: !token };\n          };\n          LexerIterator.prototype[Symbol.iterator] = function() {\n            return this;\n          };\n          Lexer.prototype[Symbol.iterator] = function() {\n            return new LexerIterator(this);\n          };\n        }\n        Lexer.prototype.formatError = function(token, message) {\n          if (token == null) {\n            var text = this.buffer.slice(this.index);\n            var token = {\n              text,\n              offset: this.index,\n              lineBreaks: text.indexOf("\\n") === -1 ? 0 : 1,\n              line: this.line,\n              col: this.col\n            };\n          }\n          var numLinesAround = 2;\n          var firstDisplayedLine = Math.max(token.line - numLinesAround, 1);\n          var lastDisplayedLine = token.line + numLinesAround;\n          var lastLineDigits = String(lastDisplayedLine).length;\n          var displayedLines = lastNLines(\n            this.buffer,\n            this.line - token.line + numLinesAround + 1\n          ).slice(0, 5);\n          var errorLines = [];\n          errorLines.push(message + " at line " + token.line + " col " + token.col + ":");\n          errorLines.push("");\n          for (var i = 0; i < displayedLines.length; i++) {\n            var line = displayedLines[i];\n            var lineNo = firstDisplayedLine + i;\n            errorLines.push(pad(String(lineNo), lastLineDigits) + "  " + line);\n            if (lineNo === token.line) {\n              errorLines.push(pad("", lastLineDigits + token.col + 1) + "^");\n            }\n          }\n          return errorLines.join("\\n");\n        };\n        Lexer.prototype.clone = function() {\n          return new Lexer(this.states, this.state);\n        };\n        Lexer.prototype.has = function(tokenType) {\n          return true;\n        };\n        return {\n          compile,\n          states: compileStates,\n          error: Object.freeze({ error: true }),\n          fallback: Object.freeze({ fallback: true }),\n          keywords: keywordTransform\n        };\n      });\n    }\n  });\n\n  // ../../app/src/api/hewApi.gen.ts\n  var HewErrorCode = {\n    PARSE_ERROR: -32700,\n    METHOD_NOT_FOUND: -32601,\n    INVALID_PARAMS: -32602,\n    REFUSED: -32e3,\n    NOT_PERMITTED: -32001,\n    NO_DOCUMENT: -32002,\n    INTERNAL_FAULT: -32003,\n    NOT_READY: -32004\n  };\n  var HewApiError = class extends Error {\n    code;\n    data;\n    refusal;\n    constructor(error) {\n      super(error.message);\n      this.name = "HewApiError";\n      this.code = error.code;\n      this.data = error.data;\n      this.refusal = error.code === HewErrorCode.REFUSED ? error.data : void 0;\n    }\n  };\n  var HewApiClient = class {\n    constructor(transport) {\n      this.transport = transport;\n    }\n    transport;\n    nextId = 1;\n    async call(method, params) {\n      const request = {\n        jsonrpc: "2.0",\n        id: this.nextId++,\n        method,\n        params\n      };\n      const response = await this.transport.dispatch(request);\n      if (response.error) {\n        throw new HewApiError(response.error);\n      }\n      return response.result;\n    }\n    // A plain request to a model-mutating command is wrapped by the\n    // dispatcher into a one-command transaction (HEW_API.md section 6) and\n    // answered with {results: [<own result>], label} -- unwrap it so\n    // every method resolves with its own declared result type.\n    async mutate(method, params) {\n      const envelope = await this.call(method, params);\n      return envelope.results[0];\n    }\n    array = {\n      path: (params) => this.mutate("hew.array.path", params)\n    };\n    attr = {\n      delete: (params) => this.mutate("hew.attr.delete", params),\n      get: (params) => this.call("hew.attr.get", params),\n      set: (params) => this.mutate("hew.attr.set", params)\n    };\n    clipboard = {\n      readText: (params) => this.call("hew.clipboard.read_text", params),\n      writeText: (params) => this.call("hew.clipboard.write_text", params)\n    };\n    component = {\n      create: (params) => this.mutate("hew.component.create", params),\n      explode: (params) => this.mutate("hew.component.explode", params),\n      flipInstance: (params) => this.mutate("hew.component.flip_instance", params),\n      importDefinition: (params) => this.call("hew.component.import_definition", params),\n      makeUnique: (params) => this.mutate("hew.component.make_unique", params),\n      place: (params) => this.mutate("hew.component.place", params),\n      promote: (params) => this.mutate("hew.component.promote", params),\n      rebase: (params) => this.mutate("hew.component.rebase", params)\n    };\n    compute = {\n      boolean: (params) => this.call("hew.compute.boolean", params),\n      measure: (params) => this.call("hew.compute.measure", params),\n      offset: (params) => this.call("hew.compute.offset", params),\n      outline: (params) => this.call("hew.compute.outline", params),\n      project: (params) => this.call("hew.compute.project", params),\n      shells: (params) => this.call("hew.compute.shells", params),\n      slice: (params) => this.call("hew.compute.slice", params),\n      stretch: (params) => this.call("hew.compute.stretch", params)\n    };\n    context = {\n      enter: (params) => this.mutate("hew.context.enter", params),\n      exit: (params) => this.mutate("hew.context.exit", params)\n    };\n    doc = {\n      attach: (params) => this.call("hew.doc.attach", params),\n      close: (params) => this.call("hew.doc.close", params),\n      export: (params) => this.call("hew.doc.export", params),\n      focus: (params) => this.call("hew.doc.focus", params),\n      health: (params) => this.call("hew.doc.health", params),\n      import: (params) => this.call("hew.doc.import", params),\n      new: (params) => this.call("hew.doc.new", params),\n      open: (params) => this.call("hew.doc.open", params),\n      purgeUnused: (params) => this.mutate("hew.doc.purge_unused", params),\n      revert: (params) => this.call("hew.doc.revert", params),\n      save: (params) => this.call("hew.doc.save", params),\n      transact: (params) => this.call("hew.doc.transact", params)\n    };\n    entity = {\n      delete: (params) => this.mutate("hew.entity.delete", params),\n      flip: (params) => this.mutate("hew.entity.flip", params),\n      lock: (params) => this.mutate("hew.entity.lock", params),\n      move: (params) => this.mutate("hew.entity.move", params),\n      rename: (params) => this.mutate("hew.entity.rename", params),\n      rotate: (params) => this.mutate("hew.entity.rotate", params),\n      scale: (params) => this.mutate("hew.entity.scale", params),\n      setFrame: (params) => this.mutate("hew.entity.set_frame", params),\n      unlock: (params) => this.mutate("hew.entity.unlock", params)\n    };\n    event = {\n      subscribe: (params) => this.call("hew.event.subscribe", params),\n      unsubscribe: (params) => this.call("hew.event.unsubscribe", params)\n    };\n    files = {\n      open: (params) => this.call("hew.files.open", params),\n      saveTarget: (params) => this.call("hew.files.save_target", params),\n      viewPdf: (params) => this.call("hew.files.view_pdf", params),\n      write: (params) => this.call("hew.files.write", params)\n    };\n    geo = {\n      get: (params) => this.call("hew.geo.get", params),\n      set: (params) => this.mutate("hew.geo.set", params)\n    };\n    group = {\n      create: (params) => this.mutate("hew.group.create", params),\n      explode: (params) => this.mutate("hew.group.explode", params),\n      reparent: (params) => this.mutate("hew.group.reparent", params)\n    };\n    guide = {\n      angular: (params) => this.mutate("hew.guide.angular", params),\n      clear: (params) => this.mutate("hew.guide.clear", params),\n      line: (params) => this.mutate("hew.guide.line", params),\n      point: (params) => this.mutate("hew.guide.point", params)\n    };\n    history = {\n      redo: (params) => this.call("hew.history.redo", params),\n      status: (params) => this.call("hew.history.status", params),\n      undo: (params) => this.call("hew.history.undo", params)\n    };\n    i18n = {\n      setLocale: (params) => this.call("hew.i18n.set_locale", params)\n    };\n    library = {\n      describe: (params) => this.call("hew.library.describe", params),\n      insert: (params) => this.mutate("hew.library.insert", params),\n      list: (params) => this.call("hew.library.list", params),\n      remove: (params) => this.call("hew.library.remove", params),\n      save: (params) => this.call("hew.library.save", params),\n      status: (params) => this.call("hew.library.status", params),\n      update: (params) => this.mutate("hew.library.update", params),\n      updateMeta: (params) => this.call("hew.library.update_meta", params)\n    };\n    material = {\n      create: (params) => this.mutate("hew.material.create", params),\n      paint: (params) => this.mutate("hew.material.paint", params),\n      positionTexture: (params) => this.mutate("hew.material.position_texture", params),\n      replace: (params) => this.mutate("hew.material.replace", params),\n      setDefault: (params) => this.mutate("hew.material.set_default", params),\n      setOpacity: (params) => this.mutate("hew.material.set_opacity", params),\n      setPbr: (params) => this.mutate("hew.material.set_pbr", params)\n    };\n    meta = {\n      capabilities: (params) => this.call("hew.meta.capabilities", params),\n      documents: (params) => this.call("hew.meta.documents", params),\n      hello: (params) => this.call("hew.meta.hello", params)\n    };\n    object = {\n      crease: (params) => this.mutate("hew.object.crease", params),\n      smooth: (params) => this.mutate("hew.object.smooth", params)\n    };\n    permissions = {\n      request: (params) => this.call("hew.permissions.request", params)\n    };\n    plugin = {\n      activity: (params) => this.call("hew.plugin.activity", params),\n      console: (params) => this.call("hew.plugin.console", params),\n      dev: (params) => this.call("hew.plugin.dev", params),\n      list: (params) => this.call("hew.plugin.list", params),\n      reload: (params) => this.call("hew.plugin.reload", params)\n    };\n    print = {\n      pdf: (params) => this.call("hew.print.pdf", params)\n    };\n    query = {\n      changesSince: (params) => this.call("hew.query.changes_since", params),\n      context: (params) => this.call("hew.query.context", params),\n      entity: (params) => this.call("hew.query.entity", params),\n      faces: (params) => this.call("hew.query.faces", params),\n      measure: (params) => this.call("hew.query.measure", params),\n      mesh: (params) => this.call("hew.query.mesh", params),\n      occurrences: (params) => this.call("hew.query.occurrences", params),\n      partFrame: (params) => this.call("hew.query.part_frame", params),\n      raycast: (params) => this.call("hew.query.raycast", params),\n      resolve: (params) => this.call("hew.query.resolve", params),\n      scene: (params) => this.call("hew.query.scene", params),\n      signature: (params) => this.call("hew.query.signature", params),\n      topology: (params) => this.call("hew.query.topology", params)\n    };\n    scenes = {\n      add: (params) => this.mutate("hew.scenes.add", params),\n      apply: (params) => this.mutate("hew.scenes.apply", params),\n      describe: (params) => this.mutate("hew.scenes.describe", params),\n      list: (params) => this.call("hew.scenes.list", params),\n      remove: (params) => this.mutate("hew.scenes.remove", params),\n      rename: (params) => this.mutate("hew.scenes.rename", params),\n      reorder: (params) => this.mutate("hew.scenes.reorder", params),\n      update: (params) => this.mutate("hew.scenes.update", params)\n    };\n    selection = {\n      clear: (params) => this.call("hew.selection.clear", params),\n      get: (params) => this.call("hew.selection.get", params),\n      set: (params) => this.call("hew.selection.set", params)\n    };\n    sketch = {\n      copy: (params) => this.mutate("hew.sketch.copy", params),\n      delete: (params) => this.mutate("hew.sketch.delete", params),\n      drawArc: (params) => this.mutate("hew.sketch.draw_arc", params),\n      drawCircle: (params) => this.mutate("hew.sketch.draw_circle", params),\n      drawLine: (params) => this.mutate("hew.sketch.draw_line", params),\n      drawPolygon: (params) => this.mutate("hew.sketch.draw_polygon", params),\n      drawRect: (params) => this.mutate("hew.sketch.draw_rect", params),\n      move: (params) => this.mutate("hew.sketch.move", params),\n      offset: (params) => this.mutate("hew.sketch.offset", params),\n      rotate: (params) => this.mutate("hew.sketch.rotate", params),\n      scale: (params) => this.mutate("hew.sketch.scale", params),\n      units: (params) => this.call("hew.sketch.units", params)\n    };\n    solid = {\n      bake: (params) => this.mutate("hew.solid.bake", params),\n      cap: (params) => this.mutate("hew.solid.cap", params),\n      chamfer: (params) => this.mutate("hew.solid.chamfer", params),\n      deform: (params) => this.mutate("hew.solid.deform", params),\n      deleteFaces: (params) => this.mutate("hew.solid.delete_faces", params),\n      deleteImprint: (params) => this.mutate("hew.solid.delete_imprint", params),\n      extrude: (params) => this.mutate("hew.solid.extrude", params),\n      fillet: (params) => this.mutate("hew.solid.fillet", params),\n      followMe: (params) => this.mutate("hew.solid.follow_me", params),\n      fromFaces: (params) => this.mutate("hew.solid.from_faces", params),\n      imprints: (params) => this.call("hew.solid.imprints", params),\n      intersect: (params) => this.mutate("hew.solid.intersect", params),\n      loft: (params) => this.mutate("hew.solid.loft", params),\n      markSurface: (params) => this.mutate("hew.solid.mark_surface", params),\n      mend: (params) => this.mutate("hew.solid.mend", params),\n      moveImprint: (params) => this.mutate("hew.solid.move_imprint", params),\n      project: (params) => this.mutate("hew.solid.project", params),\n      pushPull: (params) => this.mutate("hew.solid.push_pull", params),\n      rejoin: (params) => this.mutate("hew.solid.rejoin", params),\n      removeBlend: (params) => this.mutate("hew.solid.remove_blend", params),\n      removeDegenerateFaces: (params) => this.mutate("hew.solid.remove_degenerate_faces", params),\n      resizeBlend: (params) => this.mutate("hew.solid.resize_blend", params),\n      revolve: (params) => this.mutate("hew.solid.revolve", params),\n      rotateImprint: (params) => this.mutate("hew.solid.rotate_imprint", params),\n      scaleImprint: (params) => this.mutate("hew.solid.scale_imprint", params),\n      shell: (params) => this.mutate("hew.solid.shell", params),\n      slice: (params) => this.mutate("hew.solid.slice", params),\n      soften: (params) => this.mutate("hew.solid.soften", params),\n      subtract: (params) => this.mutate("hew.solid.subtract", params),\n      thicken: (params) => this.mutate("hew.solid.thicken", params),\n      union: (params) => this.mutate("hew.solid.union", params)\n    };\n    tag = {\n      assign: (params) => this.mutate("hew.tag.assign", params),\n      create: (params) => this.mutate("hew.tag.create", params),\n      delete: (params) => this.mutate("hew.tag.delete", params),\n      rename: (params) => this.mutate("hew.tag.rename", params),\n      setVisible: (params) => this.mutate("hew.tag.set_visible", params)\n    };\n    ui = {\n      ask: (params) => this.call("hew.ui.ask", params),\n      close: (params) => this.call("hew.ui.close", params),\n      open: (params) => this.call("hew.ui.open", params),\n      openUrl: (params) => this.call("hew.ui.open_url", params),\n      sheet: {\n        refresh: (params) => this.call("hew.ui.sheet.refresh", params)\n      },\n      toast: (params) => this.call("hew.ui.toast", params),\n      window: {\n        focus: (params) => this.call("hew.ui.window.focus", params),\n        set: (params) => this.call("hew.ui.window.set", params)\n      }\n    };\n    view = {\n      camera: (params) => this.call("hew.view.camera", params),\n      clearIsolation: (params) => this.call("hew.view.clear_isolation", params),\n      enter: (params) => this.call("hew.view.enter", params),\n      exit: (params) => this.call("hew.view.exit", params),\n      exitAll: (params) => this.call("hew.view.exit_all", params),\n      hidden: (params) => this.call("hew.view.hidden", params),\n      hide: (params) => this.call("hew.view.hide", params),\n      isolate: (params) => this.call("hew.view.isolate", params),\n      lineDrawing: (params) => this.call("hew.view.line_drawing", params),\n      show: (params) => this.call("hew.view.show", params),\n      showAll: (params) => this.call("hew.view.show_all", params),\n      snapshot: (params) => this.call("hew.view.snapshot", params),\n      units: (params) => this.call("hew.view.units", params),\n      zoomExtents: (params) => this.call("hew.view.zoom_extents", params),\n      zoomTo: (params) => this.call("hew.view.zoom_to", params)\n    };\n  };\n\n  // src/protocol.ts\n  var NAME = /^[A-Za-z0-9_.:-]{1,64}$/;\n  var RUNTIME_LIMITS = {\n    /** Characters kept of one console argument. */\n    consoleArgChars: 2e3,\n    /** Console arguments kept per call. */\n    consoleArgs: 16,\n    /** Console calls sent per second; the rest are counted and reported once. */\n    consolePerSecond: 50,\n    /** Characters kept of an error message and of its stack. */\n    errorMessageChars: 2e3,\n    errorStackChars: 8e3,\n    /** Characters kept of a progress label. */\n    progressLabelChars: 200,\n    /** The longest frame or reply the runtime sends, in characters. */\n    frameChars: 1e6,\n    /** A storage key, in UTF-8 bytes; longer keys are refused\n     *  `storage_key_invalid` before anything is sent. */\n    storageKeyBytes: 256,\n    /** A stored value\'s JSON text, in characters; longer values are refused\n     *  `storage_value_too_large`. With a key of at most 256 characters a set\n     *  stays inside the host\'s 1 MiB (1,048,576 characters) per message. */\n    storageValueChars: 1e6,\n    /** Storage requests and file requests open at once; more wait in the\n     *  runtime. */\n    storageOpen: 32,\n    filesOpen: 8,\n    /** The longest package path asked for. */\n    pathChars: 1024,\n    /** Characters kept of a refusal\'s explanation. */\n    refusalExplanationChars: 2e3,\n    /** Calls a window may have in flight at once, and how long one waits:\n     *  by default, and at most. */\n    surfaceCallsOpen: 64,\n    surfaceCallTimeoutMs: 3e4,\n    surfaceCallTimeoutMaxMs: 6e5,\n    /** The longest the realm waits, after `unload`, for its unload\n     *  listeners and the storage writes they made before it says\n     *  `unloaded`; under the host\'s 2 s for an idle unload. */\n    unloadWaitMs: 1500\n  };\n\n  // src/refusal.ts\n  var HewRefusal = class extends Error {\n    explanation;\n    detail;\n    constructor(name, explanation, detail) {\n      super(explanation);\n      if (!/^[a-z][a-z0-9_]{0,63}$/.test(name)) {\n        throw new TypeError(`HewRefusal: "${String(name).slice(0, 80)}" is not a snake_case refusal name`);\n      }\n      this.name = name;\n      this.explanation = String(explanation);\n      this.detail = detail === void 0 ? null : detail;\n    }\n  };\n\n  // src/realmState.ts\n  function createRealmState(report) {\n    let units = { format: "m", precision: 3, locale: "en" };\n    let haveUnits = false;\n    let theme = null;\n    const tokens = /* @__PURE__ */ new Map();\n    const unitsListeners = /* @__PURE__ */ new Set();\n    const themeListeners = /* @__PURE__ */ new Set();\n    const subscribe = (set, fn) => {\n      if (typeof fn !== "function") throw new TypeError("a listener is a function");\n      set.add(fn);\n      return () => {\n        set.delete(fn);\n      };\n    };\n    const tell = (what, set, ...args) => {\n      for (const fn of [...set]) {\n        try {\n          fn(...args);\n        } catch (e) {\n          report(what, e);\n        }\n      }\n    };\n    return {\n      units: () => ({ ...units }),\n      onUnitsChange: (fn) => subscribe(unitsListeners, fn),\n      theme: () => theme,\n      onThemeChange: (fn) => subscribe(themeListeners, fn),\n      receiveUnits(m) {\n        const changed = haveUnits && (m.format !== units.format || m.precision !== units.precision || m.locale !== units.locale);\n        units = { format: m.format, precision: m.precision, locale: m.locale };\n        haveUnits = true;\n        if (changed) tell("a units listener", unitsListeners);\n      },\n      receiveTheme(m) {\n        const first = theme === null;\n        let changed = m.theme !== theme;\n        const given = typeof m.tokens === "object" && m.tokens !== null ? m.tokens : {};\n        for (const key of Object.keys(given)) {\n          if (tokens.get(key) !== given[key]) {\n            tokens.set(key, given[key]);\n            changed = true;\n          }\n        }\n        theme = m.theme;\n        if (changed && !first) tell("a theme listener", themeListeners, m.theme);\n      },\n      complete: () => haveUnits && theme !== null\n    };\n  }\n\n  // ../../app/src/units/numberFormat.ts\n  var cache = /* @__PURE__ */ new Map();\n  function formatNumberIn(locale, value, opts = {}) {\n    const key = `${locale}|${opts.fractionDigits ?? ""}|${opts.maxFractionDigits ?? ""}|${opts.grouping ?? true}`;\n    let nf = cache.get(key);\n    if (nf === void 0) {\n      const init = { useGrouping: opts.grouping ?? true };\n      if (opts.fractionDigits !== void 0) {\n        init.minimumFractionDigits = opts.fractionDigits;\n        init.maximumFractionDigits = opts.fractionDigits;\n      } else if (opts.maxFractionDigits !== void 0) {\n        init.maximumFractionDigits = opts.maxFractionDigits;\n      }\n      nf = new Intl.NumberFormat(locale, init);\n      cache.set(key, nf);\n    }\n    return nf.format(value);\n  }\n\n  // ../../app/src/units/lengthFormat.ts\n  var LENGTH_SYSTEM_OF = {\n    m: "metric",\n    cm: "metric",\n    mm: "metric",\n    arch: "imperial",\n    frac_in: "imperial",\n    dec_in: "imperial"\n  };\n  var METERS_PER_UNIT = {\n    m: 1,\n    cm: 0.01,\n    mm: 1e-3\n  };\n  var METERS_PER_INCH = 0.0254;\n  var METERS_PER_FOOT = 0.3048;\n  var INCHES_PER_FOOT = 12;\n  var UNIT_SUFFIX = {\n    m: "m",\n    cm: "cm",\n    mm: "mm",\n    arch: "",\n    // composite (feet + inches), no single suffix\n    frac_in: \'"\',\n    dec_in: \'"\'\n  };\n  var DECIMAL_PRECISIONS = ["exact", 0, 1, 2, 3, 4, 5, 6];\n  var FRACTION_PRECISIONS = ["exact", "foot", 1, 2, 4, 8, 16, 32, 64];\n  var PRECISION_OPTIONS = {\n    m: DECIMAL_PRECISIONS,\n    cm: DECIMAL_PRECISIONS,\n    mm: DECIMAL_PRECISIONS,\n    dec_in: DECIMAL_PRECISIONS,\n    frac_in: FRACTION_PRECISIONS,\n    arch: FRACTION_PRECISIONS\n  };\n  var DEFAULT_PRECISION = {\n    m: 3,\n    cm: 2,\n    mm: 1,\n    dec_in: 3,\n    frac_in: 16,\n    arch: 16\n  };\n  var ROUND_TRIP_METERS = 1e-6;\n  var EXACT_METRIC_MAX_DECIMALS = 6;\n  var EXACT_INCH_MAX_DECIMALS = 5;\n  var EXACT_MAX_DENOMINATOR = 64;\n  var EXACT_FRACTION_TOLERANCE_IN = 1e-6;\n  function isValidPrecision(format, v) {\n    return PRECISION_OPTIONS[format].includes(v);\n  }\n  function gcd(a, b) {\n    let x = Math.abs(a);\n    let y = Math.abs(b);\n    while (y !== 0) {\n      ;\n      [x, y] = [y, x % y];\n    }\n    return x === 0 ? 1 : x;\n  }\n  function shortestDecimals(value, metersPerUnit, maxDecimals) {\n    for (let d = 0; d < maxDecimals; d++) {\n      const r = Math.round(value * 10 ** d) / 10 ** d;\n      if (Math.abs(r - value) * metersPerUnit <= ROUND_TRIP_METERS) return d;\n    }\n    return maxDecimals;\n  }\n  function ticksToDecimalText(ticks, decimals, locale) {\n    return formatNumberIn(locale, ticks / 10 ** decimals, { maxFractionDigits: decimals, grouping: false });\n  }\n  function exactDenominator(inches) {\n    for (let den = 1; den <= EXACT_MAX_DENOMINATOR; den *= 2) {\n      if (Math.abs(inches * den - Math.round(inches * den)) / den <= EXACT_FRACTION_TOLERANCE_IN) return den;\n    }\n    return null;\n  }\n  function formatLengthWith(meters, format, precision, locale) {\n    const system = LENGTH_SYSTEM_OF[format];\n    const p = precision !== void 0 && isValidPrecision(format, precision) ? precision : DEFAULT_PRECISION[format];\n    if (system === "metric") {\n      const unit = METERS_PER_UNIT[format];\n      const converted = meters / unit;\n      const decimals = p === "exact" ? shortestDecimals(converted, unit, EXACT_METRIC_MAX_DECIMALS) : p;\n      const ticks2 = Math.round(Math.abs(converted) * 10 ** decimals);\n      const rounded = ticks2 / 10 ** decimals;\n      const changed2 = p !== "exact" && Math.abs(rounded * unit - Math.abs(meters)) > ROUND_TRIP_METERS;\n      const sign2 = meters < 0 && ticks2 !== 0 ? "-" : "";\n      return `${changed2 ? "~" : ""}${sign2}${ticksToDecimalText(ticks2, decimals, locale)} ${UNIT_SUFFIX[format]}`;\n    }\n    const absInches = Math.abs(meters) / METERS_PER_INCH;\n    let grid;\n    if (p === "exact") {\n      const den = format === "dec_in" ? null : exactDenominator(absInches);\n      if (den !== null) {\n        grid = { perInch: EXACT_MAX_DENOMINATOR, decimals: null };\n      } else {\n        const decimals = shortestDecimals(absInches, METERS_PER_INCH, EXACT_INCH_MAX_DECIMALS);\n        grid = { perInch: 10 ** decimals, decimals };\n      }\n    } else {\n      grid = format === "dec_in" ? { perInch: 10 ** p, decimals: p } : { perInch: p === "foot" ? 1 : p, decimals: null };\n    }\n    const { perInch } = grid;\n    const ticks = p === "foot" ? Math.round(absInches / INCHES_PER_FOOT) * INCHES_PER_FOOT : Math.round(absInches * perInch);\n    const changed = p !== "exact" && Math.abs(ticks / perInch - absInches) * METERS_PER_INCH > ROUND_TRIP_METERS;\n    const sign = meters < 0 && ticks !== 0 ? "-" : "";\n    const tilde = changed ? "~" : "";\n    const wholeInches = Math.floor(ticks / perInch);\n    const rem = ticks - wholeInches * perInch;\n    const isDec = grid.decimals !== null;\n    let fracText = "";\n    if (rem !== 0) {\n      if (grid.decimals === null) {\n        const g = gcd(rem, perInch);\n        fracText = `${rem / g}/${perInch / g}`;\n      } else {\n        const digits = Math.round(rem * 10 ** grid.decimals / perInch);\n        fracText = String(digits).padStart(grid.decimals, "0").replace(/0+$/, "");\n      }\n    }\n    if (format === "dec_in" || format === "frac_in") {\n      let body;\n      if (isDec) body = formatNumberIn(locale, ticks / perInch, { maxFractionDigits: grid.decimals, grouping: false });\n      else if (fracText === "") body = `${wholeInches}`;\n      else body = wholeInches === 0 ? fracText : `${wholeInches}-${fracText}`;\n      return `${tilde}${sign}${body}"`;\n    }\n    const feet = Math.floor(wholeInches / INCHES_PER_FOOT);\n    const inches = wholeInches - feet * INCHES_PER_FOOT;\n    const feetPart = feet > 0 ? `${feet}\'` : "";\n    if (feet > 0 && inches === 0 && rem === 0) return `${tilde}${sign}${feetPart}`;\n    let inchesPart;\n    if (isDec) {\n      inchesPart = `${formatNumberIn(locale, inches + rem / perInch, { maxFractionDigits: grid.decimals, grouping: false })}"`;\n    } else if (rem === 0) {\n      inchesPart = `${inches}"`;\n    } else if (feet === 0 && inches === 0) {\n      inchesPart = `${fracText}"`;\n    } else {\n      inchesPart = `${inches}-${fracText}"`;\n    }\n    return feet === 0 ? `${tilde}${sign}${inchesPart}` : `${tilde}${sign}${feetPart} ${inchesPart}`;\n  }\n\n  // ../../app/src/units/lengthParse.ts\n  var BARE_NUMBER_RE = /^-?(?:\\d+\\.?\\d*|\\.\\d+)$/;\n  var BARE_FRACTION_RE = /^(-)?(?:(\\d+)(?:\\s+|-))?(\\d+)\\/(\\d+)$/;\n  function pointDecimals(text, locale) {\n    const separator = formatNumberIn(locale, 1.5, { fractionDigits: 1 }).charAt(1);\n    return text.split(separator).join(".").split(",").join(".");\n  }\n  function parseBareNumber(text) {\n    if (BARE_NUMBER_RE.test(text)) {\n      const n = parseFloat(text);\n      return isFinite(n) ? n : null;\n    }\n    const m = BARE_FRACTION_RE.exec(text);\n    if (m === null) return null;\n    const den = parseFloat(m[4]);\n    if (den === 0) return null;\n    const value = (m[2] !== void 0 ? parseFloat(m[2]) : 0) + parseFloat(m[3]) / den;\n    return m[1] !== void 0 ? -value : value;\n  }\n  var EXPLICIT_SUFFIX_METERS = {\n    km: 1e3,\n    cm: 0.01,\n    mm: 1e-3,\n    m: 1,\n    ft: METERS_PER_FOOT,\n    in: METERS_PER_INCH\n  };\n  var EXPLICIT_SUFFIX_RE = /^(-?(?:\\d+\\.?\\d*|\\.\\d+))\\s*(km|cm|mm|m|ft|in)$/i;\n  var FEET_INCHES_RE = /^(?:(\\d+\\.?\\d*|\\.\\d+)\\s*\'\\s*)?(?:(?:(\\d+\\.?\\d*|\\.\\d+)(?:(?:\\s+|-)(\\d+)\\/(\\d+))?|(\\d+)\\/(\\d+))\\s*"?)?\\s*$/;\n  function parseFeetInchesToMeters(input) {\n    let trimmed = input.trim();\n    let sign = 1;\n    if (trimmed.startsWith("-")) {\n      sign = -1;\n      trimmed = trimmed.slice(1).trimStart();\n    }\n    const m = FEET_INCHES_RE.exec(trimmed);\n    if (m === null) return null;\n    const [, feetStr, inchStr, fracNumA, fracDenA, fracNumB, fracDenB] = m;\n    const fracNumStr = fracNumA ?? fracNumB;\n    const fracDenStr = fracDenA ?? fracDenB;\n    if (feetStr === void 0 && inchStr === void 0 && fracNumStr === void 0) return null;\n    const feet = feetStr !== void 0 ? parseFloat(feetStr) : 0;\n    let inches = inchStr !== void 0 ? parseFloat(inchStr) : 0;\n    if (fracNumStr !== void 0 && fracDenStr !== void 0) {\n      const den = parseFloat(fracDenStr);\n      if (den === 0) return null;\n      inches += parseFloat(fracNumStr) / den;\n    }\n    const totalInches = feet * INCHES_PER_FOOT + inches;\n    return sign * totalInches * METERS_PER_INCH;\n  }\n  function stripApproxPrefix(input) {\n    const t = input.trim();\n    return t.startsWith("~") ? t.slice(1).trimStart() : t;\n  }\n  function parseLengthWith(text, format, locale) {\n    const meters = readLength(text, format, locale);\n    return meters === null || isFinite(meters) ? meters : null;\n  }\n  function readLength(text, format, locale) {\n    const trimmed = stripApproxPrefix(pointDecimals(text, locale));\n    if (trimmed === "") return null;\n    const suffixMatch = EXPLICIT_SUFFIX_RE.exec(trimmed);\n    if (suffixMatch !== null) {\n      const n = parseFloat(suffixMatch[1]);\n      if (!isFinite(n)) return null;\n      return n * EXPLICIT_SUFFIX_METERS[suffixMatch[2].toLowerCase()];\n    }\n    if (trimmed.includes("\'") || trimmed.includes(\'"\')) {\n      return parseFeetInchesToMeters(trimmed);\n    }\n    if (format === "m" || format === "cm" || format === "mm") {\n      const n = parseBareNumber(trimmed);\n      if (n === null) return null;\n      return n * METERS_PER_UNIT[format];\n    }\n    if (/^-?(?:\\d+\\.?\\d*|\\.\\d+)$/.test(trimmed)) {\n      const n = parseFloat(trimmed);\n      return n * METERS_PER_INCH;\n    }\n    return parseFeetInchesToMeters(trimmed);\n  }\n\n  // ../../app/src/units/measureFormat.ts\n  function areaVolumeDecimals(format, precision) {\n    const p = precision !== void 0 && isValidPrecision(format, precision) ? precision : DEFAULT_PRECISION[format];\n    if (typeof p === "number" && (LENGTH_SYSTEM_OF[format] === "metric" || format === "dec_in")) return p;\n    return 2;\n  }\n  var ROUND_TRIP_AREA_VOLUME = 1e-6;\n  function pickAreaVolumeUnit(locale, small, smallPerLarge, decimals, smallLabel, largeLabel) {\n    const rounded = Math.round(small * 10 ** decimals) / 10 ** decimals;\n    const useLarge = rounded >= smallPerLarge;\n    const n = useLarge ? small / smallPerLarge : small;\n    const shown = Math.round(n * 10 ** decimals) / 10 ** decimals;\n    const mark = Math.abs(shown - n) > ROUND_TRIP_AREA_VOLUME ? "~" : "";\n    return `${mark}${formatNumberIn(locale, n, { maxFractionDigits: decimals, grouping: false })} ${useLarge ? largeLabel : smallLabel}`;\n  }\n  function formatAreaWith(m2, format, precision, locale) {\n    if (!Number.isFinite(m2)) return "\\u2014";\n    const decimals = areaVolumeDecimals(format, precision);\n    if (LENGTH_SYSTEM_OF[format] === "metric") {\n      return pickAreaVolumeUnit(locale, m2 * 1e4, 1e4, decimals, "cm\\xB2", "m\\xB2");\n    }\n    return pickAreaVolumeUnit(locale, m2 / (METERS_PER_INCH * METERS_PER_INCH), INCHES_PER_FOOT ** 2, decimals, "in\\xB2", "ft\\xB2");\n  }\n  function formatVolumeWith(m3, format, precision, locale) {\n    if (!Number.isFinite(m3)) return "\\u2014";\n    const decimals = areaVolumeDecimals(format, precision);\n    if (LENGTH_SYSTEM_OF[format] === "metric") {\n      return pickAreaVolumeUnit(locale, m3 * 1e6, 1e6, decimals, "cm\\xB3", "m\\xB3");\n    }\n    return pickAreaVolumeUnit(locale, m3 / METERS_PER_INCH ** 3, INCHES_PER_FOOT ** 3, decimals, "in\\xB3", "ft\\xB3");\n  }\n\n  // ../../app/src/units/unitsApi.ts\n  var NEUTRAL_LOCALE = "en";\n  var FORMATTERS = { length: formatLengthWith, area: formatAreaWith, volume: formatVolumeWith };\n  function formatUnits(value, state, options = {}) {\n    const { kind, precision, plain } = options;\n    const format = kind === "area" || kind === "volume" ? FORMATTERS[kind] : FORMATTERS.length;\n    const asked = precision !== void 0 && isValidPrecision(state.format, precision) ? precision : state.precision;\n    const text = format(value, state.format, asked, plain === true ? NEUTRAL_LOCALE : state.locale);\n    return plain === true && text.startsWith("~") ? text.slice(1) : text;\n  }\n  function parseUnits(text, state) {\n    const meters = parseLengthWith(text, state.format, state.locale);\n    return meters !== null && Number.isFinite(meters) ? meters : null;\n  }\n\n  // src/units.ts\n  function createUnits(realm) {\n    return {\n      format: (meters, options) => formatUnits(meters, realm.units(), options ?? {}),\n      parse: (text) => parseUnits(String(text), realm.units()),\n      state: () => realm.units(),\n      onChange: (fn) => realm.onUnitsChange(fn)\n    };\n  }\n\n  // src/surfaces.ts\n  var cut = (text, max) => text.length > max ? text.slice(0, max - 1) + "\\u2026" : text;\n  function createSurfaceHub() {\n    const handlers = /* @__PURE__ */ new Map();\n    const pages = /* @__PURE__ */ new Map();\n    const transfers = /* @__PURE__ */ new WeakMap();\n    const close = (page) => {\n      page.closed = true;\n      pages.delete(page.surface);\n      for (const controller of page.calls.values()) controller.abort();\n      page.calls.clear();\n      page.port.onmessage = null;\n      page.port.close();\n    };\n    const answer = (page, message, transfer = []) => {\n      page.port.postMessage(message, transfer);\n    };\n    const refuse = (page, id, name, message, detail = null) => {\n      answer(page, { t: "reply", id, ok: false, error: { name, message: cut(message, RUNTIME_LIMITS.refusalExplanationChars), detail } });\n    };\n    const messageOf = (e) => {\n      try {\n        return e instanceof Error ? e.message : String(e);\n      } catch {\n        return "a value that could not be read";\n      }\n    };\n    const fail = (page, id, e) => {\n      if (e instanceof HewRefusal) {\n        try {\n          refuse(page, id, e.name, e.explanation, e.detail);\n          return;\n        } catch (uncloneable) {\n          e = uncloneable;\n        }\n      }\n      refuse(page, id, "handler_failed", messageOf(e));\n    };\n    const finish = (page, id, controller, then) => {\n      if (page.closed || page.calls.get(id) !== controller) return;\n      page.calls.delete(id);\n      then();\n    };\n    const onCall = (page, data) => {\n      if (typeof data !== "object" || data === null) return;\n      const m = data;\n      const id = m.id;\n      if (typeof id !== "number") return;\n      if (m.t === "cancel") {\n        const controller2 = page.calls.get(id);\n        page.calls.delete(id);\n        controller2?.abort();\n        return;\n      }\n      if (m.t !== "call" || !Number.isSafeInteger(id) || typeof m.name !== "string" || !NAME.test(m.name) || page.calls.has(id)) {\n        refuse(page, id, "invalid_call", "The call was not understood.");\n        return;\n      }\n      if (page.calls.size >= RUNTIME_LIMITS.surfaceCallsOpen) {\n        refuse(page, id, "too_many_calls", `A window may have at most ${RUNTIME_LIMITS.surfaceCallsOpen} calls at once.`);\n        return;\n      }\n      const handler = handlers.get(m.name);\n      if (handler === void 0) {\n        refuse(page, id, "no_handler", `The plugin has no handler "${m.name}".`);\n        return;\n      }\n      const controller = new AbortController();\n      page.calls.set(id, controller);\n      let result;\n      try {\n        result = handler(m.params, { window: page.window, surface: page.surface, signal: controller.signal });\n      } catch (e) {\n        finish(page, id, controller, () => fail(page, id, e));\n        return;\n      }\n      Promise.resolve(result).then(\n        (value) => finish(page, id, controller, () => {\n          const marked = typeof value === "object" && value !== null ? transfers.get(value) : void 0;\n          if (marked !== void 0) transfers.delete(value);\n          try {\n            answer(page, { t: "reply", id, ok: true, value }, marked ?? []);\n          } catch (e) {\n            refuse(page, id, "handler_failed", messageOf(e));\n          }\n        }),\n        (e) => finish(page, id, controller, () => fail(page, id, e))\n      );\n    };\n    const checkName = (name) => {\n      if (typeof name !== "string" || !NAME.test(name)) throw new TypeError(\'a name is 1 to 64 of letters, digits, "_", ".", ":" and "-"\');\n    };\n    return {\n      api: {\n        handle(name, fn) {\n          checkName(name);\n          if (typeof fn !== "function") throw new TypeError("a handler is a function");\n          handlers.set(name, fn);\n        },\n        post(window, event, data, transfer) {\n          checkName(event);\n          let page;\n          for (const p of pages.values()) if (p.window === window) page = p;\n          if (page === void 0) return false;\n          answer(page, { t: "event", name: event, data }, transfer ?? []);\n          return true;\n        },\n        transfer(value, buffers) {\n          if (typeof value === "object" && value !== null) transfers.set(value, [...buffers]);\n          return value;\n        },\n        list: () => [...pages.values()].map((p) => ({ window: p.window, surface: p.surface }))\n      },\n      open(window, surface, port2) {\n        for (const old of [...pages.values()]) if (old.window === window) close(old);\n        const page = { window, surface, port: port2, calls: /* @__PURE__ */ new Map(), closed: false };\n        pages.set(surface, page);\n        port2.onmessage = (e) => onCall(page, e.data);\n        port2.start();\n      },\n      gone(surface) {\n        const page = pages.get(surface);\n        if (page !== void 0) close(page);\n      },\n      closeAll() {\n        for (const page of [...pages.values()]) close(page);\n      }\n    };\n  }\n\n  // ../../node_modules/.pnpm/@messageformat+parser@5.2.0/node_modules/@messageformat/parser/esm/lexer.js\n  var import_moo = __toESM(require_moo(), 1);\n  var states = {\n    body: {\n      doubleapos: { match: "\'\'", value: () => "\'" },\n      quoted: {\n        lineBreaks: true,\n        match: /\'[{}#](?:[^\']|\'\')*\'(?!\')/u,\n        value: (src) => src.slice(1, -1).replace(/\'\'/g, "\'")\n      },\n      argument: {\n        lineBreaks: true,\n        match: /\\{\\s*[^\\p{Pat_Syn}\\p{Pat_WS}]+\\s*/u,\n        push: "arg",\n        value: (src) => src.substring(1).trim()\n      },\n      octothorpe: "#",\n      end: { match: "}", pop: 1 },\n      content: { lineBreaks: true, match: /[^][^{}#\']*/u }\n    },\n    arg: {\n      select: {\n        lineBreaks: true,\n        match: /,\\s*(?:plural|select|selectordinal)\\s*,\\s*/u,\n        next: "select",\n        value: (src) => src.split(",")[1].trim()\n      },\n      "func-args": {\n        lineBreaks: true,\n        match: /,\\s*[^\\p{Pat_Syn}\\p{Pat_WS}]+\\s*,/u,\n        next: "body",\n        value: (src) => src.split(",")[1].trim()\n      },\n      "func-simple": {\n        lineBreaks: true,\n        match: /,\\s*[^\\p{Pat_Syn}\\p{Pat_WS}]+\\s*/u,\n        value: (src) => src.substring(1).trim()\n      },\n      end: { match: "}", pop: 1 }\n    },\n    select: {\n      offset: {\n        lineBreaks: true,\n        match: /\\s*offset\\s*:\\s*\\d+\\s*/u,\n        value: (src) => src.split(":")[1].trim()\n      },\n      case: {\n        lineBreaks: true,\n        match: /\\s*(?:=\\d+|[^\\p{Pat_Syn}\\p{Pat_WS}]+)\\s*\\{/u,\n        push: "body",\n        value: (src) => src.substring(0, src.indexOf("{")).trim()\n      },\n      end: { match: /\\s*\\}/u, pop: 1 }\n    }\n  };\n  var lexer = import_moo.default.states(states);\n\n  // ../../node_modules/.pnpm/@messageformat+parser@5.2.0/node_modules/@messageformat/parser/esm/parser.js\n  var getContext = (lt) => ({\n    offset: lt.offset,\n    line: lt.line,\n    col: lt.col,\n    text: lt.text,\n    lineBreaks: lt.lineBreaks\n  });\n  var isSelectType = (type) => type === "plural" || type === "select" || type === "selectordinal";\n  function strictArgStyleParam(lt, param) {\n    let value = "";\n    let text = "";\n    for (const p of param) {\n      const pText = p.ctx.text;\n      text += pText;\n      switch (p.type) {\n        case "content":\n          value += p.value;\n          break;\n        case "argument":\n        case "function":\n        case "octothorpe":\n          value += pText;\n          break;\n        default:\n          throw new ParseError(lt, `Unsupported part in strict mode function arg style: ${pText}`);\n      }\n    }\n    const c = {\n      type: "content",\n      value: value.trim(),\n      ctx: Object.assign({}, param[0].ctx, { text })\n    };\n    return [c];\n  }\n  var strictArgTypes = [\n    "number",\n    "date",\n    "time",\n    "spellout",\n    "ordinal",\n    "duration"\n  ];\n  var defaultPluralKeys = ["zero", "one", "two", "few", "many", "other"];\n  var ParseError = class extends Error {\n    /** @internal */\n    constructor(lt, msg) {\n      super(lexer.formatError(lt, msg));\n    }\n  };\n  var Parser = class {\n    lexer;\n    strict;\n    cardinalKeys;\n    ordinalKeys;\n    strictPluralKeys;\n    constructor(src, opt) {\n      this.lexer = lexer.reset(src);\n      this.cardinalKeys = opt?.cardinal ?? defaultPluralKeys;\n      this.ordinalKeys = opt?.ordinal ?? defaultPluralKeys;\n      this.strict = opt?.strict ?? false;\n      this.strictPluralKeys = opt?.strictPluralKeys ?? true;\n    }\n    parse() {\n      return this.parseBody(false, true);\n    }\n    checkSelectKey(lt, type, key) {\n      if (key[0] === "=") {\n        if (type === "select") {\n          throw new ParseError(lt, `The case ${key} is not valid with select`);\n        }\n      } else if (type !== "select") {\n        const keys = type === "plural" ? this.cardinalKeys : this.ordinalKeys;\n        if (this.strictPluralKeys && keys.length > 0 && !keys.includes(key)) {\n          const msg = `The ${type} case ${key} is not valid in this locale`;\n          throw new ParseError(lt, msg);\n        }\n      }\n    }\n    parseSelect({ value: arg }, inPlural, ctx, type) {\n      const sel = { type, arg, cases: [], ctx };\n      if (type === "plural" || type === "selectordinal")\n        inPlural = true;\n      else if (this.strict)\n        inPlural = false;\n      for (const lt of this.lexer) {\n        switch (lt.type) {\n          case "offset":\n            if (type === "select") {\n              throw new ParseError(lt, "Unexpected plural offset for select");\n            }\n            if (sel.cases.length > 0) {\n              throw new ParseError(lt, "Plural offset must be set before cases");\n            }\n            sel.pluralOffset = Number(lt.value);\n            ctx.text += lt.text;\n            ctx.lineBreaks += lt.lineBreaks;\n            break;\n          case "case": {\n            this.checkSelectKey(lt, type, lt.value);\n            sel.cases.push({\n              key: lt.value,\n              tokens: this.parseBody(inPlural),\n              ctx: getContext(lt)\n            });\n            break;\n          }\n          case "end":\n            return sel;\n          /* istanbul ignore next: never happens */\n          default:\n            throw new ParseError(lt, `Unexpected lexer token: ${lt.type}`);\n        }\n      }\n      throw new ParseError(null, "Unexpected message end");\n    }\n    parseArgToken(lt, inPlural) {\n      const ctx = getContext(lt);\n      const argType = this.lexer.next();\n      if (!argType)\n        throw new ParseError(null, "Unexpected message end");\n      ctx.text += argType.text;\n      ctx.lineBreaks += argType.lineBreaks;\n      if (this.strict && (argType.type === "func-simple" || argType.type === "func-args") && !strictArgTypes.includes(argType.value)) {\n        const msg = `Invalid strict mode function arg type: ${argType.value}`;\n        throw new ParseError(lt, msg);\n      }\n      switch (argType.type) {\n        case "end":\n          return { type: "argument", arg: lt.value, ctx };\n        case "func-simple": {\n          const end = this.lexer.next();\n          if (!end)\n            throw new ParseError(null, "Unexpected message end");\n          if (end.type !== "end") {\n            throw new ParseError(end, `Unexpected lexer token: ${end.type}`);\n          }\n          ctx.text += end.text;\n          if (isSelectType(argType.value.toLowerCase())) {\n            throw new ParseError(argType, `Invalid type identifier: ${argType.value}`);\n          }\n          return {\n            type: "function",\n            arg: lt.value,\n            key: argType.value,\n            ctx\n          };\n        }\n        case "func-args": {\n          if (isSelectType(argType.value.toLowerCase())) {\n            const msg = `Invalid type identifier: ${argType.value}`;\n            throw new ParseError(argType, msg);\n          }\n          let param = this.parseBody(this.strict ? false : inPlural);\n          if (this.strict && param.length > 0) {\n            param = strictArgStyleParam(lt, param);\n          }\n          return {\n            type: "function",\n            arg: lt.value,\n            key: argType.value,\n            param,\n            ctx\n          };\n        }\n        case "select":\n          if (isSelectType(argType.value)) {\n            return this.parseSelect(lt, inPlural, ctx, argType.value);\n          } else {\n            throw new ParseError(argType, `Unexpected select type ${argType.value}`);\n          }\n        /* istanbul ignore next: never happens */\n        default:\n          throw new ParseError(argType, `Unexpected lexer token: ${argType.type}`);\n      }\n    }\n    parseBody(inPlural, atRoot) {\n      const tokens = [];\n      let content = null;\n      for (const lt of this.lexer) {\n        if (lt.type === "argument") {\n          if (content)\n            content = null;\n          tokens.push(this.parseArgToken(lt, inPlural));\n        } else if (lt.type === "octothorpe" && inPlural) {\n          if (content)\n            content = null;\n          tokens.push({ type: "octothorpe", ctx: getContext(lt) });\n        } else if (lt.type === "end" && !atRoot) {\n          return tokens;\n        } else {\n          let value = lt.value;\n          if (!inPlural && lt.type === "quoted" && value[0] === "#") {\n            if (value.includes("{")) {\n              const errMsg = `Unsupported escape pattern: ${value}`;\n              throw new ParseError(lt, errMsg);\n            }\n            value = lt.text;\n          }\n          if (content) {\n            content.value += value;\n            content.ctx.text += lt.text;\n            content.ctx.lineBreaks += lt.lineBreaks;\n          } else {\n            content = { type: "content", value, ctx: getContext(lt) };\n            tokens.push(content);\n          }\n        }\n      }\n      if (atRoot)\n        return tokens;\n      throw new ParseError(null, "Unexpected message end");\n    }\n  };\n  function parse(src, options = {}) {\n    const parser = new Parser(src, options);\n    return parser.parse();\n  }\n\n  // ../../node_modules/.pnpm/@messageformat+date-skeleton@1.1.0/node_modules/@messageformat/date-skeleton/lib/options.js\n  var DateFormatError = class extends Error {\n    /** @internal */\n    constructor(msg, token, type) {\n      super(msg);\n      this.token = token;\n      this.type = type || "error";\n    }\n  };\n  var alpha = (width) => width < 4 ? "short" : width === 4 ? "long" : "narrow";\n  var numeric = (width) => width % 2 === 0 ? "2-digit" : "numeric";\n  function yearOptions(token, onError) {\n    switch (token.char) {\n      case "y":\n        return { year: numeric(token.width) };\n      case "r":\n        return { calendar: "gregory", year: "numeric" };\n      case "u":\n      case "U":\n      case "Y":\n      default:\n        onError(`${token.desc} is not supported; falling back to year:numeric`, DateFormatError.WARNING);\n        return { year: "numeric" };\n    }\n  }\n  function monthStyle(token, onError) {\n    switch (token.width) {\n      case 1:\n        return "numeric";\n      case 2:\n        return "2-digit";\n      case 3:\n        return "short";\n      case 4:\n        return "long";\n      case 5:\n        return "narrow";\n      default:\n        onError(`${token.desc} is not supported with width ${token.width}`);\n        return void 0;\n    }\n  }\n  function dayStyle(token, onError) {\n    const { char, desc, width } = token;\n    if (char === "d") {\n      return numeric(width);\n    } else {\n      onError(`${desc} is not supported`);\n      return void 0;\n    }\n  }\n  function weekdayStyle(token, onError) {\n    const { char, desc, width } = token;\n    if ((char === "c" || char === "e") && width < 3) {\n      const msg = `Numeric value is not supported for ${desc}; falling back to weekday:short`;\n      onError(msg, DateFormatError.WARNING);\n    }\n    return alpha(width);\n  }\n  function hourOptions(token) {\n    const hour = numeric(token.width);\n    let hourCycle;\n    switch (token.char) {\n      case "h":\n        hourCycle = "h12";\n        break;\n      case "H":\n        hourCycle = "h23";\n        break;\n      case "k":\n        hourCycle = "h24";\n        break;\n      case "K":\n        hourCycle = "h11";\n        break;\n    }\n    return hourCycle ? { hour, hourCycle } : { hour };\n  }\n  function timeZoneNameStyle(token, onError) {\n    const { char, desc, width } = token;\n    switch (char) {\n      case "v":\n      case "z":\n        return width === 4 ? "long" : "short";\n      case "V":\n        if (width === 4)\n          return "long";\n        onError(`${desc} is not supported with width ${width}`);\n        return void 0;\n      case "X":\n        onError(`${desc} is not supported`);\n        return void 0;\n    }\n    return "short";\n  }\n  function compileOptions(token, onError) {\n    switch (token.field) {\n      case "era":\n        return { era: alpha(token.width) };\n      case "year":\n        return yearOptions(token, onError);\n      case "month":\n        return { month: monthStyle(token, onError) };\n      case "day":\n        return { day: dayStyle(token, onError) };\n      case "weekday":\n        return { weekday: weekdayStyle(token, onError) };\n      case "period":\n        return void 0;\n      case "hour":\n        return hourOptions(token);\n      case "min":\n        return { minute: numeric(token.width) };\n      case "sec":\n        return { second: numeric(token.width) };\n      case "tz":\n        return { timeZoneName: timeZoneNameStyle(token, onError) };\n      case "quarter":\n      case "week":\n      case "sec-frac":\n      case "ms":\n        onError(`${token.desc} is not supported`);\n    }\n    return void 0;\n  }\n  function getDateFormatOptions(tokens, timeZone, onError = (error) => {\n    throw error;\n  }) {\n    const options = {\n      timeZone\n    };\n    const fields2 = [];\n    for (const token of tokens) {\n      const { error, field, str } = token;\n      if (error) {\n        const dte = new DateFormatError(error.message, token);\n        dte.stack = error.stack;\n        onError(dte);\n      }\n      if (str) {\n        const msg = `Ignoring string part: ${str}`;\n        onError(new DateFormatError(msg, token, DateFormatError.WARNING));\n      }\n      if (field) {\n        if (fields2.indexOf(field) === -1)\n          fields2.push(field);\n        else\n          onError(new DateFormatError(`Duplicate ${field} token`, token));\n      }\n      const opt = compileOptions(token, (msg, isWarning) => onError(new DateFormatError(msg, token, isWarning)));\n      if (opt)\n        Object.assign(options, opt);\n    }\n    return options;\n  }\n\n  // ../../node_modules/.pnpm/@messageformat+date-skeleton@1.1.0/node_modules/@messageformat/date-skeleton/lib/tokens.js\n  var fields = {\n    G: { field: "era", desc: "Era" },\n    y: { field: "year", desc: "Year" },\n    Y: { field: "year", desc: \'Year of "Week of Year"\' },\n    u: { field: "year", desc: "Extended year" },\n    U: { field: "year", desc: "Cyclic year name" },\n    r: { field: "year", desc: "Related Gregorian year" },\n    Q: { field: "quarter", desc: "Quarter" },\n    q: { field: "quarter", desc: "Stand-alone quarter" },\n    M: { field: "month", desc: "Month in year" },\n    L: { field: "month", desc: "Stand-alone month in year" },\n    w: { field: "week", desc: "Week of year" },\n    W: { field: "week", desc: "Week of month" },\n    d: { field: "day", desc: "Day in month" },\n    D: { field: "day", desc: "Day of year" },\n    F: { field: "day", desc: "Day of week in month" },\n    g: { field: "day", desc: "Modified julian day" },\n    E: { field: "weekday", desc: "Day of week" },\n    e: { field: "weekday", desc: "Local day of week" },\n    c: { field: "weekday", desc: "Stand-alone local day of week" },\n    a: { field: "period", desc: "AM/PM marker" },\n    b: { field: "period", desc: "AM/PM/noon/midnight marker" },\n    B: { field: "period", desc: "Flexible day period" },\n    h: { field: "hour", desc: "Hour in AM/PM (1~12)" },\n    H: { field: "hour", desc: "Hour in day (0~23)" },\n    k: { field: "hour", desc: "Hour in day (1~24)" },\n    K: { field: "hour", desc: "Hour in AM/PM (0~11)" },\n    j: { field: "hour", desc: "Hour in preferred cycle" },\n    J: { field: "hour", desc: "Hour in preferred cycle without marker" },\n    C: { field: "hour", desc: "Hour in preferred cycle with flexible marker" },\n    m: { field: "min", desc: "Minute in hour" },\n    s: { field: "sec", desc: "Second in minute" },\n    S: { field: "sec-frac", desc: "Fractional second" },\n    A: { field: "ms", desc: "Milliseconds in day" },\n    z: { field: "tz", desc: "Time Zone: specific non-location" },\n    Z: { field: "tz", desc: "Time Zone" },\n    O: { field: "tz", desc: "Time Zone: localized" },\n    v: { field: "tz", desc: "Time Zone: generic non-location" },\n    V: { field: "tz", desc: "Time Zone: ID" },\n    X: { field: "tz", desc: "Time Zone: ISO8601 with Z" },\n    x: { field: "tz", desc: "Time Zone: ISO8601" }\n  };\n  var isLetter = (char) => char >= "A" && char <= "Z" || char >= "a" && char <= "z";\n  function readFieldToken(src, pos) {\n    const char = src[pos];\n    let width = 1;\n    while (src[++pos] === char)\n      ++width;\n    const field = fields[char];\n    if (!field) {\n      const msg = `The letter ${char} is not a valid field identifier`;\n      return { char, error: new Error(msg), width };\n    }\n    return { char, field: field.field, desc: field.desc, width };\n  }\n  function readQuotedToken(src, pos) {\n    let str = src[++pos];\n    let width = 2;\n    if (str === "\'")\n      return { char: "\'", str, width };\n    while (true) {\n      const next = src[++pos];\n      ++width;\n      if (next === void 0) {\n        const msg = `Unterminated quoted literal in pattern: ${str || src}`;\n        return { char: "\'", error: new Error(msg), str, width };\n      } else if (next === "\'") {\n        if (src[++pos] !== "\'")\n          return { char: "\'", str, width };\n        else\n          ++width;\n      }\n      str += next;\n    }\n  }\n  function readToken(src, pos) {\n    const char = src[pos];\n    if (!char)\n      return null;\n    if (isLetter(char))\n      return readFieldToken(src, pos);\n    if (char === "\'")\n      return readQuotedToken(src, pos);\n    let str = char;\n    let width = 1;\n    while (true) {\n      const next = src[++pos];\n      if (!next || isLetter(next) || next === "\'")\n        return { char, str, width };\n      str += next;\n      width += 1;\n    }\n  }\n  function parseDateTokens(src) {\n    const tokens = [];\n    let pos = 0;\n    while (true) {\n      const token = readToken(src, pos);\n      if (!token)\n        return tokens;\n      tokens.push(token);\n      pos += token.width;\n    }\n  }\n\n  // ../../node_modules/.pnpm/@lingui+message-utils@6.13.0/node_modules/@lingui/message-utils/dist/compileMessage.mjs\n  function processTokens(tokens, mapText) {\n    if (!tokens.filter((token) => token.type !== "content").length) {\n      return tokens.map((token) => mapText(token.value));\n    }\n    return tokens.map((token) => {\n      if (token.type === "content") {\n        return mapText(token.value);\n      } else if (token.type === "octothorpe") {\n        return "#";\n      } else if (token.type === "argument") {\n        return [token.arg];\n      } else if (token.type === "function") {\n        const _param = token?.param?.[0];\n        if (token.key === "date" && _param) {\n          const opts = compileDateExpression(_param.value.trim(), (e) => {\n            throw new Error(`Unable to compile date expression: ${e.message}`);\n          });\n          return [token.arg, token.key, opts];\n        }\n        if (_param) {\n          return [token.arg, token.key, _param.value.trim()];\n        } else {\n          return [token.arg, token.key];\n        }\n      }\n      const offset = token.pluralOffset;\n      const formatProps = {};\n      token.cases.forEach(({ key, tokens: tokens2 }) => {\n        const prop = key[0] === "=" ? key.slice(1) : key;\n        formatProps[prop] = processTokens(tokens2, mapText);\n      });\n      return [\n        token.arg,\n        token.type,\n        {\n          offset,\n          ...formatProps\n        }\n      ];\n    });\n  }\n  function compileDateExpression(format, onError) {\n    if (/^::/.test(format)) {\n      const tokens = parseDateTokens(format.substring(2));\n      return getDateFormatOptions(tokens, void 0, onError);\n    }\n    return format;\n  }\n  function compileMessageOrThrow(message, mapText = (v) => v) {\n    return processTokens(parse(message), mapText);\n  }\n\n  // ../../node_modules/.pnpm/@lingui+core@6.13.0_@babel+core@7.29.21_supports-color@8.1.1_/node_modules/@lingui/core/dist/index.mjs\n  var isString = (s) => typeof s === "string";\n  var isFunction = (f) => typeof f === "function";\n  var cache2 = /* @__PURE__ */ new Map();\n  var defaultLocale = "en";\n  function normalizeLocales(locales) {\n    const out = Array.isArray(locales) ? locales : [locales];\n    return [...out, defaultLocale];\n  }\n  function date(locales, value, format) {\n    const _locales = normalizeLocales(locales);\n    if (!format) {\n      format = "default";\n    }\n    let o;\n    if (typeof format === "string") {\n      o = {\n        day: "numeric",\n        month: "short",\n        year: "numeric"\n      };\n      switch (format) {\n        case "full":\n          o.weekday = "long";\n        case "long":\n          o.month = "long";\n          break;\n        case "short":\n          o.month = "numeric";\n          break;\n      }\n    } else {\n      o = format;\n    }\n    const formatter = getMemoized(\n      () => cacheKey("date", _locales, format),\n      () => new Intl.DateTimeFormat(_locales, o)\n    );\n    return formatter.format(isString(value) ? new Date(value) : value);\n  }\n  function time(locales, value, format) {\n    let o;\n    if (!format) {\n      format = "default";\n    }\n    if (typeof format === "string") {\n      o = {\n        second: "numeric",\n        minute: "numeric",\n        hour: "numeric"\n      };\n      switch (format) {\n        case "full":\n        case "long":\n          o.timeZoneName = "short";\n          break;\n        case "short":\n          delete o.second;\n      }\n    } else {\n      o = format;\n    }\n    return date(locales, value, o);\n  }\n  function number(locales, value, format) {\n    const _locales = normalizeLocales(locales);\n    const formatter = getMemoized(\n      () => cacheKey("number", _locales, format),\n      () => new Intl.NumberFormat(_locales, format)\n    );\n    return formatter.format(value);\n  }\n  function plural(locales, ordinal, value, { offset = 0, ...rules }) {\n    const _locales = normalizeLocales(locales);\n    const plurals = ordinal ? getMemoized(\n      () => cacheKey("plural-ordinal", _locales),\n      () => new Intl.PluralRules(_locales, { type: "ordinal" })\n    ) : getMemoized(\n      () => cacheKey("plural-cardinal", _locales),\n      () => new Intl.PluralRules(_locales, { type: "cardinal" })\n    );\n    return rules[value] ?? rules[plurals.select(value - offset)] ?? rules.other;\n  }\n  function getMemoized(getKey, construct) {\n    const key = getKey();\n    let formatter = cache2.get(key);\n    if (!formatter) {\n      formatter = construct();\n      cache2.set(key, formatter);\n    }\n    return formatter;\n  }\n  function cacheKey(type, locales, options) {\n    const localeKey = locales.join("-");\n    return `${type}-${localeKey}-${JSON.stringify(options)}`;\n  }\n  var ESCAPE_SEQUENCE_REGEX = /\\\\u[a-fA-F0-9]{4}|\\\\x[a-fA-F0-9]{2}/;\n  var decodeEscapeSequences = (str) => {\n    return str.replace(\n      // Same pattern but with capturing groups for extracting values during replacement\n      /\\\\u([a-fA-F0-9]{4})|\\\\x([a-fA-F0-9]{2})/g,\n      (_, unicode, hex) => {\n        if (unicode) {\n          const codePoint = parseInt(unicode, 16);\n          return String.fromCharCode(codePoint);\n        } else {\n          const codePoint = parseInt(hex, 16);\n          return String.fromCharCode(codePoint);\n        }\n      }\n    );\n  };\n  var OCTOTHORPE_PH = "%__lingui_octothorpe__%";\n  var decodeMessageText = (text) => ESCAPE_SEQUENCE_REGEX.test(text) ? decodeEscapeSequences(text) : text;\n  var BUILT_IN_FORMATTERS = [\n    "plural",\n    "selectordinal",\n    "select",\n    "number",\n    "date",\n    "time"\n  ];\n  var getDefaultFormats = (locale, passedLocales, formats = {}) => {\n    const locales = passedLocales || locale;\n    const style = (format) => {\n      if (typeof format === "object") return format;\n      return formats[format];\n    };\n    const replaceOctothorpe = (value, message) => {\n      const numberFormat = Object.keys(formats).length ? style("number") : void 0;\n      const valueStr = number(locales, value, numberFormat);\n      return message.replace(new RegExp(OCTOTHORPE_PH, "g"), valueStr);\n    };\n    return {\n      plural: (value, cases) => {\n        const { offset = 0 } = cases;\n        const message = plural(locales, false, value, cases);\n        return replaceOctothorpe(value - offset, message);\n      },\n      selectordinal: (value, cases) => {\n        const { offset = 0 } = cases;\n        const message = plural(locales, true, value, cases);\n        return replaceOctothorpe(value - offset, message);\n      },\n      select: selectFormatter,\n      number: (value, format) => number(\n        locales,\n        value,\n        style(format) || { style: format }\n      ),\n      date: (value, format) => date(locales, value, style(format) || format),\n      time: (value, format) => time(locales, value, style(format) || format)\n    };\n  };\n  var getOwnProperty = (object, key) => object && Object.prototype.hasOwnProperty.call(object, key) ? object[key] : void 0;\n  var selectFormatter = (value, rules) => (\n    // Own-property check so a runtime value like "constructor" or "toString"\n    // falls back to the `other` branch instead of resolving to a member\n    // inherited from Object.prototype.\n    (Object.prototype.hasOwnProperty.call(rules, value) ? rules[value] : void 0) ?? rules.other\n  );\n  function interpolate(translation, locale, locales, customFormatters = {}) {\n    return (values = {}, formats, variables) => {\n      const formatters = getDefaultFormats(locale, locales, formats);\n      const getValue = (name) => {\n        const variable = getOwnProperty(variables, name);\n        return getOwnProperty(values, name) ?? (isFunction(variable) ? variable() : variable);\n      };\n      const formatMessage = (tokens, replaceOctothorpe = false) => {\n        if (!Array.isArray(tokens)) {\n          return isString(tokens) ? decodeMessageText(tokens) : tokens;\n        }\n        return tokens.reduce((message, token) => {\n          if (token === "#" && replaceOctothorpe) {\n            return message + OCTOTHORPE_PH;\n          }\n          if (isString(token)) {\n            return message + decodeMessageText(token);\n          }\n          const [name, type, format] = token;\n          let interpolatedFormat = {};\n          if (type === "plural" || type === "selectordinal" || type === "select") {\n            Object.entries(format).forEach(\n              ([key, value2]) => {\n                interpolatedFormat[key] = formatMessage(\n                  value2,\n                  type === "plural" || type === "selectordinal"\n                );\n              }\n            );\n          } else {\n            interpolatedFormat = format;\n          }\n          let value;\n          const builtInFormatter = type && getOwnProperty(\n            formatters,\n            type\n          );\n          const customFormatter = type && getOwnProperty(customFormatters, type);\n          if (!type) {\n            value = getValue(name);\n          } else if (builtInFormatter) {\n            value = builtInFormatter(getValue(name), interpolatedFormat);\n          } else if (customFormatter) {\n            value = customFormatter(getValue(name), {\n              locale,\n              locales,\n              param: format\n            });\n          } else {\n            if (false) {\n              console.warn(\n                `Lingui: Unknown formatter "${type}" used in "{${name}, ${type}}". The value is rendered without formatting. Register custom formatters with \\`i18n.setFormatters()\\`.`\n              );\n            }\n            value = getValue(name);\n          }\n          if (value == null) {\n            return message;\n          }\n          return message + value;\n        }, "");\n      };\n      const result = formatMessage(translation);\n      if (isString(result)) return result;\n      return result ? String(result) : "";\n    };\n  }\n  var EventEmitter = class {\n    _events = {};\n    on(event, listener) {\n      this._events[event] ??= /* @__PURE__ */ new Set();\n      this._events[event].add(listener);\n      return () => this.removeListener(event, listener);\n    }\n    removeListener(event, listener) {\n      const listeners = this._events[event];\n      listeners?.delete(listener);\n      if (listeners?.size === 0) {\n        delete this._events[event];\n      }\n    }\n    emit(event, ...args) {\n      const listeners = this._events[event];\n      if (!listeners) return;\n      for (const listener of [...listeners]) {\n        listener.apply(this, args);\n      }\n    }\n  };\n  var I18n = class extends EventEmitter {\n    _locale = "";\n    _locales;\n    _messages = /* @__PURE__ */ Object.create(null);\n    _variables = {};\n    _formatters = {};\n    _missing;\n    _messageCompiler;\n    _changeCount = 0;\n    constructor(params) {\n      super();\n      if (false) {\n        this.setMessagesCompiler(compileMessage);\n      }\n      if (params.missing != null) this._missing = params.missing;\n      if (params.messages != null) this.load(params.messages);\n      if (params.variables != null) this._variables = { ...params.variables };\n      if (params.formatters != null) {\n        assertNoReservedFormatters(params.formatters);\n        this._formatters = { ...params.formatters };\n      }\n      if (typeof params.locale === "string" || params.locales) {\n        this.activate(params.locale ?? defaultLocale, params.locales);\n      }\n    }\n    get locale() {\n      return this._locale;\n    }\n    get locales() {\n      return this._locales;\n    }\n    get messages() {\n      return this._messages[this._locale] ?? {};\n    }\n    get variables() {\n      return this._variables;\n    }\n    /**\n     * Number of "change" events emitted, so a late subscriber can tell it missed one even when the locale is unchanged.\n     */\n    get changeCount() {\n      return this._changeCount;\n    }\n    emit(event, ...args) {\n      if (event === "change") this._changeCount++;\n      super.emit(event, ...args);\n    }\n    setVariable(name, value) {\n      if (value === void 0) {\n        delete this._variables[name];\n      } else {\n        this._variables[name] = value;\n      }\n      this.emit("change");\n      return this;\n    }\n    setVariables(variables) {\n      this._variables = {\n        ...isFunction(variables) ? variables(this._variables) : variables\n      };\n      this.emit("change");\n      return this;\n    }\n    get formatters() {\n      return this._formatters;\n    }\n    setFormatter(name, formatter) {\n      if (formatter === void 0) {\n        delete this._formatters[name];\n      } else {\n        assertNoReservedFormatters({ [name]: formatter });\n        this._formatters[name] = formatter;\n      }\n      this.emit("change");\n      return this;\n    }\n    setFormatters(formatters) {\n      const next = isFunction(formatters) ? formatters(this._formatters) : formatters;\n      assertNoReservedFormatters(next);\n      this._formatters = { ...next };\n      this.emit("change");\n      return this;\n    }\n    /**\n     * Registers a `MessageCompiler` to enable the use of uncompiled catalogs at runtime.\n     *\n     * In production builds, the `MessageCompiler` is typically excluded to reduce bundle size.\n     * By default, message catalogs should be precompiled during the build process. However,\n     * if you need to compile catalogs at runtime, you can use this method to set a message compiler.\n     *\n     * Example usage:\n     *\n     * ```ts\n     * import { compileMessage } from "@lingui/message-utils/compileMessage";\n     *\n     * i18n.setMessagesCompiler(compileMessage);\n     * ```\n     */\n    setMessagesCompiler(compiler) {\n      this._messageCompiler = compiler;\n      return this;\n    }\n    _load(locale, messages) {\n      const maybeMessages = Object.prototype.hasOwnProperty.call(\n        this._messages,\n        locale\n      ) ? this._messages[locale] : void 0;\n      if (!maybeMessages) {\n        this._messages[locale] = messages;\n      } else {\n        Object.assign(maybeMessages, messages);\n      }\n    }\n    load(localeOrMessages, messages) {\n      if (typeof localeOrMessages == "string" && typeof messages === "object") {\n        this._load(localeOrMessages, messages);\n      } else {\n        Object.entries(localeOrMessages).forEach(\n          ([locale, messages2]) => this._load(locale, messages2)\n        );\n      }\n      this.emit("change");\n    }\n    /**\n     * @param options {@link LoadAndActivateOptions}\n     */\n    loadAndActivate({ locale, locales, messages }) {\n      this._locale = locale;\n      this._locales = locales || void 0;\n      this._messages[this._locale] = messages;\n      this.emit("change");\n    }\n    activate(locale, locales) {\n      if (false) {\n        if (!this._messages[locale]) {\n          console.warn(`Messages for locale "${locale}" not loaded.`);\n        }\n      }\n      this._locale = locale;\n      this._locales = locales;\n      this.emit("change");\n    }\n    _(id, values, options) {\n      if (!this.locale) {\n        throw new Error(\n          "Lingui: Attempted to call a translation function without setting a locale.\\nMake sure to call `i18n.activate(locale)` before using Lingui functions.\\nThis issue may also occur due to a race condition in your initialization logic."\n        );\n      }\n      let message = options?.message;\n      if (id && !isString(id)) {\n        values = id.values || values;\n        message = id.message;\n        id = id.id;\n      }\n      if (!id) {\n        id = "";\n      }\n      const messages = this.messages;\n      const messageForId = Object.prototype.hasOwnProperty.call(messages, id) ? messages[id] : void 0;\n      const messageMissing = messageForId === void 0;\n      const missing = this._missing;\n      if (missing && messageMissing) {\n        return isFunction(missing) ? missing(this._locale, id) : missing;\n      }\n      if (messageMissing) {\n        this.emit("missing", { id, locale: this._locale });\n      }\n      let translation = messageForId || message || id;\n      if (isString(translation)) {\n        if (this._messageCompiler) {\n          translation = this._messageCompiler(translation);\n        } else {\n          console.warn(`Uncompiled message detected! Message:\n\n> ${translation}\n\nThat means you use raw catalog or your catalog doesn\'t have a translation for the message and fallback was used.\nICU features such as interpolation and plurals will not work properly for that message.\n\nPlease compile your catalog first.\n`);\n        }\n      }\n      if (isString(translation) && ESCAPE_SEQUENCE_REGEX.test(translation))\n        return decodeEscapeSequences(translation);\n      if (isString(translation)) return translation;\n      return interpolate(\n        translation,\n        this._locale,\n        this._locales,\n        this._formatters\n      )(values, options?.formats, this._variables);\n    }\n    /**\n     * Alias for {@see I18n._}\n     */\n    t = this._.bind(this);\n    /**\n     * @deprecated Use `Intl.DateTimeFormat` directly. This helper will be removed.\n     */\n    date(value, format) {\n      return date(this._locales || this._locale, value, format);\n    }\n    /**\n     * @deprecated Use `Intl.NumberFormat` directly. This helper will be removed.\n     */\n    number(value, format) {\n      return number(this._locales || this._locale, value, format);\n    }\n  };\n  function assertNoReservedFormatters(formatters) {\n    const reserved = Object.keys(formatters).filter(\n      (name) => BUILT_IN_FORMATTERS.includes(name)\n    );\n    if (reserved.length) {\n      throw new Error(\n        `Lingui: Formatter names ${reserved.map((name) => `"${name}"`).join(", ")} are reserved for built-in ICU formatters.`\n      );\n    }\n  }\n  function setupI18n(params = {}) {\n    return new I18n(params);\n  }\n  var i18n = setupI18n();\n\n  // src/i18n.ts\n  var MAX_TAGS = 4;\n  var MAX_TAG_CHARS = 35;\n  var MAX_MESSAGES = 5e3;\n  var MAX_MERGED_MESSAGES = MAX_TAGS * MAX_MESSAGES;\n  var MAX_KEY_CHARS = 128;\n  var MAX_MESSAGE_CHARS = 4e3;\n  function charCount(text, max) {\n    if (text.length <= max) return text.length;\n    if (text.length > max * 2) return max + 1;\n    let n = 0;\n    for (const _ of text) if (++n > max) break;\n    return n;\n  }\n  function intlTag(chain) {\n    for (const tag of chain) {\n      try {\n        Intl.getCanonicalLocales(tag);\n        new Intl.NumberFormat(tag);\n        return tag;\n      } catch {\n      }\n    }\n    return "en";\n  }\n  function createI18n(env) {\n    const i18n2 = setupI18n({});\n    i18n2.setMessagesCompiler(compileMessageOrThrow);\n    let chain = [];\n    let messages = /* @__PURE__ */ Object.create(null);\n    const listeners = /* @__PURE__ */ new Set();\n    const t = (key, vars) => {\n      if (typeof key !== "string") return "";\n      try {\n        if (chain.length === 0 || !Object.prototype.hasOwnProperty.call(messages, key)) return key;\n        const message = messages[key];\n        if (message === "") return "";\n        const values = typeof vars === "object" && vars !== null ? vars : void 0;\n        const out = i18n2._(key, values);\n        return typeof out === "string" ? out : key;\n      } catch {\n        return key;\n      }\n    };\n    const api = {\n      get locale() {\n        return chain[0] ?? null;\n      },\n      get chain() {\n        return [...chain];\n      },\n      t,\n      setLocale(tag) {\n        if (tag !== null && typeof tag !== "string") return Promise.reject(new TypeError("a language tag is a string, or null"));\n        return env.setLocale(tag).then(() => void 0);\n      },\n      onChange(fn) {\n        if (typeof fn !== "function") throw new TypeError("a listener is a function");\n        listeners.add(fn);\n        return () => {\n          listeners.delete(fn);\n        };\n      }\n    };\n    return {\n      api,\n      receive(message) {\n        const tags = message.chain;\n        const given = message.messages;\n        if (!Array.isArray(tags) || typeof given !== "object" || given === null) return;\n        const nextChain = [];\n        for (const tag of tags) {\n          if (typeof tag !== "string" || tag.length === 0 || tag.length > MAX_TAG_CHARS || nextChain.length >= MAX_TAGS) return;\n          nextChain.push(tag);\n        }\n        const next = /* @__PURE__ */ Object.create(null);\n        let count = 0;\n        for (const key of Object.keys(given)) {\n          if (count >= MAX_MERGED_MESSAGES) break;\n          const value = given[key];\n          if (typeof value !== "string" || key.length === 0 || charCount(key, MAX_KEY_CHARS) > MAX_KEY_CHARS || charCount(value, MAX_MESSAGE_CHARS) > MAX_MESSAGE_CHARS) continue;\n          next[key] = value;\n          count++;\n        }\n        chain = nextChain;\n        messages = next;\n        try {\n          const tag = intlTag(chain);\n          i18n2.loadAndActivate({ locale: tag, messages: next });\n        } catch (e) {\n          env.report("the language could not be set; hew.i18n.t answers keys", e);\n          chain = [];\n        }\n        for (const fn of [...listeners]) {\n          try {\n            fn();\n          } catch (e) {\n            env.report("a language listener", e);\n          }\n        }\n      }\n    };\n  }\n\n  // src/core.ts\n  var cut2 = (text, max) => text.length > max ? text.slice(0, max - 1) + "\\u2026" : text;\n  function consoleText(value) {\n    if (typeof value === "string") return cut2(value, RUNTIME_LIMITS.consoleArgChars);\n    if (value instanceof Error) return cut2(`${value.name}: ${value.message}`, RUNTIME_LIMITS.consoleArgChars);\n    try {\n      const json = JSON.stringify(value);\n      if (typeof json === "string") return cut2(json, RUNTIME_LIMITS.consoleArgChars);\n    } catch {\n    }\n    try {\n      return cut2(String(value), RUNTIME_LIMITS.consoleArgChars);\n    } catch {\n      return "[unprintable]";\n    }\n  }\n  var STORAGE_TEXT = {\n    storage_quota: "This plugin\'s storage is full.",\n    storage_key_invalid: "A storage key must be text of 1 to 256 bytes.",\n    storage_value_invalid: "A stored value must be well-formed text: no lone surrogate.",\n    storage_value_too_large: `A stored value must be at most ${RUNTIME_LIMITS.storageValueChars} characters of JSON.`,\n    storage_unavailable: "This plugin\'s storage cannot be reached.",\n    document_changed: "The document changed before this call reached Hew, so nothing was read or written. Try again for the document open now."\n  };\n  function wellFormed(text) {\n    for (let i = 0; i < text.length; i++) {\n      const c = text.charCodeAt(i);\n      if (c < 55296 || c > 57343) continue;\n      if (c > 56319 || i + 1 >= text.length || (text.charCodeAt(i + 1) & 64512) !== 56320) return false;\n      i++;\n    }\n    return true;\n  }\n  function utf8Bytes(text, max) {\n    let n = 0;\n    for (let i = 0; i < text.length && n <= max; i++) {\n      const c = text.charCodeAt(i);\n      if (c < 128) n += 1;\n      else if (c < 2048) n += 2;\n      else if (c >= 55296 && c <= 56319 && i + 1 < text.length && (text.charCodeAt(i + 1) & 64512) === 56320) {\n        n += 4;\n        i++;\n      } else n += 3;\n    }\n    return n;\n  }\n  function limiter(limit) {\n    let running = 0;\n    const queue = [];\n    const next = () => {\n      if (running >= limit) return;\n      const go = queue.shift();\n      if (go === void 0) return;\n      running++;\n      go();\n    };\n    return (task) => new Promise((resolve, reject) => {\n      queue.push(() => {\n        task().then(resolve, reject).finally(() => {\n          running--;\n          next();\n        });\n      });\n      next();\n    });\n  }\n  function createRuntime(env) {\n    let info = null;\n    let markReady = () => {\n    };\n    const ready = new Promise((resolve) => {\n      markReady = resolve;\n    });\n    let outbox = [];\n    const post = (message, transfer) => {\n      if (transfer === void 0) env.post(message);\n      else env.post(message, transfer);\n    };\n    const send = (message, transfer) => {\n      if (outbox !== null) outbox.push({ message, transfer });\n      else post(message, transfer);\n    };\n    let consoleWindow = 0;\n    let consoleCount = 0;\n    let consoleDropped = 0;\n    const mirror = (level, args) => {\n      const now = env.now();\n      if (now - consoleWindow >= 1e3) {\n        if (consoleDropped > 0) {\n          send({ t: "console", level: "warn", args: [`${consoleDropped} console messages were dropped`], at: now });\n        }\n        consoleWindow = now;\n        consoleCount = 0;\n        consoleDropped = 0;\n      }\n      if (consoleCount >= RUNTIME_LIMITS.consolePerSecond) {\n        consoleDropped++;\n        return false;\n      }\n      consoleCount++;\n      send({ t: "console", level, args: args.slice(0, RUNTIME_LIMITS.consoleArgs).map(consoleText), at: now });\n      return true;\n    };\n    const reportError = (message, stack) => {\n      const out = { t: "error", message: cut2(message, RUNTIME_LIMITS.errorMessageChars) };\n      if (typeof stack === "string" && stack !== "") out.stack = cut2(stack, RUNTIME_LIMITS.errorStackChars);\n      send(out);\n    };\n    const realmState = createRealmState((what, e) => mirror("error", [`${what} threw`, e]));\n    const surfaces = createSurfaceHub();\n    const markReadyWhenComplete = () => {\n      if (info !== null && realmState.complete()) markReady();\n    };\n    const pendingBus = /* @__PURE__ */ new Map();\n    let lastGeneration;\n    const noteGeneration = (value) => {\n      if (typeof value === "object" && value !== null) {\n        const g = value.generation;\n        if (typeof g === "number" && Number.isSafeInteger(g)) lastGeneration = g;\n      }\n    };\n    const openForwards = /* @__PURE__ */ new Map();\n    let lastEntered;\n    const activeForward = () => {\n      if (openForwards.size === 0) return void 0;\n      if (openForwards.size === 1) return openForwards.keys().next().value;\n      return lastEntered !== void 0 && openForwards.has(lastEntered) ? lastEntered : void 0;\n    };\n    const dispatch = (request, bytes) => {\n      const frame = JSON.stringify(request);\n      if (frame.length > RUNTIME_LIMITS.frameChars) {\n        return Promise.reject(new RangeError(`the request to ${request.method} is too large to send`));\n      }\n      return new Promise((resolve, reject) => {\n        pendingBus.set(request.id, { resolve, reject });\n        const forward = activeForward();\n        const named = forward === void 0 ? {} : { forward };\n        if (bytes === void 0) send({ t: "bus", ...named, frame });\n        else send({ t: "bus_bytes", ...named, frame, bytes }, [bytes]);\n      });\n    };\n    const api = new HewApiClient({ dispatch: (request) => dispatch(request) });\n    let directId = 0;\n    const call = async (method, params) => {\n      const response = await dispatch({ jsonrpc: "2.0", id: `h${++directId}`, method, params });\n      if (response.error) throw new HewApiError(response.error);\n      return response.result;\n    };\n    const i18n2 = createI18n({\n      setLocale: (tag) => call("hew.i18n.set_locale", { locale: tag }),\n      report: (what, e) => mirror("error", [`${what} threw`, e])\n    });\n    surfaces.api.handle("hew.i18n.set_locale", (params) => {\n      const tag = params?.locale;\n      if (tag !== null && typeof tag !== "string") throw new HewRefusal("invalid_params", "A language tag is a string, or null.");\n      return i18n2.api.setLocale(tag ?? null);\n    });\n    const wrapped = async (method, params, bytes) => {\n      const response = await dispatch({ jsonrpc: "2.0", id: `h${++directId}`, method, params }, bytes);\n      if (response.error === void 0) return response.result;\n      const data = response.error.data;\n      if (typeof data?.refusal !== "string") throw new HewApiError(response.error);\n      throw new HewRefusal(data.refusal, typeof data.explanation === "string" ? data.explanation : response.error.message, data.detail);\n    };\n    const encode = (text) => new TextEncoder().encode(text).buffer;\n    const fileData = (data) => {\n      if (typeof data === "string") return encode(data);\n      if (Object.prototype.toString.call(data) === "[object ArrayBuffer]") return data;\n      if (ArrayBuffer.isView(data)) return new Uint8Array(new Uint8Array(data.buffer, data.byteOffset, data.byteLength)).buffer;\n      throw new TypeError("file data is an ArrayBuffer, a view of one, or text");\n    };\n    const files = {\n      saveTarget: async (opts) => await wrapped("hew.files.save_target", opts),\n      write: async (token, data) => await wrapped("hew.files.write", { token }, fileData(data)),\n      open: async (opts) => await wrapped("hew.files.open", opts),\n      viewPdf: async (opts) => await wrapped("hew.files.view_pdf", { name: opts.name }, fileData(opts.bytes))\n    };\n    const clipboard = {\n      readText: async () => (await wrapped("hew.clipboard.read_text", {})).text,\n      writeText: async (text) => {\n        if (typeof text !== "string") throw new TypeError("clipboard text is a string");\n        await wrapped("hew.clipboard.write_text", {}, encode(text));\n      }\n    };\n    const onBusBytesReply = (frame, buffers) => {\n      let parsed;\n      try {\n        parsed = JSON.parse(frame);\n      } catch {\n        return;\n      }\n      if (typeof parsed.id !== "string" && typeof parsed.id !== "number") return;\n      const waiter = pendingBus.get(parsed.id);\n      if (waiter === void 0) return;\n      pendingBus.delete(parsed.id);\n      const result = {\n        ...parsed.result,\n        files: (parsed.result?.files ?? []).map(({ name, format_id, buffer }) => ({ name, format_id, bytes: buffers[buffer] }))\n      };\n      waiter.resolve({ ...parsed, result });\n    };\n    const eventListeners = /* @__PURE__ */ new Map();\n    const deniedEvents = /* @__PURE__ */ new Set();\n    const subscribeEvent = (name) => {\n      api.event.subscribe({ events: [name] }).then((result) => {\n        const denied = result?.denied;\n        if (Array.isArray(denied) && denied.includes(name) && eventListeners.has(name)) deniedEvents.add(name);\n        else deniedEvents.delete(name);\n      }).catch((e) => mirror("warn", [`could not subscribe to ${name}`, e]));\n    };\n    const onBusFrame = (frame) => {\n      let parsed;\n      try {\n        parsed = JSON.parse(frame);\n      } catch {\n        return;\n      }\n      if (typeof parsed !== "object" || parsed === null) return;\n      const msg = parsed;\n      if (typeof msg.id === "string" || typeof msg.id === "number") {\n        const waiter = pendingBus.get(msg.id);\n        if (waiter === void 0) return;\n        pendingBus.delete(msg.id);\n        noteGeneration(msg.result);\n        waiter.resolve(parsed);\n        return;\n      }\n      if (typeof msg.method === "string" && msg.method.startsWith("hew.event.")) {\n        const name = msg.method.slice("hew.event.".length);\n        if (name === "document_changed") noteGeneration(msg.params);\n        for (const fn of [...eventListeners.get(name) ?? []]) {\n          try {\n            fn(msg.params);\n          } catch (e) {\n            mirror("error", [`a listener for ${name} threw`, e]);\n          }\n        }\n      }\n    };\n    let documentEpoch;\n    let helloEpoch;\n    const readEpoch = (value) => typeof value === "number" && Number.isSafeInteger(value) && value >= 0 ? value : void 0;\n    let nextRequest = 0;\n    const pendingStorage = /* @__PURE__ */ new Map();\n    const storageSlot = limiter(RUNTIME_LIMITS.storageOpen);\n    let storageOpen = 0;\n    let storageIdle = [];\n    const storageSettled = () => {\n      if (--storageOpen > 0) return;\n      const waiting = storageIdle;\n      storageIdle = [];\n      for (const fn of waiting) fn();\n    };\n    const storage = (scope2, op, key, value) => {\n      storageOpen++;\n      const epochAtCall = documentEpoch;\n      const request = storageSlot(\n        () => new Promise((resolve) => {\n          const id = ++nextRequest;\n          pendingStorage.set(id, { resolve });\n          const msg = { t: "storage", id, op, scope: scope2 };\n          if (key !== void 0) msg.key = key;\n          if (value !== void 0) msg.value = value;\n          const epoch = epochAtCall ?? helloEpoch;\n          if (scope2 === "document" && epoch !== void 0) msg.epoch = epoch;\n          send(msg);\n        })\n      );\n      void request.finally(storageSettled);\n      return request;\n    };\n    const storageFailed = (reply) => {\n      if (reply.ok) return null;\n      const name = /^[a-z][a-z0-9_]{0,63}$/.test(reply.error) ? reply.error : "storage_unavailable";\n      return new HewRefusal(name, STORAGE_TEXT[name] ?? STORAGE_TEXT.storage_unavailable);\n    };\n    const checkKey = (key) => {\n      if (typeof key !== "string" || key === "") throw new TypeError("a storage key is a non-empty string");\n      if (!wellFormed(key) || utf8Bytes(key, RUNTIME_LIMITS.storageKeyBytes) > RUNTIME_LIMITS.storageKeyBytes) {\n        throw new HewRefusal("storage_key_invalid", STORAGE_TEXT.storage_key_invalid);\n      }\n      return key;\n    };\n    const storageListeners = { plugin: /* @__PURE__ */ new Set(), document: /* @__PURE__ */ new Set() };\n    const documentListeners = [];\n    function area(scope2) {\n      return {\n        async get(key) {\n          const reply = await storage(scope2, "get", checkKey(key));\n          const failed = storageFailed(reply);\n          if (failed !== null) throw failed;\n          const value = reply.ok ? reply.value : null;\n          return typeof value === "string" ? JSON.parse(value) : void 0;\n        },\n        async set(key, value) {\n          const k = checkKey(key);\n          const text = JSON.stringify(value);\n          if (typeof text !== "string") throw new TypeError("a stored value must be JSON (not undefined or a function)");\n          if (text.length > RUNTIME_LIMITS.storageValueChars) {\n            throw new HewRefusal("storage_value_too_large", STORAGE_TEXT.storage_value_too_large);\n          }\n          const failed = storageFailed(await storage(scope2, "set", k, text));\n          if (failed !== null) throw failed;\n        },\n        async delete(key) {\n          const failed = storageFailed(await storage(scope2, "delete", checkKey(key)));\n          if (failed !== null) throw failed;\n        },\n        async list() {\n          const reply = await storage(scope2, "list");\n          const failed = storageFailed(reply);\n          if (failed !== null) throw failed;\n          return reply.ok ? [...reply.keys ?? []] : [];\n        },\n        onChange(fn) {\n          storageListeners[scope2].add(fn);\n          return () => {\n            storageListeners[scope2].delete(fn);\n          };\n        }\n      };\n    }\n    const pendingFiles = /* @__PURE__ */ new Map();\n    const fileSlot = limiter(RUNTIME_LIMITS.filesOpen);\n    const handlers = /* @__PURE__ */ new Map();\n    const unloadListeners = [];\n    const grantListeners = [];\n    const commandFailed = (why) => {\n      mirror("error", [why]);\n    };\n    const replyForward = (id, reply) => {\n      const entry = openForwards.get(id);\n      openForwards.delete(id);\n      if (entry?.cancelled === true) return;\n      let text;\n      try {\n        text = JSON.stringify(reply);\n        if ("ok" in reply && !text.startsWith(\'{"ok":\')) throw new Error(`a ${typeof reply.ok} is not JSON`);\n      } catch (e) {\n        commandFailed(`the result could not be sent: ${e instanceof Error ? e.message : String(e)}`);\n        text = \'{"failed":"crashed"}\';\n      }\n      if (text.length > RUNTIME_LIMITS.frameChars) {\n        commandFailed("the result is too large to send");\n        text = \'{"failed":"crashed"}\';\n      }\n      send({ t: "forward_reply", id, reply: text });\n    };\n    const onForward = (m) => {\n      const handler = handlers.get(m.local);\n      if (handler === void 0) {\n        send({ t: "forward_reply", id: m.id, reply: \'{"failed":"no_handler"}\' });\n        return;\n      }\n      const controller = new AbortController();\n      openForwards.set(m.id, { controller, cancelled: false });\n      lastEntered = m.id;\n      let params;\n      let caller;\n      try {\n        params = JSON.parse(m.params);\n        caller = JSON.parse(m.caller);\n      } catch {\n        replyForward(m.id, { failed: "crashed" });\n        return;\n      }\n      const ctx = {\n        caller,\n        origin: m.origin === "user" ? "user" : null,\n        signal: controller.signal,\n        progress(fraction, label) {\n          if (!openForwards.has(m.id)) return;\n          const f = typeof fraction === "number" && Number.isFinite(fraction) ? Math.min(1, Math.max(0, fraction)) : null;\n          const msg = { t: "forward_progress", id: m.id, fraction: f };\n          if (typeof label === "string") msg.label = cut2(label, RUNTIME_LIMITS.progressLabelChars);\n          send(msg);\n        },\n        document: info?.plugin.document ?? "",\n        activation: info?.activation ?? null\n      };\n      let result;\n      try {\n        result = handler(params, ctx);\n      } catch (e) {\n        settleThrown(m.id, e);\n        return;\n      }\n      Promise.resolve(result).then(\n        (value) => replyForward(m.id, { ok: value === void 0 ? null : value }),\n        (e) => settleThrown(m.id, e)\n      );\n    };\n    const settleThrown = (id, e) => {\n      if (openForwards.get(id)?.cancelled === true) {\n        openForwards.delete(id);\n        return;\n      }\n      if (e instanceof HewRefusal) {\n        replyForward(id, { refusal: { name: e.name, explanation: cut2(e.explanation, RUNTIME_LIMITS.refusalExplanationChars), detail: e.detail } });\n        return;\n      }\n      replyForward(id, { failed: "crashed" });\n      commandFailed(e instanceof Error ? `${e.name}: ${e.message}` : `a command handler failed: ${consoleText(e)}`);\n    };\n    let unloading = false;\n    const receive = (message, ports) => {\n      if (typeof message !== "object" || message === null) return;\n      const m = message;\n      switch (m.t) {\n        case "hello": {\n          if (info !== null) return;\n          let grant = null;\n          try {\n            grant = JSON.parse(m.grant);\n          } catch {\n          }\n          info = {\n            plugin: {\n              id: m.plugin,\n              version: m.version,\n              grant,\n              api: 1,\n              document: m.document,\n              documentId: typeof m.document_id === "string" ? m.document_id : null,\n              features: [...m.features]\n            },\n            locale: m.locale,\n            theme: m.theme,\n            activation: m.activation\n          };\n          documentEpoch = readEpoch(m.document_epoch) ?? 0;\n          helloEpoch = documentEpoch;\n          env.post({ t: "hello_ack" });\n          const queued = outbox ?? [];\n          outbox = null;\n          for (const { message: q, transfer } of queued) {\n            if (q.t === "storage" && q.scope === "document" && q.epoch === void 0) q.epoch = documentEpoch;\n            post(q, transfer);\n          }\n          markReadyWhenComplete();\n          return;\n        }\n        case "units":\n          realmState.receiveUnits(m);\n          markReadyWhenComplete();\n          return;\n        case "theme":\n          realmState.receiveTheme(m);\n          markReadyWhenComplete();\n          return;\n        case "locale":\n          i18n2.receive(m);\n          return;\n        case "surface_open":\n          if (!unloading && ports?.length === 1) surfaces.open(m.window, m.surface, ports[0]);\n          return;\n        case "surface_gone":\n          surfaces.gone(m.surface);\n          return;\n        case "bus":\n          onBusFrame(m.frame);\n          return;\n        case "bus_bytes":\n          onBusBytesReply(m.frame, m.buffers);\n          return;\n        case "forward":\n          onForward(m);\n          return;\n        case "forward_cancel": {\n          const entry = openForwards.get(m.id);\n          if (entry !== void 0) {\n            entry.cancelled = true;\n            entry.controller.abort();\n          }\n          return;\n        }\n        case "storage_reply": {\n          const waiter = pendingStorage.get(m.id);\n          if (waiter === void 0) return;\n          pendingStorage.delete(m.id);\n          waiter.resolve(m);\n          return;\n        }\n        case "storage_changed":\n          for (const fn of [...storageListeners[m.scope === "document" ? "document" : "plugin"]]) {\n            try {\n              fn([...m.keys]);\n            } catch (e) {\n              mirror("error", ["a storage listener threw", e]);\n            }\n          }\n          return;\n        case "files": {\n          const waiter = pendingFiles.get(m.id);\n          if (waiter === void 0) return;\n          pendingFiles.delete(m.id);\n          const entry = m.entries.find((e) => e.path === waiter.path);\n          if (entry !== void 0) waiter.resolve(entry.bytes);\n          else waiter.reject(new HewRefusal("file_missing", `The plugin has no file "${cut2(waiter.path, 200)}".`));\n          return;\n        }\n        case "unload": {\n          if (unloading) return;\n          unloading = true;\n          for (const [, entry] of openForwards) entry.controller.abort();\n          surfaces.closeAll();\n          const waits = [];\n          for (const fn of unloadListeners) {\n            try {\n              const result = fn(m.reason);\n              if (typeof result?.then === "function") {\n                waits.push(Promise.resolve(result).catch((e) => mirror("error", ["an unload listener failed", e])));\n              }\n            } catch (e) {\n              mirror("error", ["an unload listener threw", e]);\n            }\n          }\n          const storageDone = () => storageOpen === 0 ? Promise.resolve() : new Promise((resolve) => storageIdle.push(resolve));\n          if (waits.length === 0 && storageOpen === 0) {\n            env.post({ t: "unloaded" });\n            return;\n          }\n          let timer;\n          const limit = new Promise((resolve) => {\n            timer = setTimeout(resolve, RUNTIME_LIMITS.unloadWaitMs);\n          });\n          void Promise.race([Promise.allSettled(waits).then(storageDone), limit]).then(() => {\n            clearTimeout(timer);\n            env.post({ t: "unloaded" });\n          });\n          return;\n        }\n        case "document": {\n          if (info === null) return;\n          const documentId = typeof m.document_id === "string" ? m.document_id : null;\n          info.plugin.documentId = documentId;\n          documentEpoch = readEpoch(m.epoch) ?? documentEpoch;\n          for (const fn of [...documentListeners]) {\n            try {\n              fn(documentId);\n            } catch (e) {\n              mirror("error", ["a document listener threw", e]);\n            }\n          }\n          return;\n        }\n        case "grant": {\n          if (info === null || typeof m.grant !== "string") return;\n          let grant = null;\n          try {\n            grant = JSON.parse(m.grant);\n          } catch {\n            return;\n          }\n          info.plugin.grant = grant;\n          for (const name of [...deniedEvents]) {\n            if (eventListeners.has(name)) subscribeEvent(name);\n            else deniedEvents.delete(name);\n          }\n          for (const fn of [...grantListeners]) {\n            try {\n              fn(grant);\n            } catch (e) {\n              mirror("error", ["a grant listener threw", e]);\n            }\n          }\n          return;\n        }\n        case "ping":\n          env.post({ t: "pong", n: m.n });\n          return;\n      }\n    };\n    const hew = {\n      ready,\n      get plugin() {\n        return info?.plugin ?? null;\n      },\n      get locale() {\n        return info?.locale ?? null;\n      },\n      i18n: i18n2.api,\n      t: i18n2.api.t,\n      get theme() {\n        return realmState.theme() ?? info?.theme ?? null;\n      },\n      onThemeChange: (fn) => realmState.onThemeChange(fn),\n      units: createUnits(realmState),\n      surfaces: surfaces.api,\n      api,\n      transact(commands, opts = {}) {\n        const params = { commands };\n        if (opts.label !== void 0) params.label = opts.label;\n        if (opts.coalesce !== void 0) params.coalesce = opts.coalesce;\n        const expect = opts.expect ?? lastGeneration;\n        if (expect !== void 0) params.expect_generation = expect;\n        return call("hew.doc.transact", params);\n      },\n      async commit(fn, opts = {}) {\n        for (let attempt = 0; ; attempt++) {\n          const doc = await api.query.scene({});\n          const commands = await fn(doc);\n          try {\n            return await hew.transact(commands, { label: opts.label, expect: doc.generation });\n          } catch (e) {\n            if (attempt === 0 && e instanceof HewApiError && e.refusal?.refusal === "generation_moved") continue;\n            throw e;\n          }\n        }\n      },\n      commands: {\n        handle(local, handler) {\n          if (typeof local !== "string" || local === "") throw new TypeError("a command id is a non-empty string");\n          if (typeof handler !== "function") throw new TypeError("a command handler is a function");\n          handlers.set(local, handler);\n        }\n      },\n      events: {\n        on(name, fn) {\n          let set = eventListeners.get(name);\n          if (set === void 0) {\n            set = /* @__PURE__ */ new Set();\n            eventListeners.set(name, set);\n            subscribeEvent(name);\n          }\n          set.add(fn);\n        },\n        off(name, fn) {\n          const set = eventListeners.get(name);\n          if (set === void 0) return;\n          set.delete(fn);\n          if (set.size === 0) {\n            eventListeners.delete(name);\n            deniedEvents.delete(name);\n            api.event.unsubscribe({ events: [name] }).catch(() => {\n            });\n          }\n        }\n      },\n      storage: Object.assign(area("plugin"), { document: area("document") }),\n      assets: {\n        bytes(path) {\n          if (typeof path !== "string" || path === "") return Promise.reject(new TypeError("a path is a non-empty string"));\n          if (path.length > RUNTIME_LIMITS.pathChars) {\n            return Promise.reject(new HewRefusal("file_missing", "The plugin has no file with a path that long."));\n          }\n          return fileSlot(\n            () => new Promise((resolve, reject) => {\n              const id = ++nextRequest;\n              pendingFiles.set(id, { path, resolve, reject });\n              send({ t: "files", id, paths: [path] });\n            })\n          );\n        },\n        async url(path) {\n          const bytes = await hew.assets.bytes(path);\n          return URL.createObjectURL(new Blob([bytes]));\n        }\n      },\n      files,\n      clipboard,\n      lifecycle: {\n        on(event, fn) {\n          if (typeof fn !== "function") return;\n          if (event === "unload") unloadListeners.push(fn);\n          else if (event === "grant") grantListeners.push(fn);\n          else if (event === "document") documentListeners.push(fn);\n        }\n      },\n      supports(name) {\n        return info?.plugin.features.includes(name) ?? false;\n      }\n    };\n    for (const level of ["log", "info", "warn", "error"]) {\n      const original = env.console[level].bind(env.console);\n      env.console[level] = (...args) => {\n        if (mirror(level, args)) original(...args);\n      };\n    }\n    return { hew, receive, reportError };\n  }\n\n  // src/lockdown.ts\n  function lockdown(g) {\n    "use strict";\n    const SOURCE = `(${lockdown.toString()})(self);`;\n    const O = Object;\n    const hasOwn = (o, k) => O.prototype.hasOwnProperty.call(o, k);\n    const GLOBAL = [\n      // Storage that outlives the plugin, or is shared, outside its own store.\n      "caches",\n      "CacheStorage",\n      "Cache",\n      "indexedDB",\n      "IDBFactory",\n      "IDBDatabase",\n      "IDBTransaction",\n      "IDBRequest",\n      "IDBOpenDBRequest",\n      "IDBObjectStore",\n      "IDBIndex",\n      "IDBCursor",\n      "IDBCursorWithValue",\n      "IDBKeyRange",\n      "IDBVersionChangeEvent",\n      "IDBRecord",\n      "StorageManager",\n      "LockManager",\n      "Lock",\n      "CookieStore",\n      "cookieStore",\n      "webkitRequestFileSystem",\n      "webkitRequestFileSystemSync",\n      "webkitResolveLocalFileSystemURL",\n      "webkitResolveLocalFileSystemSyncURL",\n      "requestFileSystem",\n      "FileSystemHandle",\n      "FileSystemFileHandle",\n      "FileSystemDirectoryHandle",\n      "FileSystemSyncAccessHandle",\n      "FileSystemWritableFileStream",\n      // Channels to other code or to the network.\n      "BroadcastChannel",\n      "SharedWorker",\n      "WebSocket",\n      "WebSocketStream",\n      "WebSocketError",\n      "EventSource",\n      "XMLHttpRequest",\n      "XMLHttpRequestEventTarget",\n      "XMLHttpRequestUpload",\n      "fetch",\n      "importScripts",\n      "WebTransport",\n      "WebTransportError",\n      "WebTransportBidirectionalStream",\n      "WebTransportDatagramDuplexStream",\n      "RTCDataChannel",\n      "FontFace",\n      "FontFaceSet",\n      "fonts",\n      // Ambient authority a background script has no use for.\n      "Notification",\n      "PushManager",\n      "PushSubscription",\n      "PushSubscriptionOptions",\n      "ServiceWorker",\n      "ServiceWorkerContainer",\n      "ServiceWorkerRegistration",\n      "NavigationPreloadManager",\n      "BackgroundFetchManager",\n      "BackgroundFetchRecord",\n      "BackgroundFetchRegistration",\n      "SyncManager",\n      "PeriodicSyncManager"\n    ];\n    const NAVIGATOR = ["serviceWorker", "locks", "storage", "storageBuckets", "sendBeacon", "usb", "serial", "hid", "bluetooth"];\n    const strip = (obj, name) => {\n      for (let o = obj; o !== null; o = O.getPrototypeOf(o)) {\n        if (!hasOwn(o, name)) continue;\n        try {\n          delete o[name];\n        } catch {\n        }\n        if (hasOwn(o, name)) {\n          try {\n            ;\n            o[name] = void 0;\n          } catch {\n          }\n        }\n      }\n      try {\n        O.defineProperty(obj, name, { value: void 0, writable: false, enumerable: false, configurable: false });\n      } catch {\n      }\n    };\n    const URL_ = g.URL;\n    const Blob_ = g.Blob;\n    const Worker_ = g.Worker;\n    if (typeof URL_ === "function" && typeof Blob_ === "function") {\n      const create = URL_.createObjectURL;\n      const revoke = URL_.revokeObjectURL;\n      const minted = /* @__PURE__ */ new Map();\n      const createObjectURL = function createObjectURL2(obj) {\n        const url = create.call(URL_, obj);\n        if (obj instanceof Blob_) minted.set(url, obj);\n        return url;\n      };\n      const revokeObjectURL = function revokeObjectURL2(url) {\n        minted.delete(String(url));\n        revoke.call(URL_, url);\n      };\n      O.defineProperty(URL_, "createObjectURL", { value: createObjectURL, writable: false, enumerable: true, configurable: false });\n      O.defineProperty(URL_, "revokeObjectURL", { value: revokeObjectURL, writable: false, enumerable: true, configurable: false });\n      if (typeof Worker_ === "function") {\n        const Locked = function Worker(url, options) {\n          if (new.target === void 0) throw new TypeError("Failed to construct \'Worker\': Please use the \'new\' operator.");\n          if (options != null && options.type === "module") {\n            throw new DOMException("A plugin starts only classic Workers.", "SecurityError");\n          }\n          const blob = minted.get(String(url));\n          if (blob === void 0) throw new DOMException("A plugin starts a Worker only from a blob: URL it made.", "SecurityError");\n          const inner = create.call(URL_, new Blob_([SOURCE, "\\n;\\n", blob], { type: "text/javascript" }));\n          return new Worker_(inner, options);\n        };\n        O.defineProperty(Locked, "prototype", { value: Worker_.prototype, writable: false, enumerable: false, configurable: false });\n        try {\n          O.defineProperty(Worker_.prototype, "constructor", { value: Locked, writable: false, enumerable: false, configurable: false });\n        } catch {\n        }\n        for (let o = g; o !== null; o = O.getPrototypeOf(o)) {\n          if (o !== g && hasOwn(o, "Worker")) strip(o, "Worker");\n        }\n        O.defineProperty(g, "Worker", { value: Locked, writable: false, enumerable: false, configurable: false });\n      }\n    }\n    for (const name of GLOBAL) strip(g, name);\n    const nav = g.navigator;\n    if (nav !== void 0 && nav !== null) for (const name of NAVIGATOR) strip(nav, name);\n  }\n\n  // src/runtime.ts\n  lockdown(globalThis);\n  var scope = globalThis;\n  var port = null;\n  var runtime = createRuntime({\n    post(message, transfer) {\n      port?.postMessage(message, transfer ?? []);\n    },\n    console: scope.console,\n    now: () => Date.now()\n  });\n  var onPort = (ev) => {\n    const data = ev.data;\n    if (port !== null || data === null || typeof data !== "object" || data.t !== "port" || ev.ports.length !== 1) return;\n    scope.removeEventListener("message", onPort);\n    port = ev.ports[0];\n    port.onmessage = (e) => runtime.receive(e.data, e.ports);\n    port.start();\n  };\n  scope.addEventListener("message", onPort);\n  scope.addEventListener("error", (ev) => {\n    const err = ev.error;\n    runtime.reportError(\n      err instanceof Error ? `${err.name}: ${err.message}` : String(ev.message),\n      err instanceof Error ? err.stack : void 0\n    );\n  });\n  scope.addEventListener("unhandledrejection", (ev) => {\n    const reason = ev.reason;\n    scope.console.error("an unhandled promise rejection:", reason instanceof Error ? `${reason.name}: ${reason.message}` : reason);\n  });\n  scope.hew = runtime.hew;\n  scope.HewRefusal = HewRefusal;\n})();\n', "\n;\n", main], { type: "text/javascript" }));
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
