//! Producer-side capabilities for stable exported object literals.
//!
//! The consumer cannot inspect another module's initializer or closure bodies,
//! so this collector is the sole authority for the guarded direct-call route.
//! It recognizes the source-ordered object-building IIFE emitted by HIR only
//! when that IIFE starts from a non-zero anonymous shape and finishes with an
//! own concise method in the corresponding inline field.

use std::collections::{HashMap, HashSet};

use perry_hir::{Export, Expr, Module, Stmt};

use crate::codegen::{ExportedObjectLiteralCapability, ImportedObjectLiteralMethod};

fn local_get_is(expr: &Expr, expected: u32) -> bool {
    matches!(expr, Expr::LocalGet(id) if *id == expected)
}

fn eligible_method(
    hir: &Module,
    func_names: &HashMap<u32, String>,
    class: &perry_hir::Class,
    key: &str,
    value: &Expr,
) -> Option<ImportedObjectLiteralMethod> {
    let source_prefix = crate::codegen::helpers::sanitize(&hir.name);
    let (func_id, params, target) = match value {
        Expr::Closure {
            func_id,
            params,
            is_arrow: false,
            is_async: false,
            is_generator: false,
            ..
        } => (
            *func_id,
            params,
            crate::symbol_names::closure(&source_prefix, func_id),
        ),
        // HIR lifts a concise method that does not read `this` into a normal
        // private function and stores its closure wrapper through IndexSet.
        // The live-slot identity guard must compare/call that wrapper, not a
        // nonexistent `perry_closure_*` symbol.
        Expr::FuncRef(func_id) => {
            let function = hir
                .functions
                .iter()
                .find(|function| function.id == *func_id)?;
            if function.is_async || function.is_generator {
                return None;
            }
            let target = format!("__perry_wrap_{}", func_names.get(func_id)?);
            (*func_id, &function.params, target)
        }
        _ => return None,
    };
    // The first slice uses the existing exact-arity closure guard. Rest and
    // synthesized `arguments` slots remain generic.
    if params
        .iter()
        .any(|param| param.is_rest || param.arguments_object.is_some())
    {
        return None;
    }
    let field_index = class.fields.iter().position(|field| field.name == key)? as u32;
    Some(ImportedObjectLiteralMethod {
        name: key.to_string(),
        func_id,
        target,
        param_count: params.len(),
        field_index,
    })
}

fn class_shape_id_global(hir: &Module, class_name: &str) -> Option<String> {
    let source_prefix = crate::codegen::helpers::sanitize(&hir.name);
    let mut used = HashSet::new();
    // The same reservation order as `class_key_tables`, which gives a
    // declared-keys record no keys global (and so no shape id global).
    for class in hir.classes.iter().filter(|c| !c.is_declared_keys_record()) {
        let keys_global = crate::codegen::helpers::unique_class_keys_global(
            &source_prefix,
            &class.name,
            &mut used,
        );
        if class.name == class_name {
            return Some(crate::typed_shape::shape_id_global_name_from_keys_global(
                &keys_global,
            ));
        }
    }
    None
}

fn capability_from_init(
    hir: &Module,
    func_names: &HashMap<u32, String>,
    global_id: u32,
    init: &Expr,
) -> Option<ExportedObjectLiteralCapability> {
    let (Expr::Call { callee, args, .. } | Expr::RegionCall { callee, args, .. }) = init else {
        return None;
    };
    let Expr::Closure {
        params,
        body,
        is_async: false,
        is_generator: false,
        ..
    } = callee.as_ref()
    else {
        return None;
    };
    let [param] = params.as_slice() else {
        return None;
    };
    if param.name != "__perry_obj_iife" {
        return None;
    }
    let [
        Expr::New {
            class_name,
            args: seed_args,
            ..
        },
    ] = args.as_slice()
    else {
        return None;
    };
    let class = hir.classes.iter().find(|class| {
        class.name == *class_name
            && class.id != 0
            && class.fields.iter().all(|field| field.key_expr.is_none())
    })?;
    if class.fields.len() != seed_args.len()
        || !seed_args.iter().all(|arg| matches!(arg, Expr::Undefined))
    {
        return None;
    }

    let shape_id_global = class_shape_id_global(hir, &class.name)?;

    // Last source write wins. A non-arrow closure stored through the ordinary
    // data-property path is eligible too: HIR uses that path for a concise
    // method whose body does not read `this` (the public suite's `perform(ctx)`
    // shape), as well as for stable function-valued properties. The exact live
    // closure guard makes both cases safe. Other values erase the capability.
    let mut final_methods: HashMap<String, Option<ImportedObjectLiteralMethod>> = HashMap::new();
    // HIR binds a defined value to a local first (`let v = <value>;
    // js_object_literal_define(__o, "k", v)`), so the definition names the
    // value through that local.
    let mut bound: HashMap<u32, &Expr> = HashMap::new();
    let mut saw_return = false;
    for stmt in body {
        match stmt {
            Stmt::Let {
                id,
                mutable: false,
                init: Some(value),
                ..
            } => {
                bound.insert(*id, value);
            }
            Stmt::Expr(Expr::IndexSet {
                object,
                index,
                value,
                ..
            }) if local_get_is(object, param.id) => {
                let Expr::String(key) = index.as_ref() else {
                    return None;
                };
                final_methods.insert(
                    key.clone(),
                    eligible_method(hir, func_names, class, key, value),
                );
            }
            Stmt::Expr(Expr::Call { callee, args, .. } | Expr::RegionCall { callee, args, .. }) => {
                let Expr::ExternFuncRef { name, .. } = callee.as_ref() else {
                    return None;
                };
                if name != "js_object_literal_define" {
                    return None;
                }
                let [receiver, Expr::String(key), Expr::LocalGet(value_id)] = args.as_slice()
                else {
                    return None;
                };
                if !local_get_is(receiver, param.id) {
                    return None;
                }
                let value = bound.get(value_id)?;
                final_methods.insert(
                    key.clone(),
                    eligible_method(hir, func_names, class, key, value),
                );
            }
            Stmt::Return(Some(value), _) if local_get_is(value, param.id) && !saw_return => {
                saw_return = true;
            }
            _ => return None,
        }
    }
    if !saw_return {
        return None;
    }

    let field_names: Vec<String> = class
        .fields
        .iter()
        .map(|field| field.name.clone())
        .collect();
    let field_set: HashSet<&str> = field_names.iter().map(String::as_str).collect();
    if final_methods
        .keys()
        .any(|key| !field_set.contains(key.as_str()))
    {
        return None;
    }
    let mut methods: Vec<ImportedObjectLiteralMethod> =
        final_methods.into_values().flatten().collect();
    methods.sort_by_key(|method| method.field_index);
    if methods.is_empty() {
        return None;
    }

    Some(ExportedObjectLiteralCapability {
        class_name: class.name.clone(),
        class_id: class.id,
        global_id,
        shape_id_global,
        field_names,
        final_shape: None,
        methods,
    })
}

