//! Rule R-IMPORT-CONST over the program: a read of an import binding whose
//! export resolves to an immutable module-level `const` initialised by a
//! literal is that literal, when no code of the importer can run before the
//! exporter finished.
//!
//! The only thing such a read can observe besides the value is the binding's
//! dead zone. An importer runs after every module it imports has finished,
//! unless it is on a cycle or something loads it while one of them is being
//! evaluated (`import_cycles`). Without either none of its code meets the dead
//! zone; if the exporter throws, the importer never runs. A load that the
//! compiler cannot see meets the check at the importer's start, which codegen
//! emits for the exporters named here ([`owners`]). The per-module halves
//! (what an exporter offers, the rewrite) are
//! `perry_transform::module_const_fold`.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use perry_hir::{Export, Expr};
use perry_transform::module_const_fold::{
    fold_imported_consts, importable_bindings, literal_exports,
};

use super::CompilationContext;
use super::import_cycles::{ImportGraph, Target, export_source, import_target, source_target};
use super::kept_answers::{Asked, KeptAnswers, Request};

/// Reads folded and the modules they are in.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Folded {
    pub(super) reads: usize,
    pub(super) modules: usize,
    /// Importers of a literal that keep reads, because their code can run
    /// before the exporter finished.
    pub(super) refused: usize,
    /// The modules that show a loader, and which.
    pub(super) loaders: Vec<(PathBuf, &'static str)>,
}

/// The exporters `path` folded reads of, as codegen names them.
pub(super) fn owners(ctx: &CompilationContext, path: &Path) -> Vec<(String, String)> {
    let Some(owners) = ctx.imported_const_owners.get(path) else {
        return Vec::new();
    };
    let prefix = |owner: &PathBuf| {
        perry_codegen::symbol_names::module_prefix(&ctx.native_modules[owner].name)
    };
    owners
        .iter()
        .map(|(owner, binding)| (prefix(owner), binding.clone()))
        .collect()
}

/// Every module's import bindings, resolved over the program.
pub(super) struct ProgramScopes {
    /// The modules in path order; a [`Scope`] names one by its position.
    paths: Vec<PathBuf>,
    scopes: Vec<Scope>,
}

impl ProgramScopes {
    pub(super) fn of(ctx: &CompilationContext) -> Self {
        let position: HashMap<&Path, usize> = (ctx.native_modules.keys())
            .enumerate()
            .map(|(position, path)| (path.as_path(), position))
            .collect();
        Self {
            paths: ctx.native_modules.keys().cloned().collect(),
            scopes: (ctx.module_pool).read(&ctx.native_modules, |path, module| {
                Scope::of(ctx, &position, path, module)
            }),
        }
    }

    pub(super) fn exports(&self) -> ProgramExports<'_> {
        ProgramExports {
            program: self,
            answers: RefCell::default(),
        }
    }
}

/// The exports of [`ProgramScopes`], each name resolved once.
pub(super) struct ProgramExports<'a> {
    program: &'a ProgramScopes,
    answers: RefCell<KeptAnswers<(usize, &'a str), Resolution<'a>>>,
}

impl<'a> ProgramExports<'a> {
    /// The module and the local name there that import binding `local` of
    /// `path` names, when ResolveExport finds exactly one.
    pub(super) fn import(&self, path: &Path, local: &str) -> Option<(&'a Path, &'a str)> {
        let paths = &self.program.paths;
        let module = paths.binary_search_by(|p| p.as_path().cmp(path)).ok()?;
        let (source, imported) = self.program.scopes[module].imports.get(local)?;
        self.binding((*source)?, imported)
    }

    fn binding(&self, module: usize, name: &'a str) -> Option<(&'a Path, &'a str)> {
        match self.resolve(module, name, None) {
            Resolution::Binding(owner, name) => Some((&self.program.paths[owner], name)),
            Resolution::Missing | Resolution::Unclear => None,
        }
    }

