//! Atlassian Document Format → Markdown.

use serde_json::Value;

const ATTACHMENT: &str = "[Attachment in Jira]";

pub fn to_markdown(doc: &Value) -> String {
    if let Some(text) = doc.as_str() {
        return text.trim().to_owned();
    }
    let mut out = String::new();
    blocks(doc, "", &mut out);
    out.trim().to_owned()
}

fn children(node: &Value) -> &[Value] {
    node["content"].as_array().map_or(&[], Vec::as_slice)
}

fn blocks(node: &Value, indent: &str, out: &mut String) {
    for child in children(node) {
        block(child, indent, out);
    }
}

fn block(node: &Value, indent: &str, out: &mut String) {
    match node["type"].as_str().unwrap_or("") {
        "heading" => {
            let level = node["attrs"]["level"].as_u64().unwrap_or(2).clamp(1, 6) as usize;
            out.push_str(&format!("{indent}{} {}\n\n", "#".repeat(level), inline(node)));
        }
        "paragraph" | "caption" => {
            let text = inline(node);
            if !text.trim().is_empty() {
                out.push_str(&format!("{indent}{}\n\n", text.replace('\n', &format!("\n{indent}"))));
            }
        }
        kind @ ("bulletList" | "orderedList" | "taskList") => {
            for (i, item) in children(node).iter().enumerate() {
                if item["type"] == "taskList" {
                    block(item, &format!("{indent}  "), out);
                    continue;
                }
                let mark = match kind {
                    "orderedList" => format!("{}. ", node["attrs"]["order"].as_u64().unwrap_or(1) as usize + i),
                    "taskList" if item["attrs"]["state"] == "DONE" => "- [x] ".into(),
                    "taskList" => "- [ ] ".into(),
                    _ => "- ".into(),
                };
                let pad = format!("{indent}  ");
                let mut body = String::new();
                if kind == "taskList" {
                    body.push_str(&inline(item));
                } else {
                    blocks(item, &pad, &mut body);
                }
                // Keep list items tight.
                let body = body.trim().replace("\n\n", "\n");
                out.push_str(&format!("{indent}{mark}{body}\n"));
            }
            out.push('\n');
        }
        "codeBlock" => {
            let lang = node["attrs"]["language"].as_str().unwrap_or("");
            out.push_str(&format!("{indent}```{lang}\n{}\n{indent}```\n\n", inline(node)));
        }
        "rule" => out.push_str("---\n\n"),
        "table" => {
            for (i, row) in children(node).iter().enumerate() {
                let cells: Vec<String> = children(row)
                    .iter()
                    .map(|cell| {
                        let mut text = String::new();
                        blocks(cell, "", &mut text);
                        text.trim().replace('\n', " ").replace('|', "\\|")
                    })
                    .collect();
                out.push_str(&format!("| {} |\n", cells.join(" | ")));
                if i == 0 {
                    out.push_str(&format!("|{}\n", " --- |".repeat(cells.len())));
                }
            }
            out.push('\n');
        }
        "mediaSingle" | "mediaGroup" => {
            out.push_str(&format!("{indent}{ATTACHMENT}\n\n"));
            for caption in children(node).iter().filter(|child| child["type"] == "caption") {
                block(caption, indent, out);
            }
        }
        "expand" | "nestedExpand" if node["content"].is_array() => {
            let title = node["attrs"]["title"].as_str().unwrap_or("").trim();
            if !title.is_empty() {
                out.push_str(&format!("{indent}{title}\n\n"));
            }
            blocks(node, indent, out);
        }
        "decisionList" => {
            blocks(node, indent, out);
            out.push('\n');
        }
        "decisionItem" => {
            let text = inline(node).trim().replace('\n', &format!("\n{indent}  "));
            out.push_str(&format!("{indent}- {text}\n"));
        }
        "text" | "mention" | "inlineCard" | "emoji" | "hardBreak" | "status" | "date"
        | "mediaInline" | "inlineExtension" => out.push_str(&leaf(node)),
        // panel, blockquote, layout… and future node types: never lose content.
        _ if node["content"].is_array() => blocks(node, indent, out),
        _ => out.push_str(&format!("{indent}{}\n\n", leaf(node))),
    }
}

fn inline(node: &Value) -> String {
    children(node).iter().map(leaf).collect()
}

