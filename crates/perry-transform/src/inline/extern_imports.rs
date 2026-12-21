//! Imports synthesized for cross-module method candidates (#11244).
//!
//! A method harvested from an earlier-compiled module may read names that
//! module imports (`Expr::ExternFuncRef`). When such a body is inlined into a
//! destination module, the destination needs its own `Import` for each of
//! those names so codegen can resolve the reference.
//!
//! Every synthesized import is an ordinary static import, and the driver turns
//! each one into a module-init dependency. So the import must exist only when
//! a body that needs it was actually inlined here. Queuing it for every
//! admitted candidate, before any call site had chosen one, gave modules init
//! edges to code they never run: a module reachable only through a lazy
//! `import()` initialized at startup, and inside an import cycle a module was
//! re-entered before its exports were populated (mongodb's
//! `import { MongoClient } from "mongodb"`).
//!
//! Callers queue candidate requirements with [`PendingExternImports::queue`]
//! and, once every inlining phase has run, call
//! [`PendingExternImports::apply`], which keeps only the names the module's
//! bodies now reference.

use perry_hir::walker::walk_expr_children;
use perry_hir::{Expr, Function, Module, Stmt};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use super::MethodCandidate;

/// The resolved path identifies the module for linking and whole-program
/// facts. A package specifier also selects the native-library manifest for
/// export validation and FFI routing. A relative path belongs to the old
/// importer, so only its resolved path travels with the body.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ImportOrigin {
    pub resolved_path: String,
    package: Option<String>,
}

impl ImportOrigin {
    pub fn new(source: &str, path: &str) -> Self {
        Self {
            resolved_path: path.to_owned(),
            package: Self::package(source).map(str::to_owned),
        }
    }

    fn package(source: &str) -> Option<&str> {
        (!source.starts_with(['.', '/'])).then_some(source)
    }

    pub(super) fn source(&self) -> &str {
        self.package.as_deref().unwrap_or(&self.resolved_path)
    }

    pub(super) fn matches(&self, import: &perry_hir::Import) -> bool {
        import.resolved_path.as_deref() == Some(&self.resolved_path)
            && Self::package(&import.source) == self.package.as_deref()
    }
}

/// What each import name means in a destination module and in the method bodies
/// offered to it. An `ExternFuncRef` is resolved by its name alone, so a name
/// can stand for one binding only: the `K` a body reads from `/a.ts` is not the
/// `K` its new module imports from `/b.ts`. A name that means something else in
/// the destination, or in another body offered to it, gets a name of its own.
pub(crate) struct DestinationNames {
    /// Name -> the `(origin, imported name)` pairs it stands for.
    bound: HashMap<String, BTreeSet<(ImportOrigin, String)>>,
    /// The bindings the destination itself imports under the name required.
    own: HashSet<(String, ImportOrigin)>,
}

impl DestinationNames {
    pub(crate) fn new(
        module: &Module,
        candidates: &HashMap<(String, String), MethodCandidate>,
    ) -> Self {
        let mut names = Self {
            bound: HashMap::new(),
            own: HashSet::new(),
        };
        for import in &module.imports {
            let path = import.resolved_path.as_deref().unwrap_or(&import.source);
            let origin = ImportOrigin::new(&import.source, path);
            for specifier in &import.specifiers {
                let (local, imported) = match specifier {
                    perry_hir::ImportSpecifier::Named { imported, local } => {
                        (local, imported.as_str())
                    }
                    perry_hir::ImportSpecifier::Default { local } => (local, "default"),
                    perry_hir::ImportSpecifier::Namespace { local } => (local, "*"),
                };
                names.bind(local, &origin, imported);
                if local == imported && !import.type_only && !import.runtime_erased {
                    names.own.insert((local.clone(), origin.clone()));
                }
            }
        }
        for candidate in candidates.values() {
            for (name, origin) in &candidate.required_extern_imports {
                names.bind(name, origin, name);
            }
        }
        names
    }

