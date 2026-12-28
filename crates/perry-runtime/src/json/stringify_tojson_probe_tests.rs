use super::*;

fn markers() -> Vec<&'static [u8]> {
    let mut names = vec![
        b"toJSON".as_slice(),
        b"__module__",
        crate::object::FETCH_SUBCLASS_HANDLE_FIELD,
    ];
    #[cfg(feature = "temporal")]
    names.push(crate::object::TEMPORAL_SUBCLASS_CELL_FIELD);
    names
}

unsafe fn check(bytes: &[u8]) {
    let expected = markers().iter().any(|name| *name == bytes);
    let header = crate::js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32);
    let value = JSValue::string_ptr(header);
    assert_eq!(key_may_carry_to_json(value), expected, "{bytes:?}");
    assert_eq!(marker_bytes_may_carry_to_json(bytes), expected, "{bytes:?}");
    assert_eq!(key_bytes_may_carry_to_json(bytes), expected, "{bytes:?}");
    // Preserve the previous probe's contract for runtime-valid stored values.
    let previous = markers()
        .iter()
        .any(|name| crate::string::js_string_key_matches_bytes(value, name));
    assert_eq!(key_may_carry_to_json(value), previous, "{bytes:?}");
}

#[test]
fn json_tojson_key_probe_matches_markers_and_all_single_byte_changes() {
    unsafe {
        for marker in markers() {
            check(marker);
            for at in 0..marker.len() {
                let mut bytes = marker.to_vec();
                for byte in 0..=255u8 {
                    bytes[at] = byte;
                    check(&bytes);
                }
            }
            for len in 0..marker.len() {
                check(&marker[..len]);
            }
            for byte in [0, b'_', b't', b'x', 0x80, 0xff] {
                let mut bytes = marker.to_vec();
                bytes.push(byte);
                check(&bytes);
                let mut bytes = vec![byte];
                bytes.extend_from_slice(marker);
                check(&bytes);
            }
        }
        for bytes in [
            b"active".as_slice(),
            b"toJson",
            b"TOJSON",
            b"_module_",
            b"__module___",
            b"t",
            b"_",
            b"",
            b"\xed\xa0\x80",
            b"t\0JSON",
        ] {
            check(bytes);
        }
        check(&vec![b't'; 4097]);
        check(&vec![b'_'; 4097]);
    }
}

#[test]
fn json_tojson_key_probe_rejects_inline_and_nonstring_values_without_allocation() {
    unsafe {
        let before = crate::arena::arena_total_bytes();
        for len in 0..=crate::value::SHORT_STRING_MAX_LEN {
            let mut bytes = vec![b'_'; len];
            for at in 0..len {
                for byte in 0..=127u8 {
                    bytes[at] = byte;
                    if let Some(value) = JSValue::try_short_string(&bytes) {
                        assert!(!key_may_carry_to_json(value));
                    }
                }
            }
            assert!(!key_may_carry_to_json(
                JSValue::try_short_string(&vec![b't'; len]).unwrap()
            ));
        }
        for value in [
            JSValue::null(),
            JSValue::undefined(),
            JSValue::number(f64::from(42)),
            JSValue::bool(true),
            JSValue::from_bits(crate::value::TAG_HOLE),
            JSValue::string_ptr(std::ptr::null_mut()),
        ] {
            assert!(!key_may_carry_to_json(value));
        }
        assert_eq!(crate::arena::arena_total_bytes(), before);
    }
}

