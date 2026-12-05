// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Copy what the app serves but doesn't own into public/: the layout fonts
// (crates/layout/fonts, the exact files the engine lays out with) and the
// generated corpus as samples.

import { spawnSync } from 'node:child_process'
import { copyFileSync, existsSync, mkdirSync, readdirSync, writeFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'

const app = join(dirname(fileURLToPath(import.meta.url)), '..')
const root = join(app, '../..')

const fonts = join(root, 'crates/layout/fonts')
const out = join(app, 'public/fonts')
mkdirSync(out, { recursive: true })
const ttf = existsSync(fonts) ? readdirSync(fonts).filter((f) => f.endsWith('.ttf')) : []
if (ttf.length === 0) {
  console.error('No fonts in crates/layout/fonts: run crates/layout/fetch-fonts.sh first.')
  process.exit(1)
}
for (const f of ttf) copyFileSync(join(fonts, f), join(out, f))

// The spelling dictionaries (Danish and English, Hunspell format) with their
// READMEs, which carry the licences. Without them the app still runs, with
// spell checking unavailable. en_GB is not shipped: it is LGPL (ADR 0009).
const dictSrc = join(root, 'crates/proofing/dicts')
const dictOut = join(app, 'public/dicts')
const DICTS = [
  'da_DK.aff',
  'da_DK.dic',
  'README_da_DK.txt',
  'en_US.aff',
  'en_US.dic',
  'README_en_US.txt',
]
let dicts = 0
if (DICTS.every((f) => existsSync(join(dictSrc, f)))) {
  mkdirSync(dictOut, { recursive: true })
  for (const f of DICTS) copyFileSync(join(dictSrc, f), join(dictOut, f))
  dicts = DICTS.length
} else {
  console.warn(
    'No dictionaries in crates/proofing/dicts: run crates/proofing/fetch-dicts.sh for spell checking.',
  )
}

const corpus = join(root, 'fidelity/corpus/generated')
const samples = join(app, 'public/samples')
mkdirSync(samples, { recursive: true })
const odt = readdirSync(corpus).filter((f) => f.endsWith('.odt'))
for (const f of odt) copyFileSync(join(corpus, f), join(samples, f))
writeFileSync(join(samples, 'index.json'), JSON.stringify(odt.sort()))

// The long samples (`large/`) are generated, not committed: the corpus letter
// repeated, by an example of the editor crate (no LibreOffice involved). The
// tests that open them (find, clipboard and print timings, the perf script)
// need it; without cargo they are skipped or fail on open, and say so here.
const big = join(samples, 'large/letter-100.odt')
if (!existsSync(big)) {
  const run = spawnSync(
    'cargo',
    ['run', '--quiet', '--release', '-p', 'skriv-editor', '--example', 'gen_letter'],
    { cwd: root, stdio: 'inherit', env: { ...process.env, CARGO_INCREMENTAL: '0' } },
  )
  if (run.status !== 0)
    console.warn(`Could not generate ${big} (needs cargo); tests that open it will fail.`)
}

console.log(`assets: ${ttf.length} fonts, ${odt.length} samples, ${dicts} dictionary files`)
