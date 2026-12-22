//! CHAINIMG P1: the build-time chain images of the declared builtin prototype
//! layouts (`object/runtime_layouts/builtin_chain_image.rs`). The generator
//! runs `chain_desc::build` on a fresh realm and writes what it made; the
//! check test fails when the file is stale. Regenerate with
//! `PERRY_CHAIN_IMAGE_WRITE=1 cargo test -p perry-runtime --lib builtin_chain_image_is_current`.
use super::*;
use crate::object::chain_desc::{ChainImage, ImageEntry, IMAGE_OWN};

/// The declared layouts that have an image, parents first: (name in the
/// generated file and in `runtime_layouts`, parent name, live object).
fn image_layouts() -> Vec<(&'static str, Option<&'static str>, *const ObjectHeader)> {
    let op = crate::array::object_prototype_addr() as *const ObjectHeader;
    let fp = crate::array::function_prototype_addr() as *const ObjectHeader;
    let ap = crate::array::array_prototype_addr() as *const crate::array::ArrayHeader;
    // SAFETY: the realm's own Array.prototype, an array with its named holder.
    let named = unsafe { crate::array::array_property_bag(ap) } as *const ObjectHeader;
    vec![
        ("OBJECT_PROTOTYPE", None, op),
        ("FUNCTION_PROTOTYPE", Some("OBJECT_PROTOTYPE"), fp),
        ("ARRAY_PROTOTYPE_NAMED", Some("OBJECT_PROTOTYPE"), named),
        (
            "MAP_PROTOTYPE",
            Some("OBJECT_PROTOTYPE"),
            born_prototype("Map"),
        ),
        (
            "SET_PROTOTYPE",
            Some("OBJECT_PROTOTYPE"),
            born_prototype("Set"),
        ),
        (
            "REGEXP_PROTOTYPE",
            Some("OBJECT_PROTOTYPE"),
            born_prototype("RegExp"),
        ),
        (
            "TEXT_DECODER_PROTOTYPE",
            Some("OBJECT_PROTOTYPE"),
            born_prototype("TextDecoder"),
        ),
        (
            "EVENT_TARGET_PROTOTYPE",
            Some("OBJECT_PROTOTYPE"),
            born_prototype("EventTarget"),
        ),
        (
            "ERROR_PROTOTYPE",
            Some("OBJECT_PROTOTYPE"),
            born_prototype("Error"),
        ),
        (
            "TYPED_ARRAY_PROTOTYPE",
            Some("OBJECT_PROTOTYPE"),
            typed_array_prototype(),
        ),
        (
            "INT8_ARRAY_PROTOTYPE",
            Some("TYPED_ARRAY_PROTOTYPE"),
            born_prototype("Int8Array"),
        ),
        (
            "UINT8_ARRAY_PROTOTYPE",
            Some("TYPED_ARRAY_PROTOTYPE"),
            born_prototype("Uint8Array"),
        ),
        (
            "UINT8_CLAMPED_ARRAY_PROTOTYPE",
            Some("TYPED_ARRAY_PROTOTYPE"),
            born_prototype("Uint8ClampedArray"),
        ),
        (
            "INT16_ARRAY_PROTOTYPE",
            Some("TYPED_ARRAY_PROTOTYPE"),
            born_prototype("Int16Array"),
        ),
        (
            "UINT16_ARRAY_PROTOTYPE",
            Some("TYPED_ARRAY_PROTOTYPE"),
            born_prototype("Uint16Array"),
        ),
        (
            "INT32_ARRAY_PROTOTYPE",
            Some("TYPED_ARRAY_PROTOTYPE"),
            born_prototype("Int32Array"),
        ),
        (
            "UINT32_ARRAY_PROTOTYPE",
            Some("TYPED_ARRAY_PROTOTYPE"),
            born_prototype("Uint32Array"),
        ),
        (
            "FLOAT16_ARRAY_PROTOTYPE",
            Some("TYPED_ARRAY_PROTOTYPE"),
            born_prototype("Float16Array"),
        ),
        (
            "FLOAT32_ARRAY_PROTOTYPE",
            Some("TYPED_ARRAY_PROTOTYPE"),
            born_prototype("Float32Array"),
        ),
        (
            "FLOAT64_ARRAY_PROTOTYPE",
            Some("TYPED_ARRAY_PROTOTYPE"),
            born_prototype("Float64Array"),
        ),
        (
            "BIGINT64_ARRAY_PROTOTYPE",
            Some("TYPED_ARRAY_PROTOTYPE"),
            born_prototype("BigInt64Array"),
        ),
        (
            "BIGUINT64_ARRAY_PROTOTYPE",
            Some("TYPED_ARRAY_PROTOTYPE"),
            born_prototype("BigUint64Array"),
        ),
    ]
}

