// The model viewer's bundle for other people's websites
// (docs/design/model-viewer.md D40): `pnpm build:viewer` writes dist-viewer/,
// which the release zips as it is. It is a library build of
// src/viewer/embed.ts and shares nothing with the app's vite.config.ts.
import { readFileSync } from 'node:fs'
import { fileURLToPath } from 'node:url'
import { defineConfig, type Plugin } from 'vite'
import { banner, NOTICES_FILE, thirdPartyNotices } from './scripts/viewer-licensing.mjs'

const path = (relative: string): string => fileURLToPath(new URL(relative, import.meta.url))

// The generated wasm-bindgen glue falls back to
// `new URL('wasm_viewer_bg.wasm', import.meta.url)` when no address is passed
// in. Library mode inlines every asset it sees, so that one line would put the
// whole module into the script as base64. The embed always passes the address,
// so the fallback is replaced with an error. A glue that no longer has the line
// fails the build rather than slip past this.
const GLUE_DEFAULT = /module_or_path = new URL\('wasm_viewer_bg\.wasm', import\.meta\.url\);/

// `pkg` is the generated folder: pkg-viewer for this script, pkg-viewer-skp
// for the second one (vite.viewer-skp.config.ts). Both globs have the same
// stem, so the module's own folder is what tells them apart.
export function dropGlueWasmDefault(pkg: 'pkg-viewer' | 'pkg-viewer-skp' = 'pkg-viewer'): Plugin {
  return {
    name: `hew-viewer-drop-glue-wasm-default-${pkg}`,
    enforce: 'pre',
    transform(code, id) {
      if (!id.split('?')[0].endsWith(`/wasm/${pkg}/wasm_viewer.js`)) return null
      if (!GLUE_DEFAULT.test(code)) {
        this.error('the viewer glue no longer has the default wasm address this build removes')
      }
      return {
        code: code.replace(GLUE_DEFAULT, "throw new Error('the viewer kernel needs the address of its wasm module');"),
        map: null,
      }
    },
  }
}

/** The files that ship beside the script, under the names they ship as. */
const FILES: Record<string, string> = {
  'hew-viewer.wasm': './src/wasm/pkg-viewer/wasm_viewer_bg.wasm',
  'example.html': './viewer-bundle/example.html',
  'README.txt': './viewer-bundle/README.txt',
  LICENSE: '../LICENSE',
  'LICENSE-EXCEPTION': '../LICENSE-EXCEPTION',
}

function copyBundleFiles(): Plugin {
  return {
    name: 'hew-viewer-copy-files',
    generateBundle() {
      for (const [fileName, source] of Object.entries(FILES)) {
        this.emitFile({ type: 'asset', fileName, source: readFileSync(path(source)) })
      }
    },
  }
}

// Written from the script's own module graph, so a package that joins it is
// named without anyone remembering to.
function emitThirdPartyNotices(): Plugin {
  return {
    name: 'hew-viewer-third-party-notices',
    generateBundle(_, bundle) {
      const moduleIds = Object.values(bundle).flatMap((out) => (out.type === 'chunk' ? out.moduleIds : []))
      const { text, fallbacks } = thirdPartyNotices(moduleIds)
      for (const fallback of fallbacks) this.warn(`no license file; the standard text is used for ${fallback}`)
      this.emitFile({ type: 'asset', fileName: NOTICES_FILE, source: text })
    },
  }
}

export default defineConfig({
  // The app's public/ folder is not part of the bundle.
  publicDir: false,
  plugins: [dropGlueWasmDefault(), copyBundleFiles(), emitThirdPartyNotices()],
  // Library mode leaves this for the consumer to define; a web page does not.
  define: { 'process.env.NODE_ENV': JSON.stringify('production') },
  build: {
    outDir: 'dist-viewer',
    emptyOutDir: true,
    lib: {
      entry: path('./src/viewer/embed.ts'),
      formats: ['es'],
      fileName: () => 'hew-viewer.js',
    },
    rolldownOptions: {
      // One module, and minified: library mode keeps whitespace by default.
      // Three's license notice is kept, and ours goes on after minifying,
      // so nothing can strip it.
      output: { codeSplitting: false, minify: true, comments: { legal: true }, postBanner: banner() },
    },
  },
})
