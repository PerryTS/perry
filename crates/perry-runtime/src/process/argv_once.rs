//! The one `process.argv` array of a thread.
//!
//! Node hands out the same array on every read, so `process.argv ===
//! process.argv` holds and a `push` is seen by the next read. The array is
//! built at the first read and kept here; the cell is a GC root (the array is
//! nursery-allocated and this cell is its only reference).

use crate::array::ArrayHeader;

crate::perry_thread_local! {
    static CACHED_ARGV: std::cell::Cell<f64> = const { std::cell::Cell::new(0.0) };
}

/// The thread's argv array; `build` runs only for the first read.
pub(crate) fn process_argv_once(build: fn() -> *mut ArrayHeader) -> *mut ArrayHeader {
    let cached = CACHED_ARGV.with(|c| c.get());
    if cached != 0.0 {
        return crate::value::js_nanbox_get_pointer(cached) as *mut ArrayHeader;
    }
    let arr = build();
    CACHED_ARGV.with(|c| c.set(crate::value::js_nanbox_pointer(arr as i64)));
    arr
}

pub(crate) fn scan_process_argv_roots_mut(visitor: &mut crate::gc::RuntimeRootVisitor<'_>) {
    CACHED_ARGV.with(|cell| {
        let mut value = cell.get();
        if value != 0.0 && visitor.visit_nanbox_f64_slot(&mut value) {
            cell.set(value);
        }
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn argv_is_one_array_per_thread() {
        let a = crate::os::js_process_argv();
        let b = crate::os::js_process_argv();
        assert_eq!(a, b);
        let before = unsafe { (*a).length };
        let _ = crate::array::js_array_push_f64(a, 0.0);
        assert_eq!(
            unsafe { (*crate::os::js_process_argv()).length },
            before + 1
        );
    }
}
