use super::*;
use crate::value::js_nanbox_pointer;

unsafe fn fixture() -> (f64, f64, f64) {
    let _stable = crate::gc::GcSuppressScope::new();
    build_iterator_prototypes();
    let proto = crate::object::builtin_prototype_value("Array");
    let sym = js_nanbox_pointer(crate::symbol::well_known_symbol("iterator") as i64);
    let original = crate::symbol::js_object_get_symbol_property(proto, sym);
    let obj = crate::object::shaped_symbols::owner_object(
        crate::value::js_nanbox_get_pointer(proto) as usize,
    )
    .unwrap();
    // Other runtime tests restore JS values after mutation, which leaves
    // ConstFn revoked. Isolate this test's entry fixture explicitly.
    super::super::shapes::learn_object_constfn_lanes(obj, |_, bits| bits == original.to_bits());
    let array = js_nanbox_pointer(crate::array::js_array_alloc(0) as i64);
    let addr = crate::array::array_prototype_addr();
    let proto_shape = super::super::shapes::object_shape_record(obj).unwrap();
    let own_slots =
        crate::array::array_elements_ptr(proto_shape.keys() as *const crate::array::ArrayHeader);
    let entries = (0..proto_shape.logical_key_count())
        .map(|i| (i, *own_slots.add(i as usize), proto_shape.constfn_info(i)))
        .collect::<Vec<_>>();
    let next_proto = ARRAY_ITERATOR_PROTOTYPE_PTR.load(Ordering::Acquire) as *const ObjectHeader;
    let next_shape = super::super::shapes::object_shape_record(next_proto).unwrap();
    let next_slots =
        crate::array::array_elements_ptr(next_shape.keys() as *const crate::array::ArrayHeader);
    assert_eq!(
        crate::array::js_array_record_needs_iterator(array),
        0,
        "entry fixture must be eligible: proto={:x} addr={addr:x} entries={entries:?} next_builtin={} next_key={:x} atom_key={:x} next_info={:?}",
        obj as usize,
        array_record_next_is_builtin(),
        *next_slots,
        JSValue::string_ptr(
            crate::string::intern_ascii_literal(b"next") as *mut crate::StringHeader
        )
        .bits(),
        next_shape.constfn_info(0)
    );
    (array, proto, sym)
}

#[test]
fn array_record_shape_carrier_survives_growth_and_rejects_wrong_body() {
    unsafe {
        let _stable = crate::gc::GcSuppressScope::new();
        let (array, proto, sym) = fixture();
        let raw = crate::value::js_nanbox_get_pointer(array) as *mut crate::array::ArrayHeader;
        crate::object::own_override::as_builtin_definition(|| {
            crate::symbol::js_object_set_symbol_property(array, sym, 33.0)
        });
        let owner = crate::object::shaped_symbols::owner_object(raw as usize).unwrap();
        assert!(super::super::shapes::object_shape_record(owner).is_some());
        let grown = crate::array::js_array_grow(crate::array::clean_arr_ptr_mut(raw), 100);
        assert_eq!(
            crate::symbol::js_object_get_symbol_property(js_nanbox_pointer(grown as i64), sym),
            33.0
        );
        let original = crate::symbol::js_object_get_symbol_property(proto, sym);
        let next_proto =
            ARRAY_ITERATOR_PROTOTYPE_PTR.load(Ordering::Acquire) as *const ObjectHeader;
        let wrong = f64::from_bits(super::super::js_object_get_field(next_proto, 0).bits());
        crate::object::own_override::as_builtin_definition(|| {
            crate::symbol::js_object_set_symbol_property(proto, sym, wrong)
        });
        let bag = crate::object::shaped_symbols::owner_object(crate::value::js_nanbox_get_pointer(
            proto,
        ) as usize)
        .unwrap();
        super::super::shapes::learn_object_constfn_lanes(bag, |_, bits| bits == wrong.to_bits());
        let fresh = js_nanbox_pointer(crate::array::js_array_alloc(0) as i64);
        assert_eq!(crate::array::js_array_record_needs_iterator(fresh), 1);
        crate::object::own_override::as_builtin_definition(|| {
            crate::symbol::js_object_set_symbol_property(proto, sym, original)
        });
    }
}

#[test]
fn array_record_absent_close_proof_revokes() {
    unsafe {
        let _stable = crate::gc::GcSuppressScope::new();
        fixture();
        assert!(array_record_close_is_absent());
        // A program cannot add `return` to the sealed %ArrayIteratorPrototype%
        // (decision 250), so the revoking `return` is carried by a stand-in
        // family prototype that is published in its place and chained to the
        // shared parent.
        let proto = ARRAY_ITERATOR_PROTOTYPE_PTR.load(Ordering::Acquire) as *mut ObjectHeader;
        let shared = crate::value::js_nanbox_get_pointer(f64::from_bits(
            super::super::shapes::object_prototype_word(proto),
        )) as *mut ObjectHeader;
        let fake = js_object_alloc(0, 0);
        let key = crate::string::intern_ascii_literal(b"return");
        super::super::js_object_set_field_by_name(fake, key, 1.0);
        chain_to(fake, shared);
        crate::array::note_array_iteration_write();
        ARRAY_ITERATOR_PROTOTYPE_PTR.store(fake as i64, Ordering::Release);
        assert!(!array_record_close_is_absent());
        build_iterator_prototypes();
    }
}

