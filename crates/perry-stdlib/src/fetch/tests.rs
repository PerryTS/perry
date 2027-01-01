use super::*;

#[test]
fn fetch_json_preserves_document_key_order() {
    let _band = crate::fetch::handle_band_test_lock();
    let source = br#"{"title":"t","permission":[],"zeta":1,"10":"ten","2":"two"}"#;
    let parsed = unsafe { parse_json_body(source) }.expect("valid JSON body");
    let output =
        unsafe { perry_runtime::json::js_json_stringify(f64::from_bits(parsed.bits()), 0) };
    assert!(!output.is_null());
    let output = unsafe { perry_ffi::JsString::from_raw(output.cast::<perry_ffi::StringHeader>()) };
    let bytes = perry_ffi::read_bytes(output).expect("JSON.stringify returned a string");
    assert_eq!(
        bytes,
        br#"{"2":"two","10":"ten","title":"t","permission":[],"zeta":1}"#
    );
}

/// A `RequestInit` that carries a mode is not by itself evidence the mode is
/// honoured. This pins the engine translation, whose three arms are easy to
/// swap silently.
#[test]
fn fetch_redirect_mode_maps_onto_the_engines_redirect_mode() {
    let _band = crate::fetch::handle_band_test_lock();
    use turnloop_http::client::RedirectMode;

    assert_eq!(
        turnloop_bridge::engine_redirect(FetchRedirectMode::Follow),
        RedirectMode::Follow
    );
    assert_eq!(
        turnloop_bridge::engine_redirect(FetchRedirectMode::Manual),
        RedirectMode::Manual
    );
    assert_eq!(
        turnloop_bridge::engine_redirect(FetchRedirectMode::Error),
        RedirectMode::Error
    );
}

/// A body or an abort reason can be stored before the thread's first Request,
/// Response or Headers, whose id would register the scanner that visits it.
#[test]
fn a_value_stored_before_the_first_handle_has_a_scanner() {
    let stores: [fn(); 3] = [
        || set_pending_fetch_body_stream(1.5),
        || set_pending_fetch_body_iterable(1.5),
        abort_bridge::store_reason_for_test,
    ];
    for (index, store) in stores.into_iter().enumerate() {
        let (before, after) = std::thread::spawn(move || {
            let before = perry_runtime::gc::gc_named_ffi_mutable_root_scanner_count();
            store();
            let after = perry_runtime::gc::gc_named_ffi_mutable_root_scanner_count();
            (before, after)
        })
        .join()
        .expect("store thread panicked");
        assert_eq!((before, after), (0, 1), "store {index}");
    }
}

/// #8546: Coop hosts each in-process deployment on its own dedicated Perry
/// thread. The Fetch scanner registry is thread-local, so a process-global
/// registration latch makes the first Next application safe and leaves the
/// second application's Request / Headers roots invisible to its collector.
///
/// Run the two applications sequentially so this test deterministically fails
/// with the old `Once`: app 1 consumes the process-global latch, then app 2
/// starts with an empty thread-local scanner registry and cannot register.
#[test]
fn fetch_root_scanner_registers_for_each_application_thread() {
    let _band = crate::fetch::handle_band_test_lock();
    for application in 1..=2 {
        let (before, after_first, after_second) = std::thread::spawn(|| {
            let before = perry_runtime::gc::gc_named_ffi_mutable_root_scanner_count();
            gc::ensure_gc_registered();
            let after_first = perry_runtime::gc::gc_named_ffi_mutable_root_scanner_count();
            gc::ensure_gc_registered();
            let after_second = perry_runtime::gc::gc_named_ffi_mutable_root_scanner_count();
            (before, after_first, after_second)
        })
        .join()
        .expect("application thread panicked");

        assert_eq!(
            before, 0,
            "application {application} must start with its own empty scanner registry"
        );
        assert_eq!(
            after_first, 1,
            "application {application} did not install the Fetch root scanner"
        );
        assert_eq!(
            after_second, 1,
            "application {application} registered the Fetch root scanner twice"
        );
    }
}

#[test]
fn fetch_handle_ids_use_high_small_handle_range() {
    let _band = crate::fetch::handle_band_test_lock();
    use perry_runtime::value::addr_class;
    const { assert!(FETCH_HANDLE_ID_START >= addr_class::COMMON_HANDLE_BAND_END) };
    const { assert!(FETCH_HANDLE_ID_END <= addr_class::HANDLE_BAND_MAX) };

    let native_id = crate::common::register_handle("native-request-marker".to_string());
    let id = alloc_fetch_handle_id();
    assert!((native_id as usize) < FETCH_HANDLE_ID_START);
    assert!((FETCH_HANDLE_ID_START..FETCH_HANDLE_ID_END).contains(&id));
    assert_ne!(native_id as usize, id);
    crate::common::drop_handle(native_id);
}

/// `string_from_header` must treat a handle-band value (a Fetch / native
/// registry id, not a `StringHeader` pointer) as "not a string" and return
/// `None` WITHOUT dereferencing it. Regression for the doctor / mcp-list
/// startup SIGSEGV: `fetch()` called with a non-string first argument (a
/// `Request`/`Headers` object) passed the bare handle id into the
/// `url_ptr` `*StringHeader` slot, and reading `(*ptr).byte_len` at `id+4`
/// dereferenced an unmapped low address.
#[test]
fn string_from_header_rejects_handle_band_ids() {
    let _band = crate::fetch::handle_band_test_lock();
    use perry_runtime::value::addr_class;
    for &id in &[
        1usize,                                  // common native handle
        addr_class::FETCH_HANDLE_BAND_START,     // 0x40000
        addr_class::FETCH_HANDLE_BAND_START + 2, // a fetch handle id
        addr_class::HANDLE_BAND_MAX - 1,         // 0x1FFFFF
    ] {
        assert!(addr_class::is_handle_band(id));
        // Must return None without dereferencing the bogus pointer.
        let r = unsafe { string_from_header(id as *const StringHeader) };
        assert!(
            r.is_none(),
            "handle-band id {id:#x} must be rejected, got {r:?}"
        );
    }
}

