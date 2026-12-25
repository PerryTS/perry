use super::super::cjs_wrap::{is_commonjs_file, module_exports_is_opaque};
use super::CompilationContext;
use anyhow::{bail, Result};
use perry_hir::walker::walk_expr_children;
use perry_hir::{
    Class, Decorator, Export, Expr, Function, ImportSpecifier, Module, ModuleKind, Stmt, TypeExport,
};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

/// What `ResolveExport` (ECMA-262 16.2.1.7.2.2) finds for one export name.
#[derive(Clone, PartialEq, Eq)]
enum Availability {
    /// The export binds a value. `Some` names the binding (the declaring
    /// module and its local name, or a module's namespace object) when the
    /// export resolves to a declaration perry can see; `None` when it ends in
    /// an imported binding, whose identity this check does not follow.
    Present(Option<(PathBuf, String)>),
    /// The export resolves only to an interface or type alias: a TypeScript
    /// importer's specifier for it binds nothing.
    TypeOnly,
    Absent,
    /// Two `export *` entries resolve the name to different bindings: the
    /// name is not exported, and importing it is a SyntaxError.
    Ambiguous,
    // Builtin/runtime-backed exports have no complete HIR export list.
    Unknown,
}

/// Which exports a lookup may land on.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Space {
    /// What the final (demand-pruned) graph binds at run time: a value
    /// binding, or a type reported as such. A CommonJS module's named exports
    /// are its wrap's, as prepared for the importers' demand.
    Value,
    /// Module linking over the whole first-walk graph (`enforce_link`): as
    /// `Value`, but a CommonJS module has no static export list (Node takes
    /// its named exports from a lexer at load time), so a name it lacks is
    /// Unknown.
    Link,
    /// What tsc sees as well, for a TypeScript importer: exports TypeScript
    /// erases count as types, and a module whose type exports perry cannot
    /// read (JavaScript typed by a `.d.ts` sidecar, a declaration file,
    /// CommonJS, `export =`) is Unknown.
    Type,
}

fn availability(
    ctx: &mut CompilationContext,
    path: &Path,
    name: &str,
    seen: &mut HashSet<(PathBuf, String)>,
) -> Availability {
    resolve_export(ctx, path, name, Space::Value, seen)
}

/// Fold one more finding into a lookup's running result: Unknown outranks
/// TypeOnly, which outranks Absent. Present and Ambiguous end the lookup.
fn merge(result: &mut Availability, found: Availability) {
    match found {
        Availability::Unknown => *result = Availability::Unknown,
        Availability::TypeOnly if *result == Availability::Absent => *result = found,
        _ => {}
    }
}

