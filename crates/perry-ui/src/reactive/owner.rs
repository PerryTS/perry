//! Owner scopes: every binding created while a `forEach` row renders belongs
//! to that row's owner and is removed when the row is discarded.
//!
//! The arena is a slot vector with a free list. A freed slot bumps its
//! generation, so a stale [`OwnerId`] reads as dead. The top level has no
//! owner and never disposes. No `RefCell` borrow is held while a cleanup runs.

use std::cell::RefCell;

/// Handle to an owner; dead once its slot's generation moves on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OwnerId {
    index: u32,
    generation: u32,
}

struct Node {
    generation: u32,
    live: bool,
    disposing: bool,
    parent: Option<OwnerId>,
    children: Vec<OwnerId>,
    cleanups: Vec<Box<dyn FnOnce()>>,
}

#[derive(Default)]
struct Arena {
    nodes: Vec<Node>,
    free: Vec<u32>,
}

thread_local! {
    static ARENA: RefCell<Arena> = RefCell::new(Arena::default());
}

// The current owner lives in the runtime, which pops the scopes of frames a
// JS throw abandoned; no Rust destructor runs on that unwind.
unsafe extern "C" {
    fn js_ui_owner_push(owner: u64);
    fn js_ui_owner_pop();
    fn js_ui_owner_current() -> u64;
}

/// Set on the ids the web runtime issues for its own count-form owners; none of them is in this
/// arena, so they read as no owner.
const RUNTIME_OWNED: u64 = 1 << 63;

impl OwnerId {
    /// The id as the runtime's owner stack holds it: nonzero, 0 is "no owner".
    pub fn bits(self) -> u64 {
        (u64::from(self.generation) << 32) | (u64::from(self.index) + 1)
    }

    /// The owner the runtime's owner stack names by `bits`.
    pub fn from_bits(bits: u64) -> Option<Self> {
        if bits & RUNTIME_OWNED != 0 {
            return None;
        }
        let index = (bits as u32).checked_sub(1)?;
        Some(Self {
            index,
            generation: (bits >> 32) as u32,
        })
    }
}

impl Arena {
    fn node_mut(&mut self, id: OwnerId) -> Option<&mut Node> {
        self.nodes
            .get_mut(id.index as usize)
            .filter(|n| n.live && n.generation == id.generation)
    }
}

/// The owner new bindings attach to; `None` at the top level.
pub fn current() -> Option<OwnerId> {
    OwnerId::from_bits(unsafe { js_ui_owner_current() })
}

/// Whether `id` names a live owner that is not being disposed.
pub fn is_alive(id: OwnerId) -> bool {
    ARENA.with(|a| a.borrow_mut().node_mut(id).is_some_and(|n| !n.disposing))
}

/// Create an owner, child of `parent`. A child of a dead or disposing parent
/// is returned already disposed, so whatever it later owns runs at once.
pub fn create(parent: Option<OwnerId>) -> OwnerId {
    let (id, parent_ok) = ARENA.with(|a| {
        let mut arena = a.borrow_mut();
        let parent_ok = match parent {
            Some(p) => arena.node_mut(p).is_some_and(|n| !n.disposing),
            None => true,
        };
        let slot = match arena.free.pop() {
            Some(index) => index,
            None => {
                arena.nodes.push(Node {
                    generation: 0,
                    live: false,
                    disposing: false,
                    parent: None,
                    children: Vec::new(),
                    cleanups: Vec::new(),
                });
                (arena.nodes.len() - 1) as u32
            }
        };
        let node = &mut arena.nodes[slot as usize];
        node.live = true;
        node.disposing = false;
        node.parent = parent;
        let id = OwnerId {
            index: slot,
            generation: node.generation,
        };
        if parent_ok {
            if let Some(p) = parent {
                arena
                    .node_mut(p)
                    .expect("parent checked live")
                    .children
                    .push(id);
            }
        }
        (id, parent_ok)
    });
    if !parent_ok {
        dispose(id);
    }
    id
}

/// Run `f` with `id` as the current owner, restoring the previous one after.
pub fn with_owner<R>(id: OwnerId, f: impl FnOnce() -> R) -> R {
    unsafe { js_ui_owner_push(id.bits()) };
    let result = f();
    unsafe { js_ui_owner_pop() };
    result
}