fn leaf(node: &Value) -> String {
    let filled = |value: &Value| {
        value
            .as_str()
            .filter(|text| !text.trim().is_empty())
            .map(str::to_owned)
    };
    let attr = |name: &str| filled(&node["attrs"][name]);
    let kind = filled(&node["type"]).unwrap_or_else(|| "unknown".into());
    let shown = match kind.as_str() {
        "text" => Some(marked(node)),
        "hardBreak" => Some("\n".into()),
        "mention" | "status" => attr("text"),
        "emoji" => attr("text").or_else(|| attr("shortName")),
        "inlineCard" | "blockCard" | "embedCard" => attr("url"),
        "date" => attr("timestamp").and_then(|ms| ms.parse().ok()).map(day),
        "mediaInline" => Some(ATTACHMENT.into()),
        // These may lack `content` and are then simply empty.
        "paragraph" | "heading" | "rule" | "bulletList" | "orderedList" | "taskList"
        | "decisionList" | "table" | "codeBlock" => Some(inline(node)),
        _ if node["content"].is_array() => Some(inline(node)),
        _ => filled(&node["text"]),
    };
    shown.unwrap_or_else(|| format!("[Content in Jira: {kind}]"))
}

fn marked(node: &Value) -> String {
    let mut text = node["text"].as_str().unwrap_or("").to_owned();
    for mark in node["marks"].as_array().into_iter().flatten() {
        text = match mark["type"].as_str().unwrap_or("") {
            "code" => format!("`{text}`"),
            "strong" => format!("**{text}**"),
            "strike" => format!("~~{text}~~"),
            "link" => match mark["attrs"]["href"].as_str() {
                Some(href) if href != text => format!("[{text}]({href})"),
                _ => text,
            },
            _ => text,
        };
    }
    text
}

