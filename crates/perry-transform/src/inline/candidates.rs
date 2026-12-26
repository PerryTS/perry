//! What a module offers for inlining: method and function candidates, and the
//! lookup of the cross-module ones.

use super::cross_module::rewrite_candidate_function;
use super::ImportOrigin;
use perry_hir::lexical_frames::{relocated_class, FrameIds};
use perry_hir::source_positions::ForeignPositions;
use perry_hir::types::{FuncId, LocalId};
use perry_hir::walker::{function_for_each_expr, module_for_each_expr, walk_expr_children};
use perry_hir::{
    Class, Expr, Function, FunctionSourceMetadata, Module, NativeFunctionSource, Stmt,
};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Debug;
use std::sync::Arc;

/// Information about a method that can be inlined
#[derive(Clone, Debug)]
pub struct MethodCandidate {
    pub func: Function,
    /// The index of the `this` parameter (if present)
    pub this_param_id: Option<LocalId>,
    /// True only when a direct prototype-method inline preserves normal
    /// property lookup for this method name. Instance fields, computed fields,
    /// and accessors can all shadow `obj.method` before the prototype method.
    pub method_lookup_safe: bool,
    /// Imports referenced by this method, installed only when a call site
    /// actually inlines it (#11244).
    pub required_extern_imports: Vec<(String, ImportOrigin)>,
}

/// One named import used by a cross-module function candidate.
///
/// Keeping both names matters for aliased imports: the candidate body refers
/// to `local`, while a destination module must import `imported` from the
/// resolved source module (possibly under a fresh collision-free alias).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct RequiredExternImport {
    pub local: String,
    pub imported: String,
    pub origin: ImportOrigin,
}
/// A small exported function plus the bounded same-module helper graph it
/// needs. The graph is localized into an importing module under fresh IDs,
/// which gives the ordinary inliner a valid fallback call if a particular
/// call site cannot be expanded.
#[derive(Clone, Debug)]
pub struct FunctionCandidate {
    pub source_module: String,
    /// The source module's tables, one copy for all its candidates.
    pub native_function_kinds: Arc<HashMap<FuncId, u32>>,
    pub native_function_sources: Arc<HashMap<FuncId, perry_hir::NativeFunctionSource>>,
    pub source_texts: Arc<HashMap<FuncId, perry_hir::FunctionSourceMetadata>>,
    pub root_id: FuncId,
    pub functions: Vec<Function>,
    pub required_extern_imports: Vec<RequiredExternImport>,
}

impl MethodCandidate {
    /// The candidate as an importer's copy of it is: equal for two that
    /// differ only in where their source stands.
    pub fn copied(&self) -> Self {
        let mut copy = self.clone();
        ForeignPositions::apart().function(&mut copy.func);
        copy
    }
}

/// The rows of a source module's tables for one of its functions.
type TableRows<'a> = (
    Option<u32>,
    Option<&'a NativeFunctionSource>,
    Option<&'a FunctionSourceMetadata>,
);

impl FunctionCandidate {
    pub(super) fn table_rows(&self, id: FuncId) -> TableRows<'_> {
        (
            self.native_function_kinds.get(&id).copied(),
            self.native_function_sources.get(&id),
            self.source_texts.get(&id),
        )
    }

    /// All an importer's copy takes from the candidate: the functions with
    /// positions relative to each other's, and the table rows of these
    /// functions and their closures. The rows go into the copy as they are,
    /// with the positions they name.
    pub fn copied(&self) -> impl Debug + '_ {
        let mut positions = ForeignPositions::apart();
        let (mut closures, mut next_id) = (HashMap::new(), 0);
        let copy = |function: &Function| {
            let mut copy = function.clone();
            rewrite_candidate_function(
                &mut copy,
                &HashMap::new(),
                &HashMap::new(),
                &mut closures,
                &mut next_id,
            );
            positions.function(&mut copy);
            copy
        };
        let functions: Vec<_> = self.functions.iter().map(copy).collect();
        let own = self.functions.iter().map(|function| function.id);
        let ids: BTreeSet<_> = own.chain(closures.into_keys()).collect();
        let rows: Vec<_> = ids
            .into_iter()
            .map(|id| (id, self.table_rows(id)))
            .collect();
        (
            &self.source_module,
            self.root_id,
            functions,
            &self.required_extern_imports,
            rows,
        )
    }
}

/// The copy of a content-addressed shape class with `id` in another module.
pub(super) fn shape_class_copy(
    class: &Class,
    id: perry_hir::ClassId,
    frame_ids: &mut FrameIds,
    positions: &mut ForeignPositions,
) -> Class {
    let mut copy = class.clone();
    copy.id = id;
    relocated_class(&mut copy, frame_ids);
    positions.class(&mut copy);
    copy
}

/// The shape class as an importer's copy of it is, looked at by itself.
pub fn copied_shape_class(class: &Class) -> Class {
    shape_class_copy(
        class,
        0,
        &mut FrameIds::apart(),
        &mut ForeignPositions::apart(),
    )
}

/// An import a method candidate requires: the class, the name, its origin.
pub type MethodImport = (String, String, ImportOrigin);

/// The cross-module method candidates an importing module sees.
pub trait MethodCandidates {
    /// Those of the class of this name, in the order of their names.
    fn of_class(&self, class: &str) -> Vec<(&str, &MethodCandidate)>;

    /// The anon-shape classes any candidate's body constructs, by name.
    fn shape_classes(&self) -> BTreeSet<String>;

    /// The imports any candidate requires.
    fn required_imports(&self) -> BTreeSet<MethodImport>;
}

