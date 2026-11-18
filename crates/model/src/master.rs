// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Page styles as a reader sees them: master pages
//! (`office:master-styles/style:master-page`) with their headers and
//! footers, and the page layouts they name.
//!
//! Read-only. Master pages are not part of [`crate::Document`] (the CRDT
//! and the writer never see them); they stay in `styles.xml`'s source
//! bytes, which is how saving preserves them.

use crate::{Attrs, Block};

/// `style:page-layout`: size, margins and the header and footer areas,
/// as the attributes the file gives (lengths unparsed, as in the source).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PageLayout {
    pub name: String,
    /// `style:page-usage`: all, left, right or mirrored.
    pub usage: Option<String>,
    /// `style:page-layout-properties`: `fo:page-width`, `fo:margin-top`,
    /// `style:print-orientation` and the like.
    pub attrs: Attrs,
    /// `style:header-style/style:header-footer-properties`, if the layout
    /// has a header style.
    pub header: Option<Attrs>,
    /// The same for the footer.
    pub footer: Option<Attrs>,
}

/// The content of one header or footer element.
#[derive(Clone, Debug, PartialEq)]
pub struct HeaderFooter {
    /// `style:display` is not "false".
    pub display: bool,
    pub blocks: Vec<Block>,
}

/// `style:master-page`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MasterPage {
    pub name: String,
    pub display_name: Option<String>,
    /// `style:page-layout-name`.
    pub layout_name: Option<String>,
    /// `style:next-style-name`: the master page of the page after this
    /// one's last.
    pub next: Option<String>,
    /// The layout `layout_name` names, if the file has it.
    pub layout: Option<PageLayout>,
    pub header: Option<HeaderFooter>,
    pub header_left: Option<HeaderFooter>,
    pub header_first: Option<HeaderFooter>,
    pub footer: Option<HeaderFooter>,
    pub footer_left: Option<HeaderFooter>,
    pub footer_first: Option<HeaderFooter>,
}
