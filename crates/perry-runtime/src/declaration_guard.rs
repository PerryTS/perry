//! The comparison of live builtin prototypes with the realm declaration
//! (`realm-v1.json`, the table wpfacts reads): the runtime's own guard
//! (`object/global_this/declaration_keys_tests.rs`) runs it on every
//! prototype it can reach, and a crate that installs members through a
//! runtime hook (perry-stdlib's fetch operations) runs it on the prototypes
//! it fills, with its providers linked (feature `declaration-guard`).

/// The realm declaration this runtime was built with.
pub(crate) fn realm() -> serde_json::Value {
    serde_json::from_str(include_str!(concat!(env!("OUT_DIR"), "/realm-v1.json")))
        .expect("realm-v1.json")
}

/// The prototypes whose operations perry-stdlib installs through the hooks it
/// registers (`register_fetch_prototypes`, the Headers and Blob hooks). The
/// runtime's guard compares their runtime part only when the hooks are empty;
/// [`provider_prototype_mismatches`] compares the whole of each.
pub const PROVIDER_PROTOTYPES: [&str; 5] = [
    "Headers.prototype",
    "Blob.prototype",
    "Request.prototype",
    "Response.prototype",
    "FormData.prototype",
];

/// Whether every hook of [`PROVIDER_PROTOTYPES`] is filled.
pub(crate) fn providers_linked() -> bool {
    crate::object::global_fetch::headers_prototype_provider_linked()
        && crate::object::global_fetch::BLOB_PROTOTYPE.get().is_some()
        && crate::object::fetch_prototypes::provider_linked()
}

pub(crate) fn own_string_keys(proto: f64) -> std::collections::BTreeSet<String> {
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

/// Own keys of `obj` that are well-known symbols (ECMA-262 6.1.5.1 and the
/// two Node adds), by identity, spelled as the realm spells them (`@@iterator`).
pub(crate) fn own_well_known_symbols(obj: f64) -> std::collections::BTreeSet<String> {
    let syms = unsafe { crate::symbol::js_object_get_own_property_symbols(obj) };
    let syms = syms as *const crate::array::ArrayHeader;
    if syms.is_null() {
        return Default::default();
    }
    (0..crate::array::js_array_length(syms))
        .filter_map(|i| {
            let s = crate::value::js_nanbox_get_pointer(crate::array::js_array_get_f64(syms, i));
            perry_abi::WELL_KNOWN_SYMBOLS
                .iter()
                .find(|name| crate::symbol::well_known_symbol(name) as i64 == s)
                .map(|name| format!("@@{name}"))
        })
        .collect()
}

/// The well-known symbols a declaration lists as own keys.
fn declared_well_known_symbols(decl: &serde_json::Value) -> std::collections::BTreeSet<String> {
    decl["properties"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|p| p["symbol"].as_bool() == Some(true))
        .filter_map(|p| p["key"].as_str())
        .filter(|k| {
            k.strip_prefix("@@")
                .is_some_and(|name| perry_abi::WELL_KNOWN_SYMBOLS.contains(&name))
        })
        .map(str::to_string)
        .collect()
}

pub(crate) fn js_key(key: &str) -> f64 {
    let s = crate::string::js_string_from_bytes(key.as_ptr(), key.len() as u32);
    crate::value::js_nanbox_string(s as i64)
}

pub(crate) fn field(obj: f64, key: &str) -> f64 {
    let s = crate::string::js_string_from_bytes(key.as_ptr(), key.len() as u32);
    crate::object::js_object_get_field_by_name_f64(
        crate::value::js_nanbox_get_pointer(obj) as *const crate::object::ObjectHeader,
        s,
    )
}

pub(crate) fn is_object(v: f64) -> bool {
    crate::value::JSValue::from_bits(v.to_bits()).is_pointer()
}

/// The live prototype a `<Constructor>.prototype` declaration describes,
/// found the way a program finds it: a global constructor's by its realm
/// identity, a namespace member's (`Intl.Collator`) through the namespace,
/// a node module class's (`node:worker_threads.Worker`) through the module's
/// export of that name. `None`: not reachable by name from here (an
/// intrinsic `%X%`, a `<prototype>` link, a class its module does not
/// export under the declared name, a prototype not born in this process).
pub(crate) fn live_declared_prototype(name: &str) -> Option<f64> {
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
        crate::object::global_this::builtin_prototype_value(ctor)
    };
    is_object(proto).then_some(proto)
}

/// `obj[key]`, the ordinary [[Get]] (a function's `prototype` included).
pub(crate) fn property(obj: f64, key: &str) -> f64 {
    unsafe { crate::value::js_dynamic_object_get_property(obj, key.as_ptr().cast(), key.len()) }
}

/// The `JsFunctionInfo` each realm function declaration names
/// (`info_symbol`), for the functions this crate defines: the identity a
/// live function object carries in its header. A function a provider crate
/// defines (perry-stdlib's) is not linked here and has no entry.
pub(crate) struct DeclaredInfos {
    pub(crate) by_name: std::collections::HashMap<String, usize>,
    pub(crate) names: std::collections::HashMap<usize, Vec<String>>,
}

