//! The two-phase realm (`perry_abi::realm_phase`): phase A alone, then the
//! phase-B driver, against a realm populated in one pass.
use super::*;
use crate::codegen_abi::{
    REALM_CORE_GLOBALS, REALM_REST_GLOBALS, REALM_UNBOUND_POISON, REALM_VALUE_GLOBALS,
};

const UNDEFINED: u64 = crate::value::TAG_UNDEFINED;

fn global_ptr(value: f64) -> *mut ObjectHeader {
    crate::value::js_nanbox_get_pointer(value) as *mut ObjectHeader
}

/// The word in the declared slot of `name` of the realm global `global`.
fn slot_word(global: *mut ObjectHeader, name: &str) -> u64 {
    let slot = crate::object::runtime_layouts::builtin_global_slot(name)
        .unwrap_or_else(|| panic!("{name} is a declared global key"));
    // SAFETY: the live realm global, born on its static layout (inline slots).
    unsafe { *crate::meta_slots_of!(crate::meta_obj_runtime_born!(global)).add(slot) }
}

fn own_names(value: f64) -> Vec<String> {
    let names = super::super::js_object_get_own_property_names(value);
    let array = crate::value::js_nanbox_get_pointer(names) as *const crate::array::ArrayHeader;
    (0..crate::array::js_array_length(array))
        .map(|index| {
            let key = crate::array::js_array_get_f64_unchecked(array, index);
            super::super::property_ops::set::key_to_rust_string(key).unwrap()
        })
        .collect()
}

fn layout_word(global: *mut ObjectHeader) -> u32 {
    // SAFETY: the live realm global.
    unsafe { (*global).parent_class_id }
}

/// What a realm populated in one pass (main's behaviour) looks like: the
/// global's own names in order, and which declared slots stay `undefined` in
/// this build (a hook that is not installed). (Its layout word is not
/// comparable across threads: each agent mints its own shape ids.)
struct OnePass {
    names: Vec<String>,
    undefined: Vec<&'static str>,
}

fn one_pass() -> OnePass {
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(|| {
            let value = js_get_global_this();
            let global = global_ptr(value);
            assert!(fetch_globals::realm_is_complete());
            OnePass {
                names: own_names(value),
                undefined: REALM_CORE_GLOBALS
                    .iter()
                    .chain(REALM_REST_GLOBALS)
                    .copied()
                    .filter(|name| slot_word(global, name) == UNDEFINED)
                    .collect(),
            }
        })
        .unwrap()
        .join()
        .unwrap()
}

fn on_core_realm<R: Send + 'static>(run: impl FnOnce(f64) -> R + Send + 'static) -> R {
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(|| run(fetch_globals::core_realm_for_test()))
        .unwrap()
        .join()
        .unwrap()
}

/// CORE, REST and VALUE partition the keys the global's layout declares: no
/// declared name is without a phase, and no listed name is undeclared.
#[test]
fn phase_lists_partition_the_declared_keys() {
    let _lock = crate::gc::global_side_table_test_lock();
    std::thread::spawn(|| {
        js_get_global_this();
        let lists = [REALM_CORE_GLOBALS, REALM_REST_GLOBALS, REALM_VALUE_GLOBALS];
        let mut slots = std::collections::BTreeMap::new();
        for list in lists {
            for name in list {
                let slot = crate::object::runtime_layouts::builtin_global_slot(name)
                    .unwrap_or_else(|| panic!("{name} is listed but not declared"));
                assert!(
                    slots.insert(slot, *name).is_none(),
                    "{name} is in two phase lists"
                );
            }
        }
        assert_eq!(
            slots.len(),
            crate::object::runtime_layouts::GLOBAL_OBJECT::SLOT_COUNT,
            "every declared key has a phase"
        );
        for name in REALM_VALUE_GLOBALS {
            assert!(!crate::codegen_abi::realm_core_global(name));
            assert!(!crate::codegen_abi::realm_rest_global(name));
        }
    })
    .join()
    .unwrap();
}