    /// ResolveExport (ECMA-262 16.2.1.7.2.2): an explicit export first, then
    /// every `export *`, which must agree on one binding and never supplies
    /// `default`.
    fn resolve(
        &self,
        module: usize,
        name: &'a str,
        mut asking: Option<&mut Request>,
    ) -> Resolution<'a> {
        let scope = &self.program.scopes[module];
        if (scope.stars.is_empty() || name == "default") && !scope.exports.contains_key(name) {
            return Resolution::Missing;
        }
        let key = (module, name);
        let asked = self.answers.borrow_mut().ask(key, asking.as_deref_mut());
        let mut request = match asked {
            Asked::Known(answer) => return answer,
            Asked::Circular => return Resolution::Missing,
            Asked::New(request) => request,
        };
        let answer = self.compute(module, scope, name, &mut request);
        let mut answers = self.answers.borrow_mut();
        answers.finish(key, request, &answer, asking);
        answer
    }

    fn compute(
        &self,
        module: usize,
        scope: &'a Scope,
        name: &'a str,
        request: &mut Request,
    ) -> Resolution<'a> {
        match scope.exports.get(name) {
            Some(Exported::Local(local)) => {
                // A local name that is an import binding names the binding that
                // import resolves to.
                return match scope.imports.get(local) {
                    Some((Some(source), imported)) => {
                        self.resolve(*source, imported, Some(request))
                    }
                    Some((None, _)) => Resolution::Unclear,
                    None => Resolution::Binding(module, local),
                };
            }
            Some(Exported::From(Some(source), imported)) => {
                return self.resolve(*source, imported, Some(request));
            }
            Some(Exported::From(None, _) | Exported::Unclear) => return Resolution::Unclear,
            None => {}
        }
        let mut found = Resolution::Missing;
        for star in &scope.stars {
            let Some(source) = star else {
                return Resolution::Unclear;
            };
            match self.resolve(*source, name, Some(&mut *request)) {
                Resolution::Missing => {}
                Resolution::Unclear => return Resolution::Unclear,
                binding => {
                    if found != Resolution::Missing && found != binding {
                        return Resolution::Unclear;
                    }
                    found = binding;
                }
            }
        }
        found
    }
}

/// The literals an importer reads by local name, and the module and binding
/// each is read of.
struct Importer<'a> {
    consts: HashMap<String, Expr>,
    sources: HashMap<&'a str, (&'a Path, &'a str)>,
}

/// `entry` offers no literal: its evaluation state is not one an importer's
/// start can ask for, and whoever imports it is on a cycle with it.
pub(super) fn fold(ctx: &mut CompilationContext, entry: &Path) -> Folded {
    let program = ProgramScopes::of(ctx);
    let exports = program.exports();

    // Importer -> (local name, exporting module, the binding's name there).
    let mut reads: BTreeMap<&Path, Vec<(&str, &Path, &str)>> = BTreeMap::new();
    let mut wanted: BTreeMap<&Path, HashSet<String>> = BTreeMap::new();
    for (path, scope) in program.paths.iter().zip(&program.scopes) {
        for (local, (source, imported)) in &scope.imports {
            let Some(source) = source else { continue };
            if let Some((owner, name)) = exports.binding(*source, imported) {
                wanted.entry(owner).or_default().insert(name.to_string());
                reads.entry(path).or_default().push((local, owner, name));
            }
        }
    }
    let mut literals: HashMap<&Path, HashMap<String, Expr>> = HashMap::new();
    for (owner, names) in wanted {
        if owner == entry {
            continue;
        }
        let Some(module) = ctx.native_modules.get_mut(owner) else {
            continue;
        };
        let offered = literal_exports(module, &names);
        if !offered.is_empty() {
            literals.insert(owner, offered);
        }
    }
    let mut folded = Folded::default();
    if literals.is_empty() {
        return folded;
    }
    let graph = ImportGraph::collect(ctx);
    folded.loaders = graph
        .loaders()
        .map(|(path, loader)| (path.clone(), loader))
        .collect();
    let early = graph.early();
    // Importer -> the literals it reads, and where each comes from. Asked one
    // after the other: the answers share a memo.
    let mut importers: BTreeMap<&Path, Importer<'_>> = BTreeMap::new();
    for (path, reads) in reads {
        let mut consts: HashMap<String, Expr> = HashMap::new();
        let mut sources: HashMap<&str, (&Path, &str)> = HashMap::new();
        let mut refused = false;
        for (local, owner, name) in reads {
            let Some(literal) = literals.get(owner).and_then(|l| l.get(name)) else {
                continue;
            };
            if early.can_run(path, owner) {
                refused = true;
                continue;
            }
            consts.insert(local.to_string(), literal.clone());
            sources.insert(local, (owner, name));
        }
        folded.refused += usize::from(refused);
        importers.insert(path, Importer { consts, sources });
    }
    let counts = ctx
        .module_pool
        .edit(&mut ctx.native_modules, |path, module| {
            let importer = importers.get(path)?;
            Some(fold_imported_consts(module, &importer.consts))
        });
    // `importers` holds modules of the program, both in path order.
    for ((path, importer), counts) in importers.iter().zip(counts.into_iter().flatten()) {
        folded.reads += counts.values().sum::<usize>();
        folded.modules += usize::from(!counts.is_empty());
        for local in counts.keys() {
            let (owner, name) = importer.sources[local.as_str()];
            ctx.imported_const_owners
                .entry(path.to_path_buf())
                .or_default()
                .entry(owner.to_path_buf())
                .or_insert_with(|| name.to_string());
        }
    }
    folded
}