/// `ResolveExport(name)` of the compiled module at `path`: local and indirect
/// exports first, then every `export *`, which must agree on one binding.
/// `seen` is the spec's resolveSet: a request already on it is circular and
/// resolves to nothing.
fn resolve_export(
    ctx: &mut CompilationContext,
    path: &Path,
    name: &str,
    space: Space,
    seen: &mut HashSet<(PathBuf, String)>,
) -> Availability {
    if !seen.insert((path.to_path_buf(), name.to_owned())) {
        return Availability::Absent;
    }
    let Some(module) = ctx.native_modules.get(path) else {
        return Availability::Unknown;
    };
    let exports = module.exports.clone();
    let mut result = Availability::Absent;
    for export in &exports {
        match export {
            Export::Named { local, exported } if exported == name => {
                let module = &ctx.native_modules[path];
                if module.is_type_only_export_binding(local) {
                    merge(&mut result, Availability::TypeOnly);
                    continue;
                }
                let imported_binding = module.imports.iter().any(|import| {
                    !import.type_only
                        && import.specifiers.iter().any(|specifier| match specifier {
                            ImportSpecifier::Named { local: l, .. }
                            | ImportSpecifier::Default { local: l }
                            | ImportSpecifier::Namespace { local: l } => l == local,
                        })
                });
                return Availability::Present(
                    (!imported_binding).then(|| (path.to_path_buf(), local.clone())),
                );
            }
            Export::NamespaceReExport {
                source,
                name: exported,
            } if exported == name => {
                let target = match super::super::cached_resolve_import(source, path, ctx) {
                    Some((target, ModuleKind::NativeCompiled)) => Some(target),
                    _ => None,
                };
                return Availability::Present(target.map(|t| (t, "*namespace*".to_owned())));
            }
            Export::ReExport {
                source,
                imported,
                exported,
            } if exported == name => match follow(ctx, path, source, imported, space, seen) {
                found @ (Availability::Present(_) | Availability::Ambiguous) => return found,
                found => merge(&mut result, found),
            },
            _ => {}
        }
    }
    if name != "default" {
        let mut star: Option<Option<(PathBuf, String)>> = None;
        for export in &exports {
            let Export::ExportAll { source } = export else {
                continue;
            };
            match follow(ctx, path, source, name, space, seen) {
                Availability::Ambiguous => return Availability::Ambiguous,
                Availability::Present(binding) => match &star {
                    None => star = Some(binding),
                    Some(Some(first)) if binding.as_ref().is_some_and(|b| b != first) => {
                        return Availability::Ambiguous
                    }
                    // Agreeing, or one side's identity unknown: not proven ambiguous.
                    Some(_) => {}
                },
                found => merge(&mut result, found),
            }
        }
        if let Some(binding) = star {
            return Availability::Present(binding);
        }
    }
    if space != Space::Value && result == Availability::Absent {
        let module = &ctx.native_modules[path];
        if module.is_commonjs_wrap() {
            return Availability::Unknown;
        }
        if space == Space::Link {
            return result;
        }
        if !is_typescript_importer(path) || is_declaration_file(path) {
            return Availability::Unknown;
        }
        for entry in module.type_exports.clone() {
            match entry {
                TypeExport::Name { exported } if exported == name => return Availability::TypeOnly,
                TypeExport::From {
                    source,
                    imported,
                    exported,
                } if exported == name => match follow(ctx, path, &source, &imported, space, seen) {
                    found @ (Availability::Present(_) | Availability::Ambiguous) => return found,
                    found => merge(&mut result, found),
                },
                TypeExport::Assignment => return Availability::Unknown,
                _ => {}
            }
        }
        if augmented(ctx, path, name) {
            return Availability::TypeOnly;
        }
    }
    result
}

/// Whether a module augmentation anywhere in the program (`declare module
/// "source" { ... }` whose `source` resolves to `path`) declares `name`:
/// tsc merges it into that module's exports.
fn augmented(ctx: &mut CompilationContext, path: &Path, name: &str) -> bool {
    let candidates: Vec<(PathBuf, String)> = ctx
        .native_modules
        .iter()
        .flat_map(|(declaring, module)| {
            module
                .type_augmentations
                .iter()
                .filter(|augmentation| augmentation.names.iter().any(|n| n == name))
                .map(move |augmentation| (declaring.clone(), augmentation.source.clone()))
        })
        .collect();
    candidates.into_iter().any(|(declaring, source)| {
        matches!(
            super::super::cached_resolve_import(&source, &declaring, ctx),
            Some((target, _)) if target == path
        )
    })
}

/// `ResolveExport(name)` of the module `source` names from `path`; a target
/// that is not compiled from source (builtin, native, unresolved) is Unknown.
fn follow(
    ctx: &mut CompilationContext,
    path: &Path,
    source: &str,
    name: &str,
    space: Space,
    seen: &mut HashSet<(PathBuf, String)>,
) -> Availability {
    match super::super::cached_resolve_import(source, path, ctx) {
        Some((target, ModuleKind::NativeCompiled)) => {
            resolve_export(ctx, &target, name, space, seen)
        }
        _ => Availability::Unknown,
    }
}

/// `x.d.ts` / `x.d.mts` / `x.d.cts`: declarations only, read by tsc alone.
fn is_declaration_file(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| {
            [".d.ts", ".d.mts", ".d.cts"]
                .iter()
                .any(|ext| name.ends_with(ext))
        })
}

