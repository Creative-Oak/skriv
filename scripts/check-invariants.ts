// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

/**
 * Repository-wide executable invariants replacing prose rules in AGENTS.md.
 *
 * Runs in <1s with zero external services (no Rust build or browser required).
 */

import { readdirSync, readFileSync, statSync } from 'node:fs'
import { join, relative } from 'node:path'

const ROOT = join(import.meta.dirname, '..')
const errors: string[] = []

const SKIP_DIRS = new Set([
  'node_modules',
  'target',
  'dist',
  'pkg',
  '.git',
  '.fallow',
  'playwright-report',
  'test-results',
  'public',
])

function walk(dir: string, exts: Set<string>, out: string[] = []): string[] {
  for (const name of readdirSync(dir)) {
    if (SKIP_DIRS.has(name)) continue
    const full = join(dir, name)
    const st = statSync(full)
    if (st.isDirectory()) walk(full, exts, out)
    else if ([...exts].some((ext) => name.endsWith(ext))) out.push(full)
  }
  return out
}

// 1. Every Rust and TypeScript source file under crates/ and packages/ must carry the MPL-2.0 header
//    (except packages/embed/src/contract.ts, copied verbatim from Birk's docs contract).
{
  const EXEMPT = new Set(['packages/embed/src/contract.ts'])
  const files = [
    ...walk(join(ROOT, 'crates'), new Set(['.rs'])),
    ...walk(join(ROOT, 'packages'), new Set(['.ts'])),
  ]
  for (const file of files) {
    const rel = relative(ROOT, file)
    if (EXEMPT.has(rel) || rel.endsWith('.d.ts')) continue
    const head = readFileSync(file, 'utf8').slice(0, 260)
    if (!head.includes('Mozilla Public') || !head.includes('MPL/2.0')) {
      errors.push(`${rel}: missing 3-line MPL-2.0 licence header`)
    }
  }
}

// 2. Vite embed plugin invariant: packages/embed/vite.config.ts rewrites the exact Worker literal in proofing/client.ts.
{
  const clientPath = 'packages/app/src/proofing/client.ts'
  const text = readFileSync(join(ROOT, clientPath), 'utf8')
  const literal = "new Worker(new URL('./worker.ts', import.meta.url), { type: 'module' })"
  if (!text.includes(literal)) {
    errors.push(
      `${clientPath}: must preserve exact literal \`${literal}\` (matched by packages/embed/vite.config.ts)`,
    )
  }
}

// 3. No rejected Phase-0 spike crates/deps (automerge, lingua, whatlang) in crates/*/Cargo.toml,
//    and crates/wasm must keep `default = []` so DOCX stays lazily loaded in @skriv/docx.
{
  const cratesDir = join(ROOT, 'crates')
  for (const name of readdirSync(cratesDir)) {
    const manifest = join(cratesDir, name, 'Cargo.toml')
    let text: string
    try {
      text = readFileSync(manifest, 'utf8')
    } catch {
      continue
    }
    for (const banned of ['automerge', 'lingua', 'whatlang']) {
      if (new RegExp(`^${banned}\\s*=`, 'm').test(text)) {
        errors.push(`crates/${name}/Cargo.toml: banned rejected-spike dependency "${banned}"`)
      }
    }
  }
  const wasmToml = readFileSync(join(ROOT, 'crates/wasm/Cargo.toml'), 'utf8')
  if (!/^default\s*=\s*\[\s*\]/m.test(wasmToml)) {
    errors.push(
      'crates/wasm/Cargo.toml: must keep `default = []` so DOCX stays lazy in @skriv/docx',
    )
  }
}

// 4. CSS invariants: no `:where()` on interactive elements (loses to reset.css `(0,1,1)`),
//    and no bare `#st-lang`/`#st-format`/`#st-mode` IDs (embed mode prefixes IDs with `skN-`).
{
  const cssPath = 'packages/app/src/style.css'
  const css = readFileSync(join(ROOT, cssPath), 'utf8')
  const lines = css.split(/\r?\n/)
  lines.forEach((line, i) => {
    if (/:where\([^)]*\b(button|input|select|textarea)\b/i.test(line)) {
      errors.push(
        `${cssPath}:${i + 1}: do not wrap button/input rules in :where() (loses to reset.css 0,1,1)`,
      )
    }
    if (/(^|[\s,(])#(st-lang|st-format|st-mode)\b/.test(line)) {
      errors.push(
        `${cssPath}:${i + 1}: use [id$="..."] instead of bare #st-* ID selector (embed prefixes IDs)`,
      )
    }
  })
}

// 5. Security: never pass image/svg+xml to URL.createObjectURL (same-origin XSS).
{
  const coreTs = readFileSync(join(ROOT, 'packages/app/src/core.ts'), 'utf8')
  if (!coreTs.includes('data:image/svg+xml;base64,')) {
    errors.push(
      'packages/app/src/core.ts: SVG images must be encoded as opaque-origin data:image/svg+xml;base64, URLs',
    )
  }
}

// 6. Modals must go through bindModal (dialog.ts) instead of hand-rolled showModal().
{
  const ALLOWED_SHOW_MODAL = new Set([
    'packages/app/src/dialog.ts',
    'packages/app/src/palette.ts',
    'packages/app/src/versions.ts',
  ])
  for (const file of walk(join(ROOT, 'packages/app/src'), new Set(['.ts']))) {
    const rel = relative(ROOT, file)
    if (ALLOWED_SHOW_MODAL.has(rel) || rel.endsWith('.test.ts')) continue
    const text = readFileSync(file, 'utf8')
    if (text.includes('.showModal(')) {
      errors.push(`${rel}: use bindModal() from dialog.ts instead of calling showModal() directly`)
    }
  }
}

// 7. Performance: tooltip.ts must never observe #doc text-run mutations without filtering.
{
  const tipPath = 'packages/app/src/tooltip.ts'
  const tip = readFileSync(join(ROOT, tipPath), 'utf8')
  if (tip.includes('observe(scope.root') && !tip.includes('docEl')) {
    errors.push(`${tipPath}: do not observe scope.root mutations without skipping #doc`)
  }
}

if (errors.length > 0) {
  console.error(`check-invariants: ${errors.length} violation(s):`)
  for (const err of errors) console.error(`  - ${err}`)
  process.exit(1)
}
console.log('check-invariants: ok')
