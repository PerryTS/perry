//! The shared application/x-www-form-urlencoded component codec.

/// URL encode a string using the WHATWG application/x-www-form-urlencoded
/// encode set used by URLSearchParams serialization, at the end of `out`.
/// Unlike URL path encoding, this escapes `~` and leaves `*` literal.
pub(crate) fn push_url_encoded(out: &mut String, s: &str) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    out.reserve(s.len());
    for byte in s.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'*' => {
                out.push(byte as char);
            }
            b' ' => out.push('+'),
            _ => {
                out.push('%');
                out.push(HEX[usize::from(byte >> 4)] as char);
                out.push(HEX[usize::from(byte & 15)] as char);
            }
        }
    }
}

/// Simple URL decoding (handles %XX sequences and + as space)
pub(crate) fn url_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut i = 0;

    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                decoded.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                let digit = |at: usize| (bytes[at] as char).to_digit(16);
                if let (Some(high), Some(low)) = (digit(i + 1), digit(i + 2)) {
                    decoded.push((high << 4 | low) as u8);
                    i += 3;
                } else {
                    decoded.push(bytes[i]);
                    i += 1;
                }
            }
            b => {
                decoded.push(b);
                i += 1;
            }
        }
    }

    String::from_utf8_lossy(&decoded).into_owned()
}

#[cfg(test)]
mod tests {
    use super::url_decode;

    /// A `%` that no two hex digits follow is text, whatever follows it.
    #[test]
    fn a_percent_sign_without_two_hex_digits_is_text() {
        for (input, want) in [
            ("100%日圓", "100%日圓"),
            ("%4é", "%4é"),
            ("%4\u{fffd}", "%4\u{fffd}"),
            ("%é", "%é"),
            ("%😀", "%😀"),
            ("%", "%"),
            ("%4", "%4"),
            ("%zz", "%zz"),
            ("%+1", "% 1"),
            ("a+%E6%97%A5%41", "a 日A"),
        ] {
            assert_eq!(url_decode(input), want, "{input}");
        }
    }
}
