//! What a test of this workspace asks of a collection on the page heap. The
//! extension crates and perry-stdlib compile their tests against the runtime
//! as a plain dependency, so this module is not `cfg(test)`.
//!
//! Nothing moves on the page heap. A test of "this reference survives a
//! collection" states that the collection REACHED the cell and left it where
//! it was ([`kept`]), with freed cells made unreadable ([`poison`]).
//!
//! A native target also reads its roots from the stack, conservatively. The
//! frames of a test hold the very words the test is about, so a collection
//! the test itself asks for would reach them whatever the product roots.
//! [`rooted_only`] runs it as the event loop does, with the frames of the
//! program gone: only registered roots, handles and heap edges count. A handle
//! is a stack word on such a target, so the feature `gc-test-hooks` keeps a
//! list of the live ones; without it a test crate has no `rooted_only`.

use crate::pheap::Gen;
#[cfg(any(test, feature = "gc-test-hooks"))]
use crate::pheap::scan;

/// The cells a test value names: a boxed word, a raw address or a pointer.
pub trait Cells {
    fn cells(&self) -> Vec<usize>;
}

macro_rules! cell_words {
    ($($t:ty: $word:expr),*) => {$(
        impl Cells for $t {
            fn cells(&self) -> Vec<usize> {
                let word: fn($t) -> u64 = $word;
                vec![(word(*self) & crate::value::POINTER_MASK) as usize]
            }
        }
    )*};
}
cell_words!(u64: |w| w, i64: |w| w as u64, usize: |w| w as u64, f64: f64::to_bits);

impl<T> Cells for *mut T {
    fn cells(&self) -> Vec<usize> {
        vec![*self as usize]
    }
}

impl<T> Cells for *const T {
    fn cells(&self) -> Vec<usize> {
        vec![*self as usize]
    }
}

impl<T: Cells + ?Sized> Cells for &T {
    fn cells(&self) -> Vec<usize> {
        (**self).cells()
    }
}

impl<T: Cells> Cells for [T] {
    fn cells(&self) -> Vec<usize> {
        self.iter().flat_map(Cells::cells).collect()
    }
}

impl<T: Cells, const N: usize> Cells for [T; N] {
    fn cells(&self) -> Vec<usize> {
        self[..].cells()
    }
}

impl<T: Cells> Cells for Vec<T> {
    fn cells(&self) -> Vec<usize> {
        self[..].cells()
    }
}

impl<T: Cells> Cells for Option<T> {
    fn cells(&self) -> Vec<usize> {
        self.iter().flat_map(Cells::cells).collect()
    }
}

impl<A: Cells, B: Cells> Cells for (A, B) {
    fn cells(&self) -> Vec<usize> {
        [self.0.cells(), self.1.cells()].concat()
    }
}

/// `after` names the cells `before` named, and a collection has reached every
/// one of them: a reached cell ages in place, so it is a survivor or old,
/// never new and never free.
pub fn kept(after: impl Cells, before: impl Cells) -> bool {
    let cells = after.cells();
    !cells.is_empty()
        && cells == before.cells()
        && cells.iter().all(|&cell| {
            crate::pheap::cell_of(cell)
                .is_some_and(|cell| matches!(cell.generation, Gen::Survivor | Gen::Old))
        })
}

/// Collections this thread has finished, of either kind.
pub fn collections() -> u64 {
    super::GC_STATS.with(|stats| stats.borrow().collection_count)
}

/// Freed cells of this thread are overwritten or made inaccessible from here
/// on, and never reused: a missed root is a wrong value or a fault, not a
/// read of old contents. For the life of the test thread, because a heap with
/// quarantined pages cannot go back.
pub fn poison() {
    crate::pheap::set_poison(true);
}

/// Runs `f`, whose collections read no stack word and no register, only the
/// live handles among them.
#[cfg(any(test, feature = "gc-test-hooks"))]
pub fn rooted_only<R>(f: impl FnOnce() -> R) -> R {
    struct Restore(u16);
    impl Drop for Restore {
        fn drop(&mut self) {
            scan::set_sabotage(self.0);
        }
    }
    let left_out = scan::NOSTACK | scan::NOGPREG | scan::NOFPREG;
    let _restore = Restore(scan::set_sabotage(
        scan::sabotage() | left_out | scan::LIVE_HANDLES,
    ));
    f()
}

/// [`rooted_only`] full collections, as many as `rounds`. An id parked in the
/// shared handle band is decided by the second.
#[cfg(any(test, feature = "gc-test-hooks"))]
pub fn collect_rooted_only(rounds: usize) {
    rooted_only(|| (0..rounds).for_each(|_| super::js_gc_collect()));
}
