//! Codec witnesses through the real runtime Transform, rather than a mock runner.
use super::*;
use std::cell::RefCell;

thread_local! {
    static OUTPUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static EVENTS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    static RELEASE: RefCell<Option<(usize, usize)>> = const { RefCell::new(None) };
    static RELEASED_BUFFERS: RefCell<Option<(usize, usize)>> = const { RefCell::new(None) };
    static BOMB: std::cell::Cell<(usize, bool, usize)> = const { std::cell::Cell::new((0, true, 0)) };
    static BOMB_CRC: RefCell<flate2::Crc> = RefCell::new(flate2::Crc::new());
    static BOMB_BOUNDS: std::cell::Cell<(usize, usize)> = const { std::cell::Cell::new((0, 0)) };
    static ONE_SHOTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static ONE_SHOT_ERRORS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

extern "C" fn one_shot(_: *const RawClosureHeader, _: JsThis, err: f64, output: f64) -> f64 {
    let result = bytes::no_gc(|scope| {
        bytes::borrow(JsValue::from_bits(output.to_bits()), scope).map(|v| v.to_vec())
    });
    let valid = err.to_bits() == JsValue::NULL.bits()
        && result
            .as_ref()
            .is_some_and(|v| crate::gunzip_bytes(v).is_ok_and(|v| v == b"traced one-shot input"));
    if !valid {
        ONE_SHOT_ERRORS.with(|errors| {
            if errors.borrow().len() < 10 {
                errors.borrow_mut().push(format!(
                    "err={:x} output={:x} bytes={:?}",
                    err.to_bits(),
                    output.to_bits(),
                    result.as_ref().map(Vec::len)
                ));
            }
        });
    }
    ONE_SHOTS.with(|n| n.set(n.get() + 1));
    undefined()
}

#[test]
fn ten_thousand_one_shots_keep_captures_through_a_collection_before_run() {
    let _agent = super::OwnAgent::enter();
    let _barriers = CompiledBarriers::new();
    let copies_before = perry_runtime::gc::copying_minor_cycles();
    clear();
    ONE_SHOTS.with(|n| n.set(0));
    ONE_SHOT_ERRORS.with(|v| v.borrow_mut().clear());
    for index in 0..10000 {
        let roots = TransientRootScope::enter();
        // Exercise both nursery and tracked-large closure storage. A large
        // closure is swept by this full collection even when the current
        // nursery block has not yet reached its copying threshold.
        let captures = if index == 0 {
            vec![undefined(); 2048]
        } else {
            Vec::new()
        };
        let callback = roots.root_nanbox(closure(
            perry_ffi::js_function_info!(one_shot, 2),
            &captures,
        ));
        let input = roots.root_nanbox(value_bytes(b"traced one-shot input"));
        unsafe { queue_one_shot_callback(input.get(), undefined(), callback.get(), Codec::Gzip) };
    }
    assert_eq!(ONE_SHOTS.with(std::cell::Cell::get), 0);
    eprintln!("10k: queued, collecting");
    let mut before = 0;
    perry_runtime::gc::js_gc_stats(&mut before, std::ptr::null_mut(), std::ptr::null_mut());
    perry_runtime::gc::js_gc_collect();
    let mut after = 0;
    perry_runtime::gc::js_gc_stats(&mut after, std::ptr::null_mut(), std::ptr::null_mut());
    assert!(after > before, "the forced collection actually ran");
    // Reuse dead closure-sized storage before dispatch: a raw native
    // callback address must not appear valid merely because reclaimed bytes
    // have not yet been overwritten.
    for _ in 0..20000 {
        let _ = value_bytes(&[0; 64]);
    }
    eprintln!("10k: collected, pumping");
    pump();
    eprintln!("10k: pumped");
    assert!(
        ONE_SHOT_ERRORS.with(|v| v.borrow().is_empty()),
        "{:?}",
        ONE_SHOT_ERRORS.with(|v| v.borrow().clone())
    );
    assert_eq!(ONE_SHOTS.with(std::cell::Cell::get), 10000);
    assert!(
        perry_runtime::gc::copying_minor_cycles() > copies_before,
        "queued captures must also survive copying collections",
    );
}
// These witnesses are intentionally UNRUN locally; the hosted runner owns Rust execution.
extern "C" fn settled_one_shot(
    c: *const RawClosureHeader,
    this: JsThis,
    err: f64,
    output: f64,
) -> f64 {
    let roots = TransientRootScope::enter();
    let engine = roots.root_nanbox(this.as_f64());
    let output = roots.root_nanbox(output);
    let reenter = unsafe { perry_ffi::closure_capture_f64(c, 0) } != 0.0;
    assert_eq!(err.to_bits(), JsValue::NULL.bits());
    assert!(np::has_attached(engine.get(), &CODEC_VTABLE));
    assert!(
        unsafe { payload(engine.get()) }.is_none(),
        "codec already released"
    );
    assert_eq!(native_bytes(engine.get()), 0);
    assert_eq!(
        field(engine.get(), "_handle").to_bits(),
        JsValue::NULL.bits()
    );
    assert_eq!(field(engine.get(), "bytesWritten"), 21.0);
    assert_eq!(field(engine.get(), "_level"), 6.0);
    for name in ["on", "emit", "removeListener"] {
        assert_ne!(unsafe { js_zlib_is_callback(field(engine.get(), name)) }, 0);
    }
    // Engine identity, result and captures remain usable after a callback GC.
    perry_runtime::gc::js_gc_collect();
    let result = bytes::no_gc(|scope| {
        bytes::borrow(JsValue::from_bits(output.get().to_bits()), scope)
            .unwrap()
            .to_vec()
    });
    assert_eq!(
        crate::gunzip_bytes(&result).unwrap(),
        b"traced one-shot input"
    );
    ONE_SHOTS.with(|n| n.set(n.get() + 1));
    if reenter {
        let input = roots.root_nanbox(value_bytes(b"traced one-shot input"));
        let cb = roots.root_nanbox(closure(
            perry_ffi::js_function_info!(settled_one_shot, 2),
            &[0.0],
        ));
        unsafe { queue_one_shot_callback(input.get(), undefined(), cb.get(), Codec::Gzip) };
    }
    undefined()
}

#[test]
fn one_shot_reentrant_receivers_release_one_working_codec_each() {
    let _agent = super::OwnAgent::enter();
    clear();
    ONE_SHOTS.with(|n| n.set(0));
    let before = driver::PAYLOAD_COUNTS.with(std::cell::Cell::get);
    let roots = TransientRootScope::enter();
    let cb = roots.root_nanbox(closure(
        perry_ffi::js_function_info!(settled_one_shot, 2),
        &[1.0],
    ));
    let input = roots.root_nanbox(value_bytes(b"traced one-shot input"));
    unsafe { queue_one_shot_callback(input.get(), undefined(), cb.get(), Codec::Gzip) };
    assert_eq!(driver::PAYLOAD_COUNTS.with(std::cell::Cell::get), before);
    perry_runtime::timer::js_event_loop_check_phase(); // WRITE, not FINAL
    assert_eq!(ONE_SHOTS.with(std::cell::Cell::get), 0);
    assert_eq!(
        driver::PAYLOAD_COUNTS.with(std::cell::Cell::get),
        (before.0 + 1, before.1)
    );
    perry_runtime::gc::js_gc_collect(); // engine lives only through the queued owner
    pump();
    assert_eq!(ONE_SHOTS.with(std::cell::Cell::get), 2);
    assert_eq!(
        driver::PAYLOAD_COUNTS.with(std::cell::Cell::get),
        (before.0 + 2, before.1 + 2)
    );
}

extern "C" fn throwing_settled_one_shot(
    c: *const RawClosureHeader,
    this: JsThis,
    err: f64,
    output: f64,
) -> f64 {
    settled_one_shot(c, this, err, output);
    perry_runtime::exception::throw_program_value(73.0)
}
extern "C" fn caught_one_shot(_: *const RawClosureHeader, _: JsThis, err: f64) -> f64 {
    assert_eq!(err, 73.0);
    EVENTS.with(|v| v.borrow_mut().push("caught".into()));
    undefined()
}
#[test]
fn throwing_one_shot_callback_observes_an_already_released_engine() {
    let _agent = super::OwnAgent::enter();
    clear();
    let before = driver::PAYLOAD_COUNTS.with(std::cell::Cell::get);
    let roots = TransientRootScope::enter();
    let event = roots.root_nanbox(string("uncaughtException"));
    let listener = roots.root_nanbox(closure(
        perry_ffi::js_function_info!(caught_one_shot, 1),
        &[],
    ));
    perry_runtime::os::js_process_on(
        event.get().to_bits() as i64,
        listener.get().to_bits() as i64,
    );
    let cb = roots.root_nanbox(closure(
        perry_ffi::js_function_info!(throwing_settled_one_shot, 2),
        &[0.0],
    ));
    let input = roots.root_nanbox(value_bytes(b"traced one-shot input"));
    unsafe { queue_one_shot_callback(input.get(), undefined(), cb.get(), Codec::Gzip) };
    pump();
    perry_runtime::os::js_process_remove_listener(
        event.get().to_bits() as i64,
        listener.get().to_bits() as i64,
    );
    assert_eq!(EVENTS.with(|v| v.borrow().clone()), ["caught"]);
    assert_eq!(
        driver::PAYLOAD_COUNTS.with(std::cell::Cell::get),
        (before.0 + 1, before.1 + 1)
    );
}

extern "C" fn failed_one_shot(
    c: *const RawClosureHeader,
    this: JsThis,
    err: f64,
    output: f64,
) -> f64 {
    let roots = TransientRootScope::enter();
    let engine = roots.root_nanbox(this.as_f64());
    let err = roots.root_nanbox(err);
    let expected = roots.root_nanbox(unsafe { perry_ffi::closure_capture_f64(c, 0) });
    assert_eq!(output.to_bits(), UNDEFINED);
    assert!(np::has_attached(engine.get(), &CODEC_VTABLE));
    assert!(unsafe { payload(engine.get()) }.is_none());
    assert_eq!(native_bytes(engine.get()), 0);
    assert_eq!(
        field(engine.get(), "_handle").to_bits(),
        JsValue::NULL.bits()
    );
    let code = roots.root_nanbox(field(err.get(), "code"));
    assert_eq!(
        unsafe { read_input_from_bits(code.get().to_bits() as i64) },
        unsafe { read_input_from_bits(expected.get().to_bits() as i64) },
    );
    EVENTS.with(|v| v.borrow_mut().push("failed".into()));
    undefined()
}
#[test]
fn one_shot_short_gzip_errors_release_the_real_decoder_before_callback() {
    let _agent = super::OwnAgent::enter();
    clear();
    let before = driver::PAYLOAD_COUNTS.with(std::cell::Cell::get);
    for (input, code) in [
        (&[0][..], "Z_BUF_ERROR"),
        (&[0, 0][..], "Z_DATA_ERROR"),
        (&[31, 0][..], "Z_DATA_ERROR"),
        (&[31, 139, 0][..], "Z_BUF_ERROR"),
        (&[31][..], "Z_BUF_ERROR"),
        (&[31, 139][..], "Z_BUF_ERROR"),
        (&[31, 139, 8][..], "Z_BUF_ERROR"),
        (&[31, 139, 8, 0, 0, 0, 0, 0, 0, 3][..], "Z_BUF_ERROR"),
    ] {
        let roots = TransientRootScope::enter();
        let input = roots.root_nanbox(value_bytes(input));
        let code = roots.root_nanbox(string(code));
        let cb = roots.root_nanbox(closure(
            perry_ffi::js_function_info!(failed_one_shot, 2),
            &[code.get()],
        ));
        unsafe { queue_one_shot_callback(input.get(), undefined(), cb.get(), Codec::Gunzip) };
    }
    pump();
    assert_eq!(EVENTS.with(|v| v.borrow().len()), 8);
    assert_eq!(
        driver::PAYLOAD_COUNTS.with(std::cell::Cell::get),
        (before.0 + 8, before.1 + 8)
    );
}

extern "C" fn counted_level(_: *const RawClosureHeader, _: JsThis) -> f64 {
    // Validation reads level synchronously once, and the job once more. It
    // must not be repeated by the real engine's constructor.
    EVENTS.with(|v| v.borrow_mut().push("level".into()));
    6.0
}
#[test]
fn one_shot_does_not_reread_original_getters() {
    let _agent = super::OwnAgent::enter();
    clear();
    let roots = TransientRootScope::enter();
    let input = roots.root_nanbox(value_bytes(b"traced one-shot input"));
    let opts = roots.root_nanbox(f64::from_bits(
        perry_ffi::alloc_null_proto_object(&[]).bits(),
    ));
    let getter = roots.root_nanbox(closure(perry_ffi::js_function_info!(counted_level, 0), &[]));
    let key = roots.root_nanbox(string("level"));
    perry_runtime::object::js_object_define_accessor(
        opts.get(),
        key.get(),
        getter.get(),
        undefined(),
    );
    let cb = roots.root_nanbox(closure(
        perry_ffi::js_function_info!(settled_one_shot, 2),
        &[0.0],
    ));
    unsafe { queue_one_shot_callback(input.get(), opts.get(), cb.get(), Codec::Gzip) };
    assert_eq!(EVENTS.with(|v| v.borrow().len()), 1);
    pump();
    assert_eq!(EVENTS.with(|v| v.borrow().clone()), ["level", "level"]);
}

extern "C" fn throwing_level(_: *const RawClosureHeader, _: JsThis) -> f64 {
    let reads = EVENTS.with(|v| {
        v.borrow_mut().push("level".into());
        v.borrow().len()
    });
    if reads > 1 {
        perry_ffi::throw_program_value(73.0);
    }
    6.0
}
#[test]
fn one_shot_frees_its_input_when_the_deferred_level_throws() {
    let _agent = super::OwnAgent::enter();
    clear();
    let roots = TransientRootScope::enter();
    let input = roots.root_nanbox(value_bytes(b"traced one-shot input"));
    let pinned = || unsafe {
        let owner = JsValue::from_bits(input.get().to_bits()).as_pointer::<u8>();
        let header = owner
            .sub(perry_runtime::gc::GC_HEADER_SIZE)
            .cast::<perry_runtime::gc::GcHeader>();
        (*header).gc_flags & perry_runtime::gc::GC_FLAG_PINNED != 0
    };
    let before = pinned();
    let opts = roots.root_nanbox(f64::from_bits(
        perry_ffi::alloc_null_proto_object(&[]).bits(),
    ));
    let getter = roots.root_nanbox(closure(
        perry_ffi::js_function_info!(throwing_level, 0),
        &[],
    ));
    let key = roots.root_nanbox(string("level"));
    perry_runtime::object::js_object_define_accessor(
        opts.get(),
        key.get(),
        getter.get(),
        undefined(),
    );
    let event = roots.root_nanbox(string("uncaughtException"));
    let listener = roots.root_nanbox(closure(
        perry_ffi::js_function_info!(caught_one_shot, 1),
        &[],
    ));
    perry_runtime::os::js_process_on(
        event.get().to_bits() as i64,
        listener.get().to_bits() as i64,
    );
    let cb = roots.root_nanbox(closure(
        perry_ffi::js_function_info!(settled_one_shot, 2),
        &[0.0],
    ));
    unsafe { queue_one_shot_callback(input.get(), opts.get(), cb.get(), Codec::Gzip) };
    assert!(!before && pinned(), "the input is held from the call on");
    pump();
    perry_runtime::os::js_process_remove_listener(
        event.get().to_bits() as i64,
        listener.get().to_bits() as i64,
    );
    assert_eq!(
        EVENTS.with(|v| v.borrow().clone()),
        ["level", "level", "caught"]
    );
    assert!(!pinned());
}

unsafe extern "C" {
    fn js_nm_install_zlib();
}
fn clear() {
    perry_runtime::gc::gc_init();
    unsafe { js_nm_install_zlib() };
    OUTPUT.with(|v| v.borrow_mut().clear());
    EVENTS.with(|v| v.borrow_mut().clear());
    RELEASE.with(|v| *v.borrow_mut() = None);
    RELEASED_BUFFERS.with(|v| *v.borrow_mut() = None);
}
fn undefined() -> f64 {
    f64::from_bits(UNDEFINED)
}
fn string(s: &str) -> f64 {
    f64::from_bits(JsValue::from_string_ptr(alloc_string(s).as_raw()).bits())
}
fn closure(info: &'static perry_ffi::JsFunctionInfo, captures: &[f64]) -> f64 {
    let roots = TransientRootScope::enter();
    let values: Vec<_> = captures.iter().map(|v| roots.root_nanbox(*v)).collect();
    let result = perry_ffi::alloc_closure(info, values.len() as u32);
    for (i, v) in values.iter().enumerate() {
        unsafe { perry_ffi::set_closure_capture_f64(result, i as u32, v.get()) };
    }
    f64::from_bits(JsValue::from_object_ptr(result).bits())
}
fn pump() {
    for _ in 0..200000 {
        let micro = perry_runtime::promise::js_promise_run_microtasks();
        let immediate = perry_runtime::timer::js_event_loop_check_phase();
        if micro == 0 && immediate == 0 {
            return;
        }
    }
    panic!("runtime did not become idle");
}
fn native_bytes(owner: f64) -> usize {
    let ptr =
        JsValue::from_bits(owner.to_bits()).as_pointer::<perry_runtime::object::ObjectHeader>();
    unsafe {
        // The stream's payload slot -> its payload cell.
        let cell = perry_runtime::native_payload::payload_cell_of_object(ptr)
            .expect("a zlib stream has a payload cell");
        (*cell).external_bytes as usize
    }
}
extern "C" fn data(c: *const RawClosureHeader, _: JsThis, chunk: f64) -> f64 {
    let roots = TransientRootScope::enter();
    let owner = roots.root_nanbox(unsafe { perry_ffi::closure_capture_f64(c, 0) });
    let action = unsafe { perry_ffi::closure_capture_f64(c, 1) };
    let bytes = bytes::no_gc(|scope| {
        bytes::borrow(JsValue::from_bits(chunk.to_bits()), scope)
            .unwrap()
            .to_vec()
    });
    if action == 3.0 {
        let (count, valid, peak) = BOMB.with(std::cell::Cell::get);
        BOMB_CRC.with(|crc| crc.borrow_mut().update(&bytes));
        BOMB_BOUNDS.with(|bounds| {
            let (readable, native) = bounds.get();
            bounds.set((
                readable.max(field(owner.get(), "readableLength") as usize),
                native.max(native_bytes(owner.get())),
            ));
        });
        let current = if count % (128 * 1024) < bytes.len() {
            rss()
        } else {
            peak
        };
        BOMB.with(|stats| {
            stats.set((
                count + bytes.len(),
                valid && bytes.iter().all(|b| *b == 65),
                peak.max(current),
            ))
        });
        if count == 0 {
            unsafe { method(owner.get(), "pause", &[]) };
        }
    } else {
        OUTPUT.with(|v| v.borrow_mut().extend(bytes));
    }
    EVENTS.with(|v| v.borrow_mut().push("data".into()));
    if action == 1.0 {
        unsafe { method(owner.get(), "pause", &[]) };
    }
    if action == 2.0 {
        let before = native_bytes(owner.get());
        let buffers = ledger(owner.get());
        let held = buffers.bytes();
        unsafe { method(owner.get(), "destroy", &[]) };
        RELEASE.with(|v| *v.borrow_mut() = Some((before, native_bytes(owner.get()))));
        RELEASED_BUFFERS.with(|v| *v.borrow_mut() = Some((held, buffers.bytes())));
    }
    undefined()
}
extern "C" fn named(c: *const RawClosureHeader, _: JsThis) -> f64 {
    let name = unsafe { perry_ffi::closure_capture_f64(c, 0) };
    let name = unsafe { read_input_from_bits(name.to_bits() as i64) }.unwrap();
    EVENTS.with(|v| v.borrow_mut().push(String::from_utf8(name).unwrap()));
    undefined()
}
extern "C" fn errored(_: *const RawClosureHeader, _: JsThis, err: f64) -> f64 {
    assert!(!JsValue::from_bits(err.to_bits()).is_undefined());
    EVENTS.with(|v| v.borrow_mut().push("error".into()));
    undefined()
}
fn listen(owner: f64, action: f64) {
    let roots = TransientRootScope::enter();
    let owner = roots.root_nanbox(owner);
    let callback = roots.root_nanbox(closure(
        perry_ffi::js_function_info!(data, 1),
        &[owner.get(), action],
    ));
    let event = roots.root_nanbox(string("data"));
    unsafe { method(owner.get(), "on", &[event.get(), callback.get()]) };
    for event in ["finish", "end", "close"] {
        let event = roots.root_nanbox(string(event));
        let callback = roots.root_nanbox(closure(
            perry_ffi::js_function_info!(named, 0),
            &[event.get()],
        ));
        unsafe { method(owner.get(), "on", &[event.get(), callback.get()]) };
    }
    let event = roots.root_nanbox(string("error"));
    let callback = roots.root_nanbox(closure(perry_ffi::js_function_info!(errored, 1), &[]));
    unsafe { method(owner.get(), "on", &[event.get(), callback.get()]) };
}
fn factory(name: &str, opts: f64) -> f64 {
    unsafe { crate::js_ext_zlib_native_dispatch(name.as_ptr(), name.len(), &opts, 1) }
}
#[test]
fn a_fresh_factory_installs_its_inherited_methods_without_a_stream_import() {
    let _agent = super::OwnAgent::enter();
    if std::env::var("PERRY_TEST_ZLIB_FRESH_FACTORY").is_err() {
        let result = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "stream::runtime_tests::a_fresh_factory_installs_its_inherited_methods_without_a_stream_import", "--nocapture"])
            .env("PERRY_TEST_ZLIB_FRESH_FACTORY", "1")
            .output().unwrap();
        assert!(
            result.status.success(),
            "{}{}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr)
        );
        return;
    }
    // Do not call clear(): it installs the module and would hide the bug.
    perry_runtime::gc::gc_init();
    let roots = TransientRootScope::enter();
    let opts = roots.root_nanbox(options());
    let owner = roots.root_nanbox(factory("Gzip", opts.get()));
    for name in ["on", "end", "destroy", "pipe"] {
        assert!(
            unsafe { js_zlib_is_callback(field(owner.get(), name)) } != 0,
            "inherited {name}"
        );
    }
    listen(owner.get(), 0.0);
    let input = roots.root_nanbox(value_bytes(b"fresh binding factory"));
    unsafe { method(owner.get(), "end", &[input.get()]) };
    pump();
    let output = OUTPUT.with(|bytes| bytes.borrow().clone());
    assert_eq!(
        crate::gunzip_bytes(&output).unwrap(),
        b"fresh binding factory"
    );
    assert_eq!(native_bytes(owner.get()), 0);
}
#[test]
fn constructor_fields_survive_collection_before_the_last_write_state() {
    let _agent = super::OwnAgent::enter();
    if std::env::var("PERRY_TEST_ZLIB_CONSTRUCTOR_GC").is_err() {
        let result = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "stream::runtime_tests::constructor_fields_survive_collection_before_the_last_write_state", "--nocapture"])
            .env("PERRY_TEST_ZLIB_CONSTRUCTOR_GC", "1")
            .output().unwrap();
        assert!(
            result.status.success(),
            "{}{}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr)
        );
        return;
    }
    clear();
    let roots = TransientRootScope::enter();
    let opts = roots.root_nanbox(options());
    for index in 0..1000 {
        let scope = TransientRootScope::enter();
        let owner = scope.root_nanbox(factory("ZstdDecompress", opts.get()));
        assert_eq!(field(owner.get(), "bytesWritten"), 0.0, "iteration {index}");
        assert!(native_bytes(owner.get()) > 0);
        unsafe { method(owner.get(), "destroy", &[]) };
        pump();
        assert_eq!(native_bytes(owner.get()), 0);
    }
}
// Node 26.5.1's own-key order, independently captured by the eleven-
// constructor oracle. Inherited methods never become instance properties.
fn own_names(owner: f64) -> Vec<String> {
    let roots = TransientRootScope::enter();
    let names = perry_runtime::object::js_object_keys_value(owner);
    let names = roots.root_nanbox(f64::from_bits(JsValue::from_object_ptr(names).bits()));
    let ptr = || {
        JsValue::from_bits(names.get().to_bits()).as_pointer::<perry_runtime::array::ArrayHeader>()
    };
    let count = perry_runtime::array::js_array_length(ptr());
    (0..count)
        .map(|i| {
            let name = perry_runtime::array::js_array_get_f64(ptr(), i);
            String::from_utf8(unsafe { read_input_from_bits(name.to_bits() as i64) }.unwrap())
                .unwrap()
        })
        .collect()
}
fn assert_node_own_names(owner: f64, codec: Codec) {
    let zstd = matches!(codec, Codec::ZstdCompress | Codec::ZstdDecompress);
    let mut expected = vec![
        "_events",
        "_readableState",
        "_writableState",
        "allowHalfOpen",
        "_maxListeners",
        "_eventsCount",
        "bytesWritten",
        "_handle",
        "_outBuffer",
        "_outOffset",
        "_chunkSize",
        "_defaultFlushFlag",
        "_finishFlushFlag",
        "_defaultFullFlushFlag",
        "_flushBoundIdx",
        "_info",
        "_maxOutputLength",
        "_rejectGarbageAfterEnd",
    ];
    if zstd {
        expected.push("_writeState");
    } else {
        expected.insert(0, "_writeState");
        if !matches!(codec, Codec::BrotliCompress | Codec::BrotliDecompress) {
            expected.extend(["_level", "_strategy", "_mode"]);
        }
    }
    assert_eq!(own_names(owner), expected, "Node constructor field order");
}
fn options() -> f64 {
    let roots = TransientRootScope::enter();
    let opts = roots.root_nanbox(f64::from_bits(perry_ffi::alloc_object().bits()));
    np::own(opts.get(), "chunkSize", 1024.0);
    np::own(opts.get(), "readableHighWaterMark", 2048.0);
    opts.get()
}
#[test]
fn eleven_codecs_are_deferred_runtime_transforms_and_release_on_completion() {
    let _agent = super::OwnAgent::enter();
    let input: Vec<_> = (0..100000).map(|i| (i % 251) as u8).collect();
    let roots = TransientRootScope::enter();
    let opts = roots.root_nanbox(options());
    for (name, codec) in [
        ("Gzip", Codec::Gzip),
        ("Gunzip", Codec::Gunzip),
        ("Deflate", Codec::Deflate),
        ("Inflate", Codec::Inflate),
        ("DeflateRaw", Codec::DeflateRaw),
        ("InflateRaw", Codec::InflateRaw),
        ("Unzip", Codec::Unzip),
        ("BrotliCompress", Codec::BrotliCompress),
        ("BrotliDecompress", Codec::BrotliDecompress),
        ("ZstdCompress", Codec::ZstdCompress),
        ("ZstdDecompress", Codec::ZstdDecompress),
    ] {
        clear();
        let data = match codec {
            Codec::Gunzip | Codec::Unzip => crate::gzip_bytes(&input).unwrap(),
            Codec::Inflate => crate::deflate_bytes(&input).unwrap(),
            Codec::InflateRaw => {
                crate::deflate_raw_bytes_with(&input, Compression::default()).unwrap()
            }
            Codec::BrotliDecompress => brotli_compress_bytes(&input),
            Codec::ZstdDecompress => zstd::stream::encode_all(input.as_slice(), 3).unwrap(),
            _ => input.clone(),
        };
        let owner = roots.root_nanbox(factory(name, opts.get()));
        assert_node_own_names(owner.get(), codec);
        listen(owner.get(), 0.0);
        let chunk = roots.root_nanbox(value_bytes(&data));
        unsafe { method(owner.get(), "end", &[chunk.get()]) };
        assert!(
            OUTPUT.with(|v| v.borrow().is_empty()),
            "data fired inside end: {name}"
        );
        pump();
        let output = OUTPUT.with(|v| v.borrow().clone());
        let output = match codec {
            Codec::Gzip => crate::gunzip_bytes(&output).unwrap(),
            Codec::Deflate => crate::inflate_bytes(&output).unwrap(),
            Codec::DeflateRaw => decode_bytes(&output, Codec::InflateRaw).unwrap(),
            Codec::BrotliCompress => brotli_decompress_bytes(&output).unwrap(),
            Codec::ZstdCompress => zstd::stream::decode_all(output.as_slice()).unwrap(),
            _ => output,
        };
        assert_eq!(output, input, "runtime codec {name}");
        let events = EVENTS.with(|v| v.borrow().clone());
        assert!(!events.contains(&"error".into()), "{name}: {events:?}");
        assert_eq!(
            events.iter().filter(|e| *e == "close").count(),
            1,
            "{name}: {events:?}"
        );
        assert_eq!(native_bytes(owner.get()), 0, "autoDestroy releases {name}");
        assert_eq!(
            field(owner.get(), "_handle").to_bits(),
            JsValue::NULL.bits()
        );
    }
}
#[test]
fn real_gunzip_bomb_parks_on_pause_and_keeps_the_input_traced() {
    let Some(_isolated) =
        isolated_rss_guard("real_gunzip_bomb_parks_on_pause_and_keeps_the_input_traced")
    else {
        return;
    };
    let _agent = super::OwnAgent::enter();
    clear();
    let _barriers = CompiledBarriers::new();
    let copies_before = perry_runtime::gc::copying_minor_cycles();
    let roots = TransientRootScope::enter();
    let opts = roots.root_nanbox(options());
    // Generated in a separate Node process. A 100 MB producer allocation
    // retained by the allocator would mask the decompressor's RSS growth.
    let compressed =
        include_bytes!("../../../../tests/fixtures/programs/fixtures/zlib-bomb-100mb.gz");
    let expected = 2229916188;
    let owner = roots.root_nanbox(factory("Gunzip", opts.get()));
    listen(owner.get(), 3.0);
    let chunk = roots.root_nanbox(value_bytes(compressed));
    BOMB_CRC.with(|crc| *crc.borrow_mut() = flate2::Crc::new());
    BOMB_BOUNDS.with(|bounds| bounds.set((0, 0)));
    let baseline = rss();
    BOMB.with(|stats| stats.set((0, true, baseline)));
    unsafe { method(owner.get(), "end", &[chunk.get()]) };
    pump();
    assert_eq!(BOMB.with(std::cell::Cell::get).0, 1024);
    assert!(field(owner.get(), "bytesWritten") < compressed.len() as f64);
    assert!(field(owner.get(), "readableLength") <= 3072.0);
    assert!(native_bytes(owner.get()) < 100000);
    std::thread::sleep(std::time::Duration::from_millis(50));
    assert_eq!(
        BOMB.with(std::cell::Cell::get).0,
        1024,
        "paused for fifty milliseconds"
    );
    // Collect while the unread compressed tail lives only in the stream.
    perry_runtime::gc::js_gc_collect();
    unsafe { method(owner.get(), "resume", &[]) };
    pump();
    let (count, valid, peak) = BOMB.with(std::cell::Cell::get);
    assert_eq!(count, 100_000_000);
    assert!(valid);
    assert_eq!(BOMB_CRC.with(|crc| crc.borrow().sum()), expected);
    let (readable_peak, native_peak) = BOMB_BOUNDS.with(std::cell::Cell::get);
    assert!(
        readable_peak <= 3072,
        "bounded readable queue: {readable_peak}"
    );
    assert!(
        native_peak < 100000,
        "bounded native workspace: {native_peak}"
    );
    // Cold runtime/collector pages are not a decompressor queue. Record the
    // clean-process RSS separately rather than an allocator-dependent bound;
    // the full-size TypeScript witness also measures a slow consumer's RSS.
    assert_eq!(native_bytes(owner.get()), 0);
    assert!(
        perry_runtime::gc::copying_minor_cycles() > copies_before,
        "copying minors actually ran"
    );
    eprintln!(
        "Z2 bytes={count} baseline_rss={baseline} peak_rss={peak} rss_delta={} readable_peak={readable_peak} native_peak={native_peak}",
        peak.saturating_sub(baseline)
    );
}
#[test]
fn codec_handle_close_releases_payload_without_destroying_transform() {
    let _agent = super::OwnAgent::enter();
    clear();
    let roots = TransientRootScope::enter();
    let before = driver::PAYLOAD_COUNTS.with(std::cell::Cell::get);
    let owner = roots.root_nanbox(factory("Gzip", undefined()));
    let handle = roots.root_nanbox(field(owner.get(), "_handle"));
    let buffers = ledger(owner.get());
    listen(owner.get(), 0.0);
    assert!(unsafe { js_zlib_is_callback(field(handle.get(), "close")) } != 0);
    assert!(unsafe { payload(owner.get()) }.is_some());
    assert!(native_bytes(owner.get()) > 0);
    assert!(buffers.bytes() > 0, "premise: codec buffers are live");
    assert_eq!(
        driver::PAYLOAD_COUNTS.with(std::cell::Cell::get),
        (before.0 + 1, before.1)
    );

    let gcs = collections();
    assert_eq!(
        unsafe { method(handle.get(), "close", &[]) }.to_bits(),
        UNDEFINED
    );
    assert_eq!(collections(), gcs, "release does not wait for collection");
    assert!(unsafe { payload(owner.get()) }.is_none());
    assert_eq!(native_bytes(owner.get()), 0);
    assert_eq!(buffers.bytes(), 0, "codec buffers released synchronously");
    assert_eq!(
        driver::PAYLOAD_COUNTS.with(std::cell::Cell::get),
        (before.0 + 1, before.1 + 1)
    );
    assert_eq!(
        field(owner.get(), "_handle").to_bits(),
        handle.get().to_bits()
    );
    unsafe { method(handle.get(), "close", &[]) };
    pump();
    for name in ["destroyed", "closed", "_closed"] {
        assert_eq!(field(owner.get(), name).to_bits(), JsValue::FALSE.bits());
    }
    assert!(EVENTS.with(|v| v.borrow().is_empty()));

    // The saved handle remains callable after the ordinary destroy clears it.
    unsafe { method(owner.get(), "destroy", &[]) };
    assert_eq!(
        field(owner.get(), "destroyed").to_bits(),
        JsValue::TRUE.bits()
    );
    assert_eq!(field(owner.get(), "closed").to_bits(), JsValue::TRUE.bits());
    assert_eq!(
        field(owner.get(), "_handle").to_bits(),
        JsValue::NULL.bits()
    );
    pump();
    unsafe {
        method(handle.get(), "close", &[]);
        method(owner.get(), "destroy", &[]);
    }
    pump();
    assert_eq!(EVENTS.with(|v| v.borrow().clone()), ["close"]);
    assert_eq!(native_bytes(owner.get()), 0);
    assert_eq!(
        driver::PAYLOAD_COUNTS.with(std::cell::Cell::get),
        (before.0 + 1, before.1 + 1)
    );
}

