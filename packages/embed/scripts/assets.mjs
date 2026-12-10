// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Put into dist/ what the bundle loads at run time and `vite build` does
// not make, under the names the code asks for (all addressed from
// `assetBase`): the core's wasm, the Word module's wasm and the proofing wasm, the layout fonts
// (crates/layout/fonts, the exact files the engine lays out with) and the
// spelling dictionaries (crates/proofing/dicts, fetched by
// crates/proofing/fetch-dicts.sh) with their licence READMEs.

import { copyFileSync, existsSync, mkdirSync, readdirSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'

const pkg = join(dirname(fileURLToPath(import.meta.url)), '..')
const root = join(pkg, '../..')
const dist = join(pkg, 'dist')

function need(path, how) {
  if (!existsSync(path)) {
    console.error(`@skriv/embed: ${path} is missing: ${how}`)
    process.exit(1)
  }
  return path
}

copyFileSync(
  need(join(root, 'packages/core/pkg/skriv_wasm_bg.wasm'), 'pnpm --filter @skriv/core build'),
  join(dist, 'skriv_wasm_bg.wasm'),
)
copyFileSync(
  need(join(root, 'packages/docx/pkg/skriv_docx_wasm_bg.wasm'), 'pnpm --filter @skriv/docx build'),
  join(dist, 'skriv_docx_wasm_bg.wasm'),
)
copyFileSync(
  need(
    join(root, 'packages/proofing/pkg/skriv_proofing_wasm_bg.wasm'),
    'pnpm --filter @skriv/proofing build',
  ),
  join(dist, 'skriv_proofing_wasm_bg.wasm'),
)

const fonts = need(join(root, 'crates/layout/fonts'), 'crates/layout/fetch-fonts.sh')
mkdirSync(join(dist, 'fonts'), { recursive: true })
const ttf = readdirSync(fonts).filter((f) => f.endsWith('.ttf'))
if (ttf.length === 0) {
  console.error('@skriv/embed: no fonts in crates/layout/fonts: run crates/layout/fetch-fonts.sh')
  process.exit(1)
}
for (const f of ttf) copyFileSync(join(fonts, f), join(dist, 'fonts', f))

// en_GB is not shipped: it is LGPL (ADR 0009).
const dicts = need(join(root, 'crates/proofing/dicts'), 'crates/proofing/fetch-dicts.sh')
const DICTS = [
  'da_DK.aff',
  'da_DK.dic',
  'README_da_DK.txt',
  'en_US.aff',
  'en_US.dic',
  'README_en_US.txt',
]
mkdirSync(join(dist, 'dicts'), { recursive: true })
for (const f of DICTS)
  copyFileSync(need(join(dicts, f), 'crates/proofing/fetch-dicts.sh'), join(dist, 'dicts', f))

console.log(
  `@skriv/embed: dist has ${ttf.length} fonts, ${DICTS.length} dictionary files, three wasm`,
)
