//! Response-build fast path for HTTP/1.
//!
//! The per-response head build runs for *every* response a perry HTTP/1
//! server emits, so the small-response RPS hot path is dominated by the
//! constant work this module precomputes:
//!
//! - **`keep_alive_header_value`** — interns the `Keep-Alive: timeout=N`
//!   value for the timeouts a server actually runs with (Node's 5 s
//!   default, plus 0/10/30/60/120 s), so the per-response `format!` only
//!   fires for an unusual timeout. The string produced is byte-identical
//!   to `format!("timeout={}", secs)`.
//!
//! Every helper is a pure lookup that returns `None` (or falls through)
//! for any input the slow path would have handled differently, so the
//! bytes on the wire are unchanged. The fast path is a shortcut for the
//! common case, never a replacement for the general one.

/// The interned `Keep-Alive: timeout=N` *value* for the keep-alive
/// timeouts servers commonly run with. `secs` is the already-floored
/// `keepAliveTimeout / 1000`, matching `apply_default_connection_headers`.
///
/// Returns a `&'static str` equal to `format!("timeout={}", secs)` for the
/// listed values, or `None` to fall back to the `format!` allocation.
#[inline]
pub(crate) fn keep_alive_header_value(secs: u64) -> Option<&'static str> {
    Some(match secs {
        0 => "timeout=0",
        5 => "timeout=5", // Node's default keepAliveTimeout (5_000 ms).
        10 => "timeout=10",
        15 => "timeout=15",
        30 => "timeout=30",
        60 => "timeout=60",
        120 => "timeout=120",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The interned `Keep-Alive` value must be byte-identical to the
    /// `format!` the slow path used.
    #[test]
    fn keep_alive_value_matches_format() {
        for secs in [0u64, 5, 10, 15, 30, 60, 120] {
            assert_eq!(
                keep_alive_header_value(secs),
                Some(format!("timeout={secs}").as_str())
            );
        }
        // An unusual timeout falls back to the format! path.
        assert_eq!(keep_alive_header_value(7), None);
    }
}
