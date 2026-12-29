//! `pipe()` and `unpipe()` of an accepted socket: Node's
//! `Readable.prototype.pipe` (`lib/internal/streams/readable.js`). The
//! destination is any writable, reached through its own methods.

use super::*;
use perry_runtime::closure::JsThis;
use perry_runtime::gc::{RootedSlice, RuntimeHandle, RuntimeHandleScope};

/// What a listener of a pipe is for, which is also its place in
/// [`Pipe::listeners`].
#[derive(Clone, Copy, PartialEq)]
enum On {
    Data,
    /// The end of the socket ends the destination, or only the pipe.
    End,
    /// `'close'` or `'finish'` of the destination.
    Over,
    Error,
    Drain,
}

const ROLES: [On; 5] = [On::Data, On::End, On::Over, On::Error, On::Drain];

pub(super) struct Pipe {
    dest: f64,
    listeners: [f64; ROLES.len()],
    /// `write()` answered `false`.
    waits: bool,
}

impl Pipe {
    pub(super) fn values(&mut self) -> impl Iterator<Item = &mut f64> {
        std::iter::once(&mut self.dest).chain(&mut self.listeners)
    }
}

/// `target[name](...args)`.
unsafe fn call(target: f64, name: &str, args: &[f64]) -> f64 {
    let scope = RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    let args = scope.root_nanbox_f64_slice(args);
    let name = scope.root_string_ptr(js_string_from_bytes(name.as_ptr(), name.len() as u32));
    let args = RuntimeHandleScope::refreshed_nanbox_f64_slice(&args);
    perry_runtime::object::js_native_call_method_str_key(
        target.get_nanbox_f64(),
        name.get_raw_const_ptr::<StringHeader>() as i64,
        args.as_ptr(),
        args.len(),
    )
}

fn text(value: &str) -> f64 {
    let value = js_string_from_bytes(value.as_ptr(), value.len() as u32);
    f64::from_bits(JSValue::string_ptr(value).bits())
}

unsafe fn property(target: f64, name: &str) -> f64 {
    let scope = RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    let key = js_string_from_bytes(name.as_ptr(), name.len() as u32);
    let object = perry_runtime::value::js_nanbox_get_pointer(target.get_nanbox_f64());
    match object {
        0 => undefined(),
        object => perry_runtime::object::js_object_get_field_by_name_f64(object as *const _, key),
    }
}

fn is(value: f64, expected: bool) -> bool {
    value.to_bits() == JSValue::bool(expected).bits()
}

/// Run `method` (`on`, `removeListener`…) of `target` for `event`.
unsafe fn listen(target: &RuntimeHandle<'_>, method: &str, event: &str, listener: f64) {
    let scope = RuntimeHandleScope::new();
    let listener = scope.root_nanbox_f64(listener);
    let event = text(event);
    let args = [event, listener.get_nanbox_f64()];
    call(target.get_nanbox_f64(), method, &args);
}

/// `socket.pipe(dest[, options])`.
pub(super) unsafe fn pipe(handle: i64, dest: f64, options: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let dest = scope.root_nanbox_f64(dest);
    let ends = !is(property(options, "end"), false);
    let socket = scope.root_nanbox_f64(nanbox_handle(handle));
    let listeners = ROLES.map(|on| {
        let info =
            perry_runtime::fn_info!(on_event, 1; with_flags(perry_runtime::closure::FN_BUILTIN));
        let closure = perry_runtime::closure::js_closure_alloc(info, 4);
        let captures = [
            socket.get_nanbox_f64(),
            dest.get_nanbox_f64(),
            f64::from(on as u32),
            f64::from(u8::from(ends)),
        ];
        for (slot, value) in captures.into_iter().enumerate() {
            perry_runtime::closure::js_closure_set_capture_f64(closure, slot as u32, value);
        }
        scope.root_nanbox_f64(js_nanbox_pointer(closure as i64))
    });
    let listener = |on: On| listeners[on as usize].get_nanbox_f64();
    let over = flow::add_pipe(handle, || Pipe {
        dest: dest.get_nanbox_f64(),
        listeners: ROLES.map(listener),
        waits: false,
    });
    if over {
        // Its `'end'` was heard already.
        let end = pointer_addr(listener(On::End)).unwrap_or(0) as i64;
        perry_runtime::builtins::js_queue_next_tick(end);
        return dest.get_nanbox_f64();
    }
    listen(&socket, "on", "end", listener(On::End));
    listen(&socket, "on", "data", listener(On::Data));
    listen(&dest, "prependListener", "error", listener(On::Error));
    listen(&dest, "on", "close", listener(On::Over));
    listen(&dest, "on", "finish", listener(On::Over));
    listen(&dest, "on", "drain", listener(On::Drain));
    let event = text("pipe");
    call(
        dest.get_nanbox_f64(),
        "emit",
        &[event, socket.get_nanbox_f64()],
    );
    if is(property(dest.get_nanbox_f64(), "writableNeedDrain"), true) {
        wait(handle, dest.get_nanbox_f64());
    } else {
        flow::resume(handle);
    }
    dest.get_nanbox_f64()
}

