//! What `perry dev` keeps from one build to the next.
//!
//! A session keeps the record of every module's collection ([`record`]), and
//! no parsed source. The next build asks the recorded questions again
//! and takes over each stage whose answers are the same. A one-shot compile
//! has no session: it records nothing and takes nothing over. The passes over
//! the finished program keep their results per module the same way
//! ([`super::pass_results`]).

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use anyhow::Result;

use super::ParseCache;
use super::collect_modules::record::{
    ModuleRecord, StageKey, WalkRecords, differences, finished_as_recorded,
};
use super::collect_modules::reexport_prune::scan::KeptTexts;
use super::pass_results::KeptPasses;
use super::types::CompilationContext;

#[derive(Default)]
pub struct DevSession {
    pub(super) parse_cache: ParseCache,
    pub(super) walks: KeptWalks,
    /// [`Self::return_freed_once`] did.
    freed_returned: bool,
}

impl DevSession {
    pub fn new() -> Self {
        Self::default()
    }

    /// For one build that keeps nothing and is compared with another session's.
    pub fn for_one_build() -> Self {
        let mut session = Self::default();
        session.walks.given_up = true;
        session
    }

    pub fn parse_cache(&mut self) -> &mut ParseCache {
        &mut self.parse_cache
    }

    /// One line on what the last build took over; `None` when it collected
    /// nothing.
    pub fn summary(&self) -> Option<&str> {
        self.walks.summary.as_deref()
    }

    /// After the first build that compiled modules, return the memory its jobs
    /// freed: the session waits for an edit now, and a rebuild compiles few.
    pub fn return_freed_once(&mut self) {
        if !std::mem::replace(&mut self.freed_returned, true) {
            super::host_memory::return_freed();
        }
    }

    /// Give up what is kept when this process holds more than it may with a
    /// session, for good. What to tell the user when it did.
    pub fn forget_if_large(&mut self) -> Option<String> {
        if !is_on() || self.walks.given_up {
            return None;
        }
        let large = super::dev_memory::too_large()?;
        // What `PERRY_DEV_VERIFY` compares of the last build stays.
        self.parse_cache = ParseCache::default();
        self.walks.give_up();
        Some(large)
    }
}

/// The LLVM units of each module, each unit by the hash of its final IR and of
/// all else LLVM is given.
pub(crate) type UnitNames = Arc<Mutex<BTreeMap<PathBuf, Vec<String>>>>;

/// The module at `path` was compiled to `units`, now or when its object was
/// cached.
pub(super) fn note_units(ctx: &CompilationContext, path: &Path, units: &[String]) {
    if let Some(names) = &ctx.unit_names {
        let mut names = names.lock().unwrap_or_else(PoisonError::into_inner);
        names.insert(path.to_owned(), units.to_owned());
    }
}

/// Fail when a module has other LLVM units in `session` than in the build of
/// `full`, which started from nothing.
pub fn compare_units(session: &DevSession, full: &DevSession) -> Result<()> {
    let of = |session: &DevSession| {
        let names = session.walks.units.lock();
        names.unwrap_or_else(PoisonError::into_inner).clone()
    };
    let (one, two) = (of(session), of(full));
    let mut found = Vec::new();
    for path in one
        .keys()
        .chain(two.keys().filter(|path| !one.contains_key(*path)))
    {
        let count = |units: Option<&Vec<String>>| {
            units.map_or("no code".to_owned(), |units| {
                format!("{} units", units.len())
            })
        };
        let (units, then) = (one.get(path), two.get(path));
        if units != then {
            let answers = finished_as_recorded(&session.walks.records, path);
            found.push(format!(
                "{}: {}, in a full build {}: other LLVM input; {}",
                path.display(),
                count(units),
                count(then),
                answers.unwrap_or_else(|| "no record".to_owned())
            ));
        }
    }
    if !found.is_empty() {
        anyhow::bail!(
            "dev session: {} modules have other LLVM units than in a full build:\n  {}",
            found.len(),
            found.join("\n  ")
        );
    }
    let units: usize = one.values().map(Vec::len).sum();
    eprintln!(
        "dev session verified: {units} LLVM units of {} modules",
        one.len()
    );
    Ok(())
}

/// The records of the session's builds so far.
#[derive(Default)]
pub(super) struct KeptWalks {
    /// The units of the last build, with `PERRY_DEV_VERIFY`.
    units: UnitNames,
    records: HashMap<StageKey, ModuleRecord>,
    texts: KeptTexts,
    passes: Arc<KeptPasses>,
    summary: Option<String>,
    /// The program is too large to be kept, or is built once: no build records
    /// it any more.
    given_up: bool,
}

impl KeptWalks {
    /// A build starts: nothing the process remembers of an earlier one counts
    /// except the records.
    pub(super) fn begin_build(&mut self) {
        perry_parser::reads::begin_build();
        perry_hir::lowering_notes::begin_build();
        self.summary = None;
        self.units = UnitNames::default();
    }

    /// Does the next build start from the records of the last one?
    pub(super) fn has_records(&self) -> bool {
        !self.records.is_empty()
    }

