//! Atlassian Document Format → Markdown.

use serde_json::Value;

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
        "paragraph" => {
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
        "mediaSingle" | "mediaGroup" => out.push_str(&format!("{indent}[Attachment in Jira]\n\n")),
        "text" | "mention" | "inlineCard" | "emoji" | "hardBreak" | "status" | "date" => out.push_str(&leaf(node)),
        // panel, blockquote, expand, layout… and future node types: never lose content.
        _ => blocks(node, indent, out),
    }
}

fn inline(node: &Value) -> String {
    children(node).iter().map(leaf).collect()
}

fn leaf(node: &Value) -> String {
    let attr = |name: &str| node["attrs"][name].as_str().unwrap_or("").to_owned();
    match node["type"].as_str().unwrap_or("") {
        "text" => {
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
        "hardBreak" => "\n".into(),
        "mention" | "emoji" | "status" => attr("text"),
        "inlineCard" => attr("url"),
        _ => inline(node),
    }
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
}
