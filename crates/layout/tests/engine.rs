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
fn knuth_plass_hyphenates_danish() {
    let doc = small(40, true);
    let pages = Paginator::new(test_fonts())
        .layout(&doc, &EditHint::Full)
        .clone();
    assert!(pages.pages.iter().flat_map(|p| &p.lines).any(|l| l.hyphen));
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
        let input = skriv_layout::from_model::build(&odt.doc);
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