#[test]
fn array_record_alias_guard_reads_the_live_shape() {
    unsafe {
        let _stable = crate::gc::GcSuppressScope::new();
        let (array, _, sym) = fixture();
        let raw = crate::value::js_nanbox_get_pointer(array) as *mut crate::array::ArrayHeader;
        let grown = crate::array::js_array_grow(raw, 100);
        assert_ne!(raw, grown);
        crate::object::own_override::as_builtin_definition(|| {
            crate::symbol::js_object_set_symbol_property(js_nanbox_pointer(grown as i64), sym, 33.0)
        });
        assert_eq!(crate::array::js_array_record_needs_iterator(array), 1);
    }
}

#[test]
fn array_record_other_members_keep_the_array_representation() {
    unsafe {
        let _stable = crate::gc::GcSuppressScope::new();
        let (array, _, _) = fixture();
        let key = crate::string::intern_ascii_literal(b"unrelated");
        let raw = crate::value::js_nanbox_get_pointer(array) as *mut crate::array::ArrayHeader;
        crate::array::array_named_property_set(raw, key, 42.0);
        let symbol = js_nanbox_pointer(crate::symbol::well_known_symbol("toStringTag") as i64);
        crate::object::own_override::as_builtin_definition(|| {
            crate::symbol::js_object_set_symbol_property(array, symbol, 99.0)
        });
        assert_eq!(crate::array::js_array_record_needs_iterator(array), 0);
    }
}

#[test]
fn array_record_own_shape_guard() {
    unsafe {
        let _stable = crate::gc::GcSuppressScope::new();
        let (array, _, sym) = fixture();
        crate::object::own_override::as_builtin_definition(|| {
            crate::symbol::js_object_set_symbol_property(
                array,
                sym,
                f64::from_bits(crate::value::TAG_UNDEFINED),
            )
        });
        assert_eq!(crate::array::js_array_record_needs_iterator(array), 1);
    }
}

#[test]
fn array_record_prototype_member_guard() {
    unsafe {
        let _stable = crate::gc::GcSuppressScope::new();
        let (array, proto, sym) = fixture();
        let original = crate::symbol::js_object_get_symbol_property(proto, sym);
        crate::object::own_override::as_builtin_definition(|| {
            crate::symbol::js_object_set_symbol_property(
                proto,
                sym,
                f64::from_bits(crate::value::TAG_UNDEFINED),
            )
        });
        assert_eq!(crate::array::js_array_record_needs_iterator(array), 1);
        crate::object::own_override::as_builtin_definition(|| {
            crate::symbol::js_object_set_symbol_property(proto, sym, original)
        });
    }
}

#[test]
fn array_record_next_accessor_shape_guard() {
    unsafe {
        let _stable = crate::gc::GcSuppressScope::new();
        let (array, _, _) = fixture();
        let proto = ARRAY_ITERATOR_PROTOTYPE_PTR.load(Ordering::Acquire) as *mut ObjectHeader;
        let getter = super::super::js_object_get_field(proto, 0);
        let key = crate::string::intern_ascii_literal(b"next");
        crate::object::own_override::as_builtin_definition(|| {
            super::super::js_object_define_accessor(
                js_nanbox_pointer(proto as i64),
                f64::from_bits(JSValue::string_ptr(key as *mut crate::StringHeader).bits()),
                f64::from_bits(getter.bits()),
                f64::from_bits(crate::value::TAG_UNDEFINED),
            )
        });
        assert_eq!(crate::array::js_array_record_needs_iterator(array), 1);
    }
}

#[test]
fn array_record_next_constfn_body_guard() {
    unsafe {
        let _stable = crate::gc::GcSuppressScope::new();
        let (array, _, _) = fixture();
        let proto = ARRAY_ITERATOR_PROTOTYPE_PTR.load(Ordering::Acquire) as *mut ObjectHeader;
        let other = MAP_ITERATOR_PROTOTYPE_PTR.load(Ordering::Acquire) as *const ObjectHeader;
        let wrong = super::super::js_object_get_field(other, 0);
        crate::object::own_override::as_builtin_definition(|| {
            super::super::js_object_set_field(proto, 0, wrong)
        });
        super::super::shapes::learn_object_constfn_lanes(proto, |slot, bits| {
            slot == 0 && bits == wrong.bits()
        });
        assert!(
            super::super::shapes::object_shape_record(proto)
                .unwrap()
                .constfn_info(0)
                .is_some()
        );
        assert_eq!(crate::array::js_array_record_needs_iterator(array), 1);
    }
}

#[test]
fn array_record_next_shape_guard() {
    unsafe {
        let _stable = crate::gc::GcSuppressScope::new();
        let (array, _, _) = fixture();
        let proto = ARRAY_ITERATOR_PROTOTYPE_PTR.load(Ordering::Acquire) as *mut ObjectHeader;
        crate::object::own_override::as_builtin_definition(|| {
            super::super::js_object_set_field(proto, 0, JSValue::undefined())
        });
        assert_eq!(crate::array::js_array_record_needs_iterator(array), 1);
    }
}

