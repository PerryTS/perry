//! What node says of a response that the HTTP decoder refused. The decoder has
//! one code for a whole malformed head, so the head is read again.

/// llhttp's code and reason. `input` starts at the response's head when the
/// head is what was refused.
pub fn refused_response(
    code: &'static str,
    message: &'static str,
    input: &[u8],
) -> (&'static str, &'static str) {
    const TOKEN: &str = "HPE_INVALID_HEADER_TOKEN";
    match (code, message) {
        ("HPE_HEADER_OVERFLOW", _) => (code, "Header overflow"),
        (_, "transfer-encoding with content-length") => (
            "HPE_INVALID_TRANSFER_ENCODING",
            "Transfer-Encoding can't be present with Content-Length",
        ),
        ("HPE_UNEXPECTED_CONTENT_LENGTH", _) => content_length(input),
        (_, "invalid chunk size") => ("HPE_INVALID_CHUNK_SIZE", "Invalid character in chunk size"),
        (_, "bare LF") if !first_line(input).ends_with(b"\r") => {
            ("HPE_CR_EXPECTED", "Missing expected CR after response line")
        }
        (TOKEN, "invalid response head") => malformed_head(input),
        _ => (code, message),
    }
}

fn first_line(input: &[u8]) -> &[u8] {
    input.split(|b| *b == b'\n').next().unwrap_or_default()
}

fn content_length(input: &[u8]) -> (&'static str, &'static str) {
    let bad = input.split(|b| *b == b'\n').any(|line| {
        let mut parts = line.splitn(2, |b| *b == b':');
        let name = parts.next().unwrap_or_default();
        let value = parts.next().unwrap_or_default().trim_ascii();
        name.eq_ignore_ascii_case(b"content-length") && !value.iter().all(u8::is_ascii_digit)
    });
    if bad {
        (
            "HPE_INVALID_CONTENT_LENGTH",
            "Invalid character in Content-Length",
        )
    } else {
        ("HPE_UNEXPECTED_CONTENT_LENGTH", "Duplicate Content-Length")
    }
}

fn malformed_head(input: &[u8]) -> (&'static str, &'static str) {
    const TOKEN: &str = "HPE_INVALID_HEADER_TOKEN";
    let line = first_line(input).trim_ascii_end();
    let Some(rest) = line.strip_prefix(b"HTTP/") else {
        return ("HPE_INVALID_CONSTANT", "Expected HTTP/, RTSP/ or ICE/");
    };
    let mut parts = rest.splitn(3, |b| *b == b' ');
    if !matches!(parts.next(), Some(b"1.0" | b"1.1")) {
        return ("HPE_INVALID_VERSION", "Invalid HTTP version");
    }
    let status = parts.next().unwrap_or_default();
    if status.len() != 3 || !status.iter().all(u8::is_ascii_digit) {
        return ("HPE_INVALID_STATUS", "Invalid status code");
    }
    for line in input.split(|b| *b == b'\n').skip(1) {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        if line.is_empty() {
            break;
        }
        let Some(colon) = line.iter().position(|b| *b == b':') else {
            break;
        };
        let (name, value) = line.split_at(colon);
        if name.trim_ascii_end().len() != name.len() && !name.trim_ascii().contains(&b' ') {
            return (TOKEN, "Invalid header field char");
        }
        if value
            .iter()
            .any(|b| (*b < b' ' && *b != b'\t') || *b == 0x7f)
        {
            return (TOKEN, "Invalid header value char");
        }
    }
    (TOKEN, "Invalid header token")
}

#[test]
fn a_refused_head_says_what_is_wrong_with_it() {
    let head =
        |text: &[u8]| refused_response("HPE_INVALID_HEADER_TOKEN", "invalid response head", text).1;
    assert_eq!(head(b"HTTP/1.1 abc\r\n\r\n"), "Invalid status code");
    assert_eq!(head(b"hello\r\n\r\n"), "Expected HTTP/, RTSP/ or ICE/");
    assert_eq!(head(b"HTTP/3.7 200 OK\r\n\r\n"), "Invalid HTTP version");
    assert_eq!(
        head(b"HTTP/1.1 200 OK\r\na b: c\r\n\r\n"),
        "Invalid header token"
    );
    assert_eq!(
        head(b"HTTP/1.1 200 OK\r\nabc\r\n\r\n"),
        "Invalid header token"
    );
    assert_eq!(
        head(b"HTTP/1.1 200 OK\r\na : c\r\n\r\n"),
        "Invalid header field char"
    );
    assert_eq!(
        head(b"HTTP/1.1 200 OK\r\na: \x01\r\n\r\n"),
        "Invalid header value char"
    );
}
