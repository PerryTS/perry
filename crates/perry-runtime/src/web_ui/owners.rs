//! The owners a count-form `ForEach` paints its rows under: bindings made while a pass renders
//! end with the pass, and a host ends with the owner it was first painted under.
//!
//! An id with `TAG` set is one of these; anything else names a perry-ui row owner, whose
//! disposal reaches here through [`dispose`].
use crate::ui_text_registry::{js_foreach_unregister_container, js_ui_owner_current};
use crate::web_state;
use std::cell::RefCell;
use std::collections::BTreeMap;

pub const TAG: u64 = 1 << 63;

struct Owner {
    parent: u64,
    cleanups: Vec<Box<dyn FnOnce()>>,
}

/// What a count-form host paints under: the owner current at its first paint, and the owner of
/// the pass on screen.
struct Pass {
    parent: u64,
    owner: u64,
}

crate::perry_thread_local! {
    static OWNERS: RefCell<BTreeMap<u64, Owner>> = const { RefCell::new(BTreeMap::new()) };
    static PASSES: RefCell<BTreeMap<i64, Pass>> = const { RefCell::new(BTreeMap::new()) };
    static NEXT: RefCell<u64> = const { RefCell::new(0) };
}

fn create(parent: u64) -> u64 {
    let id = NEXT.with(|n| {
        let mut n = n.borrow_mut();
        *n += 1;
        TAG | *n
    });
    OWNERS.with(|o| {
        o.borrow_mut().insert(
            id,
            Owner {
                parent,
                cleanups: Vec::new(),
            },
        )
    });
    id
}

/// Runs `cleanup` when the owner current now is disposed; false, and `cleanup` dropped
/// unrun, when that owner is not one of ours.
pub fn on_cleanup(cleanup: Box<dyn FnOnce()>) -> bool {
    let current = js_ui_owner_current();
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
    let children: Vec<u64> = OWNERS.with(|o| {
        o.borrow()
            .iter()
            .filter(|(_, c)| c.parent == owner)
            .map(|(id, _)| *id)
            .collect()
    });
    for child in children {
        dispose(child);
    }
    let hosts: Vec<i64> = PASSES.with(|p| {
        p.borrow()
            .iter()
            .filter(|(_, pass)| pass.parent == owner)
            .map(|(host, _)| *host)
            .collect()
    });
    for host in hosts {
        forget_host(host);
    }
    if let Some(own) = OWNERS.with(|o| o.borrow_mut().remove(&owner)) {
        for cleanup in own.cleanups.into_iter().rev() {
            cleanup();
        }
    }
    web_state::dispose_owner(owner);
}

fn forget_host(container: i64) {
    let pass = PASSES.with(|p| p.borrow_mut().remove(&container));
    if let Some(pass) = pass {
        dispose(pass.owner);
    }
    js_foreach_unregister_container(container);
}

/// Opens the owner for one pass of `container`'s host, ending the previous pass's; the caller
/// pushes the returned id on the owner stack while the rows render.
pub(super) fn begin_pass(container: i64) -> u64 {
    let (parent, previous) = PASSES.with(|p| {
        let mut passes = p.borrow_mut();
        let pass = passes.entry(container).or_insert_with(|| Pass {
            parent: js_ui_owner_current(),
            owner: 0,
        });
        (pass.parent, std::mem::take(&mut pass.owner))
    });
    dispose(previous);
    let owner = create(parent);
    PASSES.with(|p| {
        if let Some(pass) = p.borrow_mut().get_mut(&container) {
            pass.owner = owner;
        }
    });
    owner
}