#[test]
fn brotli_destroy_inside_data_releases_before_gc_and_closes_once_later() {
    let _agent = super::OwnAgent::enter();
    clear();
    let roots = TransientRootScope::enter();
    let opts = roots.root_nanbox(options());
    let owner = roots.root_nanbox(factory("BrotliCompress", opts.get()));
    listen(owner.get(), 2.0);
    let chunk = roots.root_nanbox(value_bytes(&vec![65; 1_000_000]));
    unsafe { method(owner.get(), "end", &[chunk.get()]) };
    pump();
    let (before, after) = RELEASE.with(|v| v.borrow().unwrap());
    assert!(before > 1000000);
    assert_eq!(after, 0);
    // Destroyed from a data listener while the step runner is mid-record:
    // the brotli buffers are back inside destroy(), not after the runner.
    let (held, left) = RELEASED_BUFFERS.with(|v| v.borrow().unwrap());
    assert!(
        held > 1_000_000,
        "premise: brotli state in buffers ({held})"
    );
    assert_eq!(left, 0, "buffers freed inside destroy()");
    let events = EVENTS.with(|v| v.borrow().clone());
    assert_eq!(events.iter().filter(|e| *e == "data").count(), 1);
    assert_eq!(events.iter().filter(|e| *e == "close").count(), 1);
    assert_eq!(
        field(owner.get(), "_handle").to_bits(),
        JsValue::NULL.bits()
    );
}
#[test]
fn every_decoder_reports_corrupt_input_then_close() {
    let _agent = super::OwnAgent::enter();
    let roots = TransientRootScope::enter();
    let opts = roots.root_nanbox(options());
    for name in [
        "Gunzip",
        "Inflate",
        "InflateRaw",
        "Unzip",
        "BrotliDecompress",
        "ZstdDecompress",
    ] {
        clear();
        let owner = roots.root_nanbox(factory(name, opts.get()));
        listen(owner.get(), 0.0);
        let chunk = roots.root_nanbox(value_bytes(&[255; 100]));
        unsafe { method(owner.get(), "end", &[chunk.get()]) };
        pump();
        assert_eq!(
            EVENTS.with(|v| v.borrow().clone()),
            ["error", "close"],
            "{name}"
        );
        assert_eq!(native_bytes(owner.get()), 0);
    }
}

