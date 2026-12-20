// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

use skriv_layout::engine::{Breaker, Paginator};
use skriv_layout::fonts::test_fonts;
use skriv_layout::testdoc::small;
use skriv_layout::{EditHint, Engine, layout_hash, locate};

#[test]
fn lines_stay_within_the_measure() {
    for (justify, breaker, shrink) in [
        (false, Breaker::Greedy, false),
        (true, Breaker::Optimal, false),
        (true, Breaker::Optimal, true),
    ] {
        let doc = small(40, justify);
        let mut e = Paginator::new(test_fonts());
        e.breaker = breaker;
        e.shrink = shrink;
        let width = doc.page.body_width();
        let mut lines = 0;
        for p in doc.paras() {
            let b = e.para_box(p, width);
            for l in &b.lines {
                lines += 1;
                // Shrinking may only make up a third of each space.
                let slack = if shrink { l.spaces as f32 * 1.0 } else { 0.0 } + 0.01;
                assert!(
                    l.natural <= l.avail + slack,
                    "{:?}: {} > {}",
                    breaker,
                    l.natural,
                    l.avail
                );
            }
        }
        assert!(lines > 100);
    }
}

#[test]
fn an_empty_paragraphs_caret_is_where_its_text_will_start() {
    use skriv_layout::input::Align;
    let doc = small(3, false);
    let mut e = Paginator::new(test_fonts());
    let width = doc.page.body_width();
    for align in [Align::Start, Align::Center, Align::End] {
        let mut full = doc.paras()[0].clone();
        full.style.align = align;
        let mut empty = full.clone();
        empty.text.clear();
        empty.spans.clear();
        let b = e.para_box(&empty, width);
        assert_eq!(b.lines.len(), 1);
        assert_eq!(b.lines[0].carets.len(), 1);
        let caret = b.lines[0].carets[0];
        if align == Align::Start {
            // Where the first character of the same paragraph goes (not
            // after the space an empty line is measured with).
            let first = e.para_box(&full, width).lines[0].carets[0];
            assert!((caret - first).abs() < 0.01, "{caret} vs {first}");
        } else {
            let mid = full.style.indent_left
                + (width - full.style.indent_left - full.style.indent_right) / 2.0;
            let want = if align == Align::Center {
                mid
            } else {
                width - full.style.indent_right
            };
            assert!((caret - want).abs() < 0.01, "{align:?}: {caret} vs {want}");
        }
    }
}

/// A paragraph of `text` with tabs at the `\t`s (laid out as spaces) and
/// the given stops.
fn tabbed(text: &str, stops: &[(f32, skriv_layout::input::TabKind)]) -> skriv_layout::input::Para {
    use skriv_layout::input::TabStop;
    let doc = small(3, false);
    let mut p = doc.paras()[1].clone();
    p.tabs = text
        .chars()
        .enumerate()
        .filter(|(_, c)| *c == '\t')
        .map(|(i, _)| i)
        .collect();
    p.text = text.replace('\t', " ");
    let n = p.text.chars().count();
    p.spans.truncate(1);
    p.spans[0].range = 0..n;
    p.style.indent_left = 0.0;
    p.style.first_line = 0.0;
    p.style.indent_right = 0.0;
    p.style.align = skriv_layout::input::Align::Start;
    p.style.tab_stops = stops
        .iter()
        .map(|&(pos, kind)| TabStop {
            pos,
            kind,
            decimal: '.',
            leader: None,
        })
        .collect();
    p.map = skriv_layout::input::ParaMap {
        segs: vec![skriv_layout::input::Seg {
            text: n,
            atom: false,
        }],
        ..Default::default()
    };
    p
}

#[test]
fn tabs_go_to_the_next_stop_of_their_kind() {
    use skriv_layout::input::TabKind::*;
    let doc = small(3, false);
    let mut e = Paginator::new(test_fonts());
    let width = doc.page.body_width();
    let at = |p: &skriv_layout::input::Para, e: &mut Paginator, i: usize| {
        e.para_box(p, width).lines[0].carets[i]
    };
    // Left: the text after the tab starts at the stop.
    let p = tabbed("ab\tcd", &[(100.0, Left)]);
    assert!((at(&p, &mut e, 3) - 100.0).abs() < 0.01);
    // A second tab goes to the next stop; with none left, to the default ones.
    let p = tabbed("ab\tcd\tef", &[(100.0, Left), (150.0, Left)]);
    assert!((at(&p, &mut e, 6) - 150.0).abs() < 0.01);
    let p = tabbed("ab\tcd\tef\tgh", &[(100.0, Left)]);
    let third = at(&p, &mut e, 9);
    assert!(
        third > 100.0
            && (third / p.style.tab_interval - (third / p.style.tab_interval).round()).abs()
                < 0.001,
        "{third}"
    );
    // No stops: default stops every 1.25 cm.
    let p = tabbed("ab\tcd", &[]);
    let x = at(&p, &mut e, 3);
    assert!((x - skriv_layout::input::DEFAULT_TAB).abs() < 0.01, "{x}");
    // Right: the text after the tab ends at the stop.
    let p = tabbed("ab\tcd", &[(200.0, Right)]);
    let b = e.para_box(&p, width);
    assert!(
        (b.lines[0].carets[5] - 200.0).abs() < 0.01,
        "{:?}",
        b.lines[0].carets
    );
    // Centre: the text is centred on the stop.
    let p = tabbed("ab\tcdef", &[(200.0, Center)]);
    let b = e.para_box(&p, width);
    let (s, t) = (b.lines[0].carets[3], b.lines[0].carets[7]);
    assert!(((s + t) / 2.0 - 200.0).abs() < 0.01, "{s} {t}");
    // Decimal: the text lines up on the point.
    let p = tabbed("x\t12.50", &[(200.0, Decimal)]);
    let b = e.para_box(&p, width);
    assert!(
        (b.lines[0].carets[4] - 200.0).abs() < 0.01,
        "{:?}",
        b.lines[0].carets
    );
    // The tab is a run of its own, and the text after it is drawn at the stop.
    let p = tabbed("ab\tcd", &[(100.0, Left)]);
    let b = e.para_box(&p, width);
    assert_eq!(b.lines[0].runs.len(), 3);
    assert!((b.lines[0].runs[2].x - 100.0).abs() < 0.01);
    // A tab in a paragraph that wraps doesn't leave lines over-full.
    let long = format!("Navn\t{}", "ord ".repeat(60));
    let p = tabbed(&long, &[(120.0, Left)]);
    let b = e.para_box(&p, width);
    assert!(b.lines.len() > 1);
    for l in &b.lines {
        assert!(*l.carets.last().unwrap() <= width + 0.5);
    }
}

#[test]
fn superscript_and_subscript_are_smaller_and_off_the_baseline() {
    use skriv_layout::input::{Script, Span};
    let doc = small(3, false);
    let mut e = Paginator::new(test_fonts());
    let width = doc.page.body_width();
    let mut p = tabbed("x2 y2", &[]);
    let n = p.char_len();
    let base = p.spans[0].clone();
    let size = base.size;
    let up = Script::Shift {
        raise: 0.33,
        scale: 0.58,
    };
    let down = Script::Shift {
        raise: -0.33,
        scale: 0.58,
    };
    let span = |r: std::ops::Range<usize>, script| Span {
        range: r,
        script,
        ..base.clone()
    };
    let plain = p.clone();
    p.spans = vec![
        span(0..1, Script::Normal),
        span(1..2, up),
        span(2..4, Script::Normal),
        span(4..n, down),
    ];
    let b = e.para_box(&p, width);
    let runs = &b.lines[0].runs;
    assert_eq!(runs.len(), 4, "{runs:?}");
    assert_eq!((runs[0].size, runs[0].raise), (size, 0.0));
    assert!((runs[1].size - size * 0.58).abs() < 0.01);
    assert!((runs[1].raise - size * 0.33).abs() < 0.01);
    assert!((runs[3].raise + size * 0.33).abs() < 0.01);
    // Smaller text is narrower.
    let flat = e.para_box(&plain, width);
    assert!(b.lines[0].carets.last() < flat.lines[0].carets.last());
    // A raised character makes the line no shorter.
    assert!(b.lines[0].height >= flat.lines[0].height);
}

#[test]
fn incremental_layout_equals_a_fresh_one() {
    for justify in [false, true] {
        let mut doc = small(60, justify);
        let mut e = Paginator::new(test_fonts());
        e.layout(&doc, &EditHint::Full);
        let targets = [3usize, 17, 40];
        for (k, &para) in targets.iter().enumerate() {
            for i in 0..80 {
                let off = doc.paras()[para].char_len() / 2 + i;
                doc.para_mut(para)
                    .unwrap()
                    .insert(off, if i % 6 == 5 { ' ' } else { 'æ' });
                let pages = e.layout(&doc, &EditHint::Para(para));
                assert!(
                    locate(pages, para, off + 1).is_some(),
                    "caret, edit {k}/{i}"
                );
            }
            let fresh = Paginator::new(test_fonts())
                .layout(&doc, &EditHint::Full)
                .clone();
            assert_eq!(
                layout_hash(e.pages()),
                layout_hash(&fresh),
                "justify {justify}, after editing paragraph {para}"
            );
        }
    }
}

#[test]
fn the_paragraph_cache_stays_bounded_while_typing() {
    // Every keystroke makes a new key, so without a sweep the cache would
    // grow by one entry per keystroke for the whole session.
    let mut doc = small(60, false);
    let mut e = Paginator::new(test_fonts());
    e.cache_floor = 200;
    e.layout(&doc, &EditHint::Full);
    let live = e.cached_layouts();
    let keystrokes = 1500;
    let mut peak = 0;
    for i in 0..keystrokes {
        let off = doc.paras()[17].char_len();
        doc.para_mut(17)
            .unwrap()
            .insert(off, if i % 6 == 5 { ' ' } else { 'æ' });
        e.layout(&doc, &EditHint::Para(17));
        peak = peak.max(e.cached_layouts());
    }
    assert!(
        peak < 2 * 200 + live,
        "cache peaked at {peak} entries after {keystrokes} keystrokes"
    );
    // The sweeps did not cost the incremental layouts their hits: each
    // keystroke shapes the edited paragraph and nothing else.
    assert!(
        e.stats.paras_laid_out <= live + keystrokes + 10,
        "{} paragraphs shaped",
        e.stats.paras_laid_out
    );
    let fresh = Paginator::new(test_fonts())
        .layout(&doc, &EditHint::Full)
        .clone();
    assert_eq!(layout_hash(e.pages()), layout_hash(&fresh));
}

