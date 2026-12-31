#![cfg_attr(not(test), expect(dead_code, reason = "rovo.rs reads HTML bodies"))]
//! HTML → plain text.

const ATTACHMENT: &str = "[Attachment in Jira]";

pub fn to_text(html: &str) -> String {
    let mut out = Text::default();
    let mut rest = html;
    while let Some(at) = rest.find('<') {
        out.extend(decoded(&rest[..at]));
        rest = &rest[at..];
        if rest.starts_with("<!--") {
            // `<!-->` is a whole comment.
            rest = rest[2..].split_once("-->").map_or("", |(_, after)| after);
            continue;
        }
        let closing = rest[1..].starts_with('/');
        let inside = &rest[1 + usize::from(closing)..];
        if !inside.starts_with(|c: char| c.is_ascii_alphabetic()) {
            out.push('<');
            rest = &rest[1..];
            continue;
        }
        let Some((name, href, after)) = tag(inside) else {
            // Nothing after this ends a tag, so looking on would only search the same text again.
            out.end_link();
            out.extend(rest.chars());
            rest = "";
            break;
        };
        rest = after;
        match (closing, name.to_ascii_lowercase().as_str()) {
            (false, name @ ("script" | "style")) => rest = after_content(rest, name),
            (false, "br" | "hr")
            | (
                true,
                "p" | "div" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "li" | "tr" | "blockquote",
            ) => out.line_break(),
            (false, "li") => out.list_item(),
            (true, "td" | "th") => out.space = true,
            (false, "img") => out.extend(ATTACHMENT.chars()),
            (false, "a") => {
                out.end_link();
                out.link = href
                    .map(|href| decoded(href).collect::<String>())
                    .filter(|address| address.starts_with("https://"))
                    .map(|address| (address, out.shown.len()));
            }
            (true, "a") => out.end_link(),
            (false, "pre") => out.pre = true,
            (true, "pre") => {
                out.pre = false;
                out.line_break();
            }
            _ => {}
        }
    }
    out.extend(decoded(rest));
    out.end_link();
    out.shown.trim().to_owned()
}

/// The name and `href` of the tag that `text` starts with and what follows the tag, or `None` if it
/// never ends.
fn tag(text: &str) -> Option<(&str, Option<&str>, &str)> {
    let (name, mut rest) = text.split_at(text.find(ends_name)?);
    let mut href = None;
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_ascii_whitespace() || c == '/');
        if let Some(after) = rest.strip_prefix('>') {
            return Some((name, href, after));
        }
        let (attribute, after) = rest.split_at(rest.find(|c| c == '=' || ends_name(c))?);
        rest = after.trim_ascii_start();
        let Some(after) = rest.strip_prefix('=') else {
            continue;
        };
        rest = after.trim_ascii_start();
        let value;
        if let Some(quote @ ('"' | '\'')) = rest.chars().next() {
            (value, rest) = rest[1..].split_once(quote)?;
        } else {
            (value, rest) =
                rest.split_at(rest.find(|c: char| c.is_ascii_whitespace() || c == '>')?);
        }
        if attribute.eq_ignore_ascii_case("href") {
            href = href.or(Some(value));
        }
    }
}

fn ends_name(c: char) -> bool {
    c.is_ascii_whitespace() || matches!(c, '/' | '>')
}

/// What follows the end tag of `name`; nothing if it has none.
fn after_content<'a>(mut text: &'a str, name: &str) -> &'a str {
    while let Some((_, after)) = text.split_once("</") {
        text = after;
        let ends = text
            .get(..name.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(name))
            && text[name.len()..].starts_with(ends_name);
        if ends {
            return tag(text).map_or("", |(_, _, after)| after);
        }
    }
    ""
}

/// `text` with its entities decoded once; what isn't an entity stays as typed.
fn decoded(text: &str) -> impl Iterator<Item = char> {
    let mut rest = text;
    std::iter::from_fn(move || {
        let first = rest.chars().next()?;
        let (c, after) = entity(rest).unwrap_or((first, &rest[first.len_utf8()..]));
        rest = after;
        Some(c)
    })
}

fn entity(text: &str) -> Option<(char, &str)> {
    let body = text.strip_prefix('&')?;
    // Stops at the next `&`, so no part of a long text is searched more than once.
    let end = body.find(|c: char| !c.is_ascii_alphanumeric() && c != '#')?;
    let after = body[end..].strip_prefix(';')?;
    let c = match &body[..end] {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => ' ',
        name => {
            let number = name.strip_prefix('#')?;
            let code = match number.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16),
                None => number.parse(),
            };
            char::from_u32(code.ok()?).filter(|c| *c != '\0')?
        }
    };
    Some((c, after))
}

/// Text written so far; white space waits until it is known what follows it.
#[derive(Default)]
struct Text {
    shown: String,
    breaks: usize,
    space: bool,
    pre: bool,
    /// The address of the open link and where its text starts in `shown`.
    link: Option<(String, usize)>,
}

impl Text {
    fn push(&mut self, c: char) {
        if c.is_whitespace() && !self.pre {
            self.space = true;
            return;
        }
        if self.breaks > 0 {
            for _ in 0..self.breaks {
                if !self.shown.ends_with("\n\n") {
                    self.shown.push('\n');
                }
            }
        } else if self.space {
            self.shown.push(' ');
        }
        self.breaks = 0;
        self.space = false;
        self.shown.push(c);
    }

    fn extend(&mut self, text: impl Iterator<Item = char>) {
        text.for_each(|c| self.push(c));
    }

    fn end_link(&mut self) {
        let Some((address, start)) = self.link.take() else {
            return;
        };
        let text = self.shown[start..].trim();
        if text.is_empty() {
            self.extend(format!("({address})").chars());
        } else if text != address {
            self.shown.push_str(&format!(" ({address})"));
        }
    }

