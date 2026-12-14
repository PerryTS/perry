//! R-UNBORN-CALL: a call through an unborn declared prototype takes the
//! declared builtin method without birthing the chain. Premise: an unborn
//! intrinsic prototype is unwritten and its birth fills exactly the declared
//! keys, so the declarations (`runtime_layouts::TYPED_ARRAY_PROTOTYPE`, the
//! twelve kind prototypes, `MAP_PROTOTYPE`, `SET_PROTOTYPE`) must be the
//! born objects: same own keys in the same order, same attributes, and every
//! declared METHOD born holding a runtime builtin method closure: the builtin
//! of its key. Covers string and symbol keys (`@@iterator`, the
//! `@@toStringTag` getter), order, attributes, accessor vs data and builtin
//! identity; run under the default features and `native-host-objects`.
use super::*;
use crate::object::runtime_layouts as rl;
use crate::object::runtime_layouts::{DeclaredKey, LayoutAtom};

fn field(object: f64, name: &str) -> f64 {
    let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
    let ptr = crate::value::js_nanbox_get_pointer(object) as *const ObjectHeader;
    f64::from_bits(crate::object::js_object_get_field_by_name(ptr, key).bits())
}

fn is_true(value: f64) -> bool {
    value.to_bits() == crate::value::TAG_TRUE
}

fn is_function(value: f64) -> bool {
    crate::collection_iter::is_callable(value) && JSValue::from_bits(value.to_bits()).is_pointer()
}

/// A declared key: a string or a symbol, as the value `Reflect.ownKeys`
/// lists, with a label for messages.
struct Declared {
    label: String,
    key: f64,
    string: Option<String>,
    attrs: u8,
}

/// The declared keys of `atoms` with their attribute bytes, in the order
/// `Reflect.ownKeys` lists a born object: the string keys in declaration
/// order, then the symbol keys in declaration order.
fn declared_keys(atoms: &[LayoutAtom]) -> Vec<Declared> {
    let mut strings = Vec::new();
    let mut symbols = Vec::new();
    for &(atom, _, attrs, _) in atoms {
        // SAFETY: a declaration's atoms are static image atoms.
        if let Some(bytes) = unsafe { crate::object::layout_desc::atom_bytes(atom) } {
            let name = String::from_utf8(bytes.to_vec()).unwrap();
            let key = crate::value::js_nanbox_string(crate::string::js_string_from_bytes(
                name.as_ptr(),
                name.len() as u32,
            ) as i64);
            strings.push(Declared {
                label: name.clone(),
                key,
                string: Some(name),
                attrs,
            });
            continue;
        }
        // SAFETY: as above.
        let symbol =
            unsafe { crate::object::layout_desc::atom_symbol(atom) }.expect("a symbol atom");
        // SAFETY: a live symbol.
        let text = unsafe { crate::symbol::symbol_description_text(symbol) }
            .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
            .unwrap_or_default();
        let key = f64::from_bits(JSValue::pointer(symbol as *const u8).bits());
        symbols.push(Declared {
            label: format!("[{text}]"),
            key,
            string: None,
            attrs,
        });
    }
    strings.extend(symbols);
    strings
}

/// `value`'s own keys, through `Reflect.ownKeys`: strings as text, symbols
/// as their bits.
fn own_keys(value: f64) -> Vec<Result<String, u64>> {
    let keys = crate::object::property_ops::reflect_misc::js_reflect_own_keys(value);
    let array = crate::value::js_nanbox_get_pointer(keys) as *const crate::array::ArrayHeader;
    (0..crate::array::js_array_length(array))
        .map(|index| {
            let key = crate::array::js_array_get_f64_unchecked(array, index);
            super::super::property_ops::set::key_to_rust_string(key).ok_or(key.to_bits())
        })
        .collect()
}

fn function_name(value: f64) -> Option<String> {
    // SAFETY: a live function value.
    let name = unsafe { crate::object::method_call::spec_get_value(value, b"name") };
    super::super::property_ops::set::key_to_rust_string(name)
}