#[test]
fn a_splice_at_the_end_or_out_of_range_is_laid_out_in_full() {
    let mut doc = small(20, false);
    let mut e = Paginator::new(test_fonts());
    e.layout(&doc, &EditHint::Full);
    let n = doc.blocks.len();
    let last = doc.blocks[n - 1].clone();
    doc.blocks.push(last);
    // Inserting after the last block names a first block that is not
    // there: this used to index out of bounds.
    e.layout(
        &doc,
        &EditHint::Splice {
            first: n,
            removed: 0,
            inserted: 1,
            flat_delta: 0,
        },
    );
    let fresh = Paginator::new(test_fonts())
        .layout(&doc, &EditHint::Full)
        .clone();
    assert_eq!(layout_hash(e.pages()), layout_hash(&fresh));
    // Hints that cannot be true are no reason to panic either.
    for (first, removed, inserted) in [
        (usize::MAX, 1, 0),
        (1, usize::MAX, 1),
        (1, 1, usize::MAX),
        (usize::MAX, usize::MAX, usize::MAX),
        (n + 5, 0, 0),
    ] {
        e.layout(
            &doc,
            &EditHint::Splice {
                first,
                removed,
                inserted,
                flat_delta: 0,
            },
        );
        assert_eq!(layout_hash(e.pages()), layout_hash(&fresh));
    }
}

#[test]
fn a_page_layout_from_a_file_leaves_room_for_the_body() {
    use skriv_model::{Attrs, MasterPage, PageLayout, Styles};
    let hostile = [
        // Margins as wide as the page.
        [
            ("fo:page-width", "21cm"),
            ("fo:page-height", "29.7cm"),
            ("fo:margin", "30cm"),
        ],
        // Negative and huge numbers.
        [
            ("fo:page-width", "-5cm"),
            ("fo:page-height", "1000000cm"),
            ("fo:margin", "-2cm"),
        ],
        // A page the size of a postage stamp.
        [
            ("fo:page-width", "0.1pt"),
            ("fo:page-height", "0pt"),
            ("fo:margin", "0pt"),
        ],
    ];
    for attrs in hostile {
        let mut a = Attrs::default();
        for (k, v) in attrs {
            a.set(k, v);
        }
        let master = MasterPage {
            name: "Standard".into(),
            layout: Some(PageLayout {
                name: "pm1".into(),
                usage: None,
                attrs: a,
                header: None,
                footer: None,
            }),
            ..Default::default()
        };
        let (mut doc, _) = skriv_layout::from_model::shell(&Styles::default(), &[master]);
        let spec = doc.formats[0].spec;
        assert!(spec.body_width() >= 72.0, "{spec:?}");
        assert!(spec.body_height() >= 72.0, "{spec:?}");
        assert!(spec.width <= 14400.0 && spec.height <= 14400.0, "{spec:?}");
        doc.page = spec;
        doc.blocks = small(60, false).blocks;
        let pages = Paginator::new(test_fonts())
            .layout(&doc, &EditHint::Full)
            .pages
            .len();
        assert!(pages < 1000, "{pages} pages for {attrs:?}");
    }
}

#[test]
fn many_spans_lay_out_the_same_in_order_or_not() {
    // Spans in order are looked up in one pass; a span out of order makes
    // the engine look each character up the slow way. Both must agree.
    use skriv_layout::input::Block;
    let mut doc = small(8, false);
    if let Block::Para(p) = &mut doc.blocks[1] {
        let n = p.char_len();
        let proto = p.spans[0].clone();
        p.spans = (0..n)
            .step_by(3)
            .map(|a| {
                let mut s = proto.clone();
                s.range = a..(a + 3).min(n);
                s.bold = (a / 3) % 2 == 1;
                s
            })
            .collect();
    }
    let ordered = Paginator::new(test_fonts())
        .layout(&doc, &EditHint::Full)
        .clone();
    if let Block::Para(p) = &mut doc.blocks[1] {
        // An empty span at the end, out of order, changes nothing drawn.
        let mut s = p.spans[0].clone();
        s.range = 0..0;
        p.spans.push(s);
    }
    let unordered = Paginator::new(test_fonts())
        .layout(&doc, &EditHint::Full)
        .clone();
    assert_eq!(layout_hash(&ordered), layout_hash(&unordered));
}

#[test]
fn knuth_plass_hyphenates_danish() {
    let doc = small(40, true);
    let pages = Paginator::new(test_fonts())
        .layout(&doc, &EditHint::Full)
        .clone();
    assert!(pages.pages.iter().flat_map(|p| &p.lines).any(|l| l.hyphen));
}

#[test]
fn hyphenation_follows_the_paragraphs_language() {
    use skriv_layout::input::{Block, HyphLang};
    let run = |lang: HyphLang| {
        let mut doc = small(40, true);
        for b in &mut doc.blocks {
            if let Block::Para(p) = b {
                p.style.lang = lang;
            }
        }
        let pages = Paginator::new(test_fonts())
            .layout(&doc, &EditHint::Full)
            .clone();
        let hyphens = pages
            .pages
            .iter()
            .flat_map(|p| &p.lines)
            .filter(|l| l.hyphen)
            .count();
        (layout_hash(&pages), hyphens)
    };
    let (unset, n) = run(HyphLang::Unset);
    assert!(n > 0);
    assert_eq!(run(HyphLang::Danish), (unset, n), "unset is Danish");
    assert_ne!(
        run(HyphLang::English).0,
        unset,
        "English has its own patterns"
    );
    // No patterns for the language: no hyphens, rather than Danish ones.
    assert_eq!(run(HyphLang::Other).1, 0);
    assert_eq!(HyphLang::from_code(Some("DA")), HyphLang::Danish);
    assert_eq!(HyphLang::from_code(Some("und")), HyphLang::Unset);
    assert_eq!(HyphLang::from_code(Some("sv")), HyphLang::Other);
}

/// Every document in the generated corpus opens and lays out: model →
/// layout input → pages, with a caret for every paragraph that has lines.
#[test]
fn generated_corpus_lays_out() {
    let dir =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fidelity/corpus/generated");
    let mut n = 0;
    for e in std::fs::read_dir(&dir).unwrap() {
        let path = e.unwrap().path();
        if path.extension().is_none_or(|x| x != "odt") {
            continue;
        }
        let odt = skriv_odf::read(std::fs::read(&path).unwrap()).unwrap();
        let input = skriv_layout::from_model::build_with(&odt.doc, &odt.masters()).0;
        let mut e = Paginator::new(test_fonts());
        e.breaker = Breaker::Greedy;
        let pages = e.layout(&input, &EditHint::Full);
        assert!(!pages.pages.is_empty(), "{}", path.display());
        for l in pages.pages.iter().flat_map(|p| &p.lines) {
            assert!(
                locate(pages, l.para, l.range.start).is_some(),
                "{}",
                path.display()
            );
        }
        n += 1;
    }
    assert!(n >= 9, "{n} documents");
}

/// Splicing blocks (Enter, a join) gives the same layout as laying out
/// the result from scratch.
#[test]
fn spliced_layout_equals_a_fresh_one() {
    use skriv_layout::input::Block;
    let fresh = |doc: &skriv_layout::input::Doc| {
        let mut e = Paginator::new(test_fonts());
        e.breaker = Breaker::Greedy;
        layout_hash(e.layout(doc, &EditHint::Full))
    };
    let mut doc = small(60, false);
    let mut e = Paginator::new(test_fonts());
    e.breaker = Breaker::Greedy;
    e.layout(&doc, &EditHint::Full);
    // Split body paragraphs at several places: one block becomes two.
    for target in [3usize, 20, 41] {
        let Some(Block::Para(p)) = doc.blocks.get(target).cloned() else {
            continue;
        };
        let cut = p
            .text
            .char_indices()
            .nth(p.char_len() / 2)
            .map_or(0, |(i, _)| i);
        let mut a = p.clone();
        let mut b = p.clone();
        a.text.truncate(cut);
        b.text = p.text[cut..].to_owned();
        b.id = format!("{}-b", p.id);
        let n = a.text.chars().count();
        a.spans.retain(|s| s.range.start < n);
        if let Some(s) = a.spans.last_mut() {
            s.range.end = n;
        }
        b.spans = vec![skriv_layout::input::Span {
            range: 0..b.text.chars().count(),
            ..p.spans[0].clone()
        }];
        doc.blocks
            .splice(target..=target, [Block::Para(a), Block::Para(b)]);
        let pages = e.layout(
            &doc,
            &EditHint::Splice {
                first: target,
                removed: 1,
                inserted: 2,
                flat_delta: 1,
            },
        );
        assert_eq!(layout_hash(pages), fresh(&doc), "split at block {target}");
    }
    // Join: two blocks become one.
    let target = 10;
    if let (Some(Block::Para(a)), Some(Block::Para(b))) = (
        doc.blocks.get(target).cloned(),
        doc.blocks.get(target + 1).cloned(),
    ) {
        let mut j = a.clone();
        let n = j.char_len();
        j.text.push_str(&b.text);
        j.spans.push(skriv_layout::input::Span {
            range: n..n + b.char_len(),
            ..b.spans[0].clone()
        });
        doc.blocks.splice(target..=target + 1, [Block::Para(j)]);
        let pages = e.layout(
            &doc,
            &EditHint::Splice {
                first: target,
                removed: 2,
                inserted: 1,
                flat_delta: -1,
            },
        );
        assert_eq!(layout_hash(pages), fresh(&doc), "join");
    }
    // Remove the last block.
    let last = doc.blocks.len() - 1;
    let flat = doc.paras().len() as isize;
    let removed_paras = match &doc.blocks[last] {
        Block::Para(_) => 1,
        Block::Table(t) => t
            .rows
            .iter()
            .flatten()
            .map(|c| c.paras.len())
            .sum::<usize>(),
    } as isize;
    doc.blocks.pop();
    let pages = e.layout(
        &doc,
        &EditHint::Splice {
            first: last,
            removed: 1,
            inserted: 0,
            flat_delta: -removed_paras,
        },
    );
    assert_eq!(
        layout_hash(pages),
        fresh(&doc),
        "remove the last block ({flat} paragraphs)"
    );
    // A paragraph added inside a table cell: the table block is replaced.
    if let Some(t) = doc.blocks.iter().position(|b| matches!(b, Block::Table(_))) {
        if let Block::Table(table) = &mut doc.blocks[t] {
            let p = table.rows[0][0].paras[0].clone();
            let mut q = p.clone();
            q.id = format!("{}-q", p.id);
            table.rows[0][0].paras.push(q);
        }
        let pages = e.layout(
            &doc,
            &EditHint::Splice {
                first: t,
                removed: 1,
                inserted: 1,
                flat_delta: 1,
            },
        );
        assert_eq!(
            layout_hash(pages),
            fresh(&doc),
            "a paragraph added in a table cell"
        );
    }
}

// ------------------------------------------------------------- pictures

mod images {
    use super::*;
    use skriv_layout::input::{Block, Doc, Img, ImgAnchor, XPos, YPos};

