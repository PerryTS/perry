//! What lowering notes about a program beside its HIR.
//!
//! The driver collects a module between [`begin_module`] and [`end_module`]:
//! what the module notes meanwhile is kept apart, and joins the program's
//! notes when the driver installs it ([`LoweringNotes::install`]). A question
//! is answered from both. Code lowered outside such a bracket (a macro, a
//! test) notes into the program directly.
//!
//! The program's notes are process-global because passes on worker threads
//! read them after the walk; a module is lowered and transformed on one
//! thread.

use perry_parser::reads::{self, Digest, Question};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::eval_classifier::{DeferredEvalSite, DeferredImports};
use crate::patched_builtins::{DirectCall, PatchedBuiltins};

#[derive(Clone, Debug, PartialEq)]
pub struct LoweringNotes {
    /// Sites deferred to a runtime error (#5206), each once: a module lowered
    /// more than once notes the same `(kind, location)`.
    pub(crate) deferred_sites: Vec<DeferredEvalSite>,
    /// [`crate::note_dynamic_function_reachable`].
    pub(crate) function_ctor_reached: bool,
    /// [`crate::eval_classifier::defer_import_bindings`], by module path.
    pub(crate) deferred_imports: Vec<(String, DeferredImports)>,
    /// [`crate::eval_classifier::note_symbol_exports`]:
    /// `(module path, exported name)`.
    pub(crate) symbol_exports: BTreeSet<(String, String)>,
    /// The direct calls of each lowered module, by source path. This is the
    /// one source of what the compiler rewrites: the driver's re-lower test
    /// (`static_queries_flip`), the run-time keys (`unnamed_bound_members`)
    /// and the members the runtime guard refuses to replace
    /// (`direct_members`).
    pub(crate) direct_calls: BTreeMap<String, BTreeSet<DirectCall>>,
}

impl LoweringNotes {
    const fn new() -> Self {
        Self {
            deferred_sites: Vec::new(),
            function_ctor_reached: false,
            deferred_imports: Vec::new(),
            symbol_exports: BTreeSet::new(),
            direct_calls: BTreeMap::new(),
        }
    }

    pub(crate) fn add_site(&mut self, site: DeferredEvalSite) {
        if !self.deferred_sites.contains(&site) {
            self.deferred_sites.push(site);
        }
    }

    /// Does the program contain a site that compiles code at run time?
    pub(crate) fn has_dynamic_code(&self) -> bool {
        self.function_ctor_reached
            || !self.deferred_imports.is_empty()
            || self.deferred_sites.iter().any(DeferredEvalSite::is_code)
    }

    /// Add one module's notes to the program's. Its direct calls replace the
    /// ones of its earlier lowering.
    pub fn install(self) {
        let Self {
            deferred_sites,
            function_ctor_reached,
            deferred_imports,
            symbol_exports,
            direct_calls,
        } = self;
        let mut program = program();
        for site in deferred_sites {
            program.add_site(site);
        }
        program.function_ctor_reached |= function_ctor_reached;
        program.deferred_imports.extend(deferred_imports);
        program.symbol_exports.extend(symbol_exports);
        program.direct_calls.extend(direct_calls);
    }
}

impl Default for LoweringNotes {
    fn default() -> Self {
        Self::new()
    }
}

static PROGRAM: Mutex<LoweringNotes> = Mutex::new(LoweringNotes::new());

thread_local! {
    static MODULE: RefCell<Option<LoweringNotes>> = const { RefCell::new(None) };
}

/// The program's notes, without those of a module still being collected.
pub(crate) fn program() -> MutexGuard<'static, LoweringNotes> {
    PROGRAM.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A build of a process that makes several starts: the program has no notes.
pub fn begin_build() {
    *program() = LoweringNotes::new();
}

/// Keep what this thread notes from here on apart.
pub fn begin_module() {
    MODULE.with(|module| *module.borrow_mut() = Some(LoweringNotes::new()));
}

/// What the thread noted since [`begin_module`].
pub fn end_module() -> LoweringNotes {
    MODULE.with(|module| module.borrow_mut().take().unwrap_or_default())
}

pub(crate) fn note<R>(write: impl FnOnce(&mut LoweringNotes) -> R) -> R {
    MODULE.with(|module| match module.borrow_mut().as_mut() {
        Some(module) => write(module),
        None => write(&mut program()),
    })
}

