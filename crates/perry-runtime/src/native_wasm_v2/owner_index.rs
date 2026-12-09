//! PRIVATE weak typed owner index. NOT a root provider and contains no JSValues.
//! Snapshot/publication is one existing native-GC-suppressed mutator transaction.
//! No Store inspection, weak-index walks or managed birth occurs in cppgc Trace.
//!
//! Incremental publication: a published edge bag is a pure function of the
//! Store's reference graph, which the engine versions with an epoch that
//! changes on every operation that can change it (table / reference-global /
//! element-segment mutation, creation of edge-carrying entities). A refresh at
//! the epoch of the last publication therefore publishes only owners that
//! have never been published; every other bag is already exact. Exported Wasm
//! calls that leave the reference graph alone (numeric code, memory traffic,
//! call_indirect) cost O(1) here instead of O(owners x Store graph).
use super::{
    custody::RootWord,
    owned_resource::{self, Kind},
};
use crate::native_handle::NativeHandleHeader;
use std::cell::{Cell, RefCell};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Entry {
    address: usize,
    generation: u64,
}
/// What a refresh needs to know about one registered owner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    /// Finalized, or its address now belongs to another allocation.
    Dead,
    /// Alive, but its native resource is not adopted yet (nothing to walk).
    Unadopted,
    /// Alive with an adopted native resource.
    Ready,
}
/// Bookkeeping of the incremental refresh, independent of the managed heap.
/// Invariant: every `published` owner's bag equals its snapshot at `epoch`.
struct OwnerSet<E> {
    published: Vec<E>,
    pending: Vec<E>,
    epoch: Option<u64>,
    prune_at: usize,
}
const MIN_PRUNE: usize = 64;
impl<E: Copy> OwnerSet<E> {
    const fn new() -> Self {
        Self {
            published: Vec::new(),
            pending: Vec::new(),
            epoch: None,
            prune_at: MIN_PRUNE,
        }
    }
    fn register(&mut self, entry: E) {
        self.pending.push(entry)
    }
    fn clear(&mut self) {
        self.published.clear();
        self.pending.clear();
        self.epoch = None;
        self.prune_at = MIN_PRUNE;
    }
    fn any(&self, mut f: impl FnMut(&E) -> bool) -> bool {
        self.published.iter().any(&mut f) || self.pending.iter().any(f)
    }
}
/// One refresh. `epoch` None = unknown graph version: republish everything.
/// `publish` may allocate managed memory but must not register owners or run
/// JS; owners registered meanwhile are still kept (appended to pending).
fn refresh<E: Copy>(
    set: &RefCell<OwnerSet<E>>,
    epoch: Option<u64>,
    mut state: impl FnMut(E) -> State,
    mut publish: impl FnMut(E),
) {
    let (mut published, pending, full) = {
        let mut set = set.borrow_mut();
        let full = epoch.is_none() || set.epoch != epoch;
        (
            std::mem::take(&mut set.published),
            std::mem::take(&mut set.pending),
            full,
        )
    };
    if full {
        published.retain(|&entry| match state(entry) {
            State::Dead => false,
            // Adopted resources are never un-adopted while their owner lives.
            State::Unadopted => true,
            State::Ready => {
                publish(entry);
                true
            }
        });
    }
    let mut waiting = Vec::new();
    for entry in pending {
        match state(entry) {
            State::Dead => {}
            State::Unadopted => waiting.push(entry),
            State::Ready => {
                publish(entry);
                published.push(entry);
            }
        }
    }
    let mut set = set.borrow_mut();
    let pruned = full || published.len() >= set.prune_at;
    if !full && pruned {
        // Amortized: owners can die while the graph never changes.
        published.retain(|&entry| state(entry) != State::Dead);
    }
    if pruned {
        set.prune_at = (published.len() * 2).max(MIN_PRUNE);
    }
    waiting.append(&mut set.pending);
    set.published = published;
    set.pending = waiting;
    set.epoch = epoch;
}
crate::perry_thread_local! {
    static NEXT: Cell<u64> = const { Cell::new(1) };
    static OWNERS: RefCell<OwnerSet<Entry>> = const { RefCell::new(OwnerSet::new()) };
}
pub(crate) fn next_generation() -> u64 {
    NEXT.with(|next| {
        let value = next.get();
        next.set(
            value
                .checked_add(1)
                .expect("Wasm owner generation exhausted"),
        );
        value
    })
}
pub(crate) fn register(cell: *mut NativeHandleHeader, generation: u64) {
    OWNERS.with(|owners| {
        owners.borrow_mut().register(Entry {
            address: cell as usize,
            generation,
        })
    });
}
unsafe fn state(entry: Entry) -> State {
    let cell = entry.address as *mut NativeHandleHeader;
    if owned_resource::current_generation(cell) != Some(entry.generation) {
        return State::Dead;
    }
    if owned_resource::native_resource(cell).1.is_null() {
        State::Unadopted
    } else {
        State::Ready
    }
}
/// Caller roots its real receiver/result while this runs, not the entire index.
/// snapshot reads engine facts into native scratch only and cannot invoke JS/GC.
/// No collection occurs while the owners' new edge bags are published. Temporary
/// per-owner handles drop inside this scope. The next precise safepoint is AFTER
/// this function returns, so dead cycles cannot be repeatedly revived by refresh.
/// `epoch` is the engine's reference-graph epoch (None: unknown, publish all).
pub(crate) unsafe fn refresh_all(
    epoch: Option<u64>,
    mut snapshot: impl FnMut(Kind, *mut std::ffi::c_void) -> Vec<RootWord>,
) {
    let _atomic = crate::gc::GcSuppressScope::new();
    OWNERS.with(|owners| {
        refresh(
            owners,
            epoch,
            |entry| unsafe { state(entry) },
            |entry| unsafe {
                let cell = entry.address as *mut NativeHandleHeader;
                let (kind, handle) = owned_resource::native_resource(cell);
                let words = snapshot(kind, handle);
                owned_resource::publish_snapshot(cell, &words);
            },
        )
    });
}
/// Heap Finish calls only after all managed Wasm owner finalizers completed and
/// engine counters permit whole-Store reset. No stale owner is dereferenced here.
pub(crate) fn clear_after_finish() {
    OWNERS.with(|owners| owners.borrow_mut().clear());
}