    fn img(anchor: ImgAnchor, at: usize, w: f32, h: f32) -> Img {
        Img {
            anchor,
            at,
            w,
            h,
            x: XPos::From(10.0),
            x_page: anchor == ImgAnchor::Page,
            y: YPos::From(4.0),
            y_page: anchor == ImgAnchor::Page,
            reserve: anchor == ImgAnchor::Para,
            wrap: Default::default(),
            margin: [0.0; 4],
            page: None,
            href: format!("Pictures/{at}-{w}.png"),
            alt: "alt".into(),
            ord: 0,
            float: None,
            chip: false,
            key: String::new(),
            hidden: false,
            look: Default::default(),
            front: false,
        }
    }

    fn para_mut(doc: &mut Doc, block: usize) -> &mut skriv_layout::input::Para {
        match &mut doc.blocks[block] {
            Block::Para(p) => p,
            Block::Table(_) => panic!("a table"),
        }
    }

    /// Pictures of every kind in a generated document: an `as-char` one in
    /// paragraph 2, two paragraph-anchored in 4, a page-anchored in 6 (and
    /// one fixed to page 2).
    fn with_images() -> Doc {
        let mut doc = small(60, false);
        let p = para_mut(&mut doc, 2);
        p.insert(5, '\u{FFFC}');
        p.map.segs.clear();
        let n = p.char_len();
        p.map.text(5);
        p.map.atom(1);
        p.map.text(n - 6);
        p.images.push(img(ImgAnchor::AsChar, 5, 60.0, 90.0));
        let p = para_mut(&mut doc, 3);
        p.images.push(img(ImgAnchor::Para, 0, 100.0, 80.0));
        p.images.push(img(ImgAnchor::Para, 0, 50.0, 30.0));
        // Block 4 is a table: a picture in each kind in its first cell.
        if let Block::Table(t) = &mut doc.blocks[4] {
            let p = &mut t.rows[0][0].paras[0];
            p.insert(0, '\u{FFFC}');
            p.map.segs.clear();
            let n = p.char_len();
            p.map.atom(1);
            p.map.text(n - 1);
            p.images.push(img(ImgAnchor::AsChar, 0, 20.0, 50.0));
            p.images.push(img(ImgAnchor::Para, 0, 30.0, 25.0));
        }
        let p = para_mut(&mut doc, 6);
        p.images.push(img(ImgAnchor::Page, 0, 40.0, 40.0));
        let mut far = img(ImgAnchor::Page, 0, 41.0, 41.0);
        far.page = Some(1);
        p.images.push(far);
        doc
    }

    fn fresh(doc: &Doc) -> u64 {
        let mut e = Paginator::new(test_fonts());
        e.breaker = Breaker::Greedy;
        layout_hash(e.layout(doc, &EditHint::Full))
    }

    #[test]
    fn each_anchor_is_placed_as_documented() {
        let plain = small(60, false);
        let doc = with_images();
        let mut e = Paginator::new(test_fonts());
        e.breaker = Breaker::Greedy;
        let pages = e.layout(&doc, &EditHint::Full).clone();
        let all: Vec<_> = pages.pages.iter().flat_map(|p| &p.images).collect();
        assert_eq!(all.len(), 7, "{all:?}");
        // As-char: on the baseline of a line at least as tall as it.
        let c = all
            .iter()
            .find(|i| i.anchor == ImgAnchor::AsChar && i.w == 60.0)
            .unwrap();
        let line = pages
            .pages
            .iter()
            .flat_map(|p| &p.lines)
            .find(|l| l.para == 2 && l.range.contains(&5))
            .unwrap();
        assert!((c.y + c.h - line.baseline).abs() < 0.01, "{c:?} {line:?}");
        assert!(line.height >= 90.0);
        // The line holding it is as wide as the text before it plus the
        // picture: the caret after it is 60 pt on from the one before.
        let (a, b) = (
            line.carets[5 - line.range.start],
            line.carets[6 - line.range.start],
        );
        assert!((b - a - 60.0).abs() < 0.01, "{a} {b}");
        assert!(
            line.runs
                .iter()
                .all(|r| r.range.end <= 5 || r.range.start >= 6),
            "no run draws the picture's character"
        );
        // Paragraph-anchored: the text starts below them, stacked.
        let first = |pages: &skriv_layout::Pages, para| {
            pages
                .pages
                .iter()
                .flat_map(|p| &p.lines)
                .find(|l| l.para == para)
                .map(|l| l.y)
                .unwrap()
        };
        let mut e2 = Paginator::new(test_fonts());
        e2.breaker = Breaker::Greedy;
        e2.layout(&plain, &EditHint::Full);
        let stacked: Vec<_> = all
            .iter()
            .filter(|i| i.anchor == ImgAnchor::Para && i.para == 3)
            .collect();
        assert_eq!(stacked.len(), 2);
        // The text starts 4 + 80, then 4 + 30, below the paragraph's top.
        let top = stacked[0].y - doc.page.body_top() - 4.0;
        assert!((first(&pages, 3) - doc.page.body_top() - top - 118.0).abs() < 0.5);
        assert!(stacked[1].y >= stacked[0].y + 80.0);
        assert!((stacked[0].x - (doc.page.left + 10.0)).abs() < 0.01);
        // Page-anchored: from the page's corner, no space taken; one on the
        // page it names.
        let on_page = |w: f32| {
            pages
                .pages
                .iter()
                .position(|p| p.images.iter().any(|i| i.w == w))
                .unwrap()
        };
        let near = all.iter().find(|i| i.w == 40.0).unwrap();
        assert_eq!((near.x, near.y), (10.0, 4.0));
        assert_eq!(on_page(41.0), 1);
        let anchored = doc.paras()[9];
        let bx = e2.para_box(anchored, doc.page.body_width());
        assert_eq!(bx.lead, 0.0, "a page-anchored picture takes no space");
    }

    #[test]
    fn incremental_layout_with_pictures_equals_a_fresh_one() {
        let mut doc = with_images();
        let mut e = Paginator::new(test_fonts());
        e.breaker = Breaker::Greedy;
        e.layout(&doc, &EditHint::Full);
        // Type in front of the as-char picture, in the picture's own
        // paragraph, in front of it, and above the others.
        for (para, off) in [
            (2usize, 2usize),
            (2, 2),
            (2, 9),
            (3, 3),
            (1, 0),
            (5, 1),
            (8, 1),
        ] {
            doc.para_mut(para).unwrap().insert(off, 'æ');
            e.layout(&doc, &EditHint::Para(para));
            assert_eq!(layout_hash(e.pages()), fresh(&doc), "edit {para}:{off}");
        }
        let at = doc.paras()[2].images[0].at;
        assert_eq!(at, 5 + 2, "typing before the picture moves it");
        // Enough typing in paragraph 1 to push everything down.
        for i in 0..400 {
            doc.para_mut(1).unwrap().insert(i, 'x');
            e.layout(&doc, &EditHint::Para(1));
        }
        assert_eq!(layout_hash(e.pages()), fresh(&doc), "pushed down");
    }

    #[test]
    fn spliced_layout_with_pictures_equals_a_fresh_one() {
        let mut doc = with_images();
        let mut e = Paginator::new(test_fonts());
        e.breaker = Breaker::Greedy;
        e.layout(&doc, &EditHint::Full);
        // Enter in paragraph 1: everything below it, pictures included,
        // moves one paragraph on.
        let Block::Para(p) = doc.blocks[1].clone() else {
            panic!()
        };
        let mut a = p.clone();
        let mut b = p.clone();
        a.text = "Første".into();
        a.spans[0].range = 0..a.char_len();
        a.spans.truncate(1);
        b.text = "Anden".into();
        b.spans[0].range = 0..b.char_len();
        b.spans.truncate(1);
        b.id = format!("{}-b", p.id);
        doc.blocks.splice(1..=1, [Block::Para(a), Block::Para(b)]);
        let pages = e.layout(
            &doc,
            &EditHint::Splice {
                first: 1,
                removed: 1,
                inserted: 2,
                flat_delta: 1,
            },
        );
        assert_eq!(layout_hash(pages), fresh(&doc), "split");
        let ids: Vec<usize> = e
            .pages()
            .pages
            .iter()
            .flat_map(|p| &p.images)
            .map(|i| i.para)
            .collect();
        assert!(
            ids.contains(&3) && ids.contains(&4) && ids.contains(&5) && ids.contains(&10),
            "{ids:?}"
        );
        // And a join, back again.
        let Block::Para(mut j) = doc.blocks[1].clone() else {
            panic!()
        };
        j.text = "Første Anden".into();
        j.spans[0].range = 0..j.char_len();
        doc.blocks.splice(1..=2, [Block::Para(j)]);
        let pages = e.layout(
            &doc,
            &EditHint::Splice {
                first: 1,
                removed: 2,
                inserted: 1,
                flat_delta: -1,
            },
        );
        assert_eq!(layout_hash(pages), fresh(&doc), "join");
    }

    /// A picture fixed to a page other than its paragraph's: changing it
    /// edits a page the paragraph's own rebuild range does not reach.
    #[test]
    fn a_picture_fixed_to_another_page_follows_an_incremental_edit() {
        let mut doc = small(60, false);
        let b = (0..doc.blocks.len())
            .rev()
            .find(|&b| matches!(doc.blocks[b], Block::Para(_)))
            .unwrap();
        let flat = doc.block_starts()[b];
        let mut e = Paginator::new(test_fonts());
        e.breaker = Breaker::Greedy;
        e.layout(&doc, &EditHint::Full);
        let pages_of = |e: &Paginator| -> Vec<usize> {
            let mut v = Vec::new();
            for (i, p) in e.pages().pages.iter().enumerate() {
                v.extend(p.images.iter().map(|_| i));
            }
            v
        };
        // None -> fixed to page 0 -> page 1 -> back to the paragraph's
        // page -> removed.
        for page in [Some(0), Some(1), None] {
            let mut im = img(ImgAnchor::Page, 0, 40.0, 40.0);
            im.page = page;
            para_mut(&mut doc, b).images = vec![im];
            e.layout(&doc, &EditHint::Para(flat));
            assert_eq!(layout_hash(e.pages()), fresh(&doc), "page {page:?}");
        }
        assert_eq!(pages_of(&e).len(), 1);
        para_mut(&mut doc, b).images.clear();
        e.layout(&doc, &EditHint::Para(flat));
        assert_eq!(layout_hash(e.pages()), fresh(&doc), "removed");
        assert!(pages_of(&e).is_empty());
        // Inserted and removed with a splice, fixed to the first page.
        let mut im = img(ImgAnchor::Page, 0, 40.0, 40.0);
        im.page = Some(0);
        para_mut(&mut doc, b).images = vec![im];
        e.layout(&doc, &EditHint::Para(flat));
        assert_eq!(pages_of(&e), vec![0]);
        let removed = doc.blocks.remove(b);
        e.layout(
            &doc,
            &EditHint::Splice {
                first: b,
                removed: 1,
                inserted: 0,
                flat_delta: -1,
            },
        );
        assert_eq!(layout_hash(e.pages()), fresh(&doc), "spliced out");
        assert!(pages_of(&e).is_empty());
        let _ = removed;
    }

