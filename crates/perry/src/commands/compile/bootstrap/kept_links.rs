//! The checks of the program's imports, kept from one `perry dev` build to
//! the next: module linking and the exports demanded of opaque CommonJS
//! modules between the walks, and the import checks after them.
//!
//! Such a check fails the build or finds one answer for the program. The
//! answer rests on what the check reads of every module ([`Linked`],
//! [`named_exports::ImportUses`]), on which modules there are, and on the questions it asks
//! beside them: where a specifier leads, what a file holds. A build that finds
//! all of it as it was takes the answer over. What is kept is one digest per
//! module and the questions. A failed check is not kept, and a one-shot
//! compile keeps nothing.

use super::super::CompilationContext;
use super::super::collect_modules::record;
use super::super::dev_session::verify_requested;
use super::named_exports;
use anyhow::Result;
use perry_hir::{Export, Import, Module, TypeAugmentation, TypeExport};
use perry_parser::reads::{self, Digest, Entry, Evidence, digest_of, digest_of_text};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt::Debug;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// What the import checks read of a module beside its code. They see the
/// module through this alone: what a method gives out is in
/// [`Self::digest`].
#[derive(Clone, Copy)]
pub(super) struct Linked<'a>(&'a Module);

impl<'a> Linked<'a> {
    pub(super) fn of(module: &'a Module) -> Self {
        Self(module)
    }

    pub(super) fn imports(self) -> &'a [Import] {
        &self.0.imports
    }

    pub(super) fn exports(self) -> &'a [Export] {
        &self.0.exports
    }

    pub(super) fn type_exports(self) -> &'a [TypeExport] {
        &self.0.type_exports
    }

    pub(super) fn type_augmentations(self) -> &'a [TypeAugmentation] {
        &self.0.type_augmentations
    }

    pub(super) fn redeclared_imports(self) -> impl Iterator<Item = &'a String> {
        self.0.locally_redeclared_imports.iter()
    }

    pub(super) fn is_commonjs_wrap(self) -> bool {
        self.0.is_commonjs_wrap()
    }

    /// Asked of the locals of its exports.
    pub(super) fn is_type_only_export_binding(self, local: &str) -> bool {
        self.0.is_type_only_export_binding(local)
    }

    fn digest(self) -> Digest {
        let erased = self.0.type_only_export_bindings();
        let locals = self.exports().iter().filter_map(|export| match export {
            Export::Named { local, .. } => Some(local.as_str()),
            _ => None,
        });
        let type_only: BTreeSet<&str> = locals.filter(|local| erased.contains(local)).collect();
        let redeclared: BTreeSet<&String> = self.redeclared_imports().collect();
        digest_of_text(&(
            self.imports(),
            self.exports(),
            self.type_exports(),
            self.type_augmentations(),
            self.is_commonjs_wrap(),
            type_only,
            redeclared,
        ))
    }
}

/// Which module this is: the result of the stage that finished it, and the
/// two answers by which `lowered_program::settle` edits every module's code.
#[derive(Clone, Copy, PartialEq)]
struct Made {
    result: u64,
    settled: Option<(bool, bool)>,
}

/// The digest of a module's [`named_exports::ImportUses`], and the one of all it shows the
/// checks between the walks.
struct Known {
    made: Made,
    uses: Digest,
    whole: Digest,
}

/// What a session keeps of the import checks.
#[derive(Default)]
pub(crate) struct KeptLinks {
    between_walks: Mutex<HashMap<PathBuf, Known>>,
    after_walks: Mutex<HashMap<PathBuf, Known>>,
    link: Mutex<Option<Checked<()>>>,
    demand: Mutex<Option<Checked<Demand>>>,
    program: Mutex<Option<Checked<()>>>,
}

type Demand = BTreeMap<PathBuf, BTreeSet<String>>;

/// The answer of a check, with all it rests on.
struct Checked<R> {
    modules: Digest,
    asked: Evidence,
    answer: R,
}

fn lock<T>(kept: &Mutex<T>) -> MutexGuard<'_, T> {
    kept.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The digest of what the checks read of the program's modules, which modules