#[test]
fn array_record_rejects_other_brands_and_custom_prototype() {
    let _guard = crate::typed_feedback::typed_feedback_test_lock();
    struct RestoreArrayGuard(bool, u8);
    impl Drop for RestoreArrayGuard {
        fn drop(&mut self) {
            crate::object::prototype_chain::test_swap_array_static_proto_recorded(self.0);
            crate::array::test_swap_array_index_fast_path_invalidated(self.1);
        }
    }
    // This test's private custom-prototype array dies with its thread. Restore
    // the process summary so later guard tests still check their real premise.
    let _restore = RestoreArrayGuard(
        crate::object::prototype_chain::array_static_proto_recorded(),
        crate::array::PERRY_ARRAY_INDEX_FAST_PATH_INVALIDATED.load(Ordering::Relaxed),
    );
    unsafe {
        let _stable = crate::gc::GcSuppressScope::new();
        let (array, _, _) = fixture();
        assert_eq!(crate::array::js_array_record_needs_iterator(42.0), 1);
        let text = crate::string::js_string_from_bytes(b"[1]".as_ptr(), 3);
        let lazy = crate::json_tape::with_built_tape(b"[1]", |tape| {
            crate::json_tape::alloc_lazy_array(tape, 0, 1, text)
        })
        .unwrap();
        assert!(crate::json_tape::is_lazy_array(lazy));
        // No array re-parenting recorded: the lazy array's iteration member is
        // the intrinsic one, so the counted record admits it unforced.
        crate::object::prototype_chain::test_swap_array_static_proto_recorded(false);
        assert_eq!(
            crate::array::js_array_record_needs_iterator(js_nanbox_pointer(lazy as i64)),
            0,
            "a lazy array takes the counted record; its read policy materializes"
        );
        assert!(
            crate::json_tape::is_lazy_array(lazy),
            "eligibility must not materialize another representation"
        );
        let obj = js_nanbox_pointer(js_object_alloc(0, 0) as i64);
        assert_eq!(crate::array::js_array_record_needs_iterator(obj), 1);
        crate::object::own_override::as_builtin_definition(|| {
            crate::object::js_object_set_prototype_of(array, obj)
        });
        assert_eq!(crate::array::js_array_record_needs_iterator(array), 1);
    }
}

#[test]
fn array_symbol_shape_carrier_is_a_rewritten_gc_child() {
    let _nursery = crate::gc::CopyingNurseryTestGuard::new(0);
    let _triggers = crate::gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _evacuate = crate::gc::knob_overrides::ForcedEvacuationTestGuard::on();
    let _verify = crate::gc::knob_overrides::VerifyEvacuationTestGuard::on();
    crate::gc::register_runtime_handle_root_scanner_for_tests();
    unsafe {
        let scope = crate::gc::RuntimeHandleScope::new();
        let array =
            scope.root_nanbox_f64(js_nanbox_pointer(crate::array::js_array_alloc(0) as i64));
        let symbol = scope.root_nanbox_f64(js_nanbox_pointer(crate::symbol::well_known_symbol(
            "iterator",
        ) as i64));
        let string = crate::string::js_string_from_bytes(b"owned-edge".as_ptr(), 10);
        let string = scope.root_nanbox_f64(crate::value::js_nanbox_string(string as i64));
        crate::object::own_override::as_builtin_definition(|| {
            crate::symbol::js_object_set_symbol_property(
                array.get_nanbox_f64(),
                symbol.get_nanbox_f64(),
                string.get_nanbox_f64(),
            )
        });
        let raw = crate::value::js_nanbox_get_pointer(array.get_nanbox_f64()) as usize;
        let before = super::super::shaped_symbols::owner_object(raw).unwrap() as usize;
        let cycles = crate::gc::copying_minor_cycles();
        crate::gc::gc_collect_minor();
        assert!(crate::gc::copying_minor_cycles() > cycles);
        let raw = crate::value::js_nanbox_get_pointer(array.get_nanbox_f64()) as usize;
        let after = super::super::shaped_symbols::owner_object(raw).unwrap() as usize;
        assert_ne!(
            before, after,
            "carrier must be rewritten through its owning edge"
        );
        assert_eq!(
            crate::symbol::js_object_get_symbol_property(
                array.get_nanbox_f64(),
                symbol.get_nanbox_f64()
            )
            .to_bits(),
            string.get_nanbox_f64().to_bits()
        );
    }
}

