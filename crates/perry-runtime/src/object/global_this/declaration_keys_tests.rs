//! The guard that keeps wpfacts' realm model and the runtime in step: the
//! own string keys of each live builtin prototype equal the keys the realm
//! declaration (`realm-v1.json`, the table wpfacts reads) gives it. A member
//! the runtime installs but the declaration omits makes a declared-chain walk
//! claim a lookup resolves further up than it does (`Error.prototype.valueOf`
//! was an own copy at run time and absent from the declaration).
use super::*;

fn own_string_keys(proto: f64) -> std::collections::BTreeSet<String> {
    let names = crate::object::js_object_get_own_property_names(proto);
    let names = crate::value::js_nanbox_get_pointer(names) as *const crate::array::ArrayHeader;
    (0..crate::array::js_array_length(names))
        .map(|i| {
            let s = crate::builtins::js_string_coerce(crate::array::js_array_get_f64(names, i));
            unsafe {
                let bytes = std::slice::from_raw_parts(
                    crate::string::string_data(s),
                    (*s).byte_len as usize,
                );
                String::from_utf8_lossy(bytes).into_owned()
            }
        })
        .collect()
}

#[test]
fn live_builtin_prototype_own_keys_equal_the_realm_declaration() {
    let _gc = crate::gc::GcSuppressScope::new();
    let realm: serde_json::Value =
        serde_json::from_str(include_str!(concat!(env!("OUT_DIR"), "/realm-v1.json")))
            .expect("realm-v1.json");
    let mut checked = 0usize;
    let mut mismatches = Vec::new();
    for decl in realm["declarations"].as_array().expect("declarations") {
        let name = decl["name"].as_str().expect("name");
        let Some(ctor) = name.strip_suffix(".prototype") else {
            continue;
        };
        if decl["kind"] != "prototype" || ctor.contains(['%', '.']) {
            continue;
        }
        // External families' members are their provider's (the stdlib's
        // streams install, not linked here): perry-stdlib's
        // `stream_prototypes_hold_the_declared_keys` checks them.
        if crate::object::BuiltinConstructorIdentity::for_name(ctor)
            .is_some_and(|identity| identity.declaration().external)
        {
            continue;
        }
        // `Headers.prototype`'s members are perry-stdlib's (installed through
        // the registered hook when the prototype is born, 7786ead768): without
        // a provider linked the runtime's own prototype holds the constructor
        // and tag only. perry-stdlib's `headers_prototype_holds_the_declared_keys`
        // checks the members.
        if ctor == "Headers" && !crate::object::global_fetch::headers_prototype_provider_linked() {
            continue;
        }
        let proto = builtin_prototype_value(ctor);
        if proto.to_bits() == crate::value::TAG_UNDEFINED {
            continue;
        }
        let declared: std::collections::BTreeSet<String> = decl["own_key_order"]
            .as_array()
            .expect("own_key_order")
            .iter()
            .map(|k| k.as_str().expect("key").to_string())
            .collect();
        let live = own_string_keys(proto);
        checked += 1;
        if live != declared {
            mismatches.push(format!(
                "{name}: runtime-only {:?}, declared-only {:?}",
                live.difference(&declared).collect::<Vec<_>>(),
                declared.difference(&live).collect::<Vec<_>>()
            ));
        }
    }
    assert!(checked >= 60, "only {checked} builtin prototypes resolved");
    assert!(
        mismatches.is_empty(),
        "{} of {checked} builtin prototypes differ from the realm declaration:\n{}",
        mismatches.len(),
        mismatches.join("\n")
    );
}

fn js_key(key: &str) -> f64 {
    let s = crate::string::js_string_from_bytes(key.as_ptr(), key.len() as u32);
    crate::value::js_nanbox_string(s as i64)
}

fn field(obj: f64, key: &str) -> f64 {
    let s = crate::string::js_string_from_bytes(key.as_ptr(), key.len() as u32);
    crate::object::js_object_get_field_by_name_f64(
        crate::value::js_nanbox_get_pointer(obj) as *const crate::object::ObjectHeader,
        s,
    )
}

/// Own string keys of a live function, and whether `getOwnPropertyDescriptor`
/// finds its `prototype`: the two must agree, and equal the declaration.
fn function_keys(f: f64) -> (std::collections::BTreeSet<String>, bool) {
    let keys = own_string_keys(f);
    let desc = crate::object::js_object_get_own_property_descriptor(f, js_key("prototype"));
    (keys, desc.to_bits() != crate::value::TAG_UNDEFINED)
}

