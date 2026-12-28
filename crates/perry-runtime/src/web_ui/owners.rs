//! The owners a count-form `ForEach` paints its rows under: bindings made while a pass renders
//! end with the pass, and a host ends with the owner it was first painted under.
//!
//! An id with `TAG` set is one of these; anything else names a perry-ui row owner, whose
//! disposal reaches here through [`dispose`]. An owner's record holds what it made, so ending it
//! visits only that.
use crate::ui_text_registry::{js_foreach_unregister_container, js_ui_owner_current};
use crate::web_state;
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

#[derive(Default)]
pub(crate) struct Owners {
    live: BTreeMap<u64, Owner>,
    passes: BTreeMap<i64, u64>,
    next: u64,
}

impl Owners {
    pub(crate) fn note_binding(&mut self, owner: u64, state: i64) {
        if owner == 0 {
            return;
        }
        let bound = &mut self.live.entry(owner).or_default().bound;
        if bound.last() != Some(&state) {
            bound.push(state);
        }
    }
}

fn with_owners<T>(f: impl FnOnce(&mut Owners) -> T) -> T {
    web_state::with_widgets(|widgets| f(&mut widgets.owners))
}

pub(super) fn on_widget_cleanup(cleanup: impl FnOnce() + 'static) {
    let current = js_ui_owner_current();
    if current != 0 {
        with_owners(|owners| {
            owners
                .live
                .entry(current)
                .or_default()
                .cleanups
                .push(Box::new(cleanup))
        });
    }
}

/// Runs `cleanup` when the owner current now is disposed; false, and `cleanup` dropped
/// unrun, when that owner is not one of ours.
pub fn on_cleanup(cleanup: Box<dyn FnOnce()>) -> bool {
    let current = js_ui_owner_current();
    if current & TAG == 0 {
        return false;
    }
    with_owners(|o| match o.live.get_mut(&current) {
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
    let Some(own) = with_owners(|o| o.live.remove(&owner)) else {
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
    if let Some(owner) = with_owners(|o| o.passes.remove(&container)) {
        dispose(owner);
    }
    js_foreach_unregister_container(container);
}

/// Whether `owner` is still the pass `container` renders; a row that sets its own count replaces
/// the pass that is running it.
pub(super) fn is_current(container: i64, owner: u64) -> bool {
    with_owners(|o| o.passes.get(&container) == Some(&owner))
}

/// Opens the owner for one pass of `container`'s host, ending the previous pass's; the caller
/// pushes the returned id on the owner stack while the rows render.
pub(super) fn begin_pass(container: i64) -> u64 {
    let parent = js_ui_owner_current();
    let previous = with_owners(|o| o.passes.get(&container).copied());
    if let Some(previous) = previous {
        dispose(previous);
    }
    let owner = with_owners(|o| {
        if previous.is_none() && parent != 0 {
            o.live.entry(parent).or_default().hosts.push(container);
        }
        o.next += 1;
        let owner = TAG | o.next;
        o.live.insert(owner, Owner::default());
        o.passes.insert(container, owner);
        owner
    });
    owner
}
