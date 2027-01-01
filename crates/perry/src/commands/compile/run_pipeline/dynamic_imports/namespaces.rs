//! The members of every namespace object the program builds, and which module
//! namespaces it needs at all.
//!
//! [`Program::namespaces`] gets the modules as [`ModuleView`]s, not the HIR and
//! not the compilation context: what a view holds is all it can ask, so a
//! `perry dev` session keeps its result while the views stay the same.

use std::sync::Arc;

use super::super::super::pass_results::{PassResult, PassResults};
use super::super::*;
use perry_hir::{Export, Import, ImportSpecifier};

/// All that the namespaces rest on.
#[derive(Debug, PartialEq)]
pub(crate) struct Program {
    /// In program order: of two modules with one name, the last is looked up.
    pub(super) modules: Vec<ModuleView>,
    /// The modules whose namespace an import takes.
    pub(super) requested: HashSet<PathBuf>,
    pub(super) bun_platform: bool,
}

/// A module as other modules' exports lead to it.
#[derive(Debug, PartialEq)]
pub(crate) struct ModuleView {
    pub(super) path: PathBuf,
    /// What the module declares, and its worker sites (not read here).
    found: Arc<(Shape, BTreeSet<String>)>,
    /// The rows of the module. A source that leads to a program module is that
    /// module's `Module::name`; one that leads elsewhere, or nowhere, stands
    /// as written.
    exports: Vec<Export>,
    imports: Vec<Import>,
    /// The sources of namespaces that lead to no program module and name a
    /// native one. The package options decide what a native name is.
    native_namespaces: BTreeSet<String>,
}

/// What the namespaces read of a module's own declarations.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Shape {
    pub(super) name: String,
    /// The names it defines, statements of its outlined entry included.
    defines: HashSet<String>,
    /// The names of erased declarations.
    type_only: HashSet<String>,
    /// The functions, classes (with their ids) and globals (with their ids)
    /// in module order; functions and classes only where they are exported.
    functions: Vec<Function>,
    classes: Vec<(String, u32)>,
    globals: Vec<(String, u32)>,
    /// The names functions are exported under, with the declaration.
    exported_functions: Vec<(String, Option<Function>)>,
    wrapped_cjs: bool,
}

#[derive(Clone, Debug, PartialEq)]
struct Function {
    name: String,
    params: usize,
}

impl Function {
    fn of(function: &perry_hir::Function) -> Self {
        Self {
            name: function.name.clone(),
            params: function.params.len(),
        }
    }
}

impl Shape {
    pub(super) fn of(module: &perry_hir::Module) -> Self {
        let entry = perry_codegen::codegen::entry_outline::logical_entry_stmts(module);
        let entry = entry.into_iter().filter_map(|stmt| match stmt {
            perry_hir::Stmt::Let { name, .. } => Some(name.as_str()),
            _ => None,
        });
        let defines = perry_hir::local_definitions(module).chain(entry);
        let type_only = module.type_only_export_bindings().into_iter();
        let functions = module.functions.iter().filter(|f| f.is_exported);
        let classes = module.classes.iter().filter(|c| c.is_exported);
        let globals = module.globals.iter();
        let declared = |id| module.functions.iter().find(|f| f.id == id);
        Self {
            name: module.name.clone(),
            defines: defines.map(str::to_owned).collect(),
            type_only: type_only.map(str::to_owned).collect(),
            functions: functions.map(Function::of).collect(),
            classes: classes.map(|c| (c.name.clone(), c.id)).collect(),
            globals: globals.map(|g| (g.name.clone(), g.id)).collect(),
            exported_functions: module
                .exported_functions
                .iter()
                .map(|(name, id)| (name.clone(), declared(*id).map(Function::of)))
                .collect(),
            wrapped_cjs: is_wrapped_cjs(module),
        }
    }
}

