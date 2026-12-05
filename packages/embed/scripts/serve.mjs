// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// A static server for the embed's tests and demo: dist/ under /skriv/ (and,
// to tell an `assetBase` that is used from one that merely happens to work,
// again under /alt/skriv/), the host test page under /, and documents to open
// under /files/. Not shipped. `node scripts/serve.mjs [port]`.

import { createReadStream, existsSync, statSync } from 'node:fs'
import { createServer } from 'node:http'
import { dirname, extname, join, normalize } from 'node:path'
import { fileURLToPath } from 'node:url'

const pkg = join(dirname(fileURLToPath(import.meta.url)), '..')
const root = join(pkg, '../..')
const port = Number(process.argv[2] ?? process.env.SKRIV_E2E_PORT ?? 5591)

const mounts = [
  ['/skriv/', join(pkg, 'dist')],
  ['/alt/skriv/', join(pkg, 'dist')],
  ['/files/odt/', join(root, 'fidelity/corpus/generated')],
  ['/files/docx/', join(root, 'crates/docx/tests/fixtures')],
  ['/', join(pkg, 'demo')],
]

const types = {
  '.html': 'text/html; charset=utf-8',
  '.js': 'text/javascript; charset=utf-8',
  '.css': 'text/css; charset=utf-8',
  '.wasm': 'application/wasm',
  '.ttf': 'font/ttf',
  '.woff2': 'font/woff2',
  '.woff': 'font/woff',
  '.json': 'application/json',
  '.txt': 'text/plain; charset=utf-8',
  '.odt': 'application/vnd.oasis.opendocument.text',
  '.docx': 'application/vnd.openxmlformats-officedocument.wordprocessingml.document',
}

createServer((req, res) => {
  const path = decodeURIComponent(new URL(req.url ?? '/', 'http://x').pathname)
  for (const [prefix, dir] of mounts) {
    if (!path.startsWith(prefix)) continue
    const file = normalize(join(dir, path.slice(prefix.length) || 'host.html'))
    if (!file.startsWith(dir) || !existsSync(file) || !statSync(file).isFile()) continue
    res.writeHead(200, {
      'content-type': types[extname(file)] ?? 'application/octet-stream',
      'cache-control': 'no-store',
    })
    createReadStream(file).pipe(res)
    return
  }
  res.writeHead(404, { 'content-type': 'text/plain' })
  res.end(`not found: ${path}`)
}).listen(port, () => console.log(`skriv embed test server on http://localhost:${port}`))
