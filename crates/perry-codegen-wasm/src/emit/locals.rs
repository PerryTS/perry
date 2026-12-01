//! Local/module-let id collection helpers extracted from emit/mod.rs (#1102 mechanical split).
//!
//! Pure move: `collect_module_let_ids`, `resolve_source_module_idx`, `collect_locals`.

use perry_hir::ir::*;
use perry_hir::types::LocalId;
use std::collections::BTreeMap;

/// Recursively scan statements for local variable declarations
/// Walk a module's init statements and assign WASM global indices to top-level Lets.
/// Module-level Lets are then accessible from any function in the same module via
/// the (mod_idx, LocalId) key.
pub(super) fn collect_module_let_ids(
    stmts: &[Stmt],
    mod_idx: usize,
    map: &mut BTreeMap<(usize, LocalId), u32>,
    next_global: &mut u32,
) {
    for stmt in stmts {
        if let Stmt::Let { id, .. } = stmt {
            map.insert((mod_idx, *id), *next_global);
            *next_global += 1;
        }
    }
}

/// Issue #1071: resolve an `Import` to its source module's index in the
/// `modules` vec. The driver populates `import.resolved_path` with an
/// absolute path; `Module.name` is a relative path from the project root
/// (e.g. `theme-src.ts` or `subdir/util.ts`). We match by suffix so the
/// two coordinate systems line up. If `resolved_path` is unset (rare —
/// happens for stdlib imports + a few JSX-runtime synthetic edges) we
/// fall back to suffix-matching `import.source` against module names.
pub(super) fn resolve_source_module_idx(
    modules: &[(String, perry_hir::ir::Module)],
    import: &perry_hir::ir::Import,
    _name_to_idx: &std::collections::HashMap<&str, usize>,
) -> Option<usize> {
    if let Some(ref rp) = import.resolved_path {
        // Match the longest module-name suffix of the resolved absolute path.
        // Modules have names like "theme-src.ts" or "sub/util.ts" and the
        // resolved path looks like "/abs/path/to/project/theme-src.ts".
        let mut best: Option<(usize, usize)> = None;
        for (i, (_, m)) in modules.iter().enumerate() {
            if rp.ends_with(&m.name) {
                let n = m.name.len();
                if best.map(|(_, bn)| n > bn).unwrap_or(true) {
                    best = Some((i, n));
                }
            }
        }
        if let Some((i, _)) = best {
            return Some(i);
        }
    }
    // Fallback: match `import.source` suffix (strip leading "./" / "../").
    let src = import
        .source
        .trim_start_matches("./")
        .trim_start_matches("../");
    let mut best: Option<(usize, usize)> = None;
    for (i, (_, m)) in modules.iter().enumerate() {
        let mn = m.name.as_str();
        // Match "theme-src" against "theme-src.ts" / "theme-src.tsx".
        let stem = mn.rsplit_once('.').map(|(s, _)| s).unwrap_or(mn);
        if stem == src || mn == src {
            let n = mn.len();
            if best.map(|(_, bn)| n > bn).unwrap_or(true) {
                best = Some((i, n));
            }
        }
    }
    best.map(|(i, _)| i)
}

pub(super) fn collect_expr_locals(
    expr: &Expr,
    map: &mut BTreeMap<LocalId, u32>,
    count: &mut u32,
    offset: u32,
) {
    if matches!(expr, Expr::Closure { .. }) {
        return;
    }
    if let Expr::ScopedTemp { id, .. } = expr {
        if !map.contains_key(id) {
            map.insert(*id, offset + *count);
            *count += 1;
        }
    }
    perry_hir::walker::walk_expr_children(expr, &mut |child| {
        collect_expr_locals(child, map, count, offset)
    });
}

pub(super) fn collect_param_locals(
    params: &[Param],
    map: &mut BTreeMap<LocalId, u32>,
    count: &mut u32,
    offset: u32,
) {
    for param in params {
        if let Some(default) = &param.default {
            collect_expr_locals(default, map, count, offset);
        }
    }
}