#[test]
fn json_tojson_key_array_probe_observes_replacement_without_managed_scratch() {
    unsafe {
        let arr = crate::array::js_array_alloc_with_length(4);
        let scope = crate::gc::RuntimeHandleScope::new();
        let keys = scope.root_raw_mut_ptr(arr);
        let ordinary = JSValue::try_short_string(b"name").unwrap();
        for i in 0..4 {
            keys.with_mut_ptr(|keys| crate::array::js_array_set(keys, i, ordinary));
        }
        let view = |keys: *mut crate::ArrayHeader| crate::object::ObjectKeys::owned(keys);
        assert!(!keys.with_mut_ptr(|keys| keys_array_may_carry_to_json(view(keys))));
        for marker in markers() {
            for at in 0..4 {
                let value = JSValue::string_ptr(crate::js_string_from_bytes(
                    marker.as_ptr(),
                    marker.len() as u32,
                ));
                keys.with_mut_ptr(|keys| crate::array::js_array_set(keys, at, value));
                let before = crate::arena::arena_total_bytes();
                let roots = crate::gc::RuntimeHandleScope::active_len_for_tests();
                for _ in 0..100 {
                    assert!(keys.with_mut_ptr(|keys| keys_array_may_carry_to_json(view(keys))));
                }
                assert_eq!(crate::arena::arena_total_bytes(), before);
                assert_eq!(crate::gc::RuntimeHandleScope::active_len_for_tests(), roots);
                keys.with_mut_ptr(|keys| crate::array::js_array_set(keys, at, ordinary));
                assert!(!keys.with_mut_ptr(|keys| keys_array_may_carry_to_json(view(keys))));
            }
        }
        keys.with_mut_ptr(|arr: *mut crate::ArrayHeader| {
            let len = (*arr).length;
            (*arr).length = (*arr).capacity + 1;
            // A malformed header: the count it reports runs past its capacity.
            assert!(keys_array_may_carry_to_json(
                crate::object::ObjectKeys::new(arr, (*arr).length)
            ));
            (*arr).length = len;
            assert!(keys_array_may_carry_to_json(
                crate::object::ObjectKeys::new((arr as *mut u8).add(1).cast(), len)
            ));
        });
        assert!(keys_array_may_carry_to_json(
            crate::object::ObjectKeys::NONE
        ));
    }
}

#[cfg(unix)]
#[test]
fn json_tojson_marker_comparisons_stop_before_guard_page() {
    unsafe {
        let page = libc::sysconf(libc::_SC_PAGESIZE) as usize;
        let raw = libc::mmap(
            std::ptr::null_mut(),
            page * 2,
            libc::PROT_READ | libc::PROT_WRITE,
            libc::MAP_ANON | libc::MAP_PRIVATE,
            -1,
            0,
        );
        assert_ne!(raw, libc::MAP_FAILED);
        let base = raw.cast::<u8>();
        assert_eq!(
            libc::mprotect(base.add(page).cast(), page, libc::PROT_NONE),
            0
        );
        for marker in markers() {
            for len in 0..=marker.len() + 1 {
                let start = base.add(page - len);
                std::ptr::write_bytes(start, b'_', len);
                if len == marker.len() {
                    std::ptr::copy_nonoverlapping(marker.as_ptr(), start, len);
                }
                let bytes = std::slice::from_raw_parts(start, len);
                assert_eq!(
                    marker_bytes_may_carry_to_json(bytes),
                    markers().iter().any(|name| *name == bytes)
                );
            }
        }
        assert_eq!(libc::munmap(raw, page * 2), 0);
    }
}

// ─── #10696: the invalidation funnel behind the per-`class_id` memo ──────────
//
// `class_chain_may_have_to_json` is memoized per class id under three
// shape and epoch facts. The dangerous staleness direction is a cached `false` that
// should have become `true`, so every writer that can flip it that way must be
// IN the funnel. Each test below primes the memo with a `false`, performs one
// such write, and requires the answer to flip — so deleting that writer's bump
// makes the corresponding test fail, by name.

/// A unique-per-test class id that no other test or builtin claims.
fn probe_test_class_id(n: u32) -> u32 {
    0x7EEE_0000 | n
}

/// A canonical JS Number: enough to make the ordinary prototype read answer
/// `Some`, and safe for the root store's write barrier.
fn probe_test_method_bits() -> u64 {
    JSValue::number(1.0).bits()
}

#[test]
fn class_chain_tojson_memo_reuses_a_verdict_until_a_generation_moves() {
    let class_id = probe_test_class_id(0x01);
    super::test_reset_class_chain_tojson_recomputes();
    let first = super::test_class_chain_may_have_to_json(class_id);
    assert_eq!(super::test_class_chain_tojson_recomputes(), 1);
    assert_eq!(super::test_class_chain_may_have_to_json(class_id), first);
    assert_eq!(
        super::test_class_chain_tojson_recomputes(),
        1,
        "an unchanged generation pair must reuse the recorded verdict"
    );

    crate::object::prop_plan::prop_plan_epoch_bump();
    assert_eq!(super::test_class_chain_may_have_to_json(class_id), first);
    assert_eq!(
        super::test_class_chain_tojson_recomputes(),
        2,
        "a semantic property mutation must retire the entry"
    );

    crate::object::shapes::write_identity_word(
        crate::object::shapes::PROTO_ID_CLASS | u64::from(class_id),
        crate::value::TAG_UNDEFINED,
    );
    assert!(super::test_class_chain_may_have_to_json(class_id));
    assert_eq!(
        super::test_class_chain_tojson_recomputes(),
        3,
        "a class lookup-surface mutation must retire the entry"
    );
}