impl ModuleView {
    /// `name_of` answers which program module a source named in the module
    /// leads to: its `Module::name`.
    pub(super) fn of(
        path: &Path,
        module: &perry_hir::Module,
        found: Arc<(Shape, BTreeSet<String>)>,
        name_of: impl Fn(&str) -> Option<String>,
    ) -> Self {
        let mut native_namespaces = BTreeSet::new();
        let mut lead = |source: &mut String, namespace: bool| {
            if let Some(name) = name_of(source) {
                *source = name;
            } else if namespace && perry_hir::is_native_module_specifier(source) {
                native_namespaces.insert(source.clone());
            }
        };
        let mut exports = module.exports.clone();
        // A CommonJS module's record binding is plumbing, no member of its
        // namespace nor of one that takes the module's names by `export *`.
        exports.retain(|export| {
            !matches!(export, Export::Named { exported, .. } if module.is_cjs_record_export(exported))
        });
        for export in &mut exports {
            match export {
                Export::ReExport { source, .. } | Export::ExportAll { source } => {
                    lead(source, false)
                }
                Export::NamespaceReExport { source, .. } => lead(source, true),
                Export::Named { .. } => {}
            }
        }
        // #6304: `export { run }` where `run` is an import binding (`import {
        // run } from "./chunk.js"`, the shape bundlers emit for a shared
        // chunk) leads through the import, so its source reads as the export
        // sources do. A native import leads to no program module.
        let mut imports = module.imports.clone();
        for import in imports.iter_mut().filter(|import| !import.is_native) {
            let namespace = |specifier| matches!(specifier, &ImportSpecifier::Namespace { .. });
            let namespace = import.specifiers.iter().any(namespace);
            lead(&mut import.source, namespace);
        }
        Self {
            path: path.to_owned(),
            found,
            exports,
            imports,
            native_namespaces,
        }
    }

    fn shape(&self) -> &Shape {
        &self.found.0
    }
}

impl perry_hir::ExportBindings for ModuleView {
    fn exports(&self) -> &[Export] {
        &self.exports
    }

    fn imports(&self) -> &[Import] {
        &self.imports
    }

    fn defines_local_binding(&self, name: &str) -> bool {
        self.shape().defines.contains(name)
    }
}

/// What the program's namespaces are.
#[derive(Debug, PartialEq)]
pub(crate) struct Namespaces {
    /// Every module whose namespace object is built.
    pub(in super::super) dyn_target_paths: HashSet<PathBuf>,
    pub(in super::super) namespace_reexport_targets: HashMap<String, BTreeMap<String, PathBuf>>,
    pub(in super::super) deferred_namespace_export_targets: HashMap<(String, String), PathBuf>,
    pub(in super::super) per_module_namespace_entries:
        HashMap<PathBuf, Vec<perry_codegen::NamespaceEntry>>,
    pub(in super::super) cjs_namespace_paths: HashSet<PathBuf>,
}

pub(crate) type KeptNamespaces = PassResults<Arc<Program>, (), Arc<Namespaces>>;

const WHOLE_PROGRAM: &str = "the namespaces";

impl Program {
    /// The namespaces: those of the build before when the program reads the
    /// same.
    pub(super) fn namespaces(self, kept: Option<&KeptNamespaces>) -> Result<Arc<Namespaces>> {
        let Some(kept) = kept else {
            return Ok(Arc::new(self.find()));
        };
        let program = Arc::new(self);
        let namespaces = kept.result(
            Path::new(WHOLE_PROGRAM),
            program.clone(),
            |()| true,
            || {
                Ok(PassResult {
                    questions: (),
                    result: Arc::new(program.find()),
                })
            },
        )?;
        kept.finish("namespaces", |_| true);
        Ok(namespaces)
    }

