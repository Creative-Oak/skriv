// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Company Document Master: applies brand typography, heading colours,
//! persistent header/footer logos and text, page numbering, and Table of
//! Contents preset styling in a single undo step without touching body text.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use skriv_crdt::codec;
use skriv_crdt::logical::{LNode, OBJ, Para, Props, Run};
use skriv_layout::EditHint;
use skriv_model::{Frame, Inline, NodeId, NodeMeta, PropertySet, StyleChild, StyleEntry};

use crate::pagesetup::{page_field_json, para_has_page_number, valid_hex_color};
use crate::pictures::{MAX_PICTURE_BYTES, sniff};
use crate::toc::TocSettings;
use crate::{Editor, Kind, Outcome};

/// Marker prop on header/footer paragraphs managed by the company master, so
/// re-applying updates them in place without duplicating logos or footer notes.
const MASTER_TAG: &str = "skriv:master-slot";

fn default_logo_place() -> String {
    "footer".to_owned()
}

fn default_page_numbers() -> String {
    "of".to_owned()
}

fn default_toc_preset() -> String {
    "modern".to_owned()
}

/// Specification of a company document master (sent from the host brand config).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct DocumentMaster {
    /// Metric-compatible document font family (e.g. `"Carlito"`, `"Liberation Sans"`).
    #[serde(default)]
    pub font: String,
    /// Brand hex colour for headings (`"#rrggbb"`).
    #[serde(default)]
    pub heading_color: String,
    /// Where to place the company logo: `"footer"`, `"header"`, or `"none"`.
    #[serde(default = "default_logo_place")]
    pub logo_place: String,
    /// Persistent footer text (company name, confidentiality note, etc.).
    #[serde(default)]
    pub footer_text: String,
    /// Page number format: `"none"`, `"plain"`, `"page"`, `"of"`, or `"slash"`.
    #[serde(default = "default_page_numbers")]
    pub page_numbers: String,
    /// Hide repeating header/footer on cover page 1 (`header-first` / `footer-first`).
    #[serde(default)]
    pub different_first_page: bool,
    /// Table of Contents visual preset: `"modern"`, `"classic"`, `"compact"`, `"minimal"`.
    #[serde(default = "default_toc_preset")]
    pub toc_preset: String,
    /// Optional brand hex colour for TOC title (defaults to `heading_color`).
    #[serde(default)]
    pub toc_color: String,
}

impl Default for DocumentMaster {
    fn default() -> Self {
        Self {
            font: "Carlito".to_owned(),
            heading_color: "#1f4f7a".to_owned(),
            logo_place: default_logo_place(),
            footer_text: String::new(),
            page_numbers: default_page_numbers(),
            different_first_page: false,
            toc_preset: default_toc_preset(),
            toc_color: String::new(),
        }
    }
}

fn is_master_para(p: &Para) -> bool {
    p.props.get(MASTER_TAG).is_some_and(|v| v == "1")
}

fn apply_text_props(children: &mut Vec<StyleChild>, pairs: &[(String, String)]) {
    if pairs.is_empty() {
        return;
    }
    if let Some(ps) = children.iter_mut().find_map(|c| match c {
        StyleChild::Props(p) if p.name == "style:text-properties" => Some(p),
        _ => None,
    }) {
        for (a, v) in pairs {
            ps.attrs.set(a, v.clone());
        }
        ps.meta.dirty = true;
    } else {
        let mut attrs = skriv_model::Attrs::default();
        for (a, v) in pairs {
            attrs.set(a, v.clone());
        }
        children.push(StyleChild::Props(PropertySet {
            meta: NodeMeta::new(),
            name: "style:text-properties".to_owned(),
            attrs,
            children: Vec::new(),
        }));
    }
}

