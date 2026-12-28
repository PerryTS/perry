//! #10735 witness: `scan_cjs_main_module_root_mut`'s rewrite counter is a
//! diagnostic nothing else reads, which is exactly the kind of thing that
//! rots silently -- a future change that stops rewriting the cache would
//! report `total_rewrites=0` forever while looking perfectly healthy. This
//! test forces a REAL evacuating collection (not a passive scan that never
//! sees a move) and asserts both that the placeholder's address actually
//! changed and that the counter tracked it, per CLAUDE.md's "a gate must
//! assert its subject was live" rule.
//!
//! Lives here rather than in `module_require.rs` because a real evacuating
//! minor needs `CopyingNurseryTestGuard`'s preflight setup (generated write
//! barriers reporting "active", the conservative-full-scan test default
//! turned off, a clean shadow stack / remembered set) -- machinery private
//! to this `gc::tests` tree. That guard also clears the thread's mutable
//! scanner registry so unrelated GC tests see only the roots they install,
//! which would remove the very scanner under test, so this file
//! re-registers it explicitly after constructing the guard.

use super::super::*;
use super::support::CopyingNurseryTestGuard;