/// `Module::locally_redeclared_imports`: a TypeScript import that a local
/// declaration repeats is the early SyntaxError only when it binds, that is
/// when the export it resolves to has a value meaning. An interface or type
/// alias binds nothing and merges with the local declaration, as tsc emits it
/// (`function Symbol` beside `import { Symbol }` in TypeScript's own
/// `utilities.ts`). An export perry cannot see (a builtin, a package without
/// HIR) is not proven to bind, so tsc-accepted input keeps compiling.
fn enforce_import_redeclarations(ctx: &mut CompilationContext) -> Result<()> {
    let mut edges = Vec::new();
    for (importer, module) in &ctx.native_modules {
        for local in &module.locally_redeclared_imports {
            for import in &module.imports {
                let Some(target) = &import.resolved_path else {
                    continue;
                };
                if import.type_only || import.module_kind != ModuleKind::NativeCompiled {
                    continue;
                }
                for specifier in &import.specifiers {
                    let imported = match specifier {
                        ImportSpecifier::Named { imported, local: l } if l == local => imported,
                        ImportSpecifier::Default { local: l } if l == local => "default",
                        _ => continue,
                    };
                    edges.push((
                        importer.clone(),
                        PathBuf::from(target),
                        imported.to_owned(),
                        local.clone(),
                    ));
                }
            }
        }
    }
    edges.sort();
    for (importer, target, imported, local) in edges {
        if matches!(
            availability(ctx, &target, &imported, &mut HashSet::new()),
            Availability::Present(_)
        ) {
            bail!(
                "SyntaxError: Identifier '{}' has already been declared (in {})",
                local,
                importer.display()
            );
        }
    }
    Ok(())
}

/// TypeScript elides an import specifier whose binding is never used as a
/// value: `import { type T }`, and just as often `import { Options }` where
/// `Options` is an interface, a type re-exported through `export type { .. }`,
/// or a name that exists only in a JavaScript package's `.d.ts` sidecar. None
/// of those has a runtime export for this check to find, and none of them
/// reaches the linker, so a TypeScript importer is only held to the names it
/// reads as values. JavaScript importers keep Node's static-ESM rule: every
/// named specifier must resolve, used or not.
fn is_typescript_importer(path: &Path) -> bool {
    perry_hir::is_typescript_source(path)
}

/// A user module's static named/default import of a bare package that did
/// not resolve, whose binding the module reads as a value. Perry has nothing to
/// bind it to: codegen emitted an extern reference named after the LOCAL
/// binding, and the program failed in the linker on `_nanoid` / `_uuidv4` /
/// `_fastify` with no mention of the missing package (#11576). Node fails the
/// same program at load time with ERR_MODULE_NOT_FOUND, so a compile error is
/// the faithful answer. Deliberately narrow:
///
/// * only bare package specifiers — relative paths, `node:`/builtin names
///   (runtime-backed or not), and Perry's own `perry/*` modules keep today's
///   behaviour;
/// * only importers outside `node_modules`, and never CJS-wrapped
///   `require()`s: packages routinely `require` optional peers inside a
///   `try` (`debug` → `supports-color`), which must stay non-fatal;
/// * only bindings the module CALLS or CONSTRUCTS directly (see
///   [`called_or_constructed_import_names`]). A property read on an unresolved
///   binding still warns and continues, and a type-only use of an
///   uninstalled `@types`-style import still compiles.
fn enforce_resolved_bare_imports(ctx: &CompilationContext) -> Result<()> {
    let mut missing = Vec::new();
    for (importer, module) in &ctx.native_modules {
        if importer
            .components()
            .any(|component| component.as_os_str() == "node_modules")
        {
            continue;
        }
        let mut referenced: Option<HashSet<String>> = None;
        for import in &module.imports {
            if import.resolved_path.is_some()
                || import.is_native
                || import.type_only
                || import.runtime_erased
                || import.is_dynamic
                || import.is_adopted_require
                || !is_bare_package_specifier(&import.source)
            {
                continue;
            }
            for specifier in &import.specifiers {
                let local = match specifier {
                    ImportSpecifier::Named { local, .. } | ImportSpecifier::Default { local } => {
                        local
                    }
                    // Namespace imports already hard-error at collection (#629).
                    ImportSpecifier::Namespace { .. } => continue,
                };
                if referenced
                    .get_or_insert_with(|| called_or_constructed_import_names(module))
                    .contains(local)
                {
                    missing.push((importer.clone(), import.source.clone(), local.clone()));
                }
            }
        }
    }
    missing.sort();
    missing.dedup();
    if let Some((importer, source, _)) = missing.first().cloned() {
        let package = package_name(&source);
        // Every binding from the SAME package in the same importer, so the
        // message names all of them (`uuidv4` and `nanoid` in one snippet).
        let locals: Vec<String> = missing
            .iter()
            .filter(|(i, s, _)| *i == importer && package_name(s) == package)
            .map(|(_, _, local)| format!("'{local}'"))
            .collect();
        let others: Vec<&str> = {
            let mut v: Vec<&str> = missing
                .iter()
                .map(|(_, s, _)| package_name(s))
                .filter(|p| *p != package)
                .collect();
            v.sort_unstable();
            v.dedup();
            v
        };
        let also = if others.is_empty() {
            String::new()
        } else {
            format!("\nAlso not installed: {}.", others.join(", "))
        };
        bail!(
            "Cannot find package '{package}' imported from {} (binding {} of `import ... from \"{source}\"`).\n\
             Perry compiles npm packages from their installed source, and '{package}' is not installed \
             in any node_modules directory above the importer. Install it (e.g. `npm install {package}`) \
             and compile again.{also}",
            importer.display(),
            locals.join(", ")
        );
    }
    Ok(())
}

