//! The user's own placeholders: the settings table, and the one pass that fills a prompt template.

use std::collections::HashSet;

use serde_json::{Value, json};

/// What the built-in names stand for is given to `fill` in this order.
pub const VALUES: [&str; 3] = ["key", "url", "app"];
pub const CARD: &str = "card";

pub const NAME_MAX: usize = 32;
/// Characters of one text.
pub const TEXT_MAX: usize = 2_000;
pub const ROWS_MAX: usize = 50;
/// Characters that own texts add to one prompt.
pub const ADDED_MAX: usize = 20_000;
/// Bytes of the table as JSON.
pub const TABLE_MAX: usize = 4 << 20;
/// Lines shown on the board. The rest is counted.
pub const LISTED: usize = 5;

#[derive(Clone, Default)]
pub struct Notes {
    lines: Vec<String>,
    more: usize,
}

impl Notes {
    fn add(&mut self, line: String) {
        if self.lines.len() < LISTED {
            self.lines.push(line);
        } else {
            self.more += 1;
        }
    }

    /// `{ hint, lines, more }`, or null if there is nothing to say.
    pub fn describe(&self) -> Value {
        if self.lines.is_empty() {
            return Value::Null;
        }
        json!({
            "hint": "Not all of your placeholders are used. To change them, turn on “Show placeholders” in the settings and go to “Your placeholders”.",
            "lines": self.lines,
            "more": self.more,
        })
    }
}

#[derive(Default)]
pub struct Own {
    texts: Vec<(String, String)>,
    notes: Notes,
}

/// A name as typed can be anything: one line of it is enough to find the row.
fn shown(name: &str) -> String {
    let mut out: String = name
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(NAME_MAX)
        .collect();
    if name.chars().nth(NAME_MAX).is_some() {
        out.push('…');
    }
    out
}

/// Never fails: a row that can't be used is skipped and noted.
pub fn read(raw: Option<&str>) -> Own {
    let mut own = Own::default();
    let Some(raw) = raw else { return own };
    if raw.len() > TABLE_MAX {
        own.notes
            .add("The table is larger than 4 MiB, so none of its rows is used.".into());
        return own;
    }
    let Ok(Value::Array(rows)) = serde_json::from_str(raw) else {
        return own;
    };
    let mut known = HashSet::new();
    for (row, n) in rows.iter().zip(1..) {
        let (Some(name), Some(text)) = (row["name"].as_str(), row["text"].as_str()) else {
            continue;
        };
        let name = name.trim_matches(|c: char| c.is_whitespace() || c == '{' || c == '}');
        let blank = text.trim().is_empty();
        if name.is_empty() {
            if !blank {
                own.notes.add(format!("Row {n} has a text but no name."));
            }
            continue;
        }
        let count = text.chars().count();
        let problem = if name == CARD {
            "this name can't be replaced. It always stands for the marked block with the card's text.".into()
        } else if name.len() > NAME_MAX || !name.bytes().all(in_name) {
            "a name has 1 to 32 characters, only A–Z, a–z, 0–9, - and _.".into()
        } else if !known.insert(name) {
            "an earlier row has the same name, and that row counts.".into()
        } else if count > TEXT_MAX {
            format!("the text has {count} characters, and at most 2,000 are allowed.")
        } else if own.texts.len() == ROWS_MAX {
            "only the first 50 usable rows count.".into()
        } else {
            let text = if blank { "" } else { text };
            own.texts.push((name.to_owned(), text.to_owned()));
            continue;
        };
        own.notes
            .add(format!("Row {n}, “{}”: {problem}", shown(name)));
    }
    own
}

fn in_name(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_'
}

/// The name that `text` starts with, if a `}` follows it directly.
fn name_at(text: &str) -> Option<&str> {
    let end = text
        .bytes()
        .take(NAME_MAX + 1)
        .position(|byte| !in_name(byte))?;
    (end > 0 && text.as_bytes()[end] == b'}').then(|| &text[..end])
}

/// One pass, so a placeholder inside a filled value stays text. The card appears exactly once.
pub fn fill(
    template: &str,
    values: [&str; VALUES.len()],
    card: &str,
    own: &Own,
) -> (String, Notes) {
    let mut out = String::with_capacity(template.len() + card.len());
    let mut notes = own.notes.clone();
    let sizes: Vec<usize> = own
        .texts
        .iter()
        .map(|(_, text)| text.chars().count())
        .collect();
    let mut added = 0;
    let mut unfilled = Vec::new();
    let mut placed = false;
    let mut rest = template;
    while let Some(at) = rest.find('{') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let Some(name) = name_at(&rest[1..]) else {
            out.push('{');
            rest = &rest[1..];
            continue;
        };
        let (typed, after) = rest.split_at(name.len() + 2);
        rest = after;
        let value = if name == CARD {
            (!placed).then(|| {
                placed = true;
                card
            })
        } else if let Some(row) = own.texts.iter().position(|(known, _)| known == name) {
            let fits = added + sizes[row] <= ADDED_MAX;
            if fits {
                added += sizes[row];
            } else if !unfilled.contains(&name) {
                unfilled.push(name);
                notes.add(format!(
                    "“{name}” stays as typed in at least one place: your placeholders add at most 20,000 characters to one prompt."
                ));
            }
            fits.then_some(own.texts[row].1.as_str())
        } else {
            let built_in = VALUES.iter().position(|known| *known == name);
            built_in.map(|n| values[n])
        };
        out.push_str(value.unwrap_or(typed));
    }
    out.push_str(rest);
    if !placed {
        out.push_str("\n\n");
        out.push_str(card);
    }
    (out, notes)
}
