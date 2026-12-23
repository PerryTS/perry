//! What `js_bun_http_body_take`, the read of a `Bun.serve` stream body that
//! perry-stdlib implements for perry-ext-http, answers.

/// The read has not settled.
pub const PENDING: i32 = 0;
/// A chunk was passed to the sink.
pub const CHUNK: i32 = 1;
/// The stream ended.
pub const DONE: i32 = 2;
/// The stream failed, or produced a chunk that is not bytes.
pub const FAILED: i32 = 3;
