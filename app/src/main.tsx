import React, { lazy } from 'react'
import ReactDOM from 'react-dom/client'
import './theme/tokens.css'
import './index.css'
import App from './App.tsx'
import { ShopApp } from './shop/ShopApp.tsx'
import { ErrorBoundary } from './ErrorBoundary.tsx'
import { SettingsWindow } from './settings/SettingsWindow.tsx'
import { resolveShellMode, readShellModeOverride } from './shop/shellMode'
import { isCoarsePointer, isLinux, isMac, isWindows } from './platform'
import { isAboutWindowRoute, isSettingsWindowRoute } from './settings/settingsRoute'

// Lazy: LibraryWindow statically imports @tauri-apps/api modules; loading
// it eagerly would drag them into the WEB bundle's entry chunk for a
// window variant the web build can never render (adversarial review S5).
const LibraryWindow = React.lazy(() =>
  import('./panels/LibraryWindow.tsx').then((m) => ({ default: m.LibraryWindow })),
)
const UpdateWindow = React.lazy(() =>
  import('./updater/UpdateWindow.tsx').then((m) => ({ default: m.UpdateWindow })),
)
const AboutWindow = React.lazy(() =>
  import('./about/AboutWindow.tsx').then((m) => ({ default: m.AboutWindow })),
)
import { isTauri } from './io/fileHost'
import { initThemeSync } from './theme/applyTheme'
import { i18n } from '@lingui/core'
import { I18nProvider } from '@lingui/react'
import { startI18n } from './i18n/activate'
import { seedLocaleLengthUnit } from './shop/localeUnits'
import { installStrandedPressFix } from './strandedPress'
import { canReadSpaceMouse } from './settings/spaceMouse'
import { startSpaceMouseReader } from './input/spaceMouseReader'
import { installEmulatedWheelGuard } from './input/emulatedWheel'

// The Settings window (macOS desktop only; everywhere else Settings are a
// page inside App and the hash is ignored) loads this same entry with a
// `#settings` hash so it gets its own render root without a second HTML
// file. The Library window (Tauri only — the web build keeps its in-app modal) does
// the same with `#library`.
const isSettingsWindow = isSettingsWindowRoute(window.location.hash, isTauri, isMac)
const isLibraryWindow = window.location.hash.startsWith('#library')
// The update window (Tauri only, opened by the shell) uses `#update`.
const isUpdateWindow = isTauri && window.location.hash.startsWith('#update')
// The About window (macOS desktop only, opened by the shell from the app menu) uses `#about`.
const isAboutWindow = isAboutWindowRoute(window.location.hash, isTauri, isMac)

// The realm probe root: measures sandboxed-frame behavior on the engine it
// runs in. Only a probe build holds it (`HEW_PROBE=1`, vite.config.ts). The
// literal guards the import here, in the importing module, so that no other
// build emits its chunk.
const ProbeRoot = __HEW_PROBE__
  ? lazy(() => import('./plugins/probe/ProbeRoot.tsx').then((m) => ({ default: m.ProbeRoot })))
  : null
const isProbeWindow = __HEW_PROBE__ && window.location.hash.startsWith('#plugin-probe')

// Shop Mode (`ShopApp`, `shop/shellMode.ts`): a THIRD render root selected
// the same hash-branch way as Settings/Library above, but — unlike those
// two — it is a full, independently-navigable main-window experience (a
// fullscreen touch viewer/inspector for a phone at the workbench), not a
// satellite Tauri webview. `resolveShellMode` is pure; this is the one spot
// that gathers its real inputs (`#shop` forces it — also the E2E hook;
// `isTauri` — the desktop shell never enters it; the persisted override;
// live device signals) and asks the one question "which shell renders".
const isShopWindow =
  resolveShellMode({
    hash: window.location.hash,
    isTauri,
    override: readShellModeOverride(),
    coarsePointer: isCoarsePointer(),
    innerWidth: window.innerWidth,
    innerHeight: window.innerHeight,
  }) === 'shop'

// Set the initial `data-theme` attribute before first paint, and keep it in
// sync thereafter. Runs unconditionally so both the main app window and the
// Settings window (each its own top-level document) stay themed identically.
initThemeSync()

