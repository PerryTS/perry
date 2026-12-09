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
        // object. Among the remaining routed specs trace_events has no
        // default export and reaches ensure_namespace_singleton.
        let installed = if perry_realm_table::submodule_has_default_object(key) {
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
