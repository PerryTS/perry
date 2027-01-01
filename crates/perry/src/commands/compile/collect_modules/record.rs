//! What each module's collection read and what it left behind.
//!
//! `perry dev` is to keep a module's work from one build to the next and to
//! use it again where a build would do the same work: where every question the
//! work asked has the same answer. A [`ModuleRecord`] holds those questions
//! with their answers, and the outcome. The questions note themselves where
//! they are answered: in the file functions of [`perry_parser::reads`], the
//! methods of [`super::walk_view::WalkView`] and the program's lowering notes.
//!
//! A `perry dev` session ([`super::super::dev_session`]) hands the records of
//! its builds to the next one, which takes over each stage whose questions
//! all have the same answer when its turn in the walk comes ([`enter_again`],
//! [`finish_again`]). Asking at the module's turn is what makes the order of
//! the walk safe: a module sees through its own questions what the modules
//! before it left this time.
//!
//! `PERRY_DEV_RECORD_CHECK` collects a program twice and reports each module
//! whose questions have other answers the second time ([`Check`]).

use std::any::Any;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt::{Debug, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

use perry_hir::{ClassIds, Module, TakenClassIds};
use perry_parser::reads::{
    self, Answer, Answers, Ask, Digest, Entry, Question, digest_of, digest_of_text, each,
};
use rayon::prelude::*;

use super::super::dev_memory;
use super::super::foreign_native_census;
use super::super::types::CompilationContext;
use super::inline_pool::Offer;
use super::reexport_prune::scan::KeptTexts;
use super::walk_config::WalkConfig;
use super::walk_io::Contribution;
use super::{ModuleDiscovery, PreparedModule};

/// The two halves of a module's collection.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) enum Stage {
    /// Read, parsed and lowered, before its imports are walked.
    Enter,
    /// Transformed and added to the program, after them.
    Finish,
}

/// One stage of one module in one walk.
pub(crate) struct ModuleRecord {
    walk: usize,
    stage: Stage,
    path: PathBuf,
    /// The settings of the walk.
    settings: Digest,
    /// Every question the work asked, with its answer.
    log: Vec<Entry>,
    /// What it took from the program's class numbering.
    class_ids: TakenClassIds,
    /// All it added to the program, without the module itself.
    contribution: Contribution,
    /// The module it lowered, or finished and shared with the program.
    module: Option<Arc<Module>>,
    /// [`module_digest`] of `module`, once it was asked for.
    digest: OnceLock<Digest>,
    /// What `module` offers the inliner of its importers, once it was asked
    /// for ([`super::inline_pool`]).
    offer: OnceLock<Arc<Offer>>,
    /// The lines this build printed at its turn.
    told: Vec<String>,
    /// `None` for work that failed or that has to be done again every time.
    outcome: Option<Outcome>,
    repeatable: bool,
    /// Names what the stage came to: the same number, the same result
    /// ([`Self::came_to_the_same`]). No two results of a process share one.
    result: u64,
}

/// Which program the walks of a build came to: the results of all stages, in
/// their order, and what the driver added between them. Two builds of a
/// process with the same one have the same program, module by module, and the
/// same state around it.
#[derive(Clone, PartialEq)]
pub(crate) struct Walked {
    results: Vec<u64>,
    between: Arc<Vec<(usize, Contribution)>>,
}

impl Debug for Walked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?} and {}", self.results, self.between.len())
    }
}

fn new_result() -> u64 {
    static LAST: AtomicU64 = AtomicU64::new(0);
    LAST.fetch_add(1, Ordering::Relaxed)
}

/// What a stage hands on beside its contribution.
enum Outcome {
    Entered {
        /// The path it was entered by, links included.
        asked_as: PathBuf,
        children: Vec<PathBuf>,
        /// The name of the lowered module; `None` when there is none.
        module_name: Option<String>,
    },
    Finished {
        /// The very module the stage transformed.
        lowered: Arc<Module>,
    },
}

/// Which stage: the walk, the half and the module.
pub(crate) type StageKey = (usize, Stage, PathBuf);

impl ModuleRecord {
    /// Whether the stage can be taken over in a walk with `settings` at all;
    /// its questions are not asked.
    fn may_repeat(&self, settings: Option<&Digest>) -> bool {
        self.outcome.is_some() && self.repeatable && settings == Some(&self.settings)
    }

    /// The first thing that is not as it was when this stage was recorded.
    fn moved(
        &self,
        ctx: &CompilationContext,
        files: &mut Answers,
        settings: Option<&Digest>,
        class_ids: &ClassIds,
        same_input: impl FnOnce(&Outcome) -> bool,
    ) -> Option<String> {
        let Some(outcome) = self.outcome.as_ref().filter(|_| self.repeatable) else {
            return Some("not repeatable".to_owned());
        };
        if settings != Some(&self.settings) {
            return Some("settings".to_owned());
        }
        if !same_input(outcome) {
            return Some("another input".to_owned());
        }
        if !class_ids.gives_again(&self.class_ids) {
            return Some("class ids".to_owned());
        }
        let mut moved = None;
        first_of(&self.log, &mut HashSet::new(), &mut |entry| match entry {
            Entry::File(read) if !files.agrees(read) => {
                moved = Some(format!("{:?}", read.ask));
                true
            }
            _ => false,
        });
        if moved.is_none() {
            first_of(&self.log, &mut HashSet::new(), &mut |entry| match entry {
                Entry::State(question, answer) if question.again(ctx) != *answer => {
                    moved = Some(kind(&question.name()).to_owned());
                    true
                }
                _ => false,
            });
        }
        moved
    }

    /// Did this stage, done again, leave what `earlier` left? The questions
    /// may have other answers: a comment changes the bytes and nothing else.
    fn came_to_the_same(&self, earlier: &Self) -> bool {
        let same_outcome = match (&self.outcome, &earlier.outcome) {
            (
                Some(Outcome::Entered {
                    asked_as,
                    children,
                    module_name,
                }),
                Some(Outcome::Entered {
                    asked_as: then_asked_as,
                    children: then_children,
                    module_name: then_name,
                }),
            ) => (asked_as, children, module_name) == (then_asked_as, then_children, then_name),
            (
                Some(Outcome::Finished { lowered }),
                Some(Outcome::Finished {
                    lowered: then_lowered,
                }),
            ) => Arc::ptr_eq(lowered, then_lowered),
            _ => false,
        };
        // The digests last: a module of another input has another one.
        same_outcome
            && self.repeatable
            && earlier.repeatable
            && self.settings == earlier.settings
            && self.class_ids == earlier.class_ids
            && self.contribution == earlier.contribution
            && self.module_digest() == earlier.module_digest()
    }

    /// Fold what the stage left into the program, as [`absorb`] did.
    fn repeat(&mut self, ctx: &mut CompilationContext, class_ids: &ClassIds) {
        reads::tell_again(&self.log);
        self.told = reads::take_told();
        let given = class_ids.given();
        class_ids.take_again(&self.class_ids);
        self.class_ids = class_ids.taken_since(given);
        if self.contribution.has_lowered() {
            // Later modules ask whether what is installed changed.
            let linked = foreign_native_census::links_foreign_native_code(ctx);
            let added = &self.contribution.proto_census;
            foreign_native_census::install_for_lowering(&ctx.proto_census, added, linked);
        }
        self.contribution.clone().absorb(ctx);
        if let (Stage::Finish, Some(module)) = (self.stage, &self.module) {
            let modules = ctx.native_modules.shared_mut();
            modules.insert(self.path.clone(), Arc::clone(module));
        }
    }

    fn module_digest(&self) -> Option<Digest> {
        let module = self.module.as_ref()?;
        Some(*self.digest.get_or_init(|| module_digest(module)))
    }

    /// How many questions this stage asked, and the first of them.
    fn questions(&self) -> (usize, Option<String>) {
        let (mut count, mut first) = (0, None);
        each(&self.log, &mut HashSet::new(), &mut |entry| {
            let name = match entry {
                Entry::File(read) => format!("{:?} {}", read.ask, read.path.display()),
                Entry::State(question, _) => question.name(),
                Entry::Shared(_) | Entry::Told(_) => return,
            };
            count += 1;
            first.get_or_insert(name);
        });
        (count, first)
    }