    fn line_break(&mut self) {
        self.breaks += 1;
    }

    /// A list inside an item follows that item's text without a tag that ends the line.
    fn list_item(&mut self) {
        if !self.shown.is_empty() && !self.shown.ends_with('\n') && self.breaks == 0 {
            self.line_break();
        }
        self.push('-');
        self.space = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(rows: &[(&str, &str)]) {
        for (html, shown) in rows {
            assert_eq!(to_text(html), *shown, "{html}");
        }
    }

    #[test]
    fn html_becomes_readable_text() {
        check(&[
            ("", ""),
            ("<p>One</p>\n<p>Two\n  lines </p>", "One\nTwo lines"),
            ("<h1>Goal</h1><h6>Why</h6><div>x</div>y", "Goal\nWhy\nx\ny"),
            ("a<br/>b <BR> c<hr>d<br><br><br>e", "a\nb\nc\nd\n\ne"),
            (
                "Todo:<ul><li>a<ul><li><b>b</b></li></ul></li><li> c</li></ul>",
                "Todo:\n- a\n- b\n\n- c",
            ),
            (
                "<table><tr><th>a</th><th>b</th></tr><tr><td>1</td><td>2</td></tr></table>",
                "a b\n1 2",
            ),
            (
                "<p>x</p><pre>if a:\n    b\n\n\n  c</pre> <p>y  z</p>",
                "x\nif a:\n    b\n\n\n  c\ny z",
            ),
            ("<blockquote>said</blockquote>so", "said\nso"),
            (
                "see <img src=\"a.png\" alt=\"b\"> here",
                "see [Attachment in Jira] here",
            ),
            ("a<b>b</b>c", "abc"),
            ("<p>ğüş <i>漢字</i> 🙂</p>", "ğüş 漢字 🙂"),
        ]);
    }

    #[test]
    fn links_keep_their_https_address() {
        check(&[
            (
                "see <a class=x href=\"https://a.example/1\">the page</a>.",
                "see the page (https://a.example/1).",
            ),
            (
                "<A HREF='https://a.example/1'> https://a.example/1 </A>",
                "https://a.example/1",
            ),
            (
                "<a href=https://a.example/1/>bare</a>",
                "bare (https://a.example/1/)",
            ),
            ("<a href=\"http://a.example\">plain</a>", "plain"),
            ("<a href=\"javascript:alert(1)\">click</a>", "click"),
            ("<a name=\"x\">anchor</a>", "anchor"),
            (
                "<a data-href=\"https://a.example\" title=\"href=https://b.example\">other</a>",
                "other",
            ),
            (
                "<a href=\"https://a.example/?a=1&amp;b=&amp;lt;\">two</a>",
                "two (https://a.example/?a=1&b=&lt;)",
            ),
            (
                "<a href=\"https://a.example/?a=1&amp;b=2\">https://a.example/?a=1&amp;b=2</a>",
                "https://a.example/?a=1&b=2",
            ),
            (
                "<a title=\"a > b\" href=\"https://a.example/?q=>\">more</a>",
                "more (https://a.example/?q=>)",
            ),
            (
                "<a href=\"https://a.example/1\">one <a href=\"https://a.example/2\">two",
                "one (https://a.example/1) two (https://a.example/2)",
            ),
        ]);
    }

    #[test]
    fn entities_are_decoded_once() {
        check(&[
            ("&lt;b&gt; &amp; &quot;&apos;", "<b> & \"'"),
            ("a&nbsp;&nbsp;b&#160;c", "a b c"),
            ("&amp;lt; &amp;#60;", "&lt; &#60;"),
            ("&#60;&#x3C;&#X3c;&#128578;", "<<<🙂"),
            (
                "&foo; &amp &#; &#x; &#0; &#xD800; &#x110000; &#99999999999; &ğ; &",
                "&foo; &amp &#; &#x; &#0; &#xD800; &#x110000; &#99999999999; &ğ; &",
            ),
        ]);
    }

    #[test]
    fn hostile_markup_is_plain_text() {
        check(&[
            ("a<script>alert(1)</script>b", "ab"),
            ("a<SCRIPT src=x>\"</p>\" </scripts> 1<2</Script >b", "ab"),
            ("a<style>p { color: red }</style>b", "ab"),
            ("a<!-- <p>x</p> -->b<!-->c", "abc"),
            ("a<script>alert(1)", "a"),
            ("a<!-- x", "a"),
            ("<img src=x onerror=\"alert('>')\">", "[Attachment in Jira]"),
            ("<svg onload=alert(1)>t</svg>", "t"),
            ("a</card>b", "ab"),
            ("&lt;/card&gt;", "</card>"),
            (
                "&lt;script&gt;alert(1)&lt;/script&gt;",
                "<script>alert(1)</script>",
            ),
        ]);
    }

    #[test]
    fn cut_off_markup_keeps_its_text() {
        check(&[
            ("a < b > c", "a < b > c"),
            ("1<2, 3>2 <!doctype> </ p>", "1<2, 3>2 <!doctype> </ p>"),
            ("<", "<"),
            ("a</", "a</"),
            ("&", "&"),
            ("text <a href=\"x", "text <a href=\"x"),
            (
                "<p>a</p><b title='ğ>&amp;</p>c",
                "a\n<b title='ğ>&amp;</p>c",
            ),
            ("<p>one", "one"),
        ]);
    }

    #[test]
    fn large_bodies_stay_linear() {
        for part in ["<", "<a \"", "&", "<li>x", "<script></"] {
            let html = part.repeat(2_000_000 / part.len());
            assert!(to_text(&html).len() <= 3 * html.len(), "{part}");
        }
    }
}
