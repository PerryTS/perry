//! The part of the runtime's `AsyncModule` record (`perry-runtime`,
//! `async_module.rs`) that compiled code knows: the size of its storage and
//! the status word it reads directly. The status is the record's first word,
//! so its offset does not depend on the target's pointer width; the runtime
//! asserts all three facts against the struct for the target it is built for.

/// Eight-byte words a module reserves for its record.
pub const ASYNC_MODULE_WORDS: usize = 16;
/// Byte offset of the `u64` status.
pub const ASYNC_MODULE_STATUS_OFFSET: usize = 0;
/// The status of a module whose evaluation finished.
pub const ASYNC_MODULE_EVALUATED: u64 = 3;
