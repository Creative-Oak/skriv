// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// What dist/ weighs: the total, and the main files raw, gzipped and brotli'd.

import { readdirSync, readFileSync, statSync } from 'node:fs'
import { dirname, join, relative } from 'node:path'
import { fileURLToPath } from 'node:url'
import { brotliCompressSync, gzipSync } from 'node:zlib'

const dist = join(dirname(fileURLToPath(import.meta.url)), '../dist')

function walk(dir, out = []) {
  for (const n of readdirSync(dir)) {
    const f = join(dir, n)
    if (statSync(f).isDirectory()) walk(f, out)
    else out.push(f)
  }
  return out
}

const kb = (n) => `${(n / 1024).toFixed(1)} KB`
const files = walk(dist)
const total = files.reduce((s, f) => s + statSync(f).size, 0)
console.log(`dist total: ${files.length} files, ${total} bytes (${kb(total)})`)
const own = files.filter((f) => !/[\\/](fonts|dicts)[\\/]/.test(f))
console.log(
  `  of which fonts and dictionaries: ${total - own.reduce((s, f) => s + statSync(f).size, 0)} bytes; the rest ${own.reduce((s, f) => s + statSync(f).size, 0)} bytes`,
)
const rows = files
  .filter((f) => /\.(js|css|wasm)$/.test(f))
  .sort((a, b) => statSync(b).size - statSync(a).size)
for (const f of rows) {
  const raw = readFileSync(f)
  const gz = gzipSync(raw, { level: 9 }).length
  const br = brotliCompressSync(raw).length
  console.log(
    `${relative(dist, f).padEnd(44)} ${String(raw.length).padStart(9)} raw  ${String(gz).padStart(8)} gzip  ${String(br).padStart(8)} brotli`,
  )
}
const all = files.filter((f) => /\.(js|css|wasm)$/.test(f))
const gz = all.reduce((s, f) => s + gzipSync(readFileSync(f), { level: 9 }).length, 0)
console.log(`code, styles and wasm together, gzipped: ${gz} bytes (${kb(gz)})`)
