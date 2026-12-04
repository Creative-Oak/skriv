// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

use super::styles::{Kind, StyleSheet};
use crate::names;
use crate::pkg::{self, Package};

/// The ODF names of an original package's styles and the Word ids they came
/// from, so the writer can give a style back the id it had.
#[derive(Clone, Debug, Default)]
pub struct StyleIndex {
    by_odf: Vec<(String, String)>,
    ids: Vec<String>,
}

impl StyleIndex {
    pub fn from_package(pkg: &Package, main: &str) -> StyleIndex {
        let rels = pkg::read_rels(pkg, main);
        let sheet = rels
            .iter()
            .find(|r| r.kind == "styles")
            .map(|r| pkg::resolve(main, &r.target))
            .and_then(|p| pkg.xml(&p).ok().flatten())
            .map(|root| StyleSheet::parse(&root))
            .unwrap_or_default();
        let mut idx = StyleIndex::default();
        for s in &sheet.styles {
            idx.ids.push(s.id.clone());
            if matches!(s.kind, Kind::Paragraph | Kind::Character) {
                idx.by_odf
                    .push((names::odf_name(&s.id, &s.name), s.id.clone()));
            }
        }
        idx
    }

    pub fn id_of(&self, odf: &str) -> Option<String> {
        self.by_odf
            .iter()
            .find(|(o, _)| o == odf)
            .map(|(_, i)| i.clone())
    }

    pub fn has(&self, id: &str) -> bool {
        self.ids.iter().any(|i| i == id)
    }
}
