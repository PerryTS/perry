//! Response serialization: the framing decision, the status line and the head.
//!
//! The head is written here and only a chunked body goes through
//! `turnloop_http::http1::Encoder`, the codec [`crate::conn`] parses requests
//! with. The encoder cannot write the heads Node writes:
//!
//! 1. **A custom reason phrase.** `Encoder::start` always writes the IANA
//!    canonical reason.
//! 2. **A close-delimited body.** An HTTP/1.0 response with neither
//!    `Content-Length` nor chunked framing ends at EOF, and `BodyLength` has
//!    no variant for it.
//! 3. **A body-forbidden response.** A HEAD response advertises the
//!    `Content-Length` it *would* have sent and emits no body.
//! 4. **A length beside a coding.** Node sends both as the handler set them;
//!    the encoder refuses the head.

use turnloop_http::http1::{BodyLength, Encoder, Head, Header};

/// Node's `Date` response header value, in RFC 7231 IMF-fixdate form.
///
/// Node's HTTP server sends `Date` on every response unless `sendDate` is
/// false, and spells the name capitalised. It is not synthesized by the core —
/// a caller pushes it where it wants it in the header order, because the order
/// is observable and Node's is `…, Content-Length, Date, Connection,
/// Keep-Alive`.
pub fn http_date_now() -> String {
    httpdate::fmt_http_date(std::time::SystemTime::now())
}

/// How the body of one response is framed on the wire.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Framing {
    /// `Content-Length` (possibly zero).
    Sized(u64),
    /// The status or the request method forbids a body: the head is written
    /// exactly as the handler set it — including the `Content-Length` a HEAD
    /// response still advertises — and not one byte follows.
    NoBody,
    /// `Transfer-Encoding: chunked`.
    Chunked,
    /// HTTP/1.0 close-delimited: the body ends when the connection does.
    UntilClose,
}

/// A serialized head plus the encoder that frames the body that follows.
pub struct EncodedHead {
    pub bytes: Vec<u8>,
    /// `None` unless the body is chunked: any other is written raw or not at
    /// all. A length the handler declared does not limit the body (Node).
    pub encoder: Option<Encoder>,
}

pub(crate) fn header_value<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
}

/// Whether a response with this status, for this request method, may carry a
/// body at all (RFC 9110 §6.4.1 plus Node's `_http_server` rules).
pub fn body_forbidden(status: u16, request_method: &str) -> bool {
    request_method.eq_ignore_ascii_case("HEAD")
        || status == 204
        || status == 304
        || (100..200).contains(&status)
}

/// Node's `chunkExpression`: the word `chunked` anywhere in the value.
pub fn names_chunked(value: &str) -> bool {
    value
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .any(|word| word.eq_ignore_ascii_case("chunked"))
}

/// Decide the framing for a response, from the headers the handler committed.
///
/// `known_len` is `Some` for a fully buffered body and `None` while streaming,
/// which is exactly Node's condition for falling back to chunked on HTTP/1.1.
/// A body buffered after the head was committed keeps the committed framing,
/// so it passes `None` like a streaming one.
pub fn framing_for(
    headers: &[(String, String)],
    status: u16,
    request_method: &str,
    request_version: u8,
    known_len: Option<u64>,
    eof_framed: bool,
) -> Framing {
    if body_forbidden(status, request_method) {
        return Framing::NoBody;
    }
    if eof_framed {
        return Framing::UntilClose;
    }
    let coding = header_value(headers, "transfer-encoding");
    if coding.is_some_and(names_chunked) {
        return Framing::Chunked;
    }
    if let Some(cl) = header_value(headers, "content-length") {
        // Node frames nothing itself once the header is there, whatever it says.
        return Framing::Sized(cl.trim().parse().unwrap_or(0));
    }
    if let Some(len) = known_len {
        return Framing::Sized(len);
    }
    if coding.is_some() {
        // Another coding frames nothing: the body follows as it is.
        return Framing::Sized(0);
    }
    // Streaming with no declared length. HTTP/1.1 chunks; HTTP/1.0 has no
    // chunked encoding, so the body is close-delimited exactly as Node does.
    if request_version == 0 {
        Framing::UntilClose
    } else {
        Framing::Chunked
    }
}

