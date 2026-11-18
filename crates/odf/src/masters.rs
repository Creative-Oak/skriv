// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! A read-only parse of `styles.xml`'s page styles: master pages with
//! their headers and footers as model blocks, and the page layouts they
//! name. See [`skriv_model::MasterPage`].

use skriv_model::{HeaderFooter, MasterPage, PageLayout, PartKind};

use crate::import::Importer;
use crate::xml;

pub(crate) fn read(text: &str) -> Vec<MasterPage> {
    let Ok(tree) = xml::parse(text) else {
        return Vec::new();
    };
    let imp = Importer {
        src: text,
        tree: &tree,
        part: PartKind::Styles,
    };
    // Page layouts live in the automatic styles (and, in some writers, in
    // the named ones).
    let mut layouts = Vec::new();
    for holder in ["office:automatic-styles", "office:styles"] {
        let Some(h) = tree.child(tree.root, holder) else {
            continue;
        };
        for &c in tree.node(h).children() {
            let n = tree.node(c);
            if n.name() != Some("style:page-layout") {
                continue;
            }
            let props = |kind: &str| {
                tree.child(c, kind)
                    .and_then(|s| tree.child(s, "style:header-footer-properties"))
                    .map(|p| imp.attrs(p))
            };
            layouts.push(PageLayout {
                name: n.attr("style:name").unwrap_or("").to_owned(),
                usage: n.attr("style:page-usage").map(str::to_owned),
                attrs: tree
                    .child(c, "style:page-layout-properties")
                    .map(|p| imp.attrs(p))
                    .unwrap_or_default(),
                header: props("style:header-style"),
                footer: props("style:footer-style"),
            });
        }
    }
    let Some(ms) = tree.child(tree.root, "office:master-styles") else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for &m in tree.node(ms).children() {
        let n = tree.node(m);
        if n.name() != Some("style:master-page") {
            continue;
        }
        let part = |name: &str| {
            tree.child(m, name).map(|e| HeaderFooter {
                display: tree.node(e).attr("style:display") != Some("false"),
                blocks: imp.blocks(e),
            })
        };
        let layout_name = n.attr("style:page-layout-name").map(str::to_owned);
        out.push(MasterPage {
            name: n.attr("style:name").unwrap_or("").to_owned(),
            display_name: n.attr("style:display-name").map(str::to_owned),
            next: n.attr("style:next-style-name").map(str::to_owned),
            layout: layout_name
                .as_deref()
                .and_then(|l| layouts.iter().find(|p| p.name == l))
                .cloned(),
            layout_name,
            header: part("style:header"),
            header_left: part("style:header-left"),
            header_first: part("style:header-first"),
            footer: part("style:footer"),
            footer_left: part("style:footer-left"),
            footer_first: part("style:footer-first"),
        });
    }
    out
}