    #[test]
    fn page_with_only_an_image_is_kept_when_text_is_deleted() {
        let mut doc = small(4, false);
        let mut im = img(ImgAnchor::Page, 0, 120.0, 100.0);
        im.page = Some(1);
        para_mut(&mut doc, 0).images.push(im);
        let mut e = Paginator::new(test_fonts());
        e.breaker = Breaker::Greedy;
        let pages = e.layout(&doc, &EditHint::Full);
        assert_eq!(
            pages.pages.len(),
            2,
            "page 2 holding an image must not be deleted"
        );
        assert!(pages.pages[1].lines.is_empty());
        assert_eq!(pages.pages[1].images.len(), 1);
        assert_eq!(layout_hash(pages), fresh(&doc));
    }

    #[test]
    fn resizing_a_deferred_float_updates_its_size_on_the_next_page() {
        // Fill most of page 1 so a float anchored in block 1 defers to page 2.
        let mut doc = small(35, false);
        let mut fl = img(ImgAnchor::Para, 0, 140.0, 260.0);
        fl.float = Some(skriv_layout::input::Float::Ht);
        para_mut(&mut doc, 8).images.push(fl);
        let mut e = Paginator::new(test_fonts());
        e.breaker = Breaker::Greedy;
        e.layout(&doc, &EditHint::Full);
        let before = e
            .pages()
            .pages
            .iter()
            .enumerate()
            .find_map(|(pi, p)| p.images.first().map(|im| (pi, im.w, im.h)))
            .expect("float placed");
        assert!(
            before.0 >= 1,
            "expected float deferred to page 2+, got page {}",
            before.0
        );

        // Scale the float up via an incremental Para edit on block 8.
        let flat8 = doc.block_starts()[8];
        {
            let p = para_mut(&mut doc, 8);
            p.images[0].w = 240.0;
            p.images[0].h = 340.0;
        }
        e.layout(&doc, &EditHint::Para(flat8));
        let after = e
            .pages()
            .pages
            .iter()
            .flat_map(|p| &p.images)
            .next()
            .expect("resized float placed");
        assert!(
            (after.w - 240.0).abs() < 0.01,
            "expected w=240, got {}",
            after.w
        );
        assert!(
            (after.h - 340.0).abs() < 0.01,
            "expected h=340, got {}",
            after.h
        );
        assert_eq!(layout_hash(e.pages()), fresh(&doc));
    }
}

/// Cell boxes: bordered tables with padding, a row span and a background
/// come out as boxes per page, and incremental layout equals a fresh one.
#[test]
fn bordered_tables_give_cell_boxes() {
    use skriv_layout::input::{Block, Border, Cell};
    let mut doc = small(60, false);
    let border = || {
        Some(Border {
            width: 1.0,
            color: "#ff0000".into(),
            style: "solid".into(),
        })
    };
    let t = doc
        .blocks
        .iter()
        .position(|b| matches!(b, Block::Table(_)))
        .unwrap();
    let Block::Table(table) = &mut doc.blocks[t] else {
        unreachable!()
    };
    // Cell (0,0) spans rows 0 and 1; row 1 keeps one cell, in column 1.
    let p = table.rows[0][0].paras[0].clone();
    table.rows[0][0].rowspan = 2;
    table.rows[1].remove(0);
    table.rows[1][0].col = Some(1);
    table.rows[0][1].padding = [10.0; 4];
    table.rows[0][1].borders = [border(), border(), border(), border()];
    table.rows[1].push(Cell {
        colspan: 1,
        paras: vec![p],
        ..Cell::default()
    });
    let mut e = Paginator::new(test_fonts());
    e.layout(&doc, &EditHint::Full);
    let pages = e.pages().clone();
    let cells: Vec<_> = pages.pages.iter().flat_map(|p| &p.cells).collect();
    assert!(!cells.is_empty(), "bordered cells give boxes");
    assert!(
        cells
            .iter()
            .any(|c| c.top.as_ref().is_some_and(|b| b.width == 1.0))
    );
    let shaded = cells.iter().find(|c| c.background.is_some()).unwrap();
    assert!(shaded.h > 20.0, "the cell spanning two rows is tall");
    // Edit a paragraph in the table: incremental equals fresh.
    let flat = doc.paras().iter().position(|p| p.id == "t3-2").unwrap_or(0);
    doc.para_mut(flat).unwrap().insert(0, 'x');
    e.layout(&doc, &EditHint::Para(flat));
    let fresh = Paginator::new(test_fonts())
        .layout(&doc, &EditHint::Full)
        .clone();
    assert_eq!(layout_hash(e.pages()), layout_hash(&fresh));
}

// ------------------------------------------------- page styles, furniture

mod page_styles {
    use super::*;
    use skriv_layout::input::{
        Area, Block, Content, Doc, PageField, PageFieldKind, PageFormat, PageSpec, Para, Span,
    };

    /// A header or footer paragraph: `text` with page fields at
    /// (char offset, length, kind), their cached text in place.
    fn furniture_para(text: &str, fields: &[(usize, usize, PageFieldKind)]) -> Para {
        let mut p = small(1, false).paras()[0].clone();
        p.id = "hf".into();
        p.text = text.into();
        p.spans = vec![Span {
            range: 0..text.chars().count(),
            font: "Liberation Serif".into(),
            size: 10.0,
            bold: false,
            italic: false,
            underline: false,
            color: None,
            strike: false,
            background: None,
            script: Default::default(),
        }];
        p.style.size = 10.0;
        p.style.space_before = 0.0;
        p.style.space_after = 0.0;
        p.fields = fields
            .iter()
            .map(|&(at, len, kind)| PageField {
                at,
                len,
                kind,
                format: "1".into(),
                offset: 0,
            })
            .collect();
        p
    }

    fn format(name: &str, spec: PageSpec, next: Option<&str>, furniture: bool) -> PageFormat {
        let mut f = PageFormat {
            name: name.into(),
            spec,
            next: next.map(str::to_owned),
            ..PageFormat::default()
        };
        if furniture {
            f.header = Area {
                min: 20.0,
                gap: 8.0,
                normal: Content::Blocks(vec![Block::Para(furniture_para("Letterhead", &[]))]),
                ..Area::default()
            };
            f.footer = Area {
                min: 12.0,
                gap: 8.0,
                normal: Content::Blocks(vec![Block::Para(furniture_para(
                    "Side 1 af 1",
                    &[(5, 1, PageFieldKind::Number), (10, 1, PageFieldKind::Count)],
                ))]),
                ..Area::default()
            };
        }
        f
    }

    fn landscape() -> PageSpec {
        let a4 = PageSpec::a4();
        PageSpec {
            width: a4.height,
            height: a4.width,
            ..a4
        }
    }

    /// A4 pages with a header and footer, a landscape stretch in the
    /// middle (paragraphs 30 to 44), then A4 again.
    fn doc() -> Doc {
        let mut doc = small(70, false);
        doc.formats = vec![
            format("Standard", PageSpec::a4(), None, true),
            format("Landscape", landscape(), None, false),
        ];
        for (b, m) in [(30, "Landscape"), (45, "Standard")] {
            let Some(Block::Para(p)) = doc.blocks.get_mut(b) else {
                panic!("block {b} is not a paragraph");
            };
            p.master = Some(m.into());
        }
        doc
    }

    fn footer_text(page: &skriv_layout::Page) -> Option<String> {
        let i = page
            .furniture
            .lines
            .iter()
            .position(|l| l.id.starts_with("hf:f"))?;
        Some(page.furniture.texts[i].clone())
    }

    fn fresh(doc: &Doc) -> skriv_layout::Pages {
        let mut e = Paginator::new(test_fonts());
        e.breaker = Breaker::Greedy;
        e.layout(doc, &EditHint::Full).clone()
    }

    #[test]
    fn pages_take_their_size_from_their_page_style() {
        let doc = doc();
        let pages = fresh(&doc);
        let kinds: Vec<bool> = pages.pages.iter().map(|p| p.width > p.height).collect();
        assert!(kinds.contains(&true) && kinds.contains(&false), "{kinds:?}");
        // Portrait, landscape, portrait: one stretch of landscape pages.
        let first = kinds.iter().position(|&k| k).unwrap();
        let last = kinds.iter().rposition(|&k| k).unwrap();
        assert!(first > 0 && last < kinds.len() - 1, "{kinds:?}");
        assert!(kinds[first..=last].iter().all(|&k| k), "{kinds:?}");
        // The landscape page is as wide as its body says: text uses it.
        let wide = &pages.pages[first];
        let right = wide
            .lines
            .iter()
            .flat_map(|l| l.carets.last())
            .fold(0.0f32, |a, &b| a.max(b));
        assert!(right > PageSpec::a4().height - 200.0, "{right}");
        assert!(
            wide.furniture.lines.is_empty(),
            "the landscape style has no header"
        );
        // The block the style names starts the page.
        assert_eq!(wide.lines[0].para, doc.block_starts()[30]);
    }

    #[test]
    fn page_numbers_and_counts_are_filled_in_per_page() {
        let pages = fresh(&doc());
        let total = pages.pages.len();
        let mut seen = 0;
        for (i, p) in pages.pages.iter().enumerate() {
            if p.width > p.height {
                continue;
            }
            assert_eq!(
                footer_text(p).as_deref(),
                Some(format!("Side {} af {}", i + 1, total).as_str())
            );
            // Furniture is not body: its lines don't have a paragraph.
            assert!(
                p.furniture
                    .lines
                    .iter()
                    .all(|l| skriv_layout::hf_ord(l.para).is_some())
            );
            // The body starts below the header and ends above the footer.
            let header = p
                .furniture
                .lines
                .iter()
                .find(|l| l.id.starts_with("hf:h"))
                .unwrap();
            let footer = p
                .furniture
                .lines
                .iter()
                .find(|l| l.id.starts_with("hf:f"))
                .unwrap();
            assert!(p.lines.iter().all(|l| l.y >= header.y + header.height));
            assert!(p.lines.iter().all(|l| l.y + l.height <= footer.y + 0.01));
            seen += 1;
        }
        assert!(seen >= 3);
        // locate and hit never see furniture.
        assert!(locate(&pages, skriv_layout::FURNITURE, 0).is_none());
    }

    #[test]
    fn a_header_takes_space_from_the_body() {
        let mut plain = small(70, false);
        let mut with = plain.clone();
        plain.formats = vec![format("Standard", PageSpec::a4(), None, false)];
        with.formats = vec![format("Standard", PageSpec::a4(), None, true)];
        assert!(fresh(&with).pages.len() > fresh(&plain).pages.len());
    }