/// The value a declared data method of `label`'s prototype must be: the same
/// builtin as another key of it (the spec's aliases) or of another
/// intrinsic, or None when the method is its own builtin named by its key.
fn alias_of(label: &str, key: &Declared) -> Option<f64> {
    let proto = |name: &str| builtin_prototype_value(name);
    let own = |proto: f64, name: &[u8]| {
        // SAFETY: a live prototype.
        unsafe { crate::object::method_call::spec_get_value(proto, name) }
    };
    match (label, key.string.as_deref(), key.label.as_str()) {
        ("%TypedArray%.prototype", None, "[Symbol.iterator]") => Some(own(
            crate::value::js_nanbox_pointer(typed_array_intrinsic() as i64),
            b"values",
        )),
        ("%TypedArray%.prototype", Some("toString"), _) => Some(own(proto("Array"), b"toString")),
        ("Map.prototype", None, "[Symbol.iterator]") => Some(own(proto("Map"), b"entries")),
        ("Set.prototype", None, "[Symbol.iterator]") | ("Set.prototype", Some("keys"), _) => {
            Some(own(proto("Set"), b"values"))
        }
        _ => None,
    }
}

fn typed_array_intrinsic() -> *mut ObjectHeader {
    super::typed_array::typed_array_intrinsic_proto_ptr()
}

/// The born prototype `proto` is its declaration `atoms`: every own key,
/// string and symbol, in order; each key's attributes, accessor or data;
/// every declared method a runtime builtin method closure that is the
/// builtin of its key (its `name`, or the spec alias it must be), and
/// `constructor` the intrinsic constructor `ctor`.
fn check_born_is_declared(
    label: &str,
    proto: f64,
    atoms: &[LayoutAtom],
    ctor: f64,
    failures: &mut Vec<String>,
) {
    use crate::object::key_attrs::*;
    if !JSValue::from_bits(proto.to_bits()).is_pointer() {
        failures.push(format!("{label}: not born"));
        return;
    }
    let declared = declared_keys(atoms);
    let expected: Vec<Result<String, u64>> = declared
        .iter()
        .map(|d| d.string.clone().ok_or(d.key.to_bits()))
        .collect();
    let born = own_keys(proto);
    if born != expected {
        let labels: Vec<&str> = declared.iter().map(|d| d.label.as_str()).collect();
        failures.push(format!("{label}: own keys {born:?} != declared {labels:?}"));
    }
    for d in &declared {
        let name = &d.label;
        let attrs = d.attrs;
        let desc = super::super::js_object_get_own_property_descriptor(proto, d.key);
        if !JSValue::from_bits(desc.to_bits()).is_pointer() {
            failures.push(format!("{label}.{name}: no own descriptor"));
            continue;
        }
        let enumerable = is_true(field(desc, "enumerable"));
        let configurable = is_true(field(desc, "configurable"));
        if enumerable != (attrs & ENTRY_NON_ENUMERABLE == 0)
            || configurable != (attrs & ENTRY_NON_CONFIGURABLE == 0)
        {
            failures.push(format!(
                "{label}.{name}: enumerable/configurable differ from {attrs:#x}"
            ));
        }
        let get = field(desc, "get");
        let is_accessor = is_function(get) || is_function(field(desc, "set"));
        if (attrs & ENTRY_ACCESSOR != 0) != is_accessor {
            failures.push(format!(
                "{label}.{name}: accessor/data differs from {attrs:#x}"
            ));
            continue;
        }
        if attrs & ENTRY_ACCESSOR != 0 {
            if is_function(get) != (attrs & ENTRY_HAS_GET != 0)
                || is_function(field(desc, "set")) != (attrs & ENTRY_HAS_SET != 0)
            {
                failures.push(format!(
                    "{label}.{name}: accessor halves differ from {attrs:#x}"
                ));
            }
            let want = format!("get {name}");
            if is_function(get) && function_name(get).as_deref() != Some(want.as_str()) {
                failures.push(format!(
                    "{label}.{name}: getter name {:?} != {want:?}",
                    function_name(get)
                ));
            }
            continue;
        }
        if is_true(field(desc, "writable")) != (attrs & ENTRY_NON_WRITABLE == 0) {
            failures.push(format!("{label}.{name}: writable differs from {attrs:#x}"));
        }
        let value = field(desc, "value");
        if d.string.as_deref() == Some("constructor") {
            if value.to_bits() != ctor.to_bits() {
                failures.push(format!(
                    "{label}.constructor: not the intrinsic constructor"
                ));
            }
            continue;
        }
        let method = match &d.string {
            Some(s) => rl::declared_key(atoms, s.as_bytes()) == DeclaredKey::Method,
            None => attrs == crate::object::key_attrs::ENTRY_NON_ENUMERABLE,
        };
        if !method {
            continue;
        }
        if !crate::object::builtin_proto::is_builtin_method(value) {
            failures.push(format!(
                "{label}.{name}: declared a method, born not a builtin method"
            ));
            continue;
        }
        match alias_of(label, d) {
            Some(alias) if alias.to_bits() != value.to_bits() => {
                failures.push(format!("{label}.{name}: not the spec's same builtin"));
            }
            Some(_) => {}
            None => {
                if function_name(value).as_deref() != Some(name.as_str()) {
                    failures.push(format!(
                        "{label}.{name}: builtin named {:?}",
                        function_name(value)
                    ));
                }
            }
        }
    }
}