/// A built-in getter or setter is not a constructor (ECMA-262 10.3): every
/// install path births it without an own `prototype`, as the realm declares
/// (Map/Set `size`, the ArrayBuffer, TypedArray, DataView and RegExp
/// accessors, Intl.Locale's). The Proxy constructor has no `prototype`
/// (ECMA-262 28.2).
#[test]
fn live_builtin_accessor_functions_and_proxy_own_keys_equal_the_realm_declaration() {
    let _gc = crate::gc::GcSuppressScope::new();
    let realm: serde_json::Value =
        serde_json::from_str(include_str!(concat!(env!("OUT_DIR"), "/realm-v1.json")))
            .expect("realm-v1.json");
    let mut checked = Vec::new();
    let mut mismatches = Vec::new();
    let mut proxy = None;
    for decl in realm["declarations"].as_array().expect("declarations") {
        let name = decl["name"].as_str().expect("name");
        // Only functions carry `own_key_order` (exotic, namespace, constant,
        // alias and birth-site declarations have none).
        let declared = || -> std::collections::BTreeSet<String> {
            decl["own_key_order"]
                .as_array()
                .expect("own_key_order")
                .iter()
                .map(|k| k.as_str().expect("key").to_string())
                .collect()
        };
        if name == "Proxy" {
            proxy = Some(declared());
            continue;
        }
        let (accessor, slot) = match decl["kind"].as_str() {
            Some("getter") => (name.strip_suffix(".<get>"), "get"),
            Some("setter") => (name.strip_suffix(".<set>"), "set"),
            _ => continue,
        };
        let declared = declared();
        let Some((ctor, key)) = accessor.and_then(|a| a.split_once(".prototype.")) else {
            continue;
        };
        if ctor.contains(['%', '.', ':', '[']) || key.contains(['.', '[', '"']) {
            continue;
        }
        let proto = builtin_prototype_value(ctor);
        if proto.to_bits() == crate::value::TAG_UNDEFINED {
            continue;
        }
        let desc = crate::object::js_object_get_own_property_descriptor(proto, js_key(key));
        if desc.to_bits() == crate::value::TAG_UNDEFINED {
            continue;
        }
        let f = field(desc, slot);
        if !crate::value::JSValue::from_bits(f.to_bits()).is_pointer() {
            continue;
        }
        let (live, described) = function_keys(f);
        if live != declared || described != live.contains("prototype") {
            mismatches.push(format!(
                "{name}: live {live:?} (descriptor finds prototype: {described}), declared {declared:?}"
            ));
        }
        checked.push(name.to_string());
    }
    for must in [
        "Map.prototype.size.<get>",
        "Set.prototype.size.<get>",
        "ArrayBuffer.prototype.byteLength.<get>",
        "DataView.prototype.buffer.<get>",
        "RegExp.prototype.flags.<get>",
    ] {
        assert!(checked.iter().any(|c| c == must), "{must} was not reached");
    }
    let declared = proxy.expect("the realm declares Proxy");
    assert!(
        !declared.contains("prototype"),
        "Proxy declares an own prototype"
    );
    let ctor = field(crate::object::js_get_global_this(), "Proxy");
    let (live, described) = function_keys(ctor);
    if live != declared || described {
        mismatches.push(format!(
            "Proxy: live {live:?} (descriptor: {described}), declared {declared:?}"
        ));
    }
    assert!(
        mismatches.is_empty(),
        "{} built-in functions differ from the realm declaration:\n{}",
        mismatches.len(),
        mismatches.join("\n")
    );
}

/// Own symbol keys of a live object, spelled as the realm spells them
/// (`@@species` for `Symbol.species`, `@@<description>` for another).
fn own_symbol_keys(obj: f64) -> std::collections::BTreeSet<String> {
    let syms = unsafe { crate::symbol::js_object_get_own_property_symbols(obj) };
    let syms = syms as *const crate::array::ArrayHeader;
    if syms.is_null() {
        return Default::default();
    }
    (0..crate::array::js_array_length(syms))
        .map(|i| {
            let d = unsafe {
                crate::symbol::js_symbol_description(crate::array::js_array_get_f64(syms, i))
            };
            if d.to_bits() == crate::value::TAG_UNDEFINED {
                return "@@".to_string();
            }
            let s = crate::builtins::js_string_coerce(d);
            let d = unsafe {
                String::from_utf8_lossy(std::slice::from_raw_parts(
                    crate::string::string_data(s),
                    (*s).byte_len as usize,
                ))
                .into_owned()
            };
            format!("@@{}", d.strip_prefix("Symbol.").unwrap_or(&d))
        })
        .collect()
}

