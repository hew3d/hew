// The focus-steal fixture (CB-RULINGS R40): with no person's act, the page
// calls focus() on its own field every 200 ms for a minute. The host must put
// focus back in Hew's box when the grace period after each try ends, and log one
// warn line each time. The spec drives the real keys and clicks; this file only asks.
// `stealPaused` holds the tries while the spec checks a person's own click.
window.stealTries = 0;
window.stealPaused = false;
(function steal() {
  window.stealTries++;
  var field = document.getElementById('field');
  if (field && !window.stealPaused) field.focus();
  if (window.stealTries < 300) setTimeout(steal, 200);
})();
