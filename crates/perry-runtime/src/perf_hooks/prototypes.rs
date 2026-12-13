use super::*;

mod performance_methods;

const PERF_CONSTRUCTOR_NAMES: &[&str] = &[
    "Performance",
    "PerformanceEntry",
    "PerformanceMark",
    "PerformanceMeasure",
    "PerformanceObserver",
    "PerformanceObserverEntryList",
    "PerformanceResourceTiming",
];

pub(super) fn is_perf_constructor_name(class_name: &str) -> bool {
    PERF_CONSTRUCTOR_NAMES.contains(&class_name)
}

fn invalid_perf_receiver(class_name: &str) -> ! {
    throw_type_error_with_code(
        &format!("The \"this\" argument must be an instance of {class_name}"),
        "ERR_INVALID_THIS",
    )
}

extern "C" fn perf_entry_field_getter_thunk(
    closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    unsafe {
        let this = this.as_f64();
        let Some(obj) = as_object_ptr(this) else {
            invalid_perf_receiver("PerformanceEntry");
        };
        if !is_perf_entry_object(obj) {
            invalid_perf_receiver("PerformanceEntry");
        }
        let name_ptr = crate::closure::js_closure_get_capture_ptr(closure, 0) as *const u8;
        let name_len = crate::closure::js_closure_get_capture_ptr(closure, 1) as usize;
        if name_ptr.is_null() {
            return f64::from_bits(crate::value::TAG_UNDEFINED);
        }
        let name = std::slice::from_raw_parts(name_ptr, name_len);
        let scope = crate::gc::RuntimeHandleScope::new();
        let receiver = scope.root_nanbox_f64(this);
        let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
        let obj = JSValue::from_bits(receiver.get_nanbox_u64())
            .as_pointer::<crate::object::ObjectHeader>();
        f64::from_bits(js_object_get_field_by_name(obj, key).bits())
    }
}

extern "C" fn perf_entry_to_json_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    unsafe {
        let this = this.as_f64();
        let Some(obj) = as_object_ptr(this) else {
            invalid_perf_receiver("PerformanceEntry");
        };
        if !is_perf_entry_object(obj) {
            invalid_perf_receiver("PerformanceEntry");
        }
        perf_entry_to_json(this)
    }
}

extern "C" fn perf_time_origin_getter_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    time_origin_ms()
}

extern "C" fn perf_node_timing_getter_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    crate::perf_hooks::js_perf_node_timing()
}

extern "C" fn perf_supported_entry_types_getter_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    perf_supported_entry_types_value()
}

pub(crate) fn perf_supported_entry_types_value() -> f64 {
    let _no_move = crate::gc::GcSuppressScope::new();
    let value = js_perf_supported_entry_types();
    crate::object::js_object_freeze(value)
}

extern "C" fn perf_observer_observe_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    options: f64,
) -> f64 {
    let this = this.as_f64();
    if !is_perf_observer_value(this) {
        invalid_perf_receiver("PerformanceObserver");
    }
    js_perf_observer_observe(this, options)
}

extern "C" fn perf_observer_disconnect_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    let this = this.as_f64();
    if !is_perf_observer_value(this) {
        invalid_perf_receiver("PerformanceObserver");
    }
    js_perf_observer_disconnect(this)
}

extern "C" fn perf_observer_take_records_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    let this = this.as_f64();
    if !is_perf_observer_value(this) {
        invalid_perf_receiver("PerformanceObserver");
    }
    js_perf_observer_take_records(this)
}

extern "C" fn perf_list_get_entries_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    let this = this.as_f64();
    if !is_perf_observer_list_value(this) {
        invalid_perf_receiver("PerformanceObserverEntryList");
    }
    unsafe { current_list_get_entries() }
}

extern "C" fn perf_list_get_by_type_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    entry_type: f64,
) -> f64 {
    let this = this.as_f64();
    if !is_perf_observer_list_value(this) {
        invalid_perf_receiver("PerformanceObserverEntryList");
    }
    unsafe { current_list_get_by_type(entry_type) }
}

extern "C" fn perf_list_get_by_name_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    name: f64,
) -> f64 {
    let this = this.as_f64();
    if !is_perf_observer_list_value(this) {
        invalid_perf_receiver("PerformanceObserverEntryList");
    }
    unsafe { current_list_get_by_name(name) }
}