#[test]
fn codec_sabotages_turn_their_runtime_witnesses_red() {
    if std::env::var("PERRY_TEST_ZLIB_SABOTAGE").is_ok() {
        return;
    }
    for (fault, witness) in [
        (
            "error_as_eof",
            "every_decoder_reports_corrupt_input_then_close",
        ),
        (
            "own_codec_methods",
            "eleven_codecs_are_deferred_runtime_transforms_and_release_on_completion",
        ),
        (
            "skip_registry_bootstrap",
            "a_fresh_factory_installs_its_inherited_methods_without_a_stream_import",
        ),
        (
            "release_in_finalizer_only",
            "fifty_thousand_churn_per_codec_releases_native_bytes_and_has_flat_rss",
        ),
        (
            "raw_one_shot_callback",
            "ten_thousand_one_shots_keep_captures_through_a_collection_before_run",
        ),
        (
            "unbounded_output",
            "real_gunzip_bomb_parks_on_pause_and_keeps_the_input_traced",
        ),
        (
            "release_in_finalizer_only",
            "brotli_destroy_inside_data_releases_before_gc_and_closes_once_later",
        ),
        (
            "release_in_finalizer_only",
            "destroy_mid_stream_returns_payload_buffers_before_any_collection",
        ),
        (
            "keep_handle_field",
            "eleven_codecs_are_deferred_runtime_transforms_and_release_on_completion",
        ),
        (
            "corrupt_output",
            "eleven_codecs_are_deferred_runtime_transforms_and_release_on_completion",
        ),
    ] {
        let witness = format!("stream::runtime_tests::{witness}");
        let result = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                &witness,
                "--nocapture",
                "--include-ignored",
                "--test-threads=1",
            ])
            .env("PERRY_TEST_ZLIB_SABOTAGE", fault)
            .output()
            .unwrap();
        assert!(
            String::from_utf8_lossy(&result.stdout).contains("running 1 test"),
            "missing witness {witness}"
        );
        assert!(!result.status.success(), "{fault} must turn {witness} red");
        eprintln!("zlib sabotage {fault}: RED");
    }
}

