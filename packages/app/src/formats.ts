// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// The file formats the app opens and saves: ODT and DOCX (ADR 0011). The
// core reads both into one model; this says which file types the pickers
// take, what a format is called, and how to get a session's bytes in one.

import type { Session } from '@skriv/core'
import { docx, loadDocx } from './docx'

export type Format = 'odt' | 'docx'

const MIME: Record<Format, string> = {
  odt: 'application/vnd.oasis.opendocument.text',
  docx: 'application/vnd.openxmlformats-officedocument.wordprocessingml.document',
}

/** What the file pickers offer when opening. */
export const OPEN_TYPES = [
  {
    description: 'Dokumenter (ODT og Word)',
    accept: { [MIME.odt]: ['.odt'], [MIME.docx]: ['.docx'] },
  },
]

/** The format a file name says, or null when it is neither. */
export function formatOf(name: string): Format | null {
  if (/\.odt$/i.test(name)) return 'odt'
  if (/\.docx$/i.test(name)) return 'docx'
  return null
}

export const mimeOf = (f: Format): string => MIME[f]

export const formatLabel = (f: Format): string =>
  f === 'docx' ? 'Word-dokument (.docx)' : 'ODF-tekst (.odt)'

/** The title a file name gives: its name without the extension. */
export const stem = (name: string): string => name.replace(/\.(odt|docx)$/i, '')

/** The name with the extension of `f` instead of its own. */
export function withExtension(name: string, f: Format): string {
  return `${stem(name)}.${f}`
}

/** The format the open document is saved in by default: the one it was opened in. */
export function nativeFormat(session: Session, fileName: string): Format {
  if (session.origin_format() === 'docx') return 'docx'
  // A copy restored from the browser is the model as ODT; the name still
  // says what the person opened.
  return formatOf(fileName) ?? 'odt'
}

/**
 * The document as bytes in a format: the ODT the editor saves, and the
 * DOCX made from it where that is wanted. The ODT is also what the
 * browser copy keeps, so both are returned.
 */
export function bytesIn(session: Session, f: Format): { odt: Uint8Array; out: Uint8Array } {
  const odt = session.save()
  return { odt, out: f === 'docx' ? docx().odt_to_docx(odt, session.origin_docx()) : odt }
}

/** Load what writing `f` needs (the Word module): await it before `bytesIn`. */
export async function prepareFormat(f: Format): Promise<void> {
  if (f === 'docx') await loadDocx()
}
