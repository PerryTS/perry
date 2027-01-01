//! The interface as an emitter: its listeners, its question and its state.

use super::*;
use perry_runtime::gc::RuntimeHandleScope;
use std::borrow::Cow;

#[derive(Clone)]
pub(super) struct Listener {
    pub(super) event: Cow<'static, str>,
    /// `event` is "line", which is asked for each line.
    is_line: bool,
    pub(super) callback: i64,
    pub(super) once: bool,
}

#[derive(Clone)]
pub(super) struct Question {
    pub(super) callback: i64,
    /// Tells this question from the others of the interface.
    id: u64,
    /// The prompt that the question replaced.
    old_prompt: String,
}

/// Whether the interface is closed. The slot of a closed one can be free.
pub(super) fn is_closed(handle: i64) -> bool {
    with_interface(handle, |state| state.closed).unwrap_or(true)
}

fn throw_if_closed(handle: i64) {
    if is_closed(handle) {
        perry_runtime::exception::throw_core(
            perry_runtime::readline_helpers::use_after_close_error(),
        );
    }
}

/// Calls the listeners of `event`, and says how many there were. No borrow is
/// held meanwhile: a listener can use the interface, and a collection scans it.
fn emit(handle: i64, event: &str, line: Option<&str>) -> i32 {
    let one = with_interface(handle, |state| {
        let mut callbacks = state.listeners.iter().filter(|l| l.event == event);
        let first = callbacks.next().map(|l| (l.callback, l.once));
        (first, callbacks.next().is_some())
    });
    let Some((Some(first), several)) = one else {
        return 0;
    };
    if !several && !first.1 {
        call_listener(handle, first.0, line);
        return 1;
    }
    let scope = RuntimeHandleScope::new();
    let mut callbacks_keep = perry_runtime::gc::RootedSlice::new();
    let callbacks: Vec<_> = with_interface(handle, |state| {
        let listeners = state.listeners.iter().filter(|l| l.event == event);
        listeners
            .map(|l| {
                (
                    scope
                        .root_raw_const_ptr(l.callback as *const ClosureHeader)
                        .held(&mut callbacks_keep),
                    l.once,
                )
            })
            .collect()
    })
    .unwrap_or_default();
    for (callback, once) in &callbacks {
        let callback = callback.get_raw_const_ptr::<ClosureHeader>() as i64;
        if *once {
            remove_listener(handle, event, callback, true);
        }
        call_listener(handle, callback, line);
    }
    callbacks.len() as i32
}

/// The `this` of a listener.
pub(super) fn receiver(handle: i64) -> perry_runtime::closure::JsThis {
    perry_runtime::closure::JsThis::from_f64(handle_value(handle))
}

pub(super) fn call_listener(handle: i64, callback: i64, line: Option<&str>) {
    let this = receiver(handle);
    let scope = RuntimeHandleScope::new();
    let callback = scope.root_raw_const_ptr(callback as *const ClosureHeader);
    match line.map(callback_arg) {
        Some(line) => js_closure_call1(callback.get_raw_const_ptr(), this, line),
        None => js_closure_call0(callback.get_raw_const_ptr(), this),
    };
}

pub(super) fn remove_listener(handle: i64, event: &str, callback: i64, once_only: bool) {
    with_interface_mut(handle, |state| {
        let found =
            |l: &Listener| l.event == event && l.callback == callback && (l.once || !once_only);
        // node's `once` takes out its own wrapper, `off` the newest match.
        let at = if once_only {
            state.listeners.iter().position(found)
        } else {
            state.listeners.iter().rposition(found)
        };
        if let Some(at) = at {
            state.listeners.remove(at);
        }
    });
}

/// Whether the stdin interface has someone who waits for a line.
pub(super) fn stdin_line_awaited() -> bool {
    with_interface(STDIN_READLINE_HANDLE, |state| {
        !state.closed && (state.question.is_some() || state.listeners.iter().any(|l| l.is_line))
    })
    .unwrap_or(false)
}