#[test]
fn array_record_next_member_identity_guard() {
    unsafe {
        let _stable = crate::gc::GcSuppressScope::new();
        let (array, _, _) = fixture();
        let original = ARRAY_ITERATOR_PROTOTYPE_PTR.load(Ordering::Acquire) as *mut ObjectHeader;
        let info = super::super::shapes::object_shape_record(original)
            .unwrap()
            .constfn_info(0)
            .unwrap();
        let proto = js_object_alloc(0, 0);
        let other = crate::string::intern_ascii_literal(b"other");
        super::super::global_this::install_proto_method_with_key(
            proto,
            "other",
            info as *const crate::closure::JsFunctionInfo,
            0,
            other,
        );
        super::super::global_this::set_intrinsic_to_string_tag(proto, "Array Iterator");
        chain_to(
            proto,
            ITERATOR_PROTOTYPE_PTR.load(Ordering::Acquire) as *mut ObjectHeader,
        );
        super::super::shapes::learn_object_constfn_lanes(proto, |slot, _| slot == 0);
        assert!(
            super::super::shapes::object_shape_record(proto)
                .unwrap()
                .constfn_info(0)
                .is_some()
        );
        crate::array::note_array_iteration_write();
        ARRAY_ITERATOR_PROTOTYPE_PTR.store(proto as i64, Ordering::Release);
        assert!(!array_record_next_is_builtin());
        assert_eq!(crate::array::js_array_record_needs_iterator(array), 1);
    }
}

#[test]
fn array_record_close_materializes_captured_cursor() {
    unsafe {
        let _stable = crate::gc::GcSuppressScope::new();
        let (array, _, _) = fixture();
        let raw = crate::value::js_nanbox_get_pointer(array) as *mut crate::array::ArrayHeader;
        crate::array::js_array_push_f64(raw, 11.0);
        crate::array::js_array_push_f64(raw, 22.0);
        let iter = crate::array::js_array_record_iterator_at(array, 1.0);
        let method = crate::array::js_iterator_next_method(iter);
        let mut value = 0.0;
        assert_eq!(crate::array::js_iterator_step(iter, method, &mut value), 0);
        assert_eq!(value, 22.0);
    }
}

#[test]
fn array_record_prototype_symbol_identity_guard() {
    unsafe {
        let _stable = crate::gc::GcSuppressScope::new();
        let (array, proto, sym) = fixture();
        let other = js_nanbox_pointer(crate::symbol::well_known_symbol("toStringTag") as i64);
        let original = crate::symbol::js_object_get_symbol_property(proto, sym);
        let next_proto =
            ARRAY_ITERATOR_PROTOTYPE_PTR.load(Ordering::Acquire) as *const ObjectHeader;
        let wrong = f64::from_bits(super::super::js_object_get_field(next_proto, 0).bits());
        // The genuine `values` body moves to an unrelated member while the
        // fixed Symbol.iterator slot holds another function: the guard must
        // read that slot, not accept the body wherever it appears.
        crate::object::own_override::as_builtin_definition(|| {
            crate::symbol::js_object_set_symbol_property(proto, other, original)
        });
        crate::object::own_override::as_builtin_definition(|| {
            crate::symbol::js_object_set_symbol_property(proto, sym, wrong)
        });
        assert_eq!(
            crate::symbol::js_object_get_symbol_property(proto, other).to_bits(),
            original.to_bits(),
            "the unrelated member must carry the genuine values body"
        );
        assert_eq!(crate::array::js_array_record_needs_iterator(array), 1);
        crate::object::own_override::as_builtin_definition(|| {
            crate::symbol::js_object_set_symbol_property(proto, sym, original)
        });
        assert_eq!(
            crate::object::own_override::as_builtin_definition(|| {
                crate::symbol::js_object_delete_symbol_property(proto, other)
            }),
            1
        );
        assert_eq!(crate::array::js_array_record_needs_iterator(array), 0);
    }
}

#[test]
fn array_record_fallback_gets_inherited_iterator_after_prototype_delete() {
    unsafe {
        let _stable = crate::gc::GcSuppressScope::new();
        let (array, proto, sym) = fixture();
        let addr = crate::value::js_nanbox_get_pointer(proto) as usize;
        let symbol = crate::value::js_nanbox_get_pointer(sym) as usize;
        let original = crate::symbol::js_object_get_symbol_property(proto, sym);
        let object = crate::object::builtin_prototype_value("Object");
        let object_addr = crate::value::js_nanbox_get_pointer(object) as usize;
        let previous = super::super::shaped_symbols::get(object_addr, symbol);
        let attrs = super::super::shaped_symbols::entry(object_addr, symbol).unwrap_or(0);
        crate::object::own_override::as_builtin_definition(|| {
            super::super::shaped_symbols::define(object_addr, symbol, 17.0f64.to_bits(), 0)
        });
        crate::object::own_override::as_builtin_definition(|| {
            super::super::shaped_symbols::delete(addr, symbol)
        });
        let inherited = crate::symbol::js_object_get_symbol_property(array, sym);
        crate::object::own_override::as_builtin_definition(|| {
            super::super::shaped_symbols::delete(object_addr, symbol)
        });
        crate::object::own_override::as_builtin_definition(|| {
            super::super::shaped_symbols::define(addr, symbol, original.to_bits(), 0)
        });
        if let Some(bits) = previous {
            crate::object::own_override::as_builtin_definition(|| {
                super::super::shaped_symbols::define(object_addr, symbol, bits, attrs)
            });
        }
        assert_eq!(inherited, 17.0, "fallback must perform the full symbol Get");
    }
}