    fn find(&self) -> Namespaces {
        let sanitize_module_name = perry_codegen::symbol_names::module_prefix;
        let named = self.modules.iter();
        let by_name: HashMap<&str, &ModuleView> = named
            .map(|view| (view.shape().name.as_str(), view))
            .collect();
        let placed = self.modules.iter();
        let by_path: HashMap<&Path, &ModuleView> =
            placed.map(|view| (view.path.as_path(), view)).collect();
        let mut dyn_target_paths = self.requested.clone();
        // #7189: `export * as ns from "./m.ts"` names a member whose VALUE is
        // another module's namespace object. That object is exactly what
        // `@__perry_ns_<prefix>` already holds for dynamic-import targets, and
        // `emit_namespace_populator` already builds it correctly — including nested
        // namespaces of its own, recursively. So rather than invent a second way to
        // materialize one, mark every namespace-re-export TARGET as needing that
        // global, and point the member at it.
        //
        // Keyed by re-exporting module path → exported alias → target module path.
        let mut namespace_reexport_targets: HashMap<String, BTreeMap<String, PathBuf>> =
            HashMap::new();
        let lookup = |name: &str| by_name.get(name).copied();
        let mut deferred_namespace_export_targets = std::collections::HashMap::new();
        for view in &self.modules {
            let path = &view.path;
            // Do not stop at declarations written directly in this module. A
            // namespace value retains its identity through ordinary named and
            // export-all barrels too:
            //
            //   export * as util from "./util.js";  // core/index
            //   export { util } from "./core/index.js"; // external
            //   export * from "./external.js";      // public entry
            //
            // `flatten_exports` already follows those chains (and imported local
            // aliases) cycle-safely. Reusing its `nested_namespace_of` provenance
            // keeps the member pointed at the defining module's namespace instead
            // of inventing a callable/getter symbol in whichever barrel happened
            // to expose it last.
            for flat in perry_hir::flatten_exports(&view.shape().name, &lookup) {
                let Some(nested_name) = flat.nested_namespace_of else {
                    continue;
                };
                let Some(target_path) = by_name
                    .get(nested_name.as_str())
                    .map(|view| view.path.clone())
                else {
                    // Native namespaces (`node:path`, etc.) are classified by the
                    // namespace-populator path and do not have a native-module
                    // object/global to register here.
                    continue;
                };
                if flat.nested_namespace_deferred {
                    deferred_namespace_export_targets.insert(
                        (path.to_string_lossy().to_string(), flat.name.clone()),
                        target_path.clone(),
                    );
                }
                namespace_reexport_targets
                    .entry(path.to_string_lossy().to_string())
                    .or_default()
                    .insert(flat.name, target_path.clone());
                // The target needs its own `@__perry_ns_` global emitted and
                // populated, which is what being in this set means.
                dyn_target_paths.insert(target_path);
            }
        }

        // Per-module precomputed namespace_entries (keyed by path).
        let mut per_module_namespace_entries: HashMap<PathBuf, Vec<perry_codegen::NamespaceEntry>> =
            HashMap::new();
        // CommonJS (and JSON) namespaces that also take the evaluated
        // `module.exports` keys at run time: Bun's interop exposes them all, and
        // the static lexer only sees the literal shapes.
        let mut cjs_namespace_paths: HashSet<PathBuf> = HashSet::new();
        for target_path in &dyn_target_paths {
            let Some(target) = by_path.get(target_path.as_path()) else {
                continue; // native/JS module — handled elsewhere
            };
            let target = target.shape();
            let target_name = target.name.clone();
            let flat = perry_hir::flatten_exports(&target_name, &lookup);
            let mut entries: Vec<perry_codegen::NamespaceEntry> = Vec::new();
            for fe in flat {
                // A class dead-zone marker is exported only for importers in the
                // class's import cycle to read; it is no namespace member (#15750).
                if fe
                    .name
                    .starts_with(perry_hir::lower::class_tdz::CLASS_BINDING_PREFIX)
                {
                    continue;
                }
                // Locate source module's HIR (where the binding lives).
                let source_mod = by_name
                    .get(fe.source_module.as_str())
                    .map(|view| view.shape());
                // `flatten_exports` intentionally retains interfaces and aliases
                // so the type resolver can follow their barrel chains. A dynamic
                // import or nested namespace re-export is a JavaScript object,
                // though, and must not expose those erased declarations as own
                // enumerable properties with `undefined` values (#8904).
                if fe.nested_namespace_of.is_none()
                    && source_mod
                        .map(|module| module.type_only.contains(&fe.source_local))
                        .unwrap_or(false)
                {
                    continue;
                }
                let source_prefix = source_mod
                    .map(|m| sanitize_module_name(&m.name))
                    .unwrap_or_else(|| sanitize_module_name(&fe.source_module));
                let kind = if let Some(nested) = &fe.nested_namespace_of {
                    if !by_name.contains_key(nested.as_str())
                        && by_name
                            .values()
                            .any(|view| view.native_namespaces.contains(nested))
                    {
                        perry_codegen::NamespaceEntryKind::NativeNamespace {
                            specifier: nested.clone(),
                        }
                    } else {
                        let nested_prefix = by_name
                            .get(nested.as_str())
                            .map(|view| sanitize_module_name(&view.shape().name))
                            .unwrap_or_else(|| sanitize_module_name(nested));
                        if fe.nested_namespace_deferred {
                            perry_codegen::NamespaceEntryKind::DeferredNamespace {
                                source_prefix: nested_prefix,
                            }
                        } else {
                            perry_codegen::NamespaceEntryKind::NestedNamespace {
                                source_prefix: nested_prefix,
                            }
                        }
                    }
                } else if fe.source_module == target_name {
                    // Local binding — find what kind it is in target. A
                    // declaration is the export only while it `is_exported`: a
                    // written one is exported as its mutable local (a getter).
                    if let Some(func) = target.functions.iter().find(|f| f.name == fe.source_local)
                    {
                        perry_codegen::NamespaceEntryKind::LocalFunction {
                            wrap_symbol: namespace_local_function_wrapper_symbol(
                                &target.name,
                                &func.name,
                            ),
                        }
                    } else if let Some((_, id)) = target
                        .classes
                        .iter()
                        .find(|(name, _)| *name == fe.source_local)
                    {
                        perry_codegen::NamespaceEntryKind::LocalClass { class_id: *id }
                    } else if let Some((_, id)) = target
                        .globals
                        .iter()
                        .find(|(name, _)| *name == fe.source_local)
                    {
                        let gname = format!(
                            "perry_global_{}__{}",
                            sanitize_module_name(&target.name),
                            id
                        );
                        perry_codegen::NamespaceEntryKind::LocalVar { global_name: gname }
                    } else if let Some(func) = target
                        .exported_functions
                        .iter()
                        .find(|(n, _)| n == &fe.source_local || n == &fe.name)
                        .and_then(|(_, declared)| declared.as_ref())
                    {
                        // Alias export bound to a declared function
                        // (`export const decodeEffect = decodeUnknownEffect`).
                        // The ForeignVar fallback below getter-CALLS
                        // `perry_fn_<mod>__<alias>` — but for aliases that symbol
                        // is the #460 forwarding wrapper (the function body), so
                        // the populator EXECUTED the function with zeroed args at
                        // module init (Effect SchemaParser: decodeUnknownEffect
                        // ran during init → "Cannot read properties of undefined
                        // (reading 'checks')"). Resolve to the ORIGIN function's
                        // closure singleton instead, matching plain declarations.
                        perry_codegen::NamespaceEntryKind::LocalFunction {
                            wrap_symbol: namespace_local_function_wrapper_symbol(
                                &target.name,
                                &func.name,
                            ),
                        }
                    } else {
                        // Best-effort: treat unknown locals as Var sourced
                        // by getter. This covers re-export shapes that the
                        // local-detection misses; the cross-module getter
                        // for the same module returns the value too.
                        perry_codegen::NamespaceEntryKind::ForeignVar {
                            source_prefix: sanitize_module_name(&target.name),
                            source_local: fe.source_local.clone(),
                        }
                    }
                } else {
                    // Cross-module binding. Determine if it's a function in
                    // the source module so codegen can emit the closure
                    // singleton path; otherwise treat as a foreign var
                    // (`perry_fn_<src>__<local>()` getter).
                    if let Some(src) = source_mod {
                        if let Some(func) = src.functions.iter().find(|f| f.name == fe.source_local)
                        {
                            perry_codegen::NamespaceEntryKind::ForeignFunction {
                                source_prefix: source_prefix.clone(),
                                source_local: fe.source_local.clone(),
                                param_count: func.params,
                            }
                        } else if let Some((_, id)) = src
                            .classes
                            .iter()
                            .find(|(name, _)| *name == fe.source_local)
                        {
                            perry_codegen::NamespaceEntryKind::LocalClass { class_id: *id }
                        } else if let Some(func) = src
                            .exported_functions
                            .iter()
                            .find(|(n, _)| n == &fe.source_local || n == &fe.name)
                            .and_then(|(_, declared)| declared.as_ref())
                        {
                            // Cross-module alias of a declared function — same
                            // hazard as the local-binding arm above: the
                            // ForeignVar getter-call would EXECUTE the forwarding
                            // wrapper. Route to the origin function's closure
                            // singleton via ForeignFunction under its ORIGIN name.
                            perry_codegen::NamespaceEntryKind::ForeignFunction {
                                source_prefix: source_prefix.clone(),
                                source_local: func.name.clone(),
                                param_count: func.params,
                            }
                        } else {
                            perry_codegen::NamespaceEntryKind::ForeignVar {
                                source_prefix: source_prefix.clone(),
                                source_local: fe.source_local.clone(),
                            }
                        }
                    } else {
                        perry_codegen::NamespaceEntryKind::ForeignVar {
                            source_prefix: source_prefix.clone(),
                            source_local: fe.source_local.clone(),
                        }
                    }
                };
                entries.push(perry_codegen::NamespaceEntry {
                    name: fe.name,
                    kind,
                });
            }
            // A JSON module is `module.exports` too: `require("./x.json")` is the
            // parsed value.
            if target.wrapped_cjs || target_path.extension().is_some_and(|ext| ext == "json") {
                if self.bun_platform {
                    cjs_namespace_paths.insert(target_path.clone());
                }
                // Node's CJS namespace has two aliases for the exact evaluated
                // `module.exports` object. Do not clone/project it: identity with
                // require(), the default import, and shared nested values matters.
                let default_kind = entries
                    .iter()
                    .find(|entry| entry.name == "default")
                    .map(|entry| entry.kind.clone())
                    .unwrap_or_else(|| perry_codegen::NamespaceEntryKind::ForeignVar {
                        source_prefix: sanitize_module_name(&target.name),
                        source_local: "default".to_string(),
                    });
                if !entries.iter().any(|entry| entry.name == "default") {
                    entries.push(perry_codegen::NamespaceEntry {
                        name: "default".to_string(),
                        kind: default_kind.clone(),
                    });
                }
                if !entries.iter().any(|entry| entry.name == "module.exports") {
                    entries.push(perry_codegen::NamespaceEntry {
                        name: "module.exports".to_string(),
                        kind: default_kind,
                    });
                }
            }
            // ECMA-262 10.4.6: a namespace's string keys are its export names
            // in code-unit order; the namespace layout is that sequence.
            entries.sort_by(|a, b| a.name.encode_utf16().cmp(b.name.encode_utf16()));
            per_module_namespace_entries.insert(target_path.clone(), entries);
        }
        Namespaces {
            dyn_target_paths,
            namespace_reexport_targets,
            deferred_namespace_export_targets,
            per_module_namespace_entries,
            cjs_namespace_paths,
        }
    }
}