/// Bring the headers into line with the framing that was chosen, the way Node
/// writes them.
///
/// * **`Transfer-Encoding: chunked` in Node's casing.** `Encoder::start`
///   synthesizes the header itself when the framing is chunked and no header
///   says so — in lowercase, because that is how the crate spells its own
///   output. Node writes `Transfer-Encoding`. Adding it here means the encoder
///   finds one and emits ours.
/// * **No synthesized `Content-Length` where Node sends none** — on 204, 304,
///   1xx, a HEAD response, or a close-delimited HTTP/1.0 body. `_hasBody` is
///   false for the first four, so Node never computes one. A length the
///   *handler* set is left alone, which Node also keeps; that is what
///   `auto_content_length` distinguishes.
pub fn align_headers(
    headers: &mut Vec<(String, String)>,
    framing: Framing,
    auto_content_length: bool,
) {
    if framing == Framing::Chunked
        && !headers
            .iter()
            .any(|(k, _)| k.eq_ignore_ascii_case("transfer-encoding"))
    {
        headers.push(("Transfer-Encoding".to_string(), "chunked".to_string()));
    }
    if auto_content_length && matches!(framing, Framing::NoBody | Framing::UntilClose) {
        headers.retain(|(k, _)| !k.eq_ignore_ascii_case("content-length"));
    }
}

fn is_field(name: &str, value: &str) -> bool {
    let token = |b: u8| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b);
    !name.is_empty()
        && name.bytes().all(token)
        && !value.bytes().any(|b| (b < 32 && b != b'\t') || b == 127)
}

/// The head [`encode_head`] serializes, written straight from `headers`:
/// `None` when the encoder has something to refuse or to add (an invalid
/// field, a length that is missing, repeated or not the framing's own).
pub fn plain_head(
    status: u16,
    status_message: Option<&str>,
    headers: &[(String, String)],
    framing: Framing,
) -> Option<Vec<u8>> {
    let (mut lengths, mut codings) = (0, 0);
    for (name, value) in headers {
        if !is_field(name, value) {
            return None;
        }
        if name.eq_ignore_ascii_case("content-length") {
            let own = matches!(framing, Framing::Sized(n)
                if value.bytes().all(|b| b.is_ascii_digit()) && value.parse() == Ok(n));
            if !own {
                return None;
            }
            lengths += 1;
        } else if name.eq_ignore_ascii_case("transfer-encoding") {
            if framing != Framing::Chunked || !value.eq_ignore_ascii_case("chunked") {
                return None;
            }
            codings += 1;
        }
    }
    let framed = match framing {
        Framing::Sized(_) => lengths == 1,
        Framing::Chunked => codings == 1,
        Framing::NoBody | Framing::UntilClose => false,
    };
    if !framed || !(100..1000).contains(&status) {
        return None;
    }
    let mut bytes = Vec::with_capacity(256);
    write_status_line(&mut bytes, status, status_message);
    write_fields(&mut bytes, headers);
    Some(bytes)
}

fn write_fields(bytes: &mut Vec<u8>, headers: &[(String, String)]) {
    for (name, value) in headers {
        bytes.extend_from_slice(name.as_bytes());
        bytes.extend_from_slice(b": ");
        bytes.extend_from_slice(value.as_bytes());
        bytes.extend_from_slice(b"\r\n");
    }
    bytes.extend_from_slice(b"\r\n");
}

/// Serialize the status line and headers, and open the body encoder.
///
/// `headers` is emitted verbatim, in order, with the case the handler used —
/// Node preserves both, and so does `http1::Encoder`.
pub fn encode_head(
    status: u16,
    status_message: Option<&str>,
    headers: &[(String, String)],
    framing: Framing,
) -> Result<EncodedHead, String> {
    if !headers.iter().all(|(name, value)| is_field(name, value)) || !(100..1000).contains(&status)
    {
        return Err("invalid status or header field".to_string());
    }
    let mut bytes = Vec::with_capacity(256);
    write_status_line(&mut bytes, status, status_message);
    // Node sends the length and the coding the handler set side by side, which
    // `Encoder::start` refuses, so it only opens the chunked body here.
    let encoder = match framing {
        Framing::Chunked => {
            let mut head = Head {
                method: String::new(),
                target: String::new(),
                status: 200,
                version: 1,
                headers: Vec::new(),
                keep_alive: true,
            };
            head.headers.push(Header {
                name: "transfer-encoding".to_string(),
                value: b"chunked".to_vec(),
            });
            let started = Encoder::start(&head, BodyLength::Chunked, &mut Vec::new());
            Some(started.map_err(|e| e.to_string())?)
        }
        Framing::Sized(_) | Framing::UntilClose | Framing::NoBody => None,
    };
    let declares = |name| header_value(headers, name).is_some();
    if let Framing::Sized(n) = framing
        && !declares("content-length")
        && !declares("transfer-encoding")
    {
        bytes.extend_from_slice(format!("Content-Length: {n}\r\n").as_bytes());
    }
    write_fields(&mut bytes, headers);
    Ok(EncodedHead { bytes, encoder })
}

