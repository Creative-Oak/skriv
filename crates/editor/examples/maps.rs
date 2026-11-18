// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Print the paragraphs whose offset map disagrees with the CRDT, with
//! both sides, for diagnosis:
//!
//! ```text
//! cargo run --release -p skriv-editor --example maps -- <file.odt>...
//! ```
fn main() {
    let fonts = skriv_layout::fonts::test_fonts();
    for f in std::env::args().skip(1) {
        let ed =
            skriv_editor::Editor::open(std::fs::read(&f).unwrap(), fonts.iter().cloned()).unwrap();
        for r in ed.map_report().iter().take(2) {
            println!("{f}\n  {r}");
        }
    }
}
