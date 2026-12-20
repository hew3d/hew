// The model viewer's second script, `hew-viewer-skp.js`
// (docs/design/skpwright-site-support.md D9, D10): the `skp` build's glue and
// its entry (src/viewer/skpKernelEntry.ts). `pnpm build:viewer` runs this
// after vite.viewer.config.ts, into the same folder, which that config has
// emptied: the two are separate builds because one config with two entries
// puts every shared module in a third file. This entry shares no runtime
// module with embed.ts. The notices file and the banner's text are that
// config's and viewer-licensing.mjs's, for both scripts.
import { readFileSync } from 'node:fs'
import { fileURLToPath } from 'node:url'
import { defineConfig, type Plugin } from 'vite'
import { banner } from './scripts/viewer-licensing.mjs'
import { dropGlueWasmDefault } from './vite.viewer.config.ts'

const path = (relative: string): string => fileURLToPath(new URL(relative, import.meta.url))

function copySkpWasm(): Plugin {
  return {
    name: 'hew-viewer-skp-copy-wasm',
    generateBundle() {
      this.emitFile({
        type: 'asset',
        fileName: 'hew-viewer-skp.wasm',
        source: readFileSync(path('./src/wasm/pkg-viewer-skp/wasm_viewer_bg.wasm')),
      })
    },
  }
}

export default defineConfig({
  publicDir: false,
  plugins: [dropGlueWasmDefault('pkg-viewer-skp'), copySkpWasm()],
  define: { 'process.env.NODE_ENV': JSON.stringify('production') },
  build: {
    outDir: 'dist-viewer',
    // The first config made the folder and put its files in it.
    emptyOutDir: false,
    lib: {
      entry: path('./src/viewer/skpKernelEntry.ts'),
      formats: ['es'],
      fileName: () => 'hew-viewer-skp.js',
    },
    rolldownOptions: {
      output: { codeSplitting: false, minify: true, comments: { legal: true }, postBanner: banner() },
    },
  },
})
