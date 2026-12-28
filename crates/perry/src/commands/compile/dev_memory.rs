//! How much memory a `perry dev` session may hold.
//!
//! A session keeps every module of the program. It gives that up, and never
//! the build, where the compiler gets too large for the machine.

use super::host_memory::{available, resident, return_freed};
use std::sync::OnceLock;

/// The part of the memory the compiler may hold with a session.
const SHARE: u64 = 4;

const MIB: u64 = 1 << 20;

/// `None` while the compiler holds no more than a session may; otherwise what
/// to tell the user. Memory that is free but not returned does not count.
pub(super) fn too_large() -> Option<String> {
    let limit = limit()?;
    if resident()? <= limit {
        return None;
    }
    return_freed();
    let held = resident()?;
    (held > limit).then(|| {
        format!(
            "session dropped: the compiler holds {} MB, and with a session it may hold {} MB. \
             Rebuilds collect every module.",
            held / MIB,
            limit / MIB
        )
    })
}

/// `PERRY_DEV_SESSION_MB`, or a quarter of the memory this process can get.
fn limit() -> Option<u64> {
    static LIMIT: OnceLock<Option<u64>> = OnceLock::new();
    *LIMIT.get_or_init(|| {
        let set = std::env::var("PERRY_DEV_SESSION_MB").ok();
        if let Some(set) = set.and_then(|value| value.trim().parse::<u64>().ok()) {
            return Some(set.saturating_mul(MIB));
        }
        Some(available()? / SHARE)
    })
}