pub(super) fn collect_locals(
    stmts: &[Stmt],
    map: &mut BTreeMap<LocalId, u32>,
    count: &mut u32,
    offset: u32,
) {
    for stmt in stmts {
        match stmt {
            Stmt::Let { id, init, .. } => {
                if !map.contains_key(id) {
                    map.insert(*id, offset + *count);
                    *count += 1;
                }
                if let Some(init) = init {
                    collect_expr_locals(init, map, count, offset);
                }
            }
            // A lowered async generator declares a suspended `await`'s result only in its
            // step closure; the cell the closure captures is made here.
            Stmt::PreallocateBoxes(ids)
                if matches!(
                    stmts.last(),
                    Some(Stmt::Return(
                        Some(Expr::LinkGeneratorPrototype { is_async: true, .. }),
                        _
                    ))
                ) =>
            {
                for id in ids {
                    if !map.contains_key(id) {
                        map.insert(*id, offset + *count);
                        *count += 1;
                    }
                }
            }
            Stmt::Expr(expr) | Stmt::Throw(expr) => collect_expr_locals(expr, map, count, offset),
            Stmt::Return(expr, _) => {
                if let Some(expr) = expr {
                    collect_expr_locals(expr, map, count, offset);
                }
            }
            Stmt::If {
                condition,
                then_branch,
                else_branch,
            } => {
                collect_expr_locals(condition, map, count, offset);
                collect_locals(then_branch, map, count, offset);
                if let Some(body) = else_branch {
                    collect_locals(body, map, count, offset);
                }
            }
            Stmt::While { condition, body } | Stmt::DoWhile { condition, body } => {
                collect_expr_locals(condition, map, count, offset);
                collect_locals(body, map, count, offset);
            }
            Stmt::For {
                init,
                condition,
                update,
                body,
            } => {
                if let Some(init) = init {
                    collect_locals(std::slice::from_ref(init.as_ref()), map, count, offset);
                }
                for expr in [condition, update].into_iter().flatten() {
                    collect_expr_locals(expr, map, count, offset);
                }
                collect_locals(body, map, count, offset);
            }
            Stmt::Labeled { body, .. } => {
                collect_locals(std::slice::from_ref(body.as_ref()), map, count, offset)
            }
            Stmt::Try {
                body,
                catch,
                finally,
                ..
            } => {
                collect_locals(body, map, count, offset);
                if let Some(catch) = catch {
                    if let Some((id, _)) = &catch.param {
                        if !map.contains_key(id) {
                            map.insert(*id, offset + *count);
                            *count += 1;
                        }
                    }
                    collect_locals(&catch.body, map, count, offset);
                }
                if let Some(body) = finally {
                    collect_locals(body, map, count, offset);
                }
            }
            Stmt::Switch {
                discriminant,
                cases,
                ..
            } => {
                collect_expr_locals(discriminant, map, count, offset);
                for case in cases {
                    if let Some(test) = &case.test {
                        collect_expr_locals(test, map, count, offset);
                    }
                    collect_locals(&case.body, map, count, offset);
                }
            }
            _ => {}
        }
    }
}