#[test]
fn class_chain_tojson_memo_never_disagrees_with_the_uncached_walk() {
    for n in 0x10..0x18u32 {
        let class_id = probe_test_class_id(n);
        assert_eq!(
            super::test_class_chain_may_have_to_json(class_id),
            super::test_class_chain_may_have_to_json_uncached(class_id),
        );
    }
}

#[test]
fn a_late_prototype_method_retires_the_cached_chain_verdict() {
    let class_id = probe_test_class_id(0x21);
    assert!(!super::test_class_chain_may_have_to_json(class_id));
    unsafe {
        crate::object::js_register_class_name(class_id, b"ProbeClass".as_ptr(), 10);
    }
    crate::object::class_prototype_set(class_id, "toJSON".to_string(), probe_test_method_bits());
    assert!(
        super::test_class_chain_may_have_to_json(class_id),
        "`C.prototype.toJSON = fn` after a first stringify must be observed"
    );
}

#[test]
fn a_late_class_prototype_object_retires_the_cached_chain_verdict() {
    let class_id = probe_test_class_id(0x31);
    assert!(!super::test_class_chain_may_have_to_json(class_id));
    let proto = crate::object::js_object_alloc(0, 0);
    assert!(!proto.is_null());
    crate::object::class_prototype_object_root_store(class_id, proto);
    assert!(
        super::test_class_chain_may_have_to_json(class_id),
        "a materialized `F.prototype` object can carry a later-added `toJSON`, \
         so it must retire the cached verdict"
    );
}

#[test]
fn a_late_decl_prototype_object_retires_the_cached_chain_verdict() {
    let class_id = probe_test_class_id(0x41);
    assert!(!super::test_class_chain_may_have_to_json(class_id));
    let proto = crate::object::js_object_alloc(0, 0);
    assert!(!proto.is_null());
    crate::object::class_decl_prototype_object_root_store(class_id, proto);
    assert!(
        super::test_class_chain_may_have_to_json(class_id),
        "the first reflective `C.prototype` / `instanceof` / getPrototypeOf \
         materializes a prototype OBJECT and must retire the cached verdict"
    );
}

#[test]
fn a_late_generic_origin_edge_retires_the_cached_chain_verdict() {
    let generic = probe_test_class_id(0x51);
    let specialization = probe_test_class_id(0x52);
    let proto = crate::object::js_object_alloc(0, 0);
    assert!(!proto.is_null());
    crate::object::class_decl_prototype_object_root_store(generic, proto);
    assert!(super::test_class_chain_may_have_to_json(generic));
    assert!(!super::test_class_chain_may_have_to_json(specialization));
    crate::object::js_register_class_generic_origin(specialization, generic);
    assert!(
        super::test_class_chain_may_have_to_json(specialization),
        "a generic-origin edge redirects both prototype-object readers and \
         the ordinary prototype read's chain hop, so it must retire the entry"
    );
}

#[test]
fn a_static_store_never_resurrects_a_deleted_prototype_key() {
    let class_id = probe_test_class_id(0x61);
    unsafe {
        crate::object::js_register_class_name(class_id, b"ProbeClass".as_ptr(), 10);
    }
    crate::object::class_prototype_set(class_id, "toJSON".to_string(), probe_test_method_bits());
    assert!(super::test_class_chain_may_have_to_json(class_id));
    // Delete the physical prototype property. The conservative chain probe
    // may still defer for a materialized holder, but it must agree with
    // its uncached walk and the property itself must stay absent.
    let proto = crate::object::class_decl_prototype_value(class_id);
    let key = crate::string::js_string_from_bytes(b"toJSON".as_ptr(), 6);
    {
        crate::object::js_object_delete_field(
            (proto.to_bits() & crate::value::POINTER_MASK) as *mut crate::object::ObjectHeader,
            key,
        );
    }
    assert_eq!(
        super::test_class_chain_may_have_to_json(class_id),
        super::test_class_chain_may_have_to_json_uncached(class_id)
    );
    // The static side lives on the class function object, the prototype side
    // on the prototype: `C.toJSON = 1` cannot bring the prototype key back.
    crate::object::class_dynamic_prop_root_store(
        class_id,
        "toJSON",
        f64::from_bits(probe_test_method_bits()),
    );
    assert!(
        crate::object::js_object_get_field_by_name(
            (crate::object::class_decl_prototype_value(class_id).to_bits()
                & crate::value::POINTER_MASK) as *const crate::object::ObjectHeader,
            key,
        )
        .is_undefined(),
        "a static store must not re-expose a deleted prototype method"
    );
}