/// Precomputed `HTTP/1.1 <code> <reason>\r\n` status line for the common
/// codes, as the exact bytes `format!("HTTP/1.1 {} {}\r\n", code, reason)`
/// would have produced for that code and its canonical reason phrase.
///
/// `None` for any code not listed: [`write_status_line`] then formats it.
#[inline]
fn status_line_bytes(code: u16) -> Option<&'static str> {
    Some(match code {
        200 => "HTTP/1.1 200 OK\r\n",
        201 => "HTTP/1.1 201 Created\r\n",
        202 => "HTTP/1.1 202 Accepted\r\n",
        204 => "HTTP/1.1 204 No Content\r\n",
        206 => "HTTP/1.1 206 Partial Content\r\n",
        301 => "HTTP/1.1 301 Moved Permanently\r\n",
        302 => "HTTP/1.1 302 Found\r\n",
        303 => "HTTP/1.1 303 See Other\r\n",
        304 => "HTTP/1.1 304 Not Modified\r\n",
        307 => "HTTP/1.1 307 Temporary Redirect\r\n",
        308 => "HTTP/1.1 308 Permanent Redirect\r\n",
        400 => "HTTP/1.1 400 Bad Request\r\n",
        401 => "HTTP/1.1 401 Unauthorized\r\n",
        403 => "HTTP/1.1 403 Forbidden\r\n",
        404 => "HTTP/1.1 404 Not Found\r\n",
        405 => "HTTP/1.1 405 Method Not Allowed\r\n",
        409 => "HTTP/1.1 409 Conflict\r\n",
        410 => "HTTP/1.1 410 Gone\r\n",
        429 => "HTTP/1.1 429 Too Many Requests\r\n",
        500 => "HTTP/1.1 500 Internal Server Error\r\n",
        502 => "HTTP/1.1 502 Bad Gateway\r\n",
        503 => "HTTP/1.1 503 Service Unavailable\r\n",
        504 => "HTTP/1.1 504 Gateway Timeout\r\n",
        _ => return None,
    })
}

