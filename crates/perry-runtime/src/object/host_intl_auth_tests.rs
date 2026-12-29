//! Intl functions authenticate for a native host by exact info identity;
//! a program closure, a copied Intl info and a non-Intl builtin do not.
use super::{host_object, on_big_stack};
use crate::closure::{ClosureHeader, JsFunctionInfo, JsThis};
use crate::object::perry_host_function_is_native_intrinsic_v1 as admitted;
use crate::value::POINTER_MASK;

fn text(value: &str) -> f64 {
    crate::value::js_nanbox_string(crate::string::js_string_from_str(value) as i64)
}

fn get(object: f64, name: &str) -> f64 {
    unsafe { crate::value::js_get_property(object, name.as_ptr() as i64, name.len() as i64) }
}

fn is_closure(value: f64) -> bool {
    let bits = value.to_bits();
    bits >> 48 == 0x7ffd && crate::closure::is_closure_ptr((bits & POINTER_MASK) as usize)
}

/// The functions `object` owns under string keys: data values and getters.
fn own_functions(object: f64) -> Vec<(String, f64)> {
    let names = crate::object::js_object_get_own_property_names(object);
    let names = (names.to_bits() & POINTER_MASK) as *const crate::ArrayHeader;
    let mut found = Vec::new();
    for i in 0..crate::array::js_array_length(names) {
        let key = crate::array::js_array_get_f64(names, i);
        let name = crate::string::with_string_value_bytes(key, |bytes| {
            String::from_utf8_lossy(bytes).into_owned()
        })
        .unwrap();
        let descriptor = crate::object::js_object_get_own_property_descriptor(object, key);
        for part in ["value", "get"] {
            let value = get(descriptor, part);
            if is_closure(value) {
                found.push((format!("{name}.{part}"), value));
            }
        }
    }
    found
}

fn construct(constructor: f64, args: &[f64]) -> f64 {
    crate::exception::catch_js_throw(|| unsafe {
        crate::object::js_new_function_construct(constructor, args.as_ptr(), args.len())
    })
    .expect("Intl construction threw")
}

fn assert_admitted(path: &str, functions: &[(String, f64)]) -> usize {
    for (name, value) in functions {
        assert!(admitted(value.to_bits()), "{path}.{name} not authenticated");
    }
    functions.len()
}

#[test]
fn every_intl_constructor_method_getter_and_instance_method_authenticates() {
    on_big_stack(|| unsafe {
        host_object();
        let object_proto =
            crate::value::js_nanbox_pointer(crate::object::js_object_alloc(0, 0) as i64);
        let made =
            crate::object::global_this::host_intl_intrinsics::perry_host_intl_namespace_new_v1(
                object_proto.to_bits(),
            );
        assert_eq!(made.status, 0);
        let intl = f64::from_bits(made.bits);
        let namespace = own_functions(intl);
        assert_admitted("Intl", &namespace);
        for name in ["getCanonicalLocales.value", "supportedValuesOf.value"] {
            assert!(
                namespace.iter().any(|(n, _)| n == name),
                "Intl.{name} missing"
            );
        }
        let region = crate::value::js_nanbox_pointer(crate::object::js_object_alloc(0, 4) as i64);
        crate::object::js_object_set_field_by_name(
            (region.to_bits() & POINTER_MASK) as *mut _,
            crate::string::js_string_from_str("type"),
            text("region"),
        );
        let families: [(&str, Vec<f64>); 10] = [
            ("Collator", vec![]),
            ("DateTimeFormat", vec![]),
            ("DisplayNames", vec![text("en"), region]),
            ("DurationFormat", vec![]),
            ("ListFormat", vec![]),
            ("Locale", vec![text("en-US")]),
            ("NumberFormat", vec![]),
            ("PluralRules", vec![]),
            ("RelativeTimeFormat", vec![]),
            ("Segmenter", vec![]),
        ];
        let mut total = namespace.len();
        for (name, args) in families {
            let constructor = get(intl, name);
            assert!(is_closure(constructor), "Intl.{name}");
            assert!(
                admitted(constructor.to_bits()),
                "Intl.{name} not authenticated"
            );
            let statics = own_functions(constructor);
            assert!(
                statics.iter().any(|(n, _)| n == "supportedLocalesOf.value") || name == "Locale"
            );
            total += assert_admitted(name, &statics);
            let prototype = own_functions(get(constructor, "prototype"));
            assert!(prototype.len() > 1, "Intl.{name}.prototype has no methods");
            total += assert_admitted(&format!("{name}.prototype"), &prototype);
            let instance = construct(constructor, &args);
            total += assert_admitted(&format!("new {name}"), &own_functions(instance));
            // A Segments object's `containing` / @@iterator: the list test
            // (the test heap gives an array no shape-shared backing).
            for getter in ["format", "compare"] {
                let bound = get(instance, getter);
                if is_closure(bound) {
                    assert!(
                        admitted(bound.to_bits()),
                        "new {name}.{getter} not authenticated"
                    );
                    total += 1;
                }
            }
        }
        assert!(total > 80, "walked {total} Intl functions");
    });
}

extern "C" fn program_body(_: *const ClosureHeader, _: JsThis) -> f64 {
    0.0
}
static PROGRAM: JsFunctionInfo =
    JsFunctionInfo::of(program_body as perry_abi::JsBody0<ClosureHeader>);

#[test]
fn listed_infos_authenticate_and_copies_program_and_other_builtins_do_not() {
    on_big_stack(|| unsafe {
        host_object();
        let closure = |info: *const JsFunctionInfo| {
            let raw = crate::closure::js_closure_alloc(info, 0);
            assert!(!raw.is_null());
            crate::value::js_nanbox_pointer(raw as i64).to_bits()
        };
        let infos = crate::intl::host_auth::infos();
        let distinct: std::collections::HashSet<_> = infos.iter().map(|i| *i as usize).collect();
        assert_eq!(
            distinct.len(),
            infos.len(),
            "every Intl function has its own info"
        );
        for info in infos {
            assert!(
                admitted(closure(info)),
                "listed Intl info not authenticated"
            );
            // The same body under another info is not a declaration.
            let copy: &'static JsFunctionInfo = Box::leak(Box::new(JsFunctionInfo::from_code(
                (*info).code,
                (*info).params,
            )));
            assert!(!admitted(closure(copy)), "a copied Intl info authenticated");
        }
        assert!(
            !admitted(closure(&PROGRAM)),
            "a program closure authenticated"
        );
        let other = crate::fn_info!(import crate::node_submodules::timers::timers_ns_set_timeout, 3;with_name("setTimeout"), with_rest(2));
        assert!(!crate::intl::host_auth::is_method_info(&*other));
        assert!(
            !admitted(closure(other)),
            "a non-Intl builtin authenticated"
        );
    });
}