    fn bind(&mut self, name: &str, origin: &ImportOrigin, imported: &str) {
        self.bound
            .entry(name.to_string())
            .or_default()
            .insert((origin.clone(), imported.to_string()));
    }

    /// The name `name` of `origin` goes by in the destination, and whether the
    /// destination needs a new import for it.
    pub(crate) fn local_for(&self, name: &str, origin: &ImportOrigin) -> (String, bool) {
        if self.own.contains(&(name.to_string(), origin.clone())) {
            return (name.to_string(), false);
        }
        let local = match self.bound.get(name) {
            Some(meanings) if meanings.len() > 1 => {
                let this = (origin.clone(), name.to_string());
                let index = meanings.iter().position(|m| *m == this).unwrap_or(0);
                format!("__perry_xmod_{name}_{index}")
            }
            _ => name.to_string(),
        };
        (local, true)
    }
}

/// `(local, imported)` names requested by admitted method candidates, grouped
/// by import origin.
#[derive(Default)]
pub(crate) struct PendingExternImports {
    by_origin: BTreeMap<ImportOrigin, BTreeSet<(String, String)>>,
}

impl PendingExternImports {
    pub(crate) fn queue(&mut self, local: &str, imported: &str, origin: &ImportOrigin) {
        self.by_origin
            .entry(origin.clone())
            .or_default()
            .insert((local.to_string(), imported.to_string()));
    }

    /// Add an import for every queued name that some body in `module` now
    /// references. A queued name nothing references belongs to a candidate
    /// no call site inlined, and adding it would only create an init edge.
    pub(crate) fn apply(self, module: &mut Module) {
        if self.by_origin.is_empty() {
            return;
        }
        let referenced = extern_func_ref_names(module);
        for (origin, names) in self.by_origin {
            let names: Vec<(String, String)> = names
                .into_iter()
                .filter(|(local, _)| referenced.contains(local))
                .collect();
            if names.is_empty() {
                continue;
            }
            add_named_imports(module, origin, names);
        }
    }
}

/// Append `names`, as `(local, imported)`, to the destination's import
/// of `origin`, creating that import if the module has none.
fn add_named_imports(module: &mut Module, origin: ImportOrigin, names: Vec<(String, String)>) {
    let existing_idx = module
        .imports
        .iter()
        .position(|imp| !imp.type_only && !imp.runtime_erased && origin.matches(imp));
    match existing_idx {
        Some(idx) => {
            for (name, imported) in names {
                let already = module.imports[idx].specifiers.iter().any(|s| {
                    matches!(s, perry_hir::ImportSpecifier::Named { local, .. } if local == &name)
                });
                if !already {
                    module.imports[idx]
                        .specifiers
                        .push(perry_hir::ImportSpecifier::Named {
                            imported,
                            local: name,
                        });
                }
            }
        }
        None => {
            // `is_deferred_require`: the import exists only to bind the name
            // for codegen, so it must not be an init edge either. Every
            // consumer of the flag is init ordering (`init_order.rs`, the
            // per-module `__init` deps in `run_pipeline.rs`); codegen binds
            // the name the same way. No edge is lost: the inlined body runs
            // where the source method would have, on an exact `new C()`
            // receiver, so C's module has already initialized -- and it
            // imports this path itself. Source order is Node's order, and a
            // synthesized edge could only add to it.
            module.imports.push(perry_hir::Import {
                source: origin.source().to_owned(),
                specifiers: names
                    .into_iter()
                    .map(|(local, imported)| perry_hir::ImportSpecifier::Named { imported, local })
                    .collect(),
                is_native: false,
                module_kind: perry_hir::ModuleKind::NativeCompiled,
                resolved_path: Some(origin.resolved_path),
                type_only: false,
                runtime_erased: false,
                is_dynamic: false,
                is_deferred: false,
                is_dynamic_target: false,
                is_deferred_require: true,
                is_adopted_require: false,
            });
        }
    }
}