/// A boxed JS string, rooted in `scope`.
fn rooted_str(scope: &perry_runtime::gc::RuntimeHandleScope, s: &str) -> f64 {
    let ptr = js_string_from_bytes(s.as_ptr(), s.len() as u32);
    scope
        .root_nanbox_u64(JSValue::string_ptr(ptr).bits())
        .get_nanbox_f64()
}

#[test]
fn response_constructor_copies_headers_initializer() {
    let _band = crate::fetch::handle_band_test_lock();
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let mut store = HeadersStore::default();
    store.set("x", "a");
    let source = scope.root_nanbox_f64(headers::headers_object(store, false));

    let response = unsafe {
        js_response_new(
            std::ptr::null(),
            200.0,
            std::ptr::null(),
            source.get_nanbox_f64(),
        )
    };
    let response_id = handle_id(response);
    let response_headers = scope.root_nanbox_f64(js_response_get_headers(response));
    assert_ne!(response_headers.get_nanbox_u64(), source.get_nanbox_u64());

    let x = rooted_str(&scope, "x");
    let b = rooted_str(&scope, "b");
    unsafe { js_headers_set(source.get_nanbox_f64(), x, b) };
    assert_eq!(
        headers::headers_store_of(response_headers.get_nanbox_f64()).and_then(|h| h.get("x")),
        Some("a".to_string())
    );

    let c = rooted_str(&scope, "c");
    unsafe { js_headers_set(response_headers.get_nanbox_f64(), x, c) };
    assert_eq!(
        headers::headers_store_of(source.get_nanbox_f64()).and_then(|h| h.get("x")),
        Some("b".to_string())
    );
    assert_eq!(
        FETCH_RESPONSES
            .lock()
            .unwrap()
            .get(&response_id)
            .map(response_headers_snapshot)
            .and_then(|headers| headers.get("x")),
        Some("c".to_string())
    );

    FETCH_RESPONSES.lock().unwrap().remove(&response_id);
}

/// #8163: the FormData bound-method cache and `RequestRecord::signal`
/// are heap values held in Rust tables outside the GC heap. The registered
/// scanner must EMIT them (mark) — a value it does not emit dies on the next
/// collection and the cache hands out a dangling closure.
#[test]
fn fetch_root_scanner_emits_method_caches_and_request_signal() {
    let _band = crate::fetch::handle_band_test_lock();
    let form_id = handle_id(body_metadata::js_form_data_new());
    let form_bits: u64 = 0x7FFD_0000_0000_1230;
    body_metadata::FORM_DATA_REGISTRY
        .lock()
        .unwrap()
        .get_mut(&form_id)
        .unwrap()
        .method_values
        .insert("get", form_bits);
    let request = unsafe {
        js_request_new(
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            0.0,
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            f64::from_bits(TAG_FALSE),
            std::ptr::null(),
            f64::from_bits(TAG_UNDEFINED),
        )
    };
    let signal = js_request_get_signal(request);
    assert_ne!(
        signal.to_bits(),
        TAG_UNDEFINED,
        "a default AbortSignal is allocated"
    );

    let mut emitted = Vec::new();
    gc::scan_fetch_roots(&mut |value| emitted.push(value.to_bits()));

    assert!(
        emitted.contains(&form_bits),
        "cached FormData bound-method closure must be a root"
    );
    assert!(
        emitted.contains(&signal.to_bits()),
        "request.signal must be a root"
    );

    body_metadata::FORM_DATA_REGISTRY
        .lock()
        .unwrap()
        .remove(&form_id);
    REQUEST_REGISTRY.lock().unwrap().remove(&handle_id(request));
}

/// #8163: marking alone is not enough under a moving collector — the cache
/// slot must be REWRITTEN, or the next `headers.get` read returns the
/// pre-move address (exactly what Next's `ReflectAdapter.get` hit on the
/// Headers cache, before Headers became a GC object). The
/// visitor here relocates only the slots this test planted, so parallel tests
/// sharing the process-global tables are untouched.
#[test]
fn fetch_root_scanner_rewrites_relocated_slots_in_place() {
    let _band = crate::fetch::handle_band_test_lock();
    struct Relocate {
        targets: Vec<u64>,
    }
    impl gc::FetchRootVisitor for Relocate {
        fn visit_nanbox_f64_slot(&mut self, slot: &mut f64) {
            if self.targets.contains(&slot.to_bits()) {
                *slot = f64::from_bits(slot.to_bits() + 0x1000);
            }
        }
        fn visit_nanbox_u64_slot(&mut self, slot: &mut u64) {
            if self.targets.contains(slot) {
                *slot += 0x1000;
            }
        }
    }

    let form_id = handle_id(body_metadata::js_form_data_new());
    let form_before = dispatch::dispatch_form_data_property(form_id, "entries").unwrap();
    let request = unsafe {
        js_request_new(
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            0.0,
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            f64::from_bits(TAG_FALSE),
            std::ptr::null(),
            f64::from_bits(TAG_UNDEFINED),
        )
    };
    let signal_before = js_request_get_signal(request);

    gc::scan_fetch_roots_with(
        &mut Relocate {
            targets: vec![form_before.to_bits(), signal_before.to_bits()],
        },
        false,
    );

    // The cache HIT path must hand back the relocated value, not the planted one.
    assert_eq!(
        js_request_get_signal(request).to_bits(),
        signal_before.to_bits() + 0x1000
    );

    assert_eq!(
        dispatch::dispatch_form_data_property(form_id, "entries")
            .unwrap()
            .to_bits(),
        form_before.to_bits() + 0x1000
    );
    body_metadata::FORM_DATA_REGISTRY
        .lock()
        .unwrap()
        .remove(&form_id);

    // Leave no bogus (relocated) pointers behind for other tests.
    REQUEST_REGISTRY.lock().unwrap().remove(&handle_id(request));
}