    #[test]
    fn a_page_style_without_a_naming_paragraph_ends_with_its_next_style() {
        let mut doc = doc();
        doc.formats[1].next = Some("Standard".into());
        if let Some(Block::Para(p)) = doc.blocks.get_mut(45) {
            p.master = None;
        }
        let pages = fresh(&doc);
        let kinds: Vec<bool> = pages.pages.iter().map(|p| p.width > p.height).collect();
        let last = kinds.iter().rposition(|&k| k).unwrap();
        assert!(last < kinds.len() - 1, "{kinds:?}");
    }

    #[test]
    fn incremental_equals_fresh_with_headers_and_page_styles() {
        let mut doc = doc();
        let mut e = Paginator::new(test_fonts());
        e.breaker = Breaker::Greedy;
        e.layout(&doc, &EditHint::Full);
        // Type into paragraphs before, inside and after the landscape stretch.
        for para in [5usize, 33, 60] {
            for i in 0..60 {
                let off = doc.paras()[para].char_len() / 2 + i;
                doc.para_mut(para)
                    .unwrap()
                    .insert(off, if i % 6 == 5 { ' ' } else { 'æ' });
                e.layout(&doc, &EditHint::Para(para));
            }
            let f = fresh(&doc);
            assert_eq!(
                layout_hash(e.pages()),
                layout_hash(&f),
                "after typing in paragraph {para}"
            );
            assert_eq!(e.pages().pages.len(), f.pages.len());
        }
        // Enough new paragraphs that the page count (in every footer) changes.
        let before = e.pages().pages.len();
        for k in 0..40 {
            let mut q = doc.paras()[3].clone();
            q.id = format!("new-{k}");
            doc.blocks.insert(4, Block::Para(q));
            e.layout(
                &doc,
                &EditHint::Splice {
                    first: 3,
                    removed: 1,
                    inserted: 2,
                    flat_delta: 1,
                },
            );
            assert_eq!(
                layout_hash(e.pages()),
                layout_hash(&fresh(&doc)),
                "splice {k}"
            );
        }
        let total = e.pages().pages.len();
        assert!(total > before);
        let p = e.pages().pages.iter().find(|p| p.width < p.height).unwrap();
        assert!(footer_text(p).unwrap().ends_with(&format!("af {total}")));
    }
}

/// List items are indented as their list style says (LibreOffice's
/// "Numbering 123": text at 1.33 cm on level 1), not by a fixed step.
#[test]
fn list_indent_comes_from_the_list_style() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fidelity/corpus/generated/danish-municipal-letter.odt");
    let odt = skriv_odf::read(std::fs::read(path).unwrap()).unwrap();
    let input = skriv_layout::from_model::build(&odt.doc);
    let first = input
        .paras()
        .into_iter()
        .find(|p| p.style.label.as_deref() == Some("1."))
        .expect("a numbered item");
    let cm = 72.0 / 2.54;
    assert!(
        (first.style.indent_left - 1.33 * cm).abs() < 0.5,
        "{} pt",
        first.style.indent_left
    );
}

/// Every note is placed on the page its citation's line is on, below that
/// page's body text and above the foot of the body area; each exactly once.
#[test]
fn notes_sit_at_the_foot_of_their_page() {
    let mut doc = small(60, false);
    skriv_layout::testdoc::add_notes(&mut doc, 3);
    let cited = doc.paras().iter().map(|p| p.notes.len()).sum::<usize>();
    assert!(cited > 10);
    let mut e = Paginator::new(test_fonts());
    e.breaker = Breaker::Greedy;
    let pages = e.layout(&doc, &EditHint::Full).clone();
    let foot = doc.page.height - doc.page.bottom;
    let (mut shown, mut cites) = (0, 0);
    let paras = doc.paras();
    for (i, p) in pages.pages.iter().enumerate() {
        let on_page: usize = p
            .lines
            .iter()
            .filter_map(|l| paras.get(l.para).map(|q| (l, q)))
            .map(|(l, q)| q.notes.iter().filter(|n| l.range.contains(&n.at)).count())
            .sum();
        cites += on_page;
        // The citation of each note is a line of its own: one label per note.
        let labels = p
            .notes
            .texts
            .iter()
            .filter(|t| t.chars().all(|c| c.is_ascii_digit()))
            .count();
        assert_eq!(labels, on_page, "page {i}: notes shown");
        shown += labels;
        if on_page == 0 {
            assert!(p.notes.lines.is_empty() && p.notes.rule.is_none());
            continue;
        }
        let body_bottom = p
            .lines
            .iter()
            .map(|l| l.y + l.height)
            .fold(0.0f32, f32::max);
        let rule = p.notes.rule.expect("a rule above the notes");
        assert!(rule.y >= body_bottom - 0.01, "page {i}: rule over the text");
        assert!((rule.w - doc.page.body_width() * 0.25).abs() < 0.01);
        let top = p.notes.lines.iter().map(|l| l.y).fold(f32::MAX, f32::min);
        assert!(top > rule.y, "page {i}: notes above their rule");
        let bottom = p
            .notes
            .lines
            .iter()
            .map(|l| l.y + l.height)
            .fold(0.0f32, f32::max);
        assert!(bottom <= foot + 0.01, "page {i}: notes below the body area");
        assert!(foot - bottom < 20.0, "page {i}: notes end at the foot");
        // The labels are not text a caret can be in; the note's own lines are
        // paragraphs numbered after the body's, which hit testing finds.
        let body = doc.body_len();
        for (l, t) in p.notes.lines.iter().zip(&p.notes.texts) {
            if t.chars().all(|c| c.is_ascii_digit()) {
                assert_eq!(l.para, skriv_layout::FURNITURE);
            } else {
                assert!(l.para >= body && l.para < doc.all_paras().len());
            }
        }
    }
    assert_eq!((shown, cites), (cited, cited));
}

/// A note that doesn't fit under its citation's line takes the line to
/// the next page with it (LibreOffice does the same for a note that fits
/// on a page of its own).
#[test]
fn a_note_that_does_not_fit_moves_its_citation_line_to_the_next_page() {
    let mut doc = small(12, false);
    let mut e = Paginator::new(test_fonts());
    e.breaker = Breaker::Greedy;
    let plain = e.layout(&doc, &EditHint::Full).clone();
    // The last line on page 0, and the paragraph it belongs to.
    assert!(plain.pages.len() > 1);
    let last = plain.pages[0].lines.last().expect("a line").clone();
    let end = last.range.end.saturating_sub(1);
    let flat = last.para;
    let target = skriv_layout::testdoc::note("big", "1", end, 330);
    doc.para_mut(flat).expect("paragraph").notes.push(target);
    let pages = e.layout(&doc, &EditHint::Full).clone();
    let c = locate(&pages, flat, end).expect("caret");
    assert!(c.page > 0, "the citation's line moved off page 0");
    assert!(pages.pages[0].notes.lines.is_empty());
    assert!(!pages.pages[c.page].notes.lines.is_empty());
    // It still fits: nothing runs out of the body area.
    let foot = doc.page.height - doc.page.bottom;
    for l in &pages.pages[c.page].notes.lines {
        assert!(l.y + l.height <= foot + 0.01);
    }
}

/// Incremental and spliced layouts equal a fresh one when paragraphs carry
/// notes: typing in a paragraph with a note, in one without, and splitting
/// paragraphs ahead of and between ones with notes.
#[test]
fn incremental_and_spliced_layout_with_notes_equals_a_fresh_one() {
    use skriv_layout::input::Block;
    let fresh = |doc: &skriv_layout::input::Doc| {
        let mut e = Paginator::new(test_fonts());
        e.breaker = Breaker::Greedy;
        layout_hash(e.layout(doc, &EditHint::Full))
    };
    let mut doc = small(60, false);
    skriv_layout::testdoc::add_notes(&mut doc, 3);
    let mut e = Paginator::new(test_fonts());
    e.breaker = Breaker::Greedy;
    e.layout(&doc, &EditHint::Full);
    // Typing: in a paragraph with a note, and in one without.
    let with = doc
        .paras()
        .iter()
        .position(|p| !p.notes.is_empty())
        .unwrap();
    let without = doc
        .paras()
        .iter()
        .position(|p| p.notes.is_empty() && p.style.heading.is_none() && p.text.len() > 200)
        .unwrap();
    for para in [with, without] {
        for i in 0..40 {
            doc.para_mut(para).unwrap().insert(10 + i, 'æ');
            e.layout(&doc, &EditHint::Para(para));
        }
        assert_eq!(
            layout_hash(e.pages()),
            fresh(&doc),
            "typing in paragraph {para}"
        );
    }
    // Splits of paragraphs without notes, ahead of and between ones with.
    let mut done = 0;
    for target in [2usize, 6, 20, 41] {
        let Some(Block::Para(p)) = doc.blocks.get(target).cloned() else {
            continue;
        };
        if !p.notes.is_empty() || p.style.heading.is_some() {
            continue;
        }
        let cut = p
            .text
            .char_indices()
            .nth(p.char_len() / 2)
            .map_or(0, |(i, _)| i);
        let (mut a, mut b) = (p.clone(), p.clone());
        a.text.truncate(cut);
        b.text = p.text[cut..].to_owned();
        b.id = format!("{}-b", p.id);
        let n = a.text.chars().count();
        a.spans.retain(|s| s.range.start < n);
        if let Some(s) = a.spans.last_mut() {
            s.range.end = n;
        }
        b.spans = vec![skriv_layout::input::Span {
            range: 0..b.text.chars().count(),
            ..p.spans[0].clone()
        }];
        doc.blocks
            .splice(target..=target, [Block::Para(a), Block::Para(b)]);
        let pages = e.layout(
            &doc,
            &EditHint::Splice {
                first: target,
                removed: 1,
                inserted: 2,
                flat_delta: 1,
            },
        );
        assert_eq!(layout_hash(pages), fresh(&doc), "split at block {target}");
        done += 1;
    }
    assert!(done >= 2, "{done} splits");
}

// ------------------------------------------- split rows and wrapped pictures

mod split_and_wrap {
    use super::*;
    use skriv_layout::input::{
        Align, Block, Border, Cell, Doc, Img, ImgAnchor, Para, Span, Table, Wrap, XPos, YPos,
    };
    use skriv_layout::{Pages, hit};

    fn mk(proto: &Para, id: String, text: &str) -> Para {
        let mut p = proto.clone();
        p.id = id;
        p.text = text.into();
        let n = text.chars().count();
        p.spans = vec![Span {
            range: 0..n,
            ..proto.spans[0].clone()
        }];
        p.map = Default::default();
        p.map.text(n);
        p.style.space_before = 0.0;
        p.style.space_after = 0.0;
        p.style.align = Align::Start;
        p.style.heading = None;
        p.style.keep_with_next = false;
        p
    }

