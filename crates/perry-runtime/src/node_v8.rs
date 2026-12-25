//! `node:v8` public API surface.
//!
//! Implements the subset of the Node `v8` module that Perry can back with
//! native internals:
//!
//! * `v8.serialize(value)` / `v8.deserialize(buf)` (#3137) — reuse the V8
//!   structured-clone codec that already backs `child_process` advanced IPC
//!   (`child_process::v8_serialize` / `v8_deserialize`). `serialize` wraps the
//!   bytes in a Node `Buffer`; `deserialize` reads the bytes back out of a
//!   Buffer / TypedArray. The wire framing is Perry's own (host-object
//!   discriminator etc.), so it is NOT byte-compatible with V8's exact output,
//!   but `deserialize(serialize(x))` round-trips faithfully which is all the
//!   public contract guarantees.
//! * `v8.getHeapStatistics()` / `getHeapCodeStatistics()` /
//!   `getHeapSpaceStatistics()` / `cachedDataVersionTag()` (#3138) — return the
//!   Node-compatible object/array *shapes* with numeric values sourced from
//!   Perry's arena / RSS counters. The field *names and types* match Node so
//!   package feature-detection works; the values reflect Perry internals.
//! * `v8.getHeapSnapshot([options])` / `writeHeapSnapshot([filename[, options]])`
//!   (#3140, #4916) — a real V8-format heap snapshot built from Perry's GC heap
//!   walk (`gc::gc_build_v8_heap_snapshot_json`): actual nodes, sizes, and
//!   reference edges for the calling thread's heap. The `options` bag
//!   (`exposeInternals` etc.) is validated but ignored.
//! * `v8.GCProfiler` (#3142) — `new v8.GCProfiler()` allocates a small native
//!   instance; `start()` returns `undefined` and `stop()` returns a
//!   `{ version, startTime, statistics, endTime }` report object only after the
//!   profiler has been started.

mod serde_prototypes;
use crate::object::ObjectHeader;
use crate::string::js_string_from_bytes;
use crate::value::JSValue;
pub(crate) use serde_prototypes::subclass_init as serde_subclass_init;

// Symbol retention: these `#[unsafe(no_mangle)]` entry points are emitted only by
// codegen's `node:v8` dispatch — no Rust caller references them, so the
// auto-optimize whole-program-LLVM build would dead-strip them without an
// anchor (see node_stream_keepalive.rs). Pin each via a `#[used]` static.
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_V8_SERIALIZE: extern "C" fn(f64) -> f64 = js_v8_serialize;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_V8_DESERIALIZE: extern "C" fn(f64) -> f64 = js_v8_deserialize;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_V8_HEAP_STATS: extern "C" fn() -> f64 = js_v8_get_heap_statistics;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_V8_CODE_STATS: extern "C" fn() -> f64 = js_v8_get_heap_code_statistics;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_V8_SPACE_STATS: extern "C" fn() -> f64 = js_v8_get_heap_space_statistics;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_V8_VERSION_TAG: extern "C" fn() -> f64 = js_v8_cached_data_version_tag;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_V8_GET_HEAP_SNAPSHOT: extern "C" fn(f64) -> f64 = js_v8_get_heap_snapshot;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_V8_WRITE_HEAP_SNAPSHOT: extern "C" fn(f64, f64) -> f64 = js_v8_write_heap_snapshot;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_V8_GC_PROFILER_NEW: extern "C" fn() -> f64 = js_v8_gc_profiler_new;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_V8_GC_PROFILER_START: extern "C" fn(f64) -> f64 = js_v8_gc_profiler_start;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_V8_GC_PROFILER_STOP: extern "C" fn(f64) -> f64 = js_v8_gc_profiler_stop;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_V8_GC_PROFILER_REPORT: extern "C" fn() -> f64 = js_v8_gc_profiler_report;
// #3680: Serializer / Deserializer class constructors.
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_V8_SERIALIZER_NEW: extern "C" fn(f64) -> f64 = js_v8_serializer_new;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_V8_DESERIALIZER_NEW: extern "C" fn(f64, f64) -> f64 = js_v8_deserializer_new;
// #3679: lifecycle / diagnostic-control surface.
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_V8_NOOP_UNDEFINED: extern "C" fn() -> f64 = js_v8_noop_undefined;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_V8_IS_BUILDING_SNAPSHOT: extern "C" fn() -> f64 = js_v8_is_building_snapshot;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_V8_NAMESPACE: extern "C" fn(*const u8, usize) -> f64 = js_v8_namespace;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_V8_THROW_NOT_BUILDING: extern "C" fn() -> f64 = js_v8_throw_not_building_snapshot;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_V8_PROMISE_HOOK_REGISTER: extern "C" fn() -> f64 = js_v8_promise_hook_register;

const TAG_UNDEFINED_BITS: u64 = 0x7FFC_0000_0000_0001;

fn undefined() -> f64 {
    f64::from_bits(TAG_UNDEFINED_BITS)
}

/// Build a plain object from `(name, value)` numeric/any pairs.
unsafe fn build_object(pairs: &[(&str, f64)]) -> f64 {
    let obj = crate::object::js_object_alloc(0, pairs.len() as u32);
    for (name, value) in pairs {
        let key = js_string_from_bytes(name.as_ptr(), name.len() as u32);
        crate::object::js_object_set_field_by_name(obj, key, *value);
    }
    f64::from_bits(JSValue::pointer(obj as *const u8).bits())
}