/// The declared positions (`perry_abi::REALM_GLOBAL_KEYS`, read by the
/// compiler for a global read's slot) are the static layout's own order:
/// key `i` of the declaration is key `i` of `GLOBAL_OBJECT`, and the layout
/// declares no other key.
#[test]
fn declared_global_positions_are_the_layout_order() {
    for (i, name) in crate::codegen_abi::REALM_GLOBAL_KEYS.iter().enumerate() {
        assert_eq!(
            crate::object::runtime_layouts::builtin_global_layout_position(name),
            Some(i),
            "{name}"
        );
        assert_eq!(
            crate::object::runtime_layouts::builtin_global_slot(name),
            Some(i)
        );
    }
    assert_eq!(
        crate::codegen_abi::REALM_GLOBAL_KEYS.len(),
        crate::object::runtime_layouts::GLOBAL_OBJECT::SLOT_COUNT
    );
    for name in REALM_VALUE_GLOBALS {
        assert_eq!(crate::codegen_abi::realm_data_global(name), None, "{name}");
    }
    for name in REALM_CORE_GLOBALS.iter().chain(REALM_REST_GLOBALS) {
        assert!(
            crate::codegen_abi::realm_data_global(name).is_some(),
            "{name}"
        );
    }
}

/// A moving collection rewrites the global binding slots: under forced
/// evacuation a minor collection copies the realm global, and both slots name
/// the copy, so a compiled declared-global read (the slot load at the declared
/// position) reads the live object, not its from-space copy.
#[test]
fn global_binding_slots_name_the_global_after_a_forced_evacuation() {
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(|| {
            use crate::codegen_abi::{AGENT_PTR_GLOBAL_CORE, AGENT_PTR_GLOBAL_WHOLE};
            let _copying = crate::gc::CopyingNurseryTestGuard::new(0);
            let _triggers = crate::gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
            let _evacuate = crate::gc::knob_overrides::ForcedEvacuationTestGuard::on();
            let _age = crate::gc::pin_tenuring_survivals_for_test(1);
            let core = global_ptr(fetch_globals::core_realm_for_test());
            let born = global_ptr(js_get_global_this());
            assert_eq!(born, core);
            let _ = crate::gc::gc_collect_minor();
            let _ = crate::gc::gc_collect_minor();
            let moved = global_ptr(js_get_global_this());
            assert!(
 crate::gc::kept_in_place(moved, born),
 "page heap: the value must name the same cell after the call, and a collection must have reached it"
);
            for slot in [AGENT_PTR_GLOBAL_CORE, AGENT_PTR_GLOBAL_WHOLE] {
                let named = crate::agent_ptrs::read(slot) as *mut ObjectHeader;
                assert_eq!(named, moved, "binding slot {slot} names the moved global");
                assert_eq!(slot_word(named, "Object"), slot_word(moved, "Object"));
            }
            fetch_globals::end_two_phase_for_test();
        })
        .unwrap()
        .join()
        .unwrap();
}

/// The global binding slots (DYNP2 step 5 rule 1): the core slot names the
/// realm global once phase A has run, the whole slot once the realm is
/// complete, and both name the moved global after a minor collection
/// promotes it.
#[test]
fn global_binding_slots_follow_the_phases_and_the_move() {
    let _lock = crate::gc::global_side_table_test_lock();
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(|| {
            use crate::codegen_abi::{AGENT_PTR_GLOBAL_CORE, AGENT_PTR_GLOBAL_WHOLE};
            assert!(crate::agent_ptrs::read(AGENT_PTR_GLOBAL_CORE).is_null());
            assert!(crate::agent_ptrs::read(AGENT_PTR_GLOBAL_WHOLE).is_null());
            let core = global_ptr(fetch_globals::core_realm_for_test());
            assert_eq!(
                crate::agent_ptrs::read(AGENT_PTR_GLOBAL_CORE),
                core as *const u8
            );
            assert!(crate::agent_ptrs::read(AGENT_PTR_GLOBAL_WHOLE).is_null());
            let whole = global_ptr(js_get_global_this());
            assert_eq!(whole, core);
            assert_eq!(
                crate::agent_ptrs::read(AGENT_PTR_GLOBAL_WHOLE),
                whole as *const u8
            );
            let _ = crate::gc::gc_collect_minor();
            let moved = global_ptr(js_get_global_this());
            assert_eq!(
                crate::agent_ptrs::read(AGENT_PTR_GLOBAL_CORE),
                moved as *const u8
            );
            assert_eq!(
                crate::agent_ptrs::read(AGENT_PTR_GLOBAL_WHOLE),
                moved as *const u8
            );
            fetch_globals::end_two_phase_for_test();
        })
        .unwrap()
        .join()
        .unwrap();
}