/// A module's import bindings and exports, with their sources resolved.
/// A source of `None` leads to no module of the program.
#[derive(Default)]
struct Scope {
    /// Local name -> (source, imported name).
    imports: BTreeMap<String, (Option<usize>, String)>,
    /// Exported name -> what the module itself says it is. Two different
    /// entries for one name leave it `Unclear`.
    exports: HashMap<String, Exported>,
    /// The `export * from` sources.
    stars: Vec<Option<usize>>,
}

#[derive(Clone, PartialEq)]
enum Exported {
    Local(String),
    From(Option<usize>, String),
    Unclear,
}

impl Scope {
    fn of(
        ctx: &CompilationContext,
        position: &HashMap<&Path, usize>,
        path: &Path,
        module: &perry_hir::Module,
    ) -> Self {
        let in_program = |target| match target {
            Target::Module(path) => position.get(path.as_path()).copied(),
            Target::Outside | Target::Unknown => None,
        };
        let mut scope = Scope::default();
        for (local, index, imported) in importable_bindings(module) {
            let source = in_program(import_target(ctx, &module.imports[index]));
            scope.imports.insert(local, (source, imported));
        }
        for export in &module.exports {
            let source = export_source(export).map(|s| in_program(source_target(ctx, path, s)));
            let (name, entry) = match (export, source) {
                (Export::Named { local, exported }, _) => {
                    (exported, Exported::Local(local.clone()))
                }
                (
                    Export::ReExport {
                        imported, exported, ..
                    },
                    Some(source),
                ) => (exported, Exported::From(source, imported.clone())),
                (Export::NamespaceReExport { name, .. }, _) => (name, Exported::Unclear),
                (_, source) => {
                    scope.stars.push(source.flatten());
                    continue;
                }
            };
            scope.export(name, entry);
        }
        scope
    }

