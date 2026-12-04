// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import { createHash } from 'node:crypto'
import { fileURLToPath } from 'node:url'
import { defineConfig, type Plugin } from 'vite'
import skrivScope from '../app/scripts/css-scope.mjs'

const here = (p: string) => fileURLToPath(new URL(p, import.meta.url))

/**
 * wasm-bindgen's glue finds its wasm with `new URL('…_bg.wasm', import.meta.url)`,
 * which a bundler turns into an asset beside the code. The embed gives the URL
 * itself (from `assetBase`) and copies the wasm into dist/ by name
 * (scripts/assets.mjs), so the default is made an error, and no second copy
 * of the wasm is emitted.
 */
function noDefaultWasm(): Plugin {
  return {
    name: 'skriv-no-default-wasm',
    enforce: 'pre',
    transform(code, id) {
      if (/proofing[\\/]client\.ts$/.test(id)) {
        // The standalone app's own worker: the embed always gets its worker's URL from `assetBase`.
        const o = code.replace(
          /new Worker\(new URL\('\.\/worker\.ts', import\.meta\.url\), \{ type: 'module' \}\)/,
          "(() => { throw new Error('skriv: the worker URL must be given') })()",
        )
        return o === code ? null : { code: o, map: null }
      }
      if (!/skriv_(proofing_|docx_)?wasm\.js$/.test(id)) return null
      const out = code.replace(
        /new URL\('skriv_(?:proofing_|docx_)?wasm_bg\.wasm', import\.meta\.url\)/g,
        "(() => { throw new Error('skriv: the wasm URL must be given') })()",
      )
      return out === code ? null : { code: out, map: null }
    },
  }
}

/**
 * Vite's library mode inlines every asset, whatever `assetsInlineLimit` says:
 * the UI font would arrive as base64 inside the stylesheet (200 KB of it).
 * This moves each inlined font out into dist/fonts/ and points the stylesheet
 * at it (relative, so it follows the stylesheet), and drops the woff
 * fallbacks, which every browser that runs skriv does not need.
 */
function fontFiles(): Plugin {
  return {
    name: 'skriv-font-files',
    enforce: 'post',
    generateBundle: {
      order: 'post',
      handler(_o, bundle) {
        for (const f of Object.values(bundle)) {
          if (f.type !== 'asset' || !f.fileName.endsWith('.css') || typeof f.source !== 'string')
            continue
          let n = 0
          f.source = f.source
            .replace(/,\s*url\(data:font\/woff;base64,[^)]*\)\s*format\(["']woff["']\)/g, '')
            .replace(/url\(data:font\/woff2;base64,([^)]*)\)/g, (_m, b64: string) => {
              const fileName = `fonts/ui-${++n}-${createHash('sha1').update(b64).digest('hex').slice(0, 8)}.woff2`
              this.emitFile({ type: 'asset', fileName, source: Buffer.from(b64, 'base64') })
              return `url(./${fileName})`
            })
        }
      },
    },
  }
}

export default defineConfig({
  // Nothing is addressed from the root of a host's origin: CSS urls are relative to the stylesheet.
  base: './',
  plugins: [noDefaultWasm(), fontFiles()],
  css: { postcss: { plugins: [skrivScope()] } },
  build: {
    target: 'es2023',
    outDir: 'dist',
    emptyOutDir: true,
    assetsDir: 'assets',
    // No inlined font or image: every file is a file in dist/, found beside the stylesheet.
    assetsInlineLimit: 0,
    cssCodeSplit: false,
    lib: {
      entry: {
        skriv: here('src/skriv.ts'),
        'proofing-worker': here('../app/src/proofing/worker.ts'),
      },
      formats: ['es'],
      fileName: (_format, name) => `${name}.js`,
      cssFileName: 'skriv',
    },
    rollupOptions: {
      output: { chunkFileNames: 'chunks/[name]-[hash].js' },
    },
  },
})
