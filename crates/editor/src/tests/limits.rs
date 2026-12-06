// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What the editor does with ranges and positions from a caller that is
//! stale or hostile: it finishes at once, instead of walking `0..=u32::MAX`.

use super::*;

/// Paragraph ranges ending far past the document, through every API that
/// walks one. A hang here is a failure of the test run itself.
#[test]
fn paragraph_ranges_far_past_the_end_return_at_once() {
    for end in [u32::MAX as usize, usize::MAX] {
        let mut ed = open(&letter());
        let f = long_para(&ed, 10);
        let (a, b) = ((f, 0), (end, 0));
        let started = std::time::Instant::now();
        assert!(ed.format(a, b, CharProp::Bold, true, 0.0).ok);
        let _ = ed.has(a, b, CharProp::Bold);
        let _ = ed.char_values(a, b);
        let _ = ed.language_at(a, b);
        assert!(ed.set_language(a, b, LangChoice::English, 1.0).ok);
        assert!(ed.set_align(f, end, "center", 2.0).ok);
        assert!(ed.set_style(f, end, "Standard", 3.0).ok);
        assert!(ed.toggle_list(f, end, ListKind::Bullet, 4.0).ok);
        let c: ParaChange = serde_json::from_str(r#"{"left": 1.0}"#).unwrap();
        assert!(ed.set_paragraph(f, end, &c, 5.0).ok);
        let _ = ed.clear_tab_stops(f, end, 6.0);
        assert!(ed.toggle_space(f, end, true, 7.0).ok);
        let _ = ed.set_link(a, b, "x", "https://example.org/", 8.0);
        let _ = ed.remove_link(a, b, 9.0);
        let _ = ed.copy_blocks(a, b);
        // Past the end altogether is refused, not walked.
        let past = (end - 1, 0);
        assert!(!ed.format(past, b, CharProp::Bold, true, 10.0).ok);
        assert!(!ed.set_align(end - 1, end, "center", 11.0).ok);
        assert!(!ed.toggle_list(end - 1, end, ListKind::Bullet, 12.0).ok);
        assert!(!ed.delete(past, b, 13.0).ok);
        ed.check_derived().unwrap();
        assert!(started.elapsed().as_secs() < 10, "took {:?}", started.elapsed());
    }
}