fn toc_settings_for_master(existing: Option<TocSettings>, master: &DocumentMaster) -> TocSettings {
    let base = existing.unwrap_or_default();
    let title_accent = valid_hex_color(&master.toc_color)
        .or_else(|| valid_hex_color(&master.heading_color))
        .unwrap_or("#1f4f7a")
        .to_owned();
    let font = master.font.trim().to_owned();

    match master.toc_preset.as_str() {
        "classic" => TocSettings {
            leader: "dotted".to_owned(),
            font: if font.is_empty() {
                "Liberation Serif".to_owned()
            } else {
                font
            },
            title_size: Some(16.0),
            entry_size: Some(11.0),
            color: String::new(),
            title_color: title_accent,
            bold_top_level: true,
            spacing: "normal".to_owned(),
            ..base
        },
        "compact" => TocSettings {
            leader: "dotted".to_owned(),
            font,
            title_size: Some(14.0),
            entry_size: Some(10.0),
            color: String::new(),
            title_color: title_accent,
            bold_top_level: false,
            spacing: "compact".to_owned(),
            ..base
        },
        "minimal" => TocSettings {
            leader: "solid".to_owned(),
            font: if font.is_empty() {
                "Liberation Sans".to_owned()
            } else {
                font
            },
            title_size: Some(14.0),
            entry_size: Some(10.0),
            color: "#5a6270".to_owned(),
            title_color: title_accent,
            bold_top_level: false,
            spacing: "normal".to_owned(),
            ..base
        },
        // "modern" (default)
        _ => TocSettings {
            leader: "none".to_owned(),
            font: if font.is_empty() {
                "Carlito".to_owned()
            } else {
                font
            },
            title_size: Some(16.0),
            entry_size: Some(10.0),
            color: "#374151".to_owned(),
            title_color: title_accent,
            bold_top_level: true,
            spacing: "relaxed".to_owned(),
            ..base
        },
    }
}

impl Editor {
    /// Update `style:text-properties` on a named paragraph style in the CRDT.
    fn patch_named_style_text_props(&mut self, style_name: &str, pairs: &[(String, String)]) {
        if pairs.is_empty() {
            return;
        }
        let found = self
            .crdt
            .styles_with("named:")
            .into_iter()
            .find_map(|(suffix, json)| {
                let entry: StyleEntry = serde_json::from_str(&json).ok()?;
                let StyleEntry::Style(ref s) = entry else {
                    return None;
                };
                (s.family() == Some("paragraph") && s.name() == Some(style_name))
                    .then(|| (format!("named:{suffix}"), entry))
            });
        let Some((key, mut entry)) = found else {
            return;
        };
        let StyleEntry::Style(ref mut st) = entry else {
            return;
        };
        apply_text_props(&mut st.children, pairs);
        st.meta.dirty = true;
        self.crdt.put_style(&key, &codec::style_json(&entry));
        self.named_added = true;
    }

    fn put_master_hf_para(
        &mut self,
        present: &[(String, Props, Vec<LNode>)],
        style: &str,
        slot: &str,
        para: Para,
        replace_pn: bool,
    ) {
        let id = codec::hf_id(style, slot);
        if let Some((_, props, kids)) = present.iter().find(|(i, ..)| *i == id) {
            if props.contains_key("@removed") {
                self.crdt.set_container_prop(&id, "@removed", None);
            }
            if props.contains_key("@display") {
                self.crdt.set_container_prop(&id, "@display", None);
            }
            let paras: Vec<&Para> = kids
                .iter()
                .filter_map(|n| match n {
                    LNode::Para(p) => Some(p),
                    _ => None,
                })
                .collect();
            let remove_ids: Vec<&str> = paras
                .iter()
                .filter(|p| {
                    is_master_para(p)
                        || (replace_pn && para_has_page_number(p))
                        || (paras.len() == 1 && p.text().trim().is_empty())
                })
                .map(|p| p.id.as_str())
                .collect();
            if let Some(anchor) = remove_ids.first().copied() {
                self.crdt.insert_para_after(anchor, &para);
                for pid in remove_ids {
                    self.crdt.delete_block(pid);
                }
            } else if let Some(last) = paras.last() {
                self.crdt.insert_para_after(&last.id, &para);
            }
        } else {
            let mut props = Props::new();
            props.insert("@master".into(), style.to_owned());
            props.insert("@slot".into(), slot.to_owned());
            self.crdt.add_hf(&LNode::Container {
                id,
                kind: codec::HF_KIND.into(),
                props,
                children: vec![LNode::Para(para)],
            });
        }
    }

