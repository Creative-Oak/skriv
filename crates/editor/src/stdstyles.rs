// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The standard paragraph styles a document may lack: "Overskrift 1" to "6"
//! and "Brødtekst". A file made by something that never used a level-3
//! heading has no style for it, but the style menu offers it all the same, so
//! choosing it makes the style, the way LibreOffice's own templates have it
//! (`Heading_20_3`, outline level 3). The style goes in the store like the
//! caption and contents styles, so everyone in the document has it.

use skriv_crdt::codec;
use skriv_model::{Attrs, NodeMeta, PropertySet, Style, StyleChild, StyleEntry};

use crate::Editor;

/// Point size of each heading level.
const SIZES: [&str; 6] = ["18pt", "14pt", "12pt", "11pt", "10.5pt", "10pt"];

/// The heading level of a standard name (`Heading_20_3` is 3).
fn heading_level(name: &str) -> Option<usize> {
    let n: usize = name.strip_prefix("Heading_20_")?.parse().ok()?;
    (1..=6).contains(&n).then_some(n)
}

fn props(name: &str, pairs: &[(&str, &str)]) -> StyleChild {
    let mut attrs = Attrs::default();
    for &(k, v) in pairs {
        attrs.set(k, v);
    }
    StyleChild::Props(PropertySet {
        meta: NodeMeta::new(),
        name: name.into(),
        attrs,
        children: Vec::new(),
    })
}

fn style(
    name: &str,
    display: &str,
    parent: Option<&str>,
    extra: &[(&str, &str)],
    children: Vec<StyleChild>,
) -> StyleEntry {
    let mut a = Attrs::default();
    a.set("style:name", name);
    a.set("style:display-name", display);
    a.set("style:family", "paragraph");
    if let Some(p) = parent {
        a.set("style:parent-style-name", p);
    }
    a.set("style:class", "text");
    for &(k, v) in extra {
        a.set(k, v);
    }
    StyleEntry::Style(Style {
        meta: NodeMeta::new(),
        default: false,
        attrs: a,
        children,
    })
}

impl Editor {
    /// Whether the document has the paragraph style `name` or it is one of
    /// the standard ones that [`Editor::ensure_standard_style`] can make.
    pub(crate) fn is_known_style(&self, name: &str) -> bool {
        self.styles.find("paragraph", name).is_some()
            || heading_level(name).is_some()
            || name == "Text_20_body"
    }

    /// Make the standard style `name` if it is one of them and the document
    /// has none by that name. False when it is not one of them.
    pub(crate) fn ensure_standard_style(&mut self, name: &str) -> bool {
        if self.styles.find("paragraph", name).is_some() {
            return true;
        }
        let has = |s: &Self, n: &str| s.styles.find("paragraph", n).is_some();
        let standard = has(self, "Standard").then_some("Standard");
        let entry = if let Some(level) = heading_level(name) {
            let parent = if has(self, "Heading") {
                Some("Heading")
            } else {
                standard
            };
            let next = if has(self, "Text_20_body") {
                "Text_20_body"
            } else {
                "Standard"
            };
            let level_text = level.to_string();
            // blank.odt's own values: levels 1 and 2 as Heading, 3 and up a little closer.
            let top = if level <= 2 { "0.42cm" } else { "0.35cm" };
            style(
                name,
                &format!("Heading {level}"),
                parent,
                &[
                    ("style:next-style-name", next),
                    ("style:default-outline-level", &level_text),
                ],
                vec![
                    props(
                        "style:paragraph-properties",
                        &[
                            ("fo:margin-top", top),
                            ("fo:margin-bottom", "0.21cm"),
                            ("fo:keep-with-next", "always"),
                        ],
                    ),
                    props(
                        "style:text-properties",
                        &[
                            ("fo:font-size", SIZES[level - 1]),
                            ("fo:font-weight", "bold"),
                        ],
                    ),
                ],
            )
        } else if name == "Text_20_body" {
            style(
                name,
                "Text body",
                standard,
                &[],
                vec![props(
                    "style:paragraph-properties",
                    &[("fo:margin-top", "0cm"), ("fo:margin-bottom", "0.247cm")],
                )],
            )
        } else {
            return false;
        };
        self.mint_style(&format!("paragraph:{name}"), entry);
        true
    }

    /// Put a style the document lacked in the store and the style list. The
    /// key comes from what the style is (`named:std:paragraph:Heading_20_3`),
    /// never from how many styles there are: two peers that make the same
    /// style meet in one entry, and two that make different ones cannot
    /// overwrite each other. Saved styles follow the keys' order.
    pub(crate) fn mint_style(&mut self, tag: &str, entry: StyleEntry) {
        let key = format!("named:std:{tag}");
        self.crdt.put_style(&key, &codec::style_json(&entry));
        self.styles.named.push(entry);
        self.named_added = true;
    }
}