/// The live object a namespace or constructor declaration describes: a
/// global by its own name, a node submodule's namespace (`node:trace_events`)
/// or its `default` object; `None`: the test cannot reach it from here.
fn live_declared_object(name: &str) -> Option<f64> {
    let global = crate::object::js_get_global_this();
    let v = if !name.contains(['.', '%', ':', '/', '@']) {
        field(global, name)
    } else {
        let bare = name.strip_prefix("node:")?;
        let (module, default) = match bare.strip_suffix(".default") {
            Some(m) => (m, true),
            None => (bare, false),
        };
        if module.contains('.') {
            return None;
        }
        let key = crate::process::builtin_submodule_key(module)?;
        let ns = unsafe {
            crate::node_submodules::js_node_submodule_namespace(key.as_ptr(), key.len() as u32)
        };
        if default {
            field(ns, "default")
        } else {
            ns
        }
    };
    crate::value::JSValue::from_bits(v.to_bits())
        .is_pointer()
        .then_some(v)
}

/// R-UNSTATED (UNMODEL3): wpfacts answers a key a realm declaration lacks
/// with `undefined`, so a declaration must state every own key of its live
/// object: each global constructor and namespace (`Object`, `Math`) and each
/// node submodule namespace and its `default` object. Their own string and
/// symbol keys equal the declaration's, and a property declared to hold
/// `undefined` holds it, one declared to hold a reference holds an object.
#[test]
fn live_namespaces_and_constructors_equal_the_realm_declaration() {
    let _gc = crate::gc::GcSuppressScope::new();
    let realm: serde_json::Value =
        serde_json::from_str(include_str!(concat!(env!("OUT_DIR"), "/realm-v1.json")))
            .expect("realm-v1.json");
    let mut checked = Vec::new();
    let mut mismatches = Vec::new();
    let strs = |v: &serde_json::Value| -> std::collections::BTreeSet<String> {
        v.as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|k| k.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default()
    };
    for decl in realm["declarations"].as_array().expect("declarations") {
        let name = decl["name"].as_str().expect("name");
        if !matches!(decl["kind"].as_str(), Some("namespace" | "constructor")) {
            continue;
        }
        // External families are their provider's (perry-stdlib checks them).
        if crate::object::BuiltinConstructorIdentity::for_name(name)
            .is_some_and(|identity| identity.declaration().external)
        {
            continue;
        }
        let Some(obj) = live_declared_object(name) else {
            continue;
        };
        let props = decl["properties"].as_array().cloned().unwrap_or_default();
        let mut declared = strs(&decl["own_key_order"]);
        // A registered symbol (`Symbol.for(k)`) is declared `@for:k`; the
        // live key is read back by its description, `@@k`.
        let sym_key = |key: String| match key.strip_prefix("@for:") {
            Some(k) => format!("@@{k}"),
            None => key,
        };
        let mut declared_syms: std::collections::BTreeSet<String> = strs(&decl["own_symbol_order"])
            .into_iter()
            .map(sym_key)
            .collect();
        for p in &props {
            let key = p["key"].as_str().unwrap_or_default().to_string();
            if p["symbol"].as_bool() == Some(true) {
                declared_syms.insert(sym_key(key));
            } else {
                declared.insert(key);
            }
        }
        // A node submodule's ESM namespace (`import * as ns`, `await
        // import()`) is built by codegen through `js_create_namespace_layout`
        // from this declaration and carries the derived `@@toStringTag`
        // "Module". The live object read here is the submodule's backing
        // object, the one `require()` returns: like Node's CommonJS module
        // object it has no tag (node: `require("node:fs/promises")
        // [Symbol.toStringTag]` is undefined, `ns[Symbol.toStringTag]` is
        // "Module"; perry prints the same for both).
        if decl["module"].is_string() {
            declared_syms.remove("@@toStringTag");
        }
        let live = own_string_keys(obj);
        let live_syms = own_symbol_keys(obj);
        // A runtime value declared `any` (`process.permission =
        // runtime(process.permission, any)`) is maybe-present: its provider
        // installs it only in some runs (Node: under `--permission`), and
        // wpfacts reads it as unknown, never as absent or as one value.
        for p in &props {
            let key = p["key"].as_str().unwrap_or_default();
            if p["type"].as_str() == Some("any")
                && p["value"]["kind"].as_str() == Some("dynamic")
                && !live.contains(key)
            {
                declared.remove(key);
            }
        }
        if live != declared || live_syms != declared_syms {
            mismatches.push(format!(
                "{name}: runtime-only {:?}, declared-only {:?}",
                live.difference(&declared)
                    .chain(live_syms.difference(&declared_syms))
                    .collect::<Vec<_>>(),
                declared
                    .difference(&live)
                    .chain(declared_syms.difference(&live_syms))
                    .collect::<Vec<_>>()
            ));
        }
        for p in &props {
            if p["symbol"].as_bool() == Some(true) || !p["get"].is_null() || !p["set"].is_null() {
                continue;
            }
            let key = p["key"].as_str().unwrap_or_default();
            if !live.contains(key) {
                continue;
            }
            let desc = crate::object::js_object_get_own_property_descriptor(obj, js_key(key));
            if desc.to_bits() == crate::value::TAG_UNDEFINED
                || field(desc, "get").to_bits() != crate::value::TAG_UNDEFINED
            {
                continue;
            }
            let v = field(desc, "value");
            let undef = v.to_bits() == crate::value::TAG_UNDEFINED;
            let ok = match p["value"]["kind"].as_str() {
                Some("undefined") => undef,
                Some("reference") => crate::value::JSValue::from_bits(v.to_bits()).is_pointer(),
                _ => true,
            };
            if !ok {
                mismatches.push(format!(
                    "{name}.{key}: declared {}, live value bits {:#x}",
                    p["value"]["kind"],
                    v.to_bits()
                ));
            }
        }
        checked.push(name.to_string());
    }
    for must in ["Object", "Math", "node:trace_events", "node:test/reporters"] {
        assert!(checked.iter().any(|c| c == must), "{must} was not reached");
    }
    assert!(
        mismatches.is_empty(),
        "{} of {} namespaces and constructors differ from the realm declaration:\n{}",
        mismatches.len(),
        checked.len(),
        mismatches.join("\n")
    );
}