/// String-based sibling of `resolve_source_module_idx` for `Export::ReExport
/// { source }` / `Export::ExportAll { source }`, which carry only the module
/// specifier (no resolved path). Same suffix/stem matching as the fallback
/// branch above.
pub(super) fn resolve_module_idx_by_source(
    modules: &[(String, perry_hir::ir::Module)],
    source: &str,
) -> Option<usize> {
    let src = source
        .trim_start_matches("./")
        .trim_start_matches("../")
        .replace('\\', "/");
    // A directory specifier ("./core") resolves to its index module.
    let src_index = format!("{}/index", src);
    let mut best: Option<(usize, usize)> = None;
    for (i, (_, m)) in modules.iter().enumerate() {
        // Module names are project-relative paths with the platform's
        // separators ("engine\src\core\keys.ts" on Windows) — normalize.
        let mn = m.name.replace('\\', "/");
        let stem = mn
            .rsplit_once('.')
            .map(|(s, _)| s.to_string())
            .unwrap_or_else(|| mn.clone());
        let hit = stem == src
            || mn == src
            || stem.ends_with(&format!("/{}", src))
            || stem.ends_with(&format!("/{}", src_index))
            || stem == src_index;
        if hit {
            let n = mn.len();
            if best.map(|(_, bn)| n > bn).unwrap_or(true) {
                best = Some((i, n));
            }
        }
    }
    best.map(|(i, _)| i)
}

/// Is `name` part of module `m`'s own PUBLIC surface — i.e. does it appear
/// in an `export` declaration (named, re-export, exported function, or
/// exported object)? Used to gate the resolve_export_to_* fallbacks so they
/// never hand back a PRIVATE module-local: during `export *` recursion, a
/// private `foo` in an early source must not mask a real exported `foo` in a
/// later one. Non-recursive by design — `export *`-reachable names are
/// resolved by the explicit ExportAll traversal, not the fallback.
pub(super) fn module_exports_name(m: &perry_hir::ir::Module, name: &str) -> bool {
    for e in &m.exports {
        match e {
            perry_hir::ir::Export::Named { exported, .. }
            | perry_hir::ir::Export::ReExport { exported, .. } => {
                if exported == name {
                    return true;
                }
            }
            _ => {}
        }
    }
    m.exported_functions.iter().any(|(n, _)| n == name)
        || m.exported_objects.iter().any(|n| n == name)
}

/// The names a `import * as W from "mod"` namespace should expose: mod's own
/// named/re-exported/function/object exports, plus — recursively — every
/// name re-exported through `export * from "..."`. Deduped; depth-capped.
/// Replaces the old "register every module-level let" fallback, which leaked
/// private locals into the namespace object.
pub(super) fn collect_exported_names(
    modules: &[(String, perry_hir::ir::Module)],
    mod_idx: usize,
    depth: u32,
    out: &mut std::collections::BTreeSet<String>,
) {
    if depth == 0 {
        return;
    }
    let m = &modules[mod_idx].1;
    for e in &m.exports {
        match e {
            perry_hir::ir::Export::Named { exported, .. }
            | perry_hir::ir::Export::ReExport { exported, .. } => {
                out.insert(exported.clone());
            }
            perry_hir::ir::Export::ExportAll { source } => {
                if let Some(si) = resolve_module_idx_by_source(modules, source) {
                    if si != mod_idx {
                        // `export *` passes on every name but `default`.
                        let mut star = std::collections::BTreeSet::new();
                        collect_exported_names(modules, si, depth - 1, &mut star);
                        star.remove("default");
                        out.extend(star);
                    }
                }
            }
            // `export * as ns from "..."` binds the whole namespace under one
            // name; the namespace object itself is not a promoted let we can
            // resolve here, so expose the name (resolution is a no-op) rather
            // than recurse into the source's members.
            perry_hir::ir::Export::NamespaceReExport { name, .. } => {
                out.insert(name.clone());
            }
        }
    }
    // `exported_objects` also holds the local a `export { local as name }` renames, which
    // is not a public name of its own.
    let renamed = |n: &str| {
        m.exports
            .iter()
            .any(|e| matches!(e, perry_hir::ir::Export::Named { local, .. } if local == n))
    };
    let functions = m.exported_functions.iter().map(|(n, _)| n);
    for n in functions.chain(&m.exported_objects) {
        if !renamed(n) {
            out.insert(n.clone());
        }
    }
}