/// #8163: every `Request` reader must RELEASE the `REQUEST_REGISTRY` guard
/// before it returns. The Fetch root scanner takes that same lock during a
/// collection on this thread, so a leaked guard — which is what a throw under
/// the guard produces, since the exception transport unwinds through the frame
/// without running `Drop` — silently disables the scanner and reintroduces
/// #8163's root cause. `try_lock` is the cheap witness: it fails if the guard
/// is still held, and unlike calling a reader while holding the lock it FAILS
/// rather than hangs.
#[test]
fn request_reads_release_the_registry_guard() {
    let _band = crate::fetch::handle_band_test_lock();
    let request = unsafe {
        js_request_new(
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            0.0,
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            f64::from_bits(TAG_FALSE),
            std::ptr::null(),
            f64::from_bits(TAG_UNDEFINED),
        )
    };
    let id = handle_id(request);
    assert!(
        REQUEST_REGISTRY.try_lock().is_ok(),
        "js_request_new leaked the registry guard"
    );

    let readers: &[(&str, &dyn Fn())] = &[
        ("js_request_get_url", &|| {
            js_request_get_url(request);
        }),
        ("js_request_get_method", &|| {
            js_request_get_method(request);
        }),
        ("js_request_get_body", &|| {
            js_request_get_body(request);
        }),
        ("js_request_input_to_url", &|| {
            js_request_input_to_url(request);
        }),
        ("js_request_get_signal", &|| {
            js_request_get_signal(request);
        }),
        ("js_request_get_destination", &|| {
            js_request_get_destination(request);
        }),
        ("js_request_clone", &|| {
            js_request_clone(request);
        }),
    ];
    for (name, run) in readers {
        run();
        assert!(
            REQUEST_REGISTRY.try_lock().is_ok(),
            "{name} left the registry guard held"
        );
    }

    // The untyped dispatcher's string arms must not allocate under the guard;
    // walk every one.
    for prop in [
        "url",
        "method",
        "destination",
        "referrer",
        "referrerPolicy",
        "mode",
        "credentials",
        "cache",
        "redirect",
        "integrity",
        "duplex",
        "body",
        "bodyUsed",
        "keepalive",
        "signal",
    ] {
        dispatch::dispatch_request_property(id, prop);
        assert!(
            REQUEST_REGISTRY.try_lock().is_ok(),
            "dispatch_request_property({prop:?}) left the registry guard held"
        );
    }

    REQUEST_REGISTRY.lock().unwrap().remove(&id);
}

/// #8163, the half `try_lock` cannot see: a reader that allocates *while* the
/// guard is live deadlocks against the root scanner instead of leaking, and a
/// test that reproduces it would hang rather than fail. The shape is
/// syntactic — `js_string_from_bytes(req.<field>.as_ptr(), …)` allocates
/// straight out of a borrow that only the `REQUEST_REGISTRY` guard keeps
/// alive — so scan for it. Post-fix every site snapshots the bytes into an
/// owned local first and allocates after dropping the guard.
#[test]
fn no_allocation_is_taken_off_a_live_registry_borrow() {
    const SOURCES: &[(&str, &str)] = &[
        ("fetch/mod.rs", include_str!("mod.rs")),
        ("fetch/dispatch.rs", include_str!("dispatch.rs")),
        ("fetch/body_metadata.rs", include_str!("body_metadata.rs")),
        ("fetch/request_ctor.rs", include_str!("request_ctor.rs")),
    ];
    // `req` is the universal binding for a borrowed `RequestRecord` in these
    // files; `b` is the one used for its `body`. `f(req)` is
    // `request_string_field`'s accessor form.
    const FORBIDDEN: &[&str] = &[
        "js_string_from_bytes(req.",
        "js_string_from_bytes(b.",
        "js_string_from_bytes(f(req)",
    ];
    let mut offenders = Vec::new();
    for (name, text) in SOURCES {
        for (lineno, line) in text.lines().enumerate() {
            let code = line.split("//").next().unwrap_or(line);
            for pattern in FORBIDDEN {
                if code.contains(pattern) {
                    offenders.push(format!("{name}:{}: {}", lineno + 1, line.trim()));
                }
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "allocation taken directly off a REQUEST_REGISTRY borrow (#8163 — snapshot \
         the bytes, drop the guard, then allocate):\n  {}",
        offenders.join("\n  ")
    );

    // The scan must be able to see the shape it forbids, or it is decoration.
    let planted = "        let p = js_string_from_bytes(req.url.as_ptr(), req.url.len() as u32);";
    assert!(
        FORBIDDEN.iter().any(|pattern| planted.contains(pattern)),
        "the forbidden-pattern list no longer matches the shape it exists to catch"
    );
}

/// Return the `{ … }` body of `fn <name>` in `text`, brace-matched.
fn fetch_fn_body<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let start = text.find(&format!("fn {name}("))?;
    let open = start + text[start..].find('{')?;
    let mut depth = 0usize;
    for (offset, ch) in text[open..].char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(&text[open..open + offset + 1]);
                }
            }
            _ => {}
        }
    }
    None
}

