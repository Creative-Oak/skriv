// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Date and time formats: ODF's `number:date-style` and `number:time-style`
//! (the part that fields' `style:data-style-name` points at), read from the
//! style's source text, written as new source text, formatted in Danish for
//! a given clock, and converted to and from Word's picture strings
//! (`DATE \@ "d. MMMM yyyy"`). The date and time are always passed in (the
//! model has no clock), so the result is deterministic.

/// A local date and time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Clock {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

impl Clock {
    /// 0 for Monday to 6 for Sunday.
    pub fn weekday(&self) -> usize {
        // Days since 1970-01-01 (a Thursday), by the civil-calendar rule.
        let y = i64::from(self.year) - i64::from(self.month <= 2);
        let era = y.div_euclid(400);
        let yoe = y - era * 400;
        let m = i64::from(self.month);
        let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + i64::from(self.day) - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        let days = era * 146_097 + doe - 719_468;
        (days + 3).rem_euclid(7) as usize
    }

    /// `2026-12-04`, as `text:date-value` has it.
    pub fn date_value(&self) -> String {
        format!("{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }

    /// `18:16:42`, as `text:time-value` has it.
    pub fn time_value(&self) -> String {
        format!("{:02}:{:02}:{:02}", self.hour, self.minute, self.second)
    }
}

const MONTHS: [&str; 12] = [
    "januar",
    "februar",
    "marts",
    "april",
    "maj",
    "juni",
    "juli",
    "august",
    "september",
    "oktober",
    "november",
    "december",
];
const MONTHS_SHORT: [&str; 12] = [
    "jan.", "feb.", "mar.", "apr.", "maj", "jun.", "jul.", "aug.", "sep.", "okt.", "nov.", "dec.",
];
const DAYS: [&str; 7] = [
    "mandag", "tirsdag", "onsdag", "torsdag", "fredag", "lørdag", "søndag",
];
const DAYS_SHORT: [&str; 7] = ["man", "tir", "ons", "tor", "fre", "lør", "søn"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Date,
    Time,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Part {
    Day { long: bool },
    DayOfWeek { long: bool },
    Month { long: bool, textual: bool },
    Year { long: bool },
    Hours { long: bool },
    Minutes { long: bool },
    Seconds { long: bool },
    AmPm,
    Text(String),
}

/// A date or time format.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DataStyle {
    pub kind: Kind,
    pub parts: Vec<Part>,
}

fn two(n: u32, long: bool) -> String {
    if long {
        format!("{n:02}")
    } else {
        n.to_string()
    }
}

impl DataStyle {
    /// The format as text for `c`.
    pub fn format(&self, c: &Clock) -> String {
        let mut s = String::new();
        for p in &self.parts {
            match p {
                Part::Day { long } => s.push_str(&two(c.day, *long)),
                Part::DayOfWeek { long } => {
                    s.push_str(if *long { DAYS } else { DAYS_SHORT }[c.weekday()]);
                }
                Part::Month { long, textual } => {
                    let i = (c.month.clamp(1, 12) - 1) as usize;
                    if *textual {
                        s.push_str(if *long { MONTHS } else { MONTHS_SHORT }[i]);
                    } else {
                        s.push_str(&two(c.month, *long));
                    }
                }
                Part::Year { long } => {
                    if *long {
                        s.push_str(&format!("{:04}", c.year));
                    } else {
                        s.push_str(&format!("{:02}", c.year.rem_euclid(100)));
                    }
                }
                Part::Hours { long } => s.push_str(&two(c.hour, *long)),
                Part::Minutes { long } => s.push_str(&two(c.minute, *long)),
                Part::Seconds { long } => s.push_str(&two(c.second, *long)),
                Part::AmPm => s.push_str(if c.hour < 12 { "AM" } else { "PM" }),
                Part::Text(t) => s.push_str(t),
            }
        }
        s
    }

    /// The style's source text, named `name`, for a styles part.
    pub fn xml(&self, name: &str) -> String {
        let (tag, parts) = match self.kind {
            Kind::Date => ("number:date-style", &self.parts),
            Kind::Time => ("number:time-style", &self.parts),
        };
        let mut s = format!(
            "<{tag} xmlns:number=\"urn:oasis:names:tc:opendocument:xmlns:datastyle:1.0\" style:name=\"{}\" number:language=\"da\" number:country=\"DK\">",
            esc(name)
        );
        for p in parts {
            match p {
                Part::Day { long } => s.push_str(&format!(
                    "<number:day{}/>",
                    if *long { " number:style=\"long\"" } else { "" }
                )),
                Part::DayOfWeek { long } => s.push_str(&format!(
                    "<number:day-of-week{}/>",
                    if *long { " number:style=\"long\"" } else { "" }
                )),
                Part::Month { long, textual } => s.push_str(&format!(
                    "<number:month{}{}/>",
                    if *textual {
                        " number:textual=\"true\""
                    } else {
                        ""
                    },
                    if *long { " number:style=\"long\"" } else { "" }
                )),
                Part::Year { long } => s.push_str(&format!(
                    "<number:year{}/>",
                    if *long { " number:style=\"long\"" } else { "" }
                )),
                Part::Hours { long } => s.push_str(&format!(
                    "<number:hours{}/>",
                    if *long { " number:style=\"long\"" } else { "" }
                )),
                Part::Minutes { long } => s.push_str(&format!(
                    "<number:minutes{}/>",
                    if *long { " number:style=\"long\"" } else { "" }
                )),
                Part::Seconds { long } => s.push_str(&format!(
                    "<number:seconds{}/>",
                    if *long { " number:style=\"long\"" } else { "" }
                )),
                Part::AmPm => s.push_str("<number:am-pm/>"),
                Part::Text(t) => s.push_str(&format!("<number:text>{}</number:text>", esc(t))),
            }
        }
        s.push_str(&format!("</{tag}>"));
        s
    }

    /// Parse a `number:date-style` or `number:time-style` element's source.
    pub fn parse(raw: &str) -> Option<DataStyle> {
        let kind = if raw.starts_with("<number:date-style") {
            Kind::Date
        } else if raw.starts_with("<number:time-style") {
            Kind::Time
        } else {
            return None;
        };
        let mut parts = Vec::new();
        let mut rest = &raw[raw.find('>')? + 1..];
        while let Some(i) = rest.find('<') {
            rest = &rest[i + 1..];
            let end = rest.find('>')?;
            let tag = &rest[..end];
            let name = tag
                .split(|c: char| c.is_whitespace() || c == '/')
                .next()
                .unwrap_or("");
            let long = attr(tag, "number:style") == Some("long");
            match name {
                "number:day" => parts.push(Part::Day { long }),
                "number:day-of-week" => parts.push(Part::DayOfWeek { long }),
                "number:month" => parts.push(Part::Month {
                    long,
                    textual: attr(tag, "number:textual") == Some("true"),
                }),
                "number:year" => parts.push(Part::Year { long }),
                "number:hours" => parts.push(Part::Hours { long }),
                "number:minutes" => parts.push(Part::Minutes { long }),
                "number:seconds" => parts.push(Part::Seconds { long }),
                "number:am-pm" => parts.push(Part::AmPm),
                "number:text" if !tag.ends_with('/') => {
                    let body = &rest[end + 1..];
                    let close = body.find("</number:text>")?;
                    parts.push(Part::Text(unesc(&body[..close])));
                }
                _ => {}
            }
            rest = &rest[end + 1..];
        }
        (!parts.is_empty()).then_some(DataStyle { kind, parts })
    }

    /// Word's picture string for the format (`d. MMMM yyyy`); literal text
    /// that has letters is quoted.
    pub fn picture(&self) -> String {
        let mut s = String::new();
        for p in &self.parts {
            match p {
                Part::Day { long } => s.push_str(if *long { "dd" } else { "d" }),
                Part::DayOfWeek { long } => s.push_str(if *long { "dddd" } else { "ddd" }),
                Part::Month { long, textual } => s.push_str(match (*textual, *long) {
                    (true, true) => "MMMM",
                    (true, false) => "MMM",
                    (false, true) => "MM",
                    (false, false) => "M",
                }),
                Part::Year { long } => s.push_str(if *long { "yyyy" } else { "yy" }),
                Part::Hours { long } => s.push_str(if *long { "HH" } else { "H" }),
                Part::Minutes { long } => s.push_str(if *long { "mm" } else { "m" }),
                Part::Seconds { long } => s.push_str(if *long { "ss" } else { "s" }),
                Part::AmPm => s.push_str("am/pm"),
                Part::Text(t) => {
                    if t.chars().any(char::is_alphabetic) || t.contains('\'') {
                        s.push('\'');
                        s.push_str(&t.replace('\'', "''"));
                        s.push('\'');
                    } else {
                        s.push_str(t);
                    }
                }
            }
        }
        s
    }

    /// The format a Word picture string means. `kind` is the field's.
    pub fn from_picture(pic: &str, kind: Kind) -> DataStyle {
        let cs: Vec<char> = pic.chars().collect();
        let mut parts: Vec<Part> = Vec::new();
        let mut text = String::new();
        let flush = |parts: &mut Vec<Part>, text: &mut String| {
            if !text.is_empty() {
                parts.push(Part::Text(std::mem::take(text)));
            }
        };
        let mut i = 0;
        while i < cs.len() {
            let c = cs[i];
            let run = cs[i..].iter().take_while(|x| **x == c).count();
            let part = match c {
                'd' => Some(match run {
                    1 => Part::Day { long: false },
                    2 => Part::Day { long: true },
                    3 => Part::DayOfWeek { long: false },
                    _ => Part::DayOfWeek { long: true },
                }),
                'M' => Some(match run {
                    1 => Part::Month {
                        long: false,
                        textual: false,
                    },
                    2 => Part::Month {
                        long: true,
                        textual: false,
                    },
                    3 => Part::Month {
                        long: false,
                        textual: true,
                    },
                    _ => Part::Month {
                        long: true,
                        textual: true,
                    },
                }),
                'y' => Some(Part::Year { long: run >= 3 }),
                'H' | 'h' => Some(Part::Hours { long: run >= 2 }),
                'm' => Some(Part::Minutes { long: run >= 2 }),
                's' => Some(Part::Seconds { long: run >= 2 }),
                _ => None,
            };
            if let Some(p) = part {
                flush(&mut parts, &mut text);
                parts.push(p);
                i += run;
                continue;
            }
            if c == '\'' {
                i += 1;
                while i < cs.len() {
                    if cs[i] == '\'' {
                        if cs.get(i + 1) == Some(&'\'') {
                            text.push('\'');
                            i += 2;
                            continue;
                        }
                        i += 1;
                        break;
                    }
                    text.push(cs[i]);
                    i += 1;
                }
                continue;
            }
            let rest: String = cs[i..].iter().collect();
            if rest.to_ascii_lowercase().starts_with("am/pm")
                || rest.to_ascii_lowercase().starts_with("a/p")
            {
                flush(&mut parts, &mut text);
                parts.push(Part::AmPm);
                i += if rest.to_ascii_lowercase().starts_with("am/pm") {
                    5
                } else {
                    3
                };
                continue;
            }
            text.push(c);
            i += 1;
        }
        flush(&mut parts, &mut text);
        DataStyle { kind, parts }
    }
}

/// The date or time format named `name` among the document's styles.
pub fn find(styles: &crate::Styles, name: &str) -> Option<DataStyle> {
    [
        &styles.named,
        &styles.content_automatic,
        &styles.styles_automatic,
    ]
    .into_iter()
    .flatten()
    .find_map(|e| match e {
        crate::StyleEntry::Opaque(s) if style_name(&s.raw) == Some(name) => {
            DataStyle::parse(&s.raw)
        }
        _ => None,
    })
}

/// The `style:name` of a style's source text.
pub fn style_name(raw: &str) -> Option<&str> {
    let head = &raw[..raw.find('>')?];
    attr(head, "style:name")
}

fn attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let pat = format!("{name}=\"");
    let at = tag.find(&pat)?;
    // The match must start an attribute, not end another's name.
    if at > 0 && !tag.as_bytes()[at - 1].is_ascii_whitespace() {
        return None;
    }
    let from = at + pat.len();
    let len = tag[from..].find('"')?;
    Some(&tag[from..from + len])
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn unesc(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

#[cfg(test)]
mod tests {
    use super::*;

    const C: Clock = Clock {
        year: 2026,
        month: 12,
        day: 4,
        hour: 18,
        minute: 16,
        second: 5,
    };

    fn d(parts: Vec<Part>) -> DataStyle {
        DataStyle {
            kind: Kind::Date,
            parts,
        }
    }

    #[test]
    fn weekday_of_known_dates() {
        assert_eq!(C.weekday(), 4); // fredag
        let c = Clock {
            year: 2000,
            month: 2,
            day: 29,
            ..C
        };
        assert_eq!(c.weekday(), 1); // tirsdag
        let c = Clock {
            year: 1970,
            month: 1,
            day: 1,
            ..C
        };
        assert_eq!(c.weekday(), 3); // torsdag
    }

    #[test]
    fn formats_danish() {
        let lang = d(vec![
            Part::Day { long: false },
            Part::Text(". ".into()),
            Part::Month {
                long: true,
                textual: true,
            },
            Part::Text(" ".into()),
            Part::Year { long: true },
        ]);
        assert_eq!(lang.format(&C), "4. december 2026");
        let kort = d(vec![
            Part::Day { long: true },
            Part::Text("-".into()),
            Part::Month {
                long: true,
                textual: false,
            },
            Part::Text("-".into()),
            Part::Year { long: true },
        ]);
        assert_eq!(kort.format(&C), "04-12-2026");
        let tid = DataStyle {
            kind: Kind::Time,
            parts: vec![
                Part::Text("kl. ".into()),
                Part::Hours { long: true },
                Part::Text(".".into()),
                Part::Minutes { long: true },
            ],
        };
        assert_eq!(tid.format(&C), "kl. 18.16");
    }

    #[test]
    fn xml_parses_back_and_pictures_round_trip() {
        let s = d(vec![
            Part::DayOfWeek { long: true },
            Part::Text(" den ".into()),
            Part::Day { long: false },
            Part::Text(". ".into()),
            Part::Month {
                long: true,
                textual: true,
            },
            Part::Text(" ".into()),
            Part::Year { long: true },
        ]);
        let xml = s.xml("SkrivDato_x");
        assert_eq!(style_name(&xml), Some("SkrivDato_x"));
        assert_eq!(DataStyle::parse(&xml), Some(s.clone()));
        assert_eq!(s.picture(), "dddd' den 'd. MMMM yyyy");
        assert_eq!(DataStyle::from_picture(&s.picture(), Kind::Date), s);
        assert_eq!(s.format(&C), "fredag den 4. december 2026");
    }
}