/// `info` records the method's declared `arity`, which is also its `.length`.
fn perf_method_value(info: *const crate::closure::JsFunctionInfo, name: &str, arity: u32) -> f64 {
    let closure = crate::closure::js_closure_alloc(info, 0);
    if closure.is_null() {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }
    crate::object::set_bound_native_closure_name(closure, name);
    crate::object::set_builtin_closure_length(closure as usize, arity);
    crate::value::js_nanbox_pointer(closure as i64)
}

unsafe fn install_perf_method(
    proto: *mut crate::object::ObjectHeader,
    name: &str,
    value: f64,
    enumerable: bool,
) {
    let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
    crate::object::define_builtin_data_property(
        proto,
        key,
        value,
        name.to_string(),
        crate::object::PropertyAttrs::new(true, enumerable, true),
    );
}

unsafe fn install_perf_getter(
    proto: *mut crate::object::ObjectHeader,
    name: &str,
    getter: f64,
    enumerable: bool,
) {
    let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
    js_object_set_field_by_name(proto, key, f64::from_bits(crate::value::TAG_UNDEFINED));
    crate::object::set_builtin_accessor_descriptor(
        proto as usize,
        name.to_string(),
        crate::object::AccessorDescriptor {
            get: getter.to_bits(),
            set: 0,
        },
        crate::object::PropertyAttrs::new(true, enumerable, true),
    );
}

unsafe fn install_perf_to_string_tag(proto: *mut crate::object::ObjectHeader, tag: &str) {
    let symbol = crate::symbol::well_known_symbol("toStringTag");
    if symbol.is_null() {
        return;
    }
    let value = str_value(tag);
    crate::symbol::js_object_set_symbol_property(
        crate::value::js_nanbox_pointer(proto as i64),
        crate::value::js_nanbox_pointer(symbol as i64),
        f64::from_bits(value.bits()),
    );
    crate::symbol::set_symbol_property_attrs(
        proto as usize,
        symbol as usize,
        crate::object::PropertyAttrs::new(false, false, true),
    );
}

