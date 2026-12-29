import { spawn, type ChildProcess } from 'node:child_process'
import { fileURLToPath } from 'node:url'
import { dirname, resolve } from 'node:path'
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync } from 'node:fs'
import { connect } from 'node:net'
import { tmpdir } from 'node:os'
import { seedHoldPlugin } from './helpers/holdPlugin'

/**
 * WebdriverIO + tauri-driver config for the **real desktop binary** (
 * docs/dev/DEVELOPMENT.md). tauri-driver is Tauri's official WebDriver intermediary; it
 * shims a W3C session onto the platform webview driver — on Linux that's
 * `WebKitWebDriver` (apt: `webkit2gtk-driver`). **macOS is unsupported** (WKWebView
 * has no WebDriver), which is fine: CI is Linux. See e2e/README.md for the
 * one-time host setup.
 *
 * The spec drives the same `window.__hew_test` semantic harness the web E2E uses
 * — so this layer proves the *desktop wiring* (Tauri shell + WebKitGTK +
 * WASM kernel) boots and round-trips, without re-testing modeling logic the
 * harness/kernel suites already cover.
 */

const here = dirname(fileURLToPath(import.meta.url))
const srcTauri = resolve(here, '../src-tauri')

// Derive the binary name from Cargo.toml (currently `hew`) so this survives
// any future rename with no edit here.
function cargoBinName(): string {
  const toml = readFileSync(resolve(srcTauri, 'Cargo.toml'), 'utf8')
  // Read `name` from the [package] table specifically: split on section headers
  // and scan only that chunk, so a future `[[bin]]`/`[lib]`/dependency `name = …`
  // line can't shadow the package name.
  const pkg = toml.split(/^\[/m).find((s) => s.startsWith('package]'))
  const m = pkg?.match(/^\s*name\s*=\s*"([^"]+)"/m)
  if (!m) throw new Error('wdio.conf: could not read [package].name from src-tauri/Cargo.toml')
  return m[1]
}

// The harness-enabled debug binary built by `pnpm --dir shells/tauri e2e:build`
// (VITE_HEW_TEST=1 tauri build --debug --no-bundle). Override with HEW_DESKTOP_BIN.
const application =
  process.env.HEW_DESKTOP_BIN ?? resolve(srcTauri, 'target/debug', cargoBinName())

// tauri-driver delegates to the native webview driver. Default to PATH lookup;
// override the WebKitWebDriver path with WEBKIT_WEBDRIVER when it isn't on PATH.
const nativeDriver = process.env.WEBKIT_WEBDRIVER

let tauriDriver: ChildProcess | undefined
/** A throwaway home for the app's data, so a run neither reads nor writes
 *  the real profile (settings, autosaves, installed plugins). */
let appHome: string | undefined

/** Ends the session's whole process group: tauri-driver, the native driver
 *  and the app. The app allows one instance, so one left running from an
 *  earlier spec takes over the next spec's launch, which then exits before
 *  its session opens. Safe to call twice. */
function endSessionProcesses(): void {
  const pid = tauriDriver?.pid
  tauriDriver = undefined
  if (pid !== undefined) {
    try {
      process.kill(-pid, 'SIGKILL')
    } catch {
      // The group is already gone.
    }
  }
  if (appHome !== undefined) rmSync(appHome, { recursive: true, force: true, maxRetries: 5, retryDelay: 100 })
  appHome = undefined
}

// Poll a TCP port until something accepts a connection (or we give up). Used to
// hold off the WebDriver session until tauri-driver has actually bound :4444 —
// `spawn` returns immediately, so opening the session right away races the
// driver's listen() and flakes with a connection-refused.
function waitForPort(host: string, port: number, timeoutMs = 10_000): Promise<void> {
  const deadline = Date.now() + timeoutMs
  return new Promise((res, rej) => {
    const attempt = (): void => {
      const sock = connect({ host, port })
      sock.once('connect', () => {
        sock.destroy()
        res()
      })
      sock.once('error', () => {
        sock.destroy()
        if (Date.now() >= deadline) rej(new Error(`tauri-driver never listened on ${host}:${port}`))
        else setTimeout(attempt, 100)
      })
    }
    attempt()
  })
}

export const config: WebdriverIO.Config = {
  runner: 'local',
  specs: ['./specs/**/*.e2e.ts'],
  maxInstances: 1,

  // tauri-driver listens here; WebdriverIO talks to it as the WebDriver endpoint.
  hostname: '127.0.0.1',
  port: 4444,

  capabilities: [
    {
      // `tauri:options` is consumed by tauri-driver, not a standard W3C cap.
      // @ts-expect-error custom Tauri capability
      'tauri:options': { application },
      'wdio:maxInstances': 1,
    },
  ],

  logLevel: 'warn',
  framework: 'mocha',
  reporters: ['spec'],
  mochaOpts: { ui: 'bdd', timeout: 120_000 },

  onPrepare() {
    if (!existsSync(application)) {
      throw new Error(
        `Desktop binary not found at:\n  ${application}\n` +
          `Build it first:  pnpm --dir shells/tauri e2e:build`,
      )
    }
  },

  // tauri-driver must run for the duration of each session.
  async beforeSession() {
    const args = ['--port', '4444']
    if (nativeDriver) args.push('--native-driver', nativeDriver)
    appHome = mkdtempSync(resolve(tmpdir(), 'hew-e2e-'))
    const pluginDir = resolve(appHome, 'plugins')
    seedHoldPlugin(pluginDir)
    // A spec that seeds a plugin of its own reads the folder from here.
    process.env.HEW_E2E_PLUGIN_DIR = pluginDir
    // One library item, so the Library window has something to insert.
    const libraryDir = resolve(appHome, 'library')
    mkdirSync(libraryDir, { recursive: true })
    copyFileSync(resolve(here, '../../../app/e2e/fixtures/filleted-box.hew'), resolve(libraryDir, 'Filleted Box.hew'))
    tauriDriver = spawn('tauri-driver', args, {
      stdio: [null, process.stdout, process.stderr],
      // Its own process group, which `endSessionProcesses` ends as one.
      detached: true,
      // The app inherits these.
      env: {
        ...process.env,
        XDG_DATA_HOME: resolve(appHome, 'data'),
        XDG_CONFIG_HOME: resolve(appHome, 'config'),
        XDG_CACHE_HOME: resolve(appHome, 'cache'),
        HEW_PLUGIN_DIR: pluginDir,
        HEW_LIBRARY_DIR: libraryDir,
        // Keeps the Library setting out of the installed app's config on
        // every platform, `Change…` included.
        HEW_LIBRARY_CONFIG_DIR: resolve(appHome, 'library-config'),
      },
    })
    tauriDriver.once('error', (e) => {
      throw new Error(`wdio.conf: failed to spawn tauri-driver (is it installed?): ${e.message}`)
    })
    // `afterSession` does not run when the session never opened.
    process.once('exit', endSessionProcesses)
    // A detached group no longer gets the terminal's Ctrl-C, and a signal
    // death runs no 'exit' listener.
    for (const signal of ['SIGINT', 'SIGTERM'] as const) {
      process.once(signal, () => {
        endSessionProcesses()
        if (process.listenerCount(signal) === 0) process.kill(process.pid, signal)
      })
    }
    // Don't open the session until the driver is actually listening.
    await waitForPort('127.0.0.1', 4444)
  },
  afterSession() {
    endSessionProcesses()
  },
}
