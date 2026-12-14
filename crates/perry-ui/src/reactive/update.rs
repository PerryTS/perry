//! `state_set` propagation, `forEach` rendering and `onChange` dispatch.

use super::{ops, state_value, with_core, DeferredRebuild, ForEachBinding, NativeOps};
use crate::binding::{is_truthy, label_text};

unsafe extern "C" {
    fn js_closure_call1(closure: *const u8, this: perry_ffi::JsThis, arg: f64) -> f64;
    pub(super) fn js_nanbox_get_pointer(value: f64) -> i64;
}

/// Set a state cell and update every bound widget, in the order backends have
/// always used. Each step snapshots its bindings first, so a native op or user
/// closure that registers bindings or re-enters `state_set` does not panic.
pub fn state_set(handle: i64, value: f64) {
    with_core(|core| {
        if let Some(slot) = usize::try_from(handle - 1)
            .ok()
            .and_then(|idx| core.states.get_mut(idx))
        {
            *slot = value;
        }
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
                    .iter()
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
            .map(|indices| {
                indices
                    .iter()
                    .filter_map(|&bi| core.multi_text.get(bi))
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
            .map(|v| v.iter().map(|b| (b.show_handle, b.hide_handle)).collect())
            .unwrap_or_default()
    });
    for (show, hide) in visibility {
        (ops.set_hidden)(show, !truthy);
        if hide != 0 {
            (ops.set_hidden)(hide, truthy);
        }
    }

    let for_each: Vec<(i64, f64)> = with_core(|core| {
        core.for_each
            .get(&handle)
            .map(|v| {
                v.iter()
                    .map(|b| (b.container_handle, b.render_closure))
                    .collect()
            })
            .unwrap_or_default()
    });
    if !for_each.is_empty() {
        let deferred = ops.defer_foreach.is_some_and(|defer| defer());
        for (container, closure) in for_each {
            if deferred {
                defer_rebuild(container, closure, handle);
            } else {
                (ops.clear_children)(container);
                render_children(ops, container, closure, value, false);
            }
        }
    }

    for callback in snapshot(handle, |core| &core.on_change) {
        let closure_ptr = unsafe { js_nanbox_get_pointer(callback) } as *const u8;
        unsafe { js_closure_call1(closure_ptr, perry_ffi::JsThis::UNDEFINED, value) };
    }

    if ops.textfield.after_callbacks {
        write_textfields(ops, handle, &formatted);
    }
}

fn snapshot<T: Clone>(
    handle: i64,
    pick: impl FnOnce(&super::Core) -> &std::collections::HashMap<i64, Vec<T>>,
) -> Vec<T> {
    with_core(|core| pick(core).get(&handle).cloned().unwrap_or_default())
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

/// Call `closure(i)` for each `i in 0..count` and append the returned widgets.
/// `guarded` (the path-(b) handler) also skips a null closure and a zero child.
fn render_children(ops: &NativeOps, container: i64, closure: f64, count: f64, guarded: bool) {
    let n = count as i64;
    let closure_ptr = (ops.closure_ptr)(closure);
    if guarded && closure_ptr.is_null() {
        return;
    }
    for i in 0..n {
        let child =
            unsafe { js_closure_call1(closure_ptr, perry_ffi::JsThis::UNDEFINED, i as f64) };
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
    with_core(|core| {
        core.for_each
            .entry(state_handle)
            .or_default()
            .push(ForEachBinding {
                container_handle,
                render_closure,
            });
    });
}

/// Handler for the runtime's `forEach` re-render path: clear the host, then
/// render `count` children. NaN, negative and zero counts render none.
pub fn foreach_render_handler(container_handle: i64, render_closure: f64, count: f64) {
    let ops = ops();
    (ops.clear_children)(container_handle);
    render_children(ops, container_handle, render_closure, count, true);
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
    let ops = ops();
    for item in pending {
        let value = with_core(|core| state_value(core, item.state_handle));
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
