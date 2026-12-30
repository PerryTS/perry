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
/// read from `wire`, the head as it came. `hostless` leaves out the first one,
/// which [`add_host`] made up.
pub(super) fn counted_bytes(head: &http1::Head, wire: &[u8], hostless: bool) -> usize {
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
            .skip(1 + usize::from(hostless))
            .map(field)
            .sum::<usize>()
}

/// Make up the `Host` the decoder insists on, as the first field, for a head
/// without one. False for a head that has it.
pub(super) fn add_host(input: &mut Vec<u8>) -> bool {
    let is_host = |line: &[u8]| line.len() > 4 && line[..5].eq_ignore_ascii_case(b"host:");
    // The decoder skips one empty line ahead of the request line.
    let blank = if input.starts_with(b"\r\n") { 2 } else { 0 };
    let mut lines = input[blank..].split_inclusive(|b| *b == b'\n');
    let Some(first) = lines.next().map(|line| blank + line.len()) else {
        return false;
    };
    if lines.take_while(|line| line.len() > 2).any(is_host) {
        return false;
    }
    input.splice(first..first, *b"Host: -\r\n");
    true
}