/// #8163/#8217: the `Headers` / `FormData` iteration surfaces were the last
/// unrooted holders behind the production App Route's lost responses, and the
/// holder is a **native Rust frame slot** — the shape no existing instrument can
/// see. `scripts/check/gc_runtime_root_holders.py` audits `static`/`thread_local!`
/// declarations; `scripts/gc/gc_root_dominance_check.py` reads emitted LLVM IR from
/// compiled JS; `scripts/check/raw_handle_debt.py` counts bare reads out of handles
/// that already exist, and only inside `perry-runtime`. A raw `*const
/// ClosureHeader` hoisted out of a NaN-box into a Rust local, then reused after
/// `js_string_from_bytes` and after user JS, is invisible to all three.
///
/// The failure mode is a *stale* pointer, not a crash, so a unit test that
/// reproduced it would have to land a collection inside a specific loop
/// iteration. The shape is syntactic instead, so scan for it: each pre-fix
/// idiom below binds a heap address that a later allocation in the same function
/// can move, and each post-fix entry point opens a `RuntimeHandleScope` and
/// re-reads through it.
#[test]
fn headers_iteration_roots_every_heap_pointer_held_across_an_allocation() {
    let _band = crate::fetch::handle_band_test_lock();
    const SOURCES: &[(&str, &str)] = &[
        ("fetch/headers.rs", include_str!("headers.rs")),
        ("fetch/body_metadata.rs", include_str!("body_metadata.rs")),
    ];
    // Verbatim pre-fix bindings. `let mut arr = …; arr = push(arr, …)` handled the
    // array GROWING; it never handled the collector MOVING it.
    const FORBIDDEN: &[&str] = &[
        "let closure = cb_ptr as *const",
        "let mut arr = perry_runtime::js_array_alloc(",
        "let mut pair = perry_runtime::js_array_alloc(",
    ];
    let mut offenders = Vec::new();
    for (name, text) in SOURCES {
        for (lineno, line) in text.lines().enumerate() {
            let code = line.split("//").next().unwrap_or(line);
            for pattern in FORBIDDEN {
                if code.contains(pattern) {
                    offenders.push(format!("{name}:{}: {}", lineno + 1, line.trim()));
                }
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "a raw heap address is bound across an allocation point (#8163/#8217 — root it \
         in a `RuntimeHandleScope` and re-read it after every call that can \
         collect):\n  {}",
        offenders.join("\n  ")
    );

    // The negative list alone is satisfiable by renaming a binding, so require the
    // root positively: every iteration entry point must open a scope.
    const MUST_OPEN_A_SCOPE: &[(&str, &str)] = &[
        // Backs `forEach` (both arities).
        ("fetch/headers.rs", "headers_for_each_with"),
        ("fetch/headers.rs", "js_headers_entries"),
        // Backs `keys` / `values` / `getSetCookie`.
        ("fetch/headers.rs", "string_array"),
        // Backs `forEach` (with and without `thisArg`).
        ("fetch/body_metadata.rs", "form_data_for_each_with"),
        ("fetch/body_metadata.rs", "js_form_data_entries"),
        // Backs `js_form_data_keys` / `js_form_data_values`.
        ("fetch/body_metadata.rs", "form_data_string_array"),
    ];
    for (file, func) in MUST_OPEN_A_SCOPE {
        let text = SOURCES
            .iter()
            .find(|(name, _)| name == file)
            .expect("source listed in MUST_OPEN_A_SCOPE must be in SOURCES")
            .1;
        let body = fetch_fn_body(text, func)
            .unwrap_or_else(|| panic!("{file}: `fn {func}` not found — has it been renamed?"));
        assert!(
            body.contains("RuntimeHandleScope"),
            "{file}: `{func}` holds heap addresses across allocations but opens no \
             `RuntimeHandleScope` (#8163/#8217)"
        );
    }

    // Both halves must be able to fail, or they are decoration.
    let planted_binding = "    let closure = cb_ptr as *const perry_runtime::ClosureHeader;";
    assert!(
        FORBIDDEN
            .iter()
            .any(|pattern| planted_binding.contains(pattern)),
        "the forbidden-pattern list no longer matches the shape it exists to catch"
    );
    let planted_unrooted = "pub extern \"C\" fn js_headers_for_each(h: f64) -> f64 {\n\
                            \x20   let closure = raw as *const ClosureHeader;\n}\n";
    let planted_body = fetch_fn_body(planted_unrooted, "js_headers_for_each")
        .expect("the body extractor must find a plain function");
    assert!(
        !planted_body.contains("RuntimeHandleScope"),
        "the body extractor no longer isolates a function body, so the positive \
         half of this test cannot fail"
    );
}

/// Dropping an owner must stop rooting its cached closures. Repeated reads
/// retain identity while the record is live.
#[test]
fn method_caches_stop_rooting_after_handle_removal() {
    let _band = crate::fetch::handle_band_test_lock();
    for _ in 0..32 {
        let form_id = handle_id(body_metadata::js_form_data_new());
        let form_method = dispatch::dispatch_form_data_property(form_id, "entries").unwrap();
        assert_eq!(
            form_method.to_bits(),
            dispatch::dispatch_form_data_property(form_id, "entries")
                .unwrap()
                .to_bits()
        );
        let mut roots = Vec::new();
        gc::scan_fetch_roots(&mut |v| roots.push(v.to_bits()));
        assert!(roots.contains(&form_method.to_bits()));
        body_metadata::FORM_DATA_REGISTRY
            .lock()
            .unwrap()
            .remove(&form_id);
        roots.clear();
        gc::scan_fetch_roots(&mut |v| roots.push(v.to_bits()));
        assert!(
            !roots.contains(&form_method.to_bits()),
            "removed FormData must release its cache root"
        );
    }
}

#[test]
fn copied_form_data_does_not_inherit_bound_methods() {
    let _band = crate::fetch::handle_band_test_lock();
    let source = handle_id(body_metadata::js_form_data_new());
    dispatch::dispatch_form_data_property(source, "get").unwrap();
    let forms = body_metadata::FORM_DATA_REGISTRY.lock().unwrap();
    let record = forms.get(&source).unwrap();
    assert_eq!(record.method_values.len(), 1);
    assert!(record.clone().method_values.is_empty());
    drop(forms);
    body_metadata::FORM_DATA_REGISTRY
        .lock()
        .unwrap()
        .remove(&source);
}

/// #12629: `Reflect.construct(Headers, [], newTarget)` gives a Headers object
/// whose [[Prototype]] is `newTarget.prototype`. A same-prototype `newTarget`
/// gives a plain Headers object on `Headers.prototype`.
#[test]
fn reflect_construct_with_new_target_links_its_prototype() {
    use perry_runtime::object::{js_get_global_this, js_object_get_field_by_name};
    let _band = crate::fetch::handle_band_test_lock();
    crate::common::dispatch::js_stdlib_init_dispatch();
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let get = |object: f64, name: &str| {
        let key = perry_runtime::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
        let object = perry_runtime::value::js_nanbox_get_pointer(object) as *const _;
        f64::from_bits(js_object_get_field_by_name(object, key).bits())
    };
    let global = scope.root_nanbox_f64(js_get_global_this());
    let headers = scope.root_nanbox_f64(get(global.get_nanbox_f64(), "Headers"));
    let map = scope.root_nanbox_f64(get(global.get_nanbox_f64(), "Map"));
    let construct = |new_target: f64| {
        let args = perry_runtime::array::js_array_alloc(0);
        let args = perry_runtime::value::js_nanbox_pointer(args as i64);
        perry_runtime::proxy::js_reflect_construct(headers.get_nanbox_f64(), args, new_target)
    };
    let instance = scope.root_nanbox_f64(construct(map.get_nanbox_f64()));
    let map_prototype = get(map.get_nanbox_f64(), "prototype");
    assert_eq!(
        perry_runtime::object::js_object_get_prototype_of(instance.get_nanbox_f64()).to_bits(),
        map_prototype.to_bits()
    );
    assert!(
        headers::is_headers(instance.get_nanbox_f64()),
        "the instance is a Headers object"
    );
    let bare = scope.root_nanbox_f64(construct(headers.get_nanbox_f64()));
    assert!(headers::is_headers(bare.get_nanbox_f64()));
    let headers_prototype = get(headers.get_nanbox_f64(), "prototype");
    assert_eq!(
        perry_runtime::object::js_object_get_prototype_of(bare.get_nanbox_f64()).to_bits(),
        headers_prototype.to_bits()
    );
}

/// Reading a Request body hands its bytes to the reader: the record keeps only
/// that a used body was present, so a refused `text()` of a huge body does not
/// leave a second copy alive until the Request itself is collected.
#[test]
fn reading_a_request_body_moves_the_bytes_out_of_the_record() {
    let request = unsafe {
        js_request_new(
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            0.0,
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            f64::from_bits(TAG_FALSE),
            std::ptr::null(),
            f64::from_bits(TAG_UNDEFINED),
        )
    };
    let id = handle_id(request);
    let body = vec![97u8; 1 << 20];
    let original = body.as_ptr();
    REQUEST_REGISTRY.lock().unwrap().get_mut(&id).unwrap().body = Some(body);
    let Ok(RequestBody::Bytes(read)) = consume_request_body(id) else {
        panic!("first read must succeed");
    };
    assert_eq!(read.as_ptr(), original, "the reader owns the stored bytes");
    {
        let registry = REQUEST_REGISTRY.lock().unwrap();
        let record = registry.get(&id).unwrap();
        assert!(record.body_used);
        assert_eq!(record.body.as_ref().map(Vec::capacity), Some(0));
    }
    assert!(matches!(
        consume_request_body(id),
        Err(BODY_ALREADY_USED_MESSAGE)
    ));
    REQUEST_REGISTRY.lock().unwrap().remove(&id);
}

/// A stream body is not read by the constructor: the record keeps the stream,
/// as a GC root, until a reader takes it.
#[test]
fn a_request_keeps_its_stream_body_until_it_is_read() {
    let _band = crate::fetch::handle_band_test_lock();
    crate::test_runtime::initialize();
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let stream =
        scope.root_nanbox_f64(crate::streams::alloc_readable_from_bytes(b"late".to_vec()).value());
    let method = perry_runtime::js_string_from_bytes(b"POST".as_ptr(), 4);
    assert_eq!(js_response_body_init_ptr(stream.get_nanbox_f64()), 0);
    let null = std::ptr::null();
    let undefined = f64::from_bits(TAG_UNDEFINED);
    let request = unsafe {
        js_request_new(
            null, method, null, 0.0, null, null, null, null, null, null, null, undefined, null,
            undefined,
        )
    };
    let id = handle_id(request);
    assert!(!request_body_is_used(id));
    perry_runtime::gc::js_gc_collect();
    let bits = stream.get_nanbox_u64();
    assert_eq!(request_body_value(id).to_bits(), bits);
    let mut roots = Vec::new();
    gc::scan_fetch_roots(&mut |value| roots.push(value.to_bits()));
    assert!(roots.contains(&bits), "the stream must be a root");

    let Ok(RequestBody::Stream(read)) = consume_request_body(id) else {
        panic!("the reader must get the stream");
    };
    assert_eq!(read.bits(), bits);
    assert!(request_body_is_used(id));
    assert!(matches!(
        consume_request_body(id),
        Err(BODY_ALREADY_USED_MESSAGE)
    ));
    REQUEST_REGISTRY.lock().unwrap().remove(&id);
}

/// `request.body` moves an unread body into one stream, which every later read
/// gives and the body methods consume.
#[test]
fn request_body_is_one_stream_of_the_bytes() {
    let _band = crate::fetch::handle_band_test_lock();
    crate::test_runtime::initialize();
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let method = perry_runtime::js_string_from_bytes(b"POST".as_ptr(), 4);
    let body = perry_runtime::js_string_from_bytes(b"text".as_ptr(), 4);
    let null = std::ptr::null();
    let undefined = f64::from_bits(TAG_UNDEFINED);
    let request = unsafe {
        js_request_new(
            null, method, body, 0.0, null, null, null, null, null, null, null, undefined, null,
            undefined,
        )
    };
    let id = handle_id(request);
    let stream = scope.root_nanbox_f64(request_body_value(id));
    let id_of_stream = crate::streams::RsRef::from_value(stream.get_nanbox_f64());
    assert!(crate::streams::is_readable_stream(id_of_stream));
    assert_eq!(
        js_request_get_body(request).to_bits(),
        stream.get_nanbox_u64()
    );
    assert_eq!(
        dispatch::dispatch_request_property(id, "body").map(f64::to_bits),
        Some(stream.get_nanbox_u64())
    );
    assert!(
        !request_body_is_used(id),
        "a look at the body does not use it"
    );
    let Ok(RequestBody::Stream(read)) = consume_request_body(id) else {
        panic!("the reader must get the stream");
    };
    assert_eq!(read.bits(), stream.get_nanbox_u64());
    REQUEST_REGISTRY.lock().unwrap().remove(&id);
}

/// The Response dispatcher is asked before the FormData and Blob ones, so it
/// must not answer `bodyUsed` for their ids.
#[test]
fn only_a_response_answers_response_body_used() {
    let _band = crate::fetch::handle_band_test_lock();
    crate::test_runtime::initialize();
    let blob = alloc_blob(BlobData::blob(b"a".to_vec(), String::new()));
    assert!(dispatch::dispatch_response_property(blob, "bodyUsed").is_none());
    let response = alloc_response(
        200,
        String::new(),
        HeadersStore::default(),
        Vec::new(),
        true,
    );
    let used = dispatch::dispatch_response_property(response, "bodyUsed");
    assert_eq!(used.map(f64::to_bits), Some(TAG_FALSE));
}

/// The runtime's declaration guard compares only the runtime's part of the
/// prototypes whose operations this crate installs (its hooks are empty
/// there). With them filled the whole of each is compared here, in the same
/// way: the own string keys, each key's kind and attributes, and the order.
#[test]
fn fetch_prototypes_equal_the_realm_declaration() {
    crate::test_runtime::initialize();
    crate::common::dispatch::js_stdlib_init_dispatch();
    let mismatches = perry_runtime::declaration_guard::provider_prototype_mismatches();
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
}

/// `new Response(Bun.file(path))` takes the file's bytes and Bun's type for
/// its extension; a BunFile is a plain object, not a ToString body.
#[test]
fn a_bun_file_body_is_the_files_bytes_and_type() {
    let _band = crate::fetch::handle_band_test_lock();
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let dir = std::env::temp_dir().join(format!("perry-bun-file-body-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("hello.txt");
    std::fs::write(&path, b"hello file\n").unwrap();
    let path_value = rooted_str(&scope, path.to_str().unwrap());
    let file = scope.root_nanbox_f64(perry_runtime::bun_compat::js_bun_file(path_value));

    let body = js_response_body_init_ptr(file.get_nanbox_f64());
    assert_eq!(body, 0, "a BunFile body travels out of band");
    assert_eq!(
        take_pending_fetch_body().and_then(Result::ok).as_deref(),
        Some(&b"hello file\n"[..])
    );
    assert_eq!(
        take_pending_fetch_body_content_type().as_deref(),
        Some("text/plain;charset=utf-8")
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_missing_bun_file_body_raises_enoent_when_it_is_read() {
    let _band = crate::fetch::handle_band_test_lock();
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let path =
        std::env::temp_dir().join(format!("perry-bun-file-missing-{}.txt", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let path_value = rooted_str(&scope, path.to_str().unwrap());
    let file = scope.root_nanbox_f64(perry_runtime::bun_compat::js_bun_file(path_value));
    let undefined = f64::from_bits(TAG_UNDEFINED);

    // Like Bun, construction succeeds: 200 with the file's type.
    let body = js_response_body_init_ptr(file.get_nanbox_f64());
    let response = unsafe {
        js_response_new(
            body as *const StringHeader,
            200.0,
            std::ptr::null(),
            undefined,
        )
    };
    let response = scope.root_nanbox_f64(response);
    let id = handle_id(response.get_nanbox_f64());
    {
        let guard = FETCH_RESPONSES.lock().unwrap();
        let record = guard.get(&id).unwrap();
        assert_eq!(record.status, 200);
        assert_eq!(
            record.headers.get("content-type").as_deref(),
            Some("text/plain;charset=utf-8")
        );
        assert!(!record.body_used);
    }

    // A failed body nobody consumed does not reach the next Response.
    js_response_body_init_ptr(file.get_nanbox_f64());
    let body = js_response_body_init_ptr(rooted_str(&scope, "text"));
    let next = unsafe {
        js_response_new(
            body as *const StringHeader,
            200.0,
            std::ptr::null(),
            undefined,
        )
    };
    assert_eq!(
        js_bun_http_response_body_error(next).to_bits(),
        TAG_UNDEFINED
    );

    // Sending it raises the read's error (what Bun.serve passes to `error`)
    // and consumes the body; a second ask finds nothing.
    let error = js_bun_http_response_body_error(response.get_nanbox_f64());
    assert_ne!(error.to_bits(), TAG_UNDEFINED);
    let error = scope.root_nanbox_f64(error);
    let key = perry_runtime::string::js_string_from_bytes(b"code".as_ptr(), 4);
    let object = perry_runtime::value::js_nanbox_get_pointer(error.get_nanbox_f64()) as *const _;
    let code = perry_runtime::object::js_object_get_field_by_name(object, key);
    let code = perry_runtime::value::js_jsvalue_to_string(f64::from_bits(code.bits()));
    let code = unsafe { crate::common::string_from_header(code) };
    assert_eq!(code.as_deref(), Some("ENOENT"));
    assert!(FETCH_RESPONSES.lock().unwrap().get(&id).unwrap().body_used);
    assert_eq!(
        js_bun_http_response_body_error(response.get_nanbox_f64()).to_bits(),
        TAG_UNDEFINED
    );
}

unsafe fn response_with_body(value: f64) -> f64 {
    let body = js_response_body_init_ptr(value);
    js_response_new(
        body as *const StringHeader,
        200.0,
        std::ptr::null(),
        f64::from_bits(TAG_UNDEFINED),
    )
}

/// The `code` of the error `promise` was rejected with.
fn rejection_code(promise: *mut perry_runtime::Promise) -> Option<String> {
    assert_eq!(perry_runtime::promise::js_promise_state(promise), 2);
    let error = perry_runtime::promise::js_promise_reason(promise);
    let key = perry_runtime::string::js_string_from_bytes(b"code".as_ptr(), 4);
    let object = perry_runtime::value::js_nanbox_get_pointer(error) as *const _;
    let code = perry_runtime::object::js_object_get_field_by_name(object, key);
    let code = perry_runtime::value::js_jsvalue_to_string(f64::from_bits(code.bits()));
    unsafe { crate::common::string_from_header(code) }
}

/// Exposing the body as a stream keeps the failed read: the readers, a
/// re-wrapped body, a clone and Bun.serve all see it.
#[test]
fn a_missing_bun_file_body_still_fails_after_its_stream_is_taken() {
    let _band = crate::fetch::handle_band_test_lock();
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let path = std::env::temp_dir().join(format!("perry-bun-stream-{}.txt", std::process::id()));
    let path_value = rooted_str(&scope, path.to_str().unwrap());
    let file = scope.root_nanbox_f64(perry_runtime::bun_compat::js_bun_file(path_value));
    let respond = || scope.root_nanbox_f64(unsafe { response_with_body(file.get_nanbox_f64()) });

    let response = respond();
    let stream = unsafe { js_response_body(response.get_nanbox_f64()) };
    let id = handle_id(response.get_nanbox_f64());
    assert!(!response_body_is_used(id), "taking `.body` reads nothing");
    let wrapped = scope.root_nanbox_f64(unsafe { response_with_body(stream) });
    let text = unsafe { js_fetch_response_text(wrapped.get_nanbox_f64()) };
    assert_eq!(rejection_code(text).as_deref(), Some("ENOENT"));

    let response = respond();
    unsafe { js_response_body(response.get_nanbox_f64()) };
    let copy = scope.root_nanbox_f64(js_response_clone(response.get_nanbox_f64()));
    for each in [&response, &copy] {
        let text = unsafe { js_fetch_response_text(each.get_nanbox_f64()) };
        assert_eq!(rejection_code(text).as_deref(), Some("ENOENT"));
    }

    let response = respond();
    let stream = unsafe { js_response_body(response.get_nanbox_f64()) };
    assert_ne!(
        js_bun_http_response_body_error(response.get_nanbox_f64()).to_bits(),
        TAG_UNDEFINED
    );
    let reader = unsafe { crate::streams::js_readable_stream_get_reader(stream) };
    let read = unsafe { crate::streams::js_reader_read(reader) };
    assert_eq!(rejection_code(read).as_deref(), Some("ENOENT"));
}

/// Bun.serve sends a stream body chunk by chunk: the snapshot leaves the body
/// where it is while the stream can still produce, and takes it whole once the
/// stream has closed.
#[test]
fn a_live_stream_body_is_read_chunk_by_chunk() {
    use crate::streams::{
        controller_value, js_readable_stream_controller_close,
        js_readable_stream_controller_enqueue, js_readable_stream_new, stream_id,
    };
    unsafe extern "C" fn collect(ctx: *mut std::ffi::c_void, bytes: *const u8, len: usize) {
        (*ctx.cast::<Vec<u8>>()).extend_from_slice(std::slice::from_raw_parts(bytes, len));
    }
    let _band = crate::fetch::handle_band_test_lock();
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let undefined = f64::from_bits(TAG_UNDEFINED);
    let stream = || {
        scope.root_nanbox_f64(unsafe {
            js_readable_stream_new(undefined, undefined, undefined, 1.0)
        })
    };
    let controller = |stream: f64| controller_value(stream_id(stream));
    let snapshot = |response: f64| {
        let json = js_bun_http_response_snapshot_json(response);
        let json = unsafe { crate::common::string_from_header(json) }.expect("a snapshot");
        serde_json::from_str::<serde_json::Value>(&json).unwrap()
    };
    let chunk = rooted_str(&scope, "st");

    let live = stream();
    unsafe { js_readable_stream_controller_enqueue(controller(live.get_nanbox_f64()), chunk) };
    let response = scope.root_nanbox_f64(unsafe { response_with_body(live.get_nanbox_f64()) });
    let head = snapshot(response.get_nanbox_f64());
    assert_eq!(head["streaming"], true);
    assert_eq!(head["body"], serde_json::json!([]));

    let reader = scope.root_nanbox_f64(js_bun_http_response_reader(response.get_nanbox_f64()));
    assert_ne!(reader.get_nanbox_f64().to_bits(), TAG_UNDEFINED);
    let mut bytes = Vec::<u8>::new();
    let mut take = |read| unsafe { js_bun_http_body_take(read, collect, (&raw mut bytes).cast()) };
    let read = || unsafe { js_bun_http_body_read(reader.get_nanbox_f64()) };
    assert_eq!(take(read()), 1, "the queued chunk");
    let waiting = scope.root_raw_mut_ptr(read());
    assert_eq!(take(waiting.get_raw_mut_ptr()), 0, "nothing to send yet");
    unsafe { js_readable_stream_controller_close(controller(live.get_nanbox_f64())) };
    assert_eq!(take(waiting.get_raw_mut_ptr()), 2, "the end");
    assert_eq!(bytes, b"st");

    let closed = stream();
    let chunk = rooted_str(&scope, "all");
    unsafe {
        js_readable_stream_controller_enqueue(controller(closed.get_nanbox_f64()), chunk);
        js_readable_stream_controller_close(controller(closed.get_nanbox_f64()));
    }
    let response = scope.root_nanbox_f64(unsafe { response_with_body(closed.get_nanbox_f64()) });
    let whole = snapshot(response.get_nanbox_f64());
    assert_eq!(whole["streaming"], false);
    assert_eq!(whole["body"], serde_json::json!(b"all"));
}

/// Parsed data that names a file is a plain object, whose body is its string.
#[test]
fn json_data_never_reads_a_file_as_a_body() {
    let _band = crate::fetch::handle_band_test_lock();
    let text = br#"{"__perryBunFilePath":"/etc/passwd"}"#;
    let text = perry_runtime::string::js_string_from_bytes(text.as_ptr(), text.len() as u32);
    let forged = unsafe { perry_runtime::json::js_json_parse(text) };
    let body = js_response_body_init_ptr(f64::from_bits(forged.bits()));
    assert!(take_pending_fetch_body().is_none());
    assert_eq!(
        unsafe { dispatch::body_bytes_from_header(body as *const StringHeader) }.as_deref(),
        Some(&b"[object Object]"[..])
    );
}

/// Each body kind hands over its bytes and its Content-Type, and the boundary
/// in the type is the one in the bytes, a new one for every body.
#[test]
fn a_body_hands_over_its_content_type() {
    let _band = crate::fetch::handle_band_test_lock();
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let extract = |value: f64| {
        assert_eq!(js_response_body_init_ptr(value), 0);
        let bytes = String::from_utf8(take_pending_fetch_body().unwrap().ok().unwrap()).unwrap();
        (bytes, take_pending_fetch_body_content_type())
    };

    let blob = |content_type: &str| {
        let blob = BlobData::blob(b"x".to_vec(), content_type.to_string());
        handle_to_f64(alloc_blob(blob))
    };
    assert_eq!(extract(blob("text/x")), ("x".into(), Some("text/x".into())));
    assert_eq!(extract(blob("")), ("x".into(), None));

    let form = scope.root_nanbox_f64(js_form_data_new());
    let undefined = f64::from_bits(TAG_UNDEFINED);
    let (name, value) = (rooted_str(&scope, "a"), rooted_str(&scope, "1\n2\r3\r\n"));
    unsafe { js_form_data_append(form.get_nanbox_f64(), name, value, undefined) };
    let boundaries = [(); 2].map(|()| {
        let (bytes, content_type) = extract(form.get_nanbox_f64());
        let content_type = content_type.unwrap();
        let boundary = content_type
            .strip_prefix("multipart/form-data; boundary=")
            .unwrap();
        assert_eq!(
            bytes,
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"a\"\r\n\r\n\
                 1\r\n2\r\n3\r\n\r\n--{boundary}--\r\n"
            )
        );
        boundary.to_string()
    });
    assert_ne!(boundaries[0], boundaries[1]);
}

/// A blob of `fs.openAsBlob` is an object of the runtime, not of this
/// registry; its body is the file's bytes, typed as the blob is.
#[test]
fn an_open_as_blob_body_is_the_files_bytes_and_type() {
    let _band = crate::fetch::handle_band_test_lock();
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let path = std::env::temp_dir().join(format!("perry-blob-body-{}.bin", std::process::id()));
    std::fs::write(&path, [0u8, 255, 128, 10]).unwrap();
    let path_value = rooted_str(&scope, path.to_str().unwrap());
    let undefined = f64::from_bits(TAG_UNDEFINED);
    let blob = perry_runtime::fs::js_fs_open_as_blob_sync(path_value, undefined);
    let blob = scope.root_nanbox_f64(blob);
    let kept = js_response_body_convert(blob.get_nanbox_f64());
    assert_eq!(kept.to_bits(), blob.get_nanbox_f64().to_bits());
    assert_eq!(js_response_body_init_ptr(kept), 0);
    assert_eq!(
        take_pending_fetch_body().and_then(Result::ok).as_deref(),
        Some(&[0u8, 255, 128, 10][..])
    );
    assert!(take_pending_fetch_body_content_type().is_none());
    let _ = std::fs::remove_file(&path);
}

/// The same blob as a part, a form entry and an object URL is a registry copy
/// of the file's bytes.
#[test]
fn an_open_as_blob_part_entry_and_url_have_the_files_bytes() {
    let _band = crate::fetch::handle_band_test_lock();
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let path = std::env::temp_dir().join(format!("perry-blob-part-{}.bin", std::process::id()));
    std::fs::write(&path, [0u8, 255, 128, 10]).unwrap();
    let path_value = rooted_str(&scope, path.to_str().unwrap());
    let undefined = f64::from_bits(TAG_UNDEFINED);
    let blob = perry_runtime::fs::js_fs_open_as_blob_sync(path_value, undefined);
    let blob = scope.root_nanbox_f64(blob);
    let bytes = |id: usize| BLOB_REGISTRY.lock().unwrap().get(&id).unwrap().body.clone();

    let parts = perry_runtime::array::js_array_from_f64(&blob.get_nanbox_f64(), 1);
    let parts = perry_runtime::value::js_nanbox_pointer(parts as i64);
    let copy = unsafe { crate::fetch_blob::js_blob_new(parts, undefined, 0.0) };
    assert_eq!(bytes(handle_id(copy)), [0u8, 255, 128, 10]);

    let url = unsafe { crate::fetch_blob::js_url_create_object_url(blob.get_nanbox_f64()) };
    let url = unsafe { string_from_header(url) }.unwrap();
    let id = crate::fetch_blob::object_url_blob_id(&url).unwrap();
    assert_eq!(bytes(id), [0u8, 255, 128, 10]);

    let plain = crate::fetch_blob::registry_blob(5.0);
    assert_eq!(plain, 5.0);
    let _ = std::fs::remove_file(&path);
}

/// The conversion leaves no state for JS that runs before the extraction.
#[test]
fn converting_a_body_keeps_its_kind_and_leaves_nothing_pending() {
    let _band = crate::fetch::handle_band_test_lock();
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let blob = handle_to_f64(alloc_blob(BlobData::blob(b"x".to_vec(), "a/b".into())));
    let text = rooted_str(&scope, "text");
    for kept in [blob, text, f64::from_bits(TAG_NULL), 1.0] {
        assert_eq!(js_response_body_convert(kept).to_bits(), kept.to_bits());
    }
    let object = perry_runtime::object::js_object_alloc(0, 0);
    let object = perry_runtime::value::js_nanbox_pointer(object as i64);
    let converted = js_response_body_convert(object);
    assert!(JSValue::from_bits(converted.to_bits()).is_any_string());
    assert!(take_pending_fetch_body().is_none());
    assert!(take_pending_fetch_body_content_type().is_none());
}
