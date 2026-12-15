//! The owners a count-form `ForEach` paints its rows under: bindings made while a pass renders
//! end with the pass, and a host ends with the owner it was first painted under.
//!
//! An id with `TAG` set is one of these; anything else names a perry-ui row owner, whose
//! disposal reaches here through [`dispose`]. An owner's record holds what it made, so ending it
//! visits only that.
use crate::ui_text_registry::{js_foreach_unregister_container, js_ui_owner_current};
use crate::web_state;
use std::cell::RefCell;
use std::collections::BTreeMap;

pub const TAG: u64 = 1 << 63;

#[derive(Default)]
struct Owner {
    /// Count-form hosts first painted under this owner.
    hosts: Vec<i64>,
    /// States holding a binding made under this owner.
    bound: Vec<i64>,
    cleanups: Vec<Box<dyn FnOnce()>>,
}

/// The owner of the pass on screen in a count-form host.
struct Pass {
    owner: u64,
}

crate::perry_thread_local! {
    static OWNERS: RefCell<BTreeMap<u64, Owner>> = const { RefCell::new(BTreeMap::new()) };
    static PASSES: RefCell<BTreeMap<i64, Pass>> = const { RefCell::new(BTreeMap::new()) };
    static NEXT: RefCell<u64> = const { RefCell::new(0) };
}

fn create() -> u64 {
    let id = NEXT.with(|n| {
        let mut n = n.borrow_mut();
        *n += 1;
        TAG | *n
    });
    OWNERS.with(|o| {
        o.borrow_mut().insert(id, Owner::default());
    });
    id
}

/// Records that `state` holds a binding made under `owner`.
pub(crate) fn note_binding(owner: u64, state: i64) {
    if owner == 0 {
        return;
    }
    OWNERS.with(|o| {
        let mut owners = o.borrow_mut();
        let bound = &mut owners.entry(owner).or_default().bound;
        if bound.last() != Some(&state) {
            bound.push(state);
        }
    });
}

/// Runs `cleanup` when the owner current now is disposed; false, and `cleanup` dropped
/// unrun, when that owner is not one of ours.
pub fn on_cleanup(cleanup: Box<dyn FnOnce()>) -> bool {
    let current = js_ui_owner_current();
    if current & TAG == 0 {
        return false;
    }
    OWNERS.with(|o| match o.borrow_mut().get_mut(&current) {
        Some(owner) => {
            owner.cleanups.push(cleanup);
            true
        }
        None => false,
    })
}

/// Ends everything made under `owner`: its bindings, the hosts first painted under it, the
/// owners below it, and what was registered with [`on_cleanup`].
pub fn dispose(owner: u64) {
    if owner == 0 {
        return;
    }
    let Some(own) = OWNERS.with(|o| o.borrow_mut().remove(&owner)) else {
        return;
    };
    for host in own.hosts {
        forget_host(host);
    }
    for cleanup in own.cleanups.into_iter().rev() {
        cleanup();
    }
    web_state::dispose_owner(owner, &own.bound);
}

fn forget_host(container: i64) {
    let pass = PASSES.with(|p| p.borrow_mut().remove(&container));
    if let Some(pass) = pass {
        dispose(pass.owner);
    }
    js_foreach_unregister_container(container);
}

/// Whether `owner` is still the pass `container` renders; a row that sets its own count replaces
/// the pass that is running it.
pub(super) fn is_current(container: i64, owner: u64) -> bool {
    PASSES.with(|p| {
        p.borrow()
            .get(&container)
            .is_some_and(|pass| pass.owner == owner)
    })
}

/// Opens the owner for one pass of `container`'s host, ending the previous pass's; the caller
/// pushes the returned id on the owner stack while the rows render.
pub(super) fn begin_pass(container: i64) -> u64 {
    let first = PASSES.with(|p| !p.borrow().contains_key(&container));
    if first {
        let parent = js_ui_owner_current();
        if parent != 0 {
            OWNERS.with(|o| {
                o.borrow_mut()
                    .entry(parent)
                    .or_default()
                    .hosts
                    .push(container)
            });
        }
    }
    let previous = PASSES.with(|p| p.borrow().get(&container).map_or(0, |pass| pass.owner));
    dispose(previous);
    let owner = create();
    PASSES.with(|p| p.borrow_mut().insert(container, Pass { owner }));
    owner
}