    /// No later build takes anything over.
    fn give_up(&mut self) {
        self.records = HashMap::new();
        self.texts = KeptTexts::default();
        self.passes = Arc::default();
        self.given_up = true;
    }

    /// Collect the program into `ctx`, and with `PERRY_DEV_VERIFY` a second
    /// time in full into the context `anew` makes, to compare the two.
    pub(super) fn collect<R>(
        &mut self,
        ctx: &mut CompilationContext,
        mut collect: impl FnMut(&mut CompilationContext) -> Result<R>,
        anew: impl FnOnce() -> Result<CompilationContext>,
    ) -> Result<R> {
        ctx.unit_names = verify_requested().then(|| Arc::clone(&self.units));
        if self.given_up {
            return collect(ctx);
        }
        let earlier = std::mem::take(&mut self.records);
        let mut records = WalkRecords::after(earlier);
        records.texts = std::mem::take(&mut self.texts);
        ctx.walk_records = Some(Box::new(records));
        ctx.pass_results = Some(Arc::clone(&self.passes));
        let collected = collect(ctx);
        let Some(mut records) = ctx.walk_records.take() else {
            ctx.pass_results = None;
            self.give_up();
            return collected;
        };
        self.summary = Some(records.summary());
        ctx.walked = records.walked().filter(|_| collected.is_ok());
        let checked = match verify_requested() {
            true => records.texts.verified().and_then(|()| {
                Self::compare(&records, collected.as_ref().err(), &mut collect, anew)
            }),
            false => Ok(()),
        };
        let texts = std::mem::take(&mut records.texts);
        self.records = records.for_next(collected.is_ok());
        self.texts = texts.for_next(collected.is_ok());
        checked?;
        collected
    }

    /// Fail when a collection from nothing differs from `records`: also after
    /// the first build, whose records the next one takes over, and after one
    /// that failed, for the stages it reached. That collection has no
    /// [`KeptPasses`]: a kept result which is another one now already failed
    /// the session's build (`PassResults::result`), and is not shared.
    fn compare<R>(
        records: &WalkRecords,
        failed: Option<&anyhow::Error>,
        collect: &mut impl FnMut(&mut CompilationContext) -> Result<R>,
        anew: impl FnOnce() -> Result<CompilationContext>,
    ) -> Result<()> {
        perry_parser::reads::begin_build();
        perry_hir::lowering_notes::begin_build();
        let mut ctx = anew()?;
        ctx.walk_records = Some(Box::new(WalkRecords::reference()));
        let full = collect(&mut ctx);
        match (full, failed) {
            (Ok(_), Some(error)) => anyhow::bail!(
                "dev session: a full collection succeeds and the session's fails ({error:#})"
            ),
            (Err(error), None) => anyhow::bail!(
                "dev session: a full collection fails ({error:#}) and the session's does not"
            ),
            _ => {}
        }
        let Some(full) = ctx.walk_records.take() else {
            return Ok(());
        };
        let found = differences(records, &full);
        if !found.is_empty() {
            anyhow::bail!(
                "dev session: {} stages differ from a full collection:\n  {}",
                found.len(),
                found.join("\n  ")
            );
        }
        eprintln!("dev session verified: {}", records.summary());
        Ok(())
    }
}

/// `PERRY_DEV_VERIFY=1`: compare every build with one that starts anew.
pub fn verify_requested() -> bool {
    std::env::var("PERRY_DEV_VERIFY").is_ok_and(|value| value.trim() == "1")
}

/// `PERRY_DEV_SESSION=0`: collect every module in every rebuild.
pub(super) fn is_on() -> bool {
    std::env::var("PERRY_DEV_SESSION").map_or(true, |value| value.trim() != "0")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_collection_to_compare_with_takes_no_pass_results_over() {
        let mut asked = 0;
        let compared = KeptWalks::compare(
            &WalkRecords::default(),
            None,
            &mut |ctx: &mut CompilationContext| {
                asked += 1;
                assert!(ctx.pass_results.is_none());
                Ok(())
            },
            || Ok(CompilationContext::new(PathBuf::from("/nowhere"))),
        );
        compared.unwrap();
        assert_eq!(asked, 1);
    }

    #[test]
    fn a_failed_build_keeps_the_pass_results_and_a_given_up_one_does_not() {
        let mut walks = KeptWalks::default();
        let before = Arc::clone(&walks.passes);
        let anew = || anyhow::bail!("not compared here");
        let mut ctx = CompilationContext::new(PathBuf::from("/nowhere"));
        let failed: Result<()> = walks.collect(&mut ctx, |_| anyhow::bail!("syntax"), anew);
        assert!(failed.is_err());
        assert!(Arc::ptr_eq(&walks.passes, &before));

        let given_up = walks.collect(
            &mut ctx,
            |ctx| {
                ctx.walk_records = None;
                Ok(())
            },
            anew,
        );
        given_up.unwrap();
        assert!(ctx.pass_results.is_none());
        assert!(walks.given_up && !Arc::ptr_eq(&walks.passes, &before));
    }
}
