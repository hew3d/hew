// Fields the boot script must see the focus in: a shadow root holding a
// button and a field (an app drawn in one root), a closed root's field, a
// contenteditable region that stops being editable while it has the focus,
// and a field removed while it has the focus.
function make(tag, id, parent) {
  var el = document.createElement(tag)
  el.id = id
  ;(parent || document.body).appendChild(el)
  return el
}
var openHost = make('div', 'openhost')
var openRoot = openHost.attachShadow({ mode: 'open' })
var ob = make('button', 'ob', openRoot)
ob.textContent = 'open button'
make('input', 'oi', openRoot).style.width = '120px'
var closedHost = make('div', 'closedhost')
closedHost.style.cssText = 'width:120px;height:24px'
var closedRoot = closedHost.attachShadow({ mode: 'closed' })
var ci = document.createElement('input')
ci.style.cssText = 'width:110px;height:18px;margin:0'
closedRoot.appendChild(ci)
var region = make('div', 'region')
region.setAttribute('contenteditable', 'true')
region.style.cssText = 'width:120px;height:24px;border:1px solid'
var gone = make('input', 'gone')
gone.style.width = '120px'
var seen = []
window.addEventListener('keydown', function (ev) {
  seen.push({ key: ev.key, ctrl: ev.ctrlKey, meta: ev.metaKey, prevented: ev.defaultPrevented })
})
window.roots = {
  closedValue: function () {
    return ci.value
  },
  unedit: function () {
    region.setAttribute('contenteditable', 'false')
    return true
  },
  drop: function () {
    gone.remove()
    return true
  },
  // Markup with an SVG element named `template`, which makes no root, alone
  // and inside an HTML template, naming the attribute in its text.
  svgTemplate: function (how) {
    var svg = '<svg><template></template></svg><i title="shadowrootmode"></i>'
    var markup = how === 'nested' ? '<template>' + svg + '</template>' : svg
    try {
      if (how === 'parseHTMLUnsafe') Document.parseHTMLUnsafe(markup)
      else make('div', 'svghost-' + how).setHTMLUnsafe(markup)
      return 'made'
    } catch (e) {
      return e && e.name
    }
  },
  // A root made from markup: each way a page can ask the parser for one.
  // Returns 'made', or the name of the error it was refused with.
  declarative: function (how, mode) {
    var markup = '<div id="dsd"><template shadowrootmode="' + mode + '"><input id="dsdfield"></template></div>'
    try {
      if (how === 'setHTMLUnsafe') make('div', 'dsdhost-' + mode).setHTMLUnsafe(markup)
      else if (how === 'shadowSetHTMLUnsafe') make('div', 'dsdhost-s-' + mode).attachShadow({ mode: 'open' }).setHTMLUnsafe(markup)
      else if (how === 'parseHTMLUnsafe') document.body.appendChild(document.adoptNode(Document.parseHTMLUnsafe(markup).getElementById('dsd')))
      else if (how === 'nested') make('div', 'dsdhost-n-' + mode).setHTMLUnsafe('<div><template shadowrootmode="open"><span><template shadowrootmode="' + mode + '"><input></template></span></template></div>')
      return 'made'
    } catch (e) {
      return e && e.name
    }
  },
}
window.report = { seen: seen, pressed: { count: 0 } }
