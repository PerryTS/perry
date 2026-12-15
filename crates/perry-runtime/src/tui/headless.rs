//! Headless mode for `run()`: `PERRY_TUI_HEADLESS=<cols>x<rows>` paints into
//! the cell grid without touching the terminal, feeds `PERRY_TUI_INPUT` one
//! key per frame, and prints the final grid as text once the app is idle.

use std::collections::VecDeque;
use std::sync::Mutex;

use super::cell::Grid;

static SCRIPT: Mutex<VecDeque<Vec<u8>>> = Mutex::new(VecDeque::new());

/// The size from `PERRY_TUI_HEADLESS`, or `None` when the switch is unset or
/// malformed (a malformed value falls back to the normal terminal path).
pub(super) fn size() -> Option<(u16, u16)> {
    let raw = std::env::var("PERRY_TUI_HEADLESS").ok()?;
    let (cols, rows) = raw.split_once('x')?;
    match (cols.parse::<u16>().ok()?, rows.parse::<u16>().ok()?) {
        (0, _) | (_, 0) => None,
        size => Some(size),
    }
}

/// Decodes `\n \r \t \e \\ \xHH`; any other byte, including a lone `\`, is literal.
fn unescape(raw: &str) -> Vec<u8> {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'\\' || i + 1 == bytes.len() {
            out.push(bytes[i]);
            i += 1;
            continue;
        }
        let (byte, used) = match bytes[i + 1] {
            b'n' => (b'\n', 2),
            b'r' => (b'\r', 2),
            b't' => (b'\t', 2),
            b'e' => (0x1b, 2),
            b'\\' => (b'\\', 2),
            b'x' => match raw
                .get(i + 2..i + 4)
                .and_then(|hex| u8::from_str_radix(hex, 16).ok())
            {
                Some(value) => (value, 4),
                None => (b'\\', 1),
            },
            _ => (b'\\', 1),
        };
        out.push(byte);
        i += used;
    }
    out
}

/// One key per entry: `ESC [ ... final` and `ESC O x` are single keys, so
/// scripted keys reach `useInput` as separate events, as typed ones do.
fn split_keys(bytes: &[u8]) -> VecDeque<Vec<u8>> {
    let mut keys = VecDeque::new();
    let mut i = 0;
    while i < bytes.len() {
        let mut end = i + 1;
        if bytes[i] == 0x1b {
            match bytes.get(i + 1) {
                Some(b'[') => {
                    end = i + 2;
                    while end < bytes.len() && !(0x40..=0x7e).contains(&bytes[end]) {
                        end += 1;
                    }
                    end = (end + 1).min(bytes.len());
                }
                Some(b'O') => end = (i + 3).min(bytes.len()),
                _ => {}
            }
        }
        keys.push_back(bytes[i..end].to_vec());
        i = end;
    }
    keys
}

/// Loads `PERRY_TUI_INPUT` into the key queue.
pub(super) fn load_script() {
    let raw = std::env::var("PERRY_TUI_INPUT").unwrap_or_default();
    *SCRIPT.lock().unwrap() = split_keys(&unescape(&raw));
}

/// Hands the next scripted key to the reader queue; `false` once exhausted.
pub(super) fn feed_next() -> bool {
    match SCRIPT.lock().unwrap().pop_front() {
        Some(key) => {
            super::input::push_pending(&key);
            true
        }
        None => false,
    }
}

pub(super) fn script_exhausted() -> bool {
    SCRIPT.lock().unwrap().is_empty()
}

/// One line per row, trailing blanks trimmed, wide-glyph continuation cells skipped.
pub(super) fn grid_text(grid: &Grid) -> String {
    let mut out = String::new();
    for row in grid.back.chunks(usize::from(grid.width).max(1)) {
        let mut line = String::new();
        for cell in row.iter().filter(|cell| cell.width != 0) {
            match &cell.grapheme {
                Some(grapheme) => line.push_str(grapheme),
                None => line.push(cell.ch),
            }
        }
        out.push_str(line.trim_end());
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::cell::{Grid, Style};
    use crate::tui::color::Color;

    #[test]
    fn unescape_decodes_the_documented_forms() {
        assert_eq!(unescape(r"a\n\r\t\e\\\x41"), b"a\n\r\t\x1b\\A");
        assert_eq!(unescape(r"\q\x4"), br"\q\x4");
        assert_eq!(unescape("end\\"), b"end\\");
    }

    #[test]
    fn escape_sequences_are_one_key() {
        let keys = split_keys(&unescape(r"+\e[A\e[Zq"));
        let keys: Vec<&[u8]> = keys.iter().map(Vec::as_slice).collect();
        assert_eq!(keys, [&b"+"[..], b"\x1b[A", b"\x1b[Z", b"q"]);
    }

    #[test]
    fn grid_text_trims_rows_and_skips_wide_continuations() {
        let mut grid = Grid::new(6, 3);
        grid.paint_text(
            0,
            1,
            "你x",
            Color::Default,
            Color::Default,
            Style::default(),
        );
        grid.paint_text(2, 0, "ab", Color::Default, Color::Default, Style::default());
        assert_eq!(grid_text(&grid), " 你x\n\nab\n");
    }
}
