// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Date and time fields: inserted in a Danish format as an automatic field
//! or as fixed text, one undo step, saved with their format and read back,
//! showing the clock whenever the document is shown.

use skriv_layout::from_model::set_clock;
use skriv_model::datefmt::Clock;

use super::*;

const FRIDAY: Clock = Clock {
    year: 2026,
    month: 12,
    day: 4,
    hour: 18,
    minute: 16,
    second: 5,
};

fn para_text(ed: &Editor, f: usize) -> String {
    ed.input().paras()[f].text.clone()
}

#[test]
fn an_automatic_date_is_a_field_in_the_chosen_format_and_one_undo_step() {
    set_clock(Some(FRIDAY));
    let mut ed = open(&letter());
    let f = long_para(&ed, 40);
    let before = para_text(&ed, f);
    let out = ed.insert_date_time((f, 3), "dato-lang", true, &FRIDAY, 0.0);
    assert!(out.ok, "{:?}", out.error);
    let now = para_text(&ed, f);
    let head: String = before.chars().take(3).collect();
    assert!(
        now.starts_with(&format!("{head}4. december 2026")),
        "{now:?}"
    );
    assert_eq!(out.caret, (f, 3 + "4. december 2026".chars().count()));
    // One undo step takes it away, redo brings it back.
    assert!(ed.undo().ok);
    assert_eq!(para_text(&ed, f), before);
    assert!(ed.redo().ok);
    assert_eq!(para_text(&ed, f), now);
}

#[test]
fn the_formats_are_danish() {
    let ed = open(&letter());
    let f: std::collections::BTreeMap<_, _> = ed
        .date_time_formats(&FRIDAY)
        .into_iter()
        .map(|i| (i.id, i.sample))
        .collect();
    assert_eq!(f["dato-lang"], "4. december 2026");
    assert_eq!(f["dato-ugedag"], "fredag den 4. december 2026");
    assert_eq!(f["dato-kort"], "04-12-2026");
    assert_eq!(f["dato-punktum"], "4.12.2026");
    assert_eq!(f["dato-iso"], "2026-12-04");
    assert_eq!(f["dato-kort-maaned"], "4. dec. 2026");
    assert_eq!(f["tid-kl"], "kl. 18.16");
    assert_eq!(f["tid-kolon"], "18:16");
    assert_eq!(f["tid-sekunder"], "18:16:05");
}

#[test]
fn fixed_text_is_plain_text_and_not_a_field() {
    set_clock(Some(FRIDAY));
    let mut ed = open(&letter());
    let f = long_para(&ed, 40);
    let before = para_text(&ed, f);
    assert!(
        ed.insert_date_time((f, 0), "tid-kl", false, &FRIDAY, 0.0)
            .ok
    );
    assert!(para_text(&ed, f).starts_with("kl. 18.16"));
    let saved = ed.save().unwrap();
    assert!(!saved.content_xml.contains("text:time"));
    assert!(ed.undo().ok);
    assert_eq!(para_text(&ed, f), before);
}

#[test]
fn an_unknown_format_changes_nothing() {
    let mut ed = open(&letter());
    let f = long_para(&ed, 40);
    let before = para_text(&ed, f);
    let out = ed.insert_date_time((f, 0), "nope", true, &FRIDAY, 0.0);
    assert!(!out.ok);
    assert_eq!(para_text(&ed, f), before);
}

#[test]
fn saved_fields_keep_their_format_and_show_the_clock_when_read_back() {
    set_clock(Some(FRIDAY));
    let mut ed = open(&letter());
    let f = long_para(&ed, 40);
    assert!(
        ed.insert_date_time((f, 0), "dato-kort", true, &FRIDAY, 0.0)
            .ok
    );
    assert!(ed.insert_date_time((f, 0), "tid-kl", true, &FRIDAY, 1.0).ok);
    let saved = ed.save().unwrap();
    assert!(
        saved.content_xml.contains(
            "<text:date style:data-style-name=\"Skriv_dato_kort\" text:date-value=\"2026-12-04\" text:fixed=\"false\">04-12-2026</text:date>"
        ),
        "{}",
        &saved.content_xml[..saved.content_xml.len().min(3000)]
    );
    assert!(saved.content_xml.contains(
        "<text:time style:data-style-name=\"Skriv_tid_kl\" text:time-value=\"18:16:05\" text:fixed=\"false\">kl. 18.16</text:time>"
    ));
    // The two formats are defined once each, in styles.xml.
    let styles = saved.styles_xml.clone().unwrap();
    assert_eq!(styles.matches("<number:date-style").count(), 1);
    assert_eq!(styles.matches("<number:time-style").count(), 1);
    assert!(styles.contains("<number:text>kl. </number:text>"));
    // Another day: the fields show it, the stored value is untouched.
    let tomorrow = Clock {
        day: 5,
        hour: 9,
        minute: 7,
        ..FRIDAY
    };
    set_clock(Some(tomorrow));
    let mut back = open(&saved.bytes);
    let t = para_text(&back, f);
    assert!(t.starts_with("kl. 09.0705-12-2026"), "{t:?}");
    // Saving the reopened file again changes nothing in the fields.
    let again = back.save().unwrap();
    assert_eq!(again.content_xml, saved.content_xml);
    assert_eq!(again.styles_xml, saved.styles_xml);
    set_clock(None);
}

#[test]
fn refresh_fields_shows_the_new_time_and_is_not_an_edit() {
    set_clock(Some(FRIDAY));
    let mut ed = open(&letter());
    let f = long_para(&ed, 40);
    assert!(
        ed.insert_date_time((f, 0), "tid-kolon", true, &FRIDAY, 0.0)
            .ok
    );
    assert!(para_text(&ed, f).starts_with("18:16"));
    let _ = ed.save().unwrap();
    assert!(!ed.edited());
    set_clock(Some(Clock {
        hour: 19,
        minute: 0,
        ..FRIDAY
    }));
    assert!(ed.refresh_fields().ok);
    assert!(para_text(&ed, f).starts_with("19:00"));
    assert!(!ed.edited());
    set_clock(None);
}