/// Resolve module `mod_idx`'s export `name` to a promoted-let wasm global,
/// following re-export chains: `Export::Named` whose local is itself an
/// import binding, `Export::ReExport { source, imported }`, and
/// `Export::ExportAll { source }` star re-exports. Depth-capped — a facade
/// index re-exporting from a sub-index re-exporting from the defining module
/// is the normal library shape (bloom's `Key` is three hops from a consumer).
pub(super) fn resolve_export_to_let(
    modules: &[(String, perry_hir::ir::Module)],
    src_let_names: &[std::collections::HashMap<String, u32>],
    name_to_idx: &std::collections::HashMap<&str, usize>,
    mod_idx: usize,
    name: &str,
    depth: u32,
) -> Option<u32> {
    if depth == 0 {
        return None;
    }
    let m = &modules[mod_idx].1;
    for export in &m.exports {
        match export {
            perry_hir::ir::Export::Named { local, exported } if exported == name => {
                if let Some(&g) = src_let_names[mod_idx].get(local.as_str()) {
                    return Some(g);
                }
                // The exported local may itself be an import binding
                // (`import { Key } from "./core"; export { Key };`).
                for import in &m.imports {
                    if import.type_only {
                        continue;
                    }
                    for spec in &import.specifiers {
                        if let perry_hir::ir::ImportSpecifier::Named {
                            imported,
                            local: il,
                        } = spec
                        {
                            if il == local {
                                if let Some(si) =
                                    resolve_source_module_idx(modules, import, name_to_idx)
                                {
                                    if let Some(g) = resolve_export_to_let(
                                        modules,
                                        src_let_names,
                                        name_to_idx,
                                        si,
                                        imported,
                                        depth - 1,
                                    ) {
                                        return Some(g);
                                    }
                                }
                            }
                        }
                    }
                }
            }
            perry_hir::ir::Export::ReExport {
                source,
                imported,
                exported,
            } if exported == name => {
                if let Some(si) = resolve_module_idx_by_source(modules, source) {
                    if let Some(g) = resolve_export_to_let(
                        modules,
                        src_let_names,
                        name_to_idx,
                        si,
                        imported,
                        depth - 1,
                    ) {
                        return Some(g);
                    }
                }
            }
            _ => {}
        }
    }
    // Star re-exports: the name isn't listed, try every `export * from`.
    for export in &m.exports {
        if let perry_hir::ir::Export::ExportAll { source } = export {
            if let Some(si) = resolve_module_idx_by_source(modules, source) {
                if si != mod_idx {
                    if let Some(g) = resolve_export_to_let(
                        modules,
                        src_let_names,
                        name_to_idx,
                        si,
                        name,
                        depth - 1,
                    ) {
                        return Some(g);
                    }
                }
            }
        }
    }
    // Fall-through: an export registered out-of-band (e.g. an exported
    // object-const) keeps its let by name — but ONLY if the name is actually
    // part of this module's public surface. Returning a private local here
    // would let it mask a genuine export of the same name in a later
    // `export *` source.
    if module_exports_name(m, name) {
        src_let_names[mod_idx].get(name).copied()
    } else {
        None
    }
}