/// The realm's `%TypedArray%.prototype`, born now.
fn typed_array_prototype() -> *const ObjectHeader {
    crate::object::global_this::ensure_typed_array_intrinsic().1
}

/// The realm's prototype of lazy family `name`, born now.
fn born_prototype(name: &str) -> *const ObjectHeader {
    let identity =
        crate::object::BuiltinConstructorIdentity::for_name(name).expect("a builtin family");
    crate::array::intrinsic_prototype_addr(identity) as *const ObjectHeader
}

fn on_a_fresh_thread(body: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(body)
        .expect("spawn chain image test thread")
        .join()
        .expect("chain image test thread panicked");
}

/// `text` as a property atom (the interned key a store records).
fn key(text: &str) -> *const crate::StringHeader {
    crate::string::intern_ascii_literal(text.as_bytes())
}

/// The image source `build` gives on this thread's fresh realm. Each node is
/// built against its parent's fresh build (never against a live desc that
/// may itself be an image copy), so the file depends on `build` alone.
unsafe fn generate() -> String {
    image_verify::BUILD_ONLY.with(|b| b.set(true));
    let _ = crate::object::js_get_global_this();
    let mut fresh: Vec<(&str, *mut ChainNode, *const ChainDesc)> = Vec::new();
    let mut out = String::from(
        "// @generated by `chain_glue::chain_image_tests::generate` from `chain_desc::build`\n\
         // (CHAINIMG P1): the desc of each declared builtin prototype layout on a pristine\n\
         // chain, as data. A row is linked only through the descriptor of its layout\n\
         // (`runtime_layout!` `chain_image = ROW`, `PerryLayoutDesc::chain_image`). Do not edit. Regenerate:\n\
         // PERRY_CHAIN_IMAGE_WRITE=1 cargo test -p perry-runtime --lib builtin_chain_image_is_current\n\
         use super::chain_desc::{ChainImage, ImageEntry, IMAGE_OWN};\n",
    );
    for (name, parent_name, obj) in image_layouts() {
        assert!(!obj.is_null(), "{name}: no live object");
        let n = node_of(obj);
        assert!(!n.is_null(), "{name}: no chain node");
        let mut keys = Vec::new();
        let why = own_keys_why(n, &mut keys);
        assert_eq!(why, 0, "{name}: the lister gave up (check {why})");
        let parent = parent_name.map(|p| fresh.iter().find(|f| f.0 == p).expect("parent first"));
        match parent {
            None => assert!((*n).parent.is_null(), "{name}: has a parent node"),
            Some(&(_, pn, _)) => assert_eq!((*n).parent, pn, "{name}: not under its parent's node"),
        }
        // Build against the parent's fresh build.
        let live_parent_desc = parent.map(|&(_, pn, _)| (*pn).desc);
        if let Some(&(_, pn, pd)) = parent {
            (*pn).desc = pd;
        }
        let d = cd::build(n, &keys);
        if let (Some(&(_, pn, _)), Some(live)) = (parent, live_parent_desc) {
            (*pn).desc = live;
        }
        assert!((*d).boundary.is_null(), "{name}: the build has a boundary");
        let r = record_of(
            super::super::super::ordinary_dir_addr(),
            LayoutWord((*obj).parent_class_id),
        );
        let own = (*r).logical_key_count;
        out.push_str(&format!(
            "\n#[unsafe(export_name = \"perry_chain_image_{name}\")]\npub(crate) static {name}: ChainImage = ChainImage {{\n    word: crate::object::runtime_layouts::{name}::WORD,\n    parent: {},\n    own: {own},\n    mask: {},\n    count: {},\n    enum_count: {},\n    store_clear: {},\n    entries: &[\n",
            parent_name.map_or("None".to_string(), |p| format!("Some(&{p})")),
            (*d).mask,
            (*d).count,
            (*d).enum_count,
            (*d).store_clear,
        ));
        let es = ChainDesc::entries(d);
        for b in 0..=(*d).mask as usize {
            let e = &*es.add(b);
            if e.key_bits == cd::EMPTY_KEY {
                continue;
            }
            if e.holder == n {
                out.push_str(&format!(
                    "        ImageEntry {{ bucket: {b}, from: IMAGE_OWN, loc: {}, load: {:#x}, hash32: {:#010x}, act: {}, enumerable: {}, store: {} }},\n",
                    e.loc, e.load, e.hash32, e.act, e.enumerable, e.store
                ));
            } else {
                let &(_, _, pd) = parent.expect("an inherited entry without a parent");
                let pes = ChainDesc::entries(pd);
                let from = (0..=(*pd).mask as usize)
                    .find(|&j| (*pes.add(j)).key_bits == e.key_bits)
                    .expect("an inherited key the parent's desc lacks");
                let pe = &*pes.add(from);
                assert!(
                    pe.holder == e.holder
                        && pe.loc == e.loc
                        && pe.load == e.load
                        && pe.hash32 == e.hash32
                        && pe.act == e.act
                        && pe.store == e.store
                        && pe.enumerable == e.enumerable,
                    "{name}: inherited entry differs from the parent's"
                );
                out.push_str(&format!(
                    "        ImageEntry {{ bucket: {b}, from: {from}, loc: 0, load: 0, hash32: 0, act: 0, enumerable: false, store: 0 }},\n"
                ));
            }
        }
        out.push_str("    ],\n};\n");
        fresh.push((name, n, d));
    }
    for (_, _, d) in fresh {
        cd::free_unpublished(d);
    }
    out
}

