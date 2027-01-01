//! A diagnostic line to stderr that formats nothing through `core::fmt` and
//! touches no `std::io` value.
//!
//! `eprintln!` reaches `core::fmt::write` (a `&mut dyn fmt::Write` call) and
//! drops `io::Result`s whose error can carry a boxed `dyn Error` payload;
//! `std::env::var_os` drops one too. Neither collects, but both are indirect
//! calls the GC call-effects graph cannot close, so a helper that only warns
//! on a cold arm reads as one that may collect, and every generated call to it
//! becomes a safepoint. A helper that must stay a GC leaf reports through
//! this module instead: the text goes into a fixed stack buffer (digits
//! written by hand) and out through one `write(2)`; the environment is read
//! with `getenv`.

use std::ffi::CStr;

/// Whether the environment variable `name` is set (any value, empty too).
pub(crate) fn env_is_set(name: &CStr) -> bool {
    // SAFETY: `name` is NUL-terminated; `getenv` only reads the environment.
    !unsafe { libc::getenv(name.as_ptr()) }.is_null()
}

/// Write `parts` to fd 2 as they are, of any length. For the last words of a
/// process: several writes, so another thread's output can come in between.
pub(crate) fn text(parts: &[&str]) {
    for part in parts {
        // SAFETY: writes the initialized bytes of `part` to stderr.
        unsafe { libc::write(2, part.as_ptr().cast(), part.len() as _) };
    }
}

/// One line of at most 256 bytes; text past that is dropped.
pub(crate) struct Line {
    buf: [u8; 256],
    len: usize,
}

impl Line {
    pub(crate) fn new() -> Self {
        Self {
            buf: [0; 256],
            len: 0,
        }
    }

    fn bytes(&mut self, bytes: &[u8]) -> &mut Self {
        let n = bytes.len().min(self.buf.len() - self.len);
        self.buf[self.len..self.len + n].copy_from_slice(&bytes[..n]);
        self.len += n;
        self
    }

    pub(crate) fn str(&mut self, s: &str) -> &mut Self {
        self.bytes(s.as_bytes())
    }

    /// `value` in decimal.
    pub(crate) fn dec(&mut self, mut value: u64) -> &mut Self {
        let mut digits = [0u8; 20]; // u64::MAX has 20 decimal digits
        let mut start = digits.len();
        loop {
            start -= 1;
            digits[start] = b'0' + (value % 10) as u8;
            value /= 10;
            if value == 0 {
                break;
            }
        }
        self.bytes(&digits[start..])
    }

    /// `value` in decimal with its sign.
    pub(crate) fn signed(&mut self, value: i64) -> &mut Self {
        if value < 0 {
            self.str("-");
        }
        self.dec(value.unsigned_abs())
    }

    /// `value` as `0x` and 16 lowercase hex digits.
    pub(crate) fn hex(&mut self, value: u64) -> &mut Self {
        let mut digits = *b"0x0000000000000000";
        for (i, d) in digits[2..].iter_mut().enumerate() {
            let nibble = (value >> (60 - 4 * i)) & 0xf;
            *d = b"0123456789abcdef"[nibble as usize];
        }
        self.bytes(&digits)
    }

    /// The line as written so far.
    #[cfg(test)]
    fn text(&self) -> &[u8] {
        &self.buf[..self.len]
    }

    /// Write the line and a newline to fd 2. A short or failed write is not
    /// retried: this is a best-effort diagnostic.
    pub(crate) fn emit(&mut self) {
        if self.len == self.buf.len() {
            self.len -= 1;
        }
        self.buf[self.len] = b'\n';
        // SAFETY: writes `len + 1` initialized bytes of `buf` to stderr.
        unsafe { libc::write(2, self.buf.as_ptr().cast(), (self.len + 1) as _) };
    }
}

#[cfg(test)]
mod tests {
    use super::Line;

    #[test]
    fn numbers_read_as_core_fmt_writes_them() {
        for v in [0u64, 7, 10, 4096, 0x7fff_dead_beef, u64::MAX] {
            assert_eq!(Line::new().dec(v).text(), format!("{v}").as_bytes());
            assert_eq!(Line::new().hex(v).text(), format!("{v:#018x}").as_bytes());
        }
        for v in [0i64, -1, 42, i64::MIN, i64::MAX] {
            assert_eq!(Line::new().signed(v).text(), format!("{v}").as_bytes());
        }
    }

    #[test]
    fn a_long_line_is_cut_at_the_buffer() {
        let mut line = Line::new();
        for _ in 0..100 {
            line.str("abcdef");
        }
        assert_eq!(line.text().len(), 256);
    }
}