#[test]
fn live_iterator_realm_declarations_match_runtime() {
    let _gc = crate::gc::GcSuppressScope::new();
    let realm: serde_json::Value =
        serde_json::from_str(include_str!(concat!(env!("OUT_DIR"), "/realm-v1.json")))
            .expect("realm-v1.json");
    let decls: std::collections::BTreeMap<&str, &serde_json::Value> = realm["declarations"]
        .as_array()
        .expect("declarations")
        .iter()
        .map(|d| (d["name"].as_str().expect("name"), d))
        .collect();

    let own_keys_of = |decl: &serde_json::Value| -> std::collections::BTreeSet<String> {
        decl["own_key_order"]
            .as_array()
            .expect("own_key_order")
            .iter()
            .map(|k| k.as_str().expect("key").to_string())
            .collect()
    };

    // Materialize the global Iterator constructor and the iterator prototype tower.
    let iter_ctor = field(crate::object::js_get_global_this(), "Iterator");
    assert!(
        crate::value::JSValue::from_bits(iter_ctor.to_bits()).is_pointer(),
        "globalThis.Iterator must be materialized"
    );
    crate::object::iterator_prototypes::ensure_iterator_prototypes();
    let iter_proto = crate::value::js_nanbox_pointer(
        crate::object::iterator_prototypes::ITERATOR_PROTOTYPE_PTR
            .load(std::sync::atomic::Ordering::Acquire),
    );
    let helper_proto = crate::value::js_nanbox_pointer(
        crate::object::iterator_prototypes::ITERATOR_HELPER_PROTOTYPE_PTR
            .load(std::sync::atomic::Ordering::Acquire),
    );
    let wrap_proto = crate::value::js_nanbox_pointer(
        crate::object::iterator_prototypes::WRAP_FOR_VALID_ITERATOR_PROTOTYPE_PTR
            .load(std::sync::atomic::Ordering::Acquire),
    );

    // 1. %Global% exposes Iterator; Iterator constructor declares prototype -> %IteratorPrototype%
    //    and static methods from and concat.
    let global_decl = decls.get("%Global%").expect("%Global% declared");
    assert!(
        global_decl["properties"]
            .as_array()
            .expect("global properties")
            .iter()
            .any(|p| p["key"] == "Iterator"
                && p["value"]["kind"] == "reference"
                && p["value"]["value"] == "Iterator"),
        "%Global% must declare Iterator = ref(Iterator)"
    );
    let iter_ctor_decl = decls
        .get("Iterator")
        .expect("Iterator constructor must be declared in realm-v1.json");
    assert_eq!(iter_ctor_decl["kind"], "constructor");
    assert_eq!(own_string_keys(iter_ctor), own_keys_of(iter_ctor_decl));
    assert!(
        iter_ctor_decl["properties"]
            .as_array()
            .expect("Iterator properties")
            .iter()
            .any(|p| p["key"] == "prototype"
                && p["value"]["kind"] == "reference"
                && p["value"]["value"] == "%IteratorPrototype%"),
        "Iterator.prototype must reference %IteratorPrototype%"
    );
    for method in ["Iterator.from", "Iterator.concat"] {
        assert_eq!(
            decls.get(method).and_then(|d| d["kind"].as_str()),
            Some("method"),
            "{method} must be declared as a method"
        );
    }

    // 2. %IteratorPrototype%: own string keys match live, and @@toStringTag is an accessor.
    let iter_proto_decl = decls
        .get("%IteratorPrototype%")
        .expect("%IteratorPrototype% declared");
    assert_eq!(own_string_keys(iter_proto), own_keys_of(iter_proto_decl));
    let tag_prop = iter_proto_decl["properties"]
        .as_array()
        .expect("%IteratorPrototype% properties")
        .iter()
        .find(|p| p["symbol"] == true && p["key"] == "@@toStringTag")
        .expect("%IteratorPrototype%[@@toStringTag] declared");
    assert_eq!(
        tag_prop["get"].as_str(),
        Some("%IteratorPrototype%[\"@@toStringTag\"].<get>"),
        "%IteratorPrototype%[@@toStringTag] must declare its getter"
    );
    assert_eq!(
        tag_prop["set"].as_str(),
        Some("%IteratorPrototype%[\"@@toStringTag\"].<set>"),
        "%IteratorPrototype%[@@toStringTag] must declare its setter"
    );
    assert_eq!(
        decls
            .get("%IteratorPrototype%[\"@@toStringTag\"].<get>")
            .and_then(|d| d["kind"].as_str()),
        Some("getter")
    );
    assert_eq!(
        decls
            .get("%IteratorPrototype%[\"@@toStringTag\"].<set>")
            .and_then(|d| d["kind"].as_str()),
        Some("setter")
    );

    // 3. %IteratorHelperPrototype%: extends %IteratorPrototype%, own string keys = {next, return}
    //    (no throw), and both methods are declared.
    let helper_decl = decls
        .get("%IteratorHelperPrototype%")
        .expect("%IteratorHelperPrototype% must be declared in realm-v1.json");
    assert_eq!(helper_decl["kind"], "prototype");
    assert_eq!(helper_decl["prototype"], "%IteratorPrototype%");
    assert_eq!(own_string_keys(helper_proto), own_keys_of(helper_decl));
    assert!(!own_keys_of(helper_decl).contains("throw"));
    for method in [
        "%IteratorHelperPrototype%.next",
        "%IteratorHelperPrototype%.return",
    ] {
        assert_eq!(
            decls.get(method).and_then(|d| d["kind"].as_str()),
            Some("method"),
            "{method} must be declared as a method"
        );
    }

    // 4. %WrapForValidIteratorPrototype%: extends %IteratorPrototype%, own string keys = {next, return},
    //    and both methods are declared.
    let wrap_decl = decls
        .get("%WrapForValidIteratorPrototype%")
        .expect("%WrapForValidIteratorPrototype% must be declared in realm-v1.json");
    assert_eq!(wrap_decl["kind"], "prototype");
    assert_eq!(wrap_decl["prototype"], "%IteratorPrototype%");
    assert_eq!(own_string_keys(wrap_proto), own_keys_of(wrap_decl));
    for method in [
        "%WrapForValidIteratorPrototype%.next",
        "%WrapForValidIteratorPrototype%.return",
    ] {
        assert_eq!(
            decls.get(method).and_then(|d| d["kind"].as_str()),
            Some("method"),
            "{method} must be declared as a method"
        );
    }
}
