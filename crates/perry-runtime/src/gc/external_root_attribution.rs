//! Per-source attribution of the host root walk (`perry_gc_visit_roots`).
//!
//! An embedder that sees its root set grow (the host's census counts root
//! edges per object, e.g. a native host's in-process page reload) needs to
//! know WHICH runtime registry produced the edges: the native/shadow stack,
//! the module-global slots, or one of the registered root scanners. With
//! attribution enabled the walk counts, per source, the edges it reports and
//! the distinct addresses among them; a source whose edges exceed its
//! distinct addresses visits the same objects more than once (a duplicated
//! registration). Inert unless enabled: the walk then passes the host's
//! callback through unchanged.
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::ffi::c_void;

use super::EdgeCallback;

/// One source of the last attributed root walk.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct RootWalkSource {
    pub(super) name: &'static str,
    pub(super) edges: u64,
    pub(super) distinct: u64,
}

/// ABI row of [`perry_gc_root_walk_sources_v1`]. `name` is static UTF-8.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct PerryRootWalkSourceV1 {
    pub name: *const u8,
    pub name_len: usize,
    pub edges: u64,
    pub distinct: u64,
}

crate::perry_thread_local! {
    static ENABLED: Cell<bool> = const { Cell::new(false) };
    static LAST_WALK: RefCell<Vec<RootWalkSource>> = const { RefCell::new(Vec::new()) };
}

pub(super) fn enabled() -> bool {
    ENABLED.with(Cell::get)
}

/// The counting wrapper the walk hands its sources instead of the host's
/// callback: forwards every edge, counting it for the current source.
pub(super) struct CountingContext {
    inner: *mut c_void,
    visit: EdgeCallback,
    edges: u64,
    seen: HashSet<usize>,
    sources: Vec<RootWalkSource>,
}

impl CountingContext {
    pub(super) fn new(inner: *mut c_void, visit: EdgeCallback) -> Self {
        Self {
            inner,
            visit,
            edges: 0,
            seen: HashSet::new(),
            sources: Vec::new(),
        }
    }

    /// Close the current source under `name`. Sources without edges are
    /// still listed, so the row set shows every registry the walk consulted.
    pub(super) fn flush(&mut self, name: &'static str) {
        self.sources.push(RootWalkSource {
            name,
            edges: self.edges,
            distinct: self.seen.len() as u64,
        });
        self.edges = 0;
        self.seen.clear();
    }

    /// Publish this walk's rows as the thread's last attributed walk.
    pub(super) fn publish(self) {
        LAST_WALK.with(|last| *last.borrow_mut() = self.sources);
    }
}

pub(super) unsafe extern "C" fn counting_visit(ctx: *mut c_void, addr: usize) {
    let counting = &mut *ctx.cast::<CountingContext>();
    counting.edges += 1;
    counting.seen.insert(addr);
    (counting.visit)(counting.inner, addr);
}

/// Turn per-source attribution of this thread's host root walks on (1) or
/// off (0). Returns the previous setting. Diagnostics only: an attributed
/// walk keeps one address set per source while it runs.
#[unsafe(no_mangle)]
pub extern "C" fn perry_gc_root_walk_attribution_v1(enable: u32) -> u32 {
    u32::from(ENABLED.with(|e| e.replace(enable != 0)))
}

/// The sources of this thread's last attributed root walk, in walk order.
/// Writes at most `capacity` rows to `out` (which may be null when
/// `capacity` is 0) and returns the number of rows the walk had.
///
/// # Safety
/// `out` must be valid for `capacity` writes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn perry_gc_root_walk_sources_v1(
    out: *mut PerryRootWalkSourceV1,
    capacity: usize,
) -> usize {
    LAST_WALK.with(|last| {
        let last = last.borrow();
        if !out.is_null() {
            for (index, source) in last.iter().take(capacity).enumerate() {
                out.add(index).write(PerryRootWalkSourceV1 {
                    name: source.name.as_ptr(),
                    name_len: source.name.len(),
                    edges: source.edges,
                    distinct: source.distinct,
                });
            }
        }
        last.len()
    })
}

/// Number of module-global root slots registered on this thread
/// (`js_gc_register_global_root`, each slot once).
#[unsafe(no_mangle)]
pub extern "C" fn perry_gc_global_root_slot_count_v1() -> usize {
    super::super::roots::global_root_count()
}

#[cfg(test)]
pub(super) fn last_walk_for_tests() -> Vec<RootWalkSource> {
    LAST_WALK.with(|last| last.borrow().clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    unsafe extern "C" fn record(ctx: *mut c_void, addr: usize) {
        (*ctx.cast::<Vec<usize>>()).push(addr);
    }

    #[test]
    fn counting_context_forwards_every_edge_and_counts_duplicates_per_source() {
        let mut forwarded: Vec<usize> = Vec::new();
        let mut counting = CountingContext::new((&mut forwarded as *mut Vec<usize>).cast(), record);
        let ctx = (&mut counting as *mut CountingContext).cast::<c_void>();
        unsafe {
            counting_visit(ctx, 0x1000);
            counting_visit(ctx, 0x1000);
            counting_visit(ctx, 0x2000);
        }
        counting.flush("first");
        counting.flush("empty");
        unsafe { counting_visit(ctx, 0x1000) };
        counting.flush("second");
        counting.publish();
        assert_eq!(forwarded, vec![0x1000, 0x1000, 0x2000, 0x1000]);
        assert_eq!(
            last_walk_for_tests(),
            vec![
                RootWalkSource {
                    name: "first",
                    edges: 3,
                    distinct: 2
                },
                RootWalkSource {
                    name: "empty",
                    edges: 0,
                    distinct: 0
                },
                RootWalkSource {
                    name: "second",
                    edges: 1,
                    distinct: 1
                },
            ]
        );
        let mut rows = [PerryRootWalkSourceV1 {
            name: std::ptr::null(),
            name_len: 0,
            edges: 0,
            distinct: 0,
        }; 2];
        let total = unsafe { perry_gc_root_walk_sources_v1(rows.as_mut_ptr(), rows.len()) };
        assert_eq!(total, 3);
        let name = unsafe { std::slice::from_raw_parts(rows[0].name, rows[0].name_len) };
        assert_eq!(name, b"first");
        assert_eq!((rows[0].edges, rows[0].distinct), (3, 2));
        assert_eq!(
            unsafe { perry_gc_root_walk_sources_v1(std::ptr::null_mut(), 0) },
            3
        );
    }

    #[test]
    fn attribution_switch_reports_the_previous_setting() {
        assert_eq!(perry_gc_root_walk_attribution_v1(1), 0);
        assert!(enabled());
        assert_eq!(perry_gc_root_walk_attribution_v1(0), 1);
        assert!(!enabled());
    }
}