#[test]
fn array_record_image_next_key_survives_intern_collision() {
    unsafe {
        let _stable = crate::gc::GcSuppressScope::new();
        let (array, _, _) = fixture();
        let proto = ARRAY_ITERATOR_PROTOTYPE_PTR.load(Ordering::Acquire) as *const ObjectHeader;
        let shape = super::super::shapes::object_shape_record(proto).unwrap();
        let old_key =
            *crate::array::array_elements_ptr(shape.keys() as *const crate::array::ArrayHeader);
        let hash = |bytes: &[u8]| {
            bytes.iter().fold(0xcbf29ce484222325u64, |h, b| {
                (h ^ u64::from(*b)).wrapping_mul(0x100000001b3)
            })
        };
        let slot = hash(b"next") & 8191;
        let collision = (0..100000)
            .map(|i| format!("array-record-key-{i}"))
            .find(|key| hash(key.as_bytes()) & 8191 == slot)
            .expect("must find an intern-table collision");
        crate::string::intern_ascii_literal(collision.as_bytes());
        let new_key = JSValue::string_ptr(
            crate::string::intern_ascii_literal(b"next") as *mut crate::StringHeader
        )
        .bits();
        // The generator protocol also uses "next", so it is now a shared
        // image atom. A colliding weak literal must not replace its identity.
        let image_key = JSValue::string_ptr(
            super::super::runtime_layouts::BP_ATOM_NEXT.string as *mut crate::StringHeader,
        )
        .bits();
        assert_eq!(old_key, image_key);
        assert_eq!(new_key, image_key);
        assert_eq!(crate::array::js_array_record_needs_iterator(array), 0);
    }
}

#[test]
fn array_record_bootstrap_entry_has_current_shape_facts() {
    unsafe {
        // Unlike fixture(), this uses exactly production intrinsic setup,
        // without relearning facts after setup. It catches a vacuous fast path.
        let _ = crate::object::builtin_prototype_value("Array");
        let a = js_nanbox_pointer(crate::array::js_array_alloc(0) as i64);
        assert_eq!(crate::array::js_array_record_needs_iterator(a), 0);
        assert_eq!(crate::array::js_array_record_literal_needs_iterator(1), 0);
    }
}

#[test]
fn array_record_entry_repairs_only_its_private_source() {
    unsafe {
        let _stable = crate::gc::GcSuppressScope::new();
        let (alias, _, symbol) = fixture();
        let old = crate::value::js_nanbox_get_pointer(alias) as *mut crate::array::ArrayHeader;
        let live = crate::array::js_array_grow(old, 100);
        let mut record = f64::from_bits(crate::value::TAG_UNDEFINED);
        assert_eq!(
            crate::array::js_array_record_enter(alias, &mut record, 1),
            0
        );
        assert_eq!(crate::value::js_nanbox_get_pointer(record), live as i64);
        assert_ne!(record.to_bits(), alias.to_bits());
        assert_eq!(crate::array::js_array_record_needs_iterator(record), 0);
        crate::object::own_override::as_builtin_definition(|| {
            crate::symbol::js_object_set_symbol_property(record, symbol, 33.0)
        });
        assert_eq!(crate::array::js_array_record_needs_iterator(record), 1);
        assert_eq!(crate::array::js_array_record_enter(42.0, &mut record, 1), 1);
        assert_eq!(record, 42.0);
    }
}

unsafe fn stack_entry_source(value: f64, counted: u32) -> (i32, f64) {
    let absent = f64::from_bits(crate::value::TAG_UNDEFINED);
    let mut record = crate::array::ArrayStackRecord {
        payload: value,
        next: absent,
        index: 0.0,
        state: 0.0,
        protocol: 0.0,
        value: absent,
    };
    let verdict = crate::array::js_array_record_stack_enter(&mut record, 1, counted);
    (verdict, record.payload)
}

#[test]
fn array_record_stack_entry_repairs_multiple_growth_hops() {
    unsafe {
        let _stable = crate::gc::GcSuppressScope::new();
        let (alias, _, _) = fixture();
        let first = crate::value::js_nanbox_get_pointer(alias) as *mut crate::array::ArrayHeader;
        let middle = crate::array::js_array_grow(first, 100);
        let live = crate::array::js_array_grow(middle, 200);
        assert_ne!(first, middle);
        assert_ne!(middle, live);
        for stub in [first, middle] {
            let header = crate::value::addr_class::try_read_gc_header(stub as usize).unwrap();
            assert_ne!(header.gc_flags & crate::gc::GC_FLAG_ARENA, 0);
            assert_ne!(header.gc_flags & crate::gc::GC_FLAG_FORWARDED, 0);
        }
        let (verdict, source) = stack_entry_source(alias, 0);
        assert_eq!(verdict, 0);
        assert_eq!(crate::value::js_nanbox_get_pointer(source), live as i64);
        assert_eq!(crate::value::js_nanbox_get_pointer(alias), first as i64);
        assert_eq!(crate::array::clean_arr_ptr(first), live);
    }
}