const KINDS: [(&str, u8); 12] = {
    use crate::typedarray as k;
    [
        ("Int8Array", k::KIND_INT8),
        ("Uint8Array", k::KIND_UINT8),
        ("Uint8ClampedArray", k::KIND_UINT8_CLAMPED),
        ("Int16Array", k::KIND_INT16),
        ("Uint16Array", k::KIND_UINT16),
        ("Int32Array", k::KIND_INT32),
        ("Uint32Array", k::KIND_UINT32),
        ("Float16Array", k::KIND_FLOAT16),
        ("Float32Array", k::KIND_FLOAT32),
        ("Float64Array", k::KIND_FLOAT64),
        ("BigInt64Array", k::KIND_BIGINT64),
        ("BigUint64Array", k::KIND_BIGUINT64),
    ]
};

/// The premise: each declaration is its born prototype. Red when a
/// declaration misses, reorders or mis-attributes a born key, or declares a
/// METHOD the birth fills with something else.
#[test]
fn declared_methods_are_born_builtins() {
    let _lock = crate::gc::global_side_table_test_lock();
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(|| {
            js_get_global_this();
            let mut failures = Vec::new();
            for (name, kind) in KINDS {
                let atoms = rl::typed_array_kind_prototype_atoms(kind).expect("a declared kind");
                let ctor = builtin_constructor_value(name);
                check_born_is_declared(
                    name,
                    builtin_prototype_value(name),
                    atoms,
                    ctor,
                    &mut failures,
                );
            }
            // %TypedArray%: the [[Prototype]] of every kind constructor.
            let ta_ctor =
                crate::object::js_object_get_prototype_of(builtin_constructor_value("Int8Array"));
            check_born_is_declared(
                "%TypedArray%.prototype",
                crate::value::js_nanbox_pointer(typed_array_intrinsic() as i64),
                rl::TYPED_ARRAY_PROTOTYPE::ATOMS,
                ta_ctor,
                &mut failures,
            );
            for name in ["Map", "Set"] {
                let atoms = if name == "Map" {
                    rl::MAP_PROTOTYPE::ATOMS
                } else {
                    rl::SET_PROTOTYPE::ATOMS
                };
                check_born_is_declared(
                    &format!("{name}.prototype"),
                    builtin_prototype_value(name),
                    atoms,
                    builtin_constructor_value(name),
                    &mut failures,
                );
            }
            for failure in &failures {
                eprintln!("UNBORNCALL-PREMISE {failure}");
            }
            assert!(failures.is_empty(), "{} failures", failures.len());
        })
        .unwrap()
        .join()
        .unwrap();
}

fn word_of(value: f64) -> u32 {
    let ptr = crate::value::js_nanbox_get_pointer(value) as *const ObjectHeader;
    // SAFETY: a live prototype of this thread's realm.
    unsafe { (*ptr).parent_class_id }
}