pub(crate) fn object_literal_facts(
    hir: &Module,
) -> (
    HashMap<String, ExportedObjectLiteralCapability>,
    Vec<(String, String)>,
) {
    let source_prefix = crate::codegen::helpers::sanitize(&hir.name);
    let func_names =
        crate::codegen::func_registry::build_func_registry(hir, &source_prefix).func_names;
    let exported_objects: HashSet<&str> = hir.exported_objects.iter().map(String::as_str).collect();
    let mut exported_locals: HashSet<&str> = exported_objects.clone();
    for export in &hir.exports {
        if let Export::Named { local, exported } = export {
            let _ = exported;
            exported_locals.insert(local.as_str());
        }
    }
    // #11826: an importer must not read a binding that can still hold the
    // dead-zone sentinel straight out of its global.
    let tdz_seeded = perry_hir::tdz_check::checked_ids(hir);
    let bindings = crate::codegen::module_bindings(hir, &crate::codegen::slot_declarations(hir));
    let exports =
        |id: &u32, name: &str| exported_locals.contains(name) && bindings.get(name) == Some(id);
    let mut by_local = HashMap::new();
    for stmt in crate::codegen::entry_outline::logical_entry_stmts(hir) {
        let Stmt::Let {
            id,
            name,
            mutable: false,
            init: Some(init),
            ..
        } = stmt
        else {
            continue;
        };
        if !exports(id, name) || tdz_seeded.contains(id) {
            continue;
        }
        if let Some(capability) = capability_from_init(hir, &func_names, *id, init) {
            by_local.insert(name.clone(), capability);
        }
    }

    let finals = crate::codegen::static_constfn::collect_literal_finals(
        hir,
        &source_prefix,
        &HashMap::new(),
        &HashMap::new(),
    );
    for stmt in crate::codegen::entry_outline::logical_entry_stmts(hir) {
        let Stmt::Let { id, name, .. } = stmt else {
            continue;
        };
        if !exports(id, name) || tdz_seeded.contains(id) {
            continue;
        }
        let Some(object) = finals.objects.get(id) else {
            continue;
        };
        by_local
            .entry(name.clone())
            .or_insert_with(|| ExportedObjectLiteralCapability {
                class_name: format!("__AnonShape_Completed_{id}"),
                class_id: 0,
                global_id: *id,
                shape_id_global: String::new(),
                field_names: object
                    .shape
                    .keys
                    .split(|b| *b == 0)
                    .take(object.shape.key_count as usize)
                    .map(|key| String::from_utf8(key.to_vec()).expect("source key UTF-8"))
                    .collect(),
                final_shape: Some(object.shape.clone()),
                methods: object.methods.clone(),
            });
    }
    let mut published = HashMap::new();
    for (local, capability) in &by_local {
        // `export default { ... }` and direct named exports both use their
        // public name in `exported_objects`; retain that fail-safe route even
        // if an older HIR producer omitted a redundant `Export::Named` row.
        published.insert(local.clone(), capability.clone());
    }
    for export in &hir.exports {
        if let Export::Named { local, exported } = export
            && let Some(capability) = by_local.get(local)
        {
            published.insert(exported.clone(), capability.clone());
        }
    }
    (published, finals.imported_writes)
}
