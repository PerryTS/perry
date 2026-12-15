//! DOM operations the keyed `ForEach` moves rows with, exported for the
//! crate that links perry-ui's reconcile (perry-runtime cannot depend on it).
pub use super::owners;
use super::{Host, Web};

/// Inserts `child`, or moves it when attached; `at` counts the host's children without `child`.
pub fn insert_child(host: i64, child: i64, at: usize) {
    Web::insert(host, child, at as f64);
}

pub fn remove_child(host: i64, child: i64) {
    Web::remove(host, child);
}