/// `lodash` / `@scope/pkg` / `pkg/sub/path`, but not `./x`, `/abs`, `node:fs`,
/// a Node builtin name, `perry/ui`, or a URL-like specifier.
fn is_bare_package_specifier(source: &str) -> bool {
    if source.is_empty()
        || source.starts_with('.')
        || source.starts_with('/')
        || source.starts_with('#')
        || source.contains(':')
        || source == "perry"
        || source.starts_with("perry/")
    {
        return false;
    }
    let name = package_name(source);
    !perry_hir::is_node_builtin_module(name) && !perry_hir::is_node_builtin_module(source)
}

/// The package part of a bare specifier: `@scope/pkg/sub` → `@scope/pkg`,
/// `pkg/sub` → `pkg`.
fn package_name(source: &str) -> &str {
    let mut parts = source.splitn(3, '/');
    let first = parts.next().unwrap_or(source);
    if first.starts_with('@') {
        match parts.next() {
            Some(second) => &source[..first.len() + 1 + second.len()],
            None => source,
        }
    } else {
        first
    }
}

/// Reject statically absent named exports while module/source context is still
/// available, instead of inventing a perry_fn symbol that fails in the linker.
pub(super) fn enforce(ctx: &mut CompilationContext) -> Result<()> {
    enforce_resolved_bare_imports(ctx)?;
    enforce_import_redeclarations(ctx)?;
    for edge in static_named_edges(ctx) {
        check_edge(ctx, edge, Space::Value)?;
    }
    Ok(())
}

/// ECMA-262 module linking (InitializeEnvironment → ResolveExport) for every
/// static named import, run on the first collection walk's graph, before
/// export demand drops the specifiers no kept code reads: an import whose
/// name the module does not export, or exports ambiguously through `export
/// *`, is a SyntaxError whether or not the binding is ever used. A
/// TypeScript importer is held to tsc's rule instead (TS2305), which also
/// accepts a name exported only as a type (`Space::Type`). Imports the
/// CommonJS transforms synthesized from `require` are run-time lookups, and
/// a CommonJS target has no static export list (`Space::Link`).
pub(super) fn enforce_link(ctx: &mut CompilationContext) -> Result<()> {
    for (edge, space) in link_edges(ctx) {
        check_edge(ctx, edge, space)?;
    }
    Ok(())
}

/// Fail an import whose name `space` finds absent or ambiguous.
fn check_edge(
    ctx: &mut CompilationContext,
    (importer, source, target, name, local): (PathBuf, String, String, String, String),
    space: Space,
) -> Result<()> {
    let found = resolve_export(ctx, Path::new(&target), &name, space, &mut HashSet::new());
    if found == Availability::Ambiguous {
        bail!(
            "SyntaxError: The requested module '{}' contains conflicting star exports for name '{}' \
             (imported as '{}' in {}). Resolved module: {}.",
            source,
            name,
            local,
            import_site(&importer, &source, &local),
            target
        );
    }
    if found != Availability::Absent {
        return Ok(());
    }
    // Ambient native-library declarations have no executable HIR export.
    // The later import router binds manifest symbols (including ergonomic
    // aliases), rejects ambiguous aliases, and prefers real TS wrappers.
    // Let that router validate only names actually backed by this import's
    // manifest; unrelated missing exports must still fail here.
    let manifest_backed = ctx.native_libraries.iter().any(|library| {
        library.module == source
            && library.functions.iter().any(|function| {
                function.name == name
                    || super::super::resolve::ergonomic_export_alias(
                        &library.module,
                        &function.name,
                    )
                    .as_deref()
                        == Some(name.as_str())
            })
    });
    if manifest_backed {
        return Ok(());
    }
    let target_path = Path::new(&target);
    let is_native_class = ctx.native_files.contains_key(target_path)
        && ctx.native_modules.get(target_path).is_some_and(|module| {
            module
                .type_exports
                .iter()
                .any(|export| matches!(export, TypeExport::Name { exported } if *exported == name))
        });
    if is_native_class {
        bail!(
            "`{name}` is a class of a native file, which regular code can only use as a type \
             (imported as '{local}' in {}). Export a function from {target} that creates the object.",
            import_site(&importer, &source, &local)
        );
    }
    bail!(
        "The requested module '{}' does not provide an export named '{}' \
         (imported as '{}' in {}). Resolved module: {}. \
         For CommonJS properties not exposed as named exports, use a default import and read the property from it.",
        source, name, local, import_site(&importer, &source, &local), target
    );
}