/// there are included. `None` where nothing is kept.
#[derive(Clone, Copy)]
pub(super) struct Modules(Option<Digest>);

impl Modules {
    /// The modules as the first walk finished them.
    pub(super) fn between_walks(ctx: &CompilationContext) -> Self {
        Self::read(ctx, |kept| &kept.between_walks, None)
    }

    /// The modules after `lowered_program::settle` and the pruning of
    /// re-exports, which writes the export lists: those are read again.
    fn after_walks(ctx: &CompilationContext) -> Self {
        let settled = (ctx.cjs_closed, ctx.reflect_metadata_installed);
        Self::read(ctx, |kept| &kept.after_walks, Some(settled))
    }

    fn read(
        ctx: &CompilationContext,
        known: impl Fn(&KeptLinks) -> &Mutex<HashMap<PathBuf, Known>>,
        settled: Option<(bool, bool)>,
    ) -> Self {
        let passes = ctx.pass_results.as_deref();
        let Some((kept, records)) = passes.zip(ctx.walk_records.as_deref()) else {
            return Self(None);
        };
        let finished = records.finished();
        let mut known = lock(known(&kept.links));
        let mut before = std::mem::take(&mut *known);
        let mut all = Vec::with_capacity(ctx.native_modules.len());
        for (path, module) in ctx.native_modules.shared() {
            let made = finished.get(path.as_path()).and_then(|(result, made)| {
                // Between the walks nobody wrote to the module.
                let same = settled.is_some() || std::sync::Arc::ptr_eq(made, module);
                same.then_some(Made {
                    result: *result,
                    settled,
                })
            });
            let before = before.remove(path);
            let before = before.filter(|before| Some(before.made) == made);
            let uses = || digest_of(&named_exports::import_uses(module));
            let whole = |uses: Digest| digest_of(&(Linked::of(module).digest(), uses));
            let (uses, whole) = match before {
                Some(before) if settled.is_none() => (before.uses, before.whole),
                Some(before) => (before.uses, whole(before.uses)),
                None => {
                    let uses = uses();
                    (uses, whole(uses))
                }
            };
            all.push((path, whole));
            if let Some(made) = made {
                known.insert(path.clone(), Known { made, uses, whole });
            }
        }
        Self(Some(digest_of(&all)))
    }

    /// The answer of `check`: the one of the build before where the modules
    /// and the answers to all it asked are the same. `PERRY_DEV_VERIFY` makes
    /// the check in any case, and fails where the kept answer is another or
    /// lacks a question.
    fn answer<R: Clone + PartialEq + Debug>(
        self,
        ctx: &mut CompilationContext,
        name: &str,
        of: impl Fn(&KeptLinks) -> &Mutex<Option<Checked<R>>>,
        check: impl FnOnce(&CompilationContext) -> Result<R>,
    ) -> Result<R> {
        let Some((modules, passes)) = self.0.zip(ctx.pass_results.clone()) else {
            return check(ctx);
        };
        let kept = of(&passes.links);
        let before = lock(kept).take();
        let before = before.filter(|before| {
            before.modules == modules && record::log_holds(ctx, before.asked.log())
        });
        let now = match before {
            Some(before) if !verify_requested() => {
                reads::tell_again(before.asked.log());
                before
            }
            before => {
                let (answer, asked) = Evidence::of(true, || check(ctx));
                let answer = match answer {
                    Ok(answer) => answer,
                    Err(_) if before.is_some() => anyhow::bail!(
                        "dev session: the kept answer of {name} is not what a full build finds: it fails"
                    ),
                    Err(error) => {
                        asked.note();
                        return Err(error);
                    }
                };
                if let Some(before) = before {
                    anyhow::ensure!(
                        before.answer == answer,
                        "dev session: the kept answer of {name} is not what a full build finds: {:?}, now {answer:?}",
                        before.answer
                    );
                    anyhow::ensure!(
                        questions(before.asked.log()) == questions(asked.log()),
                        "dev session: the kept answer of {name} rests on other questions than in a full build"
                    );
                    eprintln!("dev session verified: {name}");
                }
                Checked {
                    modules,
                    asked,
                    answer,
                }
            }
        };
        now.asked.note();
        let answer = now.answer.clone();
        *lock(kept) = Some(now);
        Ok(answer)
    }
}