// The fixture's JS executes entirely in runtime helpers, whose stores emit
// barriers. Announce the same contract as a generated program so the witness
// exercises copying minors rather than the nonmoving no-codegen fallback.
struct CompiledBarriers;
impl CompiledBarriers {
    fn new() -> Self {
        perry_runtime::gc::js_gc_write_barriers_emitted(1);
        Self
    }
}
impl Drop for CompiledBarriers {
    fn drop(&mut self) {
        perry_runtime::gc::js_gc_write_barriers_emitted(0);
    }
}

// RSS describes the entire process. Other libtest agents can retain gigabytes
// while this fixture samples, so a thread-local agent does not isolate it.
// Re-exec the exact test and require a completion marker as well as success.
struct IsolatedRssDone(String);
impl Drop for IsolatedRssDone {
    fn drop(&mut self) {
        println!("zlib RSS witness completed: {}", self.0);
    }
}

/// Run the RSS witness `test` (a test fn of this module) in a fresh process of
/// its own. `None` in the parent, after asserting that the child completed;
/// `Some` in the child, which runs the witness.
///
/// The child is started the way libtest's runner starts a per-test process
/// under the workspace's `panic-abort-tests`: `__RUST_TEST_INVOKE=<libtest
/// name>`, no arguments; it runs the test on its main thread (so the test's
/// thread name is not its test name) and exits 50 (libtest's `TR_OK`) when it
/// passes.
fn isolated_rss_guard(test: &str) -> Option<IsolatedRssDone> {
    const CHILD_ENV: &str = "PERRY_ZLIB_RSS_TEST_NAME";
    let module = module_path!()
        .split_once("::")
        .map_or("", |(_crate, module)| module);
    let name = format!("{module}::{test}");
    if std::env::var(CHILD_ENV).ok().as_deref() == Some(name.as_str()) {
        return Some(IsolatedRssDone(name));
    }
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .env("__RUST_TEST_INVOKE", &name)
        .env(CHILD_ENV, &name)
        .output()
        .expect("launch isolated zlib RSS witness");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let completed = format!("zlib RSS witness completed: {name}");
    assert!(
        output.status.code() == Some(50) && stdout.lines().any(|line| line.ends_with(&completed)),
        "isolated RSS witness {name} did not complete: {}\nstdout:\n{stdout}\nstderr:\n{stderr}",
        output.status,
    );
    eprint!("{stderr}");
    None
}