    /// The digest of the module's source file, when this stage read it.
    fn source(&self) -> Option<Digest> {
        let mut source = None;
        each(&self.log, &mut HashSet::new(), &mut |entry| match entry {
            Entry::File(read) if read.ask == Ask::Bytes && read.path == self.path => {
                if let Answer::Content(digest) = read.answer {
                    source = Some(digest);
                }
            }
            _ => {}
        });
        source
    }
}

/// The digest of all a module holds, source positions included, which
/// `perry_hir::stable_hash` leaves out.
fn module_digest(module: &Module) -> Digest {
    of_whole(module, |whole| digest_of_text(whole))
}

/// Do two modules hold the same, source positions included? Reads both, and
/// no digest.
fn same_by_value(one: &Module, two: &Module) -> bool {
    let text = |module| of_whole(module, |whole| format!("{whole:?}"));
    text(one) == text(two)
}

/// `read` all a module holds, in an order equal modules share.
fn of_whole<R>(module: &Module, read: impl FnOnce(&dyn Debug) -> R) -> R {
    fn map<K: Ord, V>(map: &HashMap<K, V>) -> BTreeMap<&K, &V> {
        map.iter().collect()
    }
    fn set<K: Ord>(set: &HashSet<K>) -> BTreeSet<&K> {
        set.iter().collect()
    }
    // The pattern names every field, so a new one cannot be left out.
    let Module {
        native_mode,
        native_class_image,
        native_module_facts,
        browser_code_type,
        native_script_completion_local,
        native_function_sources,
        native_function_kinds,
        name,
        class_family_syntax,
        imports,
        exports,
        classes,
        interfaces,
        type_aliases,
        enums,
        globals,
        functions,
        script_global_functions,
        references_global_this,
        annexb_global_undefined_names,
        init_is_strict,
        init,
        classic_for_lexical_bindings,
        module_lexical_ids,
        exported_native_instances,
        exported_func_return_native_instances,
        exported_objects,
        exported_functions,
        widgets,
        tools,
        uses_fetch,
        uses_webassembly,
        extern_funcs,
        init_was_unrolled,
        has_top_level_await,
        byte_offset,
        async_init_function,
        init_kind,
        async_step_closures,
        closure_display_names,
        class_display_names,
        non_constructor_funcs,
        closure_source_text,
        class_source_text,
        async_generator_funcs,
        local_source_spans,
        mixed_class_locals,
        gen_param_prologue_len,
        requested_modules,
        locally_redeclared_imports,
        type_exports,
        type_augmentations,
        imported_globals,
    } = module;
    // The text of a hash map has the map's order: these go in sorted.
    let maps: [&dyn Debug; 8] = [
        &map(native_function_sources),
        &map(native_function_kinds),
        &map(closure_display_names),
        &map(class_display_names),
        &map(closure_source_text),
        &map(class_source_text),
        &map(local_source_spans),
        &map(gen_param_prologue_len),
    ];
    let sets: [&dyn Debug; 6] = [
        &set(classic_for_lexical_bindings),
        &set(module_lexical_ids),
        &set(async_step_closures),
        &set(non_constructor_funcs),
        &set(async_generator_funcs),
        &set(mixed_class_locals),
    ];
    let ordered: [&dyn Debug; 39] = [
        native_mode,
        native_class_image,
        native_module_facts,
        browser_code_type,
        native_script_completion_local,
        name,
        class_family_syntax,
        imports,
        exports,
        classes,
        interfaces,
        type_aliases,
        enums,
        globals,
        functions,
        script_global_functions,
        references_global_this,
        annexb_global_undefined_names,
        init_is_strict,
        init,
        exported_native_instances,
        exported_func_return_native_instances,
        exported_objects,
        exported_functions,
        widgets,
        tools,
        uses_fetch,
        uses_webassembly,
        extern_funcs,
        init_was_unrolled,
        has_top_level_await,
        byte_offset,
        async_init_function,
        init_kind,
        requested_modules,
        locally_redeclared_imports,
        type_exports,
        type_augmentations,
        imported_globals,
    ];
    read(&(maps, sets, ordered))
}

/// The records of a program's walks.
#[derive(Default)]
pub(crate) struct WalkRecords {
    /// The settings of each walk.
    walks: Vec<Digest>,
    modules: Vec<ModuleRecord>,
    /// What the driver asked between the modules.
    session: Vec<Entry>,
    /// What the driver itself added to the program, after so many stages: it
    /// follows the re-exports the demand reaches.
    between: Arc<Vec<(usize, Contribution)>>,
    /// The stages earlier builds recorded and this one did not reach yet.
    earlier: HashMap<StageKey, ModuleRecord>,
    /// What the re-export scan read of files, and what the file system
    /// answers in this build.
    pub(crate) texts: KeptTexts,
    taken_over: usize,
    /// No module uses what another one found ([`Self::reference`]).
    apart: bool,
    /// Per question whose answer moved: the stages done again for it.
    redone: BTreeMap<String, usize>,
}

impl WalkRecords {
    /// For the collection others are compared with. Each module makes the
    /// findings it uses itself, so its record has every question it rests on,
    /// whatever a shared finding would leave out.
    pub(crate) fn reference() -> Self {
        Self {
            apart: true,
            ..Self::default()
        }
    }

    pub(super) fn is_apart(&self) -> bool {
        self.apart
    }

    /// The records of a build that may take over what `earlier` ones did.
    pub(crate) fn after(earlier: HashMap<StageKey, ModuleRecord>) -> Self {
        Self {
            earlier,
            ..Self::default()
        }
    }

    /// What `module` offers: kept with the record of the stage
    /// that finished it, and computed when that has none yet.
    pub(super) fn offer_of(&self, module: &Module, compute: impl FnOnce() -> Offer) -> Arc<Offer> {
        // Asked for soon after the module was finished: the last ones first.
        let mut records = self.modules.iter().rev();
        let record = records.find(|record| {
            let finished = record.module.as_deref();
            finished.is_some_and(|finished| std::ptr::eq(finished, module))
        });
        match record {
            Some(record) => Arc::clone(record.offer.get_or_init(|| Arc::new(compute()))),
            None => Arc::new(compute()),
        }
    }

    /// What the next build may take over. A build that did not collect its
    /// whole program leaves the stages it did not reach as they were.
    pub(crate) fn for_next(self, whole: bool) -> HashMap<StageKey, ModuleRecord> {
        let mut next = if whole { HashMap::new() } else { self.earlier };
        for record in self.modules {
            next.insert((record.walk, record.stage, record.path.clone()), record);
        }
        next
    }

    /// The module each path was finished as last, with the number of that
    /// result, where the stage can be taken over.
    pub(crate) fn finished(&self) -> HashMap<&Path, (u64, &Arc<Module>)> {
        let stages = self.modules.iter().filter(|record| {
            record.stage == Stage::Finish && record.outcome.is_some() && record.repeatable
        });
        let finished = stages.filter_map(|record| {
            let module = record.module.as_ref()?;
            Some((record.path.as_path(), (record.result, module)))
        });
        finished.collect()
    }

    /// The program these walks came to; `None` when the stages do not tell.
    pub(crate) fn walked(&self) -> Option<Walked> {
        let mut stages = self.modules.iter();
        let known = stages.all(|record| record.outcome.is_some() && record.repeatable);
        known.then(|| Walked {
            results: self.modules.iter().map(|record| record.result).collect(),
            between: Arc::clone(&self.between),
        })
    }

    /// The stage recorded last is complete: where the same stage of an earlier
    /// build came to the same, it has that one's result.
    fn name_result(&mut self) {
        if let Some(record) = self.modules.last_mut() {
            let key = (record.walk, record.stage, record.path.clone());
            if let Some(earlier) = self.earlier.get(&key)
                && record.came_to_the_same(earlier)
            {
                record.result = earlier.result;
            }
        }
    }

    /// One line on what this build took over.
    pub(crate) fn summary(&self) -> String {
        let (taken, all) = (self.taken_over, self.modules.len());
        let mut line = format!("{taken} of {all} module stages taken over");
        for (question, count) in &self.redone {
            let _ = write!(line, "; {count} redone: {question}");
        }
        line
    }