/// Whether the stdin interface has someone who waits for its `'close'`.
pub(super) fn stdin_close_awaited() -> bool {
    with_interface(STDIN_READLINE_HANDLE, |state| {
        // The end of stdin also ends a line that `write()` began, which a paused
        // interface does not wait for.
        let begun = !state.pending.is_empty() && state.paused != Some(true);
        let awaited = |l: &Listener| l.event == "close" || l.is_line && begun;
        !state.closed && state.listeners.iter().any(awaited)
    })
    .unwrap_or(false)
}

/// node's `kOnLine`: a line answers the question that waits, if it can
/// (`answers`), or else goes to the `'line'` listeners and the async iterator.
/// Returns how many callbacks ran. A closed interface gets the lines that its
/// `close()` left of a chunk.
#[inline(always)]
pub(super) fn deliver_line(handle: i64, line: String, answers: bool) -> i32 {
    // Allocated in front of the callback, which then needs no root.
    let text = callback_arg(&line);
    let sole = with_interface_mut(handle, |state| {
        if answers && state.question.is_some() {
            let question = take_question(state)?;
            return Some((question, perry_runtime::closure::plain_call_receiver()));
        }
        match state.listeners.as_slice() {
            [line] | [line, Listener { is_line: false, .. }]
                if line.is_line && !line.once && !state.async_iter_active =>
            {
                Some((line.callback, receiver(handle)))
            }
            _ => None,
        }
    });
    if let Some(Some((callback, this))) = sole {
        js_closure_call1(callback as *const ClosureHeader, this, text);
        return 1;
    }
    deliver_to_listeners(handle, line)
}

fn deliver_to_listeners(handle: i64, line: String) -> i32 {
    let iterates = with_interface(handle, |state| state.async_iter_active && !state.ended);
    let mut called = emit(handle, "line", Some(&line));
    let observed = with_interface(handle, |state| state.observed).unwrap_or(true);
    // The iterator is one of the listeners: it hears the line that closes the
    // interface too.
    if iterates == Some(true) {
        deliver_async_iter_line(handle, line);
        called += 1;
    } else if !observed && handle != STDIN_READLINE_HANDLE {
        with_interface_mut(handle, |state| state.buffered_lines.push_back(line));
    }
    called
}

/// The callback of the question that waits, which gives the prompt back.
fn take_question(state: &mut ReadlineInterfaceState) -> Option<i64> {
    let question = state.question.take()?;
    state.prompt = question.old_prompt;
    Some(question.callback)
}

pub(super) fn deliver_lines(handle: i64, lines: Vec<String>, answers: bool) {
    let only_iterates = with_interface(handle, |state| {
        state.async_iter_active
            && !state.ended
            && state.question.is_none()
            && !state.closed
            && !state.listeners.iter().any(|l| l.is_line)
    });
    if only_iterates == Some(true) {
        // Nothing of the program runs until the last one is delivered.
        for line in lines {
            deliver_async_iter_line(handle, line);
        }
        return;
    }
    let scope = RuntimeHandleScope::new();
    let _interface = scope.root_nanbox_f64(handle_value(handle));
    let outer = with_interface_mut(handle, |state| {
        std::mem::replace(&mut state.delivering, true)
    });
    for line in lines {
        deliver_line(handle, line, answers);
    }
    // A listener can deliver too, with `write()`.
    if outer == Some(false) {
        let release = with_interface_mut(handle, |state| {
            state.delivering = false;
            state.release_due
        });
        if release == Some(true) {
            release_interface(handle);
        }
    }
}