unsafe fn perf_field_getter(name: &str) -> f64 {
    let leaked: &'static [u8] = name.as_bytes().to_vec().leak();
    let func_ptr = crate::fn_info!(#[realm(realm_decl! { "PerformanceEntry.prototype.duration.<get>", capture = property_key, effects = { reads(field(this, duration)); returns(field(this, duration)) }; "PerformanceEntry.prototype.entryType.<get>", capture = property_key, effects = { reads(field(this, entryType)); returns(field(this, entryType)) }; "PerformanceEntry.prototype.name.<get>", capture = property_key, effects = { reads(field(this, name)); returns(field(this, name)) }; "PerformanceEntry.prototype.startTime.<get>", capture = property_key, effects = { reads(field(this, startTime)); returns(field(this, startTime)) }; "PerformanceMark.prototype.detail.<get>", capture = property_key; "PerformanceMeasure.prototype.detail.<get>", capture = property_key; "PerformanceResourceTiming.prototype.connectEnd.<get>", capture = property_key, effects = { reads(field(this, connectEnd)); returns(field(this, connectEnd)) }; "PerformanceResourceTiming.prototype.connectStart.<get>", capture = property_key, effects = { reads(field(this, connectStart)); returns(field(this, connectStart)) }; "PerformanceResourceTiming.prototype.decodedBodySize.<get>", capture = property_key, effects = { reads(field(this, decodedBodySize)); returns(field(this, decodedBodySize)) }; "PerformanceResourceTiming.prototype.deliveryType.<get>", capture = property_key, effects = { reads(field(this, deliveryType)); returns(field(this, deliveryType)) }; "PerformanceResourceTiming.prototype.domainLookupEnd.<get>", capture = property_key, effects = { reads(field(this, domainLookupEnd)); returns(field(this, domainLookupEnd)) }; "PerformanceResourceTiming.prototype.domainLookupStart.<get>", capture = property_key, effects = { reads(field(this, domainLookupStart)); returns(field(this, domainLookupStart)) }; "PerformanceResourceTiming.prototype.encodedBodySize.<get>", capture = property_key, effects = { reads(field(this, encodedBodySize)); returns(field(this, encodedBodySize)) }; "PerformanceResourceTiming.prototype.fetchStart.<get>", capture = property_key, effects = { reads(field(this, fetchStart)); returns(field(this, fetchStart)) }; "PerformanceResourceTiming.prototype.initiatorType.<get>", capture = property_key, effects = { reads(field(this, initiatorType)); returns(field(this, initiatorType)) }; "PerformanceResourceTiming.prototype.nextHopProtocol.<get>", capture = property_key, effects = { reads(field(this, nextHopProtocol)); returns(field(this, nextHopProtocol)) }; "PerformanceResourceTiming.prototype.redirectEnd.<get>", capture = property_key, effects = { reads(field(this, redirectEnd)); returns(field(this, redirectEnd)) }; "PerformanceResourceTiming.prototype.redirectStart.<get>", capture = property_key, effects = { reads(field(this, redirectStart)); returns(field(this, redirectStart)) }; "PerformanceResourceTiming.prototype.requestStart.<get>", capture = property_key, effects = { reads(field(this, requestStart)); returns(field(this, requestStart)) }; "PerformanceResourceTiming.prototype.responseEnd.<get>", capture = property_key, effects = { reads(field(this, responseEnd)); returns(field(this, responseEnd)) }; "PerformanceResourceTiming.prototype.responseStart.<get>", capture = property_key, effects = { reads(field(this, responseStart)); returns(field(this, responseStart)) }; "PerformanceResourceTiming.prototype.responseStatus.<get>", capture = property_key, effects = { reads(field(this, responseStatus)); returns(field(this, responseStatus)) }; "PerformanceResourceTiming.prototype.secureConnectionStart.<get>", capture = property_key, effects = { reads(field(this, secureConnectionStart)); returns(field(this, secureConnectionStart)) }; "PerformanceResourceTiming.prototype.transferSize.<get>", capture = property_key, effects = { reads(field(this, transferSize)); returns(field(this, transferSize)) }; "PerformanceResourceTiming.prototype.workerStart.<get>", capture = property_key, effects = { reads(field(this, workerStart)); returns(field(this, workerStart)) }; })] export crate::perf_hooks::prototypes::perf_entry_field_getter_thunk, 0; with_declared(0), with_flags(crate::closure::FN_NON_CONSTRUCTOR));
    let closure = crate::closure::js_closure_alloc(func_ptr, 2);
    crate::closure::closure_set_capture_word(closure, 0, leaked.as_ptr() as i64);
    crate::closure::closure_set_capture_word(closure, 1, leaked.len() as i64);
    crate::object::set_bound_native_closure_name(closure, &format!("get {name}"));
    crate::object::set_builtin_closure_length(closure as usize, 0);
    crate::value::js_nanbox_pointer(closure as i64)
}

fn perf_constructor_prototype(class_name: &str) -> f64 {
    let ctor = crate::object::bound_native_callable_export_value("perf_hooks", class_name);
    let ptr = crate::value::js_nanbox_get_pointer(ctor) as usize;
    crate::closure::closure_get_dynamic_prop(ptr, "prototype")
}

/// Link runtime-created perf objects through their built-in class hierarchy.
///
/// This is class-default wiring, not a user `Object.setPrototypeOf` override.
/// Before #9251, the loud setter's divergence bit was also interpreted as a
/// user-origin signal; method dispatch then treated the chain as user-replaced
/// and re-dispatched an already bound prototype method through
/// `js_native_call_method`,
/// recursing until the process exhausts its stack (#9281).
fn link_perf_class_default_prototype(obj: usize, proto_bits: u64) {
    crate::object::prototype_chain::object_link_class_default_prototype(obj, proto_bits);
}

/// Is `value` the realm's `Performance.prototype.now` closure (its compiled
/// entry is [`performance_methods::now`])?
pub(super) fn is_builtin_performance_now(value: crate::value::JSValue) -> bool {
    let bits = value.bits();
    if bits & !crate::value::POINTER_MASK != crate::value::POINTER_TAG {
        return false;
    }
    let ptr = (bits & crate::value::POINTER_MASK) as usize;
    let now: extern "C" fn(*const crate::closure::ClosureHeader, crate::closure::JsThis) -> f64 =
        performance_methods::now;
    crate::closure::is_closure_ptr(ptr)
        && unsafe { (*(ptr as *const crate::closure::ClosureHeader)).code() } == now as *const u8
}

pub(super) fn link_perf_prototype(value: f64, class_name: &str) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let prototype = scope.root_nanbox_f64(perf_constructor_prototype(class_name));
    let obj = crate::value::js_nanbox_get_pointer(value.get_nanbox_f64()) as usize;
    link_perf_class_default_prototype(obj, prototype.get_nanbox_f64().to_bits());
    value.get_nanbox_f64()
}