// ─── #10696: the cheap `Object.prototype` signature comparison ───────────────

#[test]
fn object_proto_signature_fast_match_agrees_with_the_validated_builder() {
    unsafe {
        super::invalidate_object_proto_tojson_state();
        let first = super::object_proto_may_have_to_json();
        let cached = super::OBJECT_PROTO_TOJSON_SIGNATURE
            .with(std::cell::Cell::get)
            .expect("a verdict was recorded under a signature");
        assert_eq!(
            super::object_proto_tojson_signature(),
            Some(cached),
            "the validated builder must reproduce the recorded signature"
        );
        assert!(
            super::object_proto_tojson_signature_matches(&cached),
            "the cheap comparison must agree with the validated builder"
        );

        super::test_reset_object_proto_tojson_recomputes();
        for _ in 0..64 {
            assert_eq!(super::object_proto_may_have_to_json(), first);
        }
        assert_eq!(
            super::test_object_proto_tojson_recomputes(),
            0,
            "an unchanged signature must not recompute"
        );

        crate::object::prop_plan::prop_plan_epoch_bump();
        assert!(
            !super::object_proto_tojson_signature_matches(&cached),
            "a semantic property mutation must be a signature miss"
        );
        assert_eq!(super::object_proto_may_have_to_json(), first);
        assert_eq!(super::test_object_proto_tojson_recomputes(), 1);
    }
}

#[test]
fn object_proto_signature_fast_match_rejects_a_replaced_prototype_address() {
    unsafe {
        super::invalidate_object_proto_tojson_state();
        let _ = super::object_proto_may_have_to_json();
        let cached = super::OBJECT_PROTO_TOJSON_SIGNATURE
            .with(std::cell::Cell::get)
            .expect("a verdict was recorded under a signature");
        // A relocation rewrites `CACHED_OBJECT_PROTO_BITS` (a GC mutable
        // root), which is exactly what the comparison re-reads. Simulate the
        // rewritten root and require a miss rather than a stale hit.
        let saved = CACHED_OBJECT_PROTO_BITS.with(|c| c.get());
        CACHED_OBJECT_PROTO_BITS.with(|c| c.set(saved ^ 0x40));
        assert!(!super::object_proto_tojson_signature_matches(&cached));
        CACHED_OBJECT_PROTO_BITS.with(|c| c.set(0));
        assert!(!super::object_proto_tojson_signature_matches(&cached));
        CACHED_OBJECT_PROTO_BITS.with(|c| c.set(saved));
        assert!(super::object_proto_tojson_signature_matches(&cached));
    }
}

/// Sabotage proof that the magnitude guard on the two header reads is live,
/// not decoration. Every other miss in this comparison is decided by an
/// equality test, so a root that is not an address AT ALL — a `POINTER_TAG`
/// payload carrying a registry handle id — is the one shape that reaches the
/// dereference. `try_read_gc_header` declines it before
/// `addr - GC_HEADER_SIZE` is formed; the bare cast this replaced read
/// unmapped low memory instead (segfaults on Linux, masked on macOS by
/// mimalloc page retention — #4665/#4800).
#[test]
fn object_proto_signature_fast_match_declines_a_handle_band_root() {
    unsafe {
        let saved = CACHED_OBJECT_PROTO_BITS.with(|c| c.get());
        let handle = crate::value::addr_class::HANDLE_BAND_MAX as u64 - 0x40;
        CACHED_OBJECT_PROTO_BITS.with(|c| c.set(crate::value::POINTER_TAG | handle));
        // Everything else in the signature is arranged to MATCH, so the
        // guard is the only thing left that can decline it.
        let cached = super::ObjectProtoToJsonSignature {
            proto_addr: handle as usize,
            keys_addr: 0,
            keys_len: 0,
            obj_flags: 0,
            class_id: 0,
            semantic_epoch: crate::object::prop_plan::prop_plan_semantic_epoch(),
        };
        assert!(
            !crate::value::addr_class::is_plausible_heap_addr(cached.proto_addr),
            "fixture must start with a NON-address root, or the verdict below is vacuous"
        );
        assert!(
            !super::object_proto_tojson_signature_matches(&cached),
            "a handle-band root must be declined by the magnitude guard"
        );
        CACHED_OBJECT_PROTO_BITS.with(|c| c.set(saved));
        super::invalidate_object_proto_tojson_state();
    }
}

