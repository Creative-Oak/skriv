// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Put into dist/ what the bundle loads at run time and `vite build` does
// not make, under the names the code asks for (all addressed from
// `assetBase`): the core's wasm, the Word module's wasm and the proofing wasm.

import { copyFileSync, existsSync } from 'node:fs'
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
