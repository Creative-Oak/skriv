// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Put each image file given into a copy of an ODT, as the editor does
//! (a picture of its own size at the start of the first paragraph with text,
//! with alternative text), and save the result next to the others, for
//! LibreOffice to check (PDF, `pdfimages -list`, `pdftoppm`).
//!
//! ```text
//! cargo run --release -p skriv-editor --example pictures -- <odt> <out-dir> <image>...
//! ```

use std::path::PathBuf;

use skriv_editor::Editor;

fn main() {
    let mut args = std::env::args().skip(1);
    let odt = PathBuf::from(args.next().expect("odt"));
    let out = PathBuf::from(args.next().expect("out dir"));
    std::fs::create_dir_all(&out).unwrap();
    let fonts = skriv_layout::fonts::test_fonts();
    for img in args {
        let img = PathBuf::from(img);
        let mut ed = Editor::open(std::fs::read(&odt).unwrap(), fonts.iter().cloned()).unwrap();
        let flat = (0..ed.input().paras().len())
            .find(|f| ed.editable(*f) && ed.para_len(*f) >= 12)
            .expect("a paragraph with text");
        let bytes = std::fs::read(&img).unwrap();
        let o = ed.insert_picture((flat, 0), bytes, 0.0);
        let stem = img.file_name().unwrap().to_string_lossy().replace('.', "-");
        if !o.ok {
            println!("{}: refused: {:?}", img.display(), o.error);
            continue;
        }
        let im = ed.input().paras()[flat].images[0].clone();
        let ord = im.ord;
        ed.set_picture_alt(flat, ord, &format!("Billede {stem}"), 1.0);
        let saved = ed.save().unwrap();
        let name = out.join(format!("{stem}.odt"));
        std::fs::write(&name, saved.bytes).unwrap();
        println!(
            "{}: {} ({} x {} pt) -> {}",
            img.display(),
            im.href,
            im.w,
            im.h,
            name.display()
        );
    }
}