/// Phase A alone binds every core name and no phase-B name or intrinsic (a
/// core family that needed a phase-B family would be a table error); the
/// global's keys, their order and its layout word are those of a realm
/// populated in one pass before phase B and after it; phase B binds the rest
/// and its intrinsics are the objects the global's slots name.
#[test]
fn core_then_rest_equals_one_pass() {
    let _lock = crate::gc::global_side_table_test_lock();
    let reference = one_pass();
    on_core_realm(move |value| {
        let global = global_ptr(value);
        assert!(global_this_is_materialized());
        assert!(!fetch_globals::realm_is_complete());
        let word = layout_word(global);
        assert_eq!(own_names(value), reference.names, "before phase B");
        for name in REALM_REST_GLOBALS {
            assert_eq!(slot_word(global, name), REALM_UNBOUND_POISON, "{name}");
            if let Some(identity) = BuiltinConstructorIdentity::for_name(name) {
                assert_eq!(
                    crate::array::intrinsic_constructor_addr_if_bound(identity),
                    0,
                    "phase A bound the phase-B intrinsic {name}"
                );
                assert_eq!(crate::array::intrinsic_prototype_addr_if_bound(identity), 0);
            }
        }
        for name in REALM_CORE_GLOBALS {
            let word = slot_word(global, name);
            assert_ne!(word, REALM_UNBOUND_POISON, "{name}");
            assert_eq!(
                word == UNDEFINED,
                reference.undefined.contains(name),
                "{name} after phase A"
            );
        }
        // The core entry hands out the same object and starts nothing.
        assert_eq!(js_get_global_core().to_bits(), value.to_bits());
        assert!(!fetch_globals::realm_is_complete());
        // The full entry runs phase B.
        assert_eq!(js_get_global_this().to_bits(), value.to_bits());
        assert!(fetch_globals::realm_is_complete());
        let global = global_ptr(js_get_global_this());
        assert_eq!(
            layout_word(global),
            word,
            "phase B adds no key: one layout word"
        );
        assert_eq!(
            own_names(js_get_global_this()),
            reference.names,
            "after phase B"
        );
        for name in REALM_REST_GLOBALS {
            let word = slot_word(global, name);
            assert_ne!(word, REALM_UNBOUND_POISON, "{name}");
            assert_eq!(
                word == UNDEFINED,
                reference.undefined.contains(name),
                "{name} after phase B"
            );
            if BuiltinConstructorIdentity::for_name(name).is_some() && word != UNDEFINED {
                // The realm's one constructor of the family: what the global
                // binds, what `%name%` answers, and (for every family that
                // records one: `Buffer` is a host family with cells of its
                // own) the realm's intrinsic cell.
                let bound = crate::value::js_nanbox_get_pointer(f64::from_bits(word)) as usize;
                assert_ne!(bound, 0, "{name}");
                assert_eq!(
                    crate::value::js_nanbox_get_pointer(builtin_constructor_value(name)) as usize,
                    bound,
                    "{name}: the global binds the realm's one constructor"
                );
                let identity = BuiltinConstructorIdentity::for_name(name).unwrap();
                let cell = crate::array::intrinsic_constructor_addr_if_bound(identity);
                assert!(cell == bound || (cell == 0 && *name == "Buffer"), "{name}");
            }
        }
    });
}

