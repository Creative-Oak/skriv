// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Word documents for the browser (published as `@skriv/docx`).
//!
//! The editor core (`skriv-wasm`, `@skriv/core`) works on ODT only. This
//! module is the other half, loaded when a DOCX is opened or written, and
//! never otherwise: bytes in, bytes out, no state. The core keeps the DOCX a
//! document was read from (`Session::origin_docx`) so that writing it back
//! carries over every part skriv does not edit.

use wasm_bindgen::prelude::*;

/// Whether `bytes` is a Word document (and not an ODT).
#[wasm_bindgen]
pub fn is_docx(bytes: &[u8]) -> bool {
    skriv_docx::sniff(bytes) == Some(skriv_docx::Format::Docx)
}

/// The ODT the editor reads a Word document through. Deterministic: a
/// snapshot of edits made to it still fits the next time it is made.
#[wasm_bindgen]
pub fn docx_to_odt(docx: &[u8]) -> Result<Vec<u8>, JsError> {
    skriv_docx::docx_to_odt(docx)
        .map(|c| c.odt)
        .map_err(|e| JsError::new(&e.to_string()))
}

/// What reading a Word document gave: the ODT, and one line for each thing
/// in the file that the editor has no place for (so the app can say what a
/// save would drop).
#[wasm_bindgen]
pub struct DocxImport {
    odt: Vec<u8>,
    notes: Vec<String>,
}

#[wasm_bindgen]
impl DocxImport {
    /// The ODT, as `docx_to_odt` returns it.
    #[wasm_bindgen(getter)]
    pub fn odt(&self) -> Vec<u8> {
        self.odt.clone()
    }

    /// What was left out or approximated, one line each; empty if nothing.
    #[wasm_bindgen(getter)]
    pub fn notes(&self) -> Vec<String> {
        self.notes.clone()
    }
}

/// Like `docx_to_odt`, with the notes about what the file holds that the
/// editor cannot keep.
#[wasm_bindgen]
pub fn docx_to_odt_with_notes(docx: &[u8]) -> Result<DocxImport, JsError> {
    skriv_docx::docx_to_odt(docx)
        .map(|c| DocxImport {
            odt: c.odt,
            notes: c.notes,
        })
        .map_err(|e| JsError::new(&e.to_string()))
}

/// The Word document for an ODT the editor saved. `origin` is the DOCX the
/// document was opened from (empty if it was not): its parts that skriv does
/// not edit are kept.
#[wasm_bindgen]
pub fn odt_to_docx(odt: &[u8], origin: &[u8]) -> Result<Vec<u8>, JsError> {
    skriv_docx::odt_to_docx(odt, (!origin.is_empty()).then_some(origin))
        .map_err(|e| JsError::new(&e.to_string()))
}