#[cfg(target_os = "macos")]
fn rss() -> usize {
    unsafe extern "C" {
        fn mach_task_self() -> u32;
        fn task_info(task: u32, flavor: u32, out: *mut u8, count: *mut u32) -> i32;
    }
    #[repr(C)]
    struct MachTaskBasicInfo {
        virtual_size: u64,
        resident_size: u64,
        resident_size_max: u64,
        user_time: [u32; 2],
        system_time: [u32; 2],
        policy: i32,
        suspend_count: i32,
    }
    const MACH_TASK_BASIC_INFO: u32 = 20;
    let mut info = std::mem::MaybeUninit::<MachTaskBasicInfo>::zeroed();
    let mut count = (std::mem::size_of::<MachTaskBasicInfo>() / 4) as u32;
    let ret = unsafe {
        task_info(
            mach_task_self(),
            MACH_TASK_BASIC_INFO,
            info.as_mut_ptr().cast(),
            &mut count,
        )
    };
    assert_eq!(ret, 0, "task_info(MACH_TASK_BASIC_INFO)");
    unsafe { info.assume_init() }.resident_size as usize
}
#[cfg(not(target_os = "macos"))]
fn rss() -> usize {
    std::fs::read_to_string("/proc/self/statm")
        .unwrap()
        .split_whitespace()
        .nth(1)
        .unwrap()
        .parse::<usize>()
        .unwrap()
        * 4096
}
#[test]
#[ignore = "full Z8: 50,000 completions per codec plus 50,000 immediate destroys"]
fn fifty_thousand_churn_per_codec_releases_native_bytes_and_has_flat_rss() {
    let Some(_isolated) =
        isolated_rss_guard("fifty_thousand_churn_per_codec_releases_native_bytes_and_has_flat_rss")
    else {
        return;
    };
    let _agent = super::OwnAgent::enter();
    clear();
    let _barriers = CompiledBarriers::new();
    let copies_before = perry_runtime::gc::copying_minor_cycles();
    driver::PAYLOAD_COUNTS.with(|n| n.set((0, 0)));
    let roots = TransientRootScope::enter();
    let opts = roots.root_nanbox(options());
    let input = vec![65; 1024];
    let gzip = crate::gzip_bytes(&input).unwrap();
    let deflate = crate::deflate_bytes(&input).unwrap();
    let raw = crate::deflate_raw_bytes_with(&input, Compression::default()).unwrap();
    let brotli = brotli_compress_bytes(&input);
    let zstd = zstd::stream::encode_all(input.as_slice(), 3).unwrap();
    let selected = std::env::var("PERRY_TEST_ZLIB_CHURN_CODEC").ok();
    let mut samples = Vec::new();
    for batch in 0..10 {
        for (name, input) in [
            ("Gzip", &input),
            ("Gunzip", &gzip),
            ("Deflate", &input),
            ("Inflate", &deflate),
            ("DeflateRaw", &input),
            ("InflateRaw", &raw),
            ("Unzip", &gzip),
            ("BrotliCompress", &input),
            ("BrotliDecompress", &brotli),
            ("ZstdCompress", &input),
            ("ZstdDecompress", &zstd),
        ] {
            if selected.as_ref().is_some_and(|filter| filter != name) {
                continue;
            }
            let started = std::time::Instant::now();
            for iteration in 0..5000 {
                let scope = TransientRootScope::enter();
                let owner = scope.root_nanbox(factory(name, opts.get()));
                assert_eq!(
                    field(owner.get(), "bytesWritten"),
                    0.0,
                    "constructor fields {name}, batch={batch} iteration={iteration}"
                );
                listen(owner.get(), 0.0);
                assert_eq!(
                    field(owner.get(), "bytesWritten"),
                    0.0,
                    "listener installation fields {name}, batch={batch} iteration={iteration}"
                );
                let chunk = scope.root_nanbox(value_bytes(input));
                unsafe {
                    method(owner.get(), "end", &[chunk.get()]);
                }
                pump();
                assert_eq!(native_bytes(owner.get()), 0, "completion released {name}");
                assert!(
                    !OUTPUT.with(|v| v.borrow().is_empty()),
                    "consumed {name}, batch={batch} iteration={iteration} bytesWritten={} events={:?}",
                    field(owner.get(), "bytesWritten"),
                    EVENTS.with(|v| v.borrow().clone())
                );
                OUTPUT.with(|v| v.borrow_mut().clear());
                EVENTS.with(|v| v.borrow_mut().clear());
            }
            perry_runtime::gc::js_gc_collect();
            eprintln!(
                "Z8 codec={name} batch={batch} elapsed={:?}",
                started.elapsed()
            );
        }
        for _ in 0..if selected
            .as_ref()
            .is_none_or(|filter| filter == "Gzip" || filter == "destroy")
        {
            5000
        } else {
            0
        } {
            let scope = TransientRootScope::enter();
            let owner = scope.root_nanbox(factory("Gzip", opts.get()));
            unsafe {
                method(owner.get(), "destroy", &[]);
            }
            assert_eq!(native_bytes(owner.get()), 0, "explicit destroy released");
            pump();
        }
        perry_runtime::gc::js_gc_collect();
        samples.push(rss());
        let (created, dropped) = driver::PAYLOAD_COUNTS.with(std::cell::Cell::get);
        assert_eq!(created, dropped, "all codec allocations released before GC");
        eprintln!(
            "Z8 batch={batch} created={created} dropped={dropped} rss={}",
            samples[batch]
        );
    }
    let warm = *samples[3..].iter().min().unwrap();
    let peak = *samples[3..].iter().max().unwrap();
    assert!(
        peak - warm < 4 << 20,
        "RSS plateau exceeded 4 MiB: {samples:?}"
    );
    assert!(
        perry_runtime::gc::copying_minor_cycles() > copies_before,
        "copying minors actually ran"
    );
    let expected = match selected.as_deref() {
        None => 600000,
        Some("Gzip") => 100000,
        _ => 50000,
    };
    assert_eq!(
        driver::PAYLOAD_COUNTS.with(std::cell::Cell::get),
        (expected, expected)
    );
}