    /// The record of a stage, when doing the stage now would do the same.
    fn take_over(
        &mut self,
        ctx: &CompilationContext,
        stage: Stage,
        path: &Path,
        class_ids: &ClassIds,
        same_input: impl FnOnce(&Outcome) -> bool,
    ) -> Option<ModuleRecord> {
        let key = (self.walks.len(), stage, path.to_owned());
        let moved = match self.earlier.get(&key) {
            None => Some("no record".to_owned()),
            Some(record) => record.moved(
                ctx,
                &mut self.texts.files,
                self.walks.last(),
                class_ids,
                same_input,
            ),
        };
        if let Some(moved) = moved {
            *self.redone.entry(moved).or_default() += 1;
            return None;
        }
        self.taken_over += 1;
        self.earlier.remove(&key)
    }

    /// Where a walk lowered or finished a module equal to the one the walk
    /// before did, both records go on with that one.
    ///
    /// The program keeps its own copy of a finished module: that copy is the
    /// program's alone then, and the passes over the program write to it
    /// without another one. With `by_value` the modules are compared as well,
    /// and the paths of those that differ are the error.
    fn share_between_walks(&mut self, by_value: bool) -> Result<(), Vec<PathBuf>> {
        let mut stages = HashMap::new();
        for (index, record) in self.modules.iter().enumerate() {
            if record.module.is_some() {
                stages.insert((record.walk, record.stage, record.path.as_path()), index);
            }
        }
        let mut pairs = Vec::new();
        for (second, record) in self.modules.iter().enumerate() {
            let before = (
                record.walk.wrapping_sub(1),
                record.stage,
                record.path.as_path(),
            );
            let Some((first, module)) = stages.get(&before).zip(record.module.as_ref()) else {
                continue;
            };
            let other = self.modules[*first].module.as_ref();
            if other.is_some_and(|other| !Arc::ptr_eq(other, module)) {
                pairs.push((*first, second));
            }
        }
        drop(stages);
        let new: Vec<(&Module, &OnceLock<Digest>)> = pairs
            .iter()
            .flat_map(|(first, second)| [*first, *second])
            .map(|index| &self.modules[index])
            .filter(|record| record.digest.get().is_none())
            .filter_map(|record| Some((record.module.as_deref()?, &record.digest)))
            .collect();
        new.par_iter().for_each(|(module, digest)| {
            digest.get_or_init(|| module_digest(module));
        });
        drop(new);
        let mut differ = Vec::new();
        // The lowered modules of a walk that gave way, by walk and path.
        let mut lowered = HashMap::new();
        for (first, second) in pairs {
            let (one, two) = (&self.modules[first], &self.modules[second]);
            if one.module_digest() != two.module_digest() {
                continue;
            }
            let Some((shared, own)) = one.module.clone().zip(two.module.clone()) else {
                continue;
            };
            if by_value && !same_by_value(&shared, &own) {
                differ.push(two.path.clone());
            }
            let record = &mut self.modules[second];
            record.module = Some(Arc::clone(&shared));
            if record.stage == Stage::Enter {
                lowered.insert((record.walk, record.path.clone()), (own, shared));
            }
        }
        // A Finish stage is taken over when its input is the very module of
        // the Enter stage: it goes along.
        for record in &mut self.modules {
            let Some(Outcome::Finished { lowered: input }) = &mut record.outcome else {
                continue;
            };
            if let Some((own, shared)) = lowered.get(&(record.walk, record.path.clone()))
                && Arc::ptr_eq(input, own)
            {
                *input = Arc::clone(shared);
            }
        }
        match differ.is_empty() {
            true => Ok(()),
            false => Err(differ),
        }
    }

    /// A stage is recorded anew.
    fn push(&mut self, record: ModuleRecord) {
        self.modules.push(record);
    }
}

/// Visit the questions of `log` until `found` holds of one.
fn first_of<'l>(
    log: &'l [Entry],
    seen: &mut HashSet<*const Entry>,
    found: &mut impl FnMut(&'l Entry) -> bool,
) -> bool {
    log.iter().any(|entry| match entry {
        Entry::Shared(part) => seen.insert(part.as_ptr()) && first_of(part, seen, found),
        entry => found(entry),
    })
}

/// Do all questions of `log` have the answers they had?
pub(crate) fn log_holds(ctx: &mut CompilationContext, log: &[Entry]) -> bool {
    let Some(mut records) = ctx.walk_records.take() else {
        return false;
    };
    let files = &mut records.texts.files;
    let moved = first_of(log, &mut HashSet::new(), &mut |entry| match entry {
        Entry::File(read) => !files.agrees(read),
        Entry::State(question, answer) => question.again(ctx) != *answer,
        Entry::Shared(_) | Entry::Told(_) => false,
    });
    ctx.walk_records = Some(records);
    !moved
}

/// A question's name without what it is asked about.
fn kind(name: &str) -> &str {
    name.split(' ').next().unwrap_or(name)
}

/// A walk begins.
pub(super) fn begin_walk(ctx: &mut CompilationContext) {
    if ctx.walk_records.is_none() {
        return;
    }
    if ctx.type_checker.is_some() {
        // What the type checker's process answers is not asked again.
        ctx.walk_records = None;
        return;
    }
    let config = WalkConfig::of(ctx);
    perry_hir::install_imported_classes(
        config.cross_module_class_field_types,
        config.cross_module_class_accessors,
    );
    let settings = settings(config);
    if let Some(records) = &mut ctx.walk_records {
        records.walks.push(settings);
        records.texts.begin_walk(&ctx.parsed_defines);
    }
}

/// The program's walks are over: let the records share the modules the walks
/// made alike ([`WalkRecords::share_between_walks`]), before a pass writes to
/// the program. With `PERRY_DEV_VERIFY` a module shared with one that differs
/// is an error.
pub(crate) fn walks_ended(ctx: &mut CompilationContext) -> anyhow::Result<()> {
    let Some(records) = ctx.walk_records.as_deref_mut() else {
        return Ok(());
    };
    // What others are compared with keeps each walk's own.
    if records.apart {
        return Ok(());
    }
    let shared = records.share_between_walks(super::super::dev_session::verify_requested());
    shared.map_err(|differ| {
        let paths: Vec<String> = differ
            .iter()
            .map(|path| path.display().to_string())
            .collect();
        anyhow::anyhow!(
            "dev session: {} modules are shared by two walks that made them differently:\n  {}",
            paths.len(),
            paths.join("\n  ")
        )
    })
}

/// Fold `out` into the program and record the work that wrote it.
pub(super) fn absorb(
    ctx: &mut CompilationContext,
    of: Option<(Stage, &Path)>,
    log: Vec<Entry>,
    mut out: Contribution,
    class_ids: TakenClassIds,
    repeatable: bool,
) {
    let Some((stage, path)) = of else {
        let added = (out != Contribution::default()).then(|| out.clone());
        out.absorb(ctx);
        if let Some(records) = &mut ctx.walk_records {
            if let Some(added) = added {
                Arc::make_mut(&mut records.between).push((records.modules.len(), added));
            }
            records.session.extend(log);
        }
        return;
    };
    let finished = out.finished.take();
    let contribution = out.clone();
    let key = finished.as_ref().map(|finished| finished.0.clone());
    out.finished = finished;
    out.absorb(ctx);
    let module = key.and_then(|key| ctx.native_modules.shared().get(&key).cloned());
    if let Some(records) = &mut ctx.walk_records {
        records.modules.push(ModuleRecord {
            walk: records.walks.len(),
            stage,
            path: path.to_owned(),
            settings: records.walks.last().copied().unwrap_or_default(),
            log,
            class_ids,
            repeatable: repeatable && contribution.is_repeatable(),
            contribution,
            module,
            digest: OnceLock::new(),
            offer: OnceLock::new(),
            told: reads::take_told(),
            outcome: None,
            result: new_result(),
        });
        if let Some(large) = dev_memory::too_large() {
            // The walk goes on as that of a program that is not recorded.
            ctx.walk_records = None;
            eprintln!("  {large}");
        }
    }
}

