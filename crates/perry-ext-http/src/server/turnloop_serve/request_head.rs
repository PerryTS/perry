//! The decoder of a request head, and what it counts and insists on.

use super::{http1, limits};

/// The decoder's own limits count every byte of a line or a head, so they
/// leave room for what [`counted_bytes`] does not count. They end a head that
/// grows past `max_header_size` before it is whole. A small `max_header_size`
/// lowers neither: the blanks ahead of a value do not count, and the line limit
/// also holds for the size line of a chunk.
pub(super) fn request_decoder(max_header_size: usize) -> http1::Decoder {
    let counted = max_header_size.max(limits::MAX_HEADER_SIZE);
    let limits = http1::Limits {
        head_bytes: counted.saturating_add(16 * 1024),
        line_bytes: counted.saturating_add(64),
        ..Default::default()
    };
    http1::Decoder::new(http1::Mode::Request, limits)
}

/// The bytes node counts against `maxHeaderSize`: the target and every field's
/// name and value, without the method, the version and what separates them.
/// The blanks behind a value count and `head` has lost them, so the fields are
/// read from `wire`, the head as it came, less what [`fill_host`] made up.
pub(super) fn counted_bytes(head: &http1::Head, wire: &[u8], filled: Option<FilledHost>) -> usize {
    let lines = wire.split(|b| *b == b'\n');
    let field = |line: &[u8]| {
        let mut parts = line
            .strip_suffix(b"\r")
            .unwrap_or(line)
            .splitn(2, |b| *b == b':');
        let name = parts.next().unwrap_or_default();
        let value = parts.next().unwrap_or_default();
        let blanks = value.iter().take_while(|b| matches!(b, b' ' | b'\t'));
        name.len() + value.len() - blanks.count()
    };
    let fields = lines.filter(|line| line.len() > 1);
    head.target.len()
        + fields
            .skip(1 + usize::from(filled == Some(FilledHost::Field)))
            .map(field)
            .sum::<usize>()
        - usize::from(filled == Some(FilledHost::Value))
}

/// What [`fill_host`] made up.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum FilledHost {
    /// The whole field, as the first one.
    Field,
    /// The value of a field that had none.
    Value,
}

/// Take what [`fill_host`] made up out of the decoded `head` again.
pub(super) fn unfill_host(filled: Option<FilledHost>, head: &mut http1::Head) {
    match filled {
        None => {}
        Some(FilledHost::Field) => {
            head.headers.remove(0);
        }
        Some(FilledHost::Value) => {
            let mut fields = head.headers.iter_mut();
            if let Some(host) = fields.find(|h| h.name.eq_ignore_ascii_case("host")) {
                host.value.clear();
            }
        }
    }
}

/// Make up the `Host` the decoder's `error` asks for, for a head that has none
/// or an empty one. `None` for any other: two of them stay refused.
pub(super) fn fill_host(error: &turnloop_http::Error, input: &mut Vec<u8>) -> Option<FilledHost> {
    if error.message != crate::server::client_error::ONE_HOST {
        return None;
    }
    let is_host = |line: &[u8]| line.len() > 4 && line[..5].eq_ignore_ascii_case(b"host:");
    // The decoder skips one empty line ahead of the request line.
    let blank = if input.starts_with(b"\r\n") { 2 } else { 0 };
    let mut lines = input[blank..].split_inclusive(|b| *b == b'\n');
    let first = blank + lines.next()?.len();
    let mut at = first;
    let mut host = None;
    for line in lines.take_while(|line| line.len() > 2) {
        if is_host(line) {
            if host.is_some() || !line[5..].iter().all(u8::is_ascii_whitespace) {
                return None;
            }
            // Behind the blanks: those behind a value count.
            let blanks = line[5..].iter().take_while(|b| matches!(b, b' ' | b'\t'));
            host = Some(at + 5 + blanks.count());
        }
        at += line.len();
    }
    match host {
        Some(value) => {
            input.insert(value, b'-');
            Some(FilledHost::Value)
        }
        None => {
            input.splice(first..first, *b"Host: -\r\n");
            Some(FilledHost::Field)
        }
    }
}