fn collections() -> u64 {
    let mut count = 0;
    perry_runtime::gc::js_gc_stats(&mut count, std::ptr::null_mut(), std::ptr::null_mut());
    count
}
/// Compressible, not trivially so: brotli's and inflate's windows fill.
fn words(len: usize) -> Vec<u8> {
    let mut seed = 0x2545_f491_u32;
    let mut out = Vec::with_capacity(len);
    while out.len() < len {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        let word = (seed >> 16) % 4096;
        out.extend_from_slice(format!("w{word} ").as_bytes());
    }
    out.truncate(len);
    out
}
/// Each buffered codec, with the first half of an input it can consume.
fn mid_stream_inputs() -> Vec<(&'static str, Vec<u8>)> {
    let plain = words(256 * 1024);
    let half = |v: Vec<u8>| v[..v.len() / 2].to_vec();
    vec![
        ("BrotliCompress", plain.clone()),
        ("BrotliDecompress", half(brotli_compress_bytes(&plain))),
        ("Gzip", plain.clone()),
        ("Gunzip", half(crate::gzip_bytes(&plain).unwrap())),
        ("Deflate", plain.clone()),
        ("Inflate", half(crate::deflate_bytes(&plain).unwrap())),
        (
            "InflateRaw",
            half(crate::deflate_raw_bytes_with(&plain, Compression::default()).unwrap()),
        ),
        ("Unzip", half(crate::gzip_bytes(&plain).unwrap())),
    ]
}
/// This stream's own buffer ledger. The clone outlives the payload, so it
/// still reads the count after destroy; nothing here is process-wide.
fn ledger(owner: f64) -> perry_ffi::native_payload::buffer::BufferOwner {
    unsafe { payload(owner) }
        .expect("open payload")
        .buffer_owner()
}
/// Write without end, let the deferred steps run, then destroy: the payload's
/// buffers (brotli state and blocks, inflate window, scratch) are back before
/// any collection, and the cell states zero external bytes.
fn destroy_mid_stream(roots: &TransientRootScope, opts: f64, name: &str, input: &[u8], full: bool) {
    let owner = roots.root_nanbox(factory(name, opts));
    let buffers = ledger(owner.get());
    listen(owner.get(), 0.0);
    let chunk = roots.root_nanbox(value_bytes(input));
    unsafe { method(owner.get(), "write", &[chunk.get()]) };
    pump();
    let held = buffers.bytes();
    assert!(
        held >= 1024,
        "{name}: premise, buffers held mid-stream ({held})"
    );
    if full && (name.starts_with("Brotli") || name.starts_with("Inflate") || name == "Gunzip") {
        assert!(
            held > 32 * 1024,
            "{name}: codec state is in buffers ({held})"
        );
    }
    assert!(
        native_bytes(owner.get()) >= held,
        "{name}: buffers are counted"
    );
    let gcs = collections();
    unsafe { method(owner.get(), "destroy", &[]) };
    assert_eq!(collections(), gcs, "{name}: premise, no collection ran");
    assert_eq!(
        native_bytes(owner.get()),
        0,
        "{name}: external bytes at destroy"
    );
    assert_eq!(buffers.bytes(), 0, "{name}: buffers freed at destroy");
    pump();
}
#[test]
fn destroy_mid_stream_returns_payload_buffers_before_any_collection() {
    let _agent = super::OwnAgent::enter();
    let roots = TransientRootScope::enter();
    let opts = roots.root_nanbox(options());
    for (name, input) in mid_stream_inputs() {
        clear();
        destroy_mid_stream(&roots, opts.get(), name, &input, true);
        assert!(
            EVENTS.with(|v| v.borrow().iter().any(|e| e == "close")),
            "{name}: closed"
        );
    }
}
#[test]
fn mid_stream_destroy_churn_keeps_buffers_and_rss_flat() {
    let Some(_isolated) = isolated_rss_guard("mid_stream_destroy_churn_keeps_buffers_and_rss_flat")
    else {
        return;
    };
    let _agent = super::OwnAgent::enter();
    let roots = TransientRootScope::enter();
    let opts = roots.root_nanbox(options());
    let inputs = mid_stream_inputs();
    let short: Vec<_> = inputs
        .iter()
        .map(|(name, input)| (*name, input[..input.len().min(16 * 1024)].to_vec()))
        .collect();
    let mut samples = Vec::new();
    for batch in 0..8 {
        for _ in 0..40 {
            for (name, input) in &short {
                clear();
                let scope = TransientRootScope::enter();
                destroy_mid_stream(&scope, opts.get(), name, input, false);
            }
        }
        perry_runtime::gc::js_gc_collect();
        if batch >= 2 {
            samples.push(rss());
        }
    }
    // Flat means no upward drift: the later samples stay within 4 MiB of the
    // early ones (allocator purges may lower RSS; that is not drift).
    let early = *samples[..3].iter().min().unwrap();
    let late = *samples[3..].iter().max().unwrap();
    eprintln!("buffer churn rss samples {samples:?}");
    assert!(late < early + (4 << 20), "RSS drifted up: {samples:?}");
}

