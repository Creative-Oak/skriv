// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Command line for the DOCX reader and writer.
//!
//! ```text
//! skriv-docx to-odt  in.docx out.odt     read a DOCX, write the ODT the editor would open
//! skriv-docx to-docx in.odt  out.docx    write a fresh DOCX from an ODT
//! skriv-docx roundtrip in.docx out.docx  DOCX through the model and back, keeping untouched parts
//! ```

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    match run(&args) {
        Ok(msg) => {
            if !msg.is_empty() {
                println!("{msg}");
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: &[String]) -> Result<String, Box<dyn std::error::Error>> {
    let cmd = args.get(1).map(String::as_str).unwrap_or("");
    let a = |i: usize| -> Result<&String, String> {
        args.get(i).ok_or_else(|| "missing argument".to_owned())
    };
    match cmd {
        "to-odt" => {
            let c = skriv_docx::docx_to_odt(&std::fs::read(a(2)?)?)?;
            std::fs::write(a(3)?, &c.odt)?;
            Ok(c.notes.join("\n"))
        }
        "to-docx" => {
            let out = skriv_docx::odt_to_docx(&std::fs::read(a(2)?)?, None)?;
            std::fs::write(a(3)?, out)?;
            Ok(String::new())
        }
        "roundtrip" => {
            let orig = std::fs::read(a(2)?)?;
            let c = skriv_docx::docx_to_odt(&orig)?;
            // Through the ODT reader and writer, as the editor does on save.
            let mut odt = skriv_odf::read(c.odt)?;
            let w = odt.write()?;
            let out = skriv_docx::odt_to_docx(&w.bytes, Some(&orig))?;
            std::fs::write(a(3)?, out)?;
            Ok(c.notes.join("\n"))
        }
        _ => Err("usage: skriv-docx to-odt|to-docx|roundtrip <in> <out>".into()),
    }
}