/// Read the raw bytes backing a deserialize input. Accepts Node `Buffer`,
/// `Uint8Array` / other TypedArrays, and `ArrayBuffer`. Returns `None` for
/// anything else (caller throws `ERR_INVALID_ARG_TYPE` like Node).
unsafe fn input_bytes(value: f64) -> Option<Vec<u8>> {
    crate::buffer::bytes::no_gc(|scope| {
        crate::buffer::bytes::bytes(value, scope)
            .ok()
            .map(<[u8]>::to_vec)
    })
}

fn is_valid_heap_snapshot_options(value: f64) -> bool {
    let jsv = JSValue::from_bits(value.to_bits());
    if jsv.is_undefined() {
        return true;
    }
    if !jsv.is_pointer() || jsv.is_any_string() {
        return false;
    }
    let ptr = jsv.as_pointer::<u8>() as usize;
    // #7531: `value` is the user-supplied `options` argument to
    // `v8.getHeapSnapshot([options])` / `writeHeapSnapshot([file[, options]])`
    // -- any POINTER_TAG value a caller hands in, including a fetch/zlib/
    // proxy/common-registry handle id. `is_closure_ptr` only rejects the
    // handle band for CLOSURES, so a non-closure handle (e.g.
    // `writeHeapSnapshot(f, new Response())`) must not reach a raw `ptr - GC_HEADER_SIZE`
    // deref (SIGSEGV on Linux): a magnitude floor such as 0x1008 is below every handle band.
    if crate::closure::is_closure_ptr(ptr) {
        return false;
    }
    let Some(header) = (unsafe { crate::value::addr_class::try_read_gc_header(ptr) }) else {
        return false;
    };
    crate::gc_type_is_object!(header.obj_type)
}

fn validate_heap_snapshot_options(value: f64) {
    if is_valid_heap_snapshot_options(value) {
        return;
    }
    let message = format!(
        "The \"options\" argument must be of type object. Received {}",
        crate::fs::validate::describe_received(value)
    );
    crate::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE");
}

fn default_heap_snapshot_path() -> String {
    let millis = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let name = format!(
        "Heap-{}-{}-{}.heapsnapshot",
        crate::os::current_process_id(),
        crate::agent::current_thread_native_id(),
        millis
    );
    crate::agent_state::cwd()
        .unwrap_or_else(|_| std::path::PathBuf::from("."))
        .join(name)
        .to_string_lossy()
        .into_owned()
}

fn string_value(value: &str) -> f64 {
    let ptr = js_string_from_bytes(value.as_ptr(), value.len() as u32);
    f64::from_bits(JSValue::string_ptr(ptr).bits())
}

fn snapshot_readable_stream(json: &str) -> f64 {
    // This producer can create a Readable without a node:stream import; arm
    // its constructor attachment before the static constructor bag is sealed.
    unsafe extern "C" {
        fn js_nm_install_stream();
    }
    unsafe { js_nm_install_stream() };
    let scope = crate::gc::RuntimeHandleScope::new();
    let chunk = scope.root_nanbox_f64(bytes_to_buffer(json.as_bytes()));
    let chunks = scope.root_raw_mut_ptr(crate::array::js_array_alloc(1));
    let grown = chunks.with_mut_ptr(|c| crate::array::js_array_push_f64(c, chunk.get_nanbox_f64()));
    chunks.set_raw_mut_ptr(grown);
    let opts = scope.root_raw_mut_ptr(crate::object::js_object_alloc(0, 1));
    let object_mode_key = b"objectMode";
    let object_mode = scope.root_raw_mut_ptr(js_string_from_bytes(
        object_mode_key.as_ptr(),
        object_mode_key.len() as u32,
    ));
    opts.with_mut_ptr(|opts| {
        object_mode.with_mut_ptr(|key| {
            crate::object::js_object_set_field_by_name(
                opts,
                key,
                f64::from_bits(JSValue::bool(false).bits()),
            )
        })
    });
    let chunks = chunks.with_mut_ptr::<u8, _>(|p| JSValue::pointer(p as *mut u8).bits());
    let opts = opts.with_mut_ptr::<u8, _>(|p| JSValue::pointer(p as *mut u8).bits());
    crate::node_stream::js_node_stream_readable_from_options(
        f64::from_bits(chunks),
        f64::from_bits(opts),
    )
}

/// `v8.serialize(value)` → Node `Buffer` holding the structured-clone payload.
#[unsafe(no_mangle)]
pub extern "C" fn js_v8_serialize(value: f64) -> f64 {
    let bytes = crate::child_process::v8_serialize_or_throw(value);
    crate::buffer::bytes::from_slice(crate::buffer::bytes::Brand::Buffer, &bytes)
}

/// `v8.deserialize(buffer)` → reconstructed JS value.
#[unsafe(no_mangle)]
pub extern "C" fn js_v8_deserialize(value: f64) -> f64 {
    let bytes = unsafe { input_bytes(value) };
    match bytes {
        Some(bytes) => crate::child_process::v8_deserialize(&bytes),
        None => crate::fs::validate::throw_type_error_with_code(
            "The \"buffer\" argument must be an instance of Buffer, TypedArray, or DataView.",
            "ERR_INVALID_ARG_TYPE",
        ),
    }
}