/// Epoch milliseconds → `YYYY-MM-DD` in UTC (<https://howardhinnant.github.io/date_algorithms.html#civil_from_days>).
fn day(ms: i64) -> String {
    let days = ms.div_euclid(86_400_000) + 719_468;
    let era = days.div_euclid(146_097);
    let day_of_era = days.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    // Years start in March here, so a leap day is the last day of its year.
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 {
        shifted_month + 3
    } else {
        shifted_month - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn keeps_structure() {
        let doc = json!({"type":"doc","content":[
            {"type":"heading","attrs":{"level":2},"content":[{"type":"text","text":"Kabul kriterleri"}]},
            {"type":"bulletList","content":[
                {"type":"listItem","content":[{"type":"paragraph","content":[{"type":"text","text":"Bir","marks":[{"type":"strong"}]}]},
                    {"type":"bulletList","content":[{"type":"listItem","content":[{"type":"paragraph","content":[{"type":"text","text":"alt"}]}]}]}]},
                {"type":"listItem","content":[{"type":"paragraph","content":[{"type":"text","text":"İki"}]}]}]},
            {"type":"panel","content":[{"type":"paragraph","content":[{"type":"text","text":"not"}]}]},
            {"type":"codeBlock","attrs":{"language":"python"},"content":[{"type":"text","text":"x = 1"}]}]});
        assert_eq!(
            to_markdown(&doc),
            "## Kabul kriterleri\n\n- **Bir**\n  - alt\n- İki\n\nnot\n\n```python\nx = 1\n```"
        );
        assert_eq!(to_markdown(&Value::Null), "");
    }

    fn doc(content: Value) -> String {
        to_markdown(&json!({"type": "doc", "content": content}))
    }

    fn text(text: &str) -> Value {
        json!({"type": "text", "text": text})
    }

    fn paragraph(content: Value) -> Value {
        json!({"type": "paragraph", "content": content})
    }

    #[test]
    fn dates_are_shown_in_utc() {
        for (timestamp, shown) in [
            (json!("0"), "1970-01-01"),
            (json!("1798675200000"), "2026-12-31"),
            (json!("-1"), "1969-12-31"),
            (json!("-86400000"), "1969-12-31"),
            (json!("1835481599999"), "2028-02-29"),
            (json!("soon"), "[Content in Jira: date]"),
            (Value::Null, "[Content in Jira: date]"),
        ] {
            let date = json!({"type": "date", "attrs": {"timestamp": timestamp}});
            assert_eq!(
                doc(json!([paragraph(json!([text("Due "), date]))])),
                format!("Due {shown}")
            );
        }
    }

    #[test]
    fn cards_show_their_address() {
        let card = |kind: &str| json!({"type": kind, "attrs": {"url": "https://a.example/1"}});
        assert_eq!(
            doc(json!([paragraph(json!([
                text("See "),
                card("inlineCard"),
                text(" first")
            ]))])),
            "See https://a.example/1 first"
        );
        for kind in ["blockCard", "embedCard"] {
            assert_eq!(
                doc(json!([
                    paragraph(json!([text("a")])),
                    card(kind),
                    paragraph(json!([text("b")]))
                ])),
                "a\n\nhttps://a.example/1\n\nb"
            );
        }
        for kind in ["inlineCard", "blockCard", "embedCard"] {
            assert_eq!(
                doc(json!([{"type": kind, "attrs": {"data": {}}}])),
                format!("[Content in Jira: {kind}]")
            );
        }
    }

    #[test]
    fn emoji_without_text_uses_its_name() {
        for (attrs, shown) in [
            (json!({"text": "🎉", "shortName": ":tada:"}), "🎉"),
            (json!({"shortName": ":tada:"}), ":tada:"),
            (json!({}), "[Content in Jira: emoji]"),
        ] {
            assert_eq!(
                doc(json!([paragraph(
                    json!([{"type": "emoji", "attrs": attrs}])
                )])),
                shown
            );
        }
    }

    #[test]
    fn attachments_in_a_line_are_named() {
        let line = json!([text("a "), {"type": "mediaInline", "attrs": {"id": "1"}}, text(" b")]);
        assert_eq!(doc(json!([paragraph(line)])), "a [Attachment in Jira] b");
    }

    #[test]
    fn unreadable_parts_leave_a_placeholder() {
        assert_eq!(
            doc(json!([
                {"type": "syncBlock", "attrs": {"resourceId": "1"}},
                {"type": "extension", "attrs": {"extensionKey": "toc"}},
                paragraph(json!([text("a "), {"type": "inlineExtension"}, text(" b")])),
                {"type": "newThing"},
                {"attrs": 1},
                paragraph(json!([{"type": "mention", "attrs": {"id": "1"}}, {"type": "status", "attrs": {"text": 5}}]))
            ])),
            "[Content in Jira: syncBlock]\n\n[Content in Jira: extension]\n\n\
             a [Content in Jira: inlineExtension] b\n\n[Content in Jira: newThing]\n\n\
             [Content in Jira: unknown]\n\n[Content in Jira: mention][Content in Jira: status]"
        );
    }

    #[test]
    fn unknown_containers_keep_their_text() {
        for kind in ["bodiedExtension", "newBox"] {
            assert_eq!(
                doc(json!([{"type": kind, "content": [paragraph(json!([text("inside")]))]}])),
                "inside"
            );
        }
    }

    #[test]
    fn titles_and_captions_are_kept() {
        for kind in ["expand", "nestedExpand"] {
            let content = json!([paragraph(json!([text("inside")]))]);
            let titled = json!({"type": kind, "attrs": {"title": "Limits"}, "content": content});
            assert_eq!(doc(json!([titled])), "Limits\n\ninside");
            let untitled = json!({"type": kind, "attrs": {"title": ""}, "content": content});
            assert_eq!(doc(json!([untitled])), "inside");
        }
        assert_eq!(
            doc(json!([
                {"type": "mediaSingle", "content": [
                    {"type": "media", "attrs": {"id": "1"}},
                    {"type": "caption", "content": [text("The old screen")]}
                ]},
                paragraph(json!([text("after")]))
            ])),
            "[Attachment in Jira]\n\nThe old screen\n\nafter"
        );
    }

    #[test]
    fn empty_containers_add_nothing() {
        assert_eq!(
            doc(json!([
                paragraph(json!([text("a")])),
                {"type": "paragraph"},
                {"type": "panel", "content": []},
                paragraph(json!([{"type": "hardBreak"}])),
                {"type": "taskList", "content": [{"type": "blockTaskItem", "content": [{"type": "paragraph"}]}]}
            ])),
            "a\n\n- [ ]"
        );
    }

    #[test]
    fn decisions_get_a_line_each() {
        let item = |name: &str| json!({"type": "decisionItem", "attrs": {"state": "DECIDED"}, "content": [text(name)]});
        let list = json!({"type": "decisionList", "content": [item("A"), item("B")]});
        assert_eq!(
            doc(json!([list, paragraph(json!([text("after")]))])),
            "- A\n- B\n\nafter"
        );
        assert_eq!(
            doc(json!([{"type": "panel", "content": [list]}])),
            "- A\n- B"
        );
        assert_eq!(
            doc(
                json!([{"type": "decisionList", "content": [item("A"), {"type": "panel", "content": [item("B")]}]}])
            ),
            "- A\n- B"
        );
    }

    #[test]
    fn a_card_in_a_table_cell_stays_in_its_row() {
        let cell = json!({"type": "tableCell", "content": [
            {"type": "blockCard", "attrs": {"url": "https://a.example/?q=1|2"}},
            paragraph(json!([{"type": "date", "attrs": {"timestamp": "0"}}]))]});
        assert_eq!(
            doc(json!([{"type": "table", "content": [{"type": "tableRow", "content": [cell]}]}])),
            "| https://a.example/?q=1\\|2  1970-01-01 |\n| --- |"
        );
    }

    #[test]
    fn non_documents_give_nothing() {
        for value in [Value::Null, json!(7), json!({})] {
            assert_eq!(to_markdown(&value), "");
        }
    }
}