pub(crate) unsafe fn attach_perf_hooks_constructor(
    class_name: &str,
    constructor_value: f64,
    closure_addr: usize,
) {
    if !PERF_CONSTRUCTOR_NAMES.contains(&class_name) {
        return;
    }
    let _no_move = crate::gc::GcSuppressScope::new();
    let proto = crate::realm_decl! { birth crate::object::js_object_alloc(0, 0); realm { Performance.prototype, extends = EventTarget.prototype, members = { constructor; clearMarks, attrs = writable | enumerable | configurable; clearMeasures, attrs = writable | enumerable | configurable; clearResourceTimings, attrs = writable | enumerable | configurable; getEntries, attrs = writable | enumerable | configurable; getEntriesByName, attrs = writable | enumerable | configurable; getEntriesByType, attrs = writable | enumerable | configurable; mark, attrs = writable | enumerable | configurable; measure, attrs = writable | enumerable | configurable; now, attrs = writable | enumerable | configurable; setResourceTimingBufferSize, attrs = writable | enumerable | configurable; toJSON, attrs = writable | enumerable | configurable; eventLoopUtilization = ref(performance.eventLoopUtilization); markResourceTiming; timerify = ref(performance.timerify); timeOrigin = accessor(get = "Performance.prototype.timeOrigin.<get>"), attrs = enumerable | configurable; nodeTiming = accessor(get = "Performance.prototype.nodeTiming.<get>"); [Symbol.toStringTag] = "Performance"; }; PerformanceEntry.prototype, members = { constructor; name = accessor(get = "PerformanceEntry.prototype.name.<get>"), attrs = enumerable | configurable; entryType = accessor(get = "PerformanceEntry.prototype.entryType.<get>"), attrs = enumerable | configurable; startTime = accessor(get = "PerformanceEntry.prototype.startTime.<get>"), attrs = enumerable | configurable; duration = accessor(get = "PerformanceEntry.prototype.duration.<get>"), attrs = enumerable | configurable; toJSON, attrs = writable | enumerable | configurable; }; PerformanceMark.prototype, extends = PerformanceEntry.prototype, members = { constructor; detail = accessor(get = "PerformanceMark.prototype.detail.<get>"), attrs = enumerable | configurable; toJSON; [Symbol.toStringTag] = "PerformanceMark"; }; PerformanceMeasure.prototype, extends = PerformanceEntry.prototype, members = { constructor; detail = accessor(get = "PerformanceMeasure.prototype.detail.<get>"), attrs = enumerable | configurable; toJSON; [Symbol.toStringTag] = "PerformanceMeasure"; }; PerformanceObserver.prototype, members = { constructor; observe, attrs = writable | enumerable | configurable; disconnect, attrs = writable | enumerable | configurable; takeRecords, attrs = writable | enumerable | configurable; [Symbol.toStringTag] = "PerformanceObserver"; }; PerformanceObserverEntryList.prototype, members = { constructor; getEntries, attrs = writable | enumerable | configurable; getEntriesByType, attrs = writable | enumerable | configurable; getEntriesByName, attrs = writable | enumerable | configurable; [Symbol.toStringTag] = "PerformanceObserverEntryList"; }; PerformanceResourceTiming.prototype, extends = PerformanceEntry.prototype, members = { constructor; initiatorType = accessor(get = "PerformanceResourceTiming.prototype.initiatorType.<get>"), attrs = enumerable | configurable; workerStart = accessor(get = "PerformanceResourceTiming.prototype.workerStart.<get>"), attrs = enumerable | configurable; redirectStart = accessor(get = "PerformanceResourceTiming.prototype.redirectStart.<get>"), attrs = enumerable | configurable; redirectEnd = accessor(get = "PerformanceResourceTiming.prototype.redirectEnd.<get>"), attrs = enumerable | configurable; fetchStart = accessor(get = "PerformanceResourceTiming.prototype.fetchStart.<get>"), attrs = enumerable | configurable; domainLookupStart = accessor(get = "PerformanceResourceTiming.prototype.domainLookupStart.<get>"), attrs = enumerable | configurable; domainLookupEnd = accessor(get = "PerformanceResourceTiming.prototype.domainLookupEnd.<get>"), attrs = enumerable | configurable; connectStart = accessor(get = "PerformanceResourceTiming.prototype.connectStart.<get>"), attrs = enumerable | configurable; connectEnd = accessor(get = "PerformanceResourceTiming.prototype.connectEnd.<get>"), attrs = enumerable | configurable; secureConnectionStart = accessor(get = "PerformanceResourceTiming.prototype.secureConnectionStart.<get>"), attrs = enumerable | configurable; nextHopProtocol = accessor(get = "PerformanceResourceTiming.prototype.nextHopProtocol.<get>"), attrs = enumerable | configurable; requestStart = accessor(get = "PerformanceResourceTiming.prototype.requestStart.<get>"), attrs = enumerable | configurable; responseStart = accessor(get = "PerformanceResourceTiming.prototype.responseStart.<get>"), attrs = enumerable | configurable; responseEnd = accessor(get = "PerformanceResourceTiming.prototype.responseEnd.<get>"), attrs = enumerable | configurable; encodedBodySize = accessor(get = "PerformanceResourceTiming.prototype.encodedBodySize.<get>"), attrs = enumerable | configurable; decodedBodySize = accessor(get = "PerformanceResourceTiming.prototype.decodedBodySize.<get>"), attrs = enumerable | configurable; transferSize = accessor(get = "PerformanceResourceTiming.prototype.transferSize.<get>"), attrs = enumerable | configurable; deliveryType = accessor(get = "PerformanceResourceTiming.prototype.deliveryType.<get>"), attrs = enumerable | configurable; responseStatus = accessor(get = "PerformanceResourceTiming.prototype.responseStatus.<get>"), attrs = enumerable | configurable; toJSON, attrs = writable | enumerable | configurable; [Symbol.toStringTag] = "PerformanceResourceTiming"; }; } };
    if proto.is_null() {
        return;
    }

    // node: `class Performance extends EventTarget`: the prototype's parent is
    // `EventTarget.prototype`, born here with it (its first observation)
    // rather than at realm setup.
    if class_name == "Performance" {
        // proto is held raw across this call, which can birth EventTarget.prototype: sound only because _no_move (GcSuppressScope) spans the whole function.
        let target_proto = crate::object::builtin_prototype_value("EventTarget");
        if crate::value::JSValue::from_bits(target_proto.to_bits()).is_pointer() {
            crate::object::prototype_chain::object_set_static_prototype(
                proto as usize,
                target_proto.to_bits(),
            );
        }
    }
    let constructor_key = crate::string::js_string_from_bytes(b"constructor".as_ptr(), 11);
    crate::object::define_builtin_data_property(
        proto,
        constructor_key,
        constructor_value,
        "constructor".to_string(),
        crate::object::PropertyAttrs::new(true, false, true),
    );

    match class_name {
        "Performance" => {
            let methods: [(&str, *const crate::closure::JsFunctionInfo, u32, bool); 14] = [
                (
                    "clearMarks",
                    crate::fn_info!(#[realm(Performance.prototype.clearMarks, effects = { coerce(arg(0), ToPrimitive); returns(prim(undefined)) })] export crate::perf_hooks::prototypes::performance_methods::clear_marks, 1; with_declared(0), with_flags(crate::closure::FN_NON_CONSTRUCTOR)),
                    0,
                    true,
                ),
                (
                    "clearMeasures",
                    crate::fn_info!(#[realm(Performance.prototype.clearMeasures, effects = { coerce(arg(0), ToPrimitive); returns(prim(undefined)) })] export crate::perf_hooks::prototypes::performance_methods::clear_measures, 1; with_declared(0), with_flags(crate::closure::FN_NON_CONSTRUCTOR)),
                    0,
                    true,
                ),
                (
                    "clearResourceTimings",
                    crate::fn_info!(#[realm(Performance.prototype.clearResourceTimings)] export crate::perf_hooks::prototypes::performance_methods::clear_resource_timings, 0; with_declared(0), with_flags(crate::closure::FN_NON_CONSTRUCTOR)),
                    0,
                    true,
                ),
                (
                    "getEntries",
                    crate::fn_info!(#[realm(Performance.prototype.getEntries)] export crate::perf_hooks::prototypes::performance_methods::get_entries, 0; with_declared(0), with_flags(crate::closure::FN_NON_CONSTRUCTOR)),
                    0,
                    true,
                ),
                (
                    "getEntriesByName",
                    crate::fn_info!(#[realm(Performance.prototype.getEntriesByName)] export crate::perf_hooks::prototypes::performance_methods::get_entries_by_name, 2; with_declared(1), with_flags(crate::closure::FN_NON_CONSTRUCTOR)),
                    1,
                    true,
                ),
                (
                    "getEntriesByType",
                    crate::fn_info!(#[realm(Performance.prototype.getEntriesByType)] export crate::perf_hooks::prototypes::performance_methods::get_entries_by_type, 1; with_declared(1), with_flags(crate::closure::FN_NON_CONSTRUCTOR)),
                    1,
                    true,
                ),
                (
                    "mark",
                    crate::fn_info!(#[realm(Performance.prototype.mark, effects = { coerce(arg(0), ToPrimitive); reads(field(arg(1), detail), field(arg(1), startTime)); coerce(field(arg(1), startTime), ToPrimitive); escapes(field(arg(1), detail)); stores(fresh); returns(fresh(PerformanceMark.prototype, fields = {name: prim(str), entryType: prim(str), startTime: prim(num), duration: prim(num)})) }, births = [Date])] export crate::perf_hooks::prototypes::performance_methods::mark, 2; with_declared(1), with_flags(crate::closure::FN_NON_CONSTRUCTOR)),
                    1,
                    true,
                ),
                (
                    "measure",
                    crate::fn_info!(#[realm(Performance.prototype.measure, effects = { coerce(arg(0), ToPrimitive); reads(field(arg(1), start), field(arg(1), end), field(arg(1), duration), field(arg(1), detail)); coerce(arg(1), ToPrimitive); coerce(field(arg(1), start), ToPrimitive); coerce(field(arg(1), end), ToPrimitive); coerce(field(arg(1), duration), ToPrimitive); coerce(arg(2), ToPrimitive); escapes(field(arg(1), detail)); stores(fresh); returns(fresh(PerformanceMeasure.prototype, fields = {name: prim(str), entryType: prim(str), startTime: prim(num), duration: prim(num)})) }, births = [Date])] export crate::perf_hooks::prototypes::performance_methods::measure, 3; with_declared(1), with_flags(crate::closure::FN_NON_CONSTRUCTOR)),
                    1,
                    true,
                ),
                ("now", crate::fn_info!(#[realm(Performance.prototype.now, effects = { returns(prim(num)) })] export crate::perf_hooks::prototypes::performance_methods::now, 0; with_declared(0), with_flags(crate::closure::FN_NON_CONSTRUCTOR)), 0, true),
                (
                    "setResourceTimingBufferSize",
                    crate::fn_info!(#[realm(Performance.prototype.setResourceTimingBufferSize)] export crate::perf_hooks::prototypes::performance_methods::set_resource_timing_buffer_size, 1; with_declared(1), with_flags(crate::closure::FN_NON_CONSTRUCTOR)),
                    1,
                    true,
                ),
                (
                    "toJSON",
                    crate::fn_info!(#[realm(Performance.prototype.toJSON, effects = { stores(fresh); returns(fresh(Object.prototype)) })] export crate::perf_hooks::prototypes::performance_methods::to_json, 0; with_declared(0), with_flags(crate::closure::FN_NON_CONSTRUCTOR)),
                    0,
                    true,
                ),
                ("eventLoopUtilization", std::ptr::null(), 2, false),
                (
                    "markResourceTiming",
                    crate::fn_info!(#[realm(Performance.prototype.markResourceTiming, constructible = true)] export crate::perf_hooks::prototypes::performance_methods::mark_resource_timing, 8; with_declared(7)),
                    7,
                    false,
                ),
                ("timerify", std::ptr::null(), 1, false),
            ];
            // The two aliases below run through the perf_hooks dispatch
            // bucket. A program that calls them on the global `performance`
            // names no perf_hooks module, so codegen installs no bucket for
            // it: arm it here, with the object whose members need it.
            crate::object::js_nm_install_perf();
            for (method, thunk, arity, enumerable) in methods {
                // These two aliases intentionally share the module export's
                // canonical closure identity; all other prototype methods
                // stay receiver-aware thunks.
                let value = if thunk.is_null() {
                    crate::object::bound_native_callable_export_value("perf_hooks", method)
                } else {
                    perf_method_value(thunk, method, arity)
                };
                install_perf_method(proto, method, value, enumerable);
            }
            let getter = perf_method_value(
                crate::fn_info!(#[realm("Performance.prototype.timeOrigin.<get>", effects = { returns(prim(num)) })] export crate::perf_hooks::prototypes::perf_time_origin_getter_thunk, 0; with_name("get timeOrigin"), with_declared(0), with_flags(crate::closure::FN_NON_CONSTRUCTOR)),
                "get timeOrigin",
                0,
            );
            install_perf_getter(proto, "timeOrigin", getter, true);
            // Node's nodeTiming is a data property; an accessor keeps the entry
            // from being born with the prototype, which the global populator
            // builds for programs whose realm never reaches the entry's layouts.
            let getter = perf_method_value(
                crate::fn_info!(#[realm("Performance.prototype.nodeTiming.<get>", effects = { stores(fresh); returns(fresh(PerformanceEntry.prototype, fields = {name: prim(str), entryType: prim(str), startTime: prim(num), duration: prim(num), nodeStart: prim(num), v8Start: prim(num), bootstrapComplete: prim(num), environment: prim(num), loopStart: prim(num), loopExit: prim(num), idleTime: prim(num), uvMetricsInfo: fresh(Object.prototype, fields = {loopCount: prim(num), events: prim(num), eventsWaiting: prim(num)})})) })] export crate::perf_hooks::prototypes::perf_node_timing_getter_thunk, 0; with_name("get nodeTiming"), with_declared(0), with_flags(crate::closure::FN_NON_CONSTRUCTOR)),
                "get nodeTiming",
                0,
            );
            install_perf_getter(proto, "nodeTiming", getter, false);
            install_perf_to_string_tag(proto, "Performance");
        }
        "PerformanceEntry" => {
            for field in ["name", "entryType", "startTime", "duration"] {
                let getter = perf_field_getter(field);
                install_perf_getter(proto, field, getter, true);
            }
            let to_json = perf_method_value(
                crate::fn_info!(#[realm(realm_decl! { PerformanceEntry.prototype.toJSON; PerformanceMark.prototype.toJSON; PerformanceMeasure.prototype.toJSON; PerformanceResourceTiming.prototype.toJSON; })] export crate::perf_hooks::prototypes::perf_entry_to_json_thunk, 0; with_declared(0), with_flags(crate::closure::FN_NON_CONSTRUCTOR)),
                "toJSON",
                0,
            );
            install_perf_method(proto, "toJSON", to_json, true);
        }
        "PerformanceMark" | "PerformanceMeasure" => {
            let base = perf_constructor_prototype("PerformanceEntry");
            link_perf_class_default_prototype(proto as usize, base.to_bits());
            let getter = perf_field_getter("detail");
            install_perf_getter(proto, "detail", getter, true);
            let to_json = perf_method_value(
                crate::fn_info!(perf_entry_to_json_thunk, 0; with_declared(0)),
                "toJSON",
                0,
            );
            install_perf_method(proto, "toJSON", to_json, false);
            install_perf_to_string_tag(proto, class_name);
        }
        "PerformanceObserver" => {
            install_perf_method(
                proto,
                "observe",
                perf_method_value(
                    crate::fn_info!(#[realm(PerformanceObserver.prototype.observe)] export crate::perf_hooks::prototypes::perf_observer_observe_thunk, 1; with_declared(1), with_flags(crate::closure::FN_NON_CONSTRUCTOR)),
                    "observe",
                    1,
                ),
                true,
            );
            install_perf_method(
                proto,
                "disconnect",
                perf_method_value(
                    crate::fn_info!(#[realm(PerformanceObserver.prototype.disconnect)] export crate::perf_hooks::prototypes::perf_observer_disconnect_thunk, 0; with_declared(0), with_flags(crate::closure::FN_NON_CONSTRUCTOR)),
                    "disconnect",
                    0,
                ),
                true,
            );
            install_perf_method(
                proto,
                "takeRecords",
                perf_method_value(
                    crate::fn_info!(#[realm(PerformanceObserver.prototype.takeRecords)] export crate::perf_hooks::prototypes::perf_observer_take_records_thunk, 0; with_declared(0), with_flags(crate::closure::FN_NON_CONSTRUCTOR)),
                    "takeRecords",
                    0,
                ),
                true,
            );
            install_perf_to_string_tag(proto, class_name);
        }
        "PerformanceObserverEntryList" => {
            install_perf_method(
                proto,
                "getEntries",
                perf_method_value(
                    crate::fn_info!(#[realm(PerformanceObserverEntryList.prototype.getEntries)] export crate::perf_hooks::prototypes::perf_list_get_entries_thunk, 0; with_declared(0), with_flags(crate::closure::FN_NON_CONSTRUCTOR)),
                    "getEntries",
                    0,
                ),
                true,
            );
            install_perf_method(
                proto,
                "getEntriesByType",
                perf_method_value(
                    crate::fn_info!(#[realm(PerformanceObserverEntryList.prototype.getEntriesByType)] export crate::perf_hooks::prototypes::perf_list_get_by_type_thunk, 1; with_declared(1), with_flags(crate::closure::FN_NON_CONSTRUCTOR)),
                    "getEntriesByType",
                    1,
                ),
                true,
            );
            install_perf_method(
                proto,
                "getEntriesByName",
                perf_method_value(
                    crate::fn_info!(#[realm(PerformanceObserverEntryList.prototype.getEntriesByName)] export crate::perf_hooks::prototypes::perf_list_get_by_name_thunk, 1; with_declared(1), with_flags(crate::closure::FN_NON_CONSTRUCTOR)),
                    "getEntriesByName",
                    1,
                ),
                true,
            );
            install_perf_to_string_tag(proto, class_name);
        }
        "PerformanceResourceTiming" => {
            let base = perf_constructor_prototype("PerformanceEntry");
            link_perf_class_default_prototype(proto as usize, base.to_bits());
            for field in [
                "initiatorType",
                "workerStart",
                "redirectStart",
                "redirectEnd",
                "fetchStart",
                "domainLookupStart",
                "domainLookupEnd",
                "connectStart",
                "connectEnd",
                "secureConnectionStart",
                "nextHopProtocol",
                "requestStart",
                "responseStart",
                "responseEnd",
                "encodedBodySize",
                "decodedBodySize",
                "transferSize",
                "deliveryType",
                "responseStatus",
            ] {
                let getter = perf_field_getter(field);
                install_perf_getter(proto, field, getter, true);
            }
            let to_json = perf_method_value(
                crate::fn_info!(perf_entry_to_json_thunk, 0; with_declared(0)),
                "toJSON",
                0,
            );
            install_perf_method(proto, "toJSON", to_json, true);
            install_perf_to_string_tag(proto, class_name);
        }
        _ => {}
    }

    let proto_value = crate::value::js_nanbox_pointer(proto as i64);
    crate::closure::closure_set_dynamic_prop(closure_addr, "prototype", proto_value);
    crate::object::set_builtin_property_attrs(
        closure_addr,
        "prototype".to_string(),
        crate::object::PropertyAttrs::new(false, false, false),
    );

    if class_name == "PerformanceObserver" {
        let getter = perf_method_value(
            crate::fn_info!(#[realm("PerformanceObserver.supportedEntryTypes.<get>")] export crate::perf_hooks::prototypes::perf_supported_entry_types_getter_thunk, 0; with_name("get supportedEntryTypes"), with_declared(0), with_flags(crate::closure::FN_NON_CONSTRUCTOR)),
            "get supportedEntryTypes",
            0,
        );
        crate::closure::closure_set_dynamic_prop(
            closure_addr,
            "supportedEntryTypes",
            f64::from_bits(crate::value::TAG_UNDEFINED),
        );
        crate::object::set_builtin_accessor_descriptor(
            closure_addr,
            "supportedEntryTypes".to_string(),
            crate::object::AccessorDescriptor {
                get: getter.to_bits(),
                set: 0,
            },
            crate::object::PropertyAttrs::new(true, false, true),
        );
    }
}

#[cfg(test)]
mod tests;