/// M2: the zlib-side "free only on drop" sabotage. `release` skips the
/// close-time drop, so the payload's buffers wait for the sweep; the
/// mid-stream destroy witness must go red.
#[test]
fn buffers_on_drop_only_sabotage_turns_the_witness_red() {
    if std::env::var("PERRY_TEST_ZLIB_SABOTAGE").is_ok() {
        return;
    }
    let witness =
        "stream::runtime_tests::destroy_mid_stream_returns_payload_buffers_before_any_collection";
    let result = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", witness, "--nocapture", "--test-threads=1"])
        .env("PERRY_TEST_ZLIB_SABOTAGE", "buffers_on_drop_only")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&result.stdout);
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(
        stdout.contains("running 1 test"),
        "missing witness: {stdout}"
    );
    assert!(
        !result.status.success(),
        "buffers_on_drop_only must turn {witness} red"
    );
    assert!(
        stdout.contains("at destroy") || stderr.contains("at destroy"),
        "red for the wrong reason: {stdout}{stderr}"
    );
}

#[test]
fn brotli_sync_dispatch_preserves_dictionary_and_requested_quality() {
    let _agent = super::OwnAgent::enter();
    let roots = TransientRootScope::enter();
    let dictionary = roots.root_nanbox(value_bytes(b"Lorem ipsum dolor sit amet, consectetur adipiscing elit. Sed do eiusmod tempor incididunt ut labore et dolore magna aliqua."));
    let input_bytes = b"Lorem ipsum dolor sit amet, consectetur adipiscing elit. Lorem ipsum dolor sit amet, consectetur adipiscing elit. Sed do eiusmod tempor incididunt ut labore et dolore magna aliqua.";
    let input = roots.root_nanbox(value_bytes(input_bytes));
    let options = roots.root_nanbox(f64::from_bits(perry_ffi::alloc_object().bits()));
    np::own(options.get(), "dictionary", dictionary.get());
    let call = |name: &str, data: f64, options: f64| unsafe {
        crate::js_ext_zlib_native_dispatch(name.as_ptr(), name.len(), [data, options].as_ptr(), 2)
    };
    let output_bytes = |value: f64| {
        bytes::no_gc(|scope| {
            bytes::borrow(JsValue::from_bits(value.to_bits()), scope)
                .unwrap()
                .to_vec()
        })
    };
    // Captured independently from Node 26.12.1 at quality 11.
    let node_wire = roots.root_nanbox(value_bytes(&[
        0x1b, 0xb3, 0x00, 0xf8, 0x25, 0x00, 0xea, 0x98, 0xc0, 0x4a, 0x91, 0x4d, 0x0c, 0xeb, 0x01,
    ]));
    assert_eq!(
        output_bytes(call("brotliDecompressSync", node_wire.get(), options.get())),
        input_bytes
    );

    let normal = roots.root_nanbox(call("brotliCompressSync", input.get(), undefined()));
    let params = roots.root_nanbox(f64::from_bits(perry_ffi::alloc_object().bits()));
    let quality_options = roots.root_nanbox(f64::from_bits(perry_ffi::alloc_object().bits()));
    np::own(quality_options.get(), "params", params.get());
    np::own(params.get(), "1", 11.0);
    assert_eq!(
        output_bytes(normal.get()),
        output_bytes(call(
            "brotliCompressSync",
            input.get(),
            quality_options.get()
        ))
    );
    np::own(params.get(), "1", 9.0);
    assert_ne!(
        output_bytes(normal.get()),
        output_bytes(call(
            "brotliCompressSync",
            input.get(),
            quality_options.get()
        ))
    );
    assert_eq!(
        output_bytes(call("brotliDecompressSync", normal.get(), undefined())),
        input_bytes
    );
}