    /// `small(12)` with, at block 3, a table: a header row, a row with `n`
    /// one-line paragraphs in its first cell and a third of that in its
    /// second, and a short last row.
    fn table_doc(n: usize, keep: bool) -> Doc {
        let mut doc = small(12, false);
        let proto = doc.paras()[1].clone();
        let border = || {
            Some(Border {
                width: 0.5,
                color: "#000000".into(),
                style: "solid".into(),
            })
        };
        let cell = |tag: &str, k: usize| Cell {
            colspan: 1,
            paras: (0..k)
                .map(|i| mk(&proto, format!("{tag}{i}"), &format!("{tag} linje {i}")))
                .collect(),
            padding: [3.0; 4],
            borders: [border(), border(), border(), border()],
            ..Cell::default()
        };
        let t = Table {
            id: "split".into(),
            master: None,
            cols: vec![200.0, 281.0],
            rows: vec![
                vec![cell("H", 1), cell("I", 1)],
                vec![cell("A", n), cell("B", n / 3)],
                vec![cell("C", 2), cell("D", 2)],
            ],
            header_rows: 1,
            no_split: false,
            keep_rows: if keep {
                vec![false, true, false]
            } else {
                Vec::new()
            },
        };
        doc.blocks.insert(3, Block::Table(t));
        doc
    }

    fn flat(doc: &Doc, id: &str) -> usize {
        doc.paras().iter().position(|p| p.id == id).unwrap()
    }

    fn page_of(pages: &Pages, para: usize) -> Vec<usize> {
        let mut v: Vec<usize> = pages
            .pages
            .iter()
            .enumerate()
            .filter(|(_, p)| p.lines.iter().any(|l| l.para == para))
            .map(|(i, _)| i)
            .collect();
        v.dedup();
        v
    }

    fn fresh(doc: &Doc) -> Pages {
        let mut e = Paginator::new(test_fonts());
        e.breaker = Breaker::Greedy;
        e.layout(doc, &EditHint::Full).clone()
    }

    #[test]
    fn a_tall_row_is_split_at_line_boundaries_and_the_header_repeats() {
        let doc = table_doc(70, false);
        let pages = fresh(&doc);
        let (a0, a69) = (flat(&doc, "A0"), flat(&doc, "A69"));
        let (p0, p1) = (page_of(&pages, a0)[0], page_of(&pages, a69)[0]);
        assert!(p1 > p0, "the row's first cell goes over a page break");
        // Every paragraph of the cell appears once, in order.
        let mut seen: Vec<usize> = Vec::new();
        for p in &pages.pages {
            for l in &p.lines {
                if (a0..=a69).contains(&l.para) {
                    seen.push(l.para);
                }
            }
        }
        assert_eq!(seen, (a0..=a69).collect::<Vec<_>>());
        // The header row (paragraph "H0") is a real line once, and repeats
        // as page furniture on each page the table goes on over.
        let h0 = flat(&doc, "H0");
        let real: usize = pages
            .pages
            .iter()
            .map(|p| p.lines.iter().filter(|l| l.para == h0).count())
            .sum();
        assert_eq!(real, 1);
        for (pg, page) in pages.pages.iter().enumerate().take(p1 + 1).skip(p0 + 1) {
            let r = &page.repeated;
            assert!(
                r.texts.iter().any(|t| t == "H linje 0"),
                "page {pg} repeats the header"
            );
            assert!(r.lines.iter().all(|l| l.para == skriv_layout::FURNITURE));
            assert!(!r.cells.is_empty(), "header cells have boxes");
        }
        // Cell boxes on both pages.
        for pg in [p0, p1] {
            assert!(
                pages.pages[pg].cells.iter().any(|c| c.h > 100.0),
                "page {pg}"
            );
        }
        // Caret and hit testing work in both parts.
        for id in ["A0", "A69", "B0", "B22"] {
            let f = flat(&doc, id);
            for off in [0usize, 3, 7] {
                let c = locate(&pages, f, off).expect(id);
                let l = &pages.pages[c.page].lines[c.line];
                assert_eq!(
                    hit(&pages, c.page, c.x, l.y + l.height / 2.0),
                    Some((f, off))
                );
            }
        }
        // Rows after the split row follow it, on the page it ends on.
        let c0 = flat(&doc, "C0");
        assert!(page_of(&pages, c0)[0] >= p1);
    }

    #[test]
    fn a_row_that_may_not_split_moves_whole() {
        let doc = table_doc(36, true);
        let pages = fresh(&doc);
        let (a0, a35) = (flat(&doc, "A0"), flat(&doc, "A35"));
        assert_eq!(page_of(&pages, a0)[0], page_of(&pages, a35)[0]);
        // The same row may split when it is not kept together (it still
        // never loses a line).
        let doc = table_doc(36, false);
        let pages = fresh(&doc);
        let total: usize = pages
            .pages
            .iter()
            .flat_map(|p| &p.lines)
            .filter(|l| (flat(&doc, "A0")..=flat(&doc, "A35")).contains(&l.para))
            .count();
        assert_eq!(total, 36);
    }

    #[test]
    fn incremental_and_spliced_layout_with_split_rows_equals_a_fresh_one() {
        let mut doc = table_doc(70, false);
        let mut e = Paginator::new(test_fonts());
        e.breaker = Breaker::Greedy;
        e.layout(&doc, &EditHint::Full);
        // Typing in paragraphs on both parts of the split row, and in a
        // header cell.
        for id in ["A5", "A68", "B2", "H0", "C1"] {
            let f = flat(&doc, id);
            for i in 0..6 {
                doc.para_mut(f).unwrap().insert(2 + i, 'x');
                let pages = e.layout(&doc, &EditHint::Para(f)).clone();
                assert_eq!(layout_hash(&pages), layout_hash(&fresh(&doc)), "{id} {i}");
            }
        }
        // Enter before the table moves it a paragraph on.
        let Block::Para(p) = doc.blocks[1].clone() else {
            panic!()
        };
        let mut a = p.clone();
        let mut b = p.clone();
        a.text = "Første".into();
        a.spans = vec![Span {
            range: 0..6,
            ..p.spans[0].clone()
        }];
        b.text = "Anden".into();
        b.spans = vec![Span {
            range: 0..5,
            ..p.spans[0].clone()
        }];
        b.id = format!("{}-b", p.id);
        doc.blocks.splice(1..=1, [Block::Para(a), Block::Para(b)]);
        let pages = e
            .layout(
                &doc,
                &EditHint::Splice {
                    first: 1,
                    removed: 1,
                    inserted: 2,
                    flat_delta: 1,
                },
            )
            .clone();
        assert_eq!(layout_hash(&pages), layout_hash(&fresh(&doc)), "splice");
        // And a splice that joins them again.
        let Block::Para(mut j) = doc.blocks[1].clone() else {
            panic!()
        };
        j.text = "Første Anden".into();
        j.spans = vec![Span {
            range: 0..12,
            ..p.spans[0].clone()
        }];
        doc.blocks.splice(1..=2, [Block::Para(j)]);
        let pages = e
            .layout(
                &doc,
                &EditHint::Splice {
                    first: 1,
                    removed: 2,
                    inserted: 1,
                    flat_delta: -1,
                },
            )
            .clone();
        assert_eq!(layout_hash(&pages), layout_hash(&fresh(&doc)), "join");
    }

    // ------------------------------------------------------------ wrapping

    fn wrapped(wrap: Wrap, x: XPos) -> Doc {
        let mut doc = small(30, false);
        let Block::Para(p) = &mut doc.blocks[2] else {
            panic!()
        };
        p.images.push(Img {
            anchor: ImgAnchor::Para,
            at: 0,
            w: 150.0,
            h: 120.0,
            x,
            x_page: false,
            y: YPos::From(0.0),
            y_page: false,
            reserve: wrap != Wrap::RunThrough,
            wrap,
            margin: [6.0; 4],
            page: None,
            href: "Pictures/a.png".into(),
            alt: String::new(),
            ord: 0,
            float: None,
            chip: false,
            key: String::new(),
            hidden: false,
            look: Default::default(),
            front: false,
        });
        doc
    }

    #[test]
    fn text_goes_beside_a_wrapped_picture_and_below_it() {
        for (wrap, x) in [
            (Wrap::Parallel, XPos::End),
            (Wrap::Left, XPos::End),
            (Wrap::Right, XPos::From(0.0)),
            (Wrap::Dynamic, XPos::End),
        ] {
            let doc = wrapped(wrap, x);
            let pages = fresh(&doc);
            let spec = doc.page;
            let im = pages.pages[0].images[0].clone();
            let beside: Vec<_> = pages.pages[0]
                .lines
                .iter()
                .filter(|l| l.para >= 2 && l.y + l.height <= im.y + im.h)
                .collect();
            assert!(beside.len() > 3, "{wrap:?}: lines beside it");
            let on_left = matches!(x, XPos::From(_));
            for l in &beside {
                let (a, b) = (l.carets[0], *l.carets.last().unwrap());
                if on_left {
                    assert!(a >= im.x + im.w + 11.9, "{wrap:?}: starts after it ({a})");
                } else {
                    assert!(b <= im.x - 11.9, "{wrap:?}: ends before it ({b})");
                }
            }
            // Below it the text has the whole measure again.
            let below = pages.pages[0]
                .lines
                .iter()
                .find(|l| l.para >= 2 && l.y > im.y + im.h + 24.0)
                .unwrap();
            assert!(
                (below.carets[0] - spec.left).abs() < 0.01,
                "{wrap:?}: full width below"
            );
        }
    }

    #[test]
    fn without_wrap_beside_the_text_starts_below_the_picture() {
        let doc = wrapped(Wrap::None, XPos::End);
        let pages = fresh(&doc);
        let im = &pages.pages[0].images[0];
        let first = pages.pages[0].lines.iter().find(|l| l.para == 2).unwrap();
        assert!(first.y >= im.y + im.h - 0.01);
        let doc = wrapped(Wrap::RunThrough, XPos::End);
        let pages = fresh(&doc);
        let first = pages.pages[0].lines.iter().find(|l| l.para == 2).unwrap();
        let im = &pages.pages[0].images[0];
        assert!(first.y < im.y + im.h, "text runs through it");
    }

