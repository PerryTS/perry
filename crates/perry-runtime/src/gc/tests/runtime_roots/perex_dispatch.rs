//! RegExpExec witnesses through JS callbacks, proxies and actual moving GC.
use super::*;
use crate::object::ObjectHeader;
use crate::regex::perex_dispatch as dispatch;
use crate::regex::perex_memory::MemoryBudget;
use crate::regex::perex_runtime::EngineError;
use crate::regex::{RegExpHeader, perex_api as api};
use crate::string::StringHeader;
use crate::value::{TAG_NULL, TAG_UNDEFINED, js_nanbox_pointer, js_nanbox_string};
use perex::Budget;

thread_local! { static ORDER: Cell<u32> = const { Cell::new(0) }; }

fn text<'s>(scope: &'s RuntimeHandleScope, value: &[u8]) -> RuntimeHandle<'s> {
    scope.root_string_ptr(crate::string::js_string_from_bytes(
        value.as_ptr(),
        value.len() as u32,
    ))
}
fn object<'s>(scope: &'s RuntimeHandleScope) -> RuntimeHandle<'s> {
    scope.root_nanbox_f64(js_nanbox_pointer(
        crate::object::js_object_alloc(0, 4) as i64
    ))
}
fn regex<'s>(scope: &'s RuntimeHandleScope) -> RuntimeHandle<'s> {
    let source = text(scope, b"NEVER");
    let flags = text(scope, b"");
    let re = source.with_const_ptr(|source| {
        flags.with_const_ptr(|flags| crate::regex::js_regexp_new(source, flags))
    });
    scope.root_nanbox_f64(js_nanbox_pointer(re as i64))
}
/// A function object running the body `info` describes (its declared arity
/// included).
fn function<'s>(
    scope: &'s RuntimeHandleScope,
    info: *const crate::closure::JsFunctionInfo,
) -> RuntimeHandle<'s> {
    scope.root_nanbox_f64(js_nanbox_pointer(
        crate::closure::js_closure_alloc_singleton(info) as i64,
    ))
}
fn put(owner: &RuntimeHandle<'_>, name: &[u8], value: &RuntimeHandle<'_>) {
    let key = crate::string::canonical_key(name);
    crate::object::own_override::as_builtin_definition(|| {
        crate::object::js_object_set_field_by_name(
            crate::value::js_nanbox_get_pointer(owner.get_nanbox_f64()) as *mut ObjectHeader,
            key,
            value.get_nanbox_f64(),
        )
    });
}
fn getter(owner: &RuntimeHandle<'_>, method: &RuntimeHandle<'_>) {
    getter_named(owner, b"exec", method);
}
fn getter_named(owner: &RuntimeHandle<'_>, name: &[u8], method: &RuntimeHandle<'_>) {
    // DefineProperty publishes both an own key and its descriptor. The raw
    // descriptor-table setter alone does not create an object property.
    let scope = RuntimeHandleScope::new();
    let undefined = scope.root_nanbox_f64(f64::from_bits(TAG_UNDEFINED));
    put(owner, name, &undefined);
    crate::object::set_accessor_descriptor(
        crate::value::js_nanbox_get_pointer(owner.get_nanbox_f64()) as usize,
        std::str::from_utf8(name).unwrap().to_string(),
        crate::object::AccessorDescriptor {
            get: method.get_nanbox_f64().to_bits(),
            set: 0,
        },
    );
}
fn test(receiver: &RuntimeHandle<'_>, input: &RuntimeHandle<'_>) -> bool {
    let raw = crate::value::js_nanbox_get_pointer(receiver.get_nanbox_f64()) as *const RegExpHeader;
    input.with_const_ptr(|input| crate::regex::js_regexp_test(raw, input)) != 0
}

