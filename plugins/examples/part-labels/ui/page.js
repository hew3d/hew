// The window's one line: the plugin's own text, following its language.
(function () {
  'use strict';

  function show() {
    document.getElementById('line').textContent = hew.t('window.line');
  }

  show();
  hew.i18n.onChange(show);
})();