/// Do the Enter stage of the module at `canonical` by its record. `None` when
/// it has to be done anew.
pub(super) fn enter_again(
    ctx: &mut CompilationContext,
    asked_as: &Path,
    canonical: &Path,
    class_ids: &ClassIds,
) -> Option<ModuleDiscovery> {
    let mut records = ctx.walk_records.take()?;
    let same_input = |outcome: &Outcome| matches!(outcome, Outcome::Entered { asked_as: then, .. } if then == asked_as);
    let record = records.take_over(ctx, Stage::Enter, canonical, class_ids, same_input);
    let discovery = record.and_then(|mut record| {
        record.repeat(ctx, class_ids);
        let discovery = match &record.outcome {
            Some(Outcome::Entered {
                children,
                module_name,
                ..
            }) => {
                let module = module_name.clone().zip(record.module.clone());
                Some(ModuleDiscovery {
                    finish: module.map(|(module_name, hir_module)| PreparedModule {
                        canonical: canonical.to_owned(),
                        module_name,
                        hir_module,
                    }),
                    children: children.clone(),
                })
            }
            _ => None,
        };
        records.push(record);
        discovery
    });
    ctx.walk_records = Some(records);
    discovery
}

/// The Enter stage just recorded succeeded with `discovery`. Where it lowered
/// the very module the earlier build did, the module goes on as that one: its
/// Finish stage has the input it had.
pub(super) fn entered(
    ctx: &mut CompilationContext,
    asked_as: &Path,
    discovery: &mut ModuleDiscovery,
) {
    let Some(records) = ctx.walk_records.as_deref_mut() else {
        return;
    };
    if let Some(record) = records.modules.last_mut() {
        let key = (record.walk, Stage::Enter, record.path.clone());
        let earlier = records.earlier.get(&key);
        if let Some((finish, earlier)) = discovery.finish.as_mut().zip(earlier) {
            let digest = module_digest(&finish.hir_module);
            if earlier.module_digest() == Some(digest)
                && let Some(module) = &earlier.module
            {
                finish.hir_module = Arc::clone(module);
            }
            record.digest = digest.into();
        }
        let finish = discovery.finish.as_ref();
        record.module = finish.map(|prepared| Arc::clone(&prepared.hir_module));
        record.outcome = Some(Outcome::Entered {
            asked_as: asked_as.to_owned(),
            children: discovery.children.clone(),
            module_name: finish.map(|prepared| prepared.module_name.clone()),
        });
        records.name_result();
    }
}

/// Do the Finish stage of `prepared` by its record; false when it has to be
/// done anew.
pub(super) fn finish_again(
    ctx: &mut CompilationContext,
    prepared: &PreparedModule,
    class_ids: &ClassIds,
) -> bool {
    let Some(mut records) = ctx.walk_records.take() else {
        return false;
    };
    let same_input = |outcome: &Outcome| matches!(outcome, Outcome::Finished { lowered } if Arc::ptr_eq(lowered, &prepared.hir_module));
    let path = &prepared.canonical;
    let record = records.take_over(ctx, Stage::Finish, path, class_ids, same_input);
    let again = record.is_some();
    if let Some(mut record) = record {
        record.repeat(ctx, class_ids);
        records.push(record);
    }
    ctx.walk_records = Some(records);
    again
}

/// The Finish stage just recorded transformed `lowered`.
pub(super) fn finished(ctx: &mut CompilationContext, lowered: Option<Arc<Module>>) {
    let Some(records) = ctx.walk_records.as_deref_mut() else {
        return;
    };
    if let Some(record) = records.modules.last_mut() {
        record.outcome = lowered.map(|lowered| Outcome::Finished { lowered });
        records.name_result();
    }
}

/// Are the files the Enter stage of the module at `path` read last as they
/// were? A guess at what the walk will take over: no need to prepare it ahead.
pub(super) fn same_files(ctx: &mut CompilationContext, path: &Path) -> bool {
    let Some(records) = ctx.walk_records.as_deref_mut() else {
        return false;
    };
    let key = (records.walks.len(), Stage::Enter, path.to_owned());
    let Some(record) = records.earlier.get(&key) else {
        return false;
    };
    let files = &mut records.texts.files;
    record.may_repeat(records.walks.last())
        && !first_of(
            &record.log,
            &mut HashSet::new(),
            &mut |entry| matches!(entry, Entry::File(read) if !files.agrees(read)),
        )
}

/// The modules this walk will not prepare unless a file they read changed: an
/// earlier build recorded their Enter stage in the same walk, under the same
/// settings. Asks no file: the walk does ([`same_files`]).
pub(super) fn entered_before(ctx: &CompilationContext) -> HashSet<PathBuf> {
    let Some(records) = ctx.walk_records.as_deref() else {
        return HashSet::new();
    };
    let walk = records.walks.len();
    let usable = records.earlier.values().filter(|record| {
        record.walk == walk
            && record.stage == Stage::Enter
            && record.may_repeat(records.walks.last())
    });
    usable.map(|record| record.path.clone()).collect()
}

/// Note the create-add answers installed for lowering: a change of them sends
/// the program into another walk.
pub(super) fn note_installed_census() {
    struct Installed;
    impl Question for Installed {
        fn name(&self) -> String {
            "installed census".into()
        }
        fn again(&self, _: &dyn Any) -> Digest {
            perry_hir::installed_lowering_proto_census()
        }
    }
    reads::note_state(|| {
        let answer = perry_hir::installed_lowering_proto_census();
        (Arc::new(Installed), answer)
    });
}

fn settings(config: WalkConfig<'_>) -> Digest {
    fn sorted<K: Ord, V>(map: &HashMap<K, V>) -> BTreeMap<&K, &V> {
        map.iter().collect()
    }
    fn sorted_names(names: &HashSet<String>) -> std::collections::BTreeSet<&String> {
        names.iter().collect()
    }
    // The pattern names every field, so a new one cannot be left out.
    let WalkConfig {
        project_root,
        entry_canonical,
        cache_root,
        cache_dir,
        bun_platform,
        import_meta_bun_names,
        native_browser_code_type,
        define,
        parsed_defines,
        solid_jsx,
        debug_symbols,
        copied_frames_named,
        inline_functions,
        tree_shake,
        bunfs_root,
        package_aliases,
        module_file_aliases,
        generated_asset_modules,
        file_loader_asset_names,
        compile_packages,
        package_wildcard,
        allow_compile_packages,
        allow_native_library,
        allow_dynamic_stdlib_packages,
        refuse_dynamic_stdlib_dispatch,
        auto_skipped_node_addon_packages,
        native_addon_packages,
        native_addon_paths,
        native_addon_wasm,
        strict_eval,
        checks_stdlib_uses,
        permissions,
        host_package_name,
        strict_unimplemented,
        strict_dynamic_import,
        cjs_require_diagnostics,
        macro_import_stack,
        precompile_capture,
        precompile_results,
        // Asked per module: `WalkView::note_demand`.
        cjs_demanded_exports: _,
        cjs_wrap_closed,
        cjs_wrap_reloads,
        // Asked per class: `perry_hir::install_imported_classes`.
        cross_module_class_field_types: _,
        cross_module_class_accessors: _,
        export_prunes,
    } = config;
    let parts: [&dyn Debug; 42] = [
        &project_root,
        &entry_canonical,
        &cache_root,
        &cache_dir,
        &bun_platform,
        &import_meta_bun_names,
        &native_browser_code_type,
        &sorted(define),
        &parsed_defines,
        &solid_jsx,
        &debug_symbols,
        &copied_frames_named,
        &inline_functions,
        &tree_shake,
        &bunfs_root,
        &sorted(package_aliases),
        &module_file_aliases,
        &generated_asset_modules,
        &sorted(file_loader_asset_names),
        &sorted_names(compile_packages),
        &package_wildcard,
        &allow_compile_packages,
        &allow_native_library,
        &sorted_names(allow_dynamic_stdlib_packages),
        &refuse_dynamic_stdlib_dispatch,
        &sorted_names(auto_skipped_node_addon_packages),
        &native_addon_packages,
        &native_addon_paths,
        &native_addon_wasm,
        &strict_eval,
        &checks_stdlib_uses,
        &permissions,
        &host_package_name,
        &strict_unimplemented,
        &strict_dynamic_import,
        &cjs_require_diagnostics,
        &macro_import_stack,
        &precompile_capture,
        &sorted(precompile_results),
        &cjs_wrap_closed,
        &cjs_wrap_reloads,
        &export_prunes.is_some(),
    ];
    digest_of(&parts.map(digest_of_text))
}

/// `PERRY_DEV_RECORD_CHECK`: `1` checks the records of a build; any other
/// value also names a file to write every recorded question to.
pub(crate) struct Check {
    list: Option<PathBuf>,
}

