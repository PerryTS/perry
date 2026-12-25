//! `PERRY_INCR_VERIFY=1`: every result an earlier build, module or call left
//! behind is computed again beside its reuse, and a difference stops the
//! compile. The reuse rules state when a stored result is still valid; this
//! mode is how a corpus run checks them.

pub(crate) fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        std::env::var("PERRY_INCR_VERIFY")
            .is_ok_and(|v| matches!(v.trim(), "1" | "true" | "on" | "yes"))
    })
}