/// `v8.getHeapStatistics()` — Node-shaped heap stats with numeric values.
#[unsafe(no_mangle)]
pub extern "C" fn js_v8_get_heap_statistics() -> f64 {
    let mut heap_used: u64 = 0;
    let mut heap_total: u64 = 0;
    crate::arena::js_arena_stats(&mut heap_used, &mut heap_total);
    let rss = crate::process::get_rss_bytes();
    // A plausible default V8 old-space limit; not enforced by Perry.
    let heap_size_limit: u64 = 2_197_815_296;
    unsafe {
        build_object(&[
            ("total_heap_size", heap_total as f64),
            ("total_heap_size_executable", 0.0),
            ("total_physical_size", rss as f64),
            (
                "total_available_size",
                heap_size_limit.saturating_sub(heap_used) as f64,
            ),
            ("used_heap_size", heap_used as f64),
            ("heap_size_limit", heap_size_limit as f64),
            ("malloced_memory", heap_total as f64),
            ("peak_malloced_memory", heap_total as f64),
            ("does_zap_garbage", 0.0),
            ("number_of_native_contexts", 1.0),
            ("number_of_detached_contexts", 0.0),
            ("total_global_handles_size", 0.0),
            ("used_global_handles_size", 0.0),
            ("external_memory", 0.0),
            ("total_allocated_bytes", heap_total as f64),
        ])
    }
}

/// `v8.getHeapCodeStatistics()` — Node-shaped code stats (numeric values).
#[unsafe(no_mangle)]
pub extern "C" fn js_v8_get_heap_code_statistics() -> f64 {
    unsafe {
        build_object(&[
            ("code_and_metadata_size", 0.0),
            ("bytecode_and_metadata_size", 0.0),
            ("external_script_source_size", 0.0),
            ("cpu_profiler_metadata_size", 0.0),
        ])
    }
}

/// `v8.getHeapSpaceStatistics()` — array of space-stat objects.
#[unsafe(no_mangle)]
pub extern "C" fn js_v8_get_heap_space_statistics() -> f64 {
    let mut heap_used: u64 = 0;
    let mut heap_total: u64 = 0;
    crate::arena::js_arena_stats(&mut heap_used, &mut heap_total);
    let rss = crate::process::get_rss_bytes();
    let spaces: &[&str] = &[
        "read_only_space",
        "new_space",
        "old_space",
        "code_space",
        "shared_space",
        "new_large_object_space",
        "large_object_space",
        "code_large_object_space",
        "shared_large_object_space",
    ];
    let arr = crate::array::js_array_alloc(spaces.len() as u32);
    unsafe {
        for (i, name) in spaces.iter().enumerate() {
            // Attribute all live usage to old_space, the rest report empty —
            // a Node-compatible shape with non-negative numeric fields.
            let (size, used, avail) = if i == 2 {
                (
                    heap_total as f64,
                    heap_used as f64,
                    (heap_total.saturating_sub(heap_used)) as f64,
                )
            } else {
                (0.0, 0.0, 0.0)
            };
            let name_str = js_string_from_bytes(name.as_ptr(), name.len() as u32);
            let name_val = f64::from_bits(JSValue::string_ptr(name_str).bits());
            let entry = build_object(&[
                ("space_size", size),
                ("space_used_size", used),
                ("space_available_size", avail),
                ("physical_space_size", if i == 2 { rss as f64 } else { 0.0 }),
            ]);
            // Set space_name (a string) separately to keep build_object numeric.
            let entry_obj = (entry.to_bits() & crate::value::POINTER_MASK) as *mut ObjectHeader;
            let key = js_string_from_bytes(b"space_name".as_ptr(), 10);
            crate::object::js_object_set_field_by_name(entry_obj, key, name_val);
            crate::array::js_array_push_f64(arr, entry);
        }
    }
    f64::from_bits(JSValue::pointer(arr as *const u8).bits())
}

/// `v8.cachedDataVersionTag()` — a stable numeric tag for this build.
#[unsafe(no_mangle)]
pub extern "C" fn js_v8_cached_data_version_tag() -> f64 {
    // Node returns a uint32 derived from V8/flags; we return a stable
    // build-specific tag. The contract only requires a number. A plain
    // (non-integer-tagged) f64 is a valid JS number value.
    0x5045_5252u32 as f64
}

/// The heap-snapshot document. The builder is filled by
/// `js_runtime_install_diagnostics`, which perry installs for a program that
/// uses a heap-snapshot API; an empty slot (an API reached only through
/// dynamic code) answers an empty document.
pub(crate) fn heap_snapshot_json() -> String {
    match crate::feature_hooks::HEAP_SNAPSHOT_JSON.get() {
        Some(build) => build(crate::gc::HeapSnapshotFormat::NodeCompatible),
        None => String::from("{}"),
    }
}

/// `v8.getHeapSnapshot([options])` → Readable stream of heap-snapshot JSON.
///
/// The document is a real object graph from Perry's GC heap walk
/// (#4916): nodes are the calling thread's live arena/malloc GC
/// allocations after a full collection, edges are the reference slots
/// the collector itself traces. The JSON must be fully built BEFORE
/// any JS-heap allocation (the stream below) happens — see the safety
/// note in `gc/heap_snapshot.rs`.
#[unsafe(no_mangle)]
pub extern "C" fn js_v8_get_heap_snapshot(options: f64) -> f64 {
    validate_heap_snapshot_options(options);
    let json = heap_snapshot_json();
    snapshot_readable_stream(&json)
}