/// `importer:line` of the import of `local` from `source`: the first line
/// naming both, else the import statement's line, else the importer alone.
fn import_site(importer: &Path, source: &str, local: &str) -> String {
    let Ok(text) = std::fs::read_to_string(importer) else {
        return importer.display().to_string();
    };
    let quoted = [format!("\"{source}\""), format!("'{source}'")];
    let names_local = |line: &str| {
        line.match_indices(local).any(|(at, _)| {
            let word = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
            !line[..at].chars().next_back().is_some_and(word)
                && !line[at + local.len()..].chars().next().is_some_and(word)
        })
    };
    let line = text
        .lines()
        .position(|line| quoted.iter().any(|q| line.contains(q.as_str())) && names_local(line))
        .map(|index| index + 1)
        .or_else(|| super::super::collect_modules::import_line(&text, source));
    match line {
        Some(line) => format!("{}:{}", importer.display(), line),
        None => importer.display().to_string(),
    }
}

/// The program-wide names importers ask of a CommonJS module whose
/// `module.exports` value its source does not spell out, and that the
/// module does not otherwise export (see
/// `CompilationContext::cjs_demanded_exports`). Grows the current set.
pub(super) fn opaque_cjs_demand(
    ctx: &mut CompilationContext,
) -> BTreeMap<PathBuf, BTreeSet<String>> {
    let mut demand = ctx.cjs_demanded_exports.clone();
    let mut opaque: HashMap<PathBuf, bool> = HashMap::new();
    for (_, _, target, name, _) in static_named_edges(ctx) {
        let target = PathBuf::from(target);
        if availability(ctx, &target, &name, &mut HashSet::new()) != Availability::Absent {
            continue;
        }
        let is_opaque = *opaque.entry(target.clone()).or_insert_with(|| {
            std::fs::read_to_string(&target).is_ok_and(|source| {
                is_commonjs_file(&source, &target) && module_exports_is_opaque(&source)
            })
        });
        if is_opaque {
            demand.entry(target).or_default().insert(name);
        }
    }
    demand
}

/// Every value-bearing static named import between compiled modules, sorted:
/// `(importer, specifier, resolved target, imported name, local name)`.
fn static_named_edges(ctx: &CompilationContext) -> Vec<(PathBuf, String, String, String, String)> {
    let mut edges = Vec::new();
    let mut value_refs: HashMap<PathBuf, HashSet<String>> = HashMap::new();
    for (importer, module) in &ctx.native_modules {
        for import in &module.imports {
            if import.type_only
                || import.runtime_erased
                || import.is_dynamic
                || import.is_native
                || import.is_adopted_require
                || import.module_kind != ModuleKind::NativeCompiled
            {
                continue;
            }
            let Some(target) = &import.resolved_path else {
                continue;
            };
            for specifier in &import.specifiers {
                if let ImportSpecifier::Named { imported, local } = specifier {
                    if is_typescript_importer(importer)
                        && !value_refs
                            .entry(importer.clone())
                            .or_insert_with(|| value_reference_names(module))
                            .contains(local)
                    {
                        continue;
                    }
                    edges.push((
                        importer.clone(),
                        import.source.clone(),
                        target.clone(),
                        imported.clone(),
                        local.clone(),
                    ));
                }
            }
        }
    }
    edges.sort();
    edges
}

