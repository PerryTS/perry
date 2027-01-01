//! Host-mode tests: an object the program creates links to the intrinsics of
//! its CREATION realm (the host's immutable allocation metadata), whichever
//! realm runs later and whether or not the thread's own pair exists.
/// Off-host the default link is the thread realm's pair, as before.
#[test]
fn off_host_the_default_link_is_the_thread_pair() {
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(|| {
            let (_, proto) = crate::object::ensure_object_intrinsics();
            let object =
                crate::value::js_nanbox_pointer(crate::object::js_object_alloc(0, 0) as i64)
                    .to_bits();
            assert_eq!(
                crate::object::prototype_chain::realm_default_prototype_addr(
                    (object & crate::value::POINTER_MASK) as usize
                ),
                proto as usize
            );
            assert_eq!(
                crate::object::js_object_get_prototype_of(f64::from_bits(object)).to_bits(),
                crate::value::js_nanbox_pointer(proto as i64).to_bits()
            );
        })
        .unwrap()
        .join()
        .unwrap();
}

#[cfg(feature = "native-host-objects")]
mod host {
    use crate::object::host_objects::HostObjectResult;
    use crate::value::{POINTER_MASK, TAG_NULL, TAG_UNDEFINED};
    use std::cell::RefCell;

    thread_local! {
        /// Per test realm: (%Object.prototype%, %Function.prototype%, %Array.prototype%, %Object%).
        static REALMS: RefCell<Vec<(u64, u64, u64, u64)>> = const { RefCell::new(Vec::new()) };
    }

    /// Calls into the test host's realm provider (every kind).
    static PROVIDER_CALLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    /// Of those, calls for a `%Object.prototype%` (kind 0).
    static OBJECT_KIND_CALLS: std::sync::atomic::AtomicUsize =
        std::sync::atomic::AtomicUsize::new(0);
    fn provider_calls() -> usize {
        PROVIDER_CALLS.load(std::sync::atomic::Ordering::SeqCst)
    }

    extern "C" fn provider(payload: u64, kind: u32) -> HostObjectResult {
        PROVIDER_CALLS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if kind == 0 {
            OBJECT_KIND_CALLS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
        let realm = crate::gc::test_creation_realm(payload as usize) as usize;
        let bits = REALMS.with(|realms| {
            let realms = realms.borrow();
            match (realm.checked_sub(1).and_then(|i| realms.get(i)), kind) {
                (Some(r), 0) => r.0,
                (Some(r), 1) => r.1,
                (Some(r), 2) => r.2,
                _ => TAG_UNDEFINED,
            }
        });
        HostObjectResult {
            status: 0,
            reserved: 0,
            bits,
        }
    }

    fn object(parent: u64) -> u64 {
        let raw = crate::object::js_object_alloc(0, 0);
        crate::object::prototype_chain::object_set_static_prototype(raw as usize, parent);
        crate::value::js_nanbox_pointer(raw as i64).to_bits()
    }
    fn key(name: &str) -> *const crate::StringHeader {
        crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32)
    }
    fn get(target: u64, name: &str) -> u64 {
        crate::proxy::js_reflect_get_with_explicit_receiver(
            f64::from_bits(target),
            crate::value::js_nanbox_string(key(name) as i64),
            f64::from_bits(target),
        )
        .to_bits()
    }
    fn get_by_name(target: u64, name: &str) -> u64 {
        crate::object::js_object_get_field_by_name(
            (target & POINTER_MASK) as *const crate::ObjectHeader,
            key(name),
        )
        .bits()
    }
    fn has(target: u64, name: &str) -> bool {
        let k = crate::value::js_nanbox_string(key(name) as i64);
        crate::object::js_object_has_property(f64::from_bits(target), k).to_bits()
            == crate::value::JSValue::bool(true).bits()
    }
    fn proto_of(value: u64) -> u64 {
        crate::object::js_object_get_prototype_of(f64::from_bits(value)).to_bits()
    }
    fn boxed(raw: *mut crate::ObjectHeader) -> u64 {
        crate::value::js_nanbox_pointer(raw as i64).to_bits()
    }

