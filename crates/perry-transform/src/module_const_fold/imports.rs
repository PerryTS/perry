//! Rule R-IMPORT-CONST: a read of an imported immutable module-level `const`
//! initialised by a literal is that literal in the importer too.
//!
//! An import binding is an immutable indirect view of the exporter's binding
//! (ECMA-262 Source Text Module Records), so the importer reads the one value
//! the exporter's `const` ever holds, or throws while that binding is in its
//! dead zone. The driver (`import_consts`) decides which importers can never
//! meet the dead zone and resolves each binding to
//! its exporting module; this file holds the two per-module halves: what a
//! module can offer ([`literal_exports`]) and the rewrite of an importer
//! ([`fold_imported_consts`]). The `Import` itself stays: the exporter still
//! evaluates, at the same place in the order.

use std::collections::{BTreeMap, HashMap, HashSet};

use perry_hir::walker::walk_expr_children_mut;
use perry_hir::{Expr, ImportSpecifier, Module, Stmt};

use super::{
    collect_written_in_stmts, fold_string_initializers, for_each_function, is_foldable_literal,
};
use crate::closure_local_inline::{for_each_expr_in_stmt_mut, nested_stmt_lists};

/// The module's top-level immutable literal bindings, by binding name, that
/// `wanted` names (the local side of its own exports). Concatenations of known
/// strings count ([`fold_string_initializers`], which this runs). A name two
/// top-level statements declare is no binding of the source's own (an inlined
/// body's local can repeat it) and is left out, as is a written one.
///
/// `"__proto__"` is left out: an object literal's or a class's computed
/// `["__proto__"]` defines a property of that name, and the non-computed
/// spelling a literal key is lowered to sets the prototype.
pub fn literal_exports(module: &mut Module, wanted: &HashSet<String>) -> HashMap<String, Expr> {
    let candidate = module.init.iter().any(|stmt| {
        matches!(stmt, Stmt::Let { mutable: false, init: Some(_), name, .. } if wanted.contains(name))
    });
    if !candidate {
        return HashMap::new();
    }
    fold_string_initializers(module);
    let mut found: HashMap<&str, Option<(u32, &Expr)>> = HashMap::new();
    for stmt in &module.init {
        let Stmt::Let {
            id,
            name,
            mutable,
            init,
            ..
        } = stmt
        else {
            continue;
        };
        if !wanted.contains(name) {
            continue;
        }
        let literal = init
            .as_ref()
            .filter(|init| !*mutable && is_foldable_literal(init))
            .filter(|init| !matches!(init, Expr::String(text) if text == "__proto__"))
            .map(|init| (*id, init));
        found
            .entry(name)
            .and_modify(|seen| *seen = None)
            .or_insert(literal);
    }
    let found: Vec<(String, u32, Expr)> = found
        .into_iter()
        .filter_map(|(name, literal)| {
            literal.map(|(id, value)| (name.to_string(), id, value.clone()))
        })
        .collect();
    if found.is_empty() {
        return HashMap::new();
    }
    let mut written = HashSet::new();
    for_each_function(module, &mut |f| {
        collect_written_in_stmts(&f.body, &mut written)
    });
    collect_written_in_stmts(&module.init, &mut written);
    found
        .into_iter()
        .filter(|(_, id, _)| !written.contains(id))
        .map(|(name, _, value)| (name, value))
        .collect()
}

