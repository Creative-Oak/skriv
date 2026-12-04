// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Writing a parsed element back out.

use crate::dom::{Node, esc_attr, esc_text};

impl Node {
    /// Serialise the element with its canonical prefixes (the part's root
    /// must declare them; the writers' roots do).
    pub fn to_xml(&self) -> String {
        let mut o = String::new();
        self.write_xml(&mut o);
        o
    }

    fn write_xml(&self, o: &mut String) {
        o.push('<');
        o.push_str(&self.name);
        for (k, v) in &self.attrs {
            o.push(' ');
            o.push_str(k);
            o.push_str("=\"");
            esc_attr(v, o);
            o.push('"');
        }
        if self.children.is_empty() && self.text.is_empty() {
            o.push_str("/>");
            return;
        }
        o.push('>');
        esc_text(&self.text, o);
        for c in &self.children {
            c.write_xml(o);
        }
        o.push_str("</");
        o.push_str(&self.name);
        o.push('>');
    }
}