extern "C" fn return_this(
    _: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    _: f64,
) -> f64 {
    this.as_f64()
}
extern "C" fn return_null(
    _: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    _: f64,
) -> f64 {
    f64::from_bits(TAG_NULL)
}
extern "C" fn read_answer(
    _: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    _: f64,
) -> f64 {
    let scope = RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(this.as_f64());
    api::finish(dispatch::get(&receiver, b"answer"))
}
extern "C" fn collect_and_echo(
    _: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    arg: f64,
) -> f64 {
    let scope = RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(this.as_f64());
    let argument = scope.root_nanbox_f64(arg);
    gc_collect_minor();
    put(&receiver, b"seen", &argument);
    receiver.get_nanbox_f64()
}
extern "C" fn collecting_getter(
    _: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    gc_collect_minor();
    let fp = crate::fn_info!(collect_and_echo, 1; with_declared(1));
    js_nanbox_pointer(crate::closure::js_closure_alloc_singleton(fp) as i64)
}
extern "C" fn collect_missing_apply(
    _: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    gc_collect_minor();
    f64::from_bits(TAG_UNDEFINED)
}
extern "C" fn echo_apply(
    _: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    _target: f64,
    receiver: f64,
    args: f64,
) -> f64 {
    let scope = RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(receiver);
    let args = scope.root_nanbox_f64(args);
    gc_collect_minor();
    let value = crate::array::js_array_get_f64(
        crate::value::js_nanbox_get_pointer(args.get_nanbox_f64())
            as *const crate::array::ArrayHeader,
        0,
    );
    let value = scope.root_nanbox_f64(value);
    put(&receiver, b"seen", &value);
    receiver.get_nanbox_f64()
}
extern "C" fn throw_exec(
    _: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    _: f64,
) -> f64 {
    gc_collect_minor();
    crate::exception::test_throw(843.0)
}
extern "C" fn throw_getter(
    _: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    gc_collect_minor();
    crate::exception::test_throw(844.0)
}
extern "C" fn ordered_string(
    _: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    ORDER.with(|n| n.set(n.get() * 10 + 1));
    js_nanbox_string(crate::string::js_string_from_bytes(b"x".as_ptr(), 1) as i64)
}
extern "C" fn ordered_exec(
    _: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    _: f64,
) -> f64 {
    ORDER.with(|n| n.set(n.get() * 10 + 3));
    js_nanbox_pointer(crate::array::js_array_alloc(0) as i64)
}
extern "C" fn ordered_getter(
    _: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    ORDER.with(|n| n.set(n.get() * 10 + 2));
    let fp = crate::fn_info!(ordered_exec, 1; with_declared(1));
    js_nanbox_pointer(crate::closure::js_closure_alloc_singleton(fp) as i64)
}

#[test]
fn perex_dispatch_public_test_honors_exec_and_noncallable_fallback() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    super::perex_public::register_host_roots();
    let scope = RuntimeHandleScope::new();
    let re = regex(&scope);
    let subject = text(&scope, b"x");
    assert!(crate::object::regex_proto_thunks::is_builtin_regexp_exec(
        api::finish(dispatch::get(&re, b"exec"))
    ));
    let yes = function(&scope, crate::fn_info!(return_this, 1; with_declared(1)));
    let no = function(&scope, crate::fn_info!(return_null, 1; with_declared(1)));
    put(&re, b"exec", &yes);
    assert!(
        test(&re, &subject),
        "override must run despite incompatible builtin pattern"
    );
    put(&re, b"exec", &no);
    assert!(!test(&re, &subject));
    let noncallable = object(&scope);
    put(&re, b"exec", &noncallable);
    assert!(!test(&re, &subject));
    let matched = text(&scope, b"NEVER");
    assert!(
        test(&re, &matched),
        "noncallable exec falls back to the Perex program"
    );
    assert!(
        crate::regex::test_original_strings_and_program(crate::value::js_nanbox_get_pointer(
            re.get_nanbox_f64()
        ) as *const RegExpHeader)
        .2
    );
}

#[test]
fn perex_dispatch_generic_prototype_test_coerces_before_getting_exec() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    super::perex_public::register_host_roots();
    let scope = RuntimeHandleScope::new();
    let receiver = object(&scope);
    let argument = object(&scope);
    let stringer = function(&scope, crate::fn_info!(ordered_string, 0; with_declared(0)));
    put(&argument, b"toString", &stringer);
    let get = function(&scope, crate::fn_info!(ordered_getter, 0; with_declared(0)));
    getter(&receiver, &get);
    let method = scope.root_nanbox_f64(crate::collection_iter::builtin_prototype_method(
        "RegExp", "test",
    ));
    assert!(crate::proxy_hooks::proxy_wraps_callable(
        method.get_nanbox_f64()
    ));
    ORDER.with(|n| n.set(0));
    let args = [argument.get_nanbox_f64()];
    let result = crate::exception::catch_js_throw(|| unsafe {
        crate::closure::native_call_value_this(
            method.get_nanbox_f64(),
            crate::closure::JsThis::from_f64(receiver.get_nanbox_f64()),
            args.as_ptr(),
            1,
        )
    });
    assert_eq!(result.unwrap().to_bits(), crate::value::TAG_TRUE);
    assert_eq!(ORDER.with(Cell::get), 123);
    ORDER.with(|n| n.set(0));
    assert!(matches!(
        dispatch::test_value(
            crate::closure::plain_call_receiver(),
            1.0,
            argument.get_nanbox_f64()
        ),
        Err(EngineError::Type(_))
    ));
    assert_eq!(
        ORDER.with(Cell::get),
        0,
        "object requirement precedes ToString"
    );
}