/// The value bindings `module` imports by name, as `(local, import index,
/// imported name)`, for the imports whose target evaluates before this
/// module's body: no `import()`, no `import defer`, no deferred `require`, no
/// erased declaration.
///
/// An `ExternFuncRef` carries only the local name. A name two specifiers bind
/// (the cross-module inliner adds the imports an inlined body needs, under the
/// names its own module used) says nothing about which binding a read means,
/// so it is left out, as is a name that a runtime entry point or a timer
/// global also has.
pub fn importable_bindings(module: &Module) -> Vec<(String, usize, String)> {
    let mut seen: HashMap<&str, Option<(usize, &str)>> = HashMap::new();
    for (index, import) in module.imports.iter().enumerate() {
        let evaluated_first = !import.type_only
            && !import.runtime_erased
            && !import.is_dynamic
            && !import.is_deferred
            && !import.is_deferred_require
            && !import.is_adopted_require
            && !import.is_native;
        for specifier in &import.specifiers {
            let (local, imported) = match specifier {
                ImportSpecifier::Named { imported, local } => (local, Some(imported.as_str())),
                ImportSpecifier::Default { local } => (local, Some("default")),
                ImportSpecifier::Namespace { local } => (local, None),
            };
            let binding = imported.filter(|_| evaluated_first).map(|i| (index, i));
            seen.entry(local)
                .and_modify(|other| {
                    if *other != binding {
                        *other = None;
                    }
                })
                .or_insert(binding);
        }
    }
    let mut out: Vec<(String, usize, String)> = seen
        .into_iter()
        .filter(|(local, _)| !local.starts_with("js_") && !perry_hir::is_builtin_function(local))
        .filter_map(|(local, binding)| {
            binding.map(|(index, imported)| (local.to_string(), index, imported.to_string()))
        })
        .collect();
    out.sort();
    out
}

/// Replace every value read of the import bindings `consts` names by the
/// literal it holds, in the same places the module-local fold visits. Runs
/// before [`super::run`], so an initializer that concatenates an imported
/// string and the keyed accesses of phase 2 see the literal. Returns the
/// number of reads replaced, by binding.
pub fn fold_imported_consts(
    module: &mut Module,
    consts: &HashMap<String, Expr>,
) -> BTreeMap<String, usize> {
    let mut folded = BTreeMap::new();
    if consts.is_empty() {
        return folded;
    }
    for_each_function(module, &mut |f| {
        fold_stmts(&mut f.body, consts, &mut folded)
    });
    fold_stmts(&mut module.init, consts, &mut folded);
    folded
}

fn fold_stmts(
    stmts: &mut [Stmt],
    consts: &HashMap<String, Expr>,
    folded: &mut BTreeMap<String, usize>,
) {
    for stmt in stmts {
        for inner in nested_stmt_lists(stmt) {
            fold_stmts(inner, consts, folded);
        }
        for_each_expr_in_stmt_mut(stmt, &mut |e| fold_expr(e, consts, folded));
    }
}

