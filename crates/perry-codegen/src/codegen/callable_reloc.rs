//! Resolve worker-local operands once, while merging groups in serial order.
//! Quoted LLVM literals are opaque: user bytes can spell any compiler symbol.
use std::collections::HashMap;

pub(crate) struct Relocations {
    pub(crate) symbols: HashMap<String, String>,
    birth_table_base: u32,
    alias_base: u32,
}
impl Relocations {
    pub(crate) fn new(birth_table_base: u32, alias_base: u32) -> Self {
        Self {
            symbols: HashMap::new(),
            birth_table_base,
            alias_base,
        }
    }
    /// A closure birth table of the worker, by name. The last digit run is its
    /// number, optionally followed by a role.
    pub(crate) fn add_birth_table(&self, name: &str, map: &mut HashMap<String, String>) {
        let bytes = name.as_bytes();
        let end = bytes
            .iter()
            .rposition(u8::is_ascii_digit)
            .map(|p| p + 1)
            .unwrap_or_else(|| panic!("birth table {name} carries no number"));
        let mut start = end;
        while start > 0 && bytes[start - 1].is_ascii_digit() {
            start -= 1;
        }
        let num: u32 = name[start..end].parse().expect("site number");
        map.insert(
            name.into(),
            format!(
                "{}{}{}",
                &name[..start],
                self.birth_table_base + num,
                &name[end..]
            ),
        );
    }
    pub(crate) fn symbol(&self, token: &mut String) {
        if let Some(new) = self.symbols.get(token.as_str()) {
            *token = new.clone();
        }
    }
    pub(crate) fn text(&self, text: &mut String) {
        let bytes = text.as_bytes();
        let mut out = String::new();
        let mut cursor = 0;
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'"' {
                i += 1;
                while i < bytes.len() && bytes[i] != b'"' {
                    if bytes[i] == b'\\' {
                        i += 1;
                    }
                    i += 1;
                }
                i += 1;
                continue;
            }
            if bytes[i] == b'@' {
                let start = i + 1;
                let mut end = start;
                while end < bytes.len()
                    && (bytes[end].is_ascii_alphanumeric() || b"_.$-".contains(&bytes[end]))
                {
                    end += 1;
                }
                if let Some(new) = self.symbols.get(&text[start..end]) {
                    out.push_str(&text[cursor..start]);
                    out.push_str(new);
                    cursor = end;
                }
                i = end.max(i + 1);
                continue;
            }
            // Metadata numbers are relative only after these named operands;
            // an inline `!{...}` operand holds no numbered references.
            let metadata = ["!alias.scope !", "!noalias !"]
                .into_iter()
                .find(|prefix| text[i..].starts_with(prefix))
                .filter(|prefix| bytes.get(i + prefix.len()).is_some_and(u8::is_ascii_digit));
            if let Some(prefix) = metadata {
                let start = i + prefix.len();
                let mut end = start;
                while end < bytes.len() && bytes[end].is_ascii_digit() {
                    end += 1;
                }
                let local: u32 = text[start..end].parse().expect("alias metadata operand");
                out.push_str(&text[cursor..start]);
                out.push_str(&(local + self.alias_base).to_string());
                cursor = end;
                i = end;
                continue;
            }
            // Only ASCII can begin a compiler token; keep UTF-8 boundaries.
            i += text[i..].chars().next().unwrap().len_utf8();
        }
        if cursor != 0 {
            out.push_str(&text[cursor..]);
            *text = out;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn relocation_keeps_quoted_bytes_and_integer_literals() {
        let mut r = Relocations::new(100, 7);
        r.symbols.insert(
            "module_.str.1.handle".into(),
            "module_.str.10.handle".into(),
        );
        let mut text = "@module_.str.1.handle @module_.str.11.handle c\"@module_.str.1.handle\" i64 123, !alias.scope !201, !noalias !301 ; λ".to_string();
        r.text(&mut text);
        assert_eq!(
            text,
            "@module_.str.10.handle @module_.str.11.handle c\"@module_.str.1.handle\" i64 123, !alias.scope !208, !noalias !308 ; λ"
        );
        let mut inline = r#", !alias.scope !{!{!"owner.1", !{!"d"}}}, !noalias !{}"#.to_string();
        r.text(&mut inline);
        assert_eq!(
            inline,
            r#", !alias.scope !{!{!"owner.1", !{!"d"}}}, !noalias !{}"#
        );
    }
}