pub(crate) fn declared_infos(realm: &serde_json::Value) -> DeclaredInfos {
    // The table of this crate's function infos is built for its own tests
    // only; a test crate that links the runtime compares no identities.
    #[cfg(test)]
    let linked: std::collections::HashMap<&str, usize> =
        crate::object::realm_info_export_tests::realm_info_exports()
            .into_iter()
            .map(|(symbol, info, _)| (symbol, info as *const _ as usize))
            .collect();
    #[cfg(not(test))]
    let linked: std::collections::HashMap<&str, usize> = Default::default();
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
pub(crate) struct Compared {
    pub(crate) accessors: usize,
    pub(crate) identities: usize,
    pub(crate) attributes: usize,
}

/// One declared string-keyed property `p` of the live `obj` the declaration
/// `holder` describes, against its live descriptor: the kind (data, or an
/// accessor with exactly the declared getter and setter), the identity of
/// each accessor function (the live function's info is the one the declared
/// getter or setter names), and the attribute bits (enumerable and
/// configurable, and writable of a data property).
pub(crate) fn compare_declared_property(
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

/// The live prototype `name` against its declaration `decl`: the own string
/// key sets, then each live declared key's kind, accessor identities and
/// attributes ([`compare_declared_property`]). With `live_side_only` a
/// declared key may be absent (a provider this process does not link
/// installs it); every live key must still be declared. `false`: no live
/// prototype of that name is reachable here.
pub(crate) fn compare_prototype(
    name: &str,
    decl: &serde_json::Value,
    infos: &DeclaredInfos,
    live_side_only: bool,
    compared: &mut Compared,
    mismatches: &mut Vec<String>,
) -> bool {
    let Some(proto) = live_declared_prototype(name) else {
        return false;
    };
    let declared: std::collections::BTreeSet<String> = decl["own_key_order"]
        .as_array()
        .expect("own_key_order")
        .iter()
        .map(|k| k.as_str().expect("key").to_string())
        .collect();
    let live = own_string_keys(proto);
    let runtime_only: Vec<&String> = live.difference(&declared).collect();
    let declared_only: Vec<&String> = if live_side_only {
        Vec::new()
    } else {
        declared.difference(&live).collect()
    };
    if !runtime_only.is_empty() || !declared_only.is_empty() {
        mismatches.push(format!(
            "{name}: runtime-only {runtime_only:?}, declared-only {declared_only:?}"
        ));
    }
    // Well-known symbol keys, as the string keys above: one the declaration
    // omits reads `undefined` in the compiler, one it adds reads a function
    // that is not there. The second is not asked with `live_side_only` (the
    // provider that installs the member is not linked).
    let live_symbols = own_well_known_symbols(proto);
    let declared_symbols = declared_well_known_symbols(decl);
    let runtime_only: Vec<&String> = live_symbols.difference(&declared_symbols).collect();
    let declared_only: Vec<&String> = declared_symbols
        .difference(&live_symbols)
        .filter(|_| !live_side_only)
        .collect();
    if !runtime_only.is_empty() || !declared_only.is_empty() {
        mismatches.push(format!(
            "{name}: symbol keys: runtime-only {runtime_only:?}, declared-only {declared_only:?}"
        ));
    }
    for p in decl["properties"].as_array().into_iter().flatten() {
        if p["symbol"].as_bool() == Some(true) {
            continue;
        }
        if !live.contains(p["key"].as_str().expect("key")) {
            continue;
        }
        compare_declared_property(name, proto, p, infos, compared, mismatches);
    }
    true
}

/// Own string keys of `obj` in [[OwnPropertyKeys]] order.
fn own_string_key_order(obj: f64) -> Vec<String> {
    let names = crate::object::js_object_get_own_property_names(obj);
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

/// The whole comparison of each of [`PROVIDER_PROTOTYPES`] with its
/// declaration, for a process that links the providers: the key sets, each
/// key's kind and attributes, and the own string key order. Empty when they
/// agree.
pub fn provider_prototype_mismatches() -> Vec<String> {
    let _gc = crate::gc::GcSuppressScope::new();
    let mut mismatches = Vec::new();
    if !providers_linked() {
        mismatches.push("the fetch prototype providers are not linked".to_string());
        return mismatches;
    }
    let realm = realm();
    let infos = declared_infos(&realm);
    let mut compared = Compared::default();
    for name in PROVIDER_PROTOTYPES {
        let Some(decl) = realm["declarations"]
            .as_array()
            .expect("declarations")
            .iter()
            .find(|d| d["name"] == name && d["kind"] == "prototype")
        else {
            mismatches.push(format!("{name}: not declared"));
            continue;
        };
        if !compare_prototype(name, decl, &infos, false, &mut compared, &mut mismatches) {
            mismatches.push(format!("{name}: no live prototype"));
            continue;
        }
        let proto = live_declared_prototype(name).expect("reached above");
        let live = own_string_key_order(proto);
        let declared: Vec<String> = decl["own_key_order"]
            .as_array()
            .expect("own_key_order")
            .iter()
            .map(|k| k.as_str().expect("key").to_string())
            .filter(|k| live.contains(k))
            .collect();
        if live != declared {
            mismatches.push(format!(
                "{name}: own key order {live:?}, declared {declared:?}"
            ));
        }
    }
    if compared.attributes == 0 {
        mismatches.push("no attribute set was compared".to_string());
    }
    mismatches
}