/// The checked-in images are what `build` makes now (stale = red). With
/// `PERRY_CHAIN_IMAGE_WRITE=1` the file is rewritten instead.
#[test]
fn builtin_chain_image_is_current() {
    let _lock = crate::gc::global_side_table_test_lock();
    let (tx, rx) = std::sync::mpsc::channel();
    on_a_fresh_thread(move || {
        let _scope = crate::gc::RuntimeHandleScope::new();
        let _no_move = crate::gc::GcSuppressScope::new();
        tx.send(unsafe { generate() }).unwrap();
    });
    let text = rx.recv().unwrap();
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/src/object/runtime_layouts/builtin_chain_image.rs"
    );
    if std::env::var("PERRY_CHAIN_IMAGE_WRITE").as_deref() == Ok("1") {
        std::fs::write(path, &text).expect("write the chain image file");
        return;
    }
    assert!(
        text == include_str!("../runtime_layouts/builtin_chain_image.rs"),
        "builtin_chain_image.rs is stale: regenerate it (PERRY_CHAIN_IMAGE_WRITE=1)"
    );
}

/// DYNP D1 on the live realm: every declared builtin prototype's node is
/// image-born on a fresh realm (the census: no build), and each copy equals
/// what `build` makes for it now, field by field.
#[test]
fn image_copies_equal_build_on_a_fresh_realm() {
    let _lock = crate::gc::global_side_table_test_lock();
    on_a_fresh_thread(|| unsafe {
        let _scope = crate::gc::RuntimeHandleScope::new();
        let _no_move = crate::gc::GcSuppressScope::new();
        let _ = crate::object::js_get_global_this();
        for (name, _, obj) in image_layouts() {
            let n = node_of(obj);
            assert!(!n.is_null(), "{name}: no node");
            // The row the node took from the layout it was born on.
            let img = (*n).born_image;
            assert!(!img.is_null(), "{name}: the birth handed the node no row");
            let img = &*img;
            assert_eq!(img.word, (*obj).parent_class_id, "{name}: image word");
            assert!(
                std::ptr::eq((*n).image, img),
                "{name}: node is not image-born"
            );
            assert_eq!(image_verify::difference(n, (*n).desc), None, "{name}");
        }
    });
}