/// Pauses the input and says so, unless the interface is paused already.
fn pause(handle: i64) -> i32 {
    let change = with_interface_mut(handle, |state| {
        let was = state.paused.replace(true) == Some(true);
        (!was).then_some((state.uses_custom_stream, state.input))
    });
    let Some((uses_custom_stream, input)) = change.flatten() else {
        return 0;
    };
    if !uses_custom_stream {
        // The pump holds the lines of a paused stdin back.
        STDIN_PAUSED.store(true, Ordering::Release);
    } else if perry_runtime::readline_helpers::has_method(input, "pause") {
        call_input_method(input, "pause");
    }
    emit(handle, "pause", None)
}

fn resume(handle: i64) {
    let change = with_interface_mut(handle, |state| {
        let was = state.paused == Some(true);
        if was {
            state.paused = Some(false);
        }
        was.then_some((state.uses_custom_stream, state.input))
    });
    let Some((uses_custom_stream, input)) = change.flatten() else {
        return;
    };
    if uses_custom_stream {
        call_input_method(input, "resume");
    } else if !STDIN_DESTROYED.load(Ordering::Acquire) {
        STDIN_PAUSED.store(false, Ordering::Release);
        try_register_pump();
        ensure_reader_started();
    }
    emit(handle, "resume", None);
}

/// node's `close()`. Returns how many callbacks ran.
pub(super) fn close_interface(handle: i64) -> i32 {
    if is_closed(handle) {
        return 0;
    }
    let paused = pause(handle);
    // A `'pause'` listener can close the interface itself.
    let open = with_interface_mut(handle, |state| !std::mem::replace(&mut state.closed, true));
    if open != Some(true) {
        return paused;
    }
    // A waiting `next()` that is resolved is work for the loop too.
    let ended = i32::from(end_async_iter(handle));
    let closed = emit(handle, "close", None);
    // An input can end before the program had a chance to listen: the state of
    // a stream interface stays for `on()`, which replays its lines and close.
    if handle != STDIN_READLINE_HANDLE {
        if closed > 0 {
            release_interface(handle);
        }
        crate::common::handle::release_to_js(handle);
    }
    paused + ended + closed
}

/// The interface of `process.stdin` exists from its first use on.
fn ensure_stdin_interface(handle: i64) {
    if handle == STDIN_READLINE_HANDLE && with_interface(handle, |_| ()).is_none() {
        let none = undefined();
        allocate_interface(ReadlineInterfaceState::new(
            none,
            none,
            "> ".to_string(),
            false,
            false,
        ));
    }
}

/// `rl.question(query[, options], callback)`.
#[unsafe(no_mangle)]
pub extern "C" fn js_readline_question(
    handle: i64,
    query: *const StringHeader,
    options: f64,
    callback: f64,
) -> f64 {
    ensure_gc_scanner_registered();
    ensure_stdin_interface(handle);
    let query = string_header_to_string(query);
    let (options, callback) = if is_callable(options) {
        (undefined(), options)
    } else {
        (options, callback)
    };
    let scope = RuntimeHandleScope::new();
    let callback = scope.root_nanbox_f64(callback);
    let signal = object_field(options, b"signal").map(|signal| scope.root_nanbox_f64(signal));
    let aborted = |signal: &perry_runtime::gc::RuntimeHandle<'_>| {
        object_field(signal.get_nanbox_f64(), b"aborted").is_some_and(is_true_value)
    };
    if signal.as_ref().is_some_and(aborted) || !is_callable(callback.get_nanbox_f64()) {
        return undefined();
    }
    throw_if_closed(handle);
    let callback = raw_ptr_from_value(callback.get_nanbox_f64()).unwrap_or_default();
    let id = with_interface_mut(handle, |state| {
        state.observed = true;
        // One question waits at a time: another only shows the first again.
        if let Some(waiting) = &state.question {
            return waiting.id;
        }
        state.questions_asked += 1;
        let old_prompt = std::mem::replace(&mut state.prompt, query);
        state.question = Some(Question {
            callback,
            id: state.questions_asked,
            old_prompt,
        });
        state.questions_asked
    });
    if handle == STDIN_READLINE_HANDLE {
        try_register_pump();
        ensure_reader_started();
    }
    if let Some(signal) = signal {
        cancel_question_on_abort(handle, id.unwrap_or_default(), signal.get_nanbox_f64());
    }
    js_readline_prompt(handle)
}