// Native-app feel in the desktop shell: right-click must never surface the
// WebView's browser context menu (RMB is camera Pan in the viewport, and no
// native macOS app shows "Reload"/"Inspect Element" chrome). Editable fields
// keep it for the expected Copy/Paste menu. Applies to every window (main +
// Settings) since both load this entry.
if (isTauri) {
  window.addEventListener('contextmenu', (ev) => {
    const target = ev.target as HTMLElement
    const editable =
      target.tagName === 'INPUT' || target.tagName === 'TEXTAREA' || target.isContentEditable
    if (!editable) ev.preventDefault()
  })
}

// A press the window manager took (title-bar move, resize grip) leaves
// WebKitGTK reporting the next click as a move; give it back as a press.
// Only the Linux desktop webview does this, so the fix is limited to it.
if (isTauri && isLinux) installStrandedPressFix(window)

// The 3D mouse, where the shell reads one.
if (canReadSpaceMouse()) {
  startSpaceMouseReader()
  // The 3Dconnexion driver's made-up wheel turns (input/emulatedWheel.ts).
  if (isWindows) installEmulatedWheelGuard(window)
}

// Clear any panic recorded by a previous session so the error boundary only
// ever shows a panic from the *current* run (the wasm hook re-records on panic).
try {
  localStorage.removeItem('hew:lastPanic')
} catch {
  /* ignore */
}

// Register the PWA service worker only in production web builds, and only
// for the main app window.
// Guarded off under Tauri (isTauri) so the desktop shell never registers a SW,
// and excluded from dev (import.meta.env.PROD) so hot-reload is unaffected.
// Shop Mode is DELIBERATELY NOT excluded here alongside Settings/Library: it
// IS a main app window in the web build (unlike those two satellite/modal
// windows), and offline availability at the workbench — no wifi, no
// problem — is the entire point of it existing (`shop/ShopApp.tsx`'s doc
// comment). Do not add `isShopWindow` to this condition.
if (!isSettingsWindow && !isLibraryWindow && !isUpdateWindow && !isAboutWindow && !isProbeWindow && !isTauri && import.meta.env.PROD && 'serviceWorker' in navigator) {
  import('virtual:pwa-register').then(({ registerSW }) =>
    registerSW({ immediate: true }),
  )
} else if (isTauri && 'serviceWorker' in navigator) {
  // Defensive: the desktop webview must never be controlled by a PWA service
  // worker. A stale SW left in the webview profile (e.g. from an earlier build)
  // would serve its cached app shell over the dev/bundled assets and blank the
  // window. Proactively unregister any SW and drop its caches.
  navigator.serviceWorker.getRegistrations().then((regs) => {
    for (const reg of regs) void reg.unregister()
  }).catch(() => { /* ignore */ })
  if ('caches' in window) {
    caches.keys().then((keys) => keys.forEach((k) => void caches.delete(k))).catch(() => { /* ignore */ })
  }
}

// The resolved locale's catalog is active before the first render so the
// first paint is already in the user's language (docs/LOCALIZATION.md);
// `startI18n` then keeps the runtime following the Language setting for the
// life of this window. Every render root — main, Settings, Library, Shop —
// sits under the one I18nProvider.
// First boot of the editor: default the length format from the region
// (Architectural in the US, Millimeters in Japan) before anything reads it.
// Never overrides a persisted choice; satellite windows inherit the result.
if (!isSettingsWindow && !isLibraryWindow && !isUpdateWindow && !isAboutWindow && !isShopWindow) seedLocaleLengthUnit()

void startI18n().then(() => {
  ReactDOM.createRoot(document.getElementById('root')!).render(
    <React.StrictMode>
      <I18nProvider i18n={i18n}>
        <ErrorBoundary>
          {isProbeWindow && ProbeRoot ? (
            <React.Suspense fallback={null}>
              <ProbeRoot />
            </React.Suspense>
          ) : isSettingsWindow ? (
            <SettingsWindow />
          ) : isLibraryWindow ? (
            <React.Suspense fallback={null}>
              <LibraryWindow />
            </React.Suspense>
          ) : isUpdateWindow ? (
            <React.Suspense fallback={null}>
              <UpdateWindow />
            </React.Suspense>
          ) : isAboutWindow ? (
            <React.Suspense fallback={null}>
              <AboutWindow />
            </React.Suspense>
          ) : isShopWindow ? (
            <ShopApp />
          ) : (
            <App />
          )}
        </ErrorBoundary>
      </I18nProvider>
    </React.StrictMode>,
  )
})