/// The destination is full: the socket waits for its `'drain'`, unless the
/// `write()` that said so removed the pipe.
fn wait(handle: i64, dest: f64) {
    let waits = flow::with_pipes(handle, |pipes| {
        let pipe = pipes
            .iter_mut()
            .find(|p| p.dest.to_bits() == dest.to_bits());
        pipe.map(|pipe| pipe.waits = true).is_some()
    });
    if waits == Some(true) {
        flow::pause(handle);
    }
}

unsafe extern "C" fn on_event(closure: *const ClosureHeader, _: JsThis, value: f64) -> f64 {
    let capture = |slot| perry_runtime::closure::js_closure_get_capture_f64(closure, slot);
    let scope = RuntimeHandleScope::new();
    let dest = scope.root_nanbox_f64(capture(1));
    let (on, ends) = (ROLES[capture(2) as usize], capture(3) != 0.0);
    let handle = perry_runtime::value::js_nanbox_get_pointer(capture(0));
    let value = scope.root_nanbox_f64(value);
    let this = scope.root_nanbox_f64(js_nanbox_pointer(closure as i64));
    match on {
        On::Data => {
            let below = call(dest.get_nanbox_f64(), "write", &[value.get_nanbox_f64()]);
            if is(below, false) {
                wait(handle, dest.get_nanbox_f64());
            }
        }
        On::End if ends => {
            call(dest.get_nanbox_f64(), "end", &[]);
        }
        On::End | On::Over => unpipe(handle, dest.get_nanbox_f64()),
        On::Error => {
            unpipe(handle, dest.get_nanbox_f64());
            // The pipe is gone already when its socket is.
            listen(&dest, "removeListener", "error", this.get_nanbox_f64());
            let event = text("error");
            let heard = call(dest.get_nanbox_f64(), "listenerCount", &[event]);
            if heard == 0.0 {
                let event = text("error");
                call(
                    dest.get_nanbox_f64(),
                    "emit",
                    &[event, value.get_nanbox_f64()],
                );
            }
        }
        On::Drain => {
            let dest = dest.get_nanbox_f64();
            let resumes = flow::with_pipes(handle, |pipes| {
                let mut waited = false;
                for pipe in pipes
                    .iter_mut()
                    .filter(|p| p.dest.to_bits() == dest.to_bits())
                {
                    waited |= std::mem::take(&mut pipe.waits);
                }
                waited && !pipes.iter().any(|pipe| pipe.waits)
            });
            if resumes == Some(true) {
                flow::resume(handle);
            }
        }
    }
    undefined()
}

/// `socket.unpipe([dest])`.
pub(super) unsafe fn unpipe(handle: i64, dest: f64) {
    let scope = RuntimeHandleScope::new();
    let socket = scope.root_nanbox_f64(nanbox_handle(handle));
    let all = js_is_undefined_or_null(dest);
    let mut held = RootedSlice::new();
    let removed = flow::with_pipes(handle, |pipes| {
        let first = pipes
            .iter()
            .position(|p| p.dest.to_bits() == dest.to_bits());
        let removed: Vec<Pipe> = match first {
            _ if all => pipes.drain(..).collect(),
            Some(first) => vec![pipes.remove(first)],
            None => Vec::new(),
        };
        let removed: Vec<_> = removed
            .iter()
            .map(|pipe| {
                let mut root = |value| scope.root_nanbox_f64(value).held(&mut held);
                (root(pipe.dest), pipe.listeners.map(&mut root), pipe.waits)
            })
            .collect();
        let stops = pipes.is_empty() && !removed.is_empty();
        (removed, stops, pipes.iter().any(|pipe| pipe.waits))
    });
    let Some((removed, stops, others_wait)) = removed else {
        return;
    };
    if stops {
        flow::pause(handle);
    }
    for (dest, listeners, waited) in removed {
        for (target, event, on) in [
            (&socket, "end", On::End),
            (&socket, "data", On::Data),
            (&dest, "error", On::Error),
            (&dest, "close", On::Over),
            (&dest, "finish", On::Over),
            (&dest, "drain", On::Drain),
        ] {
            let listener = listeners[on as usize].get_nanbox_f64();
            listen(target, "removeListener", event, listener);
        }
        // Nothing else resumes the socket for the destinations that stay.
        if waited && !stops && !others_wait {
            flow::resume(handle);
        }
        let info = scope.root_raw_mut_ptr(js_object_alloc(0, 1));
        let key = js_string_from_bytes(b"hasUnpiped".as_ptr(), 10);
        let value = f64::from_bits(JSValue::bool(false).bits());
        js_object_set_field_by_name(info.get_raw_mut_ptr(), key, value);
        let event = text("unpipe");
        let info = js_nanbox_pointer(info.get_raw_mut_ptr::<ObjectHeader>() as i64);
        let args = [event, socket.get_nanbox_f64(), info];
        call(dest.get_nanbox_f64(), "emit", &args);
    }
}