    fn clear_master_hf_slot(
        &mut self,
        present: &[(String, Props, Vec<LNode>)],
        style: &str,
        slot: &str,
    ) {
        let id = codec::hf_id(style, slot);
        let Some((_, _, kids)) = present.iter().find(|(i, ..)| *i == id) else {
            return;
        };
        let paras: Vec<&Para> = kids
            .iter()
            .filter_map(|n| match n {
                LNode::Para(p) => Some(p),
                _ => None,
            })
            .collect();
        let master_ids: Vec<&str> = paras
            .iter()
            .filter(|p| is_master_para(p))
            .map(|p| p.id.as_str())
            .collect();
        if master_ids.is_empty() {
            return;
        }
        let remaining_non_empty = paras
            .iter()
            .filter(|p| !master_ids.contains(&p.id.as_str()) && !p.text().trim().is_empty())
            .count();
        if remaining_non_empty == 0 {
            self.crdt.set_container_prop(&id, "@removed", Some("1"));
        } else {
            for pid in master_ids {
                self.crdt.delete_block(pid);
            }
        }
    }

    fn set_first_page_blank(
        &mut self,
        present: &[(String, Props, Vec<LNode>)],
        style: &str,
        kind: &str,
        hide_first: bool,
    ) {
        let first_slot = format!("{kind}-first");
        let first_id = codec::hf_id(style, &first_slot);
        if hide_first {
            if let Some((_, props, kids)) = present.iter().find(|(i, ..)| *i == first_id) {
                if props.contains_key("@removed") {
                    self.crdt.set_container_prop(&first_id, "@removed", None);
                }
                if props.contains_key("@display") {
                    self.crdt.set_container_prop(&first_id, "@display", None);
                }
                let paras: Vec<&Para> = kids
                    .iter()
                    .filter_map(|n| match n {
                        LNode::Para(p) => Some(p),
                        _ => None,
                    })
                    .collect();
                let remove_ids: Vec<&str> = paras
                    .iter()
                    .filter(|p| is_master_para(p) || para_has_page_number(p))
                    .map(|p| p.id.as_str())
                    .collect();
                if !remove_ids.is_empty() {
                    if remove_ids.len() == paras.len() {
                        let empty = Para {
                            id: NodeId::mint().0,
                            props: Props::new(),
                            runs: Vec::new(),
                        };
                        self.crdt.insert_para_after(&paras[0].id, &empty);
                    }
                    for pid in remove_ids {
                        self.crdt.delete_block(pid);
                    }
                }
            } else {
                let mut pprops = Props::new();
                if let Some(s) = self.hf_style(kind == "footer") {
                    pprops.insert("@style".into(), s);
                }
                let empty = Para {
                    id: NodeId::mint().0,
                    props: pprops,
                    runs: Vec::new(),
                };
                let mut cprops = Props::new();
                cprops.insert("@master".into(), style.to_owned());
                cprops.insert("@slot".into(), first_slot);
                self.crdt.add_hf(&LNode::Container {
                    id: first_id,
                    kind: codec::HF_KIND.into(),
                    props: cprops,
                    children: vec![LNode::Para(empty)],
                });
            }
        } else if let Some((_, _, kids)) = present.iter().find(|(i, ..)| *i == first_id) {
            let all_empty_or_master = kids.iter().all(|n| match n {
                LNode::Para(p) => {
                    p.text().trim().is_empty() || is_master_para(p) || para_has_page_number(p)
                }
                _ => false,
            });
            if all_empty_or_master {
                self.crdt
                    .set_container_prop(&first_id, "@removed", Some("1"));
            }
        }
    }