/// Sabotage: an image that differs from `build` in one byte (the store
/// answer of one own entry) is caught by the D1 compare.
#[test]
fn a_wrong_image_is_caught_by_the_compare() {
    let _lock = crate::gc::global_side_table_test_lock();
    on_a_fresh_thread(|| unsafe {
        let _scope = crate::gc::RuntimeHandleScope::new();
        let _no_move = crate::gc::GcSuppressScope::new();
        let _ = crate::object::js_get_global_this();
        let (_, _, op) = image_layouts()[0];
        let n = node_of(op);
        let good = &crate::object::builtin_chain_image::OBJECT_PROTOTYPE;
        let mut entries: Vec<ImageEntry> = good.entries.to_vec();
        let own = entries
            .iter_mut()
            .find(|e| e.from == IMAGE_OWN)
            .expect("an own entry");
        own.store ^= 1;
        let bad: &'static ChainImage = Box::leak(Box::new(ChainImage {
            entries: Box::leak(entries.into_boxed_slice()),
            parent: None,
            ..*good
        }));
        let r = record_of(
            super::super::super::ordinary_dir_addr(),
            LayoutWord((*op).parent_class_id),
        );
        let list = crate::array::array_elements_ptr((*r).keys as usize as *const _) as *const u64;
        let d = cd::from_image(n, bad, list, std::ptr::null());
        let diff = image_verify::difference(n, d);
        cd::free_unpublished(d);
        assert!(diff.is_some(), "the compare missed a wrong store byte");
        // The checked-in image passes the same compare.
        let d = cd::from_image(n, good, list, std::ptr::null());
        assert_eq!(image_verify::difference(n, d), None);
        cd::free_unpublished(d);
    });
}

/// DYNP D2 before birth: a key added to `%Object.prototype%` before the
/// realm births `%Function.prototype%` and `%Array.prototype%` refuses every
/// image (the written prototype is off its declared word, so its
/// descendants' parents are not image-born), and the inherited key is
/// answered from the writer. A compiled program cannot add a key there
/// (DEC 250: `%Object.prototype%` is add-locked and the program store
/// throws, `builtin_proto_tests`); the one writer that can is a runtime
/// definition, so the test writes through that.
#[test]
fn an_ancestor_write_before_birth_refuses_the_images() {
    let _lock = crate::gc::global_side_table_test_lock();
    on_a_fresh_thread(|| unsafe {
        let _scope = crate::gc::RuntimeHandleScope::new();
        let _no_move = crate::gc::GcSuppressScope::new();
        let _ = crate::object::global_this::ensure_object_intrinsics();
        let op = crate::array::object_prototype_addr() as *mut ObjectHeader;
        let on = node_of(op);
        assert!(
            !on.is_null() && !(*on).image.is_null(),
            "fresh Object.prototype not image-born"
        );
        let k = key("chainImageX");
        crate::object::own_override::as_builtin_definition(|| {
            crate::object::js_object_set_field_by_name(op, k, 1.0)
        });
        assert!(
            (*node_of(op)).image.is_null(),
            "a written Object.prototype kept its image"
        );
        let _ = crate::object::js_get_global_this();
        for (name, _, obj) in image_layouts() {
            let n = node_of(obj);
            assert!(!n.is_null(), "{name}: no node");
            assert!(
                (*n).image.is_null(),
                "{name}: image-born under a written ancestor"
            );
        }
        // Each refused descendant holds what `build` makes over the written
        // ancestor (the D1 field-by-field compare; the written prototype
        // itself is past the lister, its shadow bit set).
        for (name, _, obj) in image_layouts().into_iter().skip(1) {
            let n = node_of(obj);
            assert_eq!(
                image_verify::difference(n, (*n).desc),
                None,
                "{name}: desc is not the build"
            );
        }
    });
}

