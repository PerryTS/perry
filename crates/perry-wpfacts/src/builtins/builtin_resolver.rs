//! Results of the runtime's literal builtin resolver.
use super::*;

/// Add the objects returned by process::builtin_module_value for the modeled
/// branches. A lookup can run on either side of registry installation.
pub(crate) fn builtin_resolver_result(m: &mut Model, specifier: &str, dst: NodeId) -> bool {
    let Some(name) = perry_realm_table::supported_builtin_module_name(specifier) else {
        return false;
    };
    if let Some(key) = perry_realm_table::builtin_submodule_key(name) {
        let ns = node_module_ns(name).expect("registry module declaration");
        // commonjs_value first requests the installed spec's original default
        // object. The singleton of stream_promises is the object its own
        // `default` names. Among the remaining routed specs trace_events has
        // no default export and reaches ensure_namespace_singleton.
        let installed =
            if perry_realm_table::submodule_has_default_object(key) || key == "stream_promises" {
                let identity = m
                    .namespace_property(ns, "default")
                    .and_then(|property| property.object)
                    .expect("registry default object");
                node_module(identity).expect("registry default object declaration")
            } else {
                ns
            };
        let installed = m.tok(TokKind::Builtin(installed));
        m.add_tok(dst, installed);
        let stub = super::unresolved_namespace(m);
        m.add_tok(dst, stub);
        return true;
    }
    if let Some(t) = cjs_callable(m, name) {
        m.add_tok(dst, t);
        return true;
    }
    false
}

fn cjs_callable(m: &mut Model, specifier: &str) -> Option<Tok> {
    let name = specifier.strip_prefix("node:").unwrap_or(specifier);
    let &(module, member) = perry_realm_table::CJS_CALLABLES
        .iter()
        .find(|&&(module, _)| module == name)?;
    let ns = node_module_ns(module)?;
    let identity = m.namespace_property(ns, member)?.native?;
    Some(m.tok(TokKind::BuiltinFn(Native::Member {
        identity,
        holder: None,
    })))
}

/// The module object `require_builtin_value(name)` returns when it is a
/// namespace other than the module's own (`process::builtin_module_value`,
/// `cjs_default::cjs_default_export_value`): the fixed arms
/// (`CJS_FIXED_NAMESPACES`: `wasi`, `cluster`) and the `<m>.default`
/// namespace of every module in the runtime's CJS-default table
/// (`perry_dispatch::cjs_default_namespace_name`). A submodule spec and a
/// callable export (`CJS_CALLABLES`) resolve before them, as
/// `builtin_resolver_result` models.
pub(crate) fn cjs_default_module_tok(m: &mut Model, specifier: &str) -> Option<Tok> {
    let name = perry_realm_table::supported_builtin_module_name(specifier)?;
    if perry_realm_table::builtin_submodule_key(name).is_some()
        || perry_realm_table::CJS_CALLABLES
            .iter()
            .any(|&(module, _)| module == name)
    {
        return None;
    }
    let ns = match perry_realm_table::CJS_FIXED_NAMESPACES
        .iter()
        .find(|&&(module, _)| module == name)
    {
        Some(&(_, ns)) => ns,
        None => perry_dispatch::cjs_default_namespace_name(name)?,
    };
    if ns == name {
        return None;
    }
    let ns = node_module(&format!("node:{ns}"))?;
    Some(m.tok(TokKind::Builtin(ns)))
}