/// A runtime reader of a phase-A intrinsic leaves phase B alone, a lazy
/// family included (it is born, not completed); a read of a phase-B name
/// (Buffer, a namespace) runs phase B and gets the object the global then
/// names.
#[test]
fn internal_readers_run_the_phase_they_need() {
    let _lock = crate::gc::global_side_table_test_lock();
    on_core_realm(|_| {
        for name in ["Map", "Array", "Promise", "Error", "RegExp"] {
            assert!(JSValue::from_bits(builtin_prototype_value(name).to_bits()).is_pointer());
            assert!(JSValue::from_bits(builtin_constructor_value(name).to_bits()).is_pointer());
            // The core variant of the by-name reader (a literal phase-A name).
            let by_name = crate::object::builtin_value_core(name);
            assert_eq!(by_name.to_bits(), builtin_constructor_value(name).to_bits());
        }
        // A lazy phase-A family is born without phase B.
        assert!(JSValue::from_bits(builtin_prototype_value("TextEncoder").to_bits()).is_pointer());
        assert!(
            !fetch_globals::realm_is_complete(),
            "a phase-A read ran phase B"
        );
        let proto = builtin_prototype_value("WeakMap");
        assert!(
            !fetch_globals::realm_is_complete(),
            "a WeakMap birth ran phase B"
        );
        assert!(JSValue::from_bits(proto.to_bits()).is_pointer());
        let ctor = js_get_global_this_builtin_value("WeakMap".as_ptr(), 7);
        assert_eq!(
            ctor.to_bits(),
            builtin_constructor_value("WeakMap").to_bits()
        );
        let via_ctor = crate::closure::closure_get_dynamic_prop(
            crate::value::js_nanbox_get_pointer(ctor) as usize,
            "prototype",
        );
        assert_eq!(via_ctor.to_bits(), proto.to_bits());
    });
    on_core_realm(|_| {
        // The byte-cell families: a typed array's prototype and
        // `%TypedArray%` above it are born in phase A; `Buffer` (a host
        // family, a `Uint8Array` subclass) is a phase-B name.
        assert_eq!(crate::object::typed_array_intrinsic_proto_ptr() as usize, 0);
        let proto = builtin_prototype_value("Uint8Array");
        assert!(
            !fetch_globals::realm_is_complete(),
            "a typed-array birth ran phase B"
        );
        assert!(JSValue::from_bits(proto.to_bits()).is_pointer());
        assert_ne!(crate::object::typed_array_intrinsic_proto_ptr() as usize, 0);
        let buffer = js_get_global_this_builtin_value("Buffer".as_ptr(), 6);
        assert!(fetch_globals::realm_is_complete());
        assert_eq!(
            buffer.to_bits(),
            builtin_constructor_value("Buffer").to_bits()
        );
    });
    on_core_realm(|_| {
        // `%TypedArray%` asked for on its own between the phases: built
        // without phase B, with `toString` already `Array.prototype`'s.
        let (_, intrinsic) = ensure_typed_array_intrinsic();
        assert!(!fetch_globals::realm_is_complete());
        let key = || crate::string::js_string_from_bytes(b"toString".as_ptr(), 8);
        let array_proto = crate::value::js_nanbox_get_pointer(builtin_prototype_value("Array"))
            as *const ObjectHeader;
        let ours = js_object_get_field_by_name(intrinsic, key());
        let arrays = js_object_get_field_by_name(array_proto, key());
        assert_eq!(ours.bits(), arrays.bits());
        assert!(!fetch_globals::realm_is_complete());
        // Phase B then binds the typed arrays under the same intrinsic.
        js_get_global_this();
        assert_eq!(ensure_typed_array_intrinsic().1, intrinsic);
    });
    on_core_realm(|_| {
        let ctor = builtin_constructor_value("WeakRef");
        assert!(!fetch_globals::realm_is_complete());
        assert!(JSValue::from_bits(ctor.to_bits()).is_pointer());
    });
    on_core_realm(|_| {
        // A by-name read of a phase-B name, and of an undeclared one.
        let intl = js_get_global_this_builtin_value("Intl".as_ptr(), 4);
        assert!(fetch_globals::realm_is_complete());
        assert_ne!(intl.to_bits(), REALM_UNBOUND_POISON);
    });
    on_core_realm(|_| {
        // An undeclared name goes to the full entry: its read can reach a
        // getter on `Object.prototype`, which must see the complete global.
        let missing = js_get_global_this_builtin_value("notAGlobal".as_ptr(), 10);
        assert!(fetch_globals::realm_is_complete());
        assert_eq!(missing.to_bits(), UNDEFINED);
    });
    on_core_realm(|_| {
        // So does a phase-A name read through the full variant (a caller
        // whose name is not a literal).
        let array = js_get_global_this_builtin_value("Array".as_ptr(), 5);
        assert!(fetch_globals::realm_is_complete());
        assert_eq!(
            array.to_bits(),
            builtin_constructor_value("Array").to_bits()
        );
    });
}

/// The phase-B families the realm seals carry their replace-lock from phase
/// B on (`seal_realm_family_of`), and the namespaces their seal.
#[test]
fn phase_b_families_are_sealed_when_bound() {
    let _lock = crate::gc::global_side_table_test_lock();
    on_core_realm(|_| {
        js_get_global_this();
        for name in ["WeakMap", "WeakSet", "Date"] {
            let proto = crate::value::js_nanbox_get_pointer(builtin_prototype_value(name))
                as *mut ObjectHeader;
            // SAFETY: the live intrinsic prototype.
            let sealed = unsafe {
                let meta = crate::meta_read!(crate::meta_obj_runtime_born!(proto));
                !meta.is_null()
                    && (*meta).flags & crate::object::meta_flags::OBJECT_META_FLAG_SEALED_INTRINSIC
                        != 0
            };
            assert!(sealed, "{name}.prototype is sealed");
        }
    });
}