/// DYNP D2 after birth, through the store entry compiled code calls
/// (`js_object_set_field_by_name`, the strict [[Set]]): a key a program adds
/// to `%Array.prototype%` (not add-locked) once the realm is image-born
/// rebuilds that node and clears its image, and only its image; a runtime
/// definition that adds a key to `%Object.prototype%` then rebuilds the
/// whole subtree and clears every image.
#[test]
fn an_ancestor_write_after_birth_clears_the_images() {
    let _lock = crate::gc::global_side_table_test_lock();
    on_a_fresh_thread(|| unsafe {
        let _scope = crate::gc::RuntimeHandleScope::new();
        let _no_move = crate::gc::GcSuppressScope::new();
        let _ = crate::object::js_get_global_this();
        let layouts = image_layouts();
        for (name, _, obj) in &layouts {
            assert!(!(*node_of(*obj)).image.is_null(), "{name}: not image-born");
        }
        let ap = crate::array::array_prototype_addr() as *mut ObjectHeader;
        let ka = key("chainImageA");
        crate::object::js_object_set_field_by_name(ap, ka, 3.0);
        let named = crate::array::array_property_bag(ap as *const crate::array::ArrayHeader)
            as *const ObjectHeader;
        assert!(
            (*node_of(named)).image.is_null(),
            "Array.prototype kept its image after a program write"
        );
        for (name, _, obj) in &layouts[..2] {
            assert!(
                !(*node_of(*obj)).image.is_null(),
                "{name}: lost its image to a sibling write"
            );
        }
        let op = layouts[0].2 as *mut ObjectHeader;
        crate::object::own_override::as_builtin_definition(|| {
            crate::object::js_object_set_field_by_name(op, key("chainImageY"), 2.0)
        });
        for (name, _, obj) in &layouts {
            assert!(
                (*node_of(*obj)).image.is_null(),
                "{name}: kept its image after the write"
            );
        }
        // The unwritten descendant holds what `build` makes over the writer.
        let fnode = node_of(layouts[1].2);
        assert_eq!(
            image_verify::difference(fnode, (*fnode).desc),
            None,
            "Function.prototype desc is not the build"
        );
    });
}

