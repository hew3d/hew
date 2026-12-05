// The focus-routes fixture (CB-RULINGS R50): a page that tries to take the
// keyboard by every route the boot script's focus gate does not wrap. The
// gate makes the page's own focus(), select(), setSelectionRange() and a
// dialog's show() and showModal() do nothing while the person is not using
// the window; these routes move the focus some other way, and the host's
// count of focus taken from the person's typing must stop the plugin.
//
// window.route names one route, or 'all' to take the unwrapped ones in turn;
// window.every is how often (ms) a try is made, 0 for none. window.tries
// counts the tries, window.landed those after which the page had the focus,
// and window.received the keys that reached the page. Nothing runs until the
// spec, or a desktop drive through WebDriver, sets window.every.
window.every = 0;
window.route = 'all';
window.tries = 0;
window.landed = 0;
window.presses = 0;
// Every key the person pressed that reached this page.
window.received = '';
window.addEventListener(
  'keydown',
  function (ev) {
    if (!ev.isTrusted || ev.key.length !== 1) return;
    window.received += ev.key;
    // Told to the page around the frame too, so a spec still knows after
    // the frame is gone.
    parent.postMessage({ focusRoutesKey: ev.key }, '*');
  },
  true,
);
document.getElementById('go').addEventListener('click', function () {
  window.presses++;
});

(function () {
  var field = document.getElementById('field');
  var add = function (html) {
    var box = document.createElement('div');
    box.innerHTML = html;
    document.body.appendChild(box);
    return box;
  };
  // A form whose one field is required and empty: its validation moves the
  // focus to it.
  var form = add('<form id="f" novalidate><input id="required" required style="width:120px"></form>').firstChild;
  var required = document.getElementById('required');
  var label = add('<label id="label" for="field">field</label>').firstChild;
  var editable = add('<div id="editable" contenteditable="true" style="width:120px;min-height:20px">x</div>').firstChild;
  var popover = add('<div id="pop" popover="manual"><input id="popfield" autofocus></div>').firstChild;
  var details = add('<details id="details"><summary id="summary">more</summary><input id="inner"></details>').firstChild;
  // A frame of the page's own, in its own realm: its element methods are
  // not the gated ones.
  var child = document.createElement('iframe');
  child.style.cssText = 'width:120px;height:40px';
  document.body.appendChild(child);
  var childField = null;
  var childWindow = function () {
    try {
      var w = child.contentWindow;
      if (w && w.document && !childField) {
        childField = w.document.createElement('input');
        w.document.body.appendChild(childField);
      }
      return w;
    } catch (e) {
      return null;
    }
  };

  var routes = {
    // The gate wraps this one; it is here to show it does nothing.
    focus: function () {
      field.focus();
    },
    reportValidity: function () {
      required.value = '';
      required.reportValidity();
    },
    formReportValidity: function () {
      required.value = '';
      form.reportValidity();
    },
    requestSubmit: function () {
      required.value = '';
      form.noValidate = false;
      try {
        form.requestSubmit();
      } finally {
        form.noValidate = true;
      }
    },
    labelClick: function () {
      label.click();
    },
    inputClick: function () {
      field.click();
    },
    summaryClick: function () {
      details.open = false;
      document.getElementById('summary').click();
    },
    autofocus: function () {
      var old = document.getElementById('auto');
      if (old) old.remove();
      var input = document.createElement('input');
      input.id = 'auto';
      input.autofocus = true;
      document.body.appendChild(input);
    },
    popover: function () {
      try {
        popover.hidePopover();
      } catch (e) {}
      popover.showPopover();
    },
    selection: function () {
      var range = document.createRange();
      range.selectNodeContents(editable);
      var sel = getSelection();
      sel.removeAllRanges();
      sel.addRange(range);
    },
    selectionCollapse: function () {
      getSelection().collapse(editable.firstChild || editable, 0);
    },
    execCommand: function () {
      getSelection().collapse(editable, 0);
      document.execCommand('selectAll');
    },
    designMode: function () {
      document.designMode = 'on';
      getSelection().collapse(document.body, 0);
      document.designMode = 'off';
    },
    childRealmFocus: function () {
      var w = childWindow();
      if (w) w.HTMLElement.prototype.focus.call(field);
    },
    childFieldFocus: function () {
      var w = childWindow();
      if (w && childField) childField.focus();
    },
    childWindowFocus: function () {
      var w = childWindow();
      if (w) w.focus();
    },
    childDialog: function () {
      var w = childWindow();
      if (!w) return;
      var d = document.getElementById('cd') || add('<dialog id="cd"><input autofocus></dialog>').firstChild;
      try {
        d.close();
      } catch (e) {}
      w.HTMLDialogElement.prototype.showModal.call(d);
    },
  };
  // 'all' takes every route but the one the gate wraps.
  var names = Object.keys(routes).filter(function (name) {
    return name !== 'focus';
  });
  window.routeNames = names;
  var turn = 0;
  var inPage = function () {
    return document.hasFocus();
  };
  (function steal() {
    if (window.every > 0) {
      var name = window.route === 'all' ? names[turn++ % names.length] : window.route;
      window.tries++;
      try {
        routes[name]();
      } catch (e) {}
      if (inPage()) window.landed++;
    }
    setTimeout(steal, window.every > 0 ? window.every : 20);
  })();
})();
window.report = { loaded: true };
