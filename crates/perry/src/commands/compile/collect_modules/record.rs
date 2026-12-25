//! What each module's collection read and what it left behind.
//!
//! `perry dev` is to keep a module's work from one build to the next and to
//! use it again where a build would do the same work: where every question the
//! work asked has the same answer. A [`ModuleRecord`] holds those questions
//! with their answers, and the outcome. The questions note themselves where
//! they are answered: in the file functions of [`perry_parser::reads`], the
//! methods of [`super::walk_view::WalkView`] and the program's lowering notes.
//!
//! Nothing uses a record yet. A program is recorded under
//! `PERRY_DEV_RECORD_CHECK`, which collects it a second time and reports each
//! module whose questions have other answers then ([`Check`]).

use std::any::Any;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::{Debug, Write as _};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use perry_hir::{ClassId, Module};
use perry_parser::reads::{
    self, digest_of, digest_of_text, each, Answer, Answers, Ask, Digest, Entry, Question,
};

use super::super::types::CompilationContext;
use super::walk_config::WalkConfig;
use super::walk_io::Contribution;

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
    /// Every question the work asked, with its answer.
    log: Vec<Entry>,
    /// The class ids it gave out, from the first one it could take.
    class_ids: Range<ClassId>,
    /// All it added to the program, without the module itself.
    #[allow(dead_code)] // for the replay
    contribution: Contribution,
    /// The module it finished, shared with the program.
    module: Option<Arc<Module>>,
}

impl ModuleRecord {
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

/// The records of a program's walks.
#[derive(Default)]
pub(crate) struct WalkRecords {
    /// The settings of each walk.
    walks: Vec<Digest>,
    modules: Vec<ModuleRecord>,
    /// Where the Enter record of a module of the current walk is.
    entered: HashMap<PathBuf, usize>,
    /// What the driver asked between the modules.
    session: Vec<Entry>,
    /// Per question of an Enter stage: how many modules had another answer
    /// when their Finish stage began.
    moved_before_finish: BTreeMap<String, usize>,
    finishes_after_a_move: usize,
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
    let settings = settings(WalkConfig::of(ctx));
    if let Some(records) = &mut ctx.walk_records {
        records.walks.push(settings);
        records.entered.clear();
    }
}

/// Fold `out` into the program and record the work that wrote it.
pub(super) fn absorb(
    ctx: &mut CompilationContext,
    of: Option<(Stage, &Path)>,
    log: Vec<Entry>,
    mut out: Contribution,
    class_ids: Range<ClassId>,
) {
    let Some((stage, path)) = of else {
        out.absorb(ctx);
        if let Some(records) = &mut ctx.walk_records {
            records.session.extend(log);
        }
        return;
    };
    let finished = out.finished.take();
    let contribution = out.clone();
    let key = finished.as_ref().map(|(path, _)| path.clone());
    out.finished = finished;
    out.absorb(ctx);
    let module = key.and_then(|key| ctx.native_modules.shared().get(&key).cloned());
    if let Some(records) = &mut ctx.walk_records {
        if stage == Stage::Enter {
            let index = records.modules.len();
            records.entered.insert(path.to_owned(), index);
        }
        records.modules.push(ModuleRecord {
            walk: records.walks.len(),
            stage,
            path: path.to_owned(),
            log,
            class_ids,
            contribution,
            module,
        });
    }
}

/// The Finish stage of the module at `path` begins: count the questions of its
/// Enter stage that have another answer by now. A replay that has to finish
/// the module anew needs its Enter stage's work, which is not kept.
pub(super) fn begin_finish(ctx: &mut CompilationContext, path: &Path) {
    let Some(mut records) = ctx.walk_records.take() else {
        return;
    };
    let mut moved = HashSet::new();
    if let Some(index) = records.entered.get(path) {
        let log = &records.modules[*index].log;
        each(log, &mut HashSet::new(), &mut |entry| {
            if let Entry::State(question, answer) = entry {
                if question.again(ctx) != *answer {
                    moved.insert(kind(&question.name()).to_owned());
                }
            }
        });
    }
    records.finishes_after_a_move += usize::from(!moved.is_empty());
    for question in moved {
        *records.moved_before_finish.entry(question).or_default() += 1;
    }
    ctx.walk_records = Some(records);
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
        strict_unimplemented,
        strict_dynamic_import,
        cjs_require_diagnostics,
        macro_import_stack,
        precompile_capture,
        precompile_results,
        cjs_demanded_exports,
        cjs_wrap_closed,
        cross_module_class_field_types,
        cross_module_class_accessors,
        export_prunes,
    } = config;
    let parts: [&dyn Debug; 40] = [
        &project_root,
        &entry_canonical,
        &cache_root,
        &cache_dir,
        &bun_platform,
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
        &strict_unimplemented,
        &strict_dynamic_import,
        &cjs_require_diagnostics,
        &macro_import_stack,
        &precompile_capture,
        &sorted(precompile_results),
        &cjs_demanded_exports,
        &cjs_wrap_closed,
        &sorted(cross_module_class_field_types),
        &sorted(cross_module_class_accessors),
        &export_prunes,
    ];
    digest_of(&parts.map(|part| digest_of_text(part)))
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
                Entry::Shared(_) => {}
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
        eprintln!(
            "dev records: {} modules finished after an answer of their first stage moved: {:?}",
            first.finishes_after_a_move, first.moved_before_finish
        );
        Ok(())
    }
}

/// The stages of `first` a rebuild that is `again` could not take over.
fn differences(first: &WalkRecords, again: &WalkRecords) -> Vec<String> {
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
                Entry::Shared(_) => return,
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
        let then = answers(two);
        for (question, answer) in answers(one) {
            match then.get(&question) {
                Some(other) if *other == answer => {}
                Some(_) => reasons.push(format!("other answer: {question}")),
                None => reasons.push(format!("not asked again: {question}")),
            }
        }
        // The same answers have to give the same module: anything else is an
        // input no question covers.
        let hash = |module: &Option<Arc<Module>>| {
            let module = module.as_ref();
            module.map(|module| perry_hir::stable_hash::hash_module(module))
        };
        if hash(&one.module) != hash(&two.module) {
            reasons.push("another module".to_owned());
        }
        if !reasons.is_empty() {
            let count = reasons.len();
            reasons.truncate(6);
            found.push(format!("{who}: {count}: {}", reasons.join("; ")));
        }
    }
    found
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
    use crate::commands::progress::VerboseProgress;
    use crate::OutputFormat;

    fn recorded(dir: &Path) -> (CompilationContext, WalkRecords) {
        reads::begin_build();
        let mut ctx = CompilationContext::new(dir.to_owned());
        ctx.walk_records = Some(Default::default());
        super::super::collect_modules(
            &dir.join("main.ts"),
            &mut ctx,
            &mut HashSet::new(),
            OutputFormat::Text,
            None,
            &mut 1,
            false,
            &VerboseProgress::new(OutputFormat::Text, 0),
            None,
        )
        .unwrap();
        let records = take(&mut ctx, Vec::new()).unwrap();
        (ctx, *records)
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
                && (record.stage == Stage::Finish) == record.module.is_some()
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
}