/// The questions of a log with their answers, in an order of their own.
fn questions(log: &[Entry]) -> BTreeSet<String> {
    let mut all = BTreeSet::new();
    reads::each(log, &mut HashSet::new(), &mut |entry| match entry {
        Entry::File(read) => {
            all.insert(format!("{read:?}"));
        }
        Entry::State(question, answer) => {
            all.insert(format!("{} {answer:?}", question.name()));
        }
        Entry::Shared(_) | Entry::Told(_) => {}
    });
    all
}

/// [`named_exports::enforce_link`].
pub(super) fn enforce_link(ctx: &mut CompilationContext, modules: Modules) -> Result<()> {
    let check = named_exports::enforce_link;
    modules.answer(ctx, "module linking", |kept| &kept.link, check)
}

/// [`named_exports::opaque_cjs_demand`].
pub(super) fn opaque_cjs_demand(ctx: &mut CompilationContext, modules: Modules) -> Result<Demand> {
    let find = |ctx: &CompilationContext| Ok(named_exports::opaque_cjs_demand(ctx));
    modules.answer(ctx, "the CommonJS demand", |kept| &kept.demand, find)
}

/// [`named_exports::enforce`].
pub(super) fn enforce(ctx: &mut CompilationContext) -> Result<()> {
    let modules = Modules::after_walks(ctx);
    let check = named_exports::enforce;
    modules.answer(ctx, "the import checks", |kept| &kept.program, check)
}

#[cfg(test)]
mod tests {
    use super::super::super::collect_modules::record::WalkRecords;
    use super::*;
    use std::sync::Arc;

    /// `main.ts` reads `one` of `a.ts`, which has more from `./b`.
    fn program() -> CompilationContext {
        let mut ctx = CompilationContext::new(PathBuf::from("/repo"));
        set(
            &mut ctx,
            "main.ts",
            "import { one } from './a'; console.log(one);",
        );
        set(
            &mut ctx,
            "a.ts",
            "export const one = 1; export * from './b';",
        );
        set(&mut ctx, "b.ts", "export const two = 2;");
        leads(&mut ctx, "./b", Some("b.ts"));
        ctx.pass_results = Some(Arc::default());
        ctx
    }

    fn set(ctx: &mut CompilationContext, name: &str, source: &str) {
        let path = PathBuf::from("/repo").join(name);
        let parsed = perry_parser::parse_typescript(source, name).unwrap();
        let mut module =
            perry_hir::lower::lower_module(&parsed, name, &path.to_string_lossy()).unwrap();
        for import in &mut module.imports {
            let target = import.source.trim_start_matches("./");
            import.resolved_path = Some(format!("/repo/{target}.ts"));
            import.module_kind = perry_hir::ModuleKind::NativeCompiled;
        }
        ctx.native_modules.insert(path, module);
    }

    fn leads(ctx: &mut CompilationContext, source: &str, to: Option<&str>) {
        let to = to.map(|name| {
            let path = PathBuf::from("/repo").join(name);
            (path, perry_hir::ModuleKind::NativeCompiled)
        });
        let from = (source.to_owned(), PathBuf::from("/repo"));
        ctx.resolve_cache.insert(from, to);
    }

    /// Is linking checked, or its answer taken from the build before? The
    /// check that may run is the real one.
    fn checks(ctx: &mut CompilationContext) -> bool {
        ctx.walk_records = Some(Box::new(WalkRecords::default()));
        let mut ran = false;
        let modules = Modules::between_walks(ctx);
        let check = |ctx: &CompilationContext| {
            ran = true;
            named_exports::enforce_link(ctx)
        };
        let _ = modules.answer(ctx, "module linking", |kept| &kept.link, check);
        ran
    }