/// DECLBIRTH1: a typed-array prototype (and Map/Set's) the realm reaches is
/// born on its declared layout and keeps the layout's word through its
/// population and seal, so the builtin-method proof is one compare per link
/// (`typed_array_chain::on_declared_layout`). A program write moves the word:
/// a replaced `%TypedArray%.prototype.subarray` (the shadow bit) and a
/// replaced kind `constructor`; the other kinds keep theirs.
#[test]
fn born_prototypes_carry_declared_words() {
    let _lock = crate::gc::global_side_table_test_lock();
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(|| {
            js_get_global_this();
            let mut failures = Vec::new();
            for (name, kind) in KINDS {
                let (word, desc) = rl::typed_array_kind_prototype_layout(kind).expect("a kind");
                let defined = desc.is_some();
                let got = word_of(builtin_prototype_value(name));
                if defined && got != word {
                    failures.push(format!(
                        "{name}.prototype word {got:#x} != declared {word:#x}"
                    ));
                }
            }
            let ta = crate::value::js_nanbox_pointer(typed_array_intrinsic() as i64);
            if rl::TYPED_ARRAY_PROTOTYPE::defined()
                && word_of(ta) != rl::TYPED_ARRAY_PROTOTYPE::WORD
            {
                failures.push(format!("%TypedArray%.prototype word {:#x}", word_of(ta)));
            }
            for (name, word, defined) in [
                ("Map", rl::MAP_PROTOTYPE::WORD, rl::MAP_PROTOTYPE::defined()),
                ("Set", rl::SET_PROTOTYPE::WORD, rl::SET_PROTOTYPE::defined()),
            ] {
                let got = word_of(builtin_prototype_value(name));
                if defined && got != word {
                    failures.push(format!(
                        "{name}.prototype word {got:#x} != declared {word:#x}"
                    ));
                }
            }
            // Program writes move the word.
            let replacement = field(builtin_prototype_value("Map"), "get");
            let set = |object: f64, name: &str| {
                let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
                let ptr = crate::value::js_nanbox_get_pointer(object) as *mut ObjectHeader;
                crate::object::js_object_set_field_by_name(ptr, key, replacement);
            };
            if rl::TYPED_ARRAY_PROTOTYPE::defined() {
                set(ta, "subarray");
                if word_of(ta) == rl::TYPED_ARRAY_PROTOTYPE::WORD {
                    failures
                        .push("a replaced subarray left %TypedArray%.prototype on its word".into());
                }
            }
            let (word, desc) =
                rl::typed_array_kind_prototype_layout(crate::typedarray::KIND_INT32).unwrap();
            if desc.is_some() {
                set(builtin_prototype_value("Int32Array"), "constructor");
                if word_of(builtin_prototype_value("Int32Array")) == word {
                    failures.push(
                        "a replaced constructor left Int32Array.prototype on its word".into(),
                    );
                }
                let w8 =
                    rl::typed_array_kind_prototype_word(crate::typedarray::KIND_UINT8).unwrap();
                if word_of(builtin_prototype_value("Uint8Array")) != w8 {
                    failures.push("Uint8Array.prototype moved with Int32Array's write".into());
                }
            }
            for failure in &failures {
                eprintln!("DECLBIRTH-PREMISE {failure}");
            }
            assert!(failures.is_empty(), "{} failures", failures.len());
        })
        .unwrap()
        .join()
        .unwrap();
}