/// `v8.writeHeapSnapshot([filename[, options]])` → written filename.
#[unsafe(no_mangle)]
pub extern "C" fn js_v8_write_heap_snapshot(filename: f64, options: f64) -> f64 {
    let filename_value = JSValue::from_bits(filename.to_bits());
    let path = if filename_value.is_undefined() {
        default_heap_snapshot_path()
    } else {
        crate::fs::validate::validate_path("path", filename);
        unsafe {
            crate::fs::decode_path_value(filename)
                .and_then(crate::fs::FsPath::into_utf8)
                .unwrap_or_else(|| crate::fs::validate::throw_invalid_path_arg("path", filename))
        }
    };
    validate_heap_snapshot_options(options);
    let json = heap_snapshot_json();
    match std::fs::write(&path, json.as_bytes()) {
        Ok(()) => string_value(&path),
        Err(err) => unsafe {
            crate::exception::throw_core(crate::io_error::fs_error(&err, "open", &path))
        },
    }
}

// ============================================================
// #3680: `v8.Serializer` / `v8.Deserializer` class instances
// ============================================================
//
// Each instance is a `NATIVE_MODULE_CLASS_ID` namespace object whose field[0]
// holds the module tag (`"v8.Serializer"` etc.) and field[1] the registry id
// in `child_process::v8_serde`. Instance method calls land in
// `dispatch_native_module_method`, which re-derives the id from field[1] and
// calls the `instance_*` helpers below. This mirrors the `PerformanceObserver`
// pattern and avoids any new HIR/codegen variant.

/// Build a 2-field native-module namespace object: field[0] = `module` tag,
/// field[1] = registry `id`. NOT cached (every `new` must be a fresh instance).
unsafe fn build_v8_instance(module: &str, id: usize) -> f64 {
    crate::object::install_native_module_vtable();
    // `new v8.Serializer()` lowers straight to its factory without reading the
    // namespace, so arm the v8 attach hook before the constructor below is minted.
    crate::object::js_nm_install_v8();
    let scope = crate::gc::RuntimeHandleScope::new();
    let constructor = crate::object::bound_native_callable_export_value(
        "v8",
        module.strip_prefix("v8.").expect("v8 instance module"),
    );
    let constructor = scope.root_nanbox_f64(constructor);
    let prototype =
        crate::object::js_function_prototype_value_for_read(constructor.get_nanbox_f64());
    let prototype = scope.root_nanbox_f64(prototype);
    let obj = scope.root_raw_mut_ptr(crate::object::js_object_alloc(
        crate::object::NATIVE_MODULE_CLASS_ID,
        2,
    ));
    let mname = js_string_from_bytes(module.as_ptr(), module.len() as u32);
    let mname = scope.root_string_ptr(mname);
    obj.with_mut_ptr(|obj| {
        mname.with_mut_ptr(|mname| {
            crate::object::js_object_set_field(obj, 0, JSValue::string_ptr(mname))
        })
    });
    obj.with_mut_ptr(|obj| crate::object::js_object_set_field(obj, 1, JSValue::number(id as f64)));
    let keys = scope.root_raw_mut_ptr(crate::array::js_array_alloc(2));
    for k in [b"__module__".as_slice(), b"__v8_id__".as_slice()] {
        let kp = js_string_from_bytes(k.as_ptr(), k.len() as u32);
        let kp = scope.root_string_ptr(kp);
        let pushed = keys.with_mut_ptr(|keys| {
            kp.with_mut_ptr(|kp| crate::array::js_array_push(keys, JSValue::string_ptr(kp)))
        });
        keys.set_raw_mut_ptr(pushed);
    }
    obj.with_mut_ptr(|obj| keys.with_mut_ptr(|keys| crate::object::js_object_set_keys(obj, keys)));
    obj.with_mut_ptr::<ObjectHeader, _>(|obj| {
        crate::object::prototype_chain::object_set_static_prototype(
            obj as usize,
            prototype.get_nanbox_u64(),
        )
    });
    obj.with_const_ptr::<ObjectHeader, _>(|obj| {
        // Nothing allocates after this: the state's weak owner starts current.
        crate::child_process::v8_class_instance_own(
            module.ends_with("Serializer"),
            id,
            obj as usize,
        );
        crate::value::js_nanbox_pointer(obj as i64)
    })
}

/// Read the registry id out of a v8 instance object's field[1], or out of the
/// element an instance of a subclass keeps it in.
pub(crate) fn v8_instance_id_from_value(val: f64) -> usize {
    let jsv = JSValue::from_bits(val.to_bits());
    if !jsv.is_pointer() {
        return 0;
    }
    {
        let obj = (val.to_bits() & crate::value::POINTER_MASK) as *mut ObjectHeader;
        if crate::object::js_object_get_class_id(obj) != crate::object::NATIVE_MODULE_CLASS_ID {
            return serde_prototypes::subclass_id(val);
        }
        let f = crate::object::js_object_get_field(obj, 1);
        if f.is_number() {
            f.as_number() as usize
        } else {
            0
        }
    }
}

/// `new v8.Serializer()` / `new v8.DefaultSerializer()` (the `flag` selects the
/// module tag; both share the same backing codec — our writer already treats
/// ArrayBufferViews as host objects, matching `DefaultSerializer`).
#[unsafe(no_mangle)]
pub extern "C" fn js_v8_serializer_new(default_flag: f64) -> f64 {
    let id = crate::child_process::v8_class_serializer_new();
    let module = if default_flag.to_bits() == crate::value::TAG_TRUE {
        "v8.DefaultSerializer"
    } else {
        "v8.Serializer"
    };
    unsafe { build_v8_instance(module, id) }
}

/// Allocate the state of a deserializer over `buffer`, and return its id.
fn new_deserializer_state(buffer: f64) -> usize {
    let bytes = unsafe { input_bytes(buffer) };
    let Some(bytes) = bytes else {
        crate::fs::validate::throw_type_error_with_code(
            "The \"buffer\" argument must be an instance of Buffer, TypedArray, or DataView.",
            "ERR_INVALID_ARG_TYPE",
        );
    };
    crate::child_process::v8_class_deserializer_new(bytes)
}