#[test]
fn perex_dispatch_getter_and_callback_reacquire_original_input_after_gc() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _scan = ConservativeScanDisabledGuard::new();
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _force = ForcedEvacuationTestGuard::on();
    super::perex_public::register_host_roots();
    let scope = RuntimeHandleScope::new();
    let receiver = object(&scope);
    let input = text(&scope, b"\xed\xa0\x80-original");
    let before = handle_address::<StringHeader>(&input);
    let method = function(
        &scope,
        crate::fn_info!(collecting_getter, 0; with_declared(0)),
    );
    getter(&receiver, &method);
    let roots = RuntimeHandleScope::active_len_for_tests();
    let result = api::finish(dispatch::execute(
        &receiver,
        &input,
        true,
        &mut Budget::new(api::WORK),
        &MemoryBudget::new(api::SCRATCH_BYTES),
        &mut crate::regex::perex_runtime::poll,
        None,
    ))
    .unwrap()
    .object();
    assert_eq!(result.to_bits(), receiver.get_nanbox_f64().to_bits());
    assert_eq!(RuntimeHandleScope::active_len_for_tests(), roots);
    assert!(
        crate::gc::kept_in_place(handle_address::<StringHeader>(&input), before),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert_eq!(
        api::finish(dispatch::get(&receiver, b"seen")).to_bits(),
        handle_string_value(&input).to_bits()
    );
}

#[test]
fn perex_dispatch_actual_throws_restore_this_roots_and_accounting() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _scan = ConservativeScanDisabledGuard::new();
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _force = ForcedEvacuationTestGuard::on();
    super::perex_public::register_host_roots();
    for (mode, expected) in [(0, 843.0), (1, 844.0), (2, 843.0)] {
        let scope = RuntimeHandleScope::new();
        let receiver = object(&scope);
        let input = text(&scope, b"young-input");
        let before = handle_address::<StringHeader>(&input);
        let is_getter = mode == 1;
        let fp = if is_getter {
            crate::fn_info!(throw_getter, 0; with_declared(0))
        } else {
            crate::fn_info!(throw_exec, 1; with_declared(1))
        };
        let method = function(&scope, fp);
        if mode == 2 {
            let handler = object(&scope);
            let proxy = scope.root_nanbox_f64(crate::proxy_hooks::proxy_new(
                method.get_nanbox_f64(),
                handler.get_nanbox_f64(),
            ));
            put(&receiver, b"exec", &proxy);
        } else if is_getter {
            getter(&receiver, &method);
        } else {
            put(&receiver, b"exec", &method);
        }
        let roots = RuntimeHandleScope::active_len_for_tests();
        let live = external_side_live_bytes();
        let result =
            crate::exception::catch_js_throw(|| {
                api::finish(input.with_const_ptr(|input| {
                    dispatch::test_string(receiver.get_nanbox_f64(), input)
                }))
            });
        assert_eq!(result.unwrap_err(), expected);
        assert!(
            crate::gc::kept_in_place(handle_address::<StringHeader>(&input), before),
            "page heap: the value must name the same cell after the call, and a collection must have reached it"
        );
        assert_eq!(RuntimeHandleScope::active_len_for_tests(), roots);
        assert_eq!(external_side_live_bytes(), live);
    }
}

#[test]
fn perex_dispatch_validates_override_results_and_keeps_one_work_allowance() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    super::perex_public::register_host_roots();
    let scope = RuntimeHandleScope::new();
    let receiver = object(&scope);
    let input = text(&scope, b"x");
    let method = function(&scope, crate::fn_info!(read_answer, 1; with_declared(1)));
    put(&receiver, b"exec", &method);
    for value in [
        1.0,
        f64::from_bits(TAG_UNDEFINED),
        f64::from_bits(crate::value::TAG_TRUE),
        handle_string_value(&input),
    ] {
        let value = scope.root_nanbox_f64(value);
        put(&receiver, b"answer", &value);
        assert!(matches!(
            input.with_const_ptr(|input| dispatch::test_string(receiver.get_nanbox_f64(), input)),
            Err(EngineError::Type(_))
        ));
    }
    let null = scope.root_nanbox_f64(f64::from_bits(TAG_NULL));
    put(&receiver, b"answer", &null);
    assert!(!api::finish(input.with_const_ptr(|input| {
        dispatch::test_string(receiver.get_nanbox_f64(), input)
    })));
    put(&receiver, b"answer", &method); // functions are valid objects too
    let memory = MemoryBudget::new(api::SCRATCH_BYTES);
    let mut budget = Budget::new(3);
    for expected in [2, 1, 0] {
        assert!(
            api::finish(dispatch::execute(
                &receiver,
                &input,
                false,
                &mut budget,
                &memory,
                &mut crate::regex::perex_runtime::poll,
                None,
            ))
            .is_some()
        );
        assert_eq!(budget.remaining(), expected);
    }
    assert!(matches!(
        dispatch::execute(
            &receiver,
            &input,
            false,
            &mut budget,
            &memory,
            &mut crate::regex::perex_runtime::poll,
            None,
        ),
        Err(EngineError::Execution(
            perex::executor::ExecError::WorkLimit
        ))
    ));
}

