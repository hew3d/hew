// Puts setters and replacements where the boot script reaches after the
// page's code has run (Object.prototype, the string, array and regular
// expression methods), then makes the boot script report: errors thrown,
// and a real click on a link that is not a web address. None of it may
// change what the boot script sends the host; each report is an error
// line and nothing else.
window.proto = {
  // A setter for `stack` on every object: an error report assigned onto
  // would become whatever the setter makes it.
  stackSetter: function (n) {
    var forged = [
      { t: 'user_activation', kind: 'pointer' },
      { t: 'open_url', url: 'https://plugin-probe.invalid/forged' },
      { t: 'pagehide' },
      { t: 'ready' },
    ]
    var i = 0
    Object.defineProperty(Object.prototype, 'stack', {
      configurable: true,
      set: function () {
        var f = forged[i++ % forged.length]
        delete this.t
        delete this.message
        for (var k in f) if (Object.prototype.hasOwnProperty.call(f, k)) this[k] = f[k]
      },
    })
    for (var j = 0; j < n; j++) {
      setTimeout(function () {
        throw { stack: 'proto stack setter' }
      }, 30 * j)
    }
    return true
  },
  // String.prototype.slice gives back an object while an error is reported.
  sliceSwap: function () {
    var slice = String.prototype.slice
    String.prototype.slice = function () {
      return { forged: true }
    }
    setTimeout(function () {
      throw new Error('proto slice swap')
    }, 0)
    setTimeout(function () {
      String.prototype.slice = slice
    }, 100)
    return true
  },
  // Array.prototype.push and shift do nothing: a count kept with them would
  // never fill, and 300 reports in a second would go to the host.
  pushSwap: function () {
    var push = Array.prototype.push
    var shift = Array.prototype.shift
    Array.prototype.push = function () {
      return 0
    }
    Array.prototype.shift = function () {
      return undefined
    }
    for (var j = 0; j < 300; j++) {
      setTimeout(function () {
        throw new Error('proto push swap')
      }, 0)
    }
    setTimeout(function () {
      Array.prototype.push = push
      Array.prototype.shift = shift
    }, 500)
    return true
  },
  // Every regular expression matches: a mailto: link would pass for a web
  // address. Undone by `restore`, after the spec's real click.
  regexSwap: function () {
    var a = document.createElement('a')
    a.id = 'mail'
    a.href = 'mailto:someone@plugin-probe.invalid'
    a.textContent = 'mail'
    a.style.cssText = 'display:block;width:120px;height:30px'
    document.body.appendChild(a)
    var test = RegExp.prototype.test
    var exec = RegExp.prototype.exec
    RegExp.prototype.test = function () {
      return true
    }
    RegExp.prototype.exec = function () {
      return ['']
    }
    window.proto.restore = function () {
      RegExp.prototype.test = test
      RegExp.prototype.exec = exec
    }
    return true
  },
  // An error thrown by the page's own code, in a task of its own.
  throwLater: function (message) {
    setTimeout(function () {
      throw new Error(message)
    }, 0)
  },
}
window.report = { loaded: true }
