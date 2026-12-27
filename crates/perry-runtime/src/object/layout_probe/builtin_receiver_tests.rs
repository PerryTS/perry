//! What the probe answers for a built-in value that is no ordinary object.
use super::*;

const UNDEFINED: f64 = f64::from_bits(crate::value::TAG_UNDEFINED);

fn atom(name: &'static [u8]) -> u64 {
    crate::value::JSValue::string_ptr(crate::string::static_key_atom(name)).bits()
}

unsafe fn read(recv: f64, name: &'static [u8]) -> f64 {
    let key = atom(name);
    let hash = crate::string::property_atom_hash((key & POINTER_MASK) as *const _);
    perry_probe_get_value(test_dir(), recv.to_bits(), key, hash)
}

fn boxed(cell: *const u8) -> f64 {
    crate::value::js_nanbox_pointer(cell as i64)
}

unsafe fn receivers() -> Vec<(&'static str, f64, Vec<&'static [u8]>)> {
    let text = |s: &str| {
        crate::value::js_nanbox_string(crate::string::js_string_from_bytes(
            s.as_ptr(),
            s.len() as u32,
        ) as i64)
    };
    vec![
        (
            "Map",
            boxed(crate::map::js_map_alloc(0).cast()),
            vec![
                b"forEach", b"keys", b"values", b"entries", b"get", b"set", b"has", b"delete",
                b"clear",
            ],
        ),
        (
            "Set",
            boxed(crate::set::js_set_alloc(0).cast()),
            vec![
                b"forEach", b"keys", b"values", b"entries", b"add", b"has", b"delete", b"clear",
                b"union",
            ],
        ),
        (
            "String",
            text("a longer text"),
            vec![b"slice", b"padEnd", b"valueOf", b"toString", b"charCodeAt"],
        ),
        ("Number", 1.5, vec![b"toFixed", b"toString", b"valueOf"]),
        (
            "Boolean",
            f64::from_bits(crate::value::TAG_TRUE),
            vec![b"toString", b"valueOf"],
        ),
    ]
}

/// Every method is the one its family's prototype holds; a name no prototype holds, an accessor and a name the
/// value answers itself decline.
#[test]
fn a_builtin_value_reads_the_methods_of_its_prototype_and_nothing_else() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    crate::gc::initialize_runtime_fixture();
    crate::object::js_get_global_this();
    unsafe {
        for (family, recv, names) in receivers() {
            // A program's names are atoms before the first prototype is born.
            names.iter().for_each(|name| {
                atom(name);
            });
            let proto = crate::object::global_this::builtin_prototype_value(family);
            let proto = (proto.to_bits() & POINTER_MASK) as *const ObjectHeader;
            let named = family_of(recv).map(|f| BuiltinProto::ALL[f as usize].1);
            assert_eq!(named, Some(family));
            for name in names {
                let held = crate::object::js_object_get_field_by_name(
                    proto,
                    (atom(name) & POINTER_MASK) as *const _,
                );
                let found = read(recv, name);
                let label = String::from_utf8_lossy(name);
                assert!(
                    crate::closure::is_closure_ptr((found.to_bits() & POINTER_MASK) as usize),
                    "{family}.{label} is found"
                );
                assert_eq!(found.to_bits(), held.bits(), "{family}.{label}");
            }
            for name in [b"nope".as_slice(), b"size", b"length", b"0", b"__proto__"] {
                assert_eq!(
                    read(recv, name).to_bits(),
                    TAG_HOLE,
                    "{family}.{}",
                    String::from_utf8_lossy(name)
                );
            }
        }
        for value in [UNDEFINED, f64::from_bits(TAG_NULL)] {
            assert_eq!(read(value, b"toString").to_bits(), TAG_HOLE);
        }
    }
}

/// An own property comes before the prototype's, and a cell with its own
/// [[Prototype]] is answered from that one.
#[test]
fn the_state_of_the_cell_comes_first() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    crate::gc::initialize_runtime_fixture();
    crate::object::js_get_global_this();
    unsafe {
        for (family, recv) in [
            ("Map", boxed(crate::map::js_map_alloc(0).cast())),
            ("Set", boxed(crate::set::js_set_alloc(0).cast())),
        ] {
            crate::object::global_this::builtin_prototype_value(family);
            crate::object::js_object_set_field_by_name(
                (recv.to_bits() & POINTER_MASK) as *mut ObjectHeader,
                (atom(b"keys") & POINTER_MASK) as *const _,
                7.0,
            );
            assert_eq!(read(recv, b"keys"), 7.0, "{family}");
            assert_ne!(read(recv, b"values").to_bits(), TAG_HOLE, "{family}");
            let proto = crate::object::js_object_alloc(0, 1);
            crate::object::js_object_set_field_by_name(
                proto,
                (atom(b"clear") & POINTER_MASK) as *const _,
                8.0,
            );
            crate::object::js_object_set_prototype_of(recv, boxed(proto.cast()));
            assert_eq!(read(recv, b"keys"), 7.0, "{family}");
            assert_eq!(read(recv, b"clear"), 8.0, "{family}");
            assert_eq!(read(recv, b"values").to_bits(), TAG_HOLE, "{family}");
            crate::object::js_object_set_prototype_of(recv, f64::from_bits(TAG_NULL));
            assert_eq!(read(recv, b"clear").to_bits(), TAG_HOLE, "{family}");
        }
    }
}