fn cancel_question_on_abort(handle: i64, id: u64, signal: f64) {
    let scope = RuntimeHandleScope::new();
    let signal = scope.root_nanbox_f64(signal);
    let cancel = perry_runtime::fn_info!(question_aborted, 0; with_declared(0));
    let cancel = js_closure_alloc(cancel, 2);
    js_closure_set_capture_f64(cancel, 0, handle_value(handle));
    js_closure_set_capture_f64(cancel, 1, id as f64);
    let cancel = f64::from_bits(JSValue::pointer(cancel as *const u8).bits());
    let cancel = scope.root_nanbox_f64(cancel);
    let args = [boxed_str(b"abort"), cancel.get_nanbox_f64()];
    let name = "addEventListener";
    // SAFETY: the name and `args` outlive the call.
    unsafe {
        perry_runtime::object::js_native_call_method(
            signal.get_nanbox_f64(),
            name.as_ptr().cast(),
            name.len(),
            args.as_ptr(),
            args.len(),
        );
    }
}

extern "C" fn question_aborted(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
) -> f64 {
    let handle = captured_handle(closure);
    let id = js_closure_get_capture_f64(closure, 1) as u64;
    let output = with_interface_mut(handle, |state| {
        let question = state.question.take_if(|question| question.id == id)?;
        state.prompt = question.old_prompt;
        Some(state.output)
    });
    if let Some(output) = output.flatten() {
        call_write_value(output, "\r\n");
    }
    undefined()
}

fn add_listener(handle: i64, event: *const StringHeader, callback: i64, once: bool, first: bool) {
    ensure_gc_scanner_registered();
    if event.is_null() {
        return;
    }
    ensure_stdin_interface(handle);
    let event = match string_header_to_string(event).as_str() {
        "line" => Cow::Borrowed("line"),
        "close" => Cow::Borrowed("close"),
        other => Cow::Owned(other.to_owned()),
    };
    let is_line = event == "line";
    let replay_close = event == "close";
    let added = with_interface_mut(handle, |state| {
        // In front of its own event only: `eventNames()` keeps their order.
        let same = first.then(|| state.listeners.iter().position(|l| l.event == event));
        let at = same.flatten().unwrap_or(state.listeners.len());
        let listener = Listener {
            event,
            is_line,
            callback,
            once,
        };
        state.listeners.insert(at, listener);
        state.observed |= is_line;
        (state.uses_custom_stream, state.closed)
    });
    let Some((uses_custom_stream, closed)) = added else {
        return;
    };
    if !uses_custom_stream {
        if is_line {
            try_register_pump();
            ensure_reader_started();
        }
        return;
    }
    if is_line {
        while let Some(line) =
            with_interface_mut(handle, |state| state.buffered_lines.pop_front()).flatten()
        {
            emit(handle, "line", Some(&line));
        }
    }
    if replay_close && closed {
        emit(handle, "close", None);
        release_interface(handle);
    }
}

/// `rl.on(event, callback)`.
#[unsafe(no_mangle)]
pub extern "C" fn js_readline_on(handle: i64, event: *const StringHeader, callback: i64) -> i64 {
    add_listener(handle, event, callback, false, false);
    handle
}

/// `rl.once(event, callback)`.
#[unsafe(no_mangle)]
pub extern "C" fn js_readline_once(handle: i64, event: *const StringHeader, callback: i64) -> i64 {
    add_listener(handle, event, callback, true, false);
    handle
}

/// `rl.prependListener(event, callback)`.
#[unsafe(no_mangle)]
pub extern "C" fn js_readline_prepend(
    handle: i64,
    event: *const StringHeader,
    callback: i64,
) -> i64 {
    add_listener(handle, event, callback, false, true);
    handle
}