    /// Build test realm `index` (1-based) as a host does: its %Object.prototype%
    /// and %Function.prototype%, then %Object% through the core factory, then a
    /// member the realm's own setup adds to %Object.prototype% (no lock yet).
    fn build_realm(index: u32, scope: &crate::gc::RuntimeHandleScope) {
        crate::gc::enter_test_realm(index);
        let object_proto = scope.root_nanbox_u64(object(TAG_NULL));
        let function_proto = scope.root_nanbox_u64(object(object_proto.get_nanbox_u64()));
        // %Array.prototype% is an Array exotic, as in a real realm.
        let array_raw = crate::array::js_array_alloc(0);
        crate::object::prototype_chain::object_set_static_prototype(
            array_raw as usize,
            object_proto.get_nanbox_u64(),
        );
        let array_proto =
            scope.root_nanbox_u64(crate::value::js_nanbox_pointer(array_raw as i64).to_bits());
        let result =
            super::super::global_this::host_core_intrinsics::perry_host_core_constructor_new_v1(
                0,
                object_proto.get_nanbox_u64(),
                function_proto.get_nanbox_u64(),
                array_proto.get_nanbox_u64(),
            );
        assert_eq!(result.status, 0, "realm {index} %Object%");
        let ctor = scope.root_nanbox_u64(result.bits);
        crate::object::js_object_set_field_by_name(
            (object_proto.get_nanbox_u64() & POINTER_MASK) as *mut crate::ObjectHeader,
            key("realmMark"),
            index as f64,
        );
        REALMS.with(|realms| {
            realms.borrow_mut().push((
                object_proto.get_nanbox_u64(),
                function_proto.get_nanbox_u64(),
                array_proto.get_nanbox_u64(),
                ctor.get_nanbox_u64(),
            ))
        });
    }

    /// Every check of one object born in `realm`; returns the failures.
    fn check_ordinary(label: &str, value: u64, realm: u32, failures: &mut Vec<String>) {
        let (object_proto, _, _, ctor) = REALMS.with(|r| r.borrow()[realm as usize - 1]);
        let mut expect = |what: &str, ok: bool| {
            if !ok {
                failures.push(format!("{label}: {what}"));
            }
        };
        expect("getPrototypeOf", proto_of(value) == object_proto);
        expect(
            "Reflect.get inherited member",
            get(value, "realmMark") == (realm as f64).to_bits(),
        );
        expect(
            "get by name inherited member",
            get_by_name(value, "realmMark") == (realm as f64).to_bits(),
        );
        expect("in", has(value, "realmMark"));
        expect("constructor", get(value, "constructor") == ctor);
        let instance = crate::object::instanceof::js_instanceof_dynamic(
            f64::from_bits(value),
            f64::from_bits(ctor),
        );
        expect(
            "instanceof %Object%",
            instance.to_bits() == crate::value::JSValue::bool(true).bits(),
        );
    }

    extern "C" fn plain_function(
        _closure: *const crate::ClosureHeader,
        _this: crate::closure::JsThis,
    ) -> f64 {
        0.0
    }

    /// A program store `obj[name] = value`; the thrown message if refused.
    fn store(target: u64, name: &str, value: f64) -> Result<(), String> {
        crate::exception::catch_js_throw(|| {
            crate::object::js_object_set_field_by_name(
                (target & POINTER_MASK) as *mut crate::ObjectHeader,
                key(name),
                value,
            )
        })
        .map(|_| ())
        .map_err(|thrown| {
            let err =
                crate::value::js_nanbox_get_pointer(thrown) as *const crate::error::ErrorHeader;
            let message = unsafe { (*err).message };
            let bytes = unsafe {
                std::slice::from_raw_parts(
                    crate::string::string_data(message),
                    (*message).byte_len as usize,
                )
            };
            String::from_utf8_lossy(bytes).into_owned()
        })
    }