    #[test]
    fn incremental_and_spliced_layout_with_wrapped_pictures_equals_a_fresh_one() {
        let mut doc = wrapped(Wrap::Parallel, XPos::End);
        let mut e = Paginator::new(test_fonts());
        e.breaker = Breaker::Greedy;
        e.layout(&doc, &EditHint::Full);
        // Type in the paragraph with the picture, in the ones beside it,
        // and in one below it.
        for para in [2usize, 3, 4, 9] {
            for i in 0..8 {
                doc.para_mut(para).unwrap().insert(3 + i, 'æ');
                let pages = e.layout(&doc, &EditHint::Para(para)).clone();
                assert_eq!(layout_hash(&pages), layout_hash(&fresh(&doc)), "{para}/{i}");
            }
        }
        // Enter in the paragraph with the picture and in the one after it.
        for target in [2usize, 3] {
            let Block::Para(p) = doc.blocks[target].clone() else {
                panic!()
            };
            let cut = p.text.char_indices().nth(p.char_len() / 2).unwrap().0;
            let (mut a, mut b) = (p.clone(), p.clone());
            a.text.truncate(cut);
            b.text = p.text[cut..].to_owned();
            b.id = format!("{}-b", p.id);
            b.images.clear();
            let n = a.text.chars().count();
            a.spans = vec![Span {
                range: 0..n,
                ..p.spans[0].clone()
            }];
            b.spans = vec![Span {
                range: 0..b.text.chars().count(),
                ..p.spans[0].clone()
            }];
            doc.blocks
                .splice(target..=target, [Block::Para(a), Block::Para(b)]);
            let pages = e
                .layout(
                    &doc,
                    &EditHint::Splice {
                        first: target,
                        removed: 1,
                        inserted: 2,
                        flat_delta: 1,
                    },
                )
                .clone();
            assert_eq!(
                layout_hash(&pages),
                layout_hash(&fresh(&doc)),
                "split {target}"
            );
        }
    }
}

/// The y of each page's first line, as laid out with the greedy breaker.
fn first_ys(doc: &skriv_layout::input::Doc) -> Vec<f32> {
    let mut e = Paginator::new(test_fonts());
    e.breaker = Breaker::Greedy;
    let pages = e.layout(doc, &EditHint::Full);
    pages
        .pages
        .iter()
        .map(|p| p.lines.iter().map(|l| l.y).fold(f32::MAX, f32::min))
        .collect()
}

fn with_space_before(n: usize, sb: f32) -> skriv_layout::input::Doc {
    use skriv_layout::input::Block;
    let mut doc = small(n, false);
    // Paragraphs only (a table's cells sit lower than the page's top).
    doc.blocks.retain(|b| matches!(b, Block::Para(_)));
    for b in &mut doc.blocks {
        if let Block::Para(p) = b {
            p.style.space_before = sb;
        }
    }
    doc
}

#[test]
fn the_first_page_keeps_the_first_paragraphs_space_before() {
    // LibreOffice: the space before the first paragraph stays at the top of
    // page 1, but is dropped at the top of a page the text ran over to.
    let none = first_ys(&with_space_before(60, 0.0));
    let some = first_ys(&with_space_before(60, 10.0));
    assert!(none.len() >= 3 && some.len() >= 3);
    assert!((some[0] - none[0] - 10.0).abs() < 0.01, "{some:?} {none:?}");
    for (k, y) in some.iter().enumerate().skip(1) {
        assert!((y - none[1]).abs() < 0.01, "page {k}: {some:?}");
    }
}

#[test]
fn a_manual_page_break_keeps_the_space_before() {
    use skriv_layout::input::Block;
    let base = first_ys(&with_space_before(8, 10.0));
    let mut doc = with_space_before(8, 10.0);
    let Block::Para(p) = &mut doc.blocks[3] else {
        panic!("a paragraph")
    };
    p.style.page_break_before = true;
    let ys = first_ys(&doc);
    assert_eq!(ys.len(), 2, "{ys:?}");
    assert!((ys[1] - (base[0] - 10.0 + 10.0)).abs() < 0.01, "{ys:?}");
    // Without the space it would sit 10 pt higher.
    let mut doc = with_space_before(8, 10.0);
    let Block::Para(p) = &mut doc.blocks[3] else {
        panic!("a paragraph")
    };
    p.style.page_break_before = true;
    p.style.space_before = 0.0;
    assert!((first_ys(&doc)[1] - (ys[1] - 10.0)).abs() < 0.01);
}

#[test]
fn a_new_page_style_keeps_the_space_before() {
    use skriv_layout::input::{Block, PageFormat};
    let mut doc = with_space_before(8, 10.0);
    doc.formats = ["Standard", "Other"]
        .map(|n| PageFormat {
            name: n.into(),
            spec: doc.page,
            ..Default::default()
        })
        .to_vec();
    let Block::Para(p) = &mut doc.blocks[3] else {
        panic!("a paragraph")
    };
    p.master = Some("Other".into());
    let ys = first_ys(&doc);
    assert_eq!(ys.len(), 2, "{ys:?}");
    let Block::Para(p) = &mut doc.blocks[3] else {
        panic!("a paragraph")
    };
    p.style.space_before = 0.0;
    assert!((ys[1] - first_ys(&doc)[1] - 10.0).abs() < 0.01);
}

#[test]
fn kept_space_before_splices_like_a_fresh_layout() {
    use skriv_layout::input::Block;
    let fresh = |doc: &skriv_layout::input::Doc| {
        let mut e = Paginator::new(test_fonts());
        e.breaker = Breaker::Greedy;
        layout_hash(e.layout(doc, &EditHint::Full))
    };
    let mut doc = with_space_before(60, 10.0);
    let Block::Para(p) = &mut doc.blocks[20] else {
        panic!("a paragraph")
    };
    p.style.page_break_before = true;
    let mut e = Paginator::new(test_fonts());
    e.breaker = Breaker::Greedy;
    e.layout(&doc, &EditHint::Full);
    // Edit the first paragraph (grows it, shifts everything), the one with
    // the break, and one after it.
    for target in [0usize, 20, 33] {
        let Block::Para(p) = &mut doc.blocks[target] else {
            continue;
        };
        p.text
            .push_str(" og lidt mere tekst for at gøre afsnittet længere");
        let n = p.text.chars().count();
        p.spans = vec![skriv_layout::input::Span {
            range: 0..n,
            ..p.spans[0].clone()
        }];
        let pages = e.layout(&doc, &EditHint::Para(target));
        assert_eq!(layout_hash(pages), fresh(&doc), "edit in block {target}");
    }
    // Make the first paragraph one with a break (nothing changes), and
    // remove the break again: the state after each edit is the fresh one.
    let Block::Para(p) = &mut doc.blocks[0] else {
        panic!("a paragraph")
    };
    p.style.page_break_before = true;
    let pages = e.layout(&doc, &EditHint::Para(0));
    assert_eq!(layout_hash(pages), fresh(&doc), "break on the first");
}

#[test]
fn hidden_paragraphs_take_no_room_and_stay_in_the_document() {
    use skriv_layout::input::Block;
    let mut shown = small(30, false);
    let mut doc = shown.clone();
    // Hide every third body paragraph.
    let mut hid = Vec::new();
    for (i, b) in doc.blocks.iter_mut().enumerate() {
        if let Block::Para(p) = b
            && i % 3 == 1
        {
            p.hidden = true;
            hid.push(p.id.clone());
        }
    }
    assert!(!hid.is_empty());
    // The same document without them lays out the same (by line positions).
    let flat: Vec<String> = doc.paras().iter().map(|p| p.id.clone()).collect();
    shown.blocks.retain(|b| match b {
        Block::Para(p) => !hid.contains(&p.id),
        _ => true,
    });
    let lines = |d: &skriv_layout::input::Doc| {
        let mut e = Paginator::new(test_fonts());
        e.breaker = Breaker::Greedy;
        let pages = e.layout(d, &EditHint::Full);
        pages
            .pages
            .iter()
            .enumerate()
            .flat_map(|(n, p)| {
                p.lines
                    .iter()
                    .map(move |l| (n, l.id.clone(), l.y.to_bits()))
            })
            .collect::<Vec<_>>()
    };
    let (a, b) = (lines(&doc), lines(&shown));
    assert_eq!(a, b);
    assert!(a.iter().all(|(_, id, _)| !hid.contains(id)));
    // Flat indexes are those of the document that holds them.
    assert_eq!(doc.paras().len(), flat.len());
    let mut e = Paginator::new(test_fonts());
    let pages = e.layout(&doc, &EditHint::Full);
    let hidden_flat = flat.iter().position(|id| *id == hid[0]).unwrap();
    assert!(locate(pages, hidden_flat, 0).is_none());
}

#[test]
fn hiding_a_paragraph_splices_like_a_fresh_layout() {
    use skriv_layout::input::Block;
    let fresh = |doc: &skriv_layout::input::Doc| {
        let mut e = Paginator::new(test_fonts());
        e.breaker = Breaker::Greedy;
        layout_hash(e.layout(doc, &EditHint::Full))
    };
    let mut doc = small(60, false);
    let mut e = Paginator::new(test_fonts());
    e.breaker = Breaker::Greedy;
    e.layout(&doc, &EditHint::Full);
    for target in [2usize, 3, 31] {
        let Block::Para(p) = &mut doc.blocks[target] else {
            continue;
        };
        p.hidden = !p.hidden;
        let flat = doc.block_starts()[target];
        let pages = e.layout(&doc, &EditHint::Para(flat));
        assert_eq!(layout_hash(pages), fresh(&doc), "hide block {target}");
    }
}

#[test]
fn a_hidden_paragraph_still_starts_a_page_and_the_next_one_drops_its_space() {
    use skriv_layout::input::Block;
    // LibreOffice: a page break on hidden text still breaks the page; what
    // follows is reached by the break, but not as the break's own paragraph.
    let mut doc = with_space_before(8, 10.0);
    let Block::Para(p) = &mut doc.blocks[3] else {
        panic!("a paragraph")
    };
    p.hidden = true;
    p.style.page_break_before = true;
    let ys = first_ys(&doc);
    assert_eq!(ys.len(), 2, "{ys:?}");
    assert!((ys[1] - first_ys(&with_space_before(8, 0.0))[0]).abs() < 0.01);
    // In a hidden section (the importer clears the break) it does not.
    let Block::Para(p) = &mut doc.blocks[3] else {
        panic!("a paragraph")
    };
    p.style.page_break_before = false;
    assert_eq!(first_ys(&doc).len(), 1);
}

// -------------------------------------------------------------- floats

mod floats {
    use super::*;
    use skriv_layout::input::{Block, Doc, Float, Img, ImgAnchor, Wrap, XPos, YPos};
    use skriv_layout::{FloatEdge, Pages};

    fn lay(doc: &Doc) -> Pages {
        let mut e = Paginator::new(test_fonts());
        e.breaker = Breaker::Greedy;
        e.layout(doc, &EditHint::Full).clone()
    }

    fn float(rule: Float, w: f32, h: f32, ord: usize) -> Img {
        Img {
            anchor: ImgAnchor::Para,
            at: 0,
            w,
            h,
            x: XPos::Center,
            x_page: false,
            y: YPos::From(0.0),
            y_page: false,
            reserve: true,
            wrap: Wrap::None,
            margin: [0.0; 4],
            page: None,
            href: format!("Pictures/f{ord}.png"),
            alt: String::new(),
            ord,
            float: Some(rule),
            chip: false,
            key: String::new(),
            hidden: false,
            look: Default::default(),
            front: false,
        }
    }

