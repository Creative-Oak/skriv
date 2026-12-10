// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import { readdirSync, readFileSync, statSync, writeFileSync } from 'node:fs'
import { extname, join } from 'node:path'
import { brotliCompressSync, constants, gzipSync } from 'node:zlib'
import { defineConfig, type Plugin } from 'vite'
import skrivScope from './scripts/css-scope.mjs'

/**
 * The one layout face (of eight) that virtually every document needs: the
 * generated corpus and the municipal letter all use Liberation Serif
 * Regular. The others are fetched when the document turns out to use them
 * (`Fonts` in `src/core.ts`), so preloading them would be bytes spent on
 * nothing for most documents.
 */
const FONTS = ['LiberationSerif-Regular.ttf']

/**
 * Start the big downloads (the core's wasm, then the common font) from the
 * HTML itself, before the script that asks for them has been fetched and
 * run. `fetch()` finds the preloaded responses: `crossorigin` makes the
 * preload a same-origin CORS request with credentials like theirs.
 */
function preload(): Plugin {
  let base = '/'
  return {
    name: 'skriv-preload',
    configResolved: (c) => {
      base = c.base
    },
    transformIndexHtml: {
      order: 'post',
      handler(_html, ctx) {
        const wasm = Object.keys(ctx.bundle ?? {}).find((f) => /skriv_wasm_bg.*\.wasm$/.test(f))
        if (!wasm) return []
        const href = [`${base}${wasm}`, ...FONTS.map((f) => `${base}fonts/${f}`)]
        return href.map((h) => ({
          tag: 'link',
          attrs: { rel: 'preload', as: 'fetch', href: h, crossorigin: '' },
          injectTo: 'head-prepend' as const,
        }))
      },
    },
  }
}

/**
 * Write `.br` and `.gz` next to every file worth compressing when
 * `SKRIV_PRECOMPRESS=1`, so a static host that serves precompressed files
 * (nginx `brotli_static` and `gzip_static`, Caddy `precompressed`, most CDNs)
 * sends the best encoding with no per-request cost. The wasm goes from 5 MB to
 * 1.4 MB over the wire. `.woff2` (already Brotli-compressed) and `samples/`
 * (demo/test corpus files) are excluded.
 */
function precompress(): Plugin {
  const types = new Set(['.wasm', '.js', '.css', '.html', '.ttf', '.json', '.dic', '.aff', '.svg'])
  let out = 'dist'
  const walk = (dir: string, files: string[] = []): string[] => {
    for (const name of readdirSync(dir)) {
      if (dir === out && name === 'samples') continue
      const f = join(dir, name)
      const ext = extname(f)
      if (statSync(f).isDirectory()) walk(f, files)
      else if (ext !== '.woff2' && types.has(ext) && statSync(f).size > 1024) files.push(f)
    }
    return files
  }
  return {
    name: 'skriv-precompress',
    apply: 'build',
    configResolved: (c) => {
      out = c.build.outDir
    },
    closeBundle: {
      order: 'post',
      handler() {
        for (const f of walk(out)) {
          const raw = readFileSync(f)
          writeFileSync(
            `${f}.br`,
            brotliCompressSync(raw, {
              params: {
                [constants.BROTLI_PARAM_QUALITY]: 11,
                [constants.BROTLI_PARAM_LGWIN]: 24,
                [constants.BROTLI_PARAM_SIZE_HINT]: raw.length,
              },
            }),
          )
          writeFileSync(`${f}.gz`, gzipSync(raw, { level: 9 }))
        }
      },
    },
  }
}

export default defineConfig({
  build: { target: 'es2023' },
  // The proofing worker imports wasm: it needs modules, not a classic script.
  worker: { format: 'es' },
  plugins: [preload(), ...(process.env.SKRIV_PRECOMPRESS === '1' ? [precompress()] : [])],
  // The stylesheets are written for a page of their own and scoped to the editor's root here.
  css: { postcss: { plugins: [skrivScope()] } },
  server: { port: 5190 },
})