impl Check {
    pub(crate) fn requested() -> Option<Self> {
        let value = std::env::var("PERRY_DEV_RECORD_CHECK").ok()?;
        match value.trim() {
            "" | "0" => None,
            "1" => Some(Self { list: None }),
            file => Some(Self {
                list: Some(file.into()),
            }),
        }
    }

    /// `first` holds the records of the build, `ctx` what it collected;
    /// `again` the records of the same program collected once more in this
    /// process, as an unchanged rebuild would.
    pub(crate) fn report(
        &self,
        ctx: &CompilationContext,
        first: &WalkRecords,
        again: &WalkRecords,
    ) -> anyhow::Result<()> {
        let mut files = Answers::default();
        let (mut file_count, mut state_count) = (0usize, 0usize);
        let mut moved: BTreeMap<String, usize> = BTreeMap::new();
        let mut changed_files = Vec::new();
        let mut list = String::new();
        let mut shared = HashSet::new();
        let mut visit = |owner: &str, log: &[Entry]| {
            each(log, &mut shared, &mut |entry| match entry {
                Entry::File(read) => {
                    file_count += 1;
                    if !files.agrees(read) {
                        changed_files.push(format!("{owner}: {:?} {:?}", read.ask, read.path));
                    }
                    let _ = writeln!(list, "{owner}\t{:?}\t{}", read.ask, read.path.display());
                }
                Entry::State(question, answer) => {
                    state_count += 1;
                    let name = question.name();
                    if question.again(ctx) != *answer {
                        *moved.entry(kind(&name).to_owned()).or_default() += 1;
                    }
                    let _ = writeln!(list, "{owner}\tState\t{name}");
                }
                Entry::Shared(_) | Entry::Told(_) => {}
            });
        };
        for record in &first.modules {
            let owner = format!(
                "{} {:?} {}",
                record.walk,
                record.stage,
                record.path.display()
            );
            visit(&owner, &record.log);
        }
        visit("session", &first.session);
        if let Some(file) = &self.list {
            std::fs::write(file, &list)?;
        }

        let differences = differences(first, again);
        eprintln!(
            "dev records: {} walks, {} module stages, {file_count} file questions, \
             {state_count} program questions",
            first.walks.len(),
            first.modules.len()
        );
        eprintln!("dev records: {} would not replay", differences.len());
        for difference in &differences {
            eprintln!("  {difference}");
        }
        eprintln!(
            "dev records: {} file answers changed since",
            changed_files.len()
        );
        for changed in &changed_files {
            eprintln!("  {changed}");
        }
        eprintln!("dev records: answers that later modules moved: {moved:?}");
        Ok(())
    }
}

/// The stages whose records differ between `first`, a build that may have taken
/// some over, and `again`, the same program collected from nothing (for all
/// that is missing: as [`WalkRecords::reference`]). The
/// questions of a stage are compared as a set, in both directions. One `first`
/// lacks is the worse: no rebuild notices when its answer changes.
pub(crate) fn differences(first: &WalkRecords, again: &WalkRecords) -> Vec<String> {
    /// The answers of a log by question; two of one question are both kept.
    fn answers(record: &ModuleRecord) -> BTreeMap<String, HashSet<Vec<u8>>> {
        let mut answers: BTreeMap<String, HashSet<Vec<u8>>> = BTreeMap::new();
        each(&record.log, &mut HashSet::new(), &mut |entry| {
            let (name, answer) = match entry {
                Entry::File(read) => (
                    format!("{:?} {}", read.ask, read.path.display()),
                    format!("{:?}", read.answer).into_bytes(),
                ),
                Entry::State(question, answer) => (question.name(), answer.to_vec()),
                Entry::Shared(_) | Entry::Told(_) => return,
            };
            answers.entry(name).or_default().insert(answer);
        });
        answers
    }
    let mut found = Vec::new();
    if first.walks != again.walks {
        found.push("the settings of a walk differ".to_owned());
    }
    if first.modules.len() != again.modules.len() {
        found.push(format!(
            "{} module stages, then {}",
            first.modules.len(),
            again.modules.len()
        ));
    }
    for (one, two) in first.modules.iter().zip(&again.modules) {
        let who = format!("walk {} {:?} {}", one.walk, one.stage, one.path.display());
        if (one.walk, one.stage, &one.path) != (two.walk, two.stage, &two.path) {
            found.push(format!(
                "{who}: {:?} {} came",
                two.stage,
                two.path.display()
            ));
            break;
        }
        let mut reasons = Vec::new();
        if one.source() != two.source() {
            reasons.push("source".to_owned());
        }
        if one.class_ids != two.class_ids {
            reasons.push("class ids".to_owned());
        }
        let (now, then) = (answers(one), answers(two));
        let missing = then.keys().filter(|question| !now.contains_key(*question));
        reasons.extend(missing.map(|question| format!("missing question: {question}")));
        for (question, answer) in &now {
            match then.get(question) {
                Some(other) if other == answer => {}
                Some(_) => reasons.push(format!("other answer: {question}")),
                None => reasons.push(format!("not asked again: {question}")),
            }
        }
        let equal_answers = reasons.is_empty();
        // The same answers have to give the same module: anything else is an
        // input no question covers.
        if one.module_digest() != two.module_digest() {
            reasons.push("another module".to_owned());
        }
        if one.told != two.told {
            reasons.push(format!("told {:?}, then {:?}", one.told, two.told));
        }
        if equal_answers && !reasons.is_empty() {
            reasons.push(all_equal(one));
        }
        if !reasons.is_empty() {
            let count = reasons.len();
            reasons.truncate(6);
            found.push(format!("{who}: {count}: {}", reasons.join("; ")));
        }
    }
    found
}

/// What to say of a stage whose result differs though no answer does.
fn all_equal(record: &ModuleRecord) -> String {
    let (count, first) = record.questions();
    let first = first.unwrap_or_else(|| "none".to_owned());
    format!("all {count} answers are the same, the first to: {first}")
}

/// [`all_equal`] of the last Finish stage recorded for the module at `path`.
pub(crate) fn finished_as_recorded(
    records: &HashMap<StageKey, ModuleRecord>,
    path: &Path,
) -> Option<String> {
    let of_path = records
        .iter()
        .filter(|((_, stage, of), _)| *stage == Stage::Finish && of == path);
    let (_, last) = of_path.max_by_key(|((walk, ..), _)| *walk)?;
    Some(all_equal(last))
}

