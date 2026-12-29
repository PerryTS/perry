//! Paths as a person writes them.

/// `text` without the `\\?\` that `canonicalize` puts before a Windows path.
/// Only before a drive or `UNC\`, so quoted source lines stay as they are.
pub fn plain_paths(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(r"\\?\") {
        let (before, tail) = rest.split_at(at);
        let path = &tail[4..];
        out.push_str(before);
        if let Some(share) = path.strip_prefix(r"UNC\") {
            out.push_str(r"\\");
            rest = share;
        } else {
            let drive = path.as_bytes();
            if !(drive.len() > 2 && drive[0].is_ascii_alphabetic() && &drive[1..3] == br":\") {
                out.push_str(&tail[..4]);
            }
            rest = path;
        }
    }
    out + rest
}

#[cfg(test)]
mod tests {
    use super::plain_paths;

    #[test]
    fn only_windows_path_prefixes_go_away() {
        assert_eq!(
            plain_paths(r"error (\\?\C:\a\b.ts:1) and \\?\UNC\host\share\c.ts"),
            r"error (C:\a\b.ts:1) and \\host\share\c.ts"
        );
        for text in ["/a/b.ts:1", r#"const p = "\\\\?\\C:\\a";"#, r"\\?\"] {
            assert_eq!(plain_paths(text), text);
        }
    }
}