/// Function twin of `resolve_export_to_let`: resolve module `mod_idx`'s
/// export `name` to a compiled function index, following the same re-export
/// shapes. `module_func_maps[i]` maps FuncId → wasm function index for
/// module i.
pub(super) fn resolve_export_to_func(
    modules: &[(String, perry_hir::ir::Module)],
    module_func_maps: &[std::collections::BTreeMap<perry_hir::types::FuncId, u32>],
    name_to_idx: &std::collections::HashMap<&str, usize>,
    mod_idx: usize,
    name: &str,
    depth: u32,
) -> Option<u32> {
    if depth == 0 {
        return None;
    }
    let m = &modules[mod_idx].1;
    let find_local_fn = |local: &str| -> Option<u32> {
        for f in &m.functions {
            if f.name == local {
                if let Some(&idx) = module_func_maps[mod_idx].get(&f.id) {
                    return Some(idx);
                }
            }
        }
        None
    };
    // exported_functions is the authoritative `export function foo` list.
    for (exp_name, fid) in &m.exported_functions {
        if exp_name == name {
            if let Some(&idx) = module_func_maps[mod_idx].get(fid) {
                return Some(idx);
            }
        }
    }
    for export in &m.exports {
        match export {
            perry_hir::ir::Export::Named { local, exported } if exported == name => {
                if let Some(idx) = find_local_fn(local) {
                    return Some(idx);
                }
                for import in &m.imports {
                    if import.type_only {
                        continue;
                    }
                    for spec in &import.specifiers {
                        if let perry_hir::ir::ImportSpecifier::Named {
                            imported,
                            local: il,
                        } = spec
                        {
                            if il == local {
                                if let Some(si) =
                                    resolve_source_module_idx(modules, import, name_to_idx)
                                {
                                    if let Some(idx) = resolve_export_to_func(
                                        modules,
                                        module_func_maps,
                                        name_to_idx,
                                        si,
                                        imported,
                                        depth - 1,
                                    ) {
                                        return Some(idx);
                                    }
                                }
                            }
                        }
                    }
                }
            }
            perry_hir::ir::Export::ReExport {
                source,
                imported,
                exported,
            } if exported == name => {
                if let Some(si) = resolve_module_idx_by_source(modules, source) {
                    if let Some(idx) = resolve_export_to_func(
                        modules,
                        module_func_maps,
                        name_to_idx,
                        si,
                        imported,
                        depth - 1,
                    ) {
                        return Some(idx);
                    }
                }
            }
            _ => {}
        }
    }
    for export in &m.exports {
        if let perry_hir::ir::Export::ExportAll { source } = export {
            if let Some(si) = resolve_module_idx_by_source(modules, source) {
                if si != mod_idx {
                    if let Some(idx) = resolve_export_to_func(
                        modules,
                        module_func_maps,
                        name_to_idx,
                        si,
                        name,
                        depth - 1,
                    ) {
                        return Some(idx);
                    }
                }
            }
        }
    }
    // Fall-through: an out-of-band exported function keeps its name — but
    // only if it's genuinely exported (see resolve_export_to_let).
    if module_exports_name(m, name) {
        find_local_fn(name)
    } else {
        None
    }
}

#[cfg(test)]
mod scoped_collection_tests {
    use super::*;

    fn capture(id: LocalId) -> Expr {
        Expr::ScopedTemp {
            id,
            value: Box::new(Expr::Number(1.0)),
            body: Box::new(Expr::LocalGet(id)),
        }
    }

    #[test]
    fn parameter_default_capture_preserves_parameter_slots() {
        let param = Param {
            byte_offset: 0,
            id: 2,
            name: "arg".into(),
            ty: perry_hir::types::Type::Any,
            default: Some(capture(3)),
            decorators: vec![],
            is_rest: false,
            arguments_object: None,
        };
        let mut map = BTreeMap::from([(2, 0)]);
        let mut count = 0;
        collect_param_locals(&[param], &mut map, &mut count, 1);
        assert_eq!(map, BTreeMap::from([(2, 0), (3, 1)]));
        assert_eq!(count, 1);
    }

    #[test]
    fn closure_captures_belong_to_the_closure_activation() {
        let ast =
            perry_parser::parse_typescript("const closure = () => get()?.value;", "scoped.ts")
                .unwrap();
        let module = perry_hir::lower::lower_module(&ast, "scoped", "scoped.ts").unwrap();
        let mut map = BTreeMap::new();
        let mut count = 0;
        collect_locals(&module.init, &mut map, &mut count, 0);
        // The declaration belongs here; the closure's ScopedTemp does not.
        assert_eq!(count, 1);
        assert_eq!(map.len(), 1);
    }
}