/// A call through an unborn typed-array chain and a collection constructor's
/// adder on an unborn prototype birth nothing; declared accessors, read-only
/// data and `constructor` are not answered; a born prototype is read as
/// today (its `Get` births nothing).
#[test]
fn calls_through_unborn_declared_prototypes_birth_nothing() {
    use crate::object::BuiltinConstructorIdentity as I;
    let _lock = crate::gc::global_side_table_test_lock();
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(|| {
            js_get_global_this();
            let scope = crate::gc::RuntimeHandleScope::new();
            let ta =
                crate::typedarray::js_typed_array_new(crate::typedarray::KIND_UINT32 as i32, 4.0);
            let ta = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(ta as i64));
            assert_eq!(
                crate::array::intrinsic_prototype_addr_if_bound(I::Uint32Array),
                0,
                "unborn at start"
            );
            let args = [5.0];
            for name in [&b"fill"[..], b"set", b"subarray", b"slice", b"join"] {
                // SAFETY: a live typed array and one argument.
                let selected = unsafe {
                    crate::object::builtin_proto::redirect_call(
                        ta.get_nanbox_f64(),
                        name,
                        args.as_ptr(),
                        1,
                    )
                };
                assert!(
                    selected.is_none(),
                    "{}: the declared builtin",
                    String::from_utf8_lossy(name)
                );
            }
            for name in [
                &b"byteLength"[..],
                b"length",
                b"buffer",
                b"BYTES_PER_ELEMENT",
                b"constructor",
                b"hasOwnProperty",
                b"nope",
            ] {
                // SAFETY: as above.
                let answered = unsafe {
                    crate::object::typed_array_chain::unborn_chain_builtin_method(
                        ta.get_nanbox_f64(),
                        name,
                    )
                };
                assert!(
                    !answered,
                    "{}: not a declared method",
                    String::from_utf8_lossy(name)
                );
            }
            assert_eq!(
                crate::array::intrinsic_prototype_addr_if_bound(I::Uint32Array),
                0,
                "no birth"
            );
            let map = crate::map::js_map_alloc(4) as usize;
            let set = crate::set::js_set_alloc(4) as usize;
            assert!(crate::collection_iter::constructor_adder_declared(
                I::Map,
                map,
                b"set"
            ));
            assert!(crate::collection_iter::constructor_adder_declared(
                I::Set,
                set,
                b"add"
            ));
            assert!(!crate::collection_iter::constructor_adder_declared(
                I::Map,
                map,
                b"size"
            ));
            assert!(!crate::collection_iter::constructor_adder_declared(
                I::Map,
                map,
                b"constructor"
            ));
            assert!(!crate::collection_iter::constructor_adder_declared(
                I::WeakMap,
                map,
                b"set"
            ));
            assert_eq!(
                crate::array::intrinsic_prototype_addr_if_bound(I::Map),
                0,
                "Map unborn"
            );
            assert_eq!(
                crate::array::intrinsic_prototype_addr_if_bound(I::Set),
                0,
                "Set unborn"
            );
            // Born: the structural path.
            builtin_prototype_value("Uint32Array");
            builtin_prototype_value("Map");
            // SAFETY: as above.
            assert!(!unsafe {
                crate::object::typed_array_chain::unborn_chain_builtin_method(
                    ta.get_nanbox_f64(),
                    b"fill",
                )
            });
            // Born on its declared layout and unwritten: the adder is proven by
            // the family prototype's shadow bit alone (DECLBIRTH1).
            assert!(crate::collection_iter::constructor_adder_declared(
                I::Map,
                map,
                b"set"
            ));
            // What "unwritten" reads: bit 30 of the born prototype's own word
            // (`layout_desc::LAYOUT_SHADOW_BIT`). Every program write on a sealed
            // intrinsic (a value stored in place, `defineProperty`, an add or a
            // delete) reaches `builtin_proto::note_family_write`, which sets it,
            // and no restamp clears it. DEC 250 refuses an image member before
            // that today; the write the lock would let through is that call.
            let map_proto = crate::array::intrinsic_prototype_addr_if_bound(I::Map)
                as *mut crate::object::ObjectHeader;
            // SAFETY: the realm's born Map.prototype.
            assert_eq!(
                unsafe { (*map_proto).parent_class_id },
                rl::MAP_PROTOTYPE::WORD,
                "premise: born on MAP_PROTOTYPE and unwritten"
            );
            crate::object::builtin_proto::note_family_write_for_tests(
                crate::object::builtin_proto::BuiltinProto::Map,
            );
            // SAFETY: as above.
            assert_ne!(
                unsafe { (*map_proto).parent_class_id }
                    & crate::object::layout_desc::LAYOUT_SHADOW_BIT,
                0,
                "a write sets the shadow bit"
            );
            assert!(
                !crate::collection_iter::constructor_adder_declared(I::Map, map, b"set"),
                "a written Map.prototype proves no adder"
            );
        })
        .unwrap()
        .join()
        .unwrap();
}