/// `new v8.Deserializer(buffer)` / `new v8.DefaultDeserializer(buffer)`.
#[unsafe(no_mangle)]
pub extern "C" fn js_v8_deserializer_new(buffer: f64, default_flag: f64) -> f64 {
    let id = new_deserializer_state(buffer);
    let module = if default_flag.to_bits() == crate::value::TAG_TRUE {
        "v8.DefaultDeserializer"
    } else {
        "v8.Deserializer"
    };
    unsafe { build_v8_instance(module, id) }
}

/// Wrap a byte vector into a Node `Buffer` value.
fn bytes_to_buffer(bytes: &[u8]) -> f64 {
    crate::buffer::bytes::from_slice(crate::buffer::bytes::Brand::Buffer, bytes)
}

// ── Serializer instance methods (called from dispatch_native_module_method) ──

pub(crate) fn v8_serializer_write_header(recv: f64) -> f64 {
    crate::child_process::v8_class_serializer_write_header(v8_instance_id_from_value(recv));
    undefined()
}

pub(crate) fn v8_serializer_write_value(recv: f64, value: f64) -> f64 {
    crate::child_process::v8_class_serializer_write_value(v8_instance_id_from_value(recv), value);
    // Node returns `true` on success.
    f64::from_bits(0x7FFC_0000_0000_0004)
}

pub(crate) fn v8_serializer_write_uint32(recv: f64, value: f64) -> f64 {
    crate::child_process::v8_class_serializer_write_uint32(
        v8_instance_id_from_value(recv),
        as_u32(value),
    );
    undefined()
}

pub(crate) fn v8_serializer_write_uint64(recv: f64, hi: f64, lo: f64) -> f64 {
    crate::child_process::v8_class_serializer_write_uint64(
        v8_instance_id_from_value(recv),
        as_u32(hi),
        as_u32(lo),
    );
    undefined()
}

pub(crate) fn v8_serializer_write_double(recv: f64, value: f64) -> f64 {
    let n = JSValue::from_bits(value.to_bits());
    let d = if n.is_number() { n.as_number() } else { 0.0 };
    crate::child_process::v8_class_serializer_write_double(v8_instance_id_from_value(recv), d);
    undefined()
}

pub(crate) fn v8_serializer_write_raw_bytes(recv: f64, buffer: f64) -> f64 {
    let bytes = is_array_buffer_view(buffer)
        .then(|| unsafe { input_bytes(buffer) })
        .flatten();
    let Some(bytes) = bytes else {
        crate::fs::validate::throw_type_error_with_code(
            "source must be a TypedArray or a DataView",
            "ERR_INVALID_ARG_TYPE",
        );
    };
    crate::child_process::v8_class_serializer_write_raw_bytes(
        v8_instance_id_from_value(recv),
        &bytes,
    );
    undefined()
}