fn write_status_line(out: &mut Vec<u8>, status: u16, message: Option<&str>) {
    if message.is_none()
        && let Some(line) = status_line_bytes(status)
    {
        out.extend_from_slice(line.as_bytes());
        return;
    }
    let reason = message.unwrap_or_else(|| {
        http::StatusCode::from_u16(status)
            .ok()
            .and_then(|s| s.canonical_reason())
            .unwrap_or_default()
    });
    out.extend_from_slice(b"HTTP/1.1 ");
    out.extend_from_slice(status.to_string().as_bytes());
    out.push(b' ');
    out.extend_from_slice(reason.as_bytes());
    out.extend_from_slice(b"\r\n");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plain_head_is_the_encoders_or_declines() {
        let field = |n: &str, v: &str| (n.to_string(), v.to_string());
        let length = field("Content-Length", "5");
        let chunked = field("Transfer-Encoding", "chunked");
        let text = field("X-Text", "a\tb \u{e9}");
        let cases = [
            (vec![text.clone(), length.clone()], Framing::Sized(5), true),
            (vec![text.clone(), chunked.clone()], Framing::Chunked, true),
            (vec![text.clone()], Framing::Sized(5), false),
            (
                vec![length.clone(), length.clone()],
                Framing::Sized(5),
                false,
            ),
            (vec![length.clone()], Framing::Sized(6), false),
            (vec![length.clone(), chunked], Framing::Sized(5), false),
            (
                vec![field("Bad Name", "x"), length.clone()],
                Framing::Sized(5),
                false,
            ),
            (vec![field("X", "a\r\nb"), length], Framing::Sized(5), false),
        ];
        for (headers, framing, plain) in cases {
            for (status, message) in [(200, None), (404, Some("Nope")), (299, None)] {
                let direct = plain_head(status, message, &headers, framing);
                assert_eq!(direct.is_some(), plain, "{headers:?} {framing:?}");
                if let Some(direct) = direct {
                    let encoded = encode_head(status, message, &headers, framing).expect("head");
                    assert_eq!(direct, encoded.bytes);
                }
            }
        }
    }

    #[test]
    fn head_and_no_content_statuses_forbid_a_body() {
        assert!(body_forbidden(200, "HEAD"));
        assert!(body_forbidden(204, "GET"));
        assert!(body_forbidden(304, "GET"));
        assert!(body_forbidden(100, "GET"));
        assert!(!body_forbidden(200, "GET"));
    }

    #[test]
    fn precomputed_status_lines_equal_the_formatted_ones() {
        for code in 0u16..=999 {
            let Some(fast) = status_line_bytes(code) else {
                continue;
            };
            let reason = http::StatusCode::from_u16(code)
                .ok()
                .and_then(|s| s.canonical_reason())
                .unwrap_or_else(|| panic!("status line {code} has no canonical reason"));
            assert_eq!(fast, format!("HTTP/1.1 {code} {reason}\r\n"));
        }
        assert_eq!(status_line_bytes(418), None);
    }

    #[test]
    fn sized_head_carries_the_handler_headers_verbatim() {
        let headers = vec![
            ("Content-Type".to_string(), "text/plain".to_string()),
            ("Content-Length".to_string(), "5".to_string()),
        ];
        let encoded = encode_head(200, None, &headers, Framing::Sized(5)).expect("head");
        let text = String::from_utf8(encoded.bytes).expect("utf8");
        assert!(text.starts_with("HTTP/1.1 200 OK\r\n"), "{text:?}");
        assert!(text.contains("Content-Type: text/plain\r\n"), "{text:?}");
        assert!(text.ends_with("\r\n\r\n"), "{text:?}");
        assert!(encoded.encoder.is_none(), "the body follows as it is");
    }

    #[test]
    fn a_length_that_is_no_number_is_sent_as_it_is() {
        let headers = vec![("content-length".to_string(), "abc".to_string())];
        let framing = framing_for(&headers, 200, "GET", 1, None, false);
        let encoded = encode_head(200, None, &headers, framing).expect("head");
        assert_eq!(
            encoded.bytes,
            b"HTTP/1.1 200 OK\r\ncontent-length: abc\r\n\r\n"
        );
        let split = vec![("content-length".to_string(), "1\r\nX: y".to_string())];
        assert!(encode_head(200, None, &split, framing).is_err());
    }

    #[test]
    fn a_length_beside_a_coding_is_sent_and_the_coding_frames() {
        for (coding, framing, chunked) in [
            ("chunked", Framing::Chunked, true),
            ("gzip, Chunked", Framing::Chunked, true),
            ("identity", Framing::Sized(5), false),
            ("xchunked", Framing::Sized(5), false),
        ] {
            let headers = vec![
                ("content-length".to_string(), "5".to_string()),
                ("transfer-encoding".to_string(), coding.to_string()),
            ];
            assert_eq!(framing_for(&headers, 200, "GET", 1, None, false), framing);
            let head = encode_head(200, None, &headers, framing).expect("head");
            let text = format!(
                "HTTP/1.1 200 OK\r\ncontent-length: 5\r\ntransfer-encoding: {coding}\r\n\r\n"
            );
            assert_eq!(head.bytes, text.as_bytes());
            assert_eq!(head.encoder.is_some(), chunked);
        }
        let split = vec![(
            "transfer-encoding".to_string(),
            "chunked\r\nX: y".to_string(),
        )];
        assert!(encode_head(200, None, &split, Framing::Chunked).is_err());
    }

    #[test]
    fn a_custom_reason_phrase_replaces_the_canonical_one() {
        let headers = vec![("Content-Length".to_string(), "0".to_string())];
        let encoded =
            encode_head(404, Some("Nope Nope"), &headers, Framing::Sized(0)).expect("head");
        let text = String::from_utf8(encoded.bytes).expect("utf8");
        assert!(text.starts_with("HTTP/1.1 404 Nope Nope\r\n"), "{text:?}");
        assert!(text.contains("Content-Length: 0\r\n"), "{text:?}");
    }

    #[test]
    fn chunked_framing_writes_chunks_and_a_terminator() {
        let headers = vec![("Transfer-Encoding".to_string(), "chunked".to_string())];
        let mut encoded = encode_head(200, None, &headers, Framing::Chunked).expect("head");
        let mut out = Vec::new();
        let encoder = encoded.encoder.as_mut().expect("chunked encoder");
        encoder.body(b"hello", &mut out).expect("body");
        encoder.finish(&[], &mut out).expect("finish");
        assert_eq!(
            String::from_utf8(out).expect("utf8"),
            "5\r\nhello\r\n0\r\n\r\n"
        );
    }

    #[test]
    fn a_head_response_keeps_its_content_length_and_sends_no_body() {
        let headers = vec![("Content-Length".to_string(), "5".to_string())];
        assert_eq!(
            framing_for(&headers, 200, "HEAD", 1, Some(5), false),
            Framing::NoBody
        );
        let encoded = encode_head(200, None, &headers, Framing::NoBody).expect("head");
        let text = String::from_utf8(encoded.bytes).expect("utf8");
        assert!(text.contains("Content-Length: 5\r\n"), "{text:?}");
        assert!(encoded.encoder.is_none(), "no body may follow");
    }

    /// `encoder: None` means "this framing writes its body raw, or not at
    /// all" — it does **not** mean the head was refused. Both close-delimited
    /// and body-forbidden framings produce it, so a caller that inferred
    /// "refused" from it would tear down a perfectly good HTTP/1.0 streaming
    /// response the instant its head reached the wire.
    #[test]
    fn an_absent_encoder_is_a_framing_not_a_failure() {
        for framing in [Framing::UntilClose, Framing::NoBody] {
            let encoded = encode_head(200, None, &[], framing).expect("head");
            assert!(encoded.encoder.is_none(), "{framing:?}");
            let text = String::from_utf8(encoded.bytes).expect("utf8");
            assert!(text.starts_with("HTTP/1.1 200 OK\r\n"), "{text:?}");
        }
        // ...and a framing that DOES frame its own body keeps one.
        assert!(encode_head(200, None, &[], Framing::Chunked)
            .expect("head")
            .encoder
            .is_some());
    }

    #[test]
    fn until_close_emits_no_framing_headers_of_its_own() {
        let headers = vec![("Content-Type".to_string(), "text/plain".to_string())];
        let encoded = encode_head(200, None, &headers, Framing::UntilClose).expect("head");
        let text = String::from_utf8(encoded.bytes).expect("utf8");
        assert!(
            !text.to_ascii_lowercase().contains("content-length"),
            "{text:?}"
        );
        assert!(
            !text.to_ascii_lowercase().contains("transfer-encoding"),
            "{text:?}"
        );
    }

    #[test]
    fn a_204_carries_neither_a_body_nor_a_synthesized_length() {
        let encoded = encode_head(204, None, &[], Framing::NoBody).expect("head");
        assert_eq!(
            String::from_utf8(encoded.bytes).expect("utf8"),
            "HTTP/1.1 204 No Content\r\n\r\n"
        );
    }

    #[test]
    fn align_headers_drops_a_synthesized_length_where_node_sends_none() {
        let mut synthesized = vec![("Content-Length".to_string(), "0".to_string())];
        align_headers(&mut synthesized, Framing::NoBody, true);
        assert!(synthesized.is_empty(), "{synthesized:?}");

        let mut eof = vec![("Content-Length".to_string(), "5".to_string())];
        align_headers(&mut eof, Framing::UntilClose, true);
        assert!(eof.is_empty(), "{eof:?}");

        let mut explicit = vec![("Content-Length".to_string(), "0".to_string())];
        align_headers(&mut explicit, Framing::NoBody, false);
        assert_eq!(explicit.len(), 1, "a handler-set length survives");
    }

    #[test]
    fn align_headers_spells_transfer_encoding_the_way_node_does() {
        let mut headers: Vec<(String, String)> = Vec::new();
        align_headers(&mut headers, Framing::Chunked, false);
        assert_eq!(
            headers,
            vec![("Transfer-Encoding".to_string(), "chunked".to_string())]
        );
        let encoded = encode_head(200, None, &headers, Framing::Chunked).expect("head");
        let text = String::from_utf8(encoded.bytes).expect("utf8");
        assert!(text.contains("Transfer-Encoding: chunked\r\n"), "{text:?}");
        assert!(!text.contains("transfer-encoding:"), "{text:?}");
    }

    #[test]
    fn streaming_without_a_length_is_chunked_on_11_and_close_delimited_on_10() {
        let headers: Vec<(String, String)> = Vec::new();
        assert_eq!(
            framing_for(&headers, 200, "GET", 1, None, false),
            Framing::Chunked
        );
        assert_eq!(
            framing_for(&headers, 200, "GET", 0, None, false),
            Framing::UntilClose
        );
    }

    #[test]
    fn an_explicit_content_length_wins_over_the_buffered_length() {
        let headers = vec![("Content-Length".to_string(), "3".to_string())];
        assert_eq!(
            framing_for(&headers, 200, "GET", 1, Some(9), false),
            Framing::Sized(3)
        );
    }
}