fn fold_expr(
    expr: &mut Expr,
    consts: &HashMap<String, Expr>,
    folded: &mut BTreeMap<String, usize>,
) {
    if let Expr::ExternFuncRef { name, .. } = expr {
        if let Some(literal) = consts.get(name) {
            *folded.entry(name.clone()).or_default() += 1;
            *expr = literal.clone();
        }
        return;
    }
    if let Expr::Closure { body, .. } = expr {
        fold_stmts(body, consts, folded);
    }
    // A name in callee position stays: calling or constructing a primitive
    // throws, and the lowering names the binding in the message.
    let callee = match expr {
        Expr::Call { callee, .. }
        | Expr::RegionCall { callee, .. }
        | Expr::CallSpread { callee, .. }
        | Expr::NewDynamic { callee, .. }
        | Expr::NewDynamicSpread { callee, .. }
            if matches!(callee.as_ref(), Expr::ExternFuncRef { .. }) =>
        {
            Some(std::mem::replace(callee.as_mut(), Expr::Undefined))
        }
        _ => None,
    };
    walk_expr_children_mut(expr, &mut |child| fold_expr(child, consts, folded));
    if let Some(kept) = callee
        && let Expr::Call { callee, .. }
        | Expr::RegionCall { callee, .. }
        | Expr::CallSpread { callee, .. }
        | Expr::NewDynamic { callee, .. }
        | Expr::NewDynamicSpread { callee, .. } = expr
    {
        **callee = kept;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use perry_hir::types::Type;
    use perry_hir::{Import, ModuleKind};

    fn declare(id: u32, name: &str, mutable: bool, init: Expr) -> Stmt {
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id,
            name: name.into(),
            ty: Type::Any,
            mutable,
            init: Some(init),
        }
    }

    fn text(s: &str) -> Expr {
        Expr::String(s.into())
    }

    fn read(name: &str) -> Expr {
        Expr::ExternFuncRef {
            name: name.into(),
            param_types: Vec::new(),
            return_type: Type::Any,
        }
    }

    fn import(path: &str, specifiers: &[(&str, &str)]) -> Import {
        Import {
            source: path.into(),
            specifiers: specifiers
                .iter()
                .map(|(imported, local)| ImportSpecifier::Named {
                    imported: (*imported).into(),
                    local: (*local).into(),
                })
                .collect(),
            is_native: false,
            module_kind: ModuleKind::NativeCompiled,
            resolved_path: Some(path.into()),
            type_only: false,
            runtime_erased: false,
            is_dynamic: false,
            is_deferred: false,
            is_dynamic_target: false,
            is_deferred_require: false,
            is_adopted_require: false,
        }
    }

    fn offered(module: &mut Module, names: &[&str]) -> Vec<String> {
        let wanted = names.iter().map(|n| n.to_string()).collect();
        let mut out: Vec<String> = literal_exports(module, &wanted).into_keys().collect();
        out.sort();
        out
    }

    #[test]
    fn only_unwritten_immutable_literals_are_offered() {
        let mut m = Module::new("exporter");
        m.init = vec![
            declare(1, "key", false, text("k")),
            declare(2, "let_key", true, text("k")),
            declare(3, "written", false, text("k")),
            Stmt::Expr(Expr::LocalSet(3, Box::new(text("other")))),
            declare(4, "object", false, Expr::Array(Vec::new(), None)),
            declare(5, "twice", false, text("a")),
            declare(6, "twice", false, text("b")),
            declare(7, "proto", false, text("__proto__")),
            declare(8, "not_exported", false, text("k")),
            declare(
                9,
                "joined",
                false,
                Expr::Binary {
                    byte_offset: 0,
                    op: perry_hir::BinaryOp::Add,
                    left: Box::new(Expr::LocalGet(1)),
                    right: Box::new(text("/x")),
                },
            ),
        ];
        let names = [
            "key", "let_key", "written", "object", "twice", "proto", "joined",
        ];
        assert_eq!(offered(&mut m, &names), ["joined", "key"]);
    }

    #[test]
    fn a_name_two_imports_bind_is_not_a_binding() {
        let mut m = Module::new("importer");
        m.imports = vec![
            import("/a.ts", &[("KEY", "KEY"), ("ONLY", "renamed")]),
            import("/b.ts", &[("KEY", "KEY")]),
            import("/c.ts", &[("gc", "gc"), ("x", "js_x")]),
        ];
        let mut lazy = import("/d.ts", &[("LAZY", "LAZY")]);
        lazy.is_deferred_require = true;
        m.imports.push(lazy);
        assert_eq!(
            importable_bindings(&m),
            [("renamed".to_string(), 0, "ONLY".to_string())]
        );
    }

    #[test]
    fn value_reads_fold_and_callees_stay() {
        let mut m = Module::new("importer");
        m.init = vec![
            Stmt::Expr(Expr::IndexGet {
                object: Box::new(Expr::LocalGet(1)),
                index: Box::new(read("K")),
                element_offset: 0,
                byte_offset: 0,
                byte_end: 0,
            }),
            Stmt::Expr(Expr::Call {
                byte_end: 0,
                callee: Box::new(read("K")),
                args: vec![read("K"), read("other")],
                type_args: Vec::new(),
                byte_offset: 0,
                callee_text: None,
            }),
        ];
        let consts = HashMap::from([("K".to_string(), text("k"))]);
        let folded = fold_imported_consts(&mut m, &consts);
        assert_eq!(
            folded.into_iter().collect::<Vec<_>>(),
            [("K".to_string(), 2)]
        );
        assert!(
            matches!(&m.init[0], Stmt::Expr(Expr::IndexGet { index, .. })
            if matches!(index.as_ref(), Expr::String(s) if s == "k"))
        );
        let Stmt::Expr(Expr::Call { callee, args, .. }) = &m.init[1] else {
            panic!("{:?}", m.init[1]);
        };
        assert!(matches!(callee.as_ref(), Expr::ExternFuncRef { name, .. } if name == "K"));
        assert!(matches!(&args[0], Expr::String(s) if s == "k"));
        assert!(matches!(&args[1], Expr::ExternFuncRef { name, .. } if name == "other"));
    }
}