    /// Apply a company document master (typography, heading colours, repeating
    /// header/footer logo & text, page numbers, and TOC styling) in one undo step.
    pub fn apply_document_master(
        &mut self,
        master: &DocumentMaster,
        logo_bytes: Option<Vec<u8>>,
        now: f64,
    ) -> Outcome {
        let style = self
            .page_style(0)
            .unwrap_or_else(|| "Standard".to_owned());
        if self.page_setup(&style).is_some_and(|s| s.locked) {
            return self.refuse("the header or footer can't be edited yet");
        }

        let logo_place = match master.logo_place.as_str() {
            "header" => "header",
            "none" => "none",
            _ => "footer",
        };
        let page_numbers = match master.page_numbers.as_str() {
            "none" | "plain" | "page" | "of" | "slash" => master.page_numbers.as_str(),
            _ => "of",
        };
        let font = master.font.trim();
        let heading_color = valid_hex_color(&master.heading_color).map(str::to_owned);
        let footer_text = master.footer_text.trim();

        // Register optional company logo media before opening the undoable edit step.
        let logo_run: Option<Run> = if logo_place != "none" {
            logo_bytes
                .filter(|b| !b.is_empty() && b.len() <= MAX_PICTURE_BYTES)
                .and_then(|bytes| {
                    let s = sniff(&bytes)?;
                    let (mut w, mut h) = s.points();
                    let (max_w, max_h) = if logo_place == "header" {
                        (120.0_f32, 22.0_f32)
                    } else {
                        (92.0_f32, 16.0_f32)
                    };
                    let k = (max_w / w).min(max_h / h).min(1.0);
                    w = (w * k).max(8.0);
                    h = (h * k).max(8.0);
                    let href = self.add_picture(bytes, &s);
                    let frame = Frame::picture("CompanyLogo", &href, w, h);
                    let obj = codec::object_json(&Inline::Frame(frame));
                    Some(Run {
                        text: OBJ.to_string(),
                        marks: BTreeMap::from([("obj".into(), obj)]),
                    })
                })
        } else {
            None
        };

        let existing_toc = self.toc_settings();
        let has_toc = self.has_toc();

        self.end_group();
        let caret = self.caret;
        self.begin(Kind::Structure, caret, now);

        // 1. Document typography & heading brand colour on named paragraph styles.
        if !font.is_empty() {
            let font_pairs = vec![
                ("style:font-name".to_owned(), font.to_owned()),
                ("style:font-name-asian".to_owned(), font.to_owned()),
                ("style:font-name-complex".to_owned(), font.to_owned()),
            ];
            self.ensure_standard_style("Text_20_body");
            for name in ["Standard", "Text_20_body", "Header", "Footer"] {
                self.patch_named_style_text_props(name, &font_pairs);
            }
        }
        let mut heading_pairs: Vec<(String, String)> = Vec::new();
        if !font.is_empty() {
            heading_pairs.push(("style:font-name".to_owned(), font.to_owned()));
            heading_pairs.push(("style:font-name-asian".to_owned(), font.to_owned()));
            heading_pairs.push(("style:font-name-complex".to_owned(), font.to_owned()));
        }
        if let Some(ref c) = heading_color {
            heading_pairs.push(("fo:color".to_owned(), c.clone()));
        }
        if !heading_pairs.is_empty() {
            for h in ["Heading_20_1", "Heading_20_2", "Heading_20_3"] {
                self.ensure_standard_style(h);
            }
            for h in ["Heading", "Title", "Heading_20_1", "Heading_20_2", "Heading_20_3"] {
                self.patch_named_style_text_props(h, &heading_pairs);
            }
        }

        // 2. Repeating Header & Footer (logo, persistent footer text, page numbers).
        let present: Vec<(String, Props, Vec<LNode>)> = self.crdt.hf_containers();
        let total = self.pages().pages.len().max(1);

        // Helper for shared muted typography on master header/footer paragraphs.
        let header_style = self.hf_style(false);
        let footer_style = self.hf_style(true);
        let hf_props = |footer: bool, align: &str| -> Props {
            let mut props = Props::new();
            props.insert(MASTER_TAG.into(), "1".into());
            if let Some(s) = if footer { &footer_style } else { &header_style } {
                props.insert("@style".into(), s.clone());
            }
            props.insert(crate::format::ALIGN_KEY.into(), align.into());
            if !font.is_empty() {
                for k in crate::format::ValueProp::Font.keys() {
                    props.insert(k, font.to_owned());
                }
            }
            for k in crate::format::ValueProp::Size.keys() {
                props.insert(k, "8.5pt".to_owned());
            }
            for k in crate::format::ValueProp::Color.keys() {
                props.insert(k, "#5a6270".to_owned());
            }
            props
        };

        // Header slot
        if logo_place == "header"
            && let Some(ref lrun) = logo_run
        {
            let hpara = Para {
                id: NodeId::mint().0,
                props: hf_props(false, "start"),
                runs: vec![lrun.clone()],
            };
            self.put_master_hf_para(&present, &style, "header", hpara, false);
            self.set_first_page_blank(&present, &style, "header", master.different_first_page);
        } else {
            self.clear_master_hf_slot(&present, &style, "header");
            if !master.different_first_page {
                self.set_first_page_blank(&present, &style, "header", false);
            }
        }

        // Footer slot
        let footer_has_logo = logo_place == "footer" && logo_run.is_some();
        let footer_has_pn = page_numbers != "none";
        if footer_has_logo || !footer_text.is_empty() || footer_has_pn {
            let mut runs: Vec<Run> = Vec::new();
            let txt = |s: &str| Run {
                text: s.to_owned(),
                marks: BTreeMap::new(),
            };
            if footer_has_logo && let Some(ref lrun) = logo_run {
                runs.push(lrun.clone());
            }
            if !footer_text.is_empty() {
                if !runs.is_empty() {
                    runs.push(txt("   "));
                }
                runs.push(txt(footer_text));
            }
            if footer_has_pn {
                if !runs.is_empty() {
                    runs.push(txt("   ·   "));
                }
                let pn = Run {
                    text: OBJ.to_string(),
                    marks: BTreeMap::from([(
                        "obj".into(),
                        page_field_json(false, "1", 1, total),
                    )]),
                };
                let pc = || Run {
                    text: OBJ.to_string(),
                    marks: BTreeMap::from([(
                        "obj".into(),
                        page_field_json(true, "1", 1, total),
                    )]),
                };
                match page_numbers {
                    "page" => {
                        runs.push(txt("Page "));
                        runs.push(pn);
                    }
                    "of" => {
                        runs.push(txt("Page "));
                        runs.push(pn);
                        runs.push(txt(" of "));
                        runs.push(pc());
                    }
                    "slash" => {
                        runs.push(pn);
                        runs.push(txt(" / "));
                        runs.push(pc());
                    }
                    _ => runs.push(pn),
                }
            }
            let align = if footer_has_logo || !footer_text.is_empty() {
                "start"
            } else {
                "end"
            };
            let fpara = Para {
                id: NodeId::mint().0,
                props: hf_props(true, align),
                runs,
            };
            self.put_master_hf_para(&present, &style, "footer", fpara, footer_has_pn);
            self.set_first_page_blank(&present, &style, "footer", master.different_first_page);
        } else {
            self.clear_master_hf_slot(&present, &style, "footer");
            self.set_first_page_blank(&present, &style, "footer", false);
        }

        // 3. Persistent TOC styling (updates existing TOC to the company preset).
        let toc_updated = if has_toc {
            let cfg = toc_settings_for_master(existing_toc, master);
            self.apply_toc_in_tx(&cfg)
        } else {
            false
        };

        self.crdt.commit();
        self.rebuild();

        let mut prior_dirty = Vec::new();
        if toc_updated {
            prior_dirty.extend(self.relayout(&EditHint::Full));
            prior_dirty.extend(self.settle_toc_passes());
            // Rebuild once after TOC entries settle so automatic styles for body
            // and header/footer slots are minted in canonical document order.
            self.rebuild();
        }
        let mut out = self.finish(EditHint::Full, true, caret);
        if !prior_dirty.is_empty() {
            out.dirty.extend(prior_dirty);
            out.dirty.retain(|p| *p < out.pages);
            out.dirty.sort_unstable();
            out.dirty.dedup();
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tiny_png() -> Vec<u8> {
        // Minimal valid 2x2 PNG with IHDR header so sniff() accepts it.
        let mut out = vec![
            0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, // signature
            0, 0, 0, 13, b'I', b'H', b'D', b'R', // IHDR len + tag
            0, 0, 0, 64, // width 64
            0, 0, 0, 20, // height 20
            8, 6, 0, 0, 0, // RGBA
            0, 0, 0, 0, // CRC placeholder
            0, 0, 0, 0, b'I', b'D', b'A', b'T',
        ];
        out.extend_from_slice(&[0, 0, 0, 0]);
        out
    }

    #[test]
    fn master_applies_footer_logo_text_pagenums_headings_and_toc_in_one_undo() {
        let bytes = std::fs::read(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../packages/app/public/samples/table-of-contents.odt"),
        )
        .expect("read table-of-contents.odt");
        let font_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../layout/fonts");
        let fonts: Vec<Vec<u8>> = skriv_layout::fonts::FILES
            .iter()
            .filter_map(|f| std::fs::read(font_dir.join(f)).ok())
            .collect();
        let mut ed = Editor::open(bytes, fonts).expect("open sample");
        let master = DocumentMaster {
            font: "Carlito".into(),
            heading_color: "#255e86".into(),
            logo_place: "footer".into(),
            footer_text: "Alder & Co · Confidential".into(),
            page_numbers: "of".into(),
            different_first_page: false,
            toc_preset: "modern".into(),
            toc_color: "#255e86".into(),
        };

        let out = ed.apply_document_master(&master, Some(tiny_png()), 1000.0);
        assert!(out.ok, "apply_document_master failed: {:?}", out.error);

        // Footer should now be active and contain both the logo image and footer text + page number.
        let pg0 = &ed.pages().pages[0];
        assert!(
            !pg0.furniture.images.is_empty(),
            "expected company logo image in page 0 furniture"
        );
        let footer_text: String = ed
            .input()
            .hf_paras()
            .iter()
            .map(|p| p.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        assert!(
            footer_text.contains("Alder & Co"),
            "expected footer text in furniture, got: {footer_text:?}"
        );
        assert!(
            footer_text.contains("Page 1 of"),
            "expected page numbers in furniture, got: {footer_text:?}"
        );

        // TOC settings should reflect the company master's modern preset and brand colour.
        let toc = ed.toc_settings().expect("sample has TOC");
        assert_eq!(toc.leader, "none");
        assert_eq!(toc.title_color, "#255e86");
        assert_eq!(toc.font, "Carlito");

        // Re-applying is idempotent (no duplicate logo images).
        let out2 = ed.apply_document_master(&master, Some(tiny_png()), 2000.0);
        assert!(out2.ok);
        assert_eq!(
            ed.pages().pages[0].furniture.images.len(),
            1,
            "re-applying master must not duplicate the footer logo"
        );

        // Single undo reverts cleanly.
        let u1 = ed.undo();
        assert!(u1.ok);
        let u2 = ed.undo();
        assert!(u2.ok);
        assert!(
            ed.pages().pages[0].furniture.images.is_empty(),
            "undoing master should remove the inserted footer logo"
        );
    }
}
