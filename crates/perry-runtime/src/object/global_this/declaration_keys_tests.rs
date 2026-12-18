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

fn is_object(v: f64) -> bool {
    crate::value::JSValue::from_bits(v.to_bits()).is_pointer()
}

/// The live prototype a `<Constructor>.prototype` declaration describes,
/// found the way a program finds it: a global constructor's by its realm
/// identity, a namespace member's (`Intl.Collator`) through the namespace,
/// a node module class's (`node:worker_threads.Worker`) through the module's
/// export of that name. `None`: not reachable by name from here (an
/// intrinsic `%X%`, a `<prototype>` link, a class its module does not
/// export under the declared name, a prototype not born in this process).
fn live_declared_prototype(name: &str) -> Option<f64> {
    let ctor = name.strip_suffix(".prototype")?;
    if ctor.contains(['%', '<', '[']) {
        return None;
    }
    let proto = if let Some(bare) = ctor.strip_prefix("node:") {
        let (module, class) = bare.split_once('.')?;
        // The constructor the module exports under that name
        // (`import { Worker } from "node:worker_threads"`), born as a
        // program's import of it is.
        let exported = crate::object::native_module::constructor_shapes::native_constructor_value(
            module, class,
        );
        let ctor = if is_object(exported) {
            exported
        } else {
            let key = crate::process::builtin_submodule_key(module)?;
            let ns = unsafe {
                crate::node_submodules::js_node_submodule_namespace(key.as_ptr(), key.len() as u32)
            };
            let mut at = ns;
            for part in class.split('.') {
                if !is_object(at) {
                    return None;
                }
                at = property(at, part);
            }
            at
        };
        if !is_object(ctor) {
            return None;
        }
        property(ctor, "prototype")
    } else if ctor.contains('.') {
        let mut at = crate::object::js_get_global_this();
        for part in ctor.split('.') {
            if !is_object(at) {
                return None;
            }
            at = property(at, part);
        }
        if !is_object(at) {
            return None;
        }
        property(at, "prototype")
    } else {
        builtin_prototype_value(ctor)
    };
    is_object(proto).then_some(proto)
}

/// `obj[key]`, the ordinary [[Get]] (a function's `prototype` included).
fn property(obj: f64, key: &str) -> f64 {
    unsafe { crate::value::js_dynamic_object_get_property(obj, key.as_ptr().cast(), key.len()) }
}

/// The `JsFunctionInfo` each realm function declaration names
/// (`info_symbol`), for the functions this crate defines: the identity a
/// live function object carries in its header. A function a provider crate
/// defines (perry-stdlib's) is not linked here and has no entry.
struct DeclaredInfos {
    by_name: std::collections::HashMap<String, usize>,
    names: std::collections::HashMap<usize, Vec<String>>,
}

fn declared_infos(realm: &serde_json::Value) -> DeclaredInfos {
    let linked: std::collections::HashMap<&str, usize> =
        crate::object::global_this_tables::realm_info_export_tests::realm_info_exports()
            .into_iter()
            .map(|(symbol, info, _)| (symbol, info as *const _ as usize))
            .collect();
    let mut infos = DeclaredInfos {
        by_name: Default::default(),
        names: Default::default(),
    };
    for decl in realm["declarations"].as_array().expect("declarations") {
        let (Some(name), Some(symbol)) = (decl["name"].as_str(), decl["info_symbol"].as_str())
        else {
            continue;
        };
        if let Some(&info) = linked.get(symbol) {
            infos.by_name.insert(name.to_string(), info);
            infos.names.entry(info).or_default().push(name.to_string());
        }
    }
    infos
}

/// What [`compare_declared_property`] compared.
#[derive(Default)]
struct Compared {
    accessors: usize,
    identities: usize,
    attributes: usize,
}