/// Take the records out of a program; `None` when it is not recorded.
pub(crate) fn take(ctx: &mut CompilationContext, session: Vec<Entry>) -> Option<Box<WalkRecords>> {
    let mut records = ctx.walk_records.take()?;
    records.session.extend(session);
    Some(records)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::OutputFormat;
    use crate::commands::progress::VerboseProgress;

    fn recorded(dir: &Path) -> (CompilationContext, WalkRecords) {
        rebuilt(dir, HashMap::new())
    }

    fn rebuilt(
        dir: &Path,
        earlier: HashMap<StageKey, ModuleRecord>,
    ) -> (CompilationContext, WalkRecords) {
        collected(dir, WalkRecords::after(earlier))
    }

    fn reference(dir: &Path) -> (CompilationContext, WalkRecords) {
        collected(dir, WalkRecords::reference())
    }

    fn collected(dir: &Path, records: WalkRecords) -> (CompilationContext, WalkRecords) {
        reads::begin_build();
        let mut ctx = CompilationContext::new(dir.to_owned());
        ctx.walk_records = Some(Box::new(records));
        walk(dir, &mut ctx);
        let records = take(&mut ctx, Vec::new()).unwrap();
        (ctx, *records)
    }

    fn walk(dir: &Path, ctx: &mut CompilationContext) {
        super::super::collect_modules(
            &dir.join("main.ts"),
            ctx,
            &mut HashSet::new(),
            super::super::WalkMode {
                format: OutputFormat::Text,
                target: None,
                class_ids: &perry_hir::ClassIds::sequential(1),
                skip_transforms: false,
                progress: &VerboseProgress::new(OutputFormat::Text, 0),
            },
            None,
        )
        .unwrap();
    }

    /// Three modules; the second walk finds `b.ts` as another one.
    fn two_walks(dir: &Path, earlier: HashMap<StageKey, ModuleRecord>) -> CompilationContext {
        let write = |name: &str, text: &str| std::fs::write(dir.join(name), text).unwrap();
        write("a.ts", "export function one() { return 1; }\n");
        write("b.ts", "export let two = 2;\n");
        write(
            "main.ts",
            "import { one } from './a';\nimport { two } from './b';\nconsole.log(one() + two);\n",
        );
        reads::begin_build();
        let mut ctx = CompilationContext::new(dir.to_owned());
        ctx.walk_records = Some(Box::new(WalkRecords::after(earlier)));
        walk(dir, &mut ctx);
        write("b.ts", "export let two = 3;\n");
        reads::begin_build();
        ctx.native_modules = Default::default();
        walk(dir, &mut ctx);
        ctx
    }

    #[test]
    fn the_walks_of_a_build_share_the_modules_they_make_alike() {
        let scratch = tempfile::tempdir().unwrap();
        let dir = scratch.path().canonicalize().unwrap();
        let mut ctx = two_walks(&dir, HashMap::new());
        walks_ended(&mut ctx).unwrap();
        let records = *take(&mut ctx, Vec::new()).unwrap();
        assert_eq!(records.modules.len(), 12, "two walks, three modules");
        let made = |walk: usize, stage: Stage, name: &str| {
            let mut made = records.modules.iter().filter(|record| {
                record.walk == walk && record.stage == stage && record.path.ends_with(name)
            });
            Arc::clone(made.next().unwrap().module.as_ref().unwrap())
        };
        for (name, shared) in [("a.ts", true), ("main.ts", true), ("b.ts", false)] {
            for stage in [Stage::Enter, Stage::Finish] {
                let (first, second) = (made(1, stage, name), made(2, stage, name));
                assert_eq!(Arc::ptr_eq(&first, &second), shared, "{stage:?} {name}");
            }
            // The program's copy is nobody else's where the records share one.
            let program = &ctx.native_modules.shared()[&dir.join(name)];
            assert_eq!(Arc::strong_count(program) == 1, shared, "{name}");
            assert!(same_by_value(program, &made(2, Stage::Finish, name)));
        }
        // The Finish stages have the input the shared Enter stages hand on:
        // every one is repeated. A file has one answer in a build, so the walk
        // that finds `b` changed enters it anew, and gets the module it had.
        let again = two_walks(&dir, records.for_next(true));
        let again = again.walk_records.unwrap();
        assert_eq!(
            again.summary(),
            "11 of 12 module stages taken over; 1 redone: Bytes"
        );
    }

    #[test]
    fn a_module_shared_with_another_one_is_reported_by_value() {
        let scratch = tempfile::tempdir().unwrap();
        let dir = scratch.path().canonicalize().unwrap();
        let mut ctx = two_walks(&dir, HashMap::new());
        let records = ctx.walk_records.as_deref_mut().unwrap();
        // The digests say that both walks finished `b` alike.
        for record in &mut records.modules {
            if record.stage == Stage::Finish && record.path.ends_with("b.ts") {
                record.digest = Digest::default().into();
            }
        }
        let differ = records.share_between_walks(true);
        assert_eq!(differ, Err(vec![dir.join("b.ts")]));
    }

    #[test]
    fn workers_prepare_only_what_the_walk_enters_anew() {
        use super::super::source_prep::{
            PrepSettings, PreparedSources, WalkSources, prepared_from,
        };
        let scratch = tempfile::tempdir().unwrap();
        let dir = scratch.path().canonicalize().unwrap();
        let write = |name: &str, text: &str| std::fs::write(dir.join(name), text).unwrap();
        write("d.ts", "export const d = 4;\n");
        write("c.ts", "import { d } from './d';\nexport const c = d;\n");
        write("b.ts", "import { c } from './c';\nexport const b = c;\n");
        write("main.ts", "import { b } from './b';\nconsole.log(b);\n");
        // The files workers prepare when the walk submits `submitted`.
        let prepared = |earlier: HashMap<StageKey, ModuleRecord>, submitted: &[&str]| {
            let mut ctx = CompilationContext::new(dir.clone());
            ctx.walk_records = Some(Box::new(WalkRecords::after(earlier)));
            begin_walk(&mut ctx);
            let mut none = PreparedSources::default();
            let settings = PrepSettings::of(&ctx, None, &WalkSources::Keep(&mut none)).unwrap();
            let submitted: Vec<PathBuf> = submitted.iter().map(|name| dir.join(name)).collect();
            let files = prepared_from(&settings, &submitted);
            let names = files
                .iter()
                .map(|path| path.strip_prefix(&dir).unwrap().display().to_string());
            names
                .collect::<BTreeSet<String>>()
                .into_iter()
                .collect::<Vec<_>>()
        };
        let all = ["b.ts", "c.ts", "d.ts", "main.ts"];
        assert_eq!(prepared(HashMap::new(), &["main.ts"]), all);
        let kept = |without: &str| {
            let mut records = recorded(&dir).1.for_next(true);
            records.retain(|(_, _, path), _| !path.ends_with(without));
            records
        };
        assert_eq!(prepared(kept("none"), &["main.ts"]), ["main.ts"]);
        // A changed file the walk submits is prepared though it has a record.
        assert_eq!(
            prepared(kept("none"), &["main.ts", "c.ts"]),
            ["c.ts", "main.ts"]
        );
        // A guess without a record is still prepared.
        assert_eq!(prepared(kept("b.ts"), &["main.ts"]), ["b.ts", "main.ts"]);
    }

    #[test]
    fn a_module_taken_over_keeps_its_offer_and_an_edited_one_has_a_new_one() {
        let scratch = tempfile::tempdir().unwrap();
        let dir = scratch.path().canonicalize().unwrap();
        let write = |name: &str, text: &str| std::fs::write(dir.join(name), text).unwrap();
        write("a.ts", "export function one() { return 1; }\n");
        write("b.ts", "export function two() { return 2; }\n");
        write(
            "main.ts",
            "import { one } from './a';\nimport { two } from './b';\nconsole.log(one() + two());\n",
        );
        let offer = |records: &WalkRecords, name: &str| {
            let mut finished = records
                .modules
                .iter()
                .filter(|record| record.stage == Stage::Finish && record.path.ends_with(name));
            finished.next().unwrap().offer.get().cloned()
        };
        let (_, first) = recorded(&dir);
        let (a, b) = (offer(&first, "a.ts"), offer(&first, "b.ts"));
        assert!(a.is_some() && b.is_some() && a != b);
        let kept = first.for_next(true);
        let held = kept.iter().filter(|(key, _)| key.1 == Stage::Finish);
        assert!(
            held.filter(|(_, record)| record.offer.get().is_some())
                .count()
                >= 2
        );
        write("b.ts", "export function two() { return 3; }\n");
        let (_, second) = rebuilt(&dir, kept);
        assert_eq!(offer(&second, "a.ts"), a);
        assert_ne!(offer(&second, "b.ts"), b);
        assert_eq!(offer(&second, "b.ts"), offer(&recorded(&dir).1, "b.ts"));
    }

    /// Which modules' Finish stages a rebuild does again after `edit`.
    #[test]
    fn an_importer_is_done_again_only_for_what_it_looked_up() {
        const LIB: &str = "export function taken(x: number) { return x + 1; }\n\
                           export function shape(x: number) { return { x, y: 1 }; }\n\
                           export function big(x: number) { console.log(x); return x; }\n\
                           export class Box { one() { return 1; } }\n";
        let files = [
            ("lib.ts", LIB),
            ("barrel.ts", "export * from './lib';\n"),
            (
                "direct.ts",
                "import { taken } from './lib';\nconsole.log(taken(1));\n",
            ),
            (
                "through.ts",
                "import { taken } from './barrel';\nconsole.log(taken(2));\n",
            ),
            (
                "missing.ts",
                "import * as all from './barrel';\nimport { later } from './barrel';\nconsole.log(typeof later, typeof all);\n",
            ),
            (
                "boxed.ts",
                "import { Box } from './lib';\nconst box = new Box();\nconsole.log(box.one());\n",
            ),
            ("apart.ts", "console.log('apart');\n"),
            (
                "main.ts",
                "import './direct';\nimport './through';\nimport './missing';\nimport './boxed';\nimport './apart';\n",
            ),
        ];
        let later = "export function later() { return 2; }\n";
        let lib = format!("{LIB}export const pad = 1;\n{later}");
        let redone = |before: &str, after: &str| {
            let scratch = tempfile::tempdir().unwrap();
            let dir = scratch.path().canonicalize().unwrap();
            for (name, text) in files {
                std::fs::write(dir.join(name), text).unwrap();
            }
            std::fs::write(dir.join("lib.ts"), before).unwrap();
            let kept = recorded(&dir).1.for_next(true);
            let finished = |records: &HashMap<StageKey, ModuleRecord>| {
                let of = records.iter().filter(|(key, _)| key.1 == Stage::Finish);
                of.map(|(key, record)| (key.clone(), Arc::as_ptr(record.module.as_ref().unwrap())))
                    .collect::<HashMap<_, _>>()
            };
            let earlier = finished(&kept);
            std::fs::write(dir.join("lib.ts"), after).unwrap();
            let next = finished(&rebuilt(&dir, kept).1.for_next(true));
            let mut redone: Vec<String> = next
                .into_iter()
                .filter(|(key, module)| earlier.get(key) != Some(module))
                .map(|((_, _, path), _)| path.file_stem().unwrap().to_string_lossy().into_owned())
                .collect();
            redone.sort();
            redone.dedup();
            redone
        };
        // What none of them takes changes behind the taken functions.
        let edited = lib.replace("pad = 1", "pad = 2");
        assert_eq!(redone(&lib, &edited), ["lib"]);
        // The taken function changes: directly and through the barrel.
        let edited = lib.replace("x + 1", "x + 2");
        assert_eq!(redone(&lib, &edited), ["direct", "lib", "through"]);
        // A name that was looked up in vain is there now, and the reverse.
        let without = lib.replace("return 2;", "console.log(2); return 2;");
        assert_eq!(redone(&without, &lib), ["lib", "missing"]);
        assert_eq!(redone(&lib, &without), ["lib", "missing"]);
        // A class nobody constructs, with a method that could be copied.
        let added = format!("{lib}class Extra {{ two() {{ return 2; }} }}\n");
        assert_eq!(redone(&lib, &added), ["lib"]);
        // The methods of a class count where it is constructed.
        let edited = lib.replace("return 1; } }", "return 3; } }");
        assert_eq!(redone(&lib, &edited), ["boxed", "lib"]);
        // One more function renumbers those behind it, so none is taken there.
        let edited = without.replace("return 1; } }", "return 1; } two() { return 2; } }");
        assert_eq!(redone(&without, &edited), ["boxed", "lib"]);
    }

    #[test]
    fn an_unchanged_program_asks_the_same_and_an_edit_shows() {
        let scratch = tempfile::tempdir().unwrap();
        let dir = scratch.path().canonicalize().unwrap();
        let write = |name: &str, text: &str| std::fs::write(dir.join(name), text).unwrap();
        write(
            "b.ts",
            "export function twice(n: number) { return n * 2; }\n",
        );
        write("c.ts", "export const other = 1;\n");
        write(
            "main.ts",
            "import { twice } from './b';\nimport './c';\nconsole.log(twice(2));\n",
        );
        let (_ctx, first) = recorded(&dir);
        assert_eq!(first.modules.len(), 6, "three modules, two stages each");
        assert!(first.modules.iter().all(|record| {
            (record.stage == Stage::Enter) == record.source().is_some()
                && record.module.is_some()
                && record.outcome.is_some()
        }));
        let (_again_ctx, again) = recorded(&dir);
        assert_eq!(differences(&first, &again), Vec::<String>::new());

        // `c` finishes after `b`: it could have taken the old body.
        write(
            "b.ts",
            "export function twice(n: number) { return n + n; }\n",
        );
        let (_edited_ctx, edited) = recorded(&dir);
        let found = differences(&first, &edited);
        let names = |stage: &str, file: &str| {
            let who = format!("{stage} {}", dir.join(file).display());
            found.iter().any(|difference| difference.contains(&who))
        };
        assert!(
            names("Enter", "b.ts") && names("Finish", "b.ts"),
            "{found:?}"
        );
        assert!(names("Finish", "main.ts"), "{found:?}");
        assert!(
            !names("Enter", "main.ts") && !names("Enter", "c.ts"),
            "{found:?}"
        );
    }

    #[test]
    fn a_rebuild_tells_again_what_it_takes_over() {
        let scratch = tempfile::tempdir().unwrap();
        let dir = scratch.path().canonicalize().unwrap();
        let write = |name: &str, text: &str| std::fs::write(dir.join(name), text).unwrap();
        write(
            "b.ts",
            "import { T } from './recordTestUnknownName';\nexport let x: T | undefined;\n",
        );
        write("main.ts", "import './b';\nconsole.log(1);\n");
        let warnings = |records: &WalkRecords| {
            let told = records.modules.iter().flat_map(|record| &record.told);
            told.filter(|line| line.contains("recordTestUnknownName"))
                .count()
        };
        let (_ctx, first) = recorded(&dir);
        let expected = warnings(&first);
        assert!(expected > 0, "the module has a warning");
        write("main.ts", "import './b';\nconsole.log(2);\n");
        let (_ctx, edited) = rebuilt(&dir, first.for_next(true));
        assert_eq!(edited.taken_over, 2, "{:?}", edited.redone);
        assert_eq!(warnings(&edited), expected);
        assert_eq!(
            differences(&edited, &reference(&dir).1),
            Vec::<String>::new()
        );
    }

    #[test]
    fn a_rebuild_takes_over_what_an_edit_does_not_reach() {
        let scratch = tempfile::tempdir().unwrap();
        let dir = scratch.path().canonicalize().unwrap();
        let write = |name: &str, text: &str| std::fs::write(dir.join(name), text).unwrap();
        write("a.ts", "export const first = 1;\n");
        write(
            "b.ts",
            "export function twice(n: number) { return n * 2; }\n",
        );
        write(
            "main.ts",
            "import './a';\nimport { twice } from './b';\nconsole.log(twice(2));\n",
        );
        let (_ctx, first) = recorded(&dir);
        assert_eq!(first.taken_over, 0);

        let (_ctx, same) = rebuilt(&dir, first.for_next(true));
        assert_eq!(same.taken_over, 6, "{:?}", same.redone);
        assert_eq!(differences(&same, &reference(&dir).1), Vec::<String>::new());

        write(
            "b.ts",
            "export function twice(n: number) { return n + n; }\n",
        );
        let (_ctx, edited) = rebuilt(&dir, same.for_next(true));
        assert_eq!(
            differences(&edited, &reference(&dir).1),
            Vec::<String>::new()
        );
        // Both stages of `b`, and `main`, which takes its candidate.
        assert_eq!(edited.taken_over, 3, "{:?}", edited.redone);

        // A new class moves the ids of the classes after it.
        write("a.ts", "export class First { one() { return 1; } }\n");
        let (_ctx, class) = rebuilt(&dir, edited.for_next(true));
        assert_eq!(
            differences(&class, &reference(&dir).1),
            Vec::<String>::new()
        );
    }

    /// A program is the one before when all its stages came to the same, not
    /// when nothing was done again.
    #[test]
    fn a_comment_at_the_end_leaves_the_program_and_code_does_not() {
        let scratch = tempfile::tempdir().unwrap();
        let dir = scratch.path().canonicalize().unwrap();
        let write = |name: &str, text: &str| std::fs::write(dir.join(name), text).unwrap();
        let twice = "export function twice(n: number) { return n * 2; }\n";
        write("b.ts", twice);
        write(
            "main.ts",
            "import { twice } from './b';\nconsole.log(twice(2));\n",
        );
        let (_ctx, first) = recorded(&dir);
        let one = first.walked().expect("every stage succeeded");

        let (_ctx, same) = rebuilt(&dir, first.for_next(true));
        assert_eq!(same.walked().as_ref(), Some(&one));

        write("b.ts", &format!("{twice}// a comment\n"));
        let (_ctx, comment) = rebuilt(&dir, same.for_next(true));
        assert!(comment.taken_over < 4, "the edited module is done again");
        assert_eq!(comment.walked().as_ref(), Some(&one));

        // The comment moves the code.
        write("b.ts", &format!("// a comment\n{twice}"));
        let (_ctx, moved) = rebuilt(&dir, comment.for_next(true));
        assert!(moved.walked().is_some_and(|walked| walked != one));

        write("b.ts", &twice.replace('2', "3"));
        let (_ctx, edited) = rebuilt(&dir, moved.for_next(true));
        assert!(edited.walked().is_some_and(|walked| walked != one));
    }

    #[test]
    fn a_comment_behind_a_re_export_leaves_the_program() {
        let scratch = tempfile::tempdir().unwrap();
        let dir = scratch.path().canonicalize().unwrap();
        let write = |name: &str, text: &str| std::fs::write(dir.join(name), text).unwrap();
        let twice = "export function twice(n: number) { return n * 2; }\n";
        write("b.ts", twice);
        write("barrel.ts", "export * from './b';\n");
        write(
            "main.ts",
            "import { twice } from './barrel';\nconsole.log(twice(2));\n",
        );
        let (_ctx, first) = recorded(&dir);
        let one = first.walked().expect("every stage succeeded");
        assert!(!one.between.is_empty(), "the driver followed the re-export");

        write("b.ts", &format!("{twice}// a comment\n"));
        let (_ctx, comment) = rebuilt(&dir, first.for_next(true));
        assert_eq!(comment.walked().as_ref(), Some(&one));

        write("b.ts", &twice.replace('2', "3"));
        let (_ctx, edited) = rebuilt(&dir, comment.for_next(true));
        assert!(edited.walked().is_some_and(|walked| walked != one));
    }

    /// `barrel` and `inner` re-export each other. `inner` rests on the summary
    /// of `barrel`, which the scan makes while `barrel` is entered and knows
    /// already where its own imports lead.
    #[test]
    fn a_finding_rests_on_what_its_maker_knew() {
        let scratch = tempfile::tempdir().unwrap();
        let dir = scratch.path().canonicalize().unwrap();
        let write = |name: &str, text: &str| std::fs::write(dir.join(name), text).unwrap();
        let manifest = |file: &str| {
            let text =
                format!(r#"{{"name":"dep","version":"1.0.0","type":"module","main":"{file}"}}"#);
            write("node_modules/dep/package.json", &text);
        };
        std::fs::create_dir_all(dir.join("node_modules/dep")).unwrap();
        write("package.json", r#"{"name":"app","type":"module"}"#);
        write("node_modules/dep/x.js", "export const f = 1;\n");
        write("node_modules/dep/y.js", "export const f = 2;\n");
        manifest("x.js");
        write(
            "barrel.ts",
            "export * from 'dep';\nexport * from './b';\nexport * from './inner';\n",
        );
        write("b.ts", "export const k = 1;\n");
        write("c.ts", "export const g = 1;\n");
        write(
            "inner.ts",
            "export * from './c';\nexport * from './barrel';\n",
        );
        write("user.ts", "import { f } from 'dep';\nconsole.log(f);\n");
        write(
            "main.ts",
            "import { k, g } from './barrel';\nimport './user';\nconsole.log(k, g);\n",
        );
        let same_as_anew = |earlier: WalkRecords| {
            let (ctx, records) = rebuilt(&dir, earlier.for_next(true));
            let (anew, full) = reference(&dir);
            assert_eq!(differences(&records, &full), Vec::<String>::new());
            assert_eq!(ctx.resolve_cache, anew.resolve_cache);
            records
        };
        let (_ctx, first) = recorded(&dir);
        assert_eq!(
            differences(&first, &reference(&dir).1),
            Vec::<String>::new()
        );
        let same = same_as_anew(first);
        assert_eq!(same.taken_over, same.modules.len(), "{:?}", same.redone);

        // Only `inner` and what comes after it is entered anew.
        write("c.ts", "export const g = 2;\n");
        let edited = same_as_anew(same);

        // `dep` leads to another file: also for `user`, which comes last.
        manifest("y.js");
        let moved = same_as_anew(edited);
        manifest("x.js");
        same_as_anew(moved);
    }

    /// `log` without the questions `dropped` names, shared parts included.
    fn without(log: &[Entry], dropped: &impl Fn(&str) -> bool) -> Vec<Entry> {
        let kept = log.iter().filter_map(|entry| match entry {
            Entry::File(read) if dropped(&format!("{:?}", read.ask)) => None,
            Entry::State(question, _) if dropped(&question.name()) => None,
            Entry::Shared(part) => Some(Entry::Shared(without(part, dropped).into())),
            entry => Some(entry.clone()),
        });
        kept.collect()
    }

    #[test]
    fn a_question_a_kept_record_lacks_is_reported_though_nothing_else_differs() {
        let scratch = tempfile::tempdir().unwrap();
        let dir = scratch.path().canonicalize().unwrap();
        let write = |name: &str, text: &str| std::fs::write(dir.join(name), text).unwrap();
        write("b.ts", "export function one() { return 1; }\n");
        write(
            "main.ts",
            "import { one } from './b';\nconsole.log(one());\n",
        );
        let question = |record: &ModuleRecord, name: &str| {
            let mut found = false;
            each(&record.log, &mut HashSet::new(), &mut |entry| {
                found |= match entry {
                    Entry::File(read) => format!("{:?}", read.ask) == name,
                    Entry::State(question, _) => question.name().contains(name),
                    Entry::Shared(_) | Entry::Told(_) => false,
                }
            });
            found
        };
        for (stage, name) in [(Stage::Enter, "Bytes"), (Stage::Finish, "walk_view.rs")] {
            let mut kept = recorded(&dir).1.for_next(true);
            let key = (1, stage, dir.join("b.ts"));
            let record = kept.get_mut(&key).unwrap();
            assert!(question(record, name));
            record.log = without(&record.log, &|asked| asked.contains(name));
            let (_ctx, records) = rebuilt(&dir, kept);
            assert_eq!(records.taken_over, records.modules.len());
            let found = differences(&records, &reference(&dir).1);
            assert_eq!(found.len(), 1, "{found:?}");
            assert!(found[0].contains("b.ts"), "{found:?}");
            assert!(found[0].contains("missing question: "), "{found:?}");
            assert!(found[0].contains(name), "{found:?}");
        }
    }

    /// What a module asks does not depend on which module came first: neither
    /// to a package, nor to an edge of their folder, nor to a tree of
    /// re-exports, one with a cycle included.
    #[test]
    fn the_questions_of_a_module_do_not_depend_on_who_came_first() {
        let scratch = tempfile::tempdir().unwrap();
        let dir = scratch.path().canonicalize().unwrap();
        let write = |name: &str, text: &str| std::fs::write(dir.join(name), text).unwrap();
        std::fs::create_dir_all(dir.join("node_modules/dep")).unwrap();
        write("package.json", r#"{"name":"app","type":"module"}"#);
        write(
            "node_modules/dep/package.json",
            r#"{"name":"dep","version":"1.0.0","type":"module","main":"x.js"}"#,
        );
        write("node_modules/dep/x.js", "export const f = 1;\n");
        write("base.ts", "export const base = 1;\n");
        write("left.ts", "export * from './base';\nexport * from 'dep';\n");
        write(
            "right.ts",
            "export * from './base';\nexport * from './left';\n",
        );
        write("ring.ts", "export * from './back';\nexport const r = 1;\n");
        write(
            "back.ts",
            "export * from './ring';\nexport * from './base';\n",
        );
        write(
            "one.ts",
            "export * from './left';\nexport * from './back';\nexport const o = 1;\n",
        );
        write(
            "two.ts",
            "export * from './right';\nexport * from './ring';\nexport const t = 1;\n",
        );
        let main = |order: [&str; 4]| {
            let imports = order.map(|name| match name {
                "one" => "import { o, r } from './one';\n",
                "two" => "import { t, base } from './two';\n",
                "dep" => "import { f } from 'dep';\n",
                _ => "import { r as back } from './back';\n",
            });
            let used = "console.log(o, r, t, base, f, back);\n";
            write("main.ts", &(imports.concat() + used));
        };
        let orders = [
            ["one", "two", "dep", "back"],
            ["two", "one", "dep", "back"],
            ["dep", "back", "two", "one"],
            ["back", "one", "dep", "two"],
            ["one", "two", "dep", "back"],
        ];
        let mut kept = HashMap::new();
        for order in orders {
            main(order);
            let (_ctx, records) = rebuilt(&dir, kept);
            let (_ctx, full) = reference(&dir);
            assert_eq!(differences(&records, &full), Vec::<String>::new());
            kept = records.for_next(true);
        }
    }
}