#[test]
fn class_chain_tojson_memo_holds_every_shape_of_one_nested_literal() {
    // `{a:{b:{c:{d:{e:1}}}}}` is FIVE distinct object-literal shapes, hence
    // five consecutive anon shape class ids, all live within a single
    // serialization walk. A table that evicts any pair of them pays a full
    // 448-instruction registry walk on EVERY operation — which is what a
    // 16-slot table indexed by `>> 12` did (#10696).
    let ids: Vec<u32> = (0..5).map(|n| probe_test_class_id(0x70 + n)).collect();
    super::test_reset_class_chain_tojson_recomputes();
    for _ in 0..50 {
        for &id in &ids {
            let _ = super::test_class_chain_may_have_to_json(id);
        }
    }
    assert_eq!(
        super::test_class_chain_tojson_recomputes(),
        ids.len() as u64,
        "consecutive shape ids of one walk must each keep their own slot"
    );
}

// ─── plain-record admission for anon shape classes (#10529) ──────────────────

#[test]
fn only_a_surface_free_anon_shape_is_a_plain_record() {
    let plain = crate::object::js_object_alloc(0, 0);
    assert!(unsafe { super::object_is_plain_record(plain) });

    let never_registered = probe_test_class_id(0x81);
    assert!(
        !unsafe {
            super::object_is_plain_record(crate::object::js_object_alloc(never_registered, 0))
        },
        "a class id that is not a registered anon shape is a real class"
    );

    let anon = probe_test_class_id(0x82);
    unsafe { crate::object::declarations::test_declare_anonymous(anon) };
    assert!(unsafe { super::object_is_plain_record(crate::object::js_object_alloc(anon, 0)) });

    // A declared descriptor has its own identity even when its body is empty.
    let named = probe_test_class_id(0x83);
    unsafe {
        crate::object::js_register_class_name(named, b"Declared".as_ptr(), 8);
    }
    assert!(!unsafe { super::object_is_plain_record(crate::object::js_object_alloc(named, 0)) });

    let with_proto_object = probe_test_class_id(0x84);
    unsafe { crate::object::declarations::test_declare_anonymous(with_proto_object) };
    let proto = crate::object::js_object_alloc(0, 0);
    crate::object::class_prototype_object_root_store(with_proto_object, proto);
    assert!(
        !unsafe {
            super::object_is_plain_record(crate::object::js_object_alloc(with_proto_object, 0))
        },
        "a materialized prototype object can carry arbitrary properties"
    );
}

#[test]
fn a_late_prototype_to_json_retires_a_cached_plain_record_verdict() {
    let anon = probe_test_class_id(0x91);
    unsafe { crate::object::declarations::test_declare_anonymous(anon) };
    let receiver = crate::object::js_object_alloc(anon, 0);
    assert!(unsafe { super::object_is_plain_record(receiver) });
    let proto = crate::object::js_object_alloc(0, 1);
    crate::object::test_seed_class_prototype_object_root(anon, proto as usize);
    crate::object::class_prototype_set(anon, "toJSON".to_string(), probe_test_method_bits());
    assert!(
        !unsafe { super::object_is_plain_record(receiver) },
        "a cached plain-record verdict must not outlive a prototype `toJSON`"
    );
}

#[test]
fn object_literal_shapes_reach_the_flat_emitter() {
    fn output(value: JSValue) -> Vec<u8> {
        let mut scratch = [0; crate::value::SHORT_STRING_MAX_LEN];
        let (ptr, len) =
            crate::string::str_bytes_from_jsvalue(f64::from_bits(value.bits()), &mut scratch)
                .unwrap();
        unsafe { std::slice::from_raw_parts(ptr, len as usize).to_vec() }
    }
    unsafe {
        let text = "{\"a\":1,\"b\":\"x\"}";
        let source = crate::js_string_from_bytes(text.as_ptr(), text.len() as u32);
        let value = super::super::test_json_parse_direct(source);
        let scope = crate::gc::RuntimeHandleScope::new();
        let value = scope.root_nanbox_u64(value.bits());
        let obj = || (value.get_nanbox_f64().to_bits() & POINTER_MASK) as *mut crate::ObjectHeader;
        // Warm the default-prototype lookup through the rooted general probe;
        // the flat emitter declines the allocating first lookup by design.
        assert!(super::to_json_definitely_absent(obj() as *const u8));

        // What HIR does to a closed-shape literal: an anon shape class.
        let anon = probe_test_class_id(0xA1);
        crate::object::declarations::test_declare_anonymous(anon);
        (*obj()).class_id = anon;
        let bits = value.get_nanbox_f64().to_bits();
        let result = super::super::stringify_flat::try_object(bits)
            .expect("an anon-shape literal is a plain record");
        assert_eq!(output(result), text.as_bytes());

        // A real class with the same own fields must keep the general walk.
        let declared = probe_test_class_id(0xA2);
        crate::object::js_register_class_name(declared, b"Declared".as_ptr(), 8);
        (*obj()).class_id = declared;
        let bits = value.get_nanbox_f64().to_bits();
        assert!(super::super::stringify_flat::try_object(bits).is_none());
        assert!(super::super::stringify_record_output::try_object(bits).is_none());

        // And the anon shape stops qualifying once its class grows a `toJSON`.
        (*obj()).class_id = anon;
        let proto = crate::object::js_object_alloc(0, 1);
        crate::object::test_seed_class_prototype_object_root(anon, proto as usize);
        crate::object::class_prototype_set(anon, "toJSON".to_string(), probe_test_method_bits());
        let bits = value.get_nanbox_f64().to_bits();
        assert!(super::super::stringify_flat::try_object(bits).is_none());
        assert!(super::super::stringify_record_output::try_object(bits).is_none());
    }
}