    fn export(&mut self, name: &str, entry: Exported) {
        self.exports
            .entry(name.to_string())
            .and_modify(|other| {
                if *other != entry {
                    *other = Exported::Unclear;
                }
            })
            .or_insert(entry);
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Resolution<'a> {
    /// The exporting module and the binding's name in it.
    Binding(usize, &'a str),
    /// No export of that name (or a circular request for it).
    Missing,
    /// Ambiguous, a namespace, or a module outside the program: no literal.
    Unclear,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Modules by name; a scope names another by its place in `MODULES`.
    const MODULES: [&str; 11] = [
        "again", "barrel", "conflict", "diamond", "explicit", "hop", "loop_a", "loop_b", "m", "n",
        "n_only",
    ];

    fn at(name: &str) -> usize {
        MODULES.iter().position(|m| *m == name).unwrap()
    }

    fn program(list: Vec<(&str, Scope)>) -> ProgramScopes {
        let mut scopes: Vec<Scope> = MODULES.iter().map(|_| Scope::default()).collect();
        for (name, scope) in list {
            scopes[at(name)] = scope;
        }
        ProgramScopes {
            paths: MODULES.iter().map(PathBuf::from).collect(),
            scopes,
        }
    }

    fn scope(exports: &[(&str, Exported)], stars: &[&str]) -> Scope {
        let mut scope = Scope::default();
        for (name, entry) in exports {
            scope.export(name, entry.clone());
        }
        scope.stars = stars.iter().map(|s| Some(at(s))).collect();
        scope
    }

    fn local(name: &str) -> Exported {
        Exported::Local(name.into())
    }

    fn from(path: &str, name: &str) -> Exported {
        Exported::From(Some(at(path)), name.into())
    }

    #[test]
    fn exports_resolve_as_the_specification_does() {
        let mut hop = scope(&[("viaImport", local("arrived"))], &[]);
        hop.imports
            .insert("arrived".into(), (Some(at("m")), "K".into()));
        let s = program(vec![
            (
                "m",
                scope(&[("K", local("k")), ("default", local("default"))], &[]),
            ),
            ("n", scope(&[("K", local("k")), ("N", local("n"))], &[])),
            ("again", scope(&[], &["m"])),
            ("diamond", scope(&[], &["m", "again", "n_only"])),
            ("n_only", scope(&[("N", local("n"))], &[])),
            ("conflict", scope(&[], &["m", "n"])),
            ("explicit", scope(&[("K", from("n", "N"))], &["m"])),
            ("loop_a", scope(&[], &["loop_b", "m"])),
            ("loop_b", scope(&[], &["loop_a"])),
            ("hop", hop),
        ]);
        let m = Resolution::Binding(at("m"), "k");
        let n = Resolution::Binding(at("n"), "n");
        let mut expected = vec![
            ("diamond", "K", m),
            ("diamond", "default", Resolution::Missing),
            ("conflict", "K", Resolution::Unclear),
            ("conflict", "N", n),
            ("explicit", "K", n),
            ("loop_a", "K", m),
            ("loop_b", "K", m),
            ("loop_a", "none", Resolution::Missing),
            ("loop_b", "none", Resolution::Missing),
            ("hop", "viaImport", m),
        ];
        // Whatever was asked before.
        for _ in 0..expected.len() {
            let exports = s.exports();
            for (module, name, resolution) in &expected {
                let found = exports.resolve(at(module), name, None);
                assert_eq!(found, *resolution, "{module} {name}");
            }
            expected.rotate_left(1);
        }
    }

    #[test]
    fn a_star_over_an_unknown_module_is_unclear() {
        let mut outside = scope(&[], &["m"]);
        outside.stars.push(None);
        let s = program(vec![
            ("m", scope(&[("K", local("k"))], &[])),
            ("barrel", outside),
        ]);
        let found = s.exports().resolve(at("barrel"), "K", None);
        assert_eq!(found, Resolution::Unclear);
    }

    /// Compiles `modules` as far as the fold, the first one being the entry.
    fn folded(modules: &[(&str, &str)]) -> (Folded, CompilationContext) {
        let mut ctx = CompilationContext::new(PathBuf::from("/impconst"));
        for (path, source) in modules {
            let ast = perry_parser::parse_typescript(source, path).unwrap();
            let mut module = perry_hir::lower_module(&ast, path, path).unwrap();
            for import in &mut module.imports {
                if import.source.starts_with('/') {
                    import.resolved_path = Some(import.source.clone());
                    import.module_kind = perry_hir::ModuleKind::NativeCompiled;
                }
            }
            ctx.native_modules.insert(path.into(), module);
        }
        let folded = fold(&mut ctx, Path::new(modules[0].0));
        (folded, ctx)
    }

    const KEYS: (&str, &str) = (
        "/impconst/keys.ts",
        "export const ARGS = 'args'; export const LIMIT = 10;",
    );

    /// Names that only look like a loader leave the reads folded; the same
    /// module with a loader in it folds nothing.
    #[test]
    fn names_do_not_keep_the_reads_and_a_loader_does() {
        let entry = (
            "/impconst/entry.ts",
            "import { f } from '/impconst/user.ts'; console.log(f({}, Number));",
        );
        let body = "import { ARGS, LIMIT } from '/impconst/keys.ts'; \
                    export const f = (self: any, require: any) => [self[ARGS], require(ARGS), \
                    globalThis.Number.isInteger(LIMIT), self.constructor.cache];";
        let user = "/impconst/user.ts";
        let (found, ctx) = folded(&[entry, (user, body), KEYS]);
        assert_eq!((found.reads, found.modules, found.refused), (3, 1, 0));
        assert!(found.loaders.is_empty());
        let keys = perry_codegen::symbol_names::module_prefix(KEYS.0);
        assert_eq!(owners(&ctx, Path::new(user)), [(keys, "ARGS".to_string())]);
        assert!(owners(&ctx, Path::new(entry.0)).is_empty());

        let loader = (
            "/impconst/loader.ts",
            "export const g = (p: any) => p.getBuiltinModule;",
        );
        let importing = format!("import '{}'; {}", loader.0, entry.1);
        let (found, ctx) = folded(&[(entry.0, &importing), (user, body), KEYS, loader]);
        assert_eq!((found.reads, found.refused), (0, 1));
        assert_eq!(found.loaders.len(), 1);
        assert!(ctx.imported_const_owners.is_empty());

        // A loader in the importer itself runs after the exporter finished.
        let both = format!("{body} export const g = (p: any) => p.getBuiltinModule;");
        let (found, _) = folded(&[entry, (user, &both), KEYS]);
        assert_eq!((found.reads, found.refused), (3, 0));
    }

    /// The entry's evaluation state is no importer's to ask for.
    #[test]
    fn the_entry_offers_no_literal() {
        let (found, _) = folded(&[
            (
                "/impconst/entry.ts",
                "export const K = 'k'; export default 1;",
            ),
            (
                "/impconst/worker.ts",
                "import { K } from '/impconst/entry.ts'; console.log(K);",
            ),
        ]);
        assert_eq!(found, Folded::default());
    }
}