/// One declared string-keyed property `p` of the live `obj` the declaration
/// `holder` describes, against its live descriptor: the kind (data, or an
/// accessor with exactly the declared getter and setter), the identity of
/// each accessor function (the live function's info is the one the declared
/// getter or setter names), and the attribute bits (enumerable and
/// configurable, and writable of a data property).
fn compare_declared_property(
    holder: &str,
    obj: f64,
    p: &serde_json::Value,
    infos: &DeclaredInfos,
    compared: &mut Compared,
    mismatches: &mut Vec<String>,
) {
    let key = p["key"].as_str().expect("key");
    let desc = crate::object::js_object_get_own_property_descriptor(obj, js_key(key));
    if desc.to_bits() == crate::value::TAG_UNDEFINED {
        mismatches.push(format!("{holder}.{key}: an own key without a descriptor"));
        return;
    }
    let kind = |get: bool, set: bool| match (get, set) {
        (false, false) => "data",
        (true, false) => "accessor(get)",
        (false, true) => "accessor(set)",
        (true, true) => "accessor(get, set)",
    };
    let declared_kind = kind(p["get"].is_string(), p["set"].is_string());
    let live_kind = kind(is_object(field(desc, "get")), is_object(field(desc, "set")));
    compared.accessors += usize::from(declared_kind != "data");
    if declared_kind != live_kind {
        mismatches.push(format!(
            "{holder}.{key}: declared {declared_kind}, the runtime installs {live_kind}"
        ));
        return;
    }
    for slot in ["get", "set"] {
        let Some(declared) = p[slot].as_str() else {
            continue;
        };
        // A function of a provider crate: its info is not linked here.
        let Some(&declared_info) = infos.by_name.get(declared) else {
            continue;
        };
        let live = crate::value::js_nanbox_get_pointer(field(desc, slot))
            as *const crate::closure::ClosureHeader;
        let live_info =
            crate::closure::closure_info(live).map_or(0, |info| info as *const _ as usize);
        compared.identities += 1;
        if live_info != declared_info {
            mismatches.push(format!(
                "{holder}.{key}: the declared {slot} function is {declared}, the runtime installs {:?}",
                infos.names.get(&live_info).map_or(&[][..], Vec::as_slice)
            ));
        }
    }
    let Some(declared) = p["attributes"].as_u64() else {
        return;
    };
    let bit = |name: &str, bit: u64| {
        if field(desc, name).to_bits() == crate::value::TAG_TRUE {
            bit
        } else {
            0
        }
    };
    // [[Writable]] is a data property's attribute only.
    let (live, declared) = if declared_kind == "data" {
        (
            bit("writable", 1) | bit("enumerable", 2) | bit("configurable", 4),
            declared,
        )
    } else {
        (bit("enumerable", 2) | bit("configurable", 4), declared & !1)
    };
    compared.attributes += 1;
    if live != declared {
        mismatches.push(format!(
            "{holder}.{key}: declared attributes {declared} (writable 1, enumerable 2, configurable 4), live {live}"
        ));
    }
}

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
/// NOT covered: symbol-keyed properties (no kind, identity or attribute
/// comparison), and holders that are not prototypes other than the global
/// object (a constructor's or namespace's own properties: their key sets
/// are compared there, their accessor identities and attribute bits are
/// not). The identity of a getter or setter a provider crate defines is not
/// compared either: its function info is not linked into this test.
#[test]
fn live_prototype_own_keys_and_kinds_equal_the_realm_declaration() {
    let _gc = crate::gc::GcSuppressScope::new();
    let realm: serde_json::Value =
        serde_json::from_str(include_str!(concat!(env!("OUT_DIR"), "/realm-v1.json")))
            .expect("realm-v1.json");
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
        // `Headers.prototype`'s members are perry-stdlib's (installed through
        // the registered hook when the prototype is born, 7786ead768): without
        // a provider linked the runtime's own prototype holds the constructor
        // and tag only. perry-stdlib's `headers_prototype_holds_the_declared_keys`
        // checks the members.
        if ctor == "Headers" && !crate::object::global_fetch::headers_prototype_provider_linked() {
            continue;
        }
        // A node module class is reached through its constructor: only one
        // the realm declares as that module's constructor is asked for.
        if ctor.starts_with("node:") && !constructors.contains(ctor) {
            continue;
        }
        let Some(proto) = live_declared_prototype(name) else {
            continue;
        };
        let mut declared: std::collections::BTreeSet<String> = decl["own_key_order"]
            .as_array()
            .expect("own_key_order")
            .iter()
            .map(|k| k.as_str().expect("key").to_string())
            .collect();
        // The stdlib provider checks its methods separately. Keep checking
        // the intrinsic constructor and accessors even without a provider.
        if ctor == "Blob" && crate::object::global_fetch::BLOB_PROTOTYPE.get().is_none() {
            for method in ["arrayBuffer", "bytes", "slice", "stream", "text"] {
                assert!(declared.remove(method));
            }
        }
        let live = own_string_keys(proto);
        checked.push(name.to_string());
        // A node module class's members may be its provider's to install
        // (the stdlib's, not linked into this process, as with the external
        // families above), so a declared key can be absent from the
        // prototype held here. Of such a class the runtime's side is what
        // is compared: every live own key is a declared one, of the
        // declared kind.
        let runtime_only: Vec<&String> = live.difference(&declared).collect();
        let declared_only: Vec<&String> = if ctor.starts_with("node:") {
            Vec::new()
        } else {
            declared.difference(&live).collect()
        };
        if !runtime_only.is_empty() || !declared_only.is_empty() {
            mismatches.push(format!(
                "{name}: runtime-only {runtime_only:?}, declared-only {declared_only:?}"
            ));
        }
        for p in decl["properties"].as_array().into_iter().flatten() {
            if p["symbol"].as_bool() == Some(true) {
                continue;
            }
            if !live.contains(p["key"].as_str().expect("key")) {
                continue;
            }
            compare_declared_property(name, proto, p, &infos, &mut compared, &mut mismatches);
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
