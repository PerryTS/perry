//! What the passes over the finished program learn of each module.
//!
//! Two passes after the walks read every module again: feature detection
//! ([`super::collect_modules::feature_detect`]) and the births pre-pass
//! (`run_pipeline::static_shapes`). What each learns of one module follows
//! from the module's own inputs and from the answers to the questions it
//! asked. A `perry dev` session keeps the result with both, and the next build
//! takes it over when the inputs are the same and every question still has its
//! answer. A one-shot compile keeps nothing.

use std::collections::HashMap;
use std::fmt::Debug;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use anyhow::Result;

use super::bootstrap::KeptLinks;
use super::collect_modules::feature_detect::FeaturePass;
use super::dev_session::verify_requested;
use super::kept_build::KeptBuild;
use super::link::KeptLink;
use super::object_cache::KeptEntries;
use super::run_pipeline::{
    AtomCensuses, BirthsPass, KeptCensus, KeptDynamicImports, KeptSymbols, KeptTables,
};

/// What a session keeps of the passes, from its last build.
#[derive(Default)]
pub(crate) struct KeptPasses {
    pub(super) features: FeaturePass,
    /// The modules scanned again for the generic calls they keep.
    pub(super) final_features: FeaturePass,
    pub(super) births: BirthsPass,
    pub(super) censuses: AtomCensuses,
    pub(super) symbols: KeptSymbols,
    /// All that comes after the walks.
    pub(super) build: KeptBuild,
    pub(super) link: KeptLink,
    pub(super) facts: KeptFacts,
    pub(super) exports: KeptTables,
    pub(super) dynamic_imports: KeptDynamicImports,
    pub(super) census: KeptCensus,
    pub(super) cache_entries: KeptEntries,
    pub(super) links: KeptLinks,
}

/// What the passes that only read the modules find in each. They are given
/// the module and nothing else, so what they find follows from its content.
#[derive(Default)]
pub(crate) struct KeptFacts {
    pub(super) methods: FactsOf<(MethodNames, MethodNames)>,
    pub(super) literals: FactsOf<LiteralFacts>,
    pub(super) return_shapes: FactsOf<HashMap<String, String>>,
    pub(super) realm: FactsOf<perry_hir::realm_reach::RealmReach>,
}

type MethodNames = HashMap<String, Vec<String>>;

/// The exported literals, and the names exported again from another module.
type LiteralFacts = (
    HashMap<String, perry_codegen::ExportedObjectLiteralCapability>,
    Vec<(String, String)>,
);

/// Kept by the module's content and its source positions.
pub(crate) type FactsOf<Facts> = PassResults<(u64, u64), (), Facts>;

impl<Facts: Clone + PartialEq + Debug> FactsOf<Facts> {
    /// What `find` finds in the module at `path`: what it found in the build
    /// before when that module had the same `identity`. The lines of the
    /// optimization report are written while a pass runs, so a build that
    /// writes them takes nothing over.
    pub(super) fn of(
        kept: Option<&Self>,
        path: &Path,
        identity: Option<&Identity>,
        find: impl FnOnce() -> Facts,
    ) -> Result<Facts> {
        let kept = kept.zip(identity);
        let Some((kept, identity)) = kept.filter(|_| !perry_codegen::opt_report::enabled()) else {
            return Ok(find());
        };
        let input = (identity.hash, identity.places.unmoved());
        kept.result(
            path,
            input,
            |()| true,
            || {
                Ok(PassResult {
                    questions: (),
                    result: find(),
                })
            },
        )
    }
}

/// What tells a module apart from what it was in the build before: the hash
/// of its content, and its source positions.
#[derive(Clone)]
pub(crate) struct Identity {
    pub(super) hash: u64,
    pub(super) places: Arc<perry_hir::stable_hash::Places>,
}

impl Identity {
    pub(super) fn of(module: &perry_hir::Module) -> Self {
        let (hash, places) = perry_hir::stable_hash::identify_module(module);
        Self {
            hash,
            places: Arc::new(places),
        }
    }
}

/// The identities of a program's modules, for the passes between two changes
/// of the HIR. Empty where nothing is kept.
#[derive(Clone, Default)]
pub(crate) struct Identities(HashMap<PathBuf, Identity>);

