//! The guard that keeps wpfacts' realm model and the runtime in step: the
//! own string keys of each live builtin prototype equal the keys the realm
//! declaration (`realm-v1.json`, the table wpfacts reads) gives it, the own
//! string keys of the prototype of each class a node module exports are
//! among its declared keys, and each key is of the declared kind (data or
//! accessor). A member
//! the runtime installs but the declaration omits makes a declared-chain walk
//! claim a lookup resolves further up than it does (`Error.prototype.valueOf`
//! was an own copy at run time and absent from the declaration).
use super::*;

use crate::declaration_guard::*;

/// The guard that keeps the realm declarations and the runtime in step, for
/// every prototype the realm declares and this process can reach by name:
/// the builtin prototypes and the prototypes of the classes the node
/// modules export. The own string keys equal the declaration's (of a node
/// module class: are among the declaration's, its members being installed
/// by a provider this process may not link), and each
/// key is of the declared kind: a data property where the declaration
/// gives a value, an accessor with exactly the declared getter and setter
/// where it gives `accessor(..)`. wpfacts reads a descriptor's `get`, `set`
/// and `value` from the declaration (`loads::descriptor_prototype`), so a
/// getter the runtime installs under a key declared data, or under a key
/// the declaration omits, is a false fact about that descriptor.
/// What is compared: the own string key sets, and per key the kind, the
/// identity of each getter and setter function (the realm path the
/// declaration names, by its function info) and the attribute bits
/// (enumerable, configurable, and writable of a data property). The global
/// object's own string keys are compared the same way in
/// `live_namespaces_and_constructors_equal_the_realm_declaration`.
/// The well-known symbols among the own keys are compared as a set, as the
/// string keys are.
/// NOT covered: other symbols, the kind, identity and attributes of a
/// symbol-keyed property, and holders that are not prototypes other than the global
/// object (a constructor's or namespace's own properties: their key sets
/// are compared there, their accessor identities and attribute bits are
/// not). The identity of a getter or setter a provider crate defines is not
/// compared either: its function info is not linked into this test.
#[test]
fn live_prototype_own_keys_and_kinds_equal_the_realm_declaration() {
    let _gc = crate::gc::GcSuppressScope::new();
    let realm = realm();
    let constructors: std::collections::BTreeSet<&str> = realm["declarations"]
        .as_array()
        .expect("declarations")
        .iter()
        .filter(|d| d["kind"] == "constructor")
        .filter_map(|d| d["name"].as_str())
        .collect();
    let mut checked = Vec::new();
    let infos = declared_infos(&realm);
    let mut compared = Compared::default();
    let mut mismatches = Vec::new();
    for decl in realm["declarations"].as_array().expect("declarations") {
        let name = decl["name"].as_str().expect("name");
        let Some(ctor) = name.strip_suffix(".prototype") else {
            continue;
        };
        if decl["kind"] != "prototype" {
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
        // A node module class is reached through its constructor: only one
        // the realm declares as that module's constructor is asked for.
        if ctor.starts_with("node:") && !constructors.contains(ctor) {
            continue;
        }
        // A node module class's members may be its provider's to install
        // (the stdlib's, not linked into this process, as with the external
        // families above), so a declared key can be absent from the
        // prototype held here. Of such a class the runtime's side is what
        // is compared: every live own key is a declared one, of the
        // declared kind. The same holds for the prototypes whose operations
        // perry-stdlib installs through the runtime's hooks while those are
        // empty: perry-stdlib's `fetch_prototypes_equal_the_realm_declaration`
        // compares the whole of each, with the hooks filled.
        let live_side_only = ctor.starts_with("node:")
            || (PROVIDER_PROTOTYPES.contains(&name) && !providers_linked());
        if compare_prototype(
            name,
            decl,
            &infos,
            live_side_only,
            &mut compared,
            &mut mismatches,
        ) {
            checked.push(name.to_string());
        }
    }
    let host: Vec<&str> = checked
        .iter()
        .filter(|c| c.starts_with("node:"))
        .map(String::as_str)
        .collect();
    eprintln!(
        "declaration guard: {} prototypes, {} accessors, {} accessor function identities, {} attribute sets compared; node module class prototypes reached: {host:?}",
        checked.len(),
        compared.accessors,
        compared.identities,
        compared.attributes
    );
    assert!(
        mismatches.is_empty(),
        "{} mismatches over {} prototypes ({} of node module classes) against the realm declaration:\n{}",
        mismatches.len(),
        checked.len(),
        host.len(),
        mismatches.join("\n")
    );
    assert!(
        checked.len() - host.len() >= 60,
        "only {} builtin prototypes resolved",
        checked.len() - host.len()
    );
    assert!(
        compared.accessors >= 100 && compared.identities >= 100,
        "only {} declared accessors and {} accessor function identities were compared",
        compared.accessors,
        compared.identities
    );
    for must in [
        "Map.prototype",
        "BroadcastChannel.prototype",
        "node:worker_threads.Worker.prototype",
    ] {
        assert!(checked.iter().any(|c| c == must), "{must} was not reached");
    }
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

/// The live object a namespace or constructor declaration describes: the
/// global object (`%Global%`), a
/// global by its own name, a node submodule's namespace (`node:trace_events`)
/// or its `default` object; `None`: the test cannot reach it from here.
fn live_declared_object(name: &str) -> Option<f64> {
    let global = crate::object::js_get_global_this();
    let v = if name == "%Global%" {
        global
    } else if !name.contains(['.', '%', ':', '/', '@']) {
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
        if default { field(ns, "default") } else { ns }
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
/// The global object (`%Global%`) is one of them: a global the runtime
/// defines and the declaration omits reads `undefined` in the compiler
/// (`globalThis.Iterator` did). Each of its string keys is also compared
/// as a prototype's is (`compare_declared_property`): kind, accessor
/// function identity, attribute bits.
#[test]
fn live_namespaces_and_constructors_equal_the_realm_declaration() {
    let _gc = crate::gc::GcSuppressScope::new();
    let realm: serde_json::Value =
        serde_json::from_str(include_str!(concat!(env!("OUT_DIR"), "/realm-v1.json")))
            .expect("realm-v1.json");
    let infos = declared_infos(&realm);
    let mut global = Compared::default();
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
                Some("reference")
                    if name == "process" && crate::process::is_undefined_posix_identity(key) =>
                {
                    undef
                }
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
        if name == "%Global%" {
            for p in &props {
                if p["symbol"].as_bool() == Some(true)
                    || !live.contains(p["key"].as_str().unwrap_or_default())
                {
                    continue;
                }
                compare_declared_property(name, obj, p, &infos, &mut global, &mut mismatches);
            }
        }
        checked.push(name.to_string());
    }
    eprintln!(
        "declaration guard: {} namespaces and constructors; the global object: {} accessors, {} accessor function identities, {} attribute sets compared",
        checked.len(),
        global.accessors,
        global.identities,
        global.attributes
    );
    assert!(
        global.attributes >= 100,
        "only {} keys of the global object were compared",
        global.attributes
    );
    for must in [
        "%Global%",
        "Object",
        "Math",
        "node:trace_events",
        "node:test/reporters",
    ] {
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

/// The comparison above sees a well-known symbol the declaration of
/// `Worker.prototype` omits, and one it adds.
#[test]
fn a_symbol_key_on_one_side_only_is_a_mismatch() {
    let _gc = crate::gc::GcSuppressScope::new();
    let realm = realm();
    let infos = declared_infos(&realm);
    let name = "node:worker_threads.Worker.prototype";
    let decl = realm["declarations"]
        .as_array()
        .expect("declarations")
        .iter()
        .find(|d| d["name"] == name)
        .expect("declared");
    let mismatches = |decl: &serde_json::Value| {
        let mut found = Vec::new();
        let mut compared = Compared::default();
        assert!(compare_prototype(
            name,
            decl,
            &infos,
            false,
            &mut compared,
            &mut found
        ));
        found
    };
    assert_eq!(mismatches(decl), Vec::<String>::new());
    let mut fewer = decl.clone();
    fewer["properties"]
        .as_array_mut()
        .expect("properties")
        .retain(|p| p["key"] != "@@asyncDispose");
    assert_eq!(
        mismatches(&fewer),
        [format!(
            "{name}: symbol keys: runtime-only [\"@@asyncDispose\"], declared-only []"
        )]
    );
    let mut more = decl.clone();
    more["properties"]
        .as_array_mut()
        .expect("properties")
        .push(serde_json::json!({ "key": "@@iterator", "symbol": true }));
    assert_eq!(
        mismatches(&more),
        [format!(
            "{name}: symbol keys: runtime-only [], declared-only [\"@@iterator\"]"
        )]
    );
}

/// A native module object answers a read from its dispatch tables, not from
/// its key list alone: `process.emit` was a function no key list named, so
/// the comparison of own keys passed while the compiler read an undescribed
/// member. Every callable name of the tables a declared module object
/// answers is declared on it or on its declared chain. A declaration that
/// states no member (`__module__` alone, or no list) claims no absence, and
/// a compiled ESM namespace answers its own keys only (ECMA-262 10.4.6.8).
#[test]
fn every_callable_a_native_module_object_answers_is_declared() {
    let _gc = crate::gc::GcSuppressScope::new();
    let realm: serde_json::Value =
        serde_json::from_str(include_str!(concat!(env!("OUT_DIR"), "/realm-v1.json")))
            .expect("realm-v1.json");
    let decls: std::collections::BTreeMap<&str, &serde_json::Value> = realm["declarations"]
        .as_array()
        .expect("declarations")
        .iter()
        .filter_map(|d| Some((d["name"].as_str()?, d)))
        .collect();
    let declares = |start: &str, key: &str| {
        let mut at = decls.get(start).copied();
        while let Some(d) = at {
            let named = |list: &serde_json::Value, field: Option<&str>| {
                list.as_array().is_some_and(|l| {
                    l.iter()
                        .any(|k| field.map_or(k, |f| &k[f]).as_str() == Some(key))
                })
            };
            if named(&d["own_key_order"], None) || named(&d["properties"], Some("key")) {
                return true;
            }
            at = d["prototype"].as_str().and_then(|p| decls.get(p).copied());
        }
        false
    };
    let table = perry_dispatch::native_callable_exports::CALLABLE_EXPORT_TABLE;
    let names: std::collections::BTreeSet<&str> = table
        .iter()
        .flat_map(|(_, keys)| keys.iter().copied())
        .collect();
    let stated = |name: &str| {
        decls.get(name).is_some_and(|d| {
            d["kind"].as_str() == Some("namespace")
                && d["properties"].as_array().is_some_and(|p| {
                    !p.is_empty() && !matches!(&p[..], [one] if one["key"] == "__module__")
                })
        })
    };
    let global = crate::object::js_get_global_this();
    let mut checked = 0;
    let mut missing = Vec::new();
    for &(module, _) in table {
        let mut objects = Vec::new();
        if stated(module) {
            objects.push((module.to_string(), field(global, module), None));
        }
        let namespace = format!("node:{module}");
        if stated(&namespace) {
            // `process` alone names the process object, not its namespace.
            let native = if module == "process" {
                "process.namespace"
            } else {
                module
            };
            let obj =
                crate::object::js_create_native_module_namespace(native.as_ptr(), native.len());
            objects.push((namespace, obj, Some(own_string_keys(obj))));
        }
        // The exports object under the name the namespace's `default` gives it.
        let default = decls
            .get(format!("node:{module}").as_str())
            .and_then(|d| d["properties"].as_array())
            .and_then(|p| p.iter().find(|p| p["key"] == "default"))
            .and_then(|p| p["value"]["value"].as_str())
            .unwrap_or_default()
            .to_string();
        if stated(&default) {
            objects.push((default, crate::process::builtin_module_value(module), None));
        }
        for (name, obj, own) in objects {
            if !crate::value::JSValue::from_bits(obj.to_bits()).is_pointer() {
                continue;
            }
            checked += 1;
            for key in &names {
                if own.as_ref().is_some_and(|own| !own.contains(*key)) {
                    continue;
                }
                let v = crate::value::JSValue::from_bits(field(obj, key).to_bits());
                if v.is_pointer() && !declares(&name, key) {
                    missing.push(format!("{name}.{key}"));
                }
            }
        }
    }
    assert!(checked >= 40, "only {checked} module objects were read");
    assert!(
        missing.is_empty(),
        "{} members are answered but not declared: {missing:?}",
        missing.len()
    );
}

/// A module object that states only `__module__` but extends an interface
/// prototype (`node:crypto.webcrypto`, `node:crypto.subtle`) is described by
/// that prototype: wpfacts reads a key its declared chain lacks as absent
/// (`members::members_unstated`). So the live object answers no such key:
/// every member name of the realm and of the callable export table is read.
#[test]
fn an_instance_answers_no_member_its_declared_chain_lacks() {
    let _gc = crate::gc::GcSuppressScope::new();
    let realm: serde_json::Value =
        serde_json::from_str(include_str!(concat!(env!("OUT_DIR"), "/realm-v1.json")))
            .expect("realm-v1.json");
    let decls: std::collections::BTreeMap<&str, &serde_json::Value> = realm["declarations"]
        .as_array()
        .expect("declarations")
        .iter()
        .filter_map(|d| Some((d["name"].as_str()?, d)))
        .collect();
    let keys = |d: &serde_json::Value| -> Vec<String> {
        let props = d["properties"].as_array().into_iter().flatten();
        props
            .filter(|p| p["symbol"].as_bool() != Some(true))
            .filter_map(|p| p["key"].as_str().map(str::to_string))
            .collect()
    };
    let mut names: std::collections::BTreeSet<String> =
        decls.values().flat_map(|d| keys(d)).collect();
    names.extend(
        perry_dispatch::native_callable_exports::CALLABLE_EXPORT_TABLE
            .iter()
            .flat_map(|(_, k)| k.iter().map(|k| k.to_string())),
    );
    assert!(names.len() > 1000, "only {} names", names.len());
    let mut checked = Vec::new();
    for (&name, d) in &decls {
        let proto = d["prototype"].as_str().unwrap_or("Object.prototype");
        if keys(d) != ["__module__"] || proto == "Object.prototype" {
            continue;
        }
        let obj = match name {
            "node:crypto.webcrypto" => crate::object::webcrypto_namespace(),
            "node:crypto.subtle" => crate::object::subtle_crypto_namespace(),
            _ => panic!("{name}: no live object is compared with its declaration"),
        };
        let mut declared = std::collections::BTreeSet::new();
        let mut at = Some(d);
        while let Some(&d) = at {
            declared.extend(keys(d));
            at = d["prototype"].as_str().and_then(|p| decls.get(p));
        }
        let extra: Vec<&String> = names
            .iter()
            .filter(|k| !declared.contains(*k))
            .filter(|k| !crate::value::JSValue::from_bits(field(obj, k).to_bits()).is_undefined())
            .collect();
        assert!(extra.is_empty(), "{name} answers undeclared {extra:?}");
        let method = if name.ends_with("subtle") {
            "digest"
        } else {
            "randomUUID"
        };
        assert!(crate::value::JSValue::from_bits(field(obj, method).to_bits()).is_pointer());
        checked.push(name);
    }
    assert_eq!(checked, ["node:crypto.subtle", "node:crypto.webcrypto"]);
}

/// The exports object of `node:perf_hooks` has none of the members of
/// `performance`, which keeps them all.
#[test]
fn the_perf_hooks_exports_lack_the_members_of_performance() {
    let _gc = crate::gc::GcSuppressScope::new();
    let exports = crate::process::builtin_module_value("perf_hooks");
    let performance = field(exports, "performance");
    let undefined = |obj: f64, key: &str| {
        crate::value::JSValue::from_bits(field(obj, key).to_bits()).is_undefined()
    };
    for key in [
        "now",
        "mark",
        "measure",
        "toJSON",
        "timeOrigin",
        "nodeTiming",
    ] {
        assert!(undefined(exports, key), "exports.{key}");
        assert!(!undefined(performance, key), "performance.{key}");
    }
    assert!(!undefined(exports, "timerify"));
}

/// The keys only one side has: (live, not declared), (declared, not live).
fn key_difference(
    live: &std::collections::BTreeSet<String>,
    declared: &std::collections::BTreeSet<String>,
) -> (Vec<String>, Vec<String>) {
    (
        live.difference(declared).cloned().collect(),
        declared.difference(live).cloned().collect(),
    )
}

/// `node:ffi`, `node:punycode` and `node:sqlite` declare exports whose values
/// no declaration describes (`runtime(sqlite.backup, any)`). Their keys are
/// still exact, for the namespace and for the object `require` returns: a
/// missing key would read `undefined` in the compiler, an extra one would hide
/// an absence. A declared `any` is no "maybe present" here, as it is in
/// `live_namespaces_and_constructors_equal_the_realm_declaration`.
#[test]
fn modules_with_undescribed_exports_declare_exactly_their_live_keys() {
    let _gc = crate::gc::GcSuppressScope::new();
    let realm: serde_json::Value =
        serde_json::from_str(include_str!(concat!(env!("OUT_DIR"), "/realm-v1.json")))
            .expect("realm-v1.json");
    let object_prototype = field(
        field(crate::object::js_get_global_this(), "Object"),
        "prototype",
    );
    for module in ["ffi", "punycode", "sqlite"] {
        let exports = crate::process::builtin_module_value(module);
        assert_eq!(
            exports.to_bits(),
            crate::process::builtin_module_value(module).to_bits(),
            "{module}: require returns one object"
        );
        let namespace =
            crate::object::js_create_native_module_namespace(module.as_ptr(), module.len());
        for (name, obj) in [
            (format!("node:{module}"), namespace),
            (format!("node:{module}.default"), exports),
        ] {
            let decl = realm["declarations"]
                .as_array()
                .expect("declarations")
                .iter()
                .find(|d| d["name"].as_str() == Some(&name))
                .unwrap_or_else(|| panic!("{name} is not declared"));
            let props = decl["properties"].as_array().expect("properties");
            let declared: std::collections::BTreeSet<String> = props
                .iter()
                .filter(|p| p["symbol"].as_bool() != Some(true))
                .map(|p| p["key"].as_str().expect("key").to_string())
                .collect();
            let order: std::collections::BTreeSet<String> = decl["own_key_order"]
                .as_array()
                .expect("own_key_order")
                .iter()
                .map(|k| k.as_str().expect("key").to_string())
                .collect();
            assert_eq!(declared, order, "{name}");
            let live = own_string_keys(obj);
            let (missing, extra) = key_difference(&live, &declared);
            assert!(
                missing.is_empty() && extra.is_empty(),
                "{name}: live but not declared {missing:?}, declared but not live {extra:?}"
            );
            assert!(own_symbol_keys(obj).is_empty(), "{name}: symbol keys");
            // The compiled ESM namespace has a null prototype and its own
            // attributes (ECMA-262 10.4.6); the object here is its backing one.
            let esm = decl["source"]
                .as_str()
                .is_some_and(|s| s.ends_with("namespace_create.rs"));
            if !esm {
                assert_eq!(
                    decl["prototype"].as_str(),
                    Some("Object.prototype"),
                    "{name}"
                );
                assert_eq!(
                    crate::object::js_object_get_prototype_of(obj).to_bits(),
                    object_prototype.to_bits(),
                    "{name}: prototype"
                );
            }
            for p in props {
                if p["symbol"].as_bool() == Some(true) {
                    continue;
                }
                let key = p["key"].as_str().expect("key");
                assert_ne!(
                    field(obj, key).to_bits(),
                    crate::value::TAG_UNDEFINED,
                    "{name}.{key} holds no value"
                );
                let desc = crate::object::js_object_get_own_property_descriptor(obj, js_key(key));
                assert_ne!(desc.to_bits(), crate::value::TAG_UNDEFINED, "{name}.{key}");
                if !esm {
                    for (bit, attr) in [(1, "writable"), (2, "enumerable"), (4, "configurable")] {
                        assert_eq!(
                            field(desc, attr).to_bits() == crate::value::TAG_TRUE,
                            p["attributes"].as_u64().expect("attributes") & bit != 0,
                            "{name}.{key}: {attr}"
                        );
                    }
                }
            }
            // The comparison sees one key too few and one too many.
            let mut fewer = declared.clone();
            let dropped = fewer.pop_first().expect("a key");
            assert_eq!(key_difference(&live, &fewer), (vec![dropped], vec![]));
            let mut more = declared.clone();
            more.insert("notAnExport".to_string());
            assert_eq!(
                key_difference(&live, &more),
                (vec![], vec!["notAnExport".to_string()])
            );
        }
    }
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
    for method in [
        "Iterator.from",
        "Iterator.concat",
        "Iterator.zip",
        "Iterator.zipKeyed",
    ] {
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