/// Every `ExternFuncRef` name in the module's executable bodies, including
/// closure bodies. This is a superset of the places the inliner writes
/// (init, functions, class methods), so a name an inlined body introduced is
/// always found.
pub(crate) fn extern_func_ref_names(module: &Module) -> HashSet<String> {
    let mut out = HashSet::new();
    visit_stmts(&module.init, &mut out);
    for function in &module.functions {
        visit_function(function, &mut out);
    }
    for class in &module.classes {
        if let Some(expr) = &class.extends_expr {
            visit_expr(expr, &mut out);
        }
        if let Some(ctor) = &class.constructor {
            visit_function(ctor, &mut out);
        }
        for function in class.methods.iter().chain(&class.static_methods) {
            visit_function(function, &mut out);
        }
        for (_, function) in class.getters.iter().chain(&class.setters) {
            visit_function(function, &mut out);
        }
        for field in class.fields.iter().chain(&class.static_fields) {
            if let Some(expr) = &field.key_expr {
                visit_expr(expr, &mut out);
            }
            if let Some(expr) = &field.init {
                visit_expr(expr, &mut out);
            }
        }
    }
    out
}

fn visit_function(function: &Function, out: &mut HashSet<String>) {
    for param in &function.params {
        if let Some(default) = &param.default {
            visit_expr(default, out);
        }
    }
    visit_stmts(&function.body, out);
}

fn visit_expr(expr: &Expr, out: &mut HashSet<String>) {
    match expr {
        Expr::ExternFuncRef { name, .. } => {
            out.insert(name.clone());
        }
        // `walk_expr_children` visits a closure's param defaults but not its
        // statement body.
        Expr::Closure { body, .. } => visit_stmts(body, out),
        _ => {}
    }
    walk_expr_children(expr, &mut |child| visit_expr(child, out));
}

fn visit_stmts(stmts: &[Stmt], out: &mut HashSet<String>) {
    for stmt in stmts {
        visit_stmt(stmt, out);
    }
}

fn visit_stmt(stmt: &Stmt, out: &mut HashSet<String>) {
    match stmt {
        Stmt::Let { init, .. } => {
            if let Some(expr) = init {
                visit_expr(expr, out);
            }
        }
        Stmt::Expr(expr) | Stmt::Throw(expr) | Stmt::Return(Some(expr), _) => visit_expr(expr, out),
        Stmt::Return(None, _) | Stmt::Break | Stmt::Continue => {}
        Stmt::LabeledBreak(_) | Stmt::LabeledContinue(_) => {}
        Stmt::If {
            condition,
            then_branch,
            else_branch,
        } => {
            visit_expr(condition, out);
            visit_stmts(then_branch, out);
            if let Some(else_branch) = else_branch {
                visit_stmts(else_branch, out);
            }
        }
        Stmt::While { condition, body } | Stmt::DoWhile { body, condition } => {
            visit_expr(condition, out);
            visit_stmts(body, out);
        }
        Stmt::For {
            init,
            condition,
            update,
            body,
        } => {
            if let Some(init) = init {
                visit_stmt(init, out);
            }
            if let Some(condition) = condition {
                visit_expr(condition, out);
            }
            if let Some(update) = update {
                visit_expr(update, out);
            }
            visit_stmts(body, out);
        }
        Stmt::Switch {
            discriminant,
            cases,
            ..
        } => {
            visit_expr(discriminant, out);
            for case in cases {
                if let Some(test) = &case.test {
                    visit_expr(test, out);
                }
                visit_stmts(&case.body, out);
            }
        }
        Stmt::Try {
            body,
            catch,
            finally,
            ..
        } => {
            visit_stmts(body, out);
            if let Some(catch) = catch {
                visit_stmts(&catch.body, out);
            }
            if let Some(finally) = finally {
                visit_stmts(finally, out);
            }
        }
        Stmt::Labeled { body, .. } => visit_stmt(body, out),
        Stmt::PreallocateBoxes(_) | Stmt::PreallocateTdzBoxes(_) | Stmt::ReleaseBoxes(_) => {}
    }
}