#[test]
fn array_record_stack_entry_preserves_sparse_elements() {
    unsafe {
        let _stable = crate::gc::GcSuppressScope::new();
        fixture();
        let initial = crate::array::js_array_alloc_with_length_exact(1);
        crate::array::js_array_set_f64(initial, 0, 7.0);
        let array = crate::array::js_array_set_f64_extend(initial, 5_000_000, 9.0);
        let header = crate::value::addr_class::try_read_gc_header(array as usize).unwrap();
        assert_ne!(header.gc_flags & crate::gc::GC_FLAG_ARENA, 0);
        assert!(
            (*array).length > (*array).capacity,
            "must use the sparse resolver"
        );
        let value = js_nanbox_pointer(array as i64);
        let (verdict, source) = stack_entry_source(value, 1);
        assert_eq!(
            verdict, 0,
            "sparse elements cannot take the counted dense path"
        );
        assert_eq!(source.to_bits(), value.to_bits());
        let source =
            crate::value::js_nanbox_get_pointer(source) as *const crate::array::ArrayHeader;
        assert_eq!(crate::array::js_array_length(source), 5_000_001);
        assert_eq!(crate::array::js_array_get_f64(source, 0), 7.0);
        assert_eq!(crate::array::js_array_get_f64(source, 5_000_000), 9.0);
        assert_eq!(
            crate::array::js_array_get_f64(source, 4_999_999).to_bits(),
            crate::value::TAG_UNDEFINED
        );
    }
}

#[test]
fn array_record_stack_entry_preserves_tracked_non_arena_arrays() {
    unsafe {
        let _stable = crate::gc::GcSuppressScope::new();
        fixture();
        // Use an actual tracked malloc allocation, not a fabricated header on
        // an arena page. Initialize the complete payload before publishing it.
        let bytes = crate::array::array_byte_size(1);
        let raw = crate::gc::gc_malloc(bytes, crate::gc::GC_TYPE_ARRAY);
        std::ptr::write_bytes(raw, 0, bytes);
        let array = raw as *mut crate::array::ArrayHeader;
        (*array).length = 1;
        (*array).capacity = 1;
        // GC_STORE_AUDIT(INIT): a fresh unpublished slot holds only a number.
        *crate::array::array_elements_ptr(array) = 42.0f64.to_bits();
        crate::gc::layout_init_pointer_free(raw);
        let header = crate::value::addr_class::try_read_gc_header(array as usize).unwrap();
        assert_eq!(header.gc_flags & crate::gc::GC_FLAG_ARENA, 0);
        assert_eq!(crate::array::clean_arr_ptr(array), array);
        let value = js_nanbox_pointer(array as i64);
        let (verdict, source) = stack_entry_source(value, 0);
        assert_eq!(verdict, 0);
        assert_eq!(source.to_bits(), value.to_bits());
        assert_eq!(crate::array::js_array_get_f64(array, 0), 42.0);
    }
}

#[test]
fn array_record_literal_preserves_dense_values_and_order() {
    unsafe {
        let scope = crate::gc::RuntimeHandleScope::new();
        let text = scope.root_string_ptr(crate::string::js_string_from_bytes(b"kept".as_ptr(), 4));
        let text = text.with_const_ptr::<crate::StringHeader, _>(|s| {
            crate::value::JSValue::string_ptr(s as *mut crate::StringHeader).bits()
        });
        let values = [
            7.0,
            f64::from_bits(crate::value::TAG_UNDEFINED),
            f64::from_bits(text),
        ];
        let result =
            scope.root_nanbox_f64(crate::array::js_array_record_literal(values.as_ptr(), 3));
        let array = crate::value::js_nanbox_get_pointer(result.get_nanbox_f64())
            as *const crate::array::ArrayHeader;
        assert_eq!(crate::array::js_array_length(array), 3);
        for (index, value) in values.iter().enumerate() {
            assert_eq!(
                crate::array::js_array_get_f64(array, index as u32).to_bits(),
                value.to_bits()
            );
        }
        let empty = crate::array::js_array_record_literal(std::ptr::null(), 0);
        let empty = crate::value::js_nanbox_get_pointer(empty) as *const crate::array::ArrayHeader;
        assert_eq!(crate::array::js_array_length(empty), 0);
    }
}

#[test]
fn array_record_counted_entry_admits_only_packed_numeric_heads() {
    unsafe {
        let _stable = crate::gc::GcSuppressScope::new();
        let (_, _, sym) = fixture();
        let numbers = js_nanbox_pointer({
            let mut a = crate::array::js_array_alloc(0);
            for v in [1.0, 2.5, 3.0] {
                a = crate::array::js_array_push_f64(a, v);
            }
            a
        } as i64);
        let mut out = 0.0;
        assert_eq!(
            crate::array::js_array_record_enter_counted(numbers, &mut out, 1),
            2,
            "a packed numeric head is admitted beside the shape proof"
        );
        assert_eq!(out.to_bits(), numbers.to_bits());
        assert_eq!(
            crate::array::js_array_record_enter(numbers, &mut out, 1),
            0,
            "the plain entry reports only the shape verdict"
        );
        let mixed = js_nanbox_pointer({
            let a = crate::array::js_array_alloc(0);
            crate::array::js_array_push_f64(a, f64::from_bits(crate::value::TAG_UNDEFINED))
        } as i64);
        assert_eq!(
            crate::array::js_array_record_enter_counted(mixed, &mut out, 1),
            0,
            "a non-numeric head keeps the indexed record without admission"
        );
        crate::object::own_override::as_builtin_definition(|| {
            crate::symbol::js_object_set_symbol_property(numbers, sym, 1.0)
        });
        assert_eq!(
            crate::array::js_array_record_enter_counted(numbers, &mut out, 1),
            1,
            "an own iterator member is never admitted"
        );
    }
}

