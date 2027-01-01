//! `state_set` propagation, `forEach` rendering and `onChange` dispatch.

use super::{
    Bindings, DeferredRebuild, ForEachBinding, NativeOps, Rows, add_binding, ops, owner, persist,
    state_value, with_core,
};
use crate::binding::{is_truthy, label_text};

unsafe extern "C" {
    fn js_closure_call1(closure: *const u8, this: perry_ffi::JsThis, arg: f64) -> f64;
    pub(super) fn js_nanbox_get_pointer(value: f64) -> i64;
    /// Drops the runtime's path-(b) `ForEach` registrations for one host.
    fn js_foreach_unregister_container(container_handle: i64);
}

/// Set a state cell and update every bound widget, in the order backends have
/// always used. Each step snapshots its bindings first, so a native op or user
/// closure that registers bindings or re-enters `state_set` does not panic.
pub fn state_set(handle: i64, value: f64) {
    with_core(|core| {
        if let Some(slot) = super::handle::index(handle).and_then(|idx| core.states.get_mut(idx)) {
            *slot = value;
        }
        persist::on_change(&core.states);
    });
    let ops = ops();
    let formatted = label_text(value);
    // Read before any binding runs user code, which can move a heap string.
    let truthy = is_truthy(value);

    let texts: Vec<(i64, String)> = with_core(|core| {
        core.text
            .get(&handle)
            .map(|bindings| {
                bindings
                    .values()
                    .map(|b| {
                        (
                            b.text_handle,
                            format!("{}{}{}", b.prefix, formatted, b.suffix),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default()
    });
    for (text_handle, text) in texts {
        (ops.set_text)(text_handle, &text);
    }

    let multi: Vec<(i64, String)> = with_core(|core| {
        core.multi_text_index
            .get(&handle)
            .map(|ids| {
                ids.iter()
                    .filter_map(|bi| core.multi_text.get(bi))
                    .map(|b| (b.text_handle, super::multi_text(core, &b.parts)))
                    .collect()
            })
            .unwrap_or_default()
    });
    for (text_handle, text) in multi {
        (ops.set_text)(text_handle, &text);
    }

    for slider in snapshot(handle, |core| &core.slider) {
        (ops.set_slider_value)(slider, value);
    }
    for toggle in snapshot(handle, |core| &core.toggle) {
        (ops.set_toggle)(toggle, truthy);
    }

    if !ops.textfield.after_callbacks {
        write_textfields(ops, handle, &formatted);
    }

    let visibility: Vec<(i64, i64)> = with_core(|core| {
        core.visibility
            .get(&handle)
            .map(|v| v.values().map(|b| (b.show_handle, b.hide_handle)).collect())
            .unwrap_or_default()
    });
    for (show, hide) in visibility {
        (ops.set_hidden)(show, !truthy);
        if hide != 0 {
            (ops.set_hidden)(hide, truthy);
        }
    }

    let for_each: Vec<(u64, i64, f64, bool)> = with_core(|core| {
        core.for_each
            .get(&handle)
            .map(|v| {
                v.iter()
                    .map(|(id, b)| (*id, b.container_handle, b.render_closure, b.keyed))
                    .collect()
            })
            .unwrap_or_default()
    });
    if !for_each.is_empty() {
        let deferred = ops.defer_foreach.is_some_and(|defer| defer());
        for (id, container, closure, keyed) in for_each {
            // An earlier rebuild may have disposed this host's owner.
            if !with_core(|core| {
                core.for_each
                    .get(&handle)
                    .is_some_and(|m| m.contains_key(&id))
            }) {
                continue;
            }
            if deferred {
                defer_rebuild(container, closure, handle);
            } else if keyed {
                // Re-read: an earlier host's render may have let a GC move the array.
                super::keyed::reconcile(container, super::state_get(handle));
            } else {
                (ops.clear_children)(container);
                render_children(ops, container, closure, value, false);
            }
        }
    }

    let callback_ids: Vec<u64> = with_core(|core| {
        core.on_change
            .get(&handle)
            .map(|v| v.keys().copied().collect())
            .unwrap_or_default()
    });
    for id in callback_ids {
        // Re-read each: an earlier callback may have disposed this one's owner
        // or moved its closure.
        let live = with_core(|core| core.on_change.get(&handle)?.get(&id).copied());
        let Some(callback) = live else { continue };
        let closure_ptr = unsafe { js_nanbox_get_pointer(callback) } as *const u8;
        unsafe { js_closure_call1(closure_ptr, perry_ffi::JsThis::UNDEFINED, value) };
    }

    if ops.textfield.after_callbacks {
        write_textfields(ops, handle, &formatted);
    }
}

fn snapshot<T: Clone>(handle: i64, pick: impl FnOnce(&super::Core) -> &Bindings<T>) -> Vec<T> {
    with_core(|core| {
        pick(core)
            .get(&handle)
            .map(|v| v.values().cloned().collect())
            .unwrap_or_default()
    })
}

fn write_textfields(ops: &NativeOps, handle: i64, formatted: &str) {
    for binding in snapshot(handle, |core| &core.textfield) {
        if !ops.textfield.suppress {
            (ops.set_textfield_text)(binding.textfield_handle, formatted);
            continue;
        }
        if binding.suppress.get() {
            continue;
        }
        binding.suppress.set(true);
        (ops.set_textfield_text)(binding.textfield_handle, formatted);
        binding.suppress.set(false);
    }
}

/// Dispose the owners of the rows previously rendered into `container`,
/// newest first, keeping the host's entry.
fn dispose_rows(container: i64) {
    let previous = with_core(|core| {
        core.rows
            .get_mut(&container)
            .map(|rows| std::mem::take(&mut rows.owners))
            .unwrap_or_default()
    });
    for row in previous.into_iter().rev() {
        owner::dispose(row);
    }
}

/// Drop everything the core and the runtime keep for a discarded host.
pub(super) fn forget_container(container: i64, runtime_registered: bool) {
    dispose_rows(container);
    super::keyed::forget(container);
    with_core(|core| {
        core.rows.remove(&container);
        core.deferred.retain(|d| d.container_handle != container);
    });
    if runtime_registered {
        unsafe { js_foreach_unregister_container(container) };
    }
}

/// Dispose the previous rows, then call `closure(i)` for each `i in 0..count`
/// inside a fresh row owner and append the returned widgets. The owner is a
/// child of the one current when the host was first painted. `guarded` (the
/// path-(b) handler) also skips a null closure and a zero child.
fn render_children(ops: &NativeOps, container: i64, closure: f64, count: f64, guarded: bool) {
    dispose_rows(container);
    let n = count as i64;
    let parent = with_core(|core| {
        core.rows
            .entry(container)
            .or_insert_with(|| Rows {
                parent: owner::current(),
                owners: Vec::new(),
            })
            .parent
    });
    let closure_ptr = (ops.closure_ptr)(closure);
    if guarded && closure_ptr.is_null() {
        return;
    }
    for i in 0..n {
        let row = owner::create(parent);
        with_core(|core| {
            if let Some(rows) = core.rows.get_mut(&container) {
                rows.owners.push(row);
            }
        });
        let child = owner::with_owner(row, || unsafe {
            js_closure_call1(closure_ptr, perry_ffi::JsThis::UNDEFINED, i as f64)
        });
        let child_handle = (ops.child_handle)(child);
        if guarded && child_handle == 0 {
            continue;
        }
        (ops.add_child)(container, child_handle);
    }
}

/// Render the initial `forEach` children and register for later `state_set`s.
pub fn for_each_init(container_handle: i64, state_handle: i64, render_closure: f64) {
    let count = with_core(|core| state_value(core, state_handle));
    render_children(ops(), container_handle, render_closure, count, false);
    add_binding(
        |core| &mut core.for_each,
        state_handle,
        ForEachBinding {
            container_handle,
            render_closure,
            keyed: false,
        },
    );
    owner::on_cleanup(move || forget_container(container_handle, false));
}

/// Handler for the runtime's `forEach` re-render path: clear the host, then
/// render `count` children. NaN, negative and zero counts render none.
pub fn foreach_render_handler(container_handle: i64, render_closure: f64, count: f64) {
    let ops = ops();
    let first_paint = with_core(|core| !core.rows.contains_key(&container_handle));
    (ops.clear_children)(container_handle);
    render_children(ops, container_handle, render_closure, count, true);
    if first_paint {
        owner::on_cleanup(move || forget_container(container_handle, true));
    }
}

fn defer_rebuild(container: i64, closure: f64, state_handle: i64) {
    with_core(|core| {
        if let Some(existing) = core
            .deferred
            .iter_mut()
            .find(|e| e.container_handle == container)
        {
            existing.render_closure = closure;
            existing.state_handle = state_handle;
        } else {
            core.deferred.push(DeferredRebuild {
                container_handle: container,
                render_closure: closure,
                state_handle,
            });
        }
    });
}

/// Whether any `forEach` rebuild is waiting for `defer_foreach` to clear.
pub fn has_deferred_rebuilds() -> bool {
    with_core(|core| !core.deferred.is_empty())
}

/// Replay deferred rebuilds with the freshest state. The queue is taken before
/// any user closure runs, so a re-entrant `state_set` sees it empty.
pub fn replay_deferred_rebuilds() {
    let pending = with_core(|core| std::mem::take(&mut core.deferred));
    // An earlier rebuild can dispose the binding that names a later closure.
    let scope = perry_ffi::TransientRootScope::enter();
    for item in &pending {
        scope.root_nanbox(item.render_closure);
    }
    let ops = ops();
    for item in pending {
        // An earlier replay may have disposed this host with its row.
        let live = with_core(|core| {
            core.for_each
                .get(&item.state_handle)?
                .values()
                .find(|b| b.container_handle == item.container_handle)
                .map(|b| b.keyed)
        });
        let Some(keyed) = live else { continue };
        let value = with_core(|core| state_value(core, item.state_handle));
        if keyed {
            super::keyed::reconcile(item.container_handle, value);
            continue;
        }
        (ops.clear_children)(item.container_handle);
        render_children(
            ops,
            item.container_handle,
            item.render_closure,
            value,
            false,
        );
    }
}