/// R-DECL-FILL (DYNP D7): the declared layout is the only authority for a
/// filled prototype's attributes, so each member's observable descriptor is
/// checked against the spec here: every declared slot is filled, every
/// method is the function of its own name (or the spec's alias), `size` is
/// a getter-only accessor and `@@toStringTag` is read-only data.
#[test]
fn filled_map_and_set_prototypes_have_their_spec_descriptors() {
    let _lock = crate::gc::global_side_table_test_lock();
    on_a_fresh_thread(|| unsafe {
        let _scope = crate::gc::RuntimeHandleScope::new();
        let _no_move = crate::gc::GcSuppressScope::new();
        let _ = crate::object::js_get_global_this();
        let text = |s: &str| {
            let p = crate::string::js_string_from_bytes(s.as_ptr(), s.len() as u32);
            f64::from_bits(crate::js_nanbox_string(p as i64).to_bits())
        };
        let sym = |s: &str| {
            let p = crate::symbol::well_known_symbol(s);
            f64::from_bits(crate::value::JSValue::pointer(p as *const u8).bits())
        };
        let get =
            |o: f64, k: &str| crate::value::js_get_property(o, k.as_ptr() as i64, k.len() as i64);
        let is_true = |v: f64| v.to_bits() == crate::value::TAG_TRUE;
        let same_text = |v: f64, s: &str| crate::string::js_string_equals_value(v, text(s)) != 0;
        // (key, method name | "get size" for the accessor | tag for @@toStringTag)
        let map: &[(&str, bool, &str)] = &[
            ("constructor", false, "Map"),
            ("size", false, "get size"),
            ("clear", false, "clear"),
            ("delete", false, "delete"),
            ("entries", false, "entries"),
            ("forEach", false, "forEach"),
            ("get", false, "get"),
            ("has", false, "has"),
            ("keys", false, "keys"),
            ("set", false, "set"),
            ("values", false, "values"),
            ("getOrInsert", false, "getOrInsert"),
            ("getOrInsertComputed", false, "getOrInsertComputed"),
            ("iterator", true, "entries"),
            ("toStringTag", true, "Map"),
        ];
        let set: &[(&str, bool, &str)] = &[
            ("constructor", false, "Set"),
            ("size", false, "get size"),
            ("union", false, "union"),
            ("intersection", false, "intersection"),
            ("difference", false, "difference"),
            ("symmetricDifference", false, "symmetricDifference"),
            ("isSubsetOf", false, "isSubsetOf"),
            ("isSupersetOf", false, "isSupersetOf"),
            ("isDisjointFrom", false, "isDisjointFrom"),
            ("add", false, "add"),
            ("clear", false, "clear"),
            ("delete", false, "delete"),
            ("entries", false, "entries"),
            ("forEach", false, "forEach"),
            ("has", false, "has"),
            ("keys", false, "values"),
            ("values", false, "values"),
            ("iterator", true, "values"),
            ("toStringTag", true, "Set"),
        ];
        for (family, rows) in [("Map", map), ("Set", set)] {
            let obj = born_prototype(family);
            let ov = crate::value::js_nanbox_pointer(obj as i64);
            let (keys, _) = crate::object::object_keys_and_live_slot_count(obj);
            assert_eq!(keys.count() as usize, rows.len(), "{family}: own keys");
            assert!(!node_of(obj).is_null(), "{family}: no node after the fill");
            for &(k, symbol, want) in rows {
                let key = if symbol { sym(k) } else { text(k) };
                let d = crate::object::js_object_get_own_property_descriptor(ov, key);
                assert!(!is_true(get(d, "enumerable")), "{family}.{k} enumerable");
                assert!(is_true(get(d, "configurable")), "{family}.{k} configurable");
                if k == "size" {
                    assert_eq!(
                        get(d, "set").to_bits(),
                        crate::value::TAG_UNDEFINED,
                        "{family}.size set"
                    );
                    assert!(
                        same_text(get(get(d, "get"), "name"), want),
                        "{family}.size getter name"
                    );
                } else if k == "toStringTag" {
                    assert!(
                        !is_true(get(d, "writable")),
                        "{family}[@@toStringTag] writable"
                    );
                    assert!(same_text(get(d, "value"), want), "{family}[@@toStringTag]");
                } else {
                    assert!(is_true(get(d, "writable")), "{family}.{k} writable");
                    assert!(
                        same_text(get(get(d, "value"), "name"), want),
                        "{family}.{k} name"
                    );
                }
            }
            let alias = if family == "Map" { "entries" } else { "values" };
            assert_eq!(
                crate::symbol::js_object_get_symbol_property(ov, sym("iterator")).to_bits(),
                get(ov, alias).to_bits(),
                "{family}[@@iterator] is {family}.prototype.{alias}"
            );
        }
        let sp = crate::value::js_nanbox_pointer(born_prototype("Set") as i64);
        assert_eq!(
            get(sp, "keys").to_bits(),
            get(sp, "values").to_bits(),
            "Set keys === values"
        );
    });
}