#[test]
fn array_record_absent_close_proof_reads_the_whole_chain() {
    unsafe {
        let _stable = crate::gc::GcSuppressScope::new();
        fixture();
        assert!(array_record_close_is_absent());
        let object_proto = crate::array::object_prototype_addr() as *mut ObjectHeader;
        let key = crate::string::intern_ascii_literal(b"return");
        crate::object::own_override::as_builtin_definition(|| {
            super::super::js_object_set_field_by_name(object_proto, key, 1.0)
        });
        assert!(
            !array_record_close_is_absent(),
            "a return member on Object.prototype is observable at close"
        );
    }
}

#[test]
fn array_record_slot_semantics_after_iteration_member_store() {
    if !crate::object::method_site::run_with_fresh_worker_gate(
        "array_record_slot_semantics_after_iteration_member_store",
    ) {
        return;
    }

    unsafe {
        let _stable = crate::gc::GcSuppressScope::new();
        let (array, proto, sym) = fixture();
        let original = crate::symbol::js_object_get_symbol_property(proto, sym);
        let next_proto =
            ARRAY_ITERATOR_PROTOTYPE_PTR.load(Ordering::Acquire) as *const ObjectHeader;
        let wrong = f64::from_bits(super::super::js_object_get_field(next_proto, 0).bits());
        crate::object::own_override::as_builtin_definition(|| {
            crate::symbol::js_object_set_symbol_property(proto, sym, wrong)
        });
        assert_eq!(
            crate::array::js_array_record_needs_iterator(array),
            1,
            "a store over the @@iterator lane moves the bag's ShapeId"
        );
        crate::object::own_override::as_builtin_definition(|| {
            crate::symbol::js_object_set_symbol_property(proto, sym, original)
        });
    }
}

#[test]
fn array_record_slot_semantics_after_next_store() {
    if !crate::object::method_site::run_with_fresh_worker_gate(
        "array_record_slot_semantics_after_next_store",
    ) {
        return;
    }

    unsafe {
        let _stable = crate::gc::GcSuppressScope::new();
        let (array, _, _) = fixture();
        let proto = ARRAY_ITERATOR_PROTOTYPE_PTR.load(Ordering::Acquire) as *mut ObjectHeader;
        let other = MAP_ITERATOR_PROTOTYPE_PTR.load(Ordering::Acquire) as *const ObjectHeader;
        crate::object::own_override::as_builtin_definition(|| {
            super::super::js_object_set_field(proto, 0, super::super::js_object_get_field(other, 0))
        });
        assert_eq!(
            crate::array::js_array_record_needs_iterator(array),
            1,
            "a store over the next lane moves the owner's ShapeId"
        );
    }
}

#[test]
fn array_record_slot_semantics_after_next_accessor() {
    if !crate::object::method_site::run_with_fresh_worker_gate(
        "array_record_slot_semantics_after_next_accessor",
    ) {
        return;
    }

    unsafe {
        let _stable = crate::gc::GcSuppressScope::new();
        let (array, _, _) = fixture();
        let proto = ARRAY_ITERATOR_PROTOTYPE_PTR.load(Ordering::Acquire) as *mut ObjectHeader;
        let original = super::super::js_object_get_field(proto, 0);
        let key = crate::string::intern_ascii_literal(b"next");
        crate::object::own_override::as_builtin_definition(|| {
            super::super::js_object_define_accessor(
                js_nanbox_pointer(proto as i64),
                f64::from_bits(JSValue::string_ptr(key as *mut crate::StringHeader).bits()),
                f64::from_bits(original.bits()),
                f64::from_bits(crate::value::TAG_UNDEFINED),
            )
        });
        assert_eq!(
            crate::array::js_array_record_needs_iterator(array),
            1,
            "an accessor next moves the owner's ShapeId"
        );
    }
}

#[test]
fn array_record_slot_semantics_after_iteration_member_delete() {
    if !crate::object::method_site::run_with_fresh_worker_gate(
        "array_record_slot_semantics_after_iteration_member_delete",
    ) {
        return;
    }

    unsafe {
        let _stable = crate::gc::GcSuppressScope::new();
        let (array, proto, sym) = fixture();
        let addr = crate::value::js_nanbox_get_pointer(proto) as usize;
        let symbol = crate::value::js_nanbox_get_pointer(sym) as usize;
        let original = crate::symbol::js_object_get_symbol_property(proto, sym);
        crate::object::own_override::as_builtin_definition(|| {
            super::super::shaped_symbols::delete(addr, symbol)
        });
        assert_eq!(
            crate::array::js_array_record_needs_iterator(array),
            1,
            "deleting @@iterator moves the bag's ShapeId"
        );
        crate::object::own_override::as_builtin_definition(|| {
            super::super::shaped_symbols::define(addr, symbol, original.to_bits(), 0)
        });
    }
}

