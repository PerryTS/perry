//! Request heads and response status-line metadata.
//!
//! Request heads are rendered here rather than through `turnloop_http`'s
//! `Encoder`: `node:http` is not Fetch. The codec drops a caller's `Host`,
//! refuses URLs with credentials and the `CONNECT`/`TRACE` methods, and
//! lowercases every name. Node sends what the caller set, in the caller's case
//! and order.
//!
//! The *response* side stays entirely on the codec (`http1::Decoder`). The
//! reason phrase, which `http1::Head` does not carry, is lifted from the status
//! line the decoder just consumed.

use crate::client_stream::Removed;

/// A rendered request head, and what it says about the body and the connection.
pub(crate) struct Head {
    pub(crate) bytes: Vec<u8>,
    pub(crate) chunked: bool,
    /// The request itself asks the server to close.
    pub(crate) closes: bool,
    pub(crate) upgrade: bool,
    /// `Expect`: the head goes out before the body is known.
    pub(crate) expects: bool,
}

/// What of the program's request a head depends on.
pub(crate) struct HeadOf<'a> {
    pub(crate) method: &'a str,
    pub(crate) target: &'a str,
    pub(crate) lines: &'a [(String, String)],
    /// The size of a body that is known as a whole.
    pub(crate) length: Option<usize>,
    /// Whether the head announces a body, where the program decides it.
    pub(crate) announces_body: Option<bool>,
    /// The Agent keeps connections.
    pub(crate) keeps: bool,
    /// The implicit fields the program took out.
    pub(crate) removed: Removed,
}

/// `token` as a word of a header value, as Node's `RE_CONN_CLOSE` finds it.
fn has_word(value: &str, token: &str) -> bool {
    value
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .any(|word| word.eq_ignore_ascii_case(token))
}

/// Node's `_storeHeader`. `None` is a `Trailer` field without a chunked body to
/// carry the trailers.
pub(crate) fn render(of: HeadOf<'_>) -> Option<Head> {
    let mut out = String::with_capacity(256);
    out.extend([of.method, " ", of.target, " HTTP/1.1\r\n"]);
    let (mut connection, mut length, mut encoding) = (false, false, false);
    let mut trailer = false;
    let mut head = Head {
        bytes: Vec::new(),
        chunked: false,
        closes: false,
        upgrade: false,
        expects: false,
    };
    for (name, value) in of.lines {
        out.extend([name.as_str(), ": ", value, "\r\n"]);
        let is = |known: &str| name.eq_ignore_ascii_case(known);
        if is("connection") {
            connection = true;
            head.closes |= has_word(value, "close");
            head.upgrade |= has_word(value, "upgrade");
        } else if is("content-length") {
            length = true;
        } else if is("transfer-encoding") {
            encoding = true;
            head.chunked |= has_word(value, "chunked");
        }
        head.expects |= is("expect");
        trailer |= is("trailer");
    }
    if !connection {
        head.closes = !of.keeps;
        if !of.removed.connection {
            out.push_str(match of.keeps {
                true => "Connection: keep-alive\r\n",
                false => "Connection: close\r\n",
            });
        }
    }
    // Node announces no body of these methods; what is written goes out raw.
    let announces_body = of.announces_body.unwrap_or(!matches!(
        of.method,
        "GET" | "HEAD" | "DELETE" | "OPTIONS" | "TRACE" | "CONNECT"
    ));
    if !length && !encoding && announces_body {
        match of.length {
            Some(length) if !trailer && !of.removed.length => {
                out.push_str(&format!("Content-Length: {length}\r\n"));
            }
            _ if !of.removed.encoding => {
                out.push_str("Transfer-Encoding: chunked\r\n");
                head.chunked = true;
            }
            // The end of the body is the end of the connection.
            _ => head.closes = true,
        }
    }
    if trailer && !head.chunked {
        return None;
    }
    out.push_str("\r\n");
    head.bytes = match out.is_ascii() {
        true => out.into_bytes(),
        // A checked field has no character above 0xff.
        false => out.chars().map(|c| c as u8).collect(),
    };
    Some(head)
}

