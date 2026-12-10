// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Shared ODF/XML parsing helpers (entities, start-tag attributes, lengths,
//! and hex colours).

/// Unescape the five predefined XML entities.
pub fn unescape_xml(s: &str) -> String {
    if !s.contains('&') {
        return s.to_owned();
    }
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

/// The value of attribute `name` in start tag `tag` (entities undone).
/// Matches `name` preceded by whitespace, followed by `=` and a single- or
/// double-quoted value.
pub fn tag_attr(tag: &str, name: &str) -> Option<String> {
    let mut from = 0;
    while let Some(i) = tag[from..].find(name) {
        let at = from + i;
        let before = tag[..at].chars().next_back();
        let rest = &tag[at + name.len()..];
        from = at + name.len();
        if !before.is_some_and(char::is_whitespace) {
            continue;
        }
        let rest = rest.trim_start().strip_prefix('=')?.trim_start();
        let q = rest.chars().next().filter(|c| *c == '"' || *c == '\'')?;
        let body = &rest[1..];
        let end = body.find(q)?;
        return Some(unescape_xml(&body[..end]));
    }
    None
}

/// An ODF length in points (`pt`, `cm`, `mm`, `in`/`inch`, `pc`, `px`, or
/// bare number). Percentages and unknown units return `None`.
pub fn length_pt(v: &str) -> Option<f64> {
    let v = v.trim();
    let split = v
        .find(|c: char| c.is_ascii_alphabetic() || c == '%')
        .unwrap_or(v.len());
    let (num, unit) = v.split_at(split);
    let n: f64 = num.trim().parse().ok()?;
    Some(match unit {
        "pt" | "" => n,
        "cm" => n * 72.0 / 2.54,
        "mm" => n * 72.0 / 25.4,
        "in" | "inch" => n * 72.0,
        "pc" => n * 12.0,
        "px" => n * 0.75,
        _ => return None,
    })
}

/// Validate a 6-digit hex colour (with or without leading `#`) and return
/// the 6 hex digits.
pub fn hex_digits(v: &str) -> Option<&str> {
    let v = v.trim().trim_start_matches('#');
    (v.len() == 6 && v.chars().all(|c| c.is_ascii_hexdigit())).then_some(v)
}

/// `#rrggbb` (lower case) from an ODF colour; `None` for `transparent` and
/// anything that is not `#` followed by 6 hex digits.
pub fn hex_color(v: &str) -> Option<String> {
    let h = v.trim().strip_prefix('#')?;
    (h.len() == 6 && h.chars().all(|c| c.is_ascii_hexdigit()))
        .then(|| format!("#{}", h.to_ascii_lowercase()))
}