impl Identities {
    /// The identities of `modules` as they are now, for a build that keeps
    /// results.
    pub(super) fn now(kept: Option<&KeptPasses>, modules: &perry_hir::ModuleMap) -> Self {
        use rayon::prelude::*;
        if kept.is_none() {
            return Self::default();
        }
        let of = |(path, module): (&PathBuf, &Arc<perry_hir::Module>)| {
            (path.clone(), Identity::of(module))
        };
        Self(modules.shared().par_iter().map(of).collect())
    }

    pub(super) fn get(&self, path: &Path) -> Option<&Identity> {
        self.0.get(path)
    }

    /// The identity of `module` at `path`: the one it had when these were
    /// taken. `PERRY_DEV_VERIFY` checks that nothing changed it since.
    pub(super) fn of(&self, path: &Path, module: &perry_hir::Module) -> Identity {
        let Some(then) = self.get(path) else {
            return Identity::of(module);
        };
        if verify_requested() {
            let now = Identity::of(module);
            assert!(
                now.hash == then.hash && now.places.positions() == then.places.positions(),
                "dev session: {} changed after its HIR was final",
                path.display()
            );
        }
        then.clone()
    }
}

type ResultsByModule<Input, Questions, Output> =
    HashMap<PathBuf, (Input, PassResult<Questions, Output>)>;

/// One pass's results, by module.
pub(crate) struct PassResults<Input, Questions, Output> {
    modules: Mutex<ResultsByModule<Input, Questions, Output>>,
    taken_over: AtomicUsize,
}

/// What a pass learned of a module, and what it asked to learn it.
pub(crate) struct PassResult<Questions, Output> {
    pub(super) questions: Questions,
    pub(super) result: Output,
}

impl<Input, Questions, Output> Default for PassResults<Input, Questions, Output> {
    fn default() -> Self {
        Self {
            modules: Mutex::default(),
            taken_over: AtomicUsize::new(0),
        }
    }
}

impl<Input: PartialEq, Questions: PartialEq + Debug, Output: Clone + PartialEq + Debug>
    PassResults<Input, Questions, Output>
{
    fn modules(&self) -> MutexGuard<'_, ResultsByModule<Input, Questions, Output>> {
        self.modules.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The result for the module at `path`: the one of the build before where
    /// `input` is the same and `answered_again` holds of its questions, else
    /// what `compute` finds now. `PERRY_DEV_VERIFY` computes in any case and
    /// fails when a result that would be taken over is another, or rests on
    /// other questions: one the kept result lacks would let it go stale later.
    pub(super) fn result(
        &self,
        path: &Path,
        input: Input,
        answered_again: impl FnOnce(&Questions) -> bool,
        compute: impl FnOnce() -> Result<PassResult<Questions, Output>>,
    ) -> Result<Output> {
        let earlier = self.modules().remove(path);
        let same = earlier
            .filter(|(then, earlier)| *then == input && answered_again(&earlier.questions))
            .map(|(_, earlier)| earlier);
        if same.is_some() {
            self.taken_over.fetch_add(1, Ordering::Relaxed);
        }
        let now = match same {
            Some(same) if verify_requested() => {
                let anew = compute()?;
                anyhow::ensure!(
                    anew.result == same.result,
                    "dev session: a kept result of {} is not what a full build finds: {}",
                    path.display(),
                    first_difference(&same.result, &anew.result)
                );
                anyhow::ensure!(
                    anew.questions == same.questions,
                    "dev session: a kept result of {} rests on other questions than in a full build: {}",
                    path.display(),
                    first_difference(&same.questions, &anew.questions)
                );
                anew
            }
            Some(same) => same,
            None => compute()?,
        };
        let result = now.result.clone();
        self.modules().insert(path.to_owned(), (input, now));
        Ok(result)
    }

    /// Whether a result of `path` is kept.
    #[cfg(test)]
    pub(super) fn keeps(&self, path: &Path) -> bool {
        self.modules().contains_key(path)
    }

    /// The pass is done: forget the modules that are not `in_program` any
    /// more.
    pub(super) fn finish(&self, pass: &str, in_program: impl Fn(&Path) -> bool) {
        let mut modules = self.modules();
        modules.retain(|path, _| in_program(path));
        let taken_over = self.taken_over.swap(0, Ordering::Relaxed);
        if verify_requested() && taken_over > 0 {
            eprintln!(
                "dev session verified: {pass}, {taken_over} of {} modules",
                modules.len()
            );
        }
    }
}