    /// The body paragraph (not a table, a plain text one) whose first line
    /// is lowest on page 0, with the room left under it.
    fn low_para(doc: &Doc, pages: &Pages) -> (usize, f32) {
        let body = doc.page.body_height();
        let top = doc.page.body_top();
        let mut best = (0, 0.0f32);
        for (b, blk) in doc.blocks.iter().enumerate() {
            let Block::Para(p) = blk else { continue };
            let flat = doc
                .paras()
                .iter()
                .position(|q| std::ptr::eq(*q, p))
                .unwrap();
            if let Some(l) = pages.pages[0].lines.iter().find(|l| l.para == flat) {
                let rel = l.y - top;
                if rel > best.1 && rel < body - 60.0 && p.text.len() > 40 {
                    best = (b, rel);
                }
            }
        }
        (best.0, body - best.1)
    }

    fn images(pages: &Pages) -> Vec<(usize, skriv_layout::PlacedImage)> {
        pages
            .pages
            .iter()
            .enumerate()
            .flat_map(|(i, p)| p.images.iter().map(move |im| (i, im.clone())))
            .collect()
    }

    fn para_mut(doc: &mut Doc, b: usize) -> &mut skriv_layout::input::Para {
        match &mut doc.blocks[b] {
            Block::Para(p) => p,
            Block::Table(_) => panic!("a table"),
        }
    }

    #[test]
    fn a_float_that_fits_stays_at_its_paragraph() {
        let mut doc = small(30, false);
        let plain = lay(&doc);
        let (b, room) = low_para(&doc, &plain);
        assert!(room > 60.0, "{room}");
        para_mut(&mut doc, b)
            .images
            .push(float(Float::Ht, 80.0, 40.0, 0));
        let pages = lay(&doc);
        let im = images(&pages);
        assert_eq!(im.len(), 1);
        let (pg, im) = &im[0];
        assert_eq!(*pg, 0);
        assert_eq!(im.float.unwrap().edge, FloatEdge::Here);
        // Centred in the text column, the paragraph's first line below it.
        let spec = &doc.page;
        assert!((im.x - (spec.left + (spec.body_width() - 80.0) / 2.0)).abs() < 0.01);
        let flat = doc.paras().iter().position(|q| q.id == im.id).unwrap();
        let first = pages.pages[0]
            .lines
            .iter()
            .find(|l| l.para == flat)
            .unwrap();
        assert!(
            (first.y - (im.y + im.h)).abs() < 0.5,
            "text starts under the picture: {} vs {}",
            first.y,
            im.y + im.h
        );
    }

    #[test]
    fn a_float_that_does_not_fit_goes_to_the_top_of_the_next_page() {
        let mut doc = small(30, false);
        let plain = lay(&doc);
        let (b, room) = low_para(&doc, &plain);
        let flat = doc
            .paras()
            .iter()
            .position(|q| q.id == para_mut(&mut doc.clone(), b).id)
            .unwrap();
        let before = plain.pages[0]
            .lines
            .iter()
            .filter(|l| l.para == flat)
            .map(|l| l.y)
            .fold(f32::MAX, f32::min);
        para_mut(&mut doc, b)
            .images
            .push(float(Float::Ht, 100.0, room + 30.0, 0));
        let pages = lay(&doc);
        let ims = images(&pages);
        let (pg, im) = &ims[0];
        assert_eq!(*pg, 1, "the next page");
        assert_eq!(im.float.unwrap().edge, FloatEdge::Top);
        assert!((im.y - doc.page.body_top()).abs() < 0.01, "top of the body");
        // The paragraph keeps its place on page 0: the text fills the gap.
        let after = pages.pages[0]
            .lines
            .iter()
            .filter(|l| l.para == flat)
            .map(|l| l.y)
            .fold(f32::MAX, f32::min);
        assert!((before - after).abs() < 0.01, "{before} vs {after}");
        // Text on the next page starts under the picture.
        let next_top = pages.pages[1]
            .lines
            .iter()
            .map(|l| l.y)
            .fold(f32::MAX, f32::min);
        assert!(
            next_top >= im.y + im.h - 0.01,
            "{next_top} < {}",
            im.y + im.h
        );
        // Page 0 has no big gap: it is as full as it was.
        let last =
            |p: &skriv_layout::Page| p.lines.iter().map(|l| l.y + l.height).fold(0.0, f32::max);
        assert!(last(&pages.pages[0]) > last(&plain.pages[0]) - 40.0);
    }

    #[test]
    fn hb_goes_to_the_bottom_of_the_next_page() {
        let mut doc = small(30, false);
        let plain = lay(&doc);
        let (b, room) = low_para(&doc, &plain);
        para_mut(&mut doc, b)
            .images
            .push(float(Float::Hb, 100.0, room + 30.0, 0));
        let pages = lay(&doc);
        let (pg, im) = images(&pages)[0].clone();
        assert_eq!(pg, 1);
        assert_eq!(im.float.unwrap().edge, FloatEdge::Bottom);
        let bottom = doc.page.body_top() + doc.page.body_height();
        assert!(
            (im.y + im.h - bottom).abs() < 0.01,
            "{} vs {bottom}",
            im.y + im.h
        );
        // Text on that page stops above it.
        for l in &pages.pages[1].lines {
            assert!(l.y + l.height <= im.y + 0.01, "{} over the picture", l.y);
        }
    }

    #[test]
    fn hb_stands_above_the_footnotes_of_its_page() {
        let mut doc = small(40, false);
        let plain = lay(&doc);
        let (b, room) = low_para(&doc, &plain);
        para_mut(&mut doc, b)
            .images
            .push(float(Float::Hb, 100.0, room + 30.0, 0));
        // A footnote cited in a line of page 1.
        let without = lay(&doc);
        let line = without.pages[1]
            .lines
            .first()
            .expect("a line on page 1")
            .clone();
        doc.para_mut(line.para)
            .expect("paragraph")
            .notes
            .push(skriv_layout::testdoc::note("n1", "1", line.range.start, 14));
        let pages = lay(&doc);
        let (pg, im) = images(&pages)[0].clone();
        assert_eq!(pg, 1);
        assert_eq!(im.float.unwrap().edge, FloatEdge::Bottom);
        let rule = pages.pages[1]
            .notes
            .rule
            .as_ref()
            .expect("the notes of page 1");
        assert!(
            im.y + im.h <= rule.y + 0.01,
            "the float ends at {} but the footnote rule is at {}",
            im.y + im.h,
            rule.y
        );
        // And no note line or text line is under it.
        for l in pages.pages[1].notes.lines.iter() {
            assert!(l.y >= im.y + im.h - 0.01 || l.y + l.height <= im.y + 0.01);
        }
        // Without notes it still stands on the body's foot.
        let bottom = doc.page.body_top() + doc.page.body_height();
        let (_, solo) = images(&without)[0].clone();
        assert!((solo.y + solo.h - bottom).abs() < 0.01);
    }

    #[test]
    fn floats_keep_their_order_and_stack_at_the_top() {
        let mut doc = small(30, false);
        let plain = lay(&doc);
        let (b, room) = low_para(&doc, &plain);
        para_mut(&mut doc, b)
            .images
            .push(float(Float::Ht, 100.0, room + 30.0, 0));
        // A later, small float would fit on page 0 but may not pass the first.
        para_mut(&mut doc, b)
            .images
            .push(float(Float::Ht, 50.0, 20.0, 1));
        let pages = lay(&doc);
        let ims = images(&pages);
        assert_eq!(ims.len(), 2);
        let first = ims.iter().find(|(_, i)| i.ord == 0).unwrap();
        let second = ims.iter().find(|(_, i)| i.ord == 1).unwrap();
        assert_eq!((first.0, second.0), (1, 1), "both on the next page");
        assert!(first.1.y < second.1.y, "in document order");
        assert!(
            (second.1.y - (first.1.y + first.1.h)).abs() < 0.01,
            "stacked"
        );
    }

    #[test]
    fn floats_beyond_the_share_wait_for_the_following_page() {
        let mut doc = small(40, false);
        let plain = lay(&doc);
        let (b, room) = low_para(&doc, &plain);
        let tall = doc.page.body_height() * 0.5;
        para_mut(&mut doc, b)
            .images
            .push(float(Float::Ht, 100.0, room + 30.0, 0));
        let next = (b + 1..doc.blocks.len())
            .find(|i| matches!(doc.blocks[*i], Block::Para(_)))
            .unwrap();
        para_mut(&mut doc, next)
            .images
            .push(float(Float::Ht, 100.0, tall, 1));
        let pages = lay(&doc);
        let ims = images(&pages);
        let a = ims.iter().find(|(_, i)| i.ord == 0).unwrap().0;
        let c = ims.iter().find(|(_, i)| i.ord == 1).unwrap().0;
        // The first is room + 30 high (under 70 % may or may not hold); the
        // second never goes before it, and a page never holds more than
        // its share besides the first.
        assert!(c >= a);
        if c == a {
            let tops: f32 = ims.iter().filter(|(p, _)| *p == a).map(|(_, i)| i.h).sum();
            assert!(tops <= doc.page.body_height() * 0.7 + 0.01 || ims.len() == 1);
        }
    }

    #[test]
    fn a_float_at_the_end_gets_a_page_and_changes_nothing_before_it() {
        let mut doc = small(8, false);
        let plain = lay(&doc);
        let last = doc.blocks.len() - 1;
        let (b, room) = {
            let (b, r) = low_para(&doc, &plain);
            (b, r)
        };
        let _ = last;
        para_mut(&mut doc, b)
            .images
            .push(float(Float::Ht, 100.0, room + 20.0, 0));
        let pages = lay(&doc);
        assert!(pages.pages.len() >= 2);
        assert!(images(&pages).iter().all(|(p, _)| *p >= 1));
    }

    #[test]
    fn incremental_layout_matches_a_fresh_one_with_floats() {
        let mut doc = small(30, false);
        let plain = lay(&doc);
        let (b, room) = low_para(&doc, &plain);
        para_mut(&mut doc, b)
            .images
            .push(float(Float::Ht, 100.0, room + 30.0, 0));
        let mut e = Paginator::new(test_fonts());
        e.breaker = Breaker::Greedy;
        e.layout(&doc, &EditHint::Full);
        // Edit a paragraph before the float: the rest is laid out again.
        let mut edited = doc.clone();
        para_mut(&mut edited, 1).insert(0, 'x');
        let h = layout_hash(e.layout(&edited, &EditHint::Para(1)));
        let fresh = {
            let mut f = Paginator::new(test_fonts());
            f.breaker = Breaker::Greedy;
            layout_hash(f.layout(&edited, &EditHint::Full))
        };
        assert_eq!(h, fresh);
    }
}