/// What the transport changes in a rendered head: the target an HTTP proxy
/// needs, and `extra` fields after the program's own.
pub(super) fn patch_head(head: &[u8], target: Option<&str>, extra: &[(String, String)]) -> Vec<u8> {
    let line_end = head.windows(2).position(|w| w == b"\r\n").unwrap_or(0);
    let (line, rest) = head.split_at(line_end);
    let mut out = Vec::with_capacity(head.len() + 128);
    match target.zip(line.iter().position(|b| *b == b' ')) {
        Some((target, space)) => {
            out.extend_from_slice(&line[..=space]);
            out.extend_from_slice(target.as_bytes());
            out.extend_from_slice(b" HTTP/1.1");
        }
        None => out.extend_from_slice(line),
    }
    out.extend_from_slice(&rest[..rest.len() - 2]);
    for (name, value) in extra {
        out.extend_from_slice(format!("{name}: {value}\r\n").as_bytes());
    }
    out.extend_from_slice(b"\r\n");
    out
}

/// The absolute-form target an HTTP proxy is asked for.
pub(super) fn absolute_target(url: &url::Url) -> String {
    let mut url = url.clone();
    url.set_fragment(None);
    url.into()
}

/// The reason phrase of the status line at the start of `head` (the bytes the
/// decoder just consumed for a `Head`/`Informational` event). Empty when the
/// server sent none — which is also what Node reports.
pub(super) fn reason_phrase(head: &[u8]) -> String {
    let line_end = head
        .windows(2)
        .position(|w| w == b"\r\n")
        .unwrap_or(head.len());
    let line = String::from_utf8_lossy(&head[..line_end]);
    let mut parts = line.splitn(3, ' ');
    let _version = parts.next();
    let _status = parts.next();
    parts.next().unwrap_or("").to_string()
}

/// `Basic` credentials for a proxy URL that carries them, percent-decoded.
pub(super) fn basic_credentials(proxy: &url::Url) -> Option<String> {
    use perry_base64::Engine;
    if proxy.username().is_empty() && proxy.password().is_none() {
        return None;
    }
    let decode = |s: &str| -> Vec<u8> {
        let bytes = s.as_bytes();
        let mut out = Vec::with_capacity(bytes.len());
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'%' && i + 3 <= bytes.len() {
                let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok();
                if let Some(value) = hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
                    out.push(value);
                    i += 3;
                    continue;
                }
            }
            out.push(bytes[i]);
            i += 1;
        }
        out
    };
    let mut credential = decode(proxy.username());
    credential.push(b':');
    credential.extend(decode(proxy.password().unwrap_or("")));
    Some(format!(
        "Basic {}",
        perry_base64::engine::general_purpose::STANDARD.encode(credential)
    ))
}

