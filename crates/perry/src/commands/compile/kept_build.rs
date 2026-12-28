//! The rest of a build, kept as one result.
//!
//! After the walks a build looks through the whole program again, only to
//! find that every object and the executable are the ones that exist when
//! nothing in the program changed. A `perry dev` session keeps that work as
//! one more result. Its input is the program the walks came to
//! ([`Walked`]): it is the same one after a comment at the end of a module.
//! Its questions are what the build cache records of a finished build
//! ([`RestOfBuild`]) and which archives the search finds. Its result is the
//! executable on disk, which has to be there as the build left it.
//!
//! A build that fails keeps nothing and leaves the kept result as it was: the
//! result says itself which program it is of. `PERRY_DEV_VERIFY` does the work
//! in any case and compares.

use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};

use anyhow::Result;

use super::build_cache::{BuildCacheProbe, RestOfBuild};
use super::collect_modules::record::Walked;
use super::dev_session::verify_requested;
use super::library_search::{find_runtime_library, find_stdlib_library};

#[derive(Default)]
pub(crate) struct KeptBuild {
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    kept: Option<Kept>,
    /// The build that runs, until it is finished.
    running: Option<Running>,
}

struct Kept {
    walked: Walked,
    archives: Archives,
    rest: RestOfBuild,
    /// The lines the rest told the user.
    told: Vec<String>,
}

struct Running {
    walked: Walked,
    archives: Archives,
    /// The kept result would have been taken over, and is compared instead:
    /// was the executable on disk its own?
    compared: Option<bool>,
}

/// Where the search finds the runtime's archives before the rest of the build.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Archives {
    runtime: Option<PathBuf>,
    stdlib: Option<PathBuf>,
}

impl Archives {
    fn found(target: Option<&str>) -> Self {
        Self {
            runtime: find_runtime_library(target).ok(),
            stdlib: find_stdlib_library(target),
        }
    }
}

impl KeptBuild {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The walks are done and came to `walked`. True when the build is done
    /// with them: the executable on disk is this program's.
    pub(super) fn ends_here(
        &self,
        walked: Option<&Walked>,
        probe: &BuildCacheProbe,
        target: Option<&str>,
    ) -> bool {
        // What the collection told is not the rest's to tell.
        perry_parser::reads::take_told();
        let mut state = self.state();
        state.running = None;
        let Some(walked) = walked else {
            return false;
        };
        let archives = Archives::found(target);
        let same = state.kept.as_ref().filter(|kept| {
            kept.walked == *walked && kept.archives == archives && probe.stands(&kept.rest)
        });
        if let Some(kept) = same.filter(|_| !verify_requested()) {
            for line in &kept.told {
                perry_parser::say!("{line}");
            }
            probe.write_with_sources_of_now(&kept.rest);
            return true;
        }
        let compared = same.map(|kept| probe.has_executable_of(&kept.rest));
        state.running = Some(Running {
            walked: walked.clone(),
            archives,
            compared,
        });
        false
    }

    /// The build succeeded; `rest` is what it rests on, or why that is not
    /// known. Fails when a kept result that would have been taken over is
    /// another one.
    pub(super) fn finish(&self, rest: Result<RestOfBuild, String>) -> Result<()> {
        let told = perry_parser::reads::take_told();
        let mut state = self.state();
        let kept = state.kept.take();
        let Some(running) = state.running.take() else {
            return Ok(());
        };
        if let Some((kept, had_executable)) = kept.zip(running.compared) {
            anyhow::ensure!(
                had_executable,
                "dev session: the kept build would end after the walks, and another executable is on disk"
            );
            match &rest {
                Err(reason) => anyhow::bail!(
                    "dev session: the kept build would end after the walks, a full one is not to be kept: {reason}"
                ),
                Ok(rest) => {
                    if let Some(part) = kept.rest.first_difference(rest) {
                        anyhow::bail!(
                            "dev session: the kept build is not what a full build finds: {part}"
                        );
                    }
                }
            }
            anyhow::ensure!(
                kept.told == told,
                "dev session: the kept build told {:?}, a full one tells {told:?}",
                kept.told
            );
            eprintln!("dev session verified: the kept build");
        }
        state.kept = rest.ok().map(|rest| Kept {
            walked: running.walked,
            archives: running.archives,
            rest,
            told,
        });
        Ok(())
    }
}