pub(super) unsafe fn has_live_owners() -> bool {
    OWNERS.with(|owners| {
        owners
            .borrow()
            .any(|&entry| unsafe { state(entry) } != State::Dead)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    /// A fake heap: owner id -> state; records every publication.
    struct Heap {
        states: BTreeMap<u32, State>,
        published: Vec<u32>,
    }
    impl Heap {
        fn new() -> Self {
            Self {
                states: BTreeMap::new(),
                published: Vec::new(),
            }
        }
        fn refresh(&mut self, set: &RefCell<OwnerSet<u32>>, epoch: Option<u64>) -> Vec<u32> {
            self.published.clear();
            let states = self.states.clone();
            let mut published = Vec::new();
            refresh(
                set,
                epoch,
                |id| states.get(&id).copied().unwrap_or(State::Dead),
                |id| published.push(id),
            );
            published.sort();
            self.published = published.clone();
            published
        }
    }

    #[test]
    fn unchanged_epoch_publishes_only_new_owners() {
        let set = RefCell::new(OwnerSet::new());
        let mut heap = Heap::new();
        for id in 0..3 {
            heap.states.insert(id, State::Ready);
            set.borrow_mut().register(id);
        }
        assert_eq!(heap.refresh(&set, Some(7)), vec![0, 1, 2]);
        // Same graph version: every bag is exact, nothing is re-walked.
        assert_eq!(heap.refresh(&set, Some(7)), Vec::<u32>::new());
        heap.states.insert(3, State::Ready);
        set.borrow_mut().register(3);
        assert_eq!(heap.refresh(&set, Some(7)), vec![3]);
        // The graph changed: every live owner is republished.
        assert_eq!(heap.refresh(&set, Some(8)), vec![0, 1, 2, 3]);
    }

    #[test]
    fn unknown_epoch_always_republishes() {
        let set = RefCell::new(OwnerSet::new());
        let mut heap = Heap::new();
        heap.states.insert(1, State::Ready);
        set.borrow_mut().register(1);
        assert_eq!(heap.refresh(&set, None), vec![1]);
        assert_eq!(heap.refresh(&set, None), vec![1]);
        // None never matches a later real epoch either.
        assert_eq!(heap.refresh(&set, Some(1)), vec![1]);
        assert_eq!(heap.refresh(&set, Some(1)), Vec::<u32>::new());
    }

    #[test]
    fn unadopted_owner_stays_pending_until_adopted() {
        // An Instance owner is registered before its engine instance exists;
        // a start-function import can refresh (and move the epoch) meanwhile.
        let set = RefCell::new(OwnerSet::new());
        let mut heap = Heap::new();
        heap.states.insert(5, State::Unadopted);
        set.borrow_mut().register(5);
        assert_eq!(heap.refresh(&set, Some(2)), Vec::<u32>::new());
        heap.states.insert(5, State::Ready);
        // Same epoch: it must still be published exactly once.
        assert_eq!(heap.refresh(&set, Some(2)), vec![5]);
        assert_eq!(heap.refresh(&set, Some(2)), Vec::<u32>::new());
    }

    #[test]
    fn dead_owners_are_dropped_and_never_published() {
        let set = RefCell::new(OwnerSet::new());
        let mut heap = Heap::new();
        for id in 0..2 {
            heap.states.insert(id, State::Ready);
            set.borrow_mut().register(id);
        }
        heap.refresh(&set, Some(1));
        heap.states.insert(0, State::Dead);
        assert_eq!(heap.refresh(&set, Some(2)), vec![1]);
        assert_eq!(set.borrow().published, vec![1]);
        // A pending owner that died before adoption is forgotten too.
        heap.states.insert(9, State::Unadopted);
        set.borrow_mut().register(9);
        heap.refresh(&set, Some(2));
        heap.states.insert(9, State::Dead);
        heap.refresh(&set, Some(2));
        assert!(set.borrow().pending.is_empty());
    }

    #[test]
    fn index_stays_bounded_when_owners_die_without_graph_changes() {
        // e.g. Table.prototype.get births a fresh function owner per call.
        let set = RefCell::new(OwnerSet::new());
        let mut heap = Heap::new();
        for id in 0..10_000u32 {
            heap.states.insert(id, State::Ready);
            set.borrow_mut().register(id);
            heap.refresh(&set, Some(1));
            heap.states.insert(id, State::Dead);
        }
        let len = set.borrow().published.len();
        assert!(len <= 2 * MIN_PRUNE, "index grew to {len}");
    }

    #[test]
    fn many_refreshes_do_not_scale_with_owner_count() {
        // Perf shape of an animation frame: thousands of exported calls, each
        // refreshing twice, against a Store with many owners. With an
        // unchanged epoch no owner is visited at all.
        let set = RefCell::new(OwnerSet::new());
        let owners = 2_000u32;
        for id in 0..owners {
            set.borrow_mut().register(id);
        }
        let visits = Cell::new(0usize);
        let run = |epoch| {
            refresh(
                &set,
                Some(epoch),
                |_| {
                    visits.set(visits.get() + 1);
                    State::Ready
                },
                |_| {},
            )
        };
        run(1);
        let after_first = visits.get();
        assert_eq!(after_first, owners as usize);
        for _ in 0..10_000 {
            run(1);
        }
        assert_eq!(visits.get(), after_first, "unchanged epoch visited owners");
        run(2);
        assert_eq!(visits.get(), after_first + owners as usize);
    }
}
