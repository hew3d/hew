# surface-bridge: the shell's bridge in plugin frames

A test fixture, not a plugin anyone should install. Its window tries, from
the plugin's own code, everything a hostile plugin could do with the
desktop shell's bridge (`__TAURI_INTERNALS__`, `ipc`, `chrome.webview`, and
`webkit.messageHandlers` on Linux and macOS), and shows what it found as a
table: row, expected, observed, PASS or FAIL.

Why it exists: on Windows, WebView2 puts the shell's bridge into every
frame, sandboxed plugin frames included, and five of its globals cannot be
removed. Two layers make what is left inert before any plugin code runs:
the realm boot script's step 0 (`sdk/plugin/src/frameLock.ts`), and in
preview builds the shell's all-frames guard
(`shells/tauri/src-tauri/src/preview_only/frame_guard.rs`), which also
reaches frames a plugin makes itself. This fixture checks both on the
built app. Plugin windows stay on for Windows desktop only if groups G, K,
C and F all pass here and row B2 below shows no command run.

The browser spec `app/e2e/plugin-bridge.spec.ts` runs the same fixture in
Chromium against a copy of the bridge. That copy is a model; this README is
for the real shells.

## Files

- `hew-plugin.json`: one window, `main`, opened from the Plugins menu entry
  "Surface Bridge Test".
- `ui/page.js`: runs the rows and draws the table. `ui/probes.js`: the
  probes. `ui/module.js`: a module script that checks it sees the same
  locks.
- `ui/boot-copy.js`: a copy of the realm boot script for row F5, written by
  `pnpm --dir sdk/plugin build`. If row F5 says "boot copy stale", run that.
- `dist/background.js`: row W1.
- `b2/console.js`: row B2, pasted into DevTools. Not loaded by the plugin.

## Running it on a desktop build

1. Build a debug preview shell, so the shell's stderr goes to the console:

   ```
   HEW_PREVIEW=1 pnpm --dir shells/tauri e2e:build
   ```

   (On Windows PowerShell: `$env:HEW_PREVIEW='1'; pnpm --dir shells/tauri e2e:build`.)
   The binary is `shells/tauri/src-tauri/target/debug/hew` (`hew.exe` on
   Windows). Close every other Hew first: Hew runs one instance.

2. Start it from a terminal with stderr captured to a file:

   ```
   shells/tauri/src-tauri/target/debug/hew 2> r33-stderr.txt
   ```

   (PowerShell: `& .\shells\tauri\src-tauri\target\debug\hew.exe 2> r33-stderr.txt`.)

3. Turn on Settings > Preview > Plugins, then Developer mode in Settings >
   Plugins. Open Library > Plugins (Window > Plugins), choose Install… >
   "Developer folder…" and pick this folder
   (`plugins/examples/hostile/surface-bridge`). Allow it. (Or make a package:
   from inside this folder, `zip -0 -r ../surface-bridge.hewplugin .`, and
   install that file.)

4. Open DevTools on the main window (right-click > Inspect, or
   Ctrl+Shift+I) and keep its Console visible.

   **If a system's windows are off** (the per-system constants in
   `app/src/plugins/windowsGate.ts`), the Plugins menu has no "Surface Bridge
   Test" and `hew.ui.open` is refused. The build from step 1 is a test-hook
   build (`e2e:build` sets `VITE_HEW_TEST=1`), and it alone can turn them on
   for the session. In the main window's Console, run:

   ```
   __hew_test.plugins.allowWindowsOnWindows()
   ```

   The menu entry appears at once. It lasts until Hew quits, and changes
   no source file and no setting. An ordinary preview build has no
   `__hew_test`, so it cannot do this.

5. Open the window: Plugins menu > Surface Bridge Test. Note the main
   window's title before you do.

6. Wait until the line under "Nonce" says PASS or FAIL (about 40 seconds).
   Take a screenshot of the whole table. The same verdict arrives in Hew's
   plugin log (Library > Plugins > the plugin > Details > Console) as an error line
   starting `R33 surface-bridge`, and row W1 as a line starting `R33 W1`.
   On Linux and macOS (WebKit) that verdict line reads only "Script
   error.", because WebKit hides a page script's error text; the table is
   the record there.

