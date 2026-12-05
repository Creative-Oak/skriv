// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Tracked changes survive open, edit and save: they are never accepted
//! behind the user's back.

mod common;

use common::*;
use skriv_docx::{docx_to_odt, odt_to_docx};
use skriv_model::*;

const NAME: &str = "tracked-changes-two-authors";

fn fixture() -> Vec<u8> {
    fixtures().into_iter().find(|(n, _)| n == NAME).unwrap().1
}

/// (kind, author, date, text) of every change record, sorted.
fn changes(odt: &skriv_odf::Odt) -> Vec<(String, String, String, String)> {
    let mut v = Vec::new();
    for b in &odt.doc.body {
        let Block::TrackedChanges(t) = b else {
            continue;
        };
        for c in &t.children {
            let RegionChild::Region(r) = c else { continue };
            let text: String = r
                .change
                .blocks
                .iter()
                .filter_map(|b| {
                    if let Block::Paragraph(p) = b {
                        Some(p.plain_text())
                    } else {
                        None
                    }
                })
                .collect();
            v.push((
                format!("{:?}", r.change.kind),
                r.change.info.author.clone().unwrap_or_default(),
                r.change.info.date.clone().unwrap_or_default(),
                text,
            ));
        }
    }
    v.sort();
    v
}

/// Insertion texts, which live in the flow between marks.
fn flow(odt: &skriv_odf::Odt) -> String {
    let mut o = String::new();
    for p in paras(&odt.doc.body) {
        o.push_str(&p.plain_text());
        o.push('\n');
    }
    o
}

fn saved(docx: &[u8], edit: impl FnOnce(&mut skriv_odf::Odt)) -> Vec<u8> {
    let mut odt = skriv_odf::read(docx_to_odt(docx).unwrap().odt).unwrap();
    edit(&mut odt);
    let bytes = odt.write().unwrap().bytes;
    odt_to_docx(&bytes, Some(docx)).unwrap()
}

#[test]
fn opening_keeps_the_changes_as_changes() {
    let odt = model(&fixture());
    let c = changes(&odt);
    assert_eq!(c.len(), 6, "{c:#?}");
    assert!(c.contains(&(
        "Deletion".into(),
        "Anna Madsen".into(),
        "2026-03-02T09:15:00".into(),
        "afviser".into()
    )));
    assert!(c.contains(&(
        "Insertion".into(),
        "Bo Jensen".into(),
        "2026-03-04T14:40:30".into(),
        String::new()
    )));
    // Deleted text is not in the flow, inserted text is (until it is rejected).
    let f = flow(&odt);
    assert!(
        f.contains("Kommunen godkender ansøgningen om tilbygning & carport."),
        "{f}"
    );
    assert!(!f.contains("afviser"));
    assert!(!f.contains("1. juni"));
}

#[test]
fn saving_writes_word_changes_and_reopening_gives_the_same() {
    let orig = fixture();
    let out = saved(&orig, |_| {});
    let problems = validate_with(&out, false);
    assert!(problems.is_empty(), "{problems:#?}");
    let pkg = skriv_docx::pkg::Package::open(&out).unwrap();
    let d = pkg.get_str("word/document.xml").unwrap();
    assert_eq!(d.matches("<w:ins ").count(), 3, "{d}");
    assert_eq!(d.matches("<w:del ").count(), 3, "{d}");
    assert!(d.contains("<w:delText xml:space=\"preserve\">afviser</w:delText>"));
    assert!(d.contains("w:author=\"Anna Madsen\" w:date=\"2026-03-02T09:15:00Z\""));
    assert!(d.contains("w:author=\"Bo Jensen\" w:date=\"2026-03-04T14:40:30Z\""));
    // Ids are unique.
    let mut ids: Vec<&str> = d
        .match_indices("<w:ins w:id=\"")
        .chain(d.match_indices("<w:del w:id=\""))
        .map(|(i, m)| {
            let s = &d[i + m.len()..];
            &s[..s.find('"').unwrap()]
        })
        .collect();
    let n = ids.len();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), n);

    let before = model(&orig);
    let after = model(&out);
    assert_eq!(changes(&before), changes(&after));
    assert_same(NAME, &fingerprint(&before), &fingerprint(&after));
    assert_eq!(flow(&before), flow(&after));
}

#[test]
fn typing_elsewhere_keeps_the_changes() {
    let orig = fixture();
    let out = saved(&orig, |odt| {
        let p = skriv_model::paragraphs_mut(&mut odt.doc)
            .into_iter()
            .find(|p| p.plain_text().starts_with("Uændret"))
            .unwrap();
        p.content.push(Inline::Text(Text::new(" Nyt.")));
        p.meta.dirty = true;
        skriv_model::propagate_dirty(&mut odt.doc);
    });
    let after = model(&out);
    assert_eq!(changes(&model(&orig)), changes(&after));
    assert!(flow(&after).contains("Uændret afsnit uden ændringer. Nyt."));
    // A second save is stable.
    let again = saved(&out, |_| {});
    assert_eq!(changes(&after), changes(&model(&again)));
}

/// LibreOffice reads the saved file and still sees tracked changes. Skipped
/// where `soffice` is not installed.
#[test]
fn libreoffice_sees_the_tracked_changes_in_the_saved_file() {
    let Some(soffice) = ["soffice", "libreoffice"].into_iter().find(|b| {
        std::process::Command::new(b)
            .arg("--version")
            .output()
            .is_ok()
    }) else {
        eprintln!("soffice not installed: skipped");
        return;
    };
    let out = saved(&fixture(), |_| {});
    let dir = std::env::temp_dir().join(format!("skriv-docx-tracked-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("saved.docx");
    std::fs::write(&src, &out).unwrap();
    let profile = format!("-env:UserInstallation=file://{}/profile", dir.display());
    let st = std::process::Command::new(soffice)
        .args([&profile, "--headless", "--convert-to", "odt", "--outdir"])
        .arg(&dir)
        .arg(&src)
        .output()
        .unwrap();
    assert!(
        st.status.success(),
        "{}",
        String::from_utf8_lossy(&st.stderr)
    );
    let odt = std::fs::read(dir.join("saved.odt")).unwrap();
    let parsed = skriv_odf::read(odt).unwrap();
    let c = changes(&parsed);
    let _ = std::fs::remove_dir_all(&dir);
    let authors: std::collections::BTreeSet<_> = c.iter().map(|x| x.1.as_str()).collect();
    assert_eq!(
        authors.into_iter().collect::<Vec<_>>(),
        ["Anna Madsen", "Bo Jensen"]
    );
    assert!(
        c.iter().any(|x| x.0 == "Deletion" && x.3 == "afviser"),
        "{c:#?}"
    );
    assert!(c.iter().any(|x| x.0 == "Insertion"));
    assert_eq!(c.len(), 6, "{c:#?}");
}