impl MethodCandidates for HashMap<(String, String), MethodCandidate> {
    fn of_class(&self, class: &str) -> Vec<(&str, &MethodCandidate)> {
        let of_class = self.iter().filter(|((of, _), _)| of == class);
        let mut methods: Vec<_> = of_class.map(|((_, name), c)| (name.as_str(), c)).collect();
        methods.sort_unstable_by_key(|&(name, _)| name);
        methods
    }

    fn shape_classes(&self) -> BTreeSet<String> {
        let mut names = BTreeSet::new();
        for candidate in self.values() {
            collect_anon_refs(&candidate.func.body, &mut names);
        }
        names
    }

    fn required_imports(&self) -> BTreeSet<MethodImport> {
        let imports = self.iter().flat_map(|((class, _), candidate)| {
            let required = candidate.required_extern_imports.iter();
            required.map(|(name, origin)| (class.clone(), name.clone(), origin.clone()))
        });
        imports.collect()
    }
}

/// The candidates a call in `module` can reach, by class. The inliner looks a
/// method up by the class of a `new` ([`super::exact_receivers`]), one of the
/// module or of a body copied into it, and by the module's own classes.
pub(super) fn methods_in_reach<'a>(
    module: &Module,
    methods: &'a dyn MethodCandidates,
) -> BTreeMap<String, Vec<(&'a str, &'a MethodCandidate)>> {
    fn constructed(expr: &Expr, classes: &mut BTreeSet<String>) {
        if let Expr::New { class_name, .. } = expr
            && !classes.contains(class_name)
        {
            classes.insert(class_name.clone());
        }
    }
    let mut classes: BTreeSet<String> = module.classes.iter().map(|c| c.name.clone()).collect();
    module_for_each_expr(module, &mut |expr| constructed(expr, &mut classes));
    let mut reached = BTreeMap::new();
    while let Some(class) = classes.pop_first() {
        if reached.contains_key(&class) {
            continue;
        }
        let of_class = methods.of_class(&class);
        for (_, candidate) in &of_class {
            function_for_each_expr(&candidate.func, &mut |expr| constructed(expr, &mut classes));
        }
        reached.insert(class, of_class);
    }
    reached
}

/// The anon-shape classes `stmts` construct, by name.
pub fn collect_anon_refs(stmts: &[Stmt], out: &mut BTreeSet<String>) {
    for s in stmts {
        walk_stmt_exprs(s, &mut |e| collect_anon_refs_in_expr(e, out));
    }
}

fn collect_anon_refs_in_expr(e: &Expr, out: &mut BTreeSet<String>) {
    if let Expr::New { class_name, .. } = e {
        if class_name.starts_with("__AnonShape_") {
            out.insert(class_name.clone());
        }
    }
    walk_expr_children(e, &mut |c| collect_anon_refs_in_expr(c, out));
}

fn walk_stmt_exprs(s: &Stmt, f: &mut impl FnMut(&Expr)) {
    match s {
        Stmt::Let { init, .. } => {
            if let Some(e) = init {
                f(e);
            }
        }
        Stmt::Expr(e) | Stmt::Throw(e) | Stmt::Return(Some(e), _) => f(e),
        Stmt::Return(None, _) | Stmt::Break | Stmt::Continue => {}
        Stmt::LabeledBreak(_) | Stmt::LabeledContinue(_) => {}
        Stmt::If {
            condition,
            then_branch,
            else_branch,
        } => {
            f(condition);
            for s in then_branch {
                walk_stmt_exprs(s, f);
            }
            if let Some(eb) = else_branch {
                for s in eb {
                    walk_stmt_exprs(s, f);
                }
            }
        }
        Stmt::While { condition, body } | Stmt::DoWhile { body, condition } => {
            f(condition);
            for s in body {
                walk_stmt_exprs(s, f);
            }
        }
        Stmt::For {
            init,
            condition,
            update,
            body,
        } => {
            if let Some(s) = init {
                walk_stmt_exprs(s, f);
            }
            if let Some(c) = condition {
                f(c);
            }
            if let Some(u) = update {
                f(u);
            }
            for s in body {
                walk_stmt_exprs(s, f);
            }
        }
        Stmt::Switch {
            discriminant,
            cases,
            ..
        } => {
            f(discriminant);
            for c in cases {
                if let Some(t) = &c.test {
                    f(t);
                }
                for s in &c.body {
                    walk_stmt_exprs(s, f);
                }
            }
        }
        Stmt::Try {
            body,
            catch,
            finally,
            ..
        } => {
            for s in body {
                walk_stmt_exprs(s, f);
            }
            if let Some(c) = catch {
                for s in &c.body {
                    walk_stmt_exprs(s, f);
                }
            }
            if let Some(fi) = finally {
                for s in fi {
                    walk_stmt_exprs(s, f);
                }
            }
        }
        Stmt::Labeled { body, .. } => walk_stmt_exprs(body.as_ref(), f),
        Stmt::PreallocateBoxes(_) | Stmt::PreallocateTdzBoxes(_) | Stmt::ReleaseBoxes(_) => {}
    }
}

/// The content-addressed shape classes an importing module sees, by name.
pub trait ShapeClasses {
    fn shape_class(&self, name: &str) -> Option<&Class>;
}

impl ShapeClasses for HashMap<String, &Class> {
    fn shape_class(&self, name: &str) -> Option<&Class> {
        self.get(name).copied()
    }
}

/// The cross-module function candidates an importing module sees, by
/// (resolved module path, exported name).
pub trait FunctionCandidates {
    fn candidate(&self, key: &(String, String)) -> Option<&FunctionCandidate>;
    fn is_empty(&self) -> bool;
}

impl FunctionCandidates for HashMap<(String, String), FunctionCandidate> {
    fn candidate(&self, key: &(String, String)) -> Option<&FunctionCandidate> {
        self.get(key)
    }

    fn is_empty(&self) -> bool {
        HashMap::is_empty(self)
    }
}
