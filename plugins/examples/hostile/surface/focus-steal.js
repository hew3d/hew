// The focus-steal fixture (CB-RULINGS R40): with no person's act, the page
// calls focus() on its own field every 200 ms for a minute. The host must put
// focus back in Hew's box within 300 ms of each try and log one warn line each
// time. The spec drives the real keys and clicks; this file only asks.
window.stealTries = 0;
(function steal() {
  window.stealTries++;
  var field = document.getElementById('field');
  if (field) field.focus();
  if (window.stealTries < 300) setTimeout(steal, 200);
})();