/// Every static named import between compiled modules of the walked graph,
/// sorted, with the space it resolves in: a TypeScript importer's in
/// `Space::Type` (including `import type` and `import { type X }`, which tsc
/// checks too), a JavaScript importer's in `Space::Link`. Same tuple shape as
/// `static_named_edges`. A CommonJS-wrapped importer is skipped: its imports
/// are the wrap's `require` calls, looked up when they run.
fn link_edges(ctx: &CompilationContext) -> Vec<((PathBuf, String, String, String, String), Space)> {
    let mut edges = Vec::new();
    for (importer, module) in &ctx.native_modules {
        if module.is_commonjs_wrap() {
            continue;
        }
        let typescript = is_typescript_importer(importer);
        for import in &module.imports {
            if import.is_dynamic
                || import.is_native
                || import.is_adopted_require
                || import.is_deferred_require
                || import.module_kind != ModuleKind::NativeCompiled
                || (!typescript && (import.type_only || import.runtime_erased))
            {
                continue;
            }
            let Some(target) = &import.resolved_path else {
                continue;
            };
            for specifier in &import.specifiers {
                let ImportSpecifier::Named { imported, local } = specifier else {
                    continue;
                };
                if local.starts_with("_lazyreq_")
                    || local.starts_with("__perry_static_require_")
                    || local.starts_with("__perry_cjs_rec_")
                {
                    continue;
                }
                let space = if typescript { Space::Type } else { Space::Link };
                edges.push((
                    (
                        importer.clone(),
                        import.source.clone(),
                        target.clone(),
                        imported.clone(),
                        local.clone(),
                    ),
                    space,
                ));
            }
        }
    }
    edges.sort_by(|a, b| a.0.cmp(&b.0));
    edges
}

/// Names that `module`'s executable code reads as runtime bindings: imported
/// functions/values (`ExternFuncRef`) and the class/enum-name forms lowering
/// uses for imported classes. Type annotations live in `Type`, never in an
/// `Expr`, so a type-position-only import never appears here. A reference
/// form missing from this list only means that import is not pre-checked and
/// falls back to the linker, never that a valid program is rejected.
pub(in crate::commands::compile) fn value_reference_names(module: &Module) -> HashSet<String> {
    collect_refs(module).values
}

/// Imported bindings `module` CALLS (`nanoid()`, `uuidv4()`) or CONSTRUCTS
/// (`new Simple()`) directly. A call lowers to an extern symbol named after the
/// local binding, so an unresolved one fails in the linker (#11576). A `new`
/// links instead: it builds a plain object whose every member reads `undefined`.
/// A name the module also declares as a class is dropped, because `Expr::New`
/// carries the name alone and a `new` on a local class shadowing the import
/// reaches the same shape.
fn called_or_constructed_import_names(module: &Module) -> HashSet<String> {
    let mut names = collect_refs(module).called_or_constructed;
    for class in &module.classes {
        names.remove(&class.name);
    }
    names
}

#[derive(Default)]
struct Refs {
    values: HashSet<String>,
    called_or_constructed: HashSet<String>,
}

impl Refs {
    fn insert(&mut self, name: String) {
        self.values.insert(name);
    }
}

fn collect_refs(module: &Module) -> Refs {
    let mut out = Refs::default();
    visit_stmts(&module.init, &mut out);
    for function in &module.functions {
        visit_function(function, &mut out);
    }
    for class in &module.classes {
        visit_class(class, &mut out);
    }
    for global in &module.globals {
        if let Some(init) = &global.init {
            visit_expr(init, &mut out);
        }
    }
    out
}

fn visit_class(class: &Class, out: &mut Refs) {
    if let Some(parent) = &class.extends_name {
        out.insert(parent.clone());
    }
    if let Some(expr) = &class.extends_expr {
        visit_expr(expr, out);
    }
    visit_decorators(&class.decorators, out);
    if let Some(ctor) = &class.constructor {
        visit_function(ctor, out);
    }
    for function in class.methods.iter().chain(&class.static_methods) {
        visit_function(function, out);
    }
    for (_, function) in class.getters.iter().chain(&class.setters) {
        visit_function(function, out);
    }
    for member in &class.computed_members {
        visit_expr(&member.key_expr, out);
        visit_function(&member.function, out);
    }
    for field in class.fields.iter().chain(&class.static_fields) {
        visit_decorators(&field.decorators, out);
        for expr in field.key_expr.iter().chain(&field.init) {
            visit_expr(expr, out);
        }
    }
}

fn visit_decorators(decorators: &[Decorator], out: &mut Refs) {
    for decorator in decorators {
        out.insert(decorator.name.clone());
        for arg in &decorator.args {
            visit_expr(arg, out);
        }
    }
}

