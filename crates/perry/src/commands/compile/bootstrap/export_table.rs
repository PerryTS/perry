//! ResolveExport over the compiled modules of one graph, for the import
//! checks of `named_exports`: an exported name is resolved once per graph,
//! however many modules import it.

use super::super::CompilationContext;
use super::super::collect_modules::walk_view::WalkView;
use super::super::kept_answers::{Asked, KeptAnswers, Request};
use super::kept_links::Linked;
use perry_hir::{Export, ImportSpecifier, ModuleKind, TypeExport};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// What `ResolveExport` (ECMA-262 16.2.1.7.2.2) finds for one export name.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Availability<'a> {
    /// The export binds a value. `Some` names the binding (the declaring
    /// module and its local name, or a module's namespace object) when the
    /// export resolves to a declaration perry can see; `None` when it ends in
    /// an imported binding, whose identity this check does not follow.
    Present(Option<(usize, &'a str)>),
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
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Space {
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

/// Name -> the modules, and the specifier there.
type Augmentations<'a> = HashMap<&'a str, Vec<(usize, &'a str)>>;

/// The exports of every module of the graph. It lives as long as the module
/// map is unedited.
pub(super) struct ExportTable<'a> {
    ctx: &'a CompilationContext,
    /// The modules, and each other path an export leads to.
    nodes: Vec<Node<'a>>,
    index: HashMap<PathBuf, usize>,
    answers: KeptAnswers<(usize, &'a str, Space), Availability<'a>>,
    /// Name -> the modules (and the specifier there) whose module
    /// augmentations declare it.
    augmentations: Option<Rc<Augmentations<'a>>>,
}

struct Node<'a> {
    path: PathBuf,
    /// `None`: not compiled from source in this graph.
    module: Option<Linked<'a>>,
    declared: Option<Rc<Declared<'a>>>,
    /// Where the specifiers asked for so far lead from here.
    leads: HashMap<String, Option<(usize, ModuleKind)>>,
}

/// What a module itself says about its exports.
#[derive(Default)]
struct Declared<'a> {
    names: HashMap<&'a str, Entries<'a>>,
    /// The `export *` targets; `None` is one not compiled from source.
    stars: Vec<Option<usize>>,
    /// Position of `export =` in `Module::type_exports`.
    assignment: Option<usize>,
}

/// The entries for one name, in source order.
#[derive(Default)]
struct Entries<'a> {
    values: Vec<&'a Export>,
    types: Vec<(usize, &'a TypeExport)>,
}

/// Fold one more finding into a lookup's running result: Unknown outranks
/// TypeOnly, which outranks Absent. Present and Ambiguous end the lookup.
fn merge<'a>(result: &mut Availability<'a>, found: Availability<'a>) {
    match found {
        Availability::Unknown => *result = Availability::Unknown,
        Availability::TypeOnly if *result == Availability::Absent => *result = found,
        _ => {}
    }
}

impl<'a> ExportTable<'a> {
    pub(super) fn of(ctx: &'a CompilationContext) -> Self {
        let mut table = Self {
            ctx,
            nodes: Vec::with_capacity(ctx.native_modules.len()),
            index: HashMap::with_capacity(ctx.native_modules.len()),
            answers: KeptAnswers::default(),
            augmentations: None,
        };
        for (path, module) in &ctx.native_modules {
            table.add(path.clone(), Some(Linked::of(module)));
        }
        table
    }

    fn add(&mut self, path: PathBuf, module: Option<Linked<'a>>) -> usize {
        let node = self.nodes.len();
        self.index.insert(path.clone(), node);
        self.nodes.push(Node {
            path,
            module,
            declared: None,
            leads: HashMap::new(),
        });
        node
    }

    fn node(&mut self, path: &Path) -> usize {
        match self.index.get(path) {
            Some(&node) => node,
            None => self.add(path.to_path_buf(), None),
        }
    }

    /// `ResolveExport(name)` of the compiled module at `path`.
    pub(super) fn resolve(&mut self, path: &Path, name: &'a str, space: Space) -> Availability<'a> {
        let node = self.node(path);
        self.resolve_in(node, name, space, None)
    }

    /// The module `source` names from `node`.
    fn target(&mut self, node: usize, source: &str) -> Option<(usize, ModuleKind)> {
        if let Some(known) = self.nodes[node].leads.get(source) {
            return *known;
        }
        let answer = WalkView::of(self.ctx).leads_to(source, &self.nodes[node].path);
        let answer = answer.map(|(target, kind)| (self.node(&target), kind));
        let leads = &mut self.nodes[node].leads;
        leads.insert(source.to_owned(), answer);
        answer
    }

    /// As [`Self::target`], when it is compiled from source.
    fn compiled_target(&mut self, node: usize, source: &str) -> Option<usize> {
        match self.target(node, source) {
            Some((target, ModuleKind::NativeCompiled)) => Some(target),
            _ => None,
        }
    }

    fn declared(&mut self, node: usize, module: Linked<'a>) -> Rc<Declared<'a>> {
        if let Some(declared) = &self.nodes[node].declared {
            return declared.clone();
        }
        let mut declared = Declared::default();
        for export in module.exports() {
            let name = match export {
                Export::Named { exported, .. } | Export::ReExport { exported, .. } => exported,
                Export::NamespaceReExport { name, .. } => name,
                Export::ExportAll { source } => {
                    let target = self.compiled_target(node, source);
                    declared.stars.push(target);
                    continue;
                }
            };
            declared.names.entry(name).or_default().values.push(export);
        }
        for (position, entry) in module.type_exports().iter().enumerate() {
            match entry {
                TypeExport::Name { exported } | TypeExport::From { exported, .. } => {
                    let entries = declared.names.entry(exported).or_default();
                    entries.types.push((position, entry));
                }
                TypeExport::Assignment => {
                    declared.assignment.get_or_insert(position);
                }
            }
        }
        let declared = Rc::new(declared);
        self.nodes[node].declared = Some(declared.clone());
        declared
    }

    fn resolve_in(
        &mut self,
        node: usize,
        name: &'a str,
        space: Space,
        mut asking: Option<&mut Request>,
    ) -> Availability<'a> {
        let Some(module) = self.nodes[node].module else {
            return Availability::Unknown;
        };
        let declared = self.declared(node, module);
        let entries = declared.names.get(name);
        if entries.is_none() && (declared.stars.is_empty() || name == "default") {
            // The module's own list is the whole answer.
            return self.undeclared(node, module, name, space, &declared);
        }
        let key = (node, name, space);
        let mut request = match self.answers.ask(key, asking.as_deref_mut()) {
            Asked::Known(answer) => return answer,
            Asked::Circular => return Availability::Absent,
            Asked::New(request) => request,
        };
        let answer = self.compute(node, module, name, space, &declared, &mut request);
        self.answers.finish(key, request, &answer, asking);
        answer
    }

    /// Local and indirect exports first, then every `export *`, which must
    /// agree on one binding, then what only the type checker sees.
    fn compute(
        &mut self,
        node: usize,
        module: Linked<'a>,
        name: &'a str,
        space: Space,
        declared: &Declared<'a>,
        request: &mut Request,
    ) -> Availability<'a> {
        let entries = declared.names.get(name);
        let mut result = Availability::Absent;
        for export in entries.iter().flat_map(|entries| &entries.values) {
            match export {
                Export::Named { local, .. } => {
                    if module.is_type_only_export_binding(local) {
                        merge(&mut result, Availability::TypeOnly);
                        continue;
                    }
                    let imported_binding = module.imports().iter().any(|import| {
                        !import.type_only
                            && import.specifiers.iter().any(|specifier| match specifier {
                                ImportSpecifier::Named { local: l, .. }
                                | ImportSpecifier::Default { local: l }
                                | ImportSpecifier::Namespace { local: l } => l == local,
                            })
                    });
                    return Availability::Present(
                        (!imported_binding).then_some((node, local.as_str())),
                    );
                }
                Export::NamespaceReExport { source, .. } => {
                    let target = self.compiled_target(node, source);
                    return Availability::Present(target.map(|t| (t, "*namespace*")));
                }
                Export::ReExport {
                    source, imported, ..
                } => match self.follow(node, source, imported, space, request) {
                    found @ (Availability::Present(_) | Availability::Ambiguous) => return found,
                    found => merge(&mut result, found),
                },
                Export::ExportAll { .. } => {}
            }
        }
        if name != "default" {
            let mut star: Option<Option<(usize, &'a str)>> = None;
            for target in &declared.stars {
                let found = match target {
                    // The record binding of a wrapped CommonJS module is no
                    // export of the module.
                    Some(target)
                        if perry_hir::is_cjs_record_export(name)
                            && self.nodes[*target]
                                .module
                                .is_some_and(|module| module.is_commonjs_wrap()) =>
                    {
                        Availability::Absent
                    }
                    Some(target) => self.resolve_in(*target, name, space, Some(&mut *request)),
                    None => Availability::Unknown,
                };
                match found {
                    Availability::Ambiguous => return Availability::Ambiguous,
                    Availability::Present(binding) => match star {
                        None => star = Some(binding),
                        Some(Some(first)) if binding.is_some_and(|b| b != first) => {
                            return Availability::Ambiguous;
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
        if result != Availability::Absent {
            return result;
        }
        if space == Space::Type && !type_exports_unreadable(&self.nodes[node].path, module) {
            for (position, entry) in entries.iter().flat_map(|entries| &entries.types) {
                if declared.assignment.is_some_and(|at| at < *position) {
                    return Availability::Unknown;
                }
                match entry {
                    TypeExport::Name { .. } => return Availability::TypeOnly,
                    TypeExport::From {
                        source, imported, ..
                    } => match self.follow(node, source, imported, space, request) {
                        found @ (Availability::Present(_) | Availability::Ambiguous) => {
                            return found;
                        }
                        found => merge(&mut result, found),
                    },
                    TypeExport::Assignment => {}
                }
            }
        }
        match self.undeclared(node, module, name, space, declared) {
            Availability::Absent => result,
            found => found,
        }
    }

    /// The answer for a name that no entry and no `export *` of the module
    /// leads to.
    fn undeclared(
        &mut self,
        node: usize,
        module: Linked<'_>,
        name: &str,
        space: Space,
        declared: &Declared<'a>,
    ) -> Availability<'a> {
        match space {
            Space::Value => Availability::Absent,
            Space::Link if module.is_commonjs_wrap() => Availability::Unknown,
            Space::Link => Availability::Absent,
            Space::Type if type_exports_unreadable(&self.nodes[node].path, module) => {
                Availability::Unknown
            }
            Space::Type if declared.assignment.is_some() => Availability::Unknown,
            Space::Type if self.augmented(node, name) => Availability::TypeOnly,
            Space::Type => Availability::Absent,
        }
    }

    /// Whether a module augmentation anywhere in the program (`declare module
    /// "source" { ... }` whose `source` resolves to `node`) declares `name`:
    /// tsc merges it into that module's exports.
    fn augmented(&mut self, node: usize, name: &str) -> bool {
        let augmentations = match &self.augmentations {
            Some(augmentations) => augmentations.clone(),
            None => {
                let mut declared: HashMap<&'a str, Vec<(usize, &'a str)>> = HashMap::new();
                for (declaring, node) in self.nodes.iter().enumerate() {
                    for augmentation in node.module.iter().flat_map(|m| m.type_augmentations()) {
                        for name in &augmentation.names {
                            let sources = declared.entry(name).or_default();
                            sources.push((declaring, &augmentation.source));
                        }
                    }
                }
                self.augmentations.insert(Rc::new(declared)).clone()
            }
        };
        augmentations.get(name).is_some_and(|sources| {
            sources.iter().any(|(declaring, source)| {
                self.target(*declaring, source)
                    .is_some_and(|(target, _)| target == node)
            })
        })
    }

    /// `ResolveExport(name)` of the module `source` names from `node`; a target
    /// that is not compiled from source (builtin, native, unresolved) is Unknown.
    fn follow(
        &mut self,
        node: usize,
        source: &str,
        name: &'a str,
        space: Space,
        request: &mut Request,
    ) -> Availability<'a> {
        match self.compiled_target(node, source) {
            Some(target) => self.resolve_in(target, name, space, Some(request)),
            None => Availability::Unknown,
        }
    }
}

/// Whether the types `path` exports are not all in `Module::type_exports`.
fn type_exports_unreadable(path: &Path, module: Linked<'_>) -> bool {
    module.is_commonjs_wrap()
        || !super::named_exports::is_typescript_importer(path)
        || is_declaration_file(path)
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