#[test]
fn perex_dispatch_callable_proxy_keeps_receiver_and_noncallable_proxy_falls_back() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _scan = ConservativeScanDisabledGuard::new();
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _force = ForcedEvacuationTestGuard::on();
    super::perex_public::register_host_roots();
    let scope = RuntimeHandleScope::new();
    let receiver = object(&scope);
    let input = text(&scope, b"original-proxy-input");
    let before = handle_address::<StringHeader>(&input);
    let function = function(
        &scope,
        crate::fn_info!(collect_and_echo, 1; with_declared(1)),
    );
    let handler = object(&scope);
    let proxy = scope.root_nanbox_f64(crate::proxy_hooks::proxy_new(
        function.get_nanbox_f64(),
        handler.get_nanbox_f64(),
    ));
    put(&receiver, b"exec", &proxy);
    assert!(api::finish(input.with_const_ptr(|input| {
        dispatch::test_string(receiver.get_nanbox_f64(), input)
    })));
    assert!(
        crate::gc::kept_in_place(handle_address::<StringHeader>(&input), before),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert_eq!(
        api::finish(dispatch::get(&receiver, b"seen")).to_bits(),
        handle_string_value(&input).to_bits()
    );
    let re = regex(&scope);
    let target = object(&scope);
    let noncallable = scope.root_nanbox_f64(crate::proxy_hooks::proxy_new(
        target.get_nanbox_f64(),
        handler.get_nanbox_f64(),
    ));
    put(&re, b"exec", &noncallable);
    let input = text(&scope, b"NEVER");
    assert!(test(&re, &input));
    crate::proxy_hooks::proxy_revoke(proxy.get_nanbox_f64());
    assert!(
        crate::exception::catch_js_throw(|| api::finish(
            input.with_const_ptr(|input| dispatch::test_string(receiver.get_nanbox_f64(), input))
        ))
        .is_err(),
        "revoked callable proxies must throw, not fall back"
    );
}

#[test]
fn perex_dispatch_proxy_apply_getter_and_nested_trap_survive_movement() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _scan = ConservativeScanDisabledGuard::new();
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _force = ForcedEvacuationTestGuard::on();
    super::perex_public::register_host_roots();
    for nested_trap in [false, true] {
        let scope = RuntimeHandleScope::new();
        let receiver = object(&scope);
        let input = text(&scope, b"original-apply-input");
        let before = handle_address::<StringHeader>(&input);
        let target = function(
            &scope,
            crate::fn_info!(collect_and_echo, 1; with_declared(1)),
        );
        let handler = object(&scope);
        if nested_trap {
            let trap = function(&scope, crate::fn_info!(echo_apply, 3; with_declared(3)));
            let inner_handler = object(&scope);
            let inner = scope.root_nanbox_f64(crate::proxy_hooks::proxy_new(
                trap.get_nanbox_f64(),
                inner_handler.get_nanbox_f64(),
            ));
            put(&handler, b"apply", &inner);
        } else {
            let get = function(
                &scope,
                crate::fn_info!(collect_missing_apply, 0; with_declared(0)),
            );
            getter_named(&handler, b"apply", &get);
        }
        let proxy = scope.root_nanbox_f64(crate::proxy_hooks::proxy_new(
            target.get_nanbox_f64(),
            handler.get_nanbox_f64(),
        ));
        put(&receiver, b"exec", &proxy);
        assert!(api::finish(input.with_const_ptr(|input| {
            dispatch::test_string(receiver.get_nanbox_f64(), input)
        })));
        assert!(
            crate::gc::kept_in_place(handle_address::<StringHeader>(&input), before),
            "page heap: the value must name the same cell after the call, and a collection must have reached it"
        );
        assert_eq!(
            api::finish(dispatch::get(&receiver, b"seen")).to_bits(),
            handle_string_value(&input).to_bits()
        );
    }
}