fn visit_function(function: &Function, out: &mut Refs) {
    visit_decorators(&function.decorators, out);
    for param in &function.params {
        visit_decorators(&param.decorators, out);
        if let Some(default) = &param.default {
            visit_expr(default, out);
        }
    }
    visit_stmts(&function.body, out);
}

fn visit_expr(expr: &Expr, out: &mut Refs) {
    if let Expr::Call { callee, .. }
    | Expr::RegionCall { callee, .. }
    | Expr::NewDynamicSpread { callee, .. } = expr
    {
        if let Expr::ExternFuncRef { name, .. } = callee.as_ref() {
            out.called_or_constructed.insert(name.clone());
        }
    }
    match expr {
        Expr::ExternFuncRef { name, .. } | Expr::ClassRef(name) => {
            out.insert(name.clone());
        }
        Expr::New { class_name, .. } | Expr::JsNew { class_name, .. } => {
            out.insert(class_name.clone());
            out.called_or_constructed.insert(class_name.clone());
        }
        Expr::StaticFieldGet { class_name, .. }
        | Expr::StaticFieldSet { class_name, .. }
        | Expr::StaticMethodCall { class_name, .. } => {
            out.insert(class_name.clone());
        }
        Expr::InstanceOf { ty, .. } => {
            out.insert(ty.clone());
        }
        Expr::EnumMember { enum_name, .. } => {
            out.insert(enum_name.clone());
        }
        // `walk_expr_children` visits a closure's param defaults but not its
        // statement body.
        Expr::Closure { body, .. } => visit_stmts(body, out),
        _ => {}
    }
    walk_expr_children(expr, &mut |child| visit_expr(child, out));
}

fn visit_stmts(stmts: &[Stmt], out: &mut Refs) {
    for stmt in stmts {
        visit_stmt(stmt, out);
    }
}

fn visit_stmt(stmt: &Stmt, out: &mut Refs) {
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
            for expr in condition.iter().chain(update) {
                visit_expr(expr, out);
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

#[cfg(test)]
mod unresolved_import_tests {
    use super::{is_bare_package_specifier, package_name};

    fn constructed_imports(source: &str) -> std::collections::HashSet<String> {
        let parsed = perry_parser::parse_typescript(source, "import-new.ts").unwrap();
        let hir = perry_hir::lower::lower_module(&parsed, "import-new", "import-new.ts").unwrap();
        super::called_or_constructed_import_names(&hir)
    }

    #[test]
    fn imported_spread_construction_is_a_constructed_reference() {
        for declaration in ["{ Plain }", "Plain"] {
            for package in ["missing-package", "@scope/missing/subpath"] {
                let names = constructed_imports(&format!(
                    "import {declaration} from '{package}'; new Plain(...['kind']);"
                ));
                assert_eq!(names, ["Plain".to_owned()].into_iter().collect());
            }
        }
    }

    #[test]
    fn value_reads_and_shadowed_spread_constructors_do_not_call_the_import() {
        for source in [
            "import { Plain } from 'missing'; console.log(typeof Plain, Plain.name);",
            "import type { Plain } from 'missing'; let value: Plain;",
            "import { Plain } from 'missing'; function make(Plain: any) { return new Plain(...[]); }",
            "import { Plain } from 'missing'; function make() { class Plain {} return new Plain(...[]); }",
        ] {
            assert!(constructed_imports(source).is_empty(), "{source}");
        }
    }

    #[test]
    fn bare_specifiers_are_the_packages_node_would_look_up() {
        for bare in [
            "nanoid",
            "uuid",
            "@scope/pkg",
            "@scope/pkg/sub",
            "mysql2/promise",
        ] {
            assert!(is_bare_package_specifier(bare), "{bare}");
        }
        for not_bare in [
            "./x",
            "../y",
            "/abs/z",
            "#internal",
            "node:fs",
            "fs",
            "fs/promises",
            "perry/ui",
            "perry",
            "https://x.dev/m.js",
            "",
        ] {
            assert!(!is_bare_package_specifier(not_bare), "{not_bare}");
        }
    }

    #[test]
    fn package_name_strips_subpaths_and_keeps_scopes() {
        assert_eq!(package_name("nanoid"), "nanoid");
        assert_eq!(package_name("mysql2/promise"), "mysql2");
        assert_eq!(package_name("@scope/pkg"), "@scope/pkg");
        assert_eq!(package_name("@scope/pkg/deep/path"), "@scope/pkg");
    }
}
