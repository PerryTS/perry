//! The HTML of a rich text editor whose system reads and writes none: only its text.

/// What a browser shows for `html`, as plain text: white space collapses, and a block or a
/// `<br>` starts a line.
// shortcut: bold, italic and underline are lost, return runs when a backend can apply them.
pub fn text_of(html: &str) -> String {
    // The same length as `html`, so a position in one is the same in the other.
    let names = html.to_ascii_lowercase();
    let mut out = Text::default();
    let mut at = 0;
    while let Some(c) = html[at..].chars().next() {
        let rest = &names[at + c.len_utf8()..];
        if c == '<' && rest.starts_with(|c: char| c.is_ascii_alphabetic() || c == '/' || c == '!') {
            let name: &str = rest
                .split(|c: char| !(c.is_ascii_alphanumeric() || c == '/' || c == '!' || c == '-'))
                .next()
                .unwrap_or_default();
            let end = match name {
                _ if name.starts_with("!--") => "-->",
                "script" => "</script",
                "style" => "</style",
                "title" => "</title",
                _ => ">",
            };
            out.tag(name.trim_matches('/'));
            let Some(length) = names[at..].find(end) else {
                break;
            };
            at += length + end.len();
            if end.starts_with("</") {
                // White space may come before the `>`.
                let Some(length) = names[at..].find('>') else {
                    break;
                };
                at += length + 1;
            }
        } else if let Some((c, length)) = (c == '&').then(|| entity(&html[at..])).flatten() {
            out.push(c);
            at += length;
        } else {
            match c {
                _ if c.is_ascii_whitespace() => out.space = true,
                _ => out.push(c),
            }
            at += c.len_utf8();
        }
    }
    out.text
}

#[derive(Default)]
struct Text {
    text: String,
    /// White space that counts only between two characters of a line.
    space: bool,
    /// The end of a block, which counts only when more text follows.
    block: bool,
}

impl Text {
    fn tag(&mut self, name: &str) {
        match name {
            "br" => {
                self.flush();
                self.text.push('\n');
            }
            "address" | "article" | "aside" | "blockquote" | "div" | "dd" | "dl" | "dt"
            | "footer" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "header" | "hr" | "li"
            | "main" | "nav" | "ol" | "p" | "pre" | "section" | "table" | "tr" | "ul" => {
                self.block = true;
                self.space = false;
            }
            _ => {}
        }
    }

    fn flush(&mut self) {
        if std::mem::take(&mut self.block) && !self.text.is_empty() {
            self.text.push('\n');
        }
        let starts_line = self.text.is_empty() || self.text.ends_with('\n');
        if std::mem::take(&mut self.space) && !starts_line {
            self.text.push(' ');
        }
    }

    fn push(&mut self, c: char) {
        self.flush();
        // A native control ends its text at a NUL. HTML shows this character for one.
        self.text.push(if c == '\0' { '\u{FFFD}' } else { c });
    }
}

/// The character of the entity that `html` starts with, and the length of the entity. A
/// non-breaking space is a space, because that is what [`html_of`] writes it for.
fn entity(html: &str) -> Option<(char, usize)> {
    // The longest, `&#1114111;`, has 10 bytes.
    let end = html.bytes().take(10).position(|byte| byte == b';')?;
    let name = html.get(1..end)?;
    let c = match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => ' ',
        _ => {
            let code = name.strip_prefix('#')?;
            let code = match code.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16),
                None => code.parse(),
            };
            char::from_u32(code.ok()?)?
        }
    };
    Some((c, name.len() + 2))
}

/// `text` as one paragraph, from which [`text_of`] reads the same text.
pub fn html_of(text: &str) -> String {
    let text = text.replace("\r\n", "\n");
    let mut html = String::from("<p>");
    let mut before = '\n';
    let mut rest = text.chars().peekable();
    while let Some(c) = rest.next() {
        let after = rest.peek().copied().unwrap_or('\n');
        match c {
            '&' => html.push_str("&amp;"),
            '<' => html.push_str("&lt;"),
            '>' => html.push_str("&gt;"),
            '\n' | '\r' => html.push_str("<br>"),
            '\t' => html.push_str("&#9;"),
            ' ' if before.is_whitespace() || after.is_whitespace() => html.push_str("&nbsp;"),
            _ => html.push(c),
        }
        before = c;
    }
    html + "</p>"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_survives_its_html() {
        for text in [
            "",
            "a < b && c > d &amp; \"e\"",
            "one\ntwo\n\nfour\n",
            "\n  a  b \tc ",
            "señal 日本 🎉",
        ] {
            assert_eq!(text_of(&html_of(text)), text, "{}", html_of(text));
        }
        assert_eq!(html_of("a & <b>\r\nc"), "<p>a &amp; &lt;b&gt;<br>c</p>");
    }

    #[test]
    fn the_text_is_the_one_a_browser_shows() {
        for (html, text) in [
            (
                "<p>Hello <b>world</b></p>\n<p>again</p>",
                "Hello world\nagain",
            ),
            (
                "<DIV><p class=\"a\">one</p></DIV>two<br/>three",
                "one\ntwo\nthree",
            ),
            ("  a \n b  ", "a b"),
            ("<style>p { color: red }</style><!-- no > --><p>x</p>", "x"),
            ("1 < 2 &#233;&#xE9; &unknown; &", "1 < 2 éé &unknown; &"),
            ("a<b", "a"),
            ("<style>p {}</style\n>a<script>b</script >c", "ac"),
            ("a&#0;b&#x0;c", "a\u{FFFD}b\u{FFFD}c"),
        ] {
            assert_eq!(text_of(html), text, "{html}");
        }
    }
}
