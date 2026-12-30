//! The worker threads of a compile, and passes over its modules on them.
//!
//! A pass here reads and writes its own module, and beside it only reads what
//! nothing changes while the pass runs. It hands out no number the modules
//! share and prints nothing. So the module it runs on first makes no
//! difference, and what it returns comes back in path order, as a loop over the
//! modules gives it. A pass that cannot promise this stays a plain loop.

use std::path::Path;
use std::sync::{Arc, OnceLock};

use perry_hir::{Module, ModuleMap};
use rayon::prelude::*;

use super::module_schedule::JoinedPool;

/// The worker threads of one compile: started for the first pass that asks,
/// and used again for the module jobs of codegen.
#[derive(Clone, Default)]
pub(crate) struct ModulePool(Arc<OnceLock<Option<Arc<JoinedPool>>>>);

impl ModulePool {
    /// One worker per CPU slot, not more than the program has modules. `None`
    /// with one worker, or when the threads do not start: the caller then runs
    /// the passes itself.
    fn workers(&self, modules: usize) -> Option<&Arc<JoinedPool>> {
        let start = || {
            let (budget, _) = perry_codegen::workers::CodegenBudget::for_this_machine(0, None);
            let jobs =
                super::run_pipeline::configured_module_codegen_threads(modules, budget.cpus());
            (jobs > 1).then(|| start_workers(jobs).ok()).flatten()
        };
        self.0.get_or_init(start).as_ref()
    }

    /// A pool of exactly `threads` workers for the module jobs: the one the
    /// passes ran on when it has that many.
    pub(super) fn of_width(
        &self,
        threads: usize,
    ) -> Result<Arc<JoinedPool>, rayon::ThreadPoolBuildError> {
        match self.workers(threads) {
            Some(pool) if pool.current_num_threads() == threads => Ok(pool.clone()),
            _ => start_workers(threads),
        }
    }

    /// What `pass` finds in each module, in path order.
    pub(super) fn read<T: Send>(
        &self,
        modules: &ModuleMap,
        pass: impl Fn(&Path, &Module) -> T + Sync,
    ) -> Vec<T> {
        let Some(pool) = self.workers(modules.len()) else {
            return (modules.iter())
                .map(|(path, module)| pass(path, module))
                .collect();
        };
        let modules: Vec<_> = modules.shared().iter().collect();
        pool.install(|| {
            (modules.into_par_iter().with_max_len(1))
                .map(|(path, module)| pass(path, module))
                .collect()
        })
    }

    /// Runs `pass` on each module to change it. What it returns comes back in
    /// path order.
    pub(super) fn edit<T: Send>(
        &self,
        modules: &mut ModuleMap,
        pass: impl Fn(&Path, &mut Module) -> T + Sync,
    ) -> Vec<T> {
        let Some(pool) = self.workers(modules.len()) else {
            return (modules.iter_mut())
                .map(|(path, module)| pass(path, module))
                .collect();
        };
        let modules: Vec<_> = modules.shared_mut().iter_mut().collect();
        pool.install(|| {
            (modules.into_par_iter().with_max_len(1))
                .map(|(path, module)| pass(path, Arc::make_mut(module)))
                .collect()
        })
    }
}

fn start_workers(threads: usize) -> Result<Arc<JoinedPool>, rayon::ThreadPoolBuildError> {
    // Large bundled modules can contain deeply nested generated bodies, which
    // overflow rayon's default stack. The passes recurse as deep as they would
    // on the main compiler thread, so a worker has its stack size, and never
    // less than the LLVM codegen workers have.
    let stack_bytes = crate::compiler_stack_bytes().max(64 * 1024 * 1024);
    JoinedPool::new(threads, stack_bytes).map(Arc::new)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_threads(threads: usize) -> ModulePool {
        let workers = (threads > 1).then(|| start_workers(threads).unwrap());
        ModulePool(Arc::new(OnceLock::from(workers)))
    }

    fn program() -> ModuleMap {
        let module = |i: usize| (format!("/{i:02}.ts").into(), Module::new(i.to_string()));
        (0..40).map(module).collect()
    }

    /// Later modules are done before earlier ones.
    fn wait_longest_first(module: &Module) -> usize {
        let place: usize = module.name.parse().unwrap();
        std::thread::sleep(std::time::Duration::from_micros(40 * (40 - place as u64)));
        place
    }

    #[test]
    fn results_come_back_in_path_order_on_any_number_of_threads() {
        for threads in [1, 2, 8] {
            let pool = with_threads(threads);
            let mut modules = program();
            let kept = modules.clone();
            let read = pool.read(&modules, |_, module| wait_longest_first(module));
            assert_eq!(read, (0..40).collect::<Vec<_>>());
            let edited = pool.edit(&mut modules, |path, module| {
                let place = wait_longest_first(module);
                module.name = format!("{}!", path.display());
                place
            });
            assert_eq!(edited, read);
            for (path, module) in &modules {
                assert_eq!(module.name, format!("{}!", path.display()));
            }
            // A module that something else shares is copied before it changes.
            assert_eq!(kept.values().next().unwrap().name, "0");
        }
    }

    #[test]
    fn the_first_error_in_path_order_is_the_one_reported() {
        for threads in [1, 2, 8] {
            let failed: Result<(), String> = with_threads(threads)
                .edit(&mut program(), |_, module| {
                    let place = wait_longest_first(module);
                    if place % 10 == 7 {
                        return Err(module.name.clone());
                    }
                    Ok(())
                })
                .into_iter()
                .collect();
            assert_eq!(failed, Err("7".to_string()));
        }
    }

    #[test]
    fn module_jobs_get_as_many_workers_as_they_ask_for() {
        let pool = with_threads(3);
        let same = pool.of_width(3).unwrap();
        assert!(Arc::ptr_eq(&same, pool.workers(3).unwrap()));
        assert_eq!(pool.of_width(2).unwrap().current_num_threads(), 2);
        assert_eq!(
            with_threads(1).of_width(1).unwrap().current_num_threads(),
            1
        );
    }
}