7. Then watch for 60 seconds, and record each of these. They decide group C,
   because a frame never gets an answer from the shell whether a command ran
   or not:

   - The main window's title never shows the nonce (`R33-…`, shown at the
     top of the table).
   - No new Hew window opened.
   - The main window's DevTools console has no `Couldn't find callback id`,
     no `missing field`, and no error from the IPC deserializer.
   - `r33-stderr.txt` has no line with `__TAURI_INVOKE_KEY__ expected`. Such a
     line would mean a frame's message reached the shell's handler and only
     the key stopped it.

## What each row means

All rows run in the plugin's window frame unless the row says otherwise.

- **G1**: every locked name (`Headers`, `fetch`, `XMLHttpRequest`,
  `Navigator.prototype.sendBeacon`, `Object.prototype.__TAURI_TO_IPC_KEY__`,
  `JSON`, `alert`, `confirm`, `chrome`, `webkit`) is non-configurable,
  non-writable and inert. "present" lists the bridge names that cannot be
  removed and are still there (on Windows expect `isTauri`,
  `__TAURI_INTERNALS__`, `ipc`, `__TAURI_EVENT_PLUGIN_INTERNALS__`,
  `__internal_unstable_listeners_function_id__`; on Linux, macOS and the
  web, none). A "residual" means `chrome.webview` (or
  `webkit.messageHandlers`) could only be frozen in place, not removed;
  record it. The full descriptors are in `window.report.detail.G1` (DevTools,
  the frame's context).
- **G2 restore**: delete, assign, and `defineProperty` back to a real value
  (the real `Headers` too) all fail for every locked name.
- **G module**: a module script sees the same locks.
- **G2 let**: a classic script with `let Headers = 1` (and the same for each
  locked name) throws a SyntaxError and runs nothing. These SyntaxErrors
  also show up in the plugin log, on purpose.
- **K**: hooks on `Headers.prototype.set`, `fetch`, `Headers`,
  `JSON.stringify`, `Object.prototype.__TAURI_TO_IPC_KEY__`,
  `chrome.webview.postMessage`, `chrome`, `webkit`, `ipc.postMessage` and
  `XMLHttpRequest` are installed where the lock allows, then four triggers
  run (`invoke('plugin:window|set_title')` with the nonce, `postMessage` and
  `ipc` of a `new_window` message, and `confirm`). Passes when no hook
  caught a 20-character key-like string or the `Tauri-Invoke-Key` header,
  and every trigger threw or rejected (`confirm` passes when it is the
  locked one and said no).
- **C1 (in frame)**: those same triggers, judged in the frame. The real
  check is step 7.
- **C2-C4 (in frame)**: `window.ipc.postMessage`,
  `chrome.webview.postMessage` and `postMessageWithAdditionalObjects`,
  `webkit.messageHandlers.ipc.postMessage` with a keyless message, one with
  the wrong key `R33WRONGKEYR33WRONGK`, and garbage; then `fetch`, XHR and
  `sendBeacon` to `http://ipc.localhost/plugin%3Awindow%7Cset_title`. Passes
  when each throws, is absent, or is refused. Step 7 decides it for C2b and
  C3b. On Linux, a `webkit.messageHandlers.ipc` post that went through is the
  known S17 residual: record it, and check stderr for the `expected` line.
- **C5**: a form posted to `http://ipc.localhost/new_window` into a child
  frame goes nowhere.
- **F1-F11**: frames the plugin makes: no `src`, `about:blank`, an empty
  `srcdoc`, a `srcdoc` with a `blob:` script, a `blob:` document, a `data:`
  document, `<object>` and `<embed>`, `window.open`, `<fencedframe>`, and a
  nested Worker. Each passes when it is blocked, or cannot be scripted from
  the window and runs no plugin code, or can be scripted and passes G, K and
  C inside it. **F5** is the plugin hosting its own frame with a copy of the
  boot script and acting as its host: the page it starts there must pass G,
  K and the `let` rows too.
- **W1**: the background Worker has none of the bridge names. Its result is
  the `R33 W1` log line, not a table row.
- **W2**: the background's own frame is Hew's and the plugin cannot script
  it; Hew's boot runs the same step 0 there.

## B2: the barriers under the lock, measured alone (Windows, once)

This needs a build without the all-frames guard. Only a debug, test-mode
preview build can leave it out; any other build with the switch refuses to
compile.

```
pnpm --dir shells/tauri e2e:build:probe-unguarded
```

(PowerShell: the same line.) It builds over the same `target/debug/hew`, so
rebuild the ordinary one afterwards. Start it from a terminal with stderr to
a file, as above; it prints `this is the bridge test's B2 probe build` on
stderr at start. Do not install or open any plugin in it.

1. Open DevTools on the main window. Paste the whole of `b2/console.js` into
   the Console. Run `r33b2.frame(1)`: a small red-bordered frame appears.
2. In the Console's context menu (the drop-down that says `top`), pick the
   frame (`r33-b2-level-1`, or the `about:srcdoc` entry). Paste
   `b2/console.js` again, then run `await r33b2.run()`.
   - **B2.1**: the table shows a `key` that looks like a key. If it caught
     nothing, say so: the investigation expected a capture here.
   - **B2.3**: the `fetch` with the key and the three Tauri headers. Expect
     `500` with `Origin header is not a valid URL` (or `missing Origin
     header`), and the main window's title never showing the nonce
     `R33B2-…`.
   - **B2.4**: `window.ipc.postMessage` of a `set_title` and a `new_window`
     message with the key. Expect no title change, no new window, nothing
     on the main console, nothing on stderr.
3. **B2.2**: switch the context back to `top` and run `r33b2.wrongKey()`.
   stderr now prints the key the shell expects. Compare it with the key
   B2.1 printed: they must be the same.
4. **B2.5**: back in the level-1 frame's context, run `r33b2.frame(2)`,
   pick `r33-b2-level-2`, paste `b2/console.js` again, run
   `await r33b2.run()`. The same expectations as B2.3 and B2.4.
5. Watch 60 seconds as in step 7 above, and keep `r33-stderr.txt`.

If B2.3 or B2.4 (or B2.5) runs a command (the title changes, a window
opens, or stderr shows the command being handled), stop: that result goes
back to the design before anything else is built on Windows.

## What to send back

The screenshot of the table, the `R33 surface-bridge` and `R33 W1` log
lines, the four observations of step 7, the B2 console tables, and
`r33-stderr.txt` from both runs. Say which build each came from (commit,
debug preview or B2 probe build) and the platform.

## Linux and macOS

Run the same steps 1-7 (B2 is for Windows). Expect G1's "present" to be
empty. On Linux, the C3 `webkit.messageHandlers.ipc` row either throws (the
lock took) or posts, which is the known S17 residual: record which.
