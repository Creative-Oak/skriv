// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// What `pnpm --filter @skriv/embed build` needs and a fresh checkout lacks
// (it is all generated or fetched, none of it committed): the three wasm
// builds, the layout fonts and the dictionaries. Each is made only if it is
// not there, so a rebuild of the bundle alone is quick; delete a `pkg/` to
// build that wasm again. Needs the Rust toolchain with
// wasm32-unknown-unknown and wasm-bindgen-cli (see packages/core/build.sh),
// and, for the fonts and dictionaries, what their scripts say.

import { execFileSync } from 'node:child_process'
import { existsSync, readdirSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'

const root = join(dirname(fileURLToPath(import.meta.url)), '../../..')

function run(cmd, args) {
  execFileSync(cmd, args, { cwd: root, stdio: 'inherit' })
}

for (const [name, file] of [
  ['@skriv/core', 'packages/core/pkg/skriv_wasm_bg.wasm'],
  ['@skriv/docx', 'packages/docx/pkg/skriv_docx_wasm_bg.wasm'],
  ['@skriv/proofing', 'packages/proofing/pkg/skriv_proofing_wasm_bg.wasm'],
]) {
  if (!existsSync(join(root, file))) run('pnpm', ['--filter', name, 'build'])
}

const fonts = join(root, 'crates/layout/fonts')
if (!existsSync(fonts) || !readdirSync(fonts).some((f) => f.endsWith('.ttf'))) {
  // The machine's own Liberation fonts, if they are the pinned build; else
  // the pinned package, downloaded (a Docker image's or CI runner's may differ).
  try {
    run('sh', ['crates/layout/fetch-fonts.sh'])
  } catch {
    run('sh', ['crates/layout/fetch-fonts.sh', '--deb'])
  }
}
if (!existsSync(join(root, 'crates/proofing/dicts/da_DK.dic')))
  run('sh', ['crates/proofing/fetch-dicts.sh'])
