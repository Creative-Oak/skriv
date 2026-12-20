// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The fonts skriv lays out with. They are input, not part of the binary:
//! the paginator gets their bytes at runtime ([`crate::engine::Paginator::new`]),
//! so the web build loads the same files the browser draws with, and new
//! families (metric-compatible stand-ins for Calibri and Cambria) are data.
//!
//! Today: Liberation 2.1.5 (SIL OFL 1.1), metric-compatible with Times New
//! Roman and Arial. `crates/layout/fetch-fonts.sh` puts them in
//! `crates/layout/fonts`; `fonts.sha256` pins the exact files, because
//! layout (and so every layout hash) depends on the font bytes.

/// The font files, in the order they are registered (groups of 4: Regular,
/// Bold, Italic, BoldItalic).
pub const FILES: &[&str] = &[
    "LiberationSerif-Regular.ttf",
    "LiberationSerif-Bold.ttf",
    "LiberationSerif-Italic.ttf",
    "LiberationSerif-BoldItalic.ttf",
    "LiberationSans-Regular.ttf",
    "LiberationSans-Bold.ttf",
    "LiberationSans-Italic.ttf",
    "LiberationSans-BoldItalic.ttf",
    "LiberationMono-Regular.ttf",
    "LiberationMono-Bold.ttf",
    "LiberationMono-Italic.ttf",
    "LiberationMono-BoldItalic.ttf",
    "Carlito-Regular.ttf",
    "Carlito-Bold.ttf",
    "Carlito-Italic.ttf",
    "Carlito-BoldItalic.ttf",
    "Caladea-Regular.ttf",
    "Caladea-Bold.ttf",
    "Caladea-Italic.ttf",
    "Caladea-BoldItalic.ttf",
];

/// Total number of registered font face files.
pub const COUNT: usize = FILES.len();

/// The index in [`FILES`] of the face for a layout family name (as
/// [`family_for`] gives it), weight and slant.
pub fn face_index(family: &str, bold: bool, italic: bool) -> usize {
    let base = match family {
        "Liberation Sans" => 4,
        "Liberation Mono" => 8,
        "Carlito" => 12,
        "Caladea" => 16,
        _ => 0,
    };
    base + usize::from(bold) + 2 * usize::from(italic)
}

/// The index in [`FILES`] of a font file by name.
pub fn face_of_file(name: &str) -> Option<usize> {
    FILES.iter().position(|f| *f == name)
}

/// Map an ODF/DOCX font name to one of our bundled metric-compatible families.
pub fn family_for(odf_name: &str) -> &'static str {
    let n = odf_name.to_ascii_lowercase();
    if [
        "mono",
        "courier",
        "consolas",
        "menlo",
        "fira code",
        "jetbrains",
        "inconsolata",
        "source code",
    ]
    .iter()
    .any(|k| n.contains(k))
    {
        "Liberation Mono"
    } else if ["carlito", "calibri"].iter().any(|k| n.contains(k)) {
        "Carlito"
    } else if ["caladea", "cambria"].iter().any(|k| n.contains(k)) {
        "Caladea"
    } else if [
        "sans",
        "arial",
        "helvetica",
        "verdana",
        "segoe",
        "inter",
        "roboto",
        "aptos",
    ]
    .iter()
    .any(|k| n.contains(k))
    {
        "Liberation Sans"
    } else {
        "Liberation Serif"
    }
}

/// Where the font files are: `$SKRIV_FONTS`, else `crates/layout/fonts`.
#[cfg(not(target_arch = "wasm32"))]
pub fn dir() -> std::path::PathBuf {
    std::env::var_os("SKRIV_FONTS")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fonts"))
}

/// Read every file in [`FILES`] from `dir`.
#[cfg(not(target_arch = "wasm32"))]
pub fn load(dir: &std::path::Path) -> std::io::Result<Vec<Vec<u8>>> {
    FILES
        .iter()
        .map(|f| {
            std::fs::read(dir.join(f)).map_err(|e| {
                std::io::Error::new(e.kind(), format!("{}: {e}", dir.join(f).display()))
            })
        })
        .collect()
}

/// The fonts from [`dir`], for tests and tools. Panics with what to do
/// when they are missing. Cached in a [`std::sync::OnceLock`] so repeated
/// calls in tests do not re-read the files from disk.
#[cfg(not(target_arch = "wasm32"))]
pub fn test_fonts() -> Vec<Vec<u8>> {
    static CACHE: std::sync::OnceLock<Vec<Vec<u8>>> = std::sync::OnceLock::new();
    CACHE
        .get_or_init(|| {
            load(&dir()).unwrap_or_else(|e| {
                panic!("fonts missing ({e}); run crates/layout/fetch-fonts.sh or set SKRIV_FONTS")
            })
        })
        .clone()
}