const WEB_FAMILIES: [&str; 6] = [
    "DOMException",
    "Event",
    "CustomEvent",
    "MessageEvent",
    "AbortSignal",
    "AbortController",
];

fn web_family_keys() -> Vec<(Vec<String>, Vec<String>)> {
    WEB_FAMILIES
        .iter()
        .map(|name| {
            let ctor = builtin_constructor_value(name);
            let proto = builtin_prototype_value(name);
            (own_names(ctor), own_names(proto))
        })
        .collect()
}

#[test]
fn population_row_flags_match_the_abi_sets() {
    for declaration in GLOBAL_THIS_BUILTIN_CONSTRUCTORS {
        let name = declaration.name;
        assert_eq!(
            declaration.phase_b,
            crate::codegen_abi::realm_rest_global(name),
            "{name}"
        );
        assert_eq!(
            declaration.realm_seals_prototype,
            crate::codegen_abi::BuiltinProto::REALM
                .iter()
                .any(|(_, listed)| *listed == name),
            "{name} prototype seal"
        );
        assert_eq!(
            declaration.realm_seals_namespace,
            crate::codegen_abi::BUILTIN_NAMESPACES.contains(&name),
            "{name} namespace seal"
        );
    }
    for names in [
        GLOBAL_THIS_BUILTIN_FUNCTIONS,
        GLOBAL_THIS_BUILTIN_NAMESPACES,
    ] {
        let mask = super::phase_rows::rest_mask(names);
        for (index, name) in names.iter().enumerate() {
            assert_eq!(
                mask & (1 << index) != 0,
                crate::codegen_abi::realm_rest_global(name),
                "{name}"
            );
        }
    }
}

#[test]
fn web_family_births_preserve_keys_and_parent_links() {
    let _lock = crate::gc::global_side_table_test_lock();
    let reference = std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(|| {
            js_get_global_this();
            web_family_keys()
        })
        .unwrap()
        .join()
        .unwrap();
    on_core_realm(move |value| {
        for name in WEB_FAMILIES {
            assert!(crate::codegen_abi::realm_core_global(name), "{name}");
            assert!(!crate::codegen_abi::realm_rest_global(name), "{name}");
            assert_ne!(slot_word(global_ptr(value), name), REALM_UNBOUND_POISON);
        }
        for name in [
            "EventTarget",
            "Storage",
            "Performance",
            "Response",
            "WebSocket",
            "URL",
            "URLSearchParams",
            "SubtleCrypto",
        ] {
            assert!(crate::codegen_abi::realm_core_global(name), "{name}");
        }
        js_get_global_this();
        assert_eq!(web_family_keys(), reference);
        for (child, parent, inherits) in INTERFACE_PARENTS {
            let child_proto = builtin_prototype_value(child);
            let parent_proto = builtin_prototype_value(parent);
            let mut child_parent = crate::object::js_object_get_prototype_of(child_proto);
            if child == "MessagePort" {
                // Node's chain: MessagePort.prototype > %NodeEventTarget.prototype%
                // > EventTarget.prototype (91ab24d148): one more link.
                child_parent = crate::object::js_object_get_prototype_of(child_parent);
            }
            assert_eq!(
                child_parent.to_bits(),
                parent_proto.to_bits(),
                "{child}.prototype inherits {parent}.prototype"
            );
            if inherits {
                let child_ctor = builtin_constructor_value(child);
                assert_eq!(
                    crate::object::js_object_get_prototype_of(child_ctor).to_bits(),
                    builtin_constructor_value(parent).to_bits(),
                    "{child} inherits {parent}"
                );
            }
        }
    });
}

#[test]
fn each_web_intrinsic_reader_births_without_phase_b() {
    let _lock = crate::gc::global_side_table_test_lock();
    for name in WEB_FAMILIES {
        on_core_realm(move |_| {
            let identity = BuiltinConstructorIdentity::for_name(name).unwrap();
            // Phase A bound the constructor unborn: no prototype yet.
            assert_ne!(
                crate::array::intrinsic_constructor_addr_if_bound(identity),
                0,
                "{name}"
            );
            assert_eq!(
                crate::array::intrinsic_prototype_addr_if_bound(identity),
                0,
                "{name}"
            );
            let proto = crate::array::intrinsic_prototype_addr(identity);
            assert!(!fetch_globals::realm_is_complete(), "{name}");
            assert_ne!(proto, 0, "{name}");
            assert_eq!(
                proto,
                crate::value::js_nanbox_get_pointer(builtin_prototype_value(name)) as usize,
                "{name}: one intrinsic across completion"
            );
        });
    }
}