/// Does `test` hold of the program so far, the module being collected
/// included? An answer the program's notes gave joins the log of the module.
pub(crate) fn any<K>(key: K, test: fn(&LoweringNotes, &K) -> bool) -> bool
where
    K: std::fmt::Debug + Send + Sync + 'static,
{
    if MODULE.with(|module| module.borrow().as_ref().is_some_and(|own| test(own, &key))) {
        return true;
    }
    let holds = test(&program(), &key);
    note_asked(key, test, holds);
    holds
}

/// Note a question the program's notes answered with `holds`.
fn note_asked<K>(key: K, test: fn(&LoweringNotes, &K) -> bool, holds: bool)
where
    K: std::fmt::Debug + Send + Sync + 'static,
{
    struct Asked<K>(K, fn(&LoweringNotes, &K) -> bool);
    impl<K: std::fmt::Debug + Send + Sync> Question for Asked<K> {
        fn name(&self) -> String {
            format!("lowering notes, {:?}", self.0)
        }
        fn again(&self, _: &dyn std::any::Any) -> Digest {
            reads::digest_of(&(self.1)(&program(), &self.0))
        }
    }
    reads::note_state(|| (Arc::new(Asked(key, test)), reads::digest_of(&holds)));
}

/// Does `test` hold of a direct call of the program so far?
pub(crate) fn any_direct_call(
    set: &PatchedBuiltins,
    test: fn(&DirectCall, &PatchedBuiltins) -> bool,
) -> bool {
    let holds = with_direct_calls(|mut calls| Iterator::any(&mut calls, |call| test(call, set)));
    if reads::capturing() {
        note_asked(
            WrittenSet(Arc::new(set.clone()), test),
            |notes, WrittenSet(set, test)| {
                let mut calls = notes.direct_calls.values().flatten();
                calls.any(|call| test(call, set))
            },
            holds,
        );
    }
    holds
}

/// The set a module's direct calls are held against.
struct WrittenSet(
    Arc<PatchedBuiltins>,
    fn(&DirectCall, &PatchedBuiltins) -> bool,
);

impl std::fmt::Debug for WrittenSet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "a direct call written in {:?}",
            self.0.len_without_statics()
        )
    }
}

/// The direct calls of the program so far.
pub(crate) fn with_direct_calls<R>(
    read: impl FnOnce(&mut dyn Iterator<Item = &DirectCall>) -> R,
) -> R {
    MODULE.with(|module| {
        let module = module.borrow();
        let own = module.as_ref().map(|module| &module.direct_calls);
        let program = program();
        let others = program
            .direct_calls
            .iter()
            .filter(|(path, _)| own.is_none_or(|own| !own.contains_key(*path)))
            .map(|(_, calls)| calls);
        let own = own.into_iter().flat_map(|own| own.values());
        read(&mut others.chain(own).flatten())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn site(location: &str) -> DeferredEvalSite {
        DeferredEvalSite {
            kind: "import(...)".to_string(),
            location: location.to_string(),
            detail: None,
            remedy: None,
        }
    }

    #[test]
    fn a_modules_notes_join_the_programs_when_installed() {
        let known = |at: &str| any(site(at), |notes, site| notes.deferred_sites.contains(site));
        let in_program = |at: &str| program().deferred_sites.contains(&site(at));
        begin_module();
        note(|notes| notes.add_site(site("lowering_notes.ts:1")));
        assert!(known("lowering_notes.ts:1"));
        assert!(!in_program("lowering_notes.ts:1"));
        let notes = end_module();
        assert!(!known("lowering_notes.ts:1"));
        notes.install();
        assert!(in_program("lowering_notes.ts:1"));
        // Lowered again: the same site.
        begin_module();
        note(|notes| notes.add_site(site("lowering_notes.ts:1")));
        end_module().install();
        let mut program = program();
        let before = program.deferred_sites.len();
        program
            .deferred_sites
            .retain(|s| s != &site("lowering_notes.ts:1"));
        assert_eq!(program.deferred_sites.len(), before - 1);
    }

    #[test]
    fn a_module_lowered_again_replaces_its_direct_calls() {
        let path = "/lowering_notes_again.ts";
        begin_module();
        note(|notes| {
            notes.direct_calls.insert(path.into(), BTreeSet::new());
        });
        end_module().install();
        assert!(program().direct_calls.remove(path).is_some());
    }
}