#[test]
fn perex_dispatch_skips_the_exec_lookup_only_when_nothing_can_observe_it() {
    if !crate::object::method_site::run_with_fresh_worker_gate(
        "gc::tests::runtime_roots::perex_dispatch::perex_dispatch_skips_the_exec_lookup_only_when_nothing_can_observe_it",
    ) {
        return;
    }
    // The guard holds the global side-table lock, which the prototype edits
    // below need; taking it again here would deadlock.
    let _guard = CopyingNurseryTestGuard::new(0);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    super::perex_public::register_host_roots();
    let scope = RuntimeHandleScope::new();
    let miss = text(&scope, b"x");
    let hit = text(&scope, b"NEVER");
    let lookups = || dispatch::EXEC_LOOKUPS.with(Cell::get);
    let yes = function(&scope, crate::fn_info!(return_this, 1; with_declared(1)));

    // Untouched: the builtin runs with no lookup, and still answers. The
    // realm records RegExp.prototype's canonical site on first use, so the
    // first call on a thread may take the lookup; none after it does.
    let plain = regex(&scope);
    assert!(!test(&plain, &miss));
    let before = lookups();
    for _ in 0..10 {
        assert!(!test(&plain, &miss));
        assert!(test(&plain, &hit));
    }
    assert_eq!(
        lookups(),
        before,
        "an untouched RegExp needs no exec lookup"
    );

    // An own exec is found by the lookup, and runs.
    let own = regex(&scope);
    put(&own, b"exec", &yes);
    let before = lookups();
    assert!(test(&own, &miss), "an own exec override must run");
    assert!(lookups() > before);

    // A reparented RegExp resolves exec on its new prototype.
    let reparented = regex(&scope);
    let parent = object(&scope);
    put(&parent, b"exec", &yes);
    assert_eq!(
        crate::object::own_override::as_builtin_definition(|| {
            crate::proxy::js_reflect_set_prototype_of(
                reparented.get_nanbox_f64(),
                parent.get_nanbox_f64(),
            )
        })
        .to_bits(),
        crate::value::TAG_TRUE
    );
    let before = lookups();
    assert!(
        test(&reparented, &miss),
        "the new prototype's exec must run"
    );
    assert!(lookups() > before);
}

#[test]
fn perex_boxed_heap_string_test_roots_input_across_collecting_exec_getter() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _scan = ConservativeScanDisabledGuard::new();
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _force = ForcedEvacuationTestGuard::on();
    super::perex_public::register_host_roots();
    let scope = RuntimeHandleScope::new();
    let receiver = object(&scope);
    let input = text(&scope, b"\xed\xa0\x80-original");
    let before = handle_address::<StringHeader>(&input);
    let method = function(
        &scope,
        crate::fn_info!(collecting_getter, 0; with_declared(0)),
    );
    getter(&receiver, &method);
    let roots = RuntimeHandleScope::active_len_for_tests();
    assert!(api::finish(dispatch::test_value(
        crate::closure::plain_call_receiver(),
        receiver.get_nanbox_f64(),
        handle_string_value(&input),
    )));
    assert_eq!(RuntimeHandleScope::active_len_for_tests(), roots);
    assert!(
        crate::gc::kept_in_place(handle_address::<StringHeader>(&input), before),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert_eq!(
        api::finish(dispatch::get(&receiver, b"seen")).to_bits(),
        handle_string_value(&input).to_bits()
    );
}

#[test]
fn perex_boxed_short_string_test_roots_materialization_across_collecting_exec_getter() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _scan = ConservativeScanDisabledGuard::new();
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _force = ForcedEvacuationTestGuard::on();
    super::perex_public::register_host_roots();
    let scope = RuntimeHandleScope::new();
    let receiver = object(&scope);
    let method = function(
        &scope,
        crate::fn_info!(collecting_getter, 0; with_declared(0)),
    );
    getter(&receiver, &method);
    let roots = RuntimeHandleScope::active_len_for_tests();
    let short = crate::value::JSValue::short_string_unchecked(b"x\0y");
    assert!(api::finish(dispatch::test_value(
        crate::closure::plain_call_receiver(),
        receiver.get_nanbox_f64(),
        f64::from_bits(short.bits()),
    )));
    assert_eq!(RuntimeHandleScope::active_len_for_tests(), roots);
    let seen = scope.root_nanbox_f64(api::finish(dispatch::get(&receiver, b"seen")));
    let value = crate::value::JSValue::from_bits(seen.get_nanbox_f64().to_bits());
    assert!(value.is_string());
    assert_eq!(
        crate::regex::string_as_bytes(value.as_string_ptr()),
        b"x\0y"
    );
}