    #[test]
    fn linking_is_checked_again_when_a_module_shows_other_imports_or_exports() {
        let mut ctx = program();
        assert!(checks(&mut ctx));
        assert!(!checks(&mut ctx));
        let edits = [
            // Code alone is not read.
            ("b.ts", "export const two = 2 + 3; console.log(two);", false),
            ("b.ts", "export const three = 2;", true),
            (
                "b.ts",
                "export const three = 2; export type T = string;",
                true,
            ),
            ("a.ts", "export const one = 1;", true),
            ("main.ts", "import { one } from './a'; one;", false),
            // No code reads the import any more.
            ("main.ts", "import { one } from './a';", true),
            ("main.ts", "import { one as uno } from './a';", true),
            ("c.ts", "export const four = 4;", true),
        ];
        for (name, source, again) in edits {
            set(&mut ctx, name, source);
            assert_eq!(checks(&mut ctx), again, "{name}: {source}");
            assert!(!checks(&mut ctx), "{name}: {source}");
        }
        ctx.native_modules.remove(&PathBuf::from("/repo/c.ts"));
        assert!(checks(&mut ctx));
    }

    #[test]
    fn linking_is_checked_again_when_a_specifier_leads_elsewhere() {
        let mut ctx = program();
        set(
            &mut ctx,
            "main.ts",
            "import { two } from './a'; console.log(two);",
        );
        assert!(checks(&mut ctx));
        assert!(!checks(&mut ctx));
        // Nothing was asked about this one.
        leads(&mut ctx, "./other", Some("b.ts"));
        assert!(!checks(&mut ctx));
        // A failed check is not kept: it fails again.
        leads(&mut ctx, "./b", Some("main.ts"));
        assert!(checks(&mut ctx));
        assert!(checks(&mut ctx));
        leads(&mut ctx, "./b", None);
        assert!(checks(&mut ctx));
        assert!(!checks(&mut ctx));
    }

    #[test]
    fn the_demand_rests_on_the_text_of_the_target_and_on_the_demand_so_far() {
        let scratch = tempfile::tempdir().unwrap();
        let target = scratch.path().canonicalize().unwrap().join("target.cjs");
        let opaque = "const all = { x: 1 }; module.exports = Object.assign({}, all);\n";
        std::fs::write(&target, opaque).unwrap();
        let mut ctx = program();
        set(
            &mut ctx,
            "main.ts",
            "import { x } from './a'; console.log(x);",
        );
        let main = ctx.native_modules.get_mut(&PathBuf::from("/repo/main.ts"));
        main.unwrap().imports[0].resolved_path = Some(target.to_string_lossy().into_owned());
        ctx.native_modules
            .insert(target.clone(), Module::new("target"));
        let demand = |ctx: &mut CompilationContext| {
            reads::begin_build();
            ctx.walk_records = Some(Box::new(WalkRecords::default()));
            let modules = Modules::between_walks(ctx);
            let found = opaque_cjs_demand(ctx, modules).unwrap();
            assert_eq!(found, named_exports::opaque_cjs_demand(ctx));
            found
        };
        let names = demand(&mut ctx);
        assert_eq!(names[&target], BTreeSet::from(["x".to_owned()]));
        assert_eq!(demand(&mut ctx), names);
        std::fs::write(&target, "exports.y = 1;\n").unwrap();
        assert!(demand(&mut ctx).is_empty());
        std::fs::remove_file(&target).unwrap();
        assert!(demand(&mut ctx).is_empty());
        std::fs::write(&target, opaque).unwrap();
        assert_eq!(demand(&mut ctx), names);
        ctx.cjs_demanded_exports = BTreeMap::from([(target.clone(), BTreeSet::new())]);
        ctx.cjs_demanded_exports
            .insert(PathBuf::from("/repo/z.cjs"), BTreeSet::new());
        assert_eq!(demand(&mut ctx).len(), 2);
    }

    #[test]
    fn a_one_shot_build_keeps_nothing() {
        let mut ctx = program();
        ctx.pass_results = None;
        assert!(checks(&mut ctx));
        assert!(checks(&mut ctx));
    }
}