/// D7 for the families filled after Map/Set (CHAINIMG): each filled
/// prototype checked against its spec descriptors. A row is (key, symbol?,
/// kind, want): `m` builtin method / `w` WebIDL method (enumerable), its
/// function named `want`; `g` / `G` getter-only accessor (`G` enumerable),
/// its getter named `want`; `t` read-only `@@toStringTag` / `d` writable data,
/// the string `want`.
#[test]
fn filled_family_prototypes_have_their_spec_descriptors() {
    let _lock = crate::gc::global_side_table_test_lock();
    on_a_fresh_thread(|| unsafe {
        let _scope = crate::gc::RuntimeHandleScope::new();
        let _no_move = crate::gc::GcSuppressScope::new();
        let _ = crate::object::js_get_global_this();
        let text = |s: &str| {
            let p = crate::string::js_string_from_bytes(s.as_ptr(), s.len() as u32);
            f64::from_bits(crate::js_nanbox_string(p as i64).to_bits())
        };
        let sym = |s: &str| {
            let p = crate::symbol::well_known_symbol(s);
            f64::from_bits(crate::value::JSValue::pointer(p as *const u8).bits())
        };
        let get =
            |o: f64, k: &str| crate::value::js_get_property(o, k.as_ptr() as i64, k.len() as i64);
        let is_true = |v: f64| v.to_bits() == crate::value::TAG_TRUE;
        let same_text = |v: f64, s: &str| crate::string::js_string_equals_value(v, text(s)) != 0;
        for (family, rows) in family_fill_rows() {
            let obj = born_prototype(family);
            assert!(!obj.is_null(), "{family}: not born");
            let ov = crate::value::js_nanbox_pointer(obj as i64);
            let (keys, _) = crate::object::object_keys_and_live_slot_count(obj);
            assert_eq!(keys.count() as usize, rows.len(), "{family}: own keys");
            assert!(!node_of(obj).is_null(), "{family}: no node after the fill");
            for &(k, symbol, kind, want) in rows {
                let key = if symbol { sym(k) } else { text(k) };
                let d = crate::object::js_object_get_own_property_descriptor(ov, key);
                let enumerable = matches!(kind, b'w' | b'G');
                assert_eq!(
                    is_true(get(d, "enumerable")),
                    enumerable,
                    "{family}.{k} enumerable"
                );
                assert!(is_true(get(d, "configurable")), "{family}.{k} configurable");
                match kind {
                    b'g' | b'G' => {
                        assert_eq!(
                            get(d, "set").to_bits(),
                            crate::value::TAG_UNDEFINED,
                            "{family}.{k} set"
                        );
                        assert!(
                            same_text(get(get(d, "get"), "name"), want),
                            "{family}.{k} getter name"
                        );
                    }
                    b't' | b'd' => {
                        assert_eq!(
                            is_true(get(d, "writable")),
                            kind == b'd',
                            "{family}.{k} writable"
                        );
                        assert!(same_text(get(d, "value"), want), "{family}.{k} value");
                    }
                    _ => {
                        assert!(is_true(get(d, "writable")), "{family}.{k} writable");
                        assert!(
                            same_text(get(get(d, "value"), "name"), want),
                            "{family}.{k} name"
                        );
                    }
                }
            }
        }
    });
}

type FillRow = (&'static str, bool, u8, &'static str);

/// The rows of [`filled_family_prototypes_have_their_spec_descriptors`], in
/// each layout's key order.
fn family_fill_rows() -> Vec<(&'static str, &'static [FillRow])> {
    vec![
        (
            "RegExp",
            &[
                ("constructor", false, b'm', "RegExp"),
                ("flags", false, b'g', "get flags"),
                ("source", false, b'g', "get source"),
                ("global", false, b'g', "get global"),
                ("ignoreCase", false, b'g', "get ignoreCase"),
                ("multiline", false, b'g', "get multiline"),
                ("dotAll", false, b'g', "get dotAll"),
                ("sticky", false, b'g', "get sticky"),
                ("unicode", false, b'g', "get unicode"),
                ("unicodeSets", false, b'g', "get unicodeSets"),
                ("hasIndices", false, b'g', "get hasIndices"),
                ("exec", false, b'm', "exec"),
                ("test", false, b'm', "test"),
                ("compile", false, b'm', "compile"),
                ("toString", false, b'm', "toString"),
                ("match", true, b'm', "[Symbol.match]"),
                ("search", true, b'm', "[Symbol.search]"),
                ("matchAll", true, b'm', "[Symbol.matchAll]"),
                ("split", true, b'm', "[Symbol.split]"),
                ("replace", true, b'm', "[Symbol.replace]"),
            ],
        ),
        (
            "TextDecoder",
            &[
                ("constructor", false, b'm', "TextDecoder"),
                ("decode", false, b'w', "decode"),
                ("encoding", false, b'G', "get encoding"),
                ("fatal", false, b'G', "get fatal"),
                ("ignoreBOM", false, b'G', "get ignoreBOM"),
                ("toStringTag", true, b't', "TextDecoder"),
            ],
        ),
        (
            "EventTarget",
            &[
                ("constructor", false, b'm', "EventTarget"),
                ("addEventListener", false, b'w', "addEventListener"),
                ("removeEventListener", false, b'w', "removeEventListener"),
                ("dispatchEvent", false, b'w', "dispatchEvent"),
                ("toStringTag", true, b't', "EventTarget"),
            ],
        ),
        (
            "Error",
            &[
                ("constructor", false, b'm', "Error"),
                ("toString", false, b'm', "toString"),
                ("name", false, b'd', "Error"),
                ("message", false, b'd', ""),
            ],
        ),
        // FAMILY_ROWS
    ]
}