/// The `CONNECT` head that opens a tunnel through an HTTP proxy.
pub(super) fn connect_head(target_host: &str, target_port: u16, proxy: &url::Url) -> Vec<u8> {
    let authority = if target_host.contains(':') {
        format!("[{target_host}]:{target_port}")
    } else {
        format!("{target_host}:{target_port}")
    };
    let mut out = format!("CONNECT {authority} HTTP/1.1\r\nHost: {authority}\r\n");
    if let Some(credentials) = basic_credentials(proxy) {
        out.push_str("Proxy-Authorization: ");
        out.push_str(&credentials);
        out.push_str("\r\n");
    }
    out.push_str("\r\n");
    out.into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(s: &str) -> url::Url {
        url::Url::parse(s).unwrap()
    }

    fn head(method: &str, fields: &[(&str, &str)], length: Option<usize>) -> Option<Head> {
        let lines: Vec<_> = fields
            .iter()
            .map(|(name, value)| (name.to_string(), value.to_string()))
            .collect();
        render(HeadOf {
            method,
            target: "/p?q=1",
            lines: &lines,
            length,
            announces_body: None,
            keeps: true,
            removed: Removed::default(),
        })
    }

    fn text(head: Option<Head>) -> String {
        String::from_utf8(head.unwrap().bytes).unwrap()
    }

    #[test]
    fn the_framing_follows_the_method_and_what_is_known_of_the_body() {
        let field = [("X-Mixed-Case", "v")];
        let start = "POST /p?q=1 HTTP/1.1\r\nX-Mixed-Case: v\r\nConnection: keep-alive\r\n";
        assert_eq!(
            text(head("POST", &field, Some(5))),
            format!("{start}Content-Length: 5\r\n\r\n")
        );
        let streamed = head("POST", &field, None);
        assert!(streamed
            .as_ref()
            .is_some_and(|head| head.chunked && !head.closes));
        assert_eq!(
            text(streamed),
            format!("{start}Transfer-Encoding: chunked\r\n\r\n")
        );
        let get = head("GET", &[], Some(5));
        assert!(get.as_ref().is_some_and(|head| !head.chunked));
        assert_eq!(
            text(get),
            "GET /p?q=1 HTTP/1.1\r\nConnection: keep-alive\r\n\r\n"
        );
    }

    #[test]
    fn the_programs_own_framing_and_connection_win() {
        let own = head("PUT", &[("transfer-encoding", "gzip, chunked")], Some(3)).unwrap();
        assert!(own.chunked);
        assert!(!text(Some(own)).contains("Content-Length"));
        let own = head("PUT", &[("Content-Length", "2")], None).unwrap();
        assert!(!own.chunked);
        let own = head("GET", &[("Connection", "Upgrade"), ("Expect", "x")], None).unwrap();
        assert!(own.upgrade && own.expects && !own.closes);
        assert!(
            head("GET", &[("connection", "TE, close")], None)
                .unwrap()
                .closes
        );
        assert!(head("GET", &[("Trailer", "x")], None).is_none());
        assert!(head("POST", &[("Trailer", "x")], Some(0)).unwrap().chunked);
    }

    #[test]
    fn a_header_leaves_as_latin1() {
        let bytes = head("GET", &[("X", "caf\u{e9}")], None).unwrap().bytes;
        assert!(bytes.windows(6).any(|w| w == b"caf\xe9\r\n"));
    }

    #[test]
    fn a_proxied_head_names_the_whole_url() {
        let target = absolute_target(&url("http://h.invalid:81/a?b#frag"));
        assert_eq!(target, "http://h.invalid:81/a?b");
        let extra = [("Proxy-Authorization".to_string(), "x".to_string())];
        assert_eq!(
            patch_head(
                b"GET /a?b HTTP/1.1\r\nHost: h\r\n\r\n",
                Some(&target),
                &extra
            ),
            b"GET http://h.invalid:81/a?b HTTP/1.1\r\nHost: h\r\nProxy-Authorization: x\r\n\r\n"
        );
        assert_eq!(
            patch_head(b"GET / HTTP/1.1\r\n\r\n", None, &[]),
            b"GET / HTTP/1.1\r\n\r\n"
        );
    }

    #[test]
    fn the_reason_phrase_is_the_servers_own() {
        assert_eq!(
            reason_phrase(b"HTTP/1.1 200 Custom Words\r\nx: y\r\n\r\n"),
            "Custom Words"
        );
        assert_eq!(reason_phrase(b"HTTP/1.1 204\r\n\r\n"), "");
        assert_eq!(
            reason_phrase(b"HTTP/1.0 404 Not Found\r\n\r\n"),
            "Not Found"
        );
    }

    #[test]
    fn proxy_credentials_are_percent_decoded_basic() {
        let p = url("http://us%40er:p%3Aw@proxy.invalid:3128");
        // base64("us@er:p:w")
        assert_eq!(basic_credentials(&p).as_deref(), Some("Basic dXNAZXI6cDp3"));
        assert_eq!(basic_credentials(&url("http://proxy.invalid:3128")), None);
        let head = String::from_utf8(connect_head("h.invalid", 443, &p)).unwrap();
        assert!(head.starts_with("CONNECT h.invalid:443 HTTP/1.1\r\nHost: h.invalid:443\r\n"));
        assert!(head.contains("Proxy-Authorization: Basic dXNAZXI6cDp3\r\n"));
    }
}