#[test]
fn array_record_dictionary_next_keeps_generic_iteration() {
    if !crate::object::method_site::run_with_fresh_worker_gate(
        "array_record_dictionary_next_keeps_generic_iteration",
    ) {
        return;
    }

    unsafe {
        let _stable = crate::gc::GcSuppressScope::new();
        let (array, _, _) = fixture();
        let next = ARRAY_ITERATOR_PROTOTYPE_PTR.load(Ordering::Acquire) as *mut ObjectHeader;
        assert!(super::super::overflow::establish_order(next));
        assert_eq!(
            crate::array::js_array_record_needs_iterator(array),
            0,
            "overflow storage does not change the actual builtin next"
        );
        let original = super::super::js_object_get_field(next, 0);
        crate::object::own_override::as_builtin_definition(|| {
            super::super::js_object_set_field(next, 0, JSValue::number(3.0))
        });
        assert_eq!(crate::array::js_array_record_needs_iterator(array), 1);
        crate::object::own_override::as_builtin_definition(|| {
            super::super::js_object_set_field(next, 0, original)
        });
        assert_eq!(
            crate::array::js_array_record_needs_iterator(array),
            0,
            "restoring next restores intrinsic iteration"
        );
    }
}

#[test]
fn array_record_shared_finish_preserves_done_and_throw_completion() {
    if !crate::object::method_site::run_with_fresh_worker_gate(
        "array_record_shared_finish_preserves_done_and_throw_completion",
    ) {
        return;
    }

    unsafe {
        let _stable = crate::gc::GcSuppressScope::new();
        let (array, _, _) = fixture();
        let no = f64::from_bits(crate::value::TAG_FALSE);
        let yes = f64::from_bits(crate::value::TAG_TRUE);
        let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
        let iter = crate::array::array_values_iter(array);
        for protocol in [no, yes] {
            for done in [no, yes] {
                let mode = protocol.to_bits() == crate::value::TAG_TRUE;
                let receiver = if mode { iter } else { array };
                let flags =
                    u32::from(mode) | u32::from(done.to_bits() == crate::value::TAG_TRUE) << 1;
                let normal = crate::array::js_array_record_finish(receiver, 0.0, 42.0, flags);
                assert_eq!(normal.to_bits(), undefined.to_bits());
                let error = crate::array::js_array_record_finish(receiver, 0.0, 42.0, flags | 4);
                assert_eq!(error, 42.0);
            }
        }
    }
}

#[test]
fn array_record_slot_restoration_rechecks_iterator_and_next_without_a_site_word() {
    if !crate::object::method_site::run_with_fresh_worker_gate(
        "array_record_slot_restoration_rechecks_iterator_and_next_without_a_site_word",
    ) {
        return;
    }
    unsafe {
        let _stable = crate::gc::GcSuppressScope::new();
        let (array, proto, sym) = fixture();
        let original = crate::symbol::js_object_get_symbol_property(proto, sym);
        let next = ARRAY_ITERATOR_PROTOTYPE_PTR.load(Ordering::Acquire) as *mut ObjectHeader;
        let original_next = super::super::js_object_get_field(next, 0);
        crate::object::own_override::as_builtin_definition(|| {
            crate::symbol::js_object_set_symbol_property(
                proto,
                sym,
                f64::from_bits(original_next.bits()),
            )
        });
        for _ in 0..2 {
            assert_eq!(crate::array::js_array_record_needs_iterator(array), 1);
        }
        crate::object::own_override::as_builtin_definition(|| {
            crate::symbol::js_object_set_symbol_property(proto, sym, original)
        });
        let bag = crate::object::shaped_symbols::owner_object(crate::value::js_nanbox_get_pointer(
            proto,
        ) as usize)
        .unwrap();
        super::super::shapes::learn_object_constfn_lanes(bag, |_, bits| bits == original.to_bits());
        assert_eq!(crate::array::js_array_record_needs_iterator(array), 0);
        let other = MAP_ITERATOR_PROTOTYPE_PTR.load(Ordering::Acquire) as *const ObjectHeader;
        crate::object::own_override::as_builtin_definition(|| {
            super::super::js_object_set_field(next, 0, super::super::js_object_get_field(other, 0))
        });
        for _ in 0..2 {
            assert_eq!(crate::array::js_array_record_needs_iterator(array), 1);
        }
        crate::object::own_override::as_builtin_definition(|| {
            super::super::js_object_set_field(next, 0, original_next)
        });
        super::super::shapes::learn_object_constfn_lanes(next, |_, bits| {
            bits == original_next.bits()
        });
        assert_eq!(crate::array::js_array_record_needs_iterator(array), 0);
    }
}
