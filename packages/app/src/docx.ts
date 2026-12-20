// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Word documents (ADR 0011) live in a wasm of their own (`@skriv/docx`,
// crates/docx-wasm): the core reads and writes ODT only, and is handed the
// ODT that a DOCX is read through. This module loads that wasm the first
// time a DOCX is opened or written, and never for a page that only edits
// ODT. Loaded once per page (the wasm module is shared, it holds no state).

import type * as Docx from '@skriv/docx'
import { CoreCrashed, isTrap } from './crash'

type Lib = typeof Docx

/** Newer builds of the module report what the import changed; older ones lack it. */
type WithNotes = (bytes: Uint8Array) => { odt: Uint8Array; notes: string[]; free?: () => void }

let lib: Lib | null = null
let loading: Promise<Lib> | null = null
let wasmUrl: string | URL | undefined

/** Where the bundler did not put the wasm (the embed gives it from `assetBase`). */
export function configureDocx(wasm: string | URL | undefined): void {
  wasmUrl = wasm
}

/** The Word module, loaded (once). */
export function loadDocx(): Promise<Lib> {
  if (lib) return Promise.resolve(lib)
  loading ??= (async () => {
    const m = await import('@skriv/docx')
    await (wasmUrl ? m.default({ module_or_path: wasmUrl }) : m.default())
    lib = m
    return m
  })().catch((e: unknown) => {
    loading = null
    throw new Error(`Could not load Word document support: ${String(e)}`)
  })
  return loading
}

/**
 * A call into the Word module. If it traps (a Rust panic: the module is built
 * to abort) the module is let go of, so the next use loads it again, and the
 * caller gets an error it can show. The module holds no state, so a document
 * is never at risk from it.
 */
function guard<T>(fn: (m: Lib) => T): T {
  if (!lib) throw new Error('skriv: the Word module is not loaded')
  const m = lib
  try {
    return fn(m)
  } catch (e) {
    if (!isTrap(e)) throw e
    let why = e instanceof Error ? e.message : String(e)
    try {
      const p = (m as { last_panic?: () => string | undefined }).last_panic?.()
      if (p) why = `${p} (${why})`
    } catch {
      // The record is a convenience.
    }
    console.error('skriv: the Word module trapped:', why, e)
    lib = null
    loading = null
    throw new CoreCrashed(`The Word module encountered an error (${why}). Please try again.`)
  }
}

/** The ODT a Word document is read through, and what the import left out or changed (if the module says). */
export function docxToOdt(bytes: Uint8Array): { odt: Uint8Array; notes: string[] } {
  return guard((m) => {
    const withNotes = (m as { docx_to_odt_with_notes?: WithNotes }).docx_to_odt_with_notes
    if (typeof withNotes === 'function') {
      const r = withNotes(bytes)
      try {
        return { odt: r.odt, notes: Array.from(r.notes) }
      } finally {
        r.free?.()
      }
    }
    return { odt: m.docx_to_odt(bytes), notes: [] }
  })
}

/** The Word document for an ODT the editor saved; `origin` is the DOCX it was opened from (or empty). */
export function odtToDocx(odt: Uint8Array, origin: Uint8Array): Uint8Array {
  return guard((m) => m.odt_to_docx(odt, origin))
}

/**
 * Whether `bytes` is a Word document and not an ODT, without loading
 * anything: the zip's own file list (the central directory at the end) has
 * `word/document.xml`, or `[Content_Types].xml` without ODF's `mimetype`.
 */
export function isDocx(bytes: Uint8Array): boolean {
  if (bytes.length < 22 || bytes[0] !== 0x50 || bytes[1] !== 0x4b) return false
  const v = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength)
  // The end of central directory record: the last 22..65557 bytes.
  let eocd = -1
  for (let i = bytes.length - 22; i >= Math.max(0, bytes.length - 22 - 0xffff); i--) {
    if (v.getUint32(i, true) === 0x06054b50) {
      eocd = i
      break
    }
  }
  if (eocd < 0) return false
  const count = v.getUint16(eocd + 10, true)
  let p = v.getUint32(eocd + 16, true)
  const names = new Set<string>()
  const td = new TextDecoder()
  for (let n = 0; n < count && p + 46 <= bytes.length; n++) {
    if (v.getUint32(p, true) !== 0x02014b50) break
    const len = v.getUint16(p + 28, true)
    names.add(td.decode(bytes.subarray(p + 46, p + 46 + len)))
    p += 46 + len + v.getUint16(p + 30, true) + v.getUint16(p + 32, true)
  }
  if (names.has('mimetype')) return false
  return names.has('word/document.xml') || names.has('[Content_Types].xml')
}