    /// The program's births in the entered realm: literals (`{}`, `{a}` on one
    /// literal shape shared by every realm), `new Object()`, `Object()`,
    /// `JSON.parse("{}")`.
    fn births<'s>(
        realm: u32,
        scope: &'s crate::gc::RuntimeHandleScope,
        keep: &mut crate::gc::RootedSlice<'s>,
    ) -> Vec<(String, crate::gc::RuntimeHandle<'s>)> {
        crate::gc::enter_test_realm(realm);
        let ctor = REALMS.with(|r| r.borrow()[realm as usize - 1].3);
        let empty = || crate::value::js_nanbox_pointer(crate::array::js_array_alloc(0) as i64);
        let text = crate::string::js_string_from_bytes(b"{}".as_ptr(), 2);
        let born: Vec<(&str, u64)> = vec![
            (
                "js_object_alloc",
                boxed(crate::object::js_object_alloc(0, 0)),
            ),
            (
                "js_object_alloc_plain",
                boxed(crate::object::js_object_alloc_plain(2)),
            ),
            (
                "js_object_alloc_with_shape",
                boxed(crate::object::js_object_alloc_with_shape(
                    0x0B7E_A101,
                    1,
                    b"a\0".as_ptr(),
                    2,
                )),
            ),
            (
                "new Object()",
                crate::object::property_ops::reflect_misc::js_reflect_construct(
                    f64::from_bits(ctor),
                    empty(),
                    f64::from_bits(ctor),
                )
                .to_bits(),
            ),
            (
                "Object()",
                crate::object::property_ops::reflect_misc::js_reflect_apply(
                    f64::from_bits(ctor),
                    f64::from_bits(TAG_UNDEFINED),
                    empty(),
                )
                .to_bits(),
            ),
            (
                "JSON.parse",
                unsafe { crate::json::js_json_parse(text) }.bits(),
            ),
        ];
        born.into_iter()
            .map(|(label, value)| {
                (
                    format!("realm {realm} {label}"),
                    scope.root_nanbox_u64(value).held(keep),
                )
            })
            .collect()
    }

    fn check_all(
        stage: &str,
        objects: &[(u32, Vec<(String, crate::gc::RuntimeHandle)>)],
        failures: &mut Vec<String>,
    ) {
        for (realm, list) in objects {
            for (label, value) in list {
                check_ordinary(
                    &format!("{stage}: {label}"),
                    value.get_nanbox_u64(),
                    *realm,
                    failures,
                );
            }
        }
    }

    extern "C" fn class_method(_this: f64) -> f64 {
        1.0
    }

    /// Declared class `cid` evaluated in `realm`: its prototype's parent is
    /// that realm's %Object.prototype%.
    fn check_class(stage: &str, cid: u32, realm: u32, failures: &mut Vec<String>) {
        crate::gc::enter_test_realm(realm);
        unsafe {
            crate::object::js_register_class_name(cid, b"RealmClass".as_ptr(), 10);
            crate::object::class_registry::js_register_class_method_with_entry(
                cid as i64,
                b"m".as_ptr(),
                1,
                class_method as *const () as usize as i64,
                0,
                0,
                0,
                0,
            );
        }
        let proto = crate::object::class_registry::class_decl_prototype_value(cid).to_bits();
        let object_proto = REALMS.with(|r| r.borrow()[realm as usize - 1].0);
        if proto_of(proto) != object_proto {
            failures.push(format!(
                "{stage}: class {cid:#x} prototype parent is not realm {realm} %Object.prototype%"
            ));
        }
    }

    /// The host's ordinary-prototype birth (`AllocateOrdinaryPrototype`):
    /// born null-proto in the entered realm, whatever the realm state.
    fn check_null_proto_birth(stage: &str, failures: &mut Vec<String>) {
        let result = crate::object::host_ordinary_prototype::perry_host_ordinary_prototype_allocate_direct_v1();
        assert_eq!(result.status, 0, "{stage}: ordinary prototype birth");
        let addr = (result.bits & POINTER_MASK) as usize;
        let ok = unsafe { crate::object::shapes::cell_prototype_is_null(addr) }
            && crate::object::prototype_chain::object_static_prototype(addr) == Some(TAG_NULL)
            && proto_of(result.bits) == TAG_NULL
            && !has(result.bits, "realmMark");
        if !ok {
            failures.push(format!(
                "{stage}: null-proto ordinary birth reports a prototype"
            ));
        }
    }

    fn run_child(name: &str) -> bool {
        const CHILD: &str = "PERRY_OBJREALM_CHILD";
        if std::env::var_os(CHILD).is_some() {
            return false;
        }
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", name, "--test-threads=1", "--nocapture"])
            .env(CHILD, "1")
            .status()
            .unwrap();
        assert!(status.success(), "child test failed");
        true
    }

    #[test]
    fn objects_link_to_their_creation_realm_intrinsics() {
        if run_child(
            "object::object_ops::prototype::creation_realm_tests::host::objects_link_to_their_creation_realm_intrinsics",
        ) {
            return;
        }
        std::thread::Builder::new()
            .stack_size(16 << 20)
            .spawn(|| {
                use crate::object::builtin_proto::{BuiltinProto, FAMILIES};
                crate::gc::install_test_host();
                assert!(super::super::global_this::host_core_intrinsics::perry_host_default_prototype_install_v1(provider));
                // The thread's own pair exists first, as it does once any runtime
                // path has asked for it.
                let _ = crate::object::ensure_object_intrinsics();
                let scope = crate::gc::RuntimeHandleScope::new();
                let mut failures = Vec::new();

                build_realm(1, &scope);
                let (object_proto_1, function_proto_1, array_proto_1, _) = REALMS.with(|r| r.borrow()[0]);
                // Host setup may still write the realm's %Object.prototype%,
                // including an image member: nothing is locked before publication.
                assert_eq!(store(object_proto_1, "toLocaleString", 11.0), Ok(()), "setup write before publication");
                assert_eq!(get(object_proto_1, "toLocaleString"), 11f64.to_bits());
                let mut keep = crate::gc::RootedSlice::new();
                let mut objects = vec![(1u32, births(1, &scope, &mut keep))];
                // Under construction (nothing published) a default link asks
                // the host for the creation realm.
                let before = provider_calls();
                check_all("realm 1 under construction", &objects, &mut failures);
                assert!(provider_calls() > before, "before publication the default link resolves through the host");
                check_class("realm 1 under construction", 0x0B7E_C001, 1, &mut failures);
                check_null_proto_birth("realm 1 under construction", &mut failures);

                // A function literal and an array literal of realm 1.
                let function = scope.root_nanbox_u64(
                    crate::value::js_nanbox_pointer(crate::closure::js_closure_alloc(crate::fn_info!(plain_function, 0), 0) as i64).to_bits(),
                );
                let array = scope.root_nanbox_u64(crate::value::js_nanbox_pointer(crate::array::js_array_alloc(0) as i64).to_bits());

                // Publication: the DEC 250 lock starts here, as on main.
                let mut words = [0u64; FAMILIES];
                words[BuiltinProto::Object as usize] = object_proto_1;
                words[BuiltinProto::Array as usize] = array_proto_1;
                assert_eq!(unsafe { crate::object::builtin_proto_host::perry_host_realm_publish_pristine_v1(words.as_ptr(), FAMILIES as u32) }, 1);
                // The thread realm's cells are realm 1's.
                let ctor_1 = REALMS.with(|r| r.borrow()[0].3);
                let (thread_ctor, thread_proto) = crate::object::ensure_object_intrinsics();
                assert_eq!(thread_proto as u64, object_proto_1 & POINTER_MASK, "%Object.prototype% cell bound");
                assert_eq!(thread_ctor as u64, ctor_1 & POINTER_MASK, "%Object% cell bound");
                assert_eq!(crate::array::object_prototype_addr_if_resolved() as u64, object_proto_1 & POINTER_MASK);
                assert_eq!(crate::array::array_prototype_addr_if_resolved() as u64, array_proto_1 & POINTER_MASK, "%Array.prototype% row bound");
                assert!(
                    store(object_proto_1, "toString", 1.0).is_err(),
                    "after publication a program write of an image member is refused (DEC 250)"
                );
                // One realm published: every default-link follow is the cell,
                // with no call into the host.
                objects.push((1, births(1, &scope, &mut keep)));
                let before = provider_calls();
                check_all("realm 1 published", &objects, &mut failures);
                let published_calls = provider_calls() - before;
                if published_calls != 0 {
                    failures.push(format!("realm 1 published: {published_calls} host provider calls on default-link paths"));
                }
                // A class evaluated now: its prototype's parent is the cell too
                // (minting the class function may still ask the host for its
                // own %Function.prototype%, kind 1).
                let before = OBJECT_KIND_CALLS.load(std::sync::atomic::Ordering::SeqCst);
                check_class("realm 1 published", 0x0B7E_C002, 1, &mut failures);
                check_null_proto_birth("realm 1 published", &mut failures);
                if OBJECT_KIND_CALLS.load(std::sync::atomic::Ordering::SeqCst) != before {
                    failures.push("realm 1 published: class prototype parent asked the host".into());
                }

                // A second realm on the thread: the host withdraws, realm 2 is built.
                crate::object::builtin_proto_host::perry_host_realm_withdraw_pristine_v1();
                build_realm(2, &scope);
                objects.push((2, births(2, &scope, &mut keep)));
                // Later code of realm 2 runs; realm 1's objects keep realm 1's links.
                crate::gc::enter_test_realm(2);
                check_all("two realms", &objects, &mut failures);
                check_class("two realms", 0x0B7E_C003, 2, &mut failures);
                check_null_proto_birth("two realms", &mut failures);
                check_class("two realms, realm 1 code", 0x0B7E_C004, 1, &mut failures);
                if proto_of(function.get_nanbox_u64()) != function_proto_1 {
                    failures.push("realm 1 function literal: getPrototypeOf".into());
                }
                if proto_of(array.get_nanbox_u64()) != array_proto_1 {
                    failures.push("realm 1 array literal: getPrototypeOf".into());
                }
                for f in &failures {
                    eprintln!("OBJREALM-FAIL {f}");
                }
                assert!(failures.is_empty(), "{} creation-realm failures", failures.len());
            })
            .unwrap()
            .join()
            .unwrap();
    }
}