/// `serializer.transferArrayBuffer(id, arrayBuffer)`.
pub(crate) fn v8_serializer_transfer_array_buffer(recv: f64, id: f64, buffer: f64) -> f64 {
    if !buffer_address(buffer).is_some_and(crate::buffer::is_array_buffer) {
        crate::fs::validate::throw_type_error_with_code(
            "arrayBuffer must be an ArrayBuffer",
            "ERR_INVALID_ARG_TYPE",
        );
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let recv = scope.root_nanbox_f64(recv);
    let buffer = scope.root_nanbox_f64(buffer);
    let id = as_u32(crate::builtins::js_number_coerce(id));
    crate::child_process::v8_class_serializer_transfer_array_buffer(
        v8_instance_id_from_value(recv.get_nanbox_f64()),
        id,
        buffer.get_nanbox_f64(),
    );
    undefined()
}

pub(crate) fn v8_serializer_release_buffer(recv: f64) -> f64 {
    let bytes = crate::child_process::v8_class_serializer_release(v8_instance_id_from_value(recv));
    bytes_to_buffer(&bytes)
}

// ── Deserializer instance methods ──

pub(crate) fn v8_deserializer_read_header(recv: f64) -> f64 {
    crate::child_process::v8_class_deserializer_read_header(v8_instance_id_from_value(recv));
    // Node returns `true`.
    f64::from_bits(0x7FFC_0000_0000_0004)
}

/// `deserializer.transferArrayBuffer(id, arrayBuffer)`.
pub(crate) fn v8_deserializer_transfer_array_buffer(recv: f64, id: f64, buffer: f64) -> f64 {
    if !buffer_address(buffer).is_some_and(crate::buffer::is_any_array_buffer) {
        crate::fs::validate::throw_type_error_with_code(
            "arrayBuffer must be an ArrayBuffer or SharedArrayBuffer",
            "ERR_INVALID_ARG_TYPE",
        );
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let recv = scope.root_nanbox_f64(recv);
    let buffer = scope.root_nanbox_f64(buffer);
    let id = as_u32(crate::builtins::js_number_coerce(id));
    crate::child_process::v8_class_deserializer_transfer_array_buffer(
        v8_instance_id_from_value(recv.get_nanbox_f64()),
        id,
        buffer.get_nanbox_f64(),
    );
    undefined()
}

/// `deserializer.getWireFormatVersion()`: `0` until `readHeader()` reads one.
pub(crate) fn v8_deserializer_get_wire_format_version(recv: f64) -> f64 {
    crate::child_process::v8_class_deserializer_wire_format_version(v8_instance_id_from_value(recv))
        as f64
}

pub(crate) fn v8_deserializer_read_value(recv: f64) -> f64 {
    crate::child_process::v8_class_deserializer_read_value(v8_instance_id_from_value(recv))
        .unwrap_or_else(|| read_failed("Unable to deserialize cloned data."))
}

pub(crate) fn v8_deserializer_read_uint32(recv: f64) -> f64 {
    crate::child_process::v8_class_deserializer_read_uint32(v8_instance_id_from_value(recv))
        .unwrap_or_else(|| read_failed("ReadUint32() failed")) as f64
}

pub(crate) fn v8_deserializer_read_uint64(recv: f64) -> f64 {
    // Node returns `[hi, lo]`.
    let (hi, lo) =
        crate::child_process::v8_class_deserializer_read_uint64(v8_instance_id_from_value(recv))
            .unwrap_or_else(|| read_failed("ReadUint64() failed"));
    {
        let arr = crate::array::js_array_alloc(2);
        crate::array::js_array_push_f64(arr, hi as f64);
        crate::array::js_array_push_f64(arr, lo as f64);
        f64::from_bits(JSValue::pointer(arr as *const u8).bits())
    }
}

pub(crate) fn v8_deserializer_read_double(recv: f64) -> f64 {
    crate::child_process::v8_class_deserializer_read_double(v8_instance_id_from_value(recv))
        .unwrap_or_else(|| read_failed("ReadDouble() failed"))
}

fn read_raw<T>(recv: f64, len: f64, read: fn(usize, usize) -> Option<T>) -> T {
    // The length's `valueOf` can drop the last reference to the instance and
    // collect: its state lives as long as this root.
    let scope = crate::gc::RuntimeHandleScope::new();
    let recv = scope.root_nanbox_f64(recv);
    let len = crate::builtins::js_to_integer_or_infinity(len);
    let id = v8_instance_id_from_value(recv.get_nanbox_f64());
    (len >= 0.0)
        .then(|| read(id, len as usize))
        .flatten()
        .unwrap_or_else(|| read_failed("ReadRawBytes() failed"))
}

pub(crate) fn v8_deserializer_read_raw_bytes(recv: f64, len: f64) -> f64 {
    bytes_to_buffer(&read_raw(
        recv,
        len,
        crate::child_process::v8_class_deserializer_read_raw_bytes,
    ))
}

pub(crate) fn v8_deserializer_read_offset(recv: f64, len: f64) -> f64 {
    read_raw(
        recv,
        len,
        crate::child_process::v8_class_deserializer_read_offset,
    ) as f64
}

/// The plain `Error` (no `code`) Node's Deserializer throws when a read fails:
/// past the end of its buffer, or on a transfer id nobody registered.
fn read_failed(message: &str) -> ! {
    let msg = js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::error(msg))
}

/// The heap address of a pointer-tagged `value`, if it is one.
fn buffer_address(value: f64) -> Option<usize> {
    let jsv = JSValue::from_bits(value.to_bits());
    (jsv.is_pointer() && !jsv.is_any_string())
        .then(|| (value.to_bits() & crate::value::POINTER_MASK) as usize)
        .filter(|&addr| !crate::value::addr_class::is_handle_band(addr))
}

/// A Buffer, TypedArray or DataView (Node's `ArrayBufferView`); key
/// material is not a view.
fn is_array_buffer_view(value: f64) -> bool {
    crate::object::view_brand::view_brand(value).is_some()
}

/// Coerce a NaN-boxed JS value to a u32 (int32-tagged fast path + double).
fn as_u32(value: f64) -> u32 {
    let bits = value.to_bits();
    let jsv = JSValue::from_bits(bits);
    if jsv.is_number() {
        let n = jsv.as_number();
        if n.is_finite() {
            // ToUint32: modulo 2^32, so `2 ** 64` is 0 rather than saturating.
            return n.trunc().rem_euclid(4294967296.0) as u32;
        }
    }
    0
}

// ============================================================
// #3679: lifecycle / diagnostic-control namespaces & helpers
// ============================================================
//
// These mirror Node's *shape* only — Perry has no V8 engine to drive real
// startup snapshots, coverage capture, or promise-lifecycle hooks. Top-level
// `v8.setFlagsFromString` / `takeCoverage` / `stopCoverage` are no-op functions
// returning `undefined`; `v8.startupSnapshot` / `v8.promiseHooks` are namespace
// objects whose methods route through `dispatch_native_module_method`.

/// A callable that returns `undefined` (setFlagsFromString / takeCoverage /
/// stopCoverage / promiseHooks.onInit&c. registration → returns a stop fn that
/// is itself this no-op).
#[unsafe(no_mangle)]
pub extern "C" fn js_v8_noop_undefined() -> f64 {
    undefined()
}

/// [`js_v8_noop_undefined`] as a JS body (the function object
/// `v8.promiseHooks.onInit(fn)` returns).
extern "C" fn v8_noop_undefined_body(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    undefined()
}

/// `v8.startupSnapshot.isBuildingSnapshot()` — Node returns the *number* `0`
/// (never building a snapshot under Perry), NOT a boolean.
#[unsafe(no_mangle)]
pub extern "C" fn js_v8_is_building_snapshot() -> f64 {
    0.0
}

/// Build a `v8.<sub>` native-module namespace object (startupSnapshot /
/// promiseHooks). Method calls on it dispatch through the native-module table.
#[unsafe(no_mangle)]
pub extern "C" fn js_v8_namespace(name_ptr: *const u8, name_len: usize) -> f64 {
    crate::object::js_create_native_module_namespace(name_ptr, name_len)
}

/// `v8.startupSnapshot.addSerializeCallback()` &c. outside a snapshot-building
/// context — Node throws `ERR_NOT_BUILDING_SNAPSHOT`.
#[unsafe(no_mangle)]
pub extern "C" fn js_v8_throw_not_building_snapshot() -> f64 {
    // #3141: Node's `ERR_NOT_BUILDING_SNAPSHOT` is a plain `Error` (name
    // "Error"), not a `TypeError` — use the generic Error-with-code thrower.
    crate::fs::validate::throw_error_with_code(
        "Operation not allowed when not building startup snapshot.",
        "ERR_NOT_BUILDING_SNAPSHOT",
    )
}

/// `v8.promiseHooks.onInit(fn)` &c. — Node returns a callable that removes the
/// hook. We have no real promise-lifecycle hooks, so return a no-op callable so
/// `const stop = onInit(fn); stop()` round-trips.
#[unsafe(no_mangle)]
pub extern "C" fn js_v8_promise_hook_register() -> f64 {
    let c = crate::closure::js_closure_alloc_singleton(crate::fn_info!(v8_noop_undefined_body, 0));
    crate::value::js_nanbox_pointer(c as i64)
}

extern "C-unwind" fn gc_profiler_dispose_body(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(this.as_f64());
    unsafe {
        crate::object::js_native_call_method(
            receiver.get_nanbox_f64(),
            b"stop".as_ptr().cast(),
            4,
            std::ptr::null(),
            0,
        );
    }
    undefined()
}

pub(crate) unsafe fn attach_v8_constructor(
    name: &str,
    constructor: f64,
    _closure_addr: usize,
) -> f64 {
    if name != "GCProfiler" {
        return serde_prototypes::attach(name, constructor);
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let constructor = scope.root_nanbox_f64(constructor);
    let prototype =
        crate::object::js_function_prototype_value_for_read(constructor.get_nanbox_f64());
    let prototype = scope.root_nanbox_f64(prototype);
    let method = crate::closure::js_closure_alloc_singleton(crate::fn_info!(#[realm("node:v8.GCProfiler.prototype[\"@@dispose\"]", constructible = true)] 
        export unwind crate::node_v8::gc_profiler_dispose_body,
        0
    ));
    let method = scope.root_raw_mut_ptr(method);
    method.with_mut_ptr(|method| {
        crate::object::native_module::set_bound_native_closure_name(method, "[Symbol.dispose]")
    });
    method.with_mut_ptr::<crate::closure::ClosureHeader, _>(|method| {
        crate::object::native_module::set_builtin_closure_length(method as usize, 0)
    });
    let symbol = crate::symbol::well_known_symbol("dispose");
    let symbol = scope.root_raw_mut_ptr(symbol);
    let symbol_value = symbol.with_mut_ptr::<crate::symbol::SymbolHeader, _>(|symbol| {
        crate::value::js_nanbox_pointer(symbol as i64)
    });
    let method_value = method.with_mut_ptr::<crate::closure::ClosureHeader, _>(|method| {
        crate::value::js_nanbox_pointer(method as i64)
    });
    crate::symbol::js_object_set_symbol_property(
        prototype.get_nanbox_f64(),
        symbol_value,
        method_value,
    );
    symbol.with_mut_ptr::<crate::symbol::SymbolHeader, _>(|symbol| {
        crate::symbol::set_symbol_property_attrs(
            crate::value::js_nanbox_get_pointer(prototype.get_nanbox_f64()) as usize,
            symbol as usize,
            crate::object::PropertyAttrs::new(true, false, true),
        )
    });
    constructor.get_nanbox_f64()
}

/// `new v8.GCProfiler()` → fresh profiler object.
#[unsafe(no_mangle)]
pub extern "C" fn js_v8_gc_profiler_new() -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let module = "v8.GCProfiler";
    crate::object::install_native_module_vtable();
    let constructor = crate::object::bound_native_callable_export_value("v8", "GCProfiler");
    let constructor = scope.root_nanbox_f64(constructor);
    let prototype =
        crate::object::js_function_prototype_value_for_read(constructor.get_nanbox_f64());
    let prototype = scope.root_nanbox_f64(prototype);
    let module_name = js_string_from_bytes(module.as_ptr(), module.len() as u32);
    let module_name = scope.root_string_ptr(module_name);
    let obj = crate::object::js_object_alloc(crate::object::NATIVE_MODULE_CLASS_ID, 2);
    let obj = scope.root_raw_mut_ptr(obj);
    obj.with_mut_ptr(|obj| {
        module_name.with_mut_ptr(|name| {
            crate::object::js_object_set_field(obj, 0, JSValue::string_ptr(name))
        })
    });
    obj.with_mut_ptr(|obj| crate::object::js_object_set_field(obj, 1, JSValue::bool(false)));

    let keys = crate::array::js_array_alloc(1);
    let keys = scope.root_raw_mut_ptr(keys);
    let key = b"__module__";
    let key_ptr = js_string_from_bytes(key.as_ptr(), key.len() as u32);
    let key_ptr = scope.root_string_ptr(key_ptr);
    let pushed = keys.with_mut_ptr(|keys| {
        key_ptr.with_mut_ptr(|key| crate::array::js_array_push(keys, JSValue::string_ptr(key)))
    });
    keys.set_raw_mut_ptr(pushed);
    obj.with_mut_ptr(|obj| keys.with_mut_ptr(|keys| crate::object::js_object_set_keys(obj, keys)));
    obj.with_mut_ptr::<ObjectHeader, _>(|obj| {
        crate::object::prototype_chain::object_set_static_prototype(
            obj as usize,
            prototype.get_nanbox_f64().to_bits(),
        )
    });
    obj.with_mut_ptr::<ObjectHeader, _>(|obj| crate::value::js_nanbox_pointer(obj as i64))
}

fn gc_profiler_object(recv: f64) -> Option<*mut ObjectHeader> {
    let value = JSValue::from_bits(recv.to_bits());
    if !value.is_pointer() {
        return None;
    }
    let obj = (recv.to_bits() & crate::value::POINTER_MASK) as *mut ObjectHeader;
    if obj.is_null() {
        return None;
    }
    Some(obj)
}

/// `(new v8.GCProfiler()).start()` → `undefined`.
#[unsafe(no_mangle)]
pub extern "C" fn js_v8_gc_profiler_start(recv: f64) -> f64 {
    if let Some(obj) = gc_profiler_object(recv) {
        crate::object::js_object_set_field(obj, 1, JSValue::bool(true));
    }
    undefined()
}

/// `(new v8.GCProfiler()).stop()` → report after start, otherwise `undefined`.
#[unsafe(no_mangle)]
pub extern "C" fn js_v8_gc_profiler_stop(recv: f64) -> f64 {
    let Some(obj) = gc_profiler_object(recv) else {
        return undefined();
    };
    let started = crate::object::js_object_get_field(obj, 1);
    if !started.is_bool() || !started.as_bool() {
        return undefined();
    }
    crate::object::js_object_set_field(obj, 1, JSValue::bool(false));
    js_v8_gc_profiler_report()
}

/// `(new v8.GCProfiler()).stop()` report object.
#[unsafe(no_mangle)]
pub extern "C" fn js_v8_gc_profiler_report() -> f64 {
    let now = crate::clock::wall_millis();
    let statistics = crate::array::js_array_alloc(0);
    let stats_val = f64::from_bits(JSValue::pointer(statistics as *const u8).bits());
    unsafe {
        build_object(&[
            ("version", 1.0),
            ("startTime", now),
            ("statistics", stats_val),
            ("endTime", now),
        ])
    }
}

#[cfg(test)]
mod heap_snapshot_options_tests {
    use super::is_valid_heap_snapshot_options;
    use crate::value::{addr_class, POINTER_TAG};

    fn handle_boxed(addr: usize) -> f64 {
        f64::from_bits(POINTER_TAG | (addr as u64))
    }

    /// #7531: `is_valid_heap_snapshot_options` is the validator for
    /// `v8.getHeapSnapshot(options)` / `writeHeapSnapshot(file, options)` --
    /// `options` is caller-supplied and can be any POINTER_TAG value,
    /// including a fetch/zlib/proxy/common-registry handle id (e.g.
    /// `writeHeapSnapshot(f, new Response())`). A bare magnitude floor (`GC_HEADER_SIZE +
    /// 0x1000` = 0x1008) ORed with `is_closure_ptr`, which answers `false` for the
    /// whole handle band, would let every handle through to an unconditional
    /// `ptr - GC_HEADER_SIZE` deref. Every probe below is >= that floor, and
    /// `try_read_gc_header` rejects all of them by band, without touching memory.
    #[test]
    fn rejects_every_handle_band_without_dereferencing() {
        const OLD_FLOOR: usize = 0x1008;
        let probes = [
            addr_class::COMMON_HANDLE_BAND_END,
            addr_class::FETCH_HANDLE_BAND_START,
            addr_class::FETCH_HANDLE_BAND_END,
            addr_class::UI_STATE_ID_BAND_START,
            addr_class::HANDLE_BAND_MAX - 1,
        ];
        for addr in probes {
            assert!(
                addr >= OLD_FLOOR,
                "{addr:#x} must be at/above the old floor to prove the gap"
            );
            assert!(
                !is_valid_heap_snapshot_options(handle_boxed(addr)),
                "{addr:#x} must be rejected, not probed as a heap object"
            );
        }
    }

    #[test]
    fn undefined_is_still_accepted() {
        assert!(is_valid_heap_snapshot_options(f64::from_bits(
            crate::value::TAG_UNDEFINED
        )));
    }
}

#[cfg(test)]
mod snapshot_thread_name_tests {
    #[test]
    fn default_snapshot_filename_names_its_native_thread() {
        let path = super::default_heap_snapshot_path();
        let name = std::path::Path::new(&path)
            .file_name()
            .unwrap()
            .to_str()
            .unwrap();
        assert!(name.starts_with(&format!(
            "Heap-{}-{}-",
            std::process::id(),
            crate::agent::current_thread_native_id()
        )));
    }
}

/// Dynamic aliases and Reflect.construct use the same factories as direct new.
pub(crate) unsafe fn serde_constructor(
    _module: &str,
    name: &str,
    args: *const f64,
    len: usize,
) -> Option<f64> {
    let default = f64::from_bits(JSValue::bool(name.starts_with("Default")).bits());
    match name {
        "Serializer" | "DefaultSerializer" => Some(js_v8_serializer_new(default)),
        "Deserializer" | "DefaultDeserializer" => {
            let buffer = if args.is_null() || len == 0 {
                undefined()
            } else {
                *args
            };
            Some(js_v8_deserializer_new(buffer, default))
        }
        _ => None,
    }
}