/// Enter `id` without leaving, as a frame a throw abandoned would.
#[cfg(test)]
pub(super) fn enter_for_test(id: OwnerId) {
    unsafe { js_ui_owner_push(id.bits()) };
}

/// Register `cleanup` with the current owner. At the top level it is dropped
/// (the top level never disposes); under a dead or disposing owner it runs now.
pub fn on_cleanup(cleanup: impl FnOnce() + 'static) {
    let Some(id) = current() else { return };
    let rejected = ARENA.with(|a| match a.borrow_mut().node_mut(id) {
        Some(node) if !node.disposing => {
            node.cleanups.push(Box::new(cleanup));
            None
        }
        _ => Some(cleanup),
    });
    if let Some(cleanup) = rejected {
        cleanup();
    }
}

/// Dispose `id`: owned children newest first, then cleanups newest first,
/// then free the slot. Disposing a dead or already disposing owner is a no-op.
pub fn dispose(id: OwnerId) {
    let taken = ARENA.with(|a| {
        let mut arena = a.borrow_mut();
        let node = arena.node_mut(id).filter(|n| !n.disposing)?;
        node.disposing = true;
        Some((
            std::mem::take(&mut node.children),
            std::mem::take(&mut node.cleanups),
        ))
    });
    let Some((children, cleanups)) = taken else {
        return;
    };
    unsafe { js_ui_owner_push(0) };
    for child in children.into_iter().rev() {
        dispose(child);
    }
    for cleanup in cleanups.into_iter().rev() {
        cleanup();
    }
    unsafe { js_ui_owner_pop() };
    ARENA.with(|a| {
        let mut arena = a.borrow_mut();
        let parent = arena.node_mut(id).and_then(|n| n.parent);
        if let Some(parent) = parent.and_then(|p| arena.node_mut(p)) {
            parent.children.retain(|c| *c != id);
        }
        let node = &mut arena.nodes[id.index as usize];
        node.live = false;
        node.disposing = false;
        node.parent = None;
        node.generation = node.generation.wrapping_add(1);
        arena.free.push(id.index);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    thread_local! { static ORDER: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) }; }

    fn note(tag: &'static str) -> impl FnOnce() {
        move || ORDER.with(|o| o.borrow_mut().push(tag))
    }

    fn order() -> Vec<&'static str> {
        ORDER.with(|o| std::mem::take(&mut *o.borrow_mut()))
    }

    #[test]
    fn children_dispose_before_cleanups_newest_first() {
        let root = create(None);
        let (a, b) = (create(Some(root)), create(Some(root)));
        with_owner(root, || {
            on_cleanup(note("root1"));
            on_cleanup(note("root2"));
        });
        with_owner(a, || on_cleanup(note("a")));
        with_owner(b, || on_cleanup(note("b")));
        dispose(root);
        assert_eq!(order(), ["b", "a", "root2", "root1"]);
        assert!(!is_alive(root) && !is_alive(a) && !is_alive(b));
    }

    #[test]
    fn reused_slot_makes_the_stale_id_dead() {
        let first = create(None);
        dispose(first);
        let second = create(None);
        assert_eq!(first.index, second.index);
        assert!(!is_alive(first) && is_alive(second));
        dispose(first);
        assert!(is_alive(second));
        with_owner(first, || on_cleanup(note("stale")));
        assert_eq!(order(), ["stale"]);
    }

    #[test]
    fn creation_during_dispose_is_disposed_at_once() {
        let root = create(None);
        let outer = root;
        with_owner(root, || {
            on_cleanup(move || {
                let child = create(Some(outer));
                with_owner(child, || on_cleanup(note("late")));
                note("cleanup")();
                assert!(!is_alive(child));
            })
        });
        dispose(root);
        assert_eq!(order(), ["late", "cleanup"]);
    }

    #[test]
    fn disposing_a_child_detaches_it_and_the_top_level_never_disposes() {
        let root = create(None);
        let child = create(Some(root));
        dispose(child);
        dispose(root);
        assert_eq!(order(), Vec::<&str>::new());
        assert!(current().is_none());
        on_cleanup(note("never"));
        assert_eq!(order(), Vec::<&str>::new());
    }
}
