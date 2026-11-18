// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Time to first page on a cold load, throttled like DevTools' "Fast 3G"
// (1.6 Mbit/s down, 750 kbit/s up, 150 ms round trip), from a build in a
// directory: `node scripts/load.mjs <dist> [gzip|br] [runs]`.
//
// The directory is served by a small static server standing in for a real
// host: `br` and `gzip` give it the encoding a CDN would (a precompressed
// `.br` or `.gz` next to the file if there is one, else compressed once and
// kept in memory), so compression costs no time while measuring. Cache is
// off. The marker is the first text run drawn on a page of the municipal
// letter; fonts, wasm and the document are all fetched by then.

import { existsSync, readFileSync } from 'node:fs'
import { createServer } from 'node:http'
import { extname, join, normalize } from 'node:path'
import { brotliCompressSync, constants, gzipSync } from 'node:zlib'
import { chromium } from '@playwright/test'

const dir = process.argv[2]
const enc = process.argv[3] ?? 'br'
const runs = Number(process.argv[4] ?? 5)
if (!dir) throw new Error('usage: node scripts/load.mjs <dist> [gzip|br] [runs]')

const TYPES = {
  '.html': 'text/html',
  '.js': 'text/javascript',
  '.css': 'text/css',
  '.wasm': 'application/wasm',
  '.ttf': 'font/ttf',
  '.json': 'application/json',
  '.odt': 'application/vnd.oasis.opendocument.text',
  '.aff': 'text/plain',
  '.dic': 'text/plain',
  '.txt': 'text/plain',
}
const cache = new Map()
const compressible = new Set(['.html', '.js', '.css', '.wasm', '.ttf', '.json', '.aff', '.dic'])
let served = []

const server = createServer((req, res) => {
  let path = normalize(decodeURIComponent(new URL(req.url, 'http://x').pathname))
  if (path.endsWith('/')) path += 'index.html'
  const file = join(dir, path)
  if (!file.startsWith(dir) || !existsSync(file)) {
    res.writeHead(404).end()
    return
  }
  const ext = extname(file)
  const headers = {
    'content-type': TYPES[ext] ?? 'application/octet-stream',
    'cache-control': 'no-store',
  }
  let body
  if (compressible.has(ext)) {
    const ext2 = enc === 'br' ? '.br' : '.gz'
    if (existsSync(file + ext2)) {
      body = readFileSync(file + ext2)
    } else if (cache.has(file)) {
      body = cache.get(file)
    } else {
      const raw = readFileSync(file)
      body =
        enc === 'br'
          ? brotliCompressSync(raw, { params: { [constants.BROTLI_PARAM_QUALITY]: 11 } })
          : gzipSync(raw, { level: 9 })
      cache.set(file, body)
    }
    headers['content-encoding'] = enc === 'br' ? 'br' : 'gzip'
  } else body = readFileSync(file)
  served.push([path, body.length])
  res.writeHead(200, { ...headers, 'content-length': body.length }).end(body)
})
await new Promise((r) => server.listen(0, r))
const url = `http://localhost:${server.address().port}/`

const browser = await chromium.launch()
const times = []
let bytes = 0
for (let i = 0; i < runs + 1; i++) {
  served = []
  const ctx = await browser.newContext({ viewport: { width: 1280, height: 900 } })
  const page = await ctx.newPage()
  const cdp = await ctx.newCDPSession(page)
  await cdp.send('Network.enable')
  await cdp.send('Network.setCacheDisabled', { cacheDisabled: true })
  await cdp.send('Network.emulateNetworkConditions', {
    offline: false,
    latency: 150,
    downloadThroughput: (1.6 * 1024 * 1024) / 8,
    uploadThroughput: (750 * 1024) / 8,
  })
  const t0 = Date.now()
  await page.goto(`${url}?doc=samples/danish-municipal-letter.odt`, { waitUntil: 'commit' })
  await page.waitForSelector('.flow .r', { timeout: 120_000 })
  const ms = Date.now() - t0
  // Anything fetched twice shows up here.
  const first = served.filter(([p]) => !p.includes('/dicts/'))
  if (i > 0) {
    times.push(ms)
    bytes = first.reduce((a, [, n]) => a + n, 0)
    if (i === 1) {
      const dup = first.map(([p]) => p).filter((p, j, a) => a.indexOf(p) !== j)
      console.error('requests:', first.map(([p, n]) => `${p} ${n}`).join(', '))
      if (dup.length) console.error('FETCHED TWICE:', dup.join(', '))
    }
  }
  await ctx.close()
}
await browser.close()
server.close()
times.sort((a, b) => a - b)
console.log(
  JSON.stringify({
    dir,
    enc,
    medianMs: times[Math.floor(times.length / 2)],
    minMs: times[0],
    maxMs: times[times.length - 1],
    transferredBytesBeforeFirstPage: bytes,
  }),
)
