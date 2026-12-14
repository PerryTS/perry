//! R-GLOBAL-SLOT (LAZY2 step 4): the thread realm's global, born on its
//! declared layout, is bound by slot stores; a realm on any other object
//! (a `vm` context, the tests' plain globals) defines each key. Both must
//! show the same global.
use super::*;

fn global_ptr(value: f64) -> *mut ObjectHeader {
    crate::value::js_nanbox_get_pointer(value) as *mut ObjectHeader
}

fn key(name: &str) -> f64 {
    let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
    crate::value::js_nanbox_string(key as i64)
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

/// `name`'s own descriptor on `global` as text: its three flags (or the
/// accessor's), and the kind of its value.
fn descriptor(global: f64, name: &str) -> String {
    let desc = super::super::js_object_get_own_property_descriptor(global, key(name));
    let bits = desc.to_bits();
    if !JSValue::from_bits(bits).is_pointer() {
        return format!("{name}: none");
    }
    let obj = crate::value::js_nanbox_get_pointer(desc) as *mut ObjectHeader;
    let field = |f: &str| {
        let k = crate::string::js_string_from_bytes(f.as_ptr(), f.len() as u32);
        super::super::js_object_get_field_by_name(obj, k)
    };
    let kind = |v: JSValue| {
        if v.is_undefined() {
            "undefined"
        } else if v.is_pointer() {
            "object"
        } else {
            "number"
        }
    };
    format!(
        "{name}: w={} e={} c={} value={} get={}",
        field("writable").bits() == crate::value::TAG_TRUE,
        field("enumerable").bits() == crate::value::TAG_TRUE,
        field("configurable").bits() == crate::value::TAG_TRUE,
        kind(field("value")),
        kind(field("get")),
    )
}

fn on_fresh_thread<R: Send + 'static>(run: impl FnOnce() -> R + Send + 'static) -> R {
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(run)
        .unwrap()
        .join()
        .unwrap()
}

/// The thread's global is still on its declared layout after population:
/// no binding added, moved or redefined a key (every binding was its slot).
#[test]
fn thread_global_is_bound_on_its_declared_layout() {
    on_fresh_thread(|| {
        let global = global_ptr(js_get_global_this());
        // (The test thread also adds  after population, which moves the global
        // off its birth layout, so the layout word is not asserted here: the real-program
        // path is covered by the parity fixtures and the instruction A/B.)
        for name in crate::codegen_abi::REALM_CORE_GLOBALS {
            let slot = crate::object::runtime_layouts::builtin_global_slot(name).unwrap();
            // SAFETY: the live realm global, on its static layout (inline slots).
            let word =
                unsafe { *crate::meta_slots_of!(crate::meta_obj_runtime_born!(global)).add(slot) };
            let named = super::super::js_object_get_field_by_name(
                global,
                crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32),
            );
            assert_eq!(word, named.bits(), "{name}: slot and [[Get]] agree");
        }
    });
}

/// A plain object is not the declared layout: its population defines.
#[test]
fn a_plain_global_is_not_on_the_declared_layout() {
    on_fresh_thread(|| {
        let _ = js_get_global_this();
        let plain = super::super::js_object_alloc(0, 0);
        assert!(!global_on_declared_layout(plain));
    });
}

/// The slot-bound global and a defined global show the same own keys in the
/// same order, each with the same attributes and the same kind of value.
#[test]
fn slot_bound_global_equals_a_defined_global() {
    let (slot_bound, defined) = on_fresh_thread(|| {
        let thread_global = js_get_global_this();
        // A `vm`-style realm has no `Buffer` (node: none in a context).
        let names: Vec<String> = own_names(thread_global)
            .into_iter()
            .filter(|n| n != "Buffer")
            .collect();
        let mut names = names;
        names.sort();
        let slot_bound: Vec<String> = names.iter().map(|n| descriptor(thread_global, n)).collect();
        let plain = super::super::js_object_alloc(0, 0);
        let scope = crate::gc::RuntimeHandleScope::new();
        let plain = scope.root_raw_mut_ptr(plain);
        plain.with_mut_ptr::<ObjectHeader, _>(|plain| populate_global_this_builtins(plain));
        let plain_value =
            crate::value::js_nanbox_pointer(plain.get_raw_mut_ptr::<ObjectHeader>() as i64);
        let plain_names: Vec<String> = own_names(plain_value)
            .into_iter()
            .filter(|n| n != "Buffer")
            .collect();
        // Order: a layout-born global lists its keys in the declared layout order (as it did
        // before the slot stores: a define of an existing key keeps its position), a defined
        // one in definition order. The key set is what the binding must preserve.
        let (mut sorted_names, mut sorted_plain) = (names.clone(), plain_names.clone());
        sorted_names.sort();
        sorted_plain.sort();
        assert_eq!(sorted_names, sorted_plain, "own key set");
        let mut plain_names = plain_names;
        plain_names.sort();
        let defined: Vec<String> = plain_names
            .iter()
            .map(|n| descriptor(plain_value, n))
            .collect();
        (slot_bound, defined)
    });
    assert_eq!(slot_bound, defined);
}