// ─── #10696: the plain-member admission behind the direct object walk ────────

/// Parse `text` and keep the result rooted in `scope`.
unsafe fn parsed<'s>(
    scope: &'s crate::gc::RuntimeHandleScope,
    text: &str,
) -> crate::gc::RuntimeHandle<'s> {
    let source = crate::js_string_from_bytes(text.as_ptr(), text.len() as u32);
    scope.root_nanbox_u64(super::super::test_json_parse_direct(source).bits())
}

unsafe fn keys_of(value: &crate::gc::RuntimeHandle<'_>) -> crate::object::ObjectKeys {
    let obj = (value.get_nanbox_f64().to_bits() & POINTER_MASK) as *const crate::ObjectHeader;
    crate::object::object_keys(obj)
}

#[test]
fn member_keys_scan_answers_both_questions_it_fuses() {
    unsafe {
        let scope = crate::gc::RuntimeHandleScope::new();
        for text in [
            r#"{"a":1}"#,
            r#"{"a":1,"b":2,"c":3}"#,
            r#"{"1":1,"b":2}"#,
            r#"{"b":2,"10":1}"#,
            r#"{"01":1,"b":2}"#,
            r#"{"4294967295":1}"#,
            r#"{"toJSON":1}"#,
            r#"{"a":1,"toJSON":2,"3":3}"#,
            r#"{"tojson":1,"_x":2,"toJSONx":3}"#,
            r#"{"__module__":1}"#,
            r#"{"-1":1,"1.5":2," 1":3}"#,
            r#"{}"#,
        ] {
            let value = parsed(&scope, text);
            let keys = keys_of(&value);
            let expected = if keys_array_may_carry_to_json(keys) {
                None
            } else {
                Some(crate::object::keys_contain_array_index(keys))
            };
            assert_eq!(super::member_keys_scan(keys), expected, "{text}");
        }
        // A malformed keys array declines, as `keys_array_may_carry_to_json` does.
        let value = parsed(&scope, r#"{"a":1,"b":2}"#);
        let keys = keys_of(&value);
        assert_eq!(
            super::member_keys_scan(crate::object::ObjectKeys::new(
                keys.arr(),
                keys.count() + 64
            )),
            None
        );
        assert_eq!(
            super::member_keys_scan(crate::object::ObjectKeys::new(
                (keys.arr() as *mut u8).add(1).cast(),
                keys.count()
            )),
            None
        );
    }
}

#[test]
fn plain_object_member_admits_only_what_the_member_dispatch_would_walk() {
    unsafe {
        let scope = crate::gc::RuntimeHandleScope::new();
        let plain = parsed(&scope, r#"{"a":1,"b":{"c":2}}"#);
        let obj = |v: &crate::gc::RuntimeHandle<'_>| {
            (v.get_nanbox_f64().to_bits() & POINTER_MASK) as *mut crate::ObjectHeader
        };
        // Warm the default-prototype lookup through the rooted general probe;
        // the admission declines the allocating first lookup by design.
        assert!(super::to_json_definitely_absent(obj(&plain) as *const u8));

        let mut proof = false;
        let bits = plain.get_nanbox_f64().to_bits();
        let (ptr, member) = super::plain_object_member(bits, &mut proof)
            .expect("a parsed record with no toJSON anywhere is a plain member");
        assert_eq!(ptr, obj(&plain) as *const u8);
        assert!(proof, "the stringify-wide half is established on first use");
        assert_eq!(member.keys, crate::object::object_keys(obj(&plain)));
        assert_eq!(
            member.live_slots,
            crate::object::object_live_slot_count(obj(&plain))
        );
        assert!(!member.has_index_key);

        let indexed = parsed(&scope, r#"{"b":1,"2":2}"#);
        let (_, member) =
            super::plain_object_member(indexed.get_nanbox_f64().to_bits(), &mut proof).unwrap();
        assert!(member.has_index_key);

        // An anon-shape literal qualifies; a declared class does not.
        let anon = probe_test_class_id(0xB1);
        crate::object::declarations::test_declare_anonymous(anon);
        (*obj(&plain)).class_id = anon;
        assert!(super::plain_object_member(bits, &mut proof).is_some());
        let declared = probe_test_class_id(0xB2);
        crate::object::js_register_class_name(declared, b"Declared".as_ptr(), 8);
        (*obj(&plain)).class_id = declared;
        assert!(super::plain_object_member(bits, &mut proof).is_none());
        (*obj(&plain)).class_id = 0;

        // Not objects, or objects whose own keys can carry a `toJSON`.
        let array = parsed(&scope, "[1,2]");
        let with_to_json = parsed(&scope, r#"{"toJSON":1}"#);
        for declined in [
            array.get_nanbox_f64().to_bits(),
            with_to_json.get_nanbox_f64().to_bits(),
            JSValue::number(1.0).bits(),
            JSValue::try_short_string(b"ab").unwrap().bits(),
            crate::value::POINTER_TAG | 0x40,
        ] {
            assert!(super::plain_object_member(declined, &mut proof).is_none());
        }

        // A recorded prototype (a fact of the receiver's shape): declined.
        let inherits = parsed(&scope, r#"{"a":1}"#);
        let proto = crate::object::js_object_alloc(0, 0);
        crate::object::prototype_chain::object_set_user_prototype(
            obj(&inherits) as usize,
            crate::value::js_nanbox_pointer(proto as i64).to_bits(),
        );
        assert_eq!(
            crate::object::prototype_chain::object_static_prototype(obj(&inherits) as usize),
            Some(crate::value::js_nanbox_pointer(proto as i64).to_bits()),
            "fixture must record a prototype"
        );
        assert!(
            super::plain_object_member(inherits.get_nanbox_f64().to_bits(), &mut proof).is_none()
        );

        // The stringify-wide half is re-asked only once the walk cleared it,
        // and an armed one-shot suppression then declines.
        proof = false;
        SUPPRESS_NEXT_TO_JSON.with(|c| c.set(true));
        assert!(super::plain_object_member(bits, &mut proof).is_none());
        assert!(!proof);
        SUPPRESS_NEXT_TO_JSON.with(|c| c.set(false));
        assert!(super::plain_object_member(bits, &mut proof).is_some());
        assert!(proof);
    }
}

#[test]
fn object_keys_and_live_slot_count_is_both_probes_at_once() {
    unsafe {
        let scope = crate::gc::RuntimeHandleScope::new();
        for text in [
            r#"{"a":1}"#,
            r#"{"a":1,"b":2,"c":3,"d":4,"e":5,"f":6,"g":7,"h":8,"i":9}"#,
            "{}",
        ] {
            let value = parsed(&scope, text);
            let obj =
                (value.get_nanbox_f64().to_bits() & POINTER_MASK) as *const crate::ObjectHeader;
            assert_eq!(
                crate::object::object_keys_and_live_slot_count(obj),
                (
                    crate::object::object_keys(obj),
                    crate::object::object_live_slot_count(obj)
                ),
                "{text}"
            );
        }
        let empty = crate::object::js_object_alloc(0, 0);
        assert_eq!(
            crate::object::object_keys_and_live_slot_count(empty),
            (
                crate::object::object_keys(empty),
                crate::object::object_live_slot_count(empty)
            )
        );
    }
}

#[test]
fn to_json_index_key_is_the_decimal_index() {
    for index in [0usize, 7, 10, 1_234_567, usize::MAX] {
        super::set_to_json_key_index(index);
        let key = unsafe { super::current_to_json_key_arg() };
        let mut scratch = [0; crate::value::SHORT_STRING_MAX_LEN];
        let (ptr, len) = crate::string::str_bytes_from_jsvalue(key, &mut scratch).unwrap();
        let bytes = unsafe { std::slice::from_raw_parts(ptr, len as usize) };
        assert_eq!(bytes, index.to_string().as_bytes());
    }
    super::reset_to_json_key();
}

extern "C" fn declared_test_method(_this: f64) -> f64 {
    1.0
}

/// A declared class with one compiled method, as codegen registers it, and
/// its declared prototype object built.
fn declared_class_with_prototype(class_id: u32, method: &str, parent: Option<u32>) {
    unsafe {
        crate::object::js_register_class_name(class_id, b"Declared".as_ptr(), 8);
        crate::object::js_register_class_method_with_entry(
            class_id as i64,
            method.as_ptr(),
            method.len() as i64,
            declared_test_method as *const () as usize as i64,
            0,
            0,
            0,
            0,
        );
    }
    if let Some(parent) = parent {
        crate::object::js_register_class_parent(class_id, parent);
    }
    let _ = crate::object::class_decl_prototype_value(class_id);
}

/// JSTR1 A: a declared class instance whose holders (its class's and its
/// parent's declared prototypes, then `%Object.prototype%`) list no `toJSON`
/// is answered "absent" from those shapes, by both the rooted probe and the
/// walk's allocation-free one; a `toJSON` on either prototype keeps the
/// generic read. Before, every class with a prototype holder declined to the
/// generic `toJSON` read once per serialized instance.
#[test]
fn a_declared_class_instance_without_to_json_is_answered_from_its_holders() {
    let _no_gc = crate::gc::GcSuppressScope::new();
    let _ = crate::object::builtin_prototype_value("Object");
    let (base, derived) = (0x7D60, 0x7D61);
    declared_class_with_prototype(base, "m", None);
    declared_class_with_prototype(derived, "n", Some(base));
    let instance = crate::object::js_object_alloc(derived, 0);
    crate::object::js_object_set_field_by_name(instance, crate::string::canonical_key(b"a"), 1.0);
    let ptr = instance as *const u8;
    unsafe {
        assert!(super::class_chain_may_have_to_json((*instance).class_id));
        assert!(super::class_holders_lack_to_json(ptr));
        assert!(to_json_definitely_absent(ptr));
        assert!(!inherited_to_json_possible_without_gc(ptr, false));
    }

    // `toJSON` on the parent's declared prototype: the generic read stays.
    let (with_base, with_derived) = (0x7D62, 0x7D63);
    declared_class_with_prototype(with_base, "toJSON", None);
    declared_class_with_prototype(with_derived, "n", Some(with_base));
    let inherits = crate::object::js_object_alloc(with_derived, 0);
    let ptr = inherits as *const u8;
    unsafe {
        assert!(!super::class_holders_lack_to_json(ptr));
        assert!(!to_json_definitely_absent(ptr));
        assert!(inherited_to_json_possible_without_gc(ptr, false));
    }
    assert!(matches!(
        unsafe { super::object_get_to_json(ptr) },
        super::ToJson::Called(_)
    ));
}

/// Which values of a member skip the lookup of `toJSON`: an object and an array
/// that nothing gave one. A value of another kind, a buffer included, answers
/// `false` and takes the lookup.
#[test]
fn a_plain_member_skips_the_lookup_of_to_json() {
    let _no_gc = crate::gc::GcSuppressScope::new();
    let _ = crate::object::builtin_prototype_value("Object");
    let object = |key: &[u8]| {
        let object = crate::object::js_object_alloc_plain(1);
        crate::object::js_object_set_field_by_name(object, crate::string::canonical_key(key), 1.0);
        object as *const u8
    };
    let array = || crate::array::js_array_alloc(1);
    let named = array();
    crate::array::js_array_set_string_key(named, crate::string::canonical_key(b"toJSON"), 1.0);
    let walked = |ptr: *const u8| {
        let mut proof = false;
        unsafe { plain_object_member(make_pointer_bits(ptr), &mut proof) }.is_some()
    };
    unsafe {
        // Answers the first question about Object.prototype, which can allocate.
        assert!(to_json_definitely_absent(object(b"a")));
        assert!(walked(object(b"a")));
        assert!(!walked(object(b"toJSON")));
        assert!(plain_array_lacks_to_json(array() as *const u8));
        assert!(!plain_array_lacks_to_json(named as *const u8));
        for other in [
            crate::buffer::js_buffer_alloc(2, 0) as *const u8,
            crate::buffer::js_uint8array_alloc(2) as *const u8,
            crate::map::js_map_alloc(0) as *const u8,
        ] {
            assert!(!walked(other));
            assert!(!plain_array_lacks_to_json(other));
        }
    }
}