/// `rl.prependOnceListener(event, callback)`.
#[unsafe(no_mangle)]
pub extern "C" fn js_readline_prepend_once(
    handle: i64,
    event: *const StringHeader,
    callback: i64,
) -> i64 {
    add_listener(handle, event, callback, true, true);
    handle
}

/// `rl.off(event, callback)`.
#[unsafe(no_mangle)]
pub extern "C" fn js_readline_off(handle: i64, event: *const StringHeader, callback: i64) -> i64 {
    let event = string_header_to_string(event);
    remove_listener(handle, &event, emitter::unwrapped(callback), false);
    handle
}

/// `rl.removeAllListeners([event])`.
#[unsafe(no_mangle)]
pub extern "C" fn js_readline_remove_all_listeners(handle: i64, event: f64) -> i64 {
    let all = JSValue::from_bits(event.to_bits()).is_undefined();
    let event = value_to_string(event);
    with_interface_mut(handle, |state| {
        state.listeners.retain(|l| !all && l.event != event);
    });
    handle
}

/// `rl.listenerCount(event)`.
#[unsafe(no_mangle)]
pub extern "C" fn js_readline_listener_count(handle: i64, event: *const StringHeader) -> f64 {
    let event = string_header_to_string(event);
    let count = |state: &ReadlineInterfaceState| {
        state
            .listeners
            .iter()
            .filter(|l| l.event == event.as_str())
            .count()
    };
    with_interface(handle, count).unwrap_or(0) as f64
}

/// `rl.close()`.
#[unsafe(no_mangle)]
pub extern "C" fn js_readline_close(handle: i64) -> f64 {
    if handle == STDIN_READLINE_HANDLE && !is_closed(handle) {
        // Not the end of stdin: the program can resume it after the interface.
        STDIN_PAUSED.store(true, Ordering::Release);
    }
    close_interface(handle);
    undefined()
}

/// `rl.pause()`.
#[unsafe(no_mangle)]
pub extern "C" fn js_readline_pause(handle: i64) -> i64 {
    throw_if_closed(handle);
    pause(handle);
    handle
}

/// `rl.resume()`.
#[unsafe(no_mangle)]
pub extern "C" fn js_readline_resume(handle: i64) -> i64 {
    throw_if_closed(handle);
    resume(handle);
    handle
}

/// `rl.prompt()`.
#[unsafe(no_mangle)]
pub extern "C" fn js_readline_prompt(handle: i64) -> f64 {
    throw_if_closed(handle);
    resume(handle);
    // Written outside the borrow: the output can be code of the program.
    let out = with_interface_mut(handle, |state| {
        state.cursor_cols = state.prompt.chars().count() as i32;
        (state.output, state.prompt.clone())
    });
    if let Some((output, prompt)) = out {
        call_write_value(output, &prompt);
    }
    undefined()
}

/// `rl.write(data)`: input as if it was typed, which a terminal shows.
#[unsafe(no_mangle)]
pub extern "C" fn js_readline_write(handle: i64, chunk: f64) -> f64 {
    throw_if_closed(handle);
    let scope = RuntimeHandleScope::new();
    let chunk = scope.root_nanbox_f64(chunk);
    resume(handle);
    let value = JSValue::from_bits(chunk.get_nanbox_u64());
    if value.is_undefined() || value.is_null() {
        return undefined();
    }
    if !with_interface(handle, |state| state.terminal).unwrap_or(false) {
        append_custom_input(handle, chunk.get_nanbox_f64());
        return undefined();
    }
    // The echo can run the write() of a stream of the program, before the lines.
    let text = value_to_string(chunk.get_nanbox_f64());
    let output = with_interface_mut(handle, |state| {
        state.cursor_cols = state.cursor_cols.max(text.chars().count() as i32);
        state.output
    });
    if let Some(output) = output {
        call_write_value(output, &text);
    }
    append_custom_input(handle, chunk.get_nanbox_f64());
    undefined()
}