/// Where the texts of two results part.
fn first_difference(kept: &impl Debug, now: &impl Debug) -> String {
    let (kept, now) = (format!("{kept:?}"), format!("{now:?}"));
    let same = kept.chars().zip(now.chars()).take_while(|(a, b)| a == b);
    let from = same.count().saturating_sub(60);
    let part = |text: &str| text.chars().skip(from).take(160).collect::<String>();
    format!("kept ..{}.., now ..{}..", part(&kept), part(&now))
}

#[cfg(test)]
mod tests {
    use super::*;

    type Results = PassResults<u64, Vec<(u32, u32)>, String>;

    fn ask(results: &Results, input: u64, answers: &[u32], finds: &str) -> (String, bool) {
        let mut computed = false;
        let result = results
            .result(
                Path::new("/a.ts"),
                input,
                |asked| asked.iter().all(|(at, was)| answers[*at as usize] == *was),
                || {
                    computed = true;
                    Ok(PassResult {
                        questions: vec![(1, answers[1])],
                        result: finds.to_owned(),
                    })
                },
            )
            .unwrap();
        (result, computed)
    }

    #[test]
    fn a_result_is_kept_while_its_input_and_the_asked_answers_stay() {
        let results = Results::default();
        assert_eq!(ask(&results, 7, &[0, 0], "one"), ("one".into(), true));
        assert_eq!(ask(&results, 7, &[0, 0], "two"), ("one".into(), false));
        // An answer the module did not ask for.
        assert_eq!(ask(&results, 7, &[5, 0], "two"), ("one".into(), false));
        assert_eq!(ask(&results, 7, &[5, 1], "two"), ("two".into(), true));
        assert_eq!(ask(&results, 8, &[5, 1], "three"), ("three".into(), true));
    }

    #[test]
    fn a_fact_is_kept_while_the_module_reads_the_same() {
        let kept = FactsOf::<HashMap<String, String>>::default();
        let find = |module: &perry_hir::Module, finds: &str| {
            let identity = Identity::of(module);
            let found = HashMap::from([("f".to_owned(), finds.to_owned())]);
            let facts = FactsOf::of(Some(&kept), Path::new("/a.ts"), Some(&identity), || found);
            facts.unwrap().remove("f").unwrap()
        };
        let mut module = perry_hir::Module::new("a".to_owned());
        assert_eq!(find(&module, "one"), "one");
        assert_eq!(find(&module.clone(), "two"), "one");
        module.has_top_level_await = !module.has_top_level_await;
        assert_eq!(find(&module, "two"), "two");
    }

    #[test]
    fn a_build_that_keeps_nothing_identifies_nothing() {
        let mut modules = perry_hir::ModuleMap::new();
        modules.insert("/a.ts".into(), perry_hir::Module::new("a".to_owned()));
        let path = Path::new("/a.ts");
        assert!(Identities::now(None, &modules).get(path).is_none());
        let kept = KeptPasses::default();
        let now = Identities::now(Some(&kept), &modules);
        assert_eq!(
            now.get(path).unwrap().hash,
            Identity::of(modules.get(path).unwrap()).hash
        );
    }

    #[test]
    fn a_module_that_left_the_program_is_forgotten() {
        let results = Results::default();
        ask(&results, 7, &[0, 0], "one");
        results.finish("test", |_| true);
        assert_eq!(ask(&results, 7, &[0, 0], "two"), ("one".into(), false));
        results.finish("test", |_| false);
        assert_eq!(ask(&results, 7, &[0, 0], "two"), ("two".into(), true));
    }

    #[test]
    fn a_pass_that_failed_keeps_nothing_of_the_module() {
        let results = Results::default();
        ask(&results, 7, &[0, 0], "one");
        let failed = results.result(
            Path::new("/a.ts"),
            8,
            |_| true,
            || anyhow::bail!("does not lower"),
        );
        assert!(failed.is_err());
        assert_eq!(ask(&results, 7, &[0, 0], "two"), ("two".into(), true));
    }
}
