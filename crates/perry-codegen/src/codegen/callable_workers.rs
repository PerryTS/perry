//! Parallel lowering keeps module authorities on the calling thread, which
//! lowers from the front of the list exactly as the serial loop does. Helpers
//! take groups from the back, each into an empty module and literal pool of
//! its own, for as long as items are left and the budget grants a CPU slot.
//! Their owned output is merged in the order of the serial loop, irrespective
//! of who lowered what and when it was done.
use super::{helpers, static_constfn, static_shape_ids};
use crate::{module::LlModule, strings::StringPool};
use anyhow::Result;

struct State {
    #[cfg(test)]
    census: Option<perry_hir::ProtoCensus>,
    target: helpers::CallableTargetState,
    /// The module's own log: its workers' questions are the module's.
    reads: Option<crate::read_log::ReadLog>,
    ordinals: crate::layout_ordinals::CallableState,
    constfn: static_constfn::CallableState,
    shapes: static_shape_ids::CallableState,
    layouts: crate::layout_desc::CallableState,
    creates: crate::layout_desc::create_families::CallableState,
    globals: std::collections::HashSet<u32>,
    executable: bool,
    // Read while a body is lowered; a worker that lacks either lowers that
    // body differently from the serial loop (dead-body traps, constructor
    // layout stores), and whether a module lowers in parallel depends on the
    // budget at that moment.
    bodies: crate::verify_facts::CallableState,
    plans: crate::layout_desc::function_families::CallableState,
}
impl State {
    fn capture() -> Self {
        Self {
            #[cfg(test)]
            census: crate::proto_constants::callable_test_census(),
            target: helpers::callable_target_state(),
            reads: crate::read_log::current(),
            ordinals: crate::layout_ordinals::callable_state(),
            constfn: static_constfn::callable_state(),
            shapes: static_shape_ids::callable_state(),
            layouts: crate::layout_desc::callable_state(),
            creates: crate::layout_desc::create_families::callable_state(),
            globals: crate::stmt::region_loop::callable_const_globals(),
            executable: crate::expr::agent_ptr::output_is_executable(),
            bodies: crate::verify_facts::callable_state(),
            plans: crate::layout_desc::function_families::callable_state(),
        }
    }
    fn install(&self) {
        #[cfg(test)]
        crate::proto_constants::install_callable_test_census(self.census.clone());
        self.target.install();
        // The worker thread ends with the module's work: nothing to restore.
        std::mem::forget(crate::read_log::enter(self.reads.clone()));
        self.ordinals.install();
        self.constfn.install();
        self.shapes.install();
        self.layouts.install();
        self.creates.install();
        crate::stmt::region_loop::install_callable_const_globals(self.globals.clone());
        crate::expr::agent_ptr::set_output_is_executable(self.executable);
        self.bodies.install();
        self.plans.install();
        crate::ext_registry::begin_module_capture();
    }
}
struct Effects {
    shapes: static_shape_ids::CallableEffects,
    layouts: crate::layout_desc::CallableEffects,
    creates: std::collections::BTreeMap<String, crate::layout_desc::create_families::Site>,
    ffi: Vec<&'static str>,
    requests: crate::layout_ordinals::CallableRequests,
    unknown_ui: Vec<(String, usize)>,
}
impl Effects {
    fn take() -> Self {
        Self {
            shapes: static_shape_ids::take_callable_effects(),
            layouts: crate::layout_desc::take_callable_effects(),
            creates: crate::layout_desc::create_families::take_callable_effects(),
            ffi: crate::ext_registry::take_module_capture(),
            requests: crate::layout_ordinals::take_callable_requests(),
            unknown_ui: crate::unknown_ui_calls::take_callable(),
        }
    }
    fn merge(self) {
        self.shapes.merge();
        crate::layout_ordinals::merge_callable_requests(self.requests);
        self.layouts.merge();
        crate::layout_desc::create_families::merge_callable_effects(self.creates);
        crate::ext_registry::merge_callable_capture(self.ffi);
        crate::unknown_ui_calls::merge_callable(self.unknown_ui);
    }
}

/// The fewest items a helper takes at once, unless fewer are left.
const SMALLEST_GROUP: usize = 8;

/// The items nobody has taken yet: `front..back`. The calling thread takes
/// from the front, helpers from the back, so everything the calling thread
/// lowers comes before everything a helper lowers.
struct Unclaimed(std::sync::Mutex<std::ops::Range<usize>>);
impl Unclaimed {
    fn range(&self) -> std::sync::MutexGuard<'_, std::ops::Range<usize>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn any(&self) -> bool {
        !self.range().is_empty()
    }
    fn first(&self) -> Option<usize> {
        self.range().next()
    }
    /// A share of what is left, so groups shrink towards the end and the
    /// calling thread never waits long for the last one.
    fn last_group(&self, threads: usize) -> Option<std::ops::Range<usize>> {
        let mut left = self.range();
        let len = (left.len() / threads).max(SMALLEST_GROUP).min(left.len());
        let group = left.end - len..left.end;
        left.end = group.start;
        (len > 0).then_some(group)
    }
    fn close(&self) {
        let mut left = self.range();
        left.end = left.start;
    }
}

/// What a helper made of one group: the group's output, or its first error
/// with the unknown perry/ui calls recorded up to it.
type Lowered = std::result::Result<
    (crate::module::CallableModuleOutput, StringPool, Effects),
    (anyhow::Error, Vec<(String, usize)>),
>;

/// The helpers of one [`lower`] call.
struct Helpers<'a, T, F> {
    items: &'a [T],
    lower: &'a F,
    unclaimed: &'a Unclaimed,
    /// The threads that may lower at once, the calling thread included.
    threads: usize,
    budget: Option<&'a crate::workers::CodegenBudget>,
    input: &'a crate::module::CallableModuleInput,
    pool: &'a crate::strings::CallableStringConfig,
    state: &'a State,
    done: &'a std::sync::Mutex<Vec<(usize, Lowered)>>,
}
impl<T, F> Clone for Helpers<'_, T, F> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T, F> Copy for Helpers<'_, T, F> {}

impl<'a, T, F> Helpers<'a, T, F>
where
    T: Sync,
    F: Fn(&mut LlModule, &mut StringPool, &T) -> Result<()> + Sync,
{
    /// Start helper `index`. One helper at a time waits for a grant: when it
    /// gets one it starts the next, so a module that finds no free CPU slot
    /// pays for one idle thread.
    fn spawn<'scope>(
        self,
        scope: &'scope std::thread::Scope<'scope, 'a>,
        index: usize,
    ) -> std::io::Result<()> {
        if index >= self.threads {
            return Ok(());
        }
        std::thread::Builder::new()
            .name(format!("perry-lower-{index}"))
            .stack_size(64 * 1024 * 1024)
            .spawn_scoped(scope, move || {
                let _grant = match self.budget {
                    Some(budget) => {
                        match budget.acquire_while(HELPER_MEMORY, || self.unclaimed.any()) {
                            Some(grant) => Some(grant),
                            None => return,
                        }
                    }
                    None => None,
                };
                // Without another thread the work is done by those there are.
                let _ = self.spawn(scope, index + 1);
                self.run();
            })
            .map(drop)
    }

    fn run(self) {
        self.state.install();
        // What the module had noted before this call is the module's already.
        drop(Effects::take());
        while let Some(group) = self.unclaimed.last_group(self.threads) {
            let start = group.start;
            crate::ext_registry::begin_module_capture();
            let mut module = self.input.module();
            let mut strings = self.pool.pool();
            let failed = self.items[group]
                .iter()
                .find_map(|item| (self.lower)(&mut module, &mut strings, item).err());
            let effects = Effects::take();
            let lowered = match failed {
                None => Ok((module.into_callable_output(), strings, effects)),
                Some(e) => Err((e, effects.unknown_ui)),
            };
            self.done
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push((start, lowered));
        }
    }
}

/// Scratch memory a helper is charged.
const HELPER_MEMORY: u64 = 512 << 20;

/// Explicit jobs=1 exercises the original serial path. Profiles that choose
/// code by serial site id retain that path, as do attribution diagnostics.
pub(super) fn lower<T: Sync>(
    module: &mut LlModule,
    strings: &mut StringPool,
    items: &[T],
    parallel: bool,
    lower: impl Fn(&mut LlModule, &mut StringPool, &T) -> Result<()> + Sync,
    mut progress: impl FnMut(usize),
) -> Result<()> {
    let budget = crate::workers::current_budget();
    // A budget admits each helper by itself; without one the count is all
    // that bounds them.
    let most = if budget.is_some() { 8 } else { 4 };
    let jobs = std::env::var("PERRY_LOWERING_JOBS")
        .ok()
        .and_then(|s| s.parse::<usize>().ok())
        .filter(|n| *n > 0)
        .unwrap_or_else(|| crate::workers::unit_workers().min(most));
    #[cfg(test)]
    let jobs = TEST_JOBS.with(|s| s.get()).unwrap_or(jobs);
    let diagnostic = crate::opt_report::enabled()
        || crate::typed_feedback_profile::callable_scope_active()
        || std::env::var_os("PERRY_REGION_DIAG").is_some()
        || crate::fallback_diag::enabled()
        || crate::verify_facts::enabled();
    let serial = !parallel || items.len() < 64 || diagnostic;
    let threads = if serial {
        1
    } else {
        jobs.min(items.len() / SMALLEST_GROUP)
    };
    let unclaimed = Unclaimed(std::sync::Mutex::new(0..items.len()));
    // Each item lowers a complete family of builders. Once it is in the
    // owning module, its bodies are released (or spooled) before the next.
    let mut reclaimed = module.function_count();
    let mut lower_front = |module: &mut LlModule, strings: &mut StringPool| -> Result<usize> {
        let mut done = 0;
        while let Some(i) = unclaimed.first() {
            lower(module, strings, &items[i])?;
            module.reclaim_completed_functions_since(&mut reclaimed)?;
            done = i + 1;
            progress(done);
        }
        Ok(done)
    };
    if threads == 1 {
        return lower_front(module, strings).map(drop);
    }
    let input = module.callable_input();
    let pool = strings.callable_config();
    let state = State::capture();
    let finished = std::sync::Mutex::new(Vec::new());
    let helpers = Helpers {
        items,
        lower: &lower,
        unclaimed: &unclaimed,
        threads,
        budget: budget.as_deref(),
        input: &input,
        pool: &pool,
        state: &state,
        done: &finished,
    };
    let front = std::thread::scope(|scope| {
        helpers.spawn(scope, 1)?;
        #[cfg(test)]
        wait_for_test_helpers(&unclaimed);
        let front = lower_front(module, strings);
        // After an error nothing behind it counts, as in the serial loop.
        unclaimed.close();
        if let Some(budget) = &budget {
            budget.recheck_waiting();
        }
        front
    });
    let mut done = front?;
    // The first error in the order of the items is the module's error, so
    // which one is reported does not depend on who lowered what.
    let mut groups = finished.into_inner().unwrap_or_else(|e| e.into_inner());
    groups.sort_unstable_by_key(|(start, _)| *start);
    let ends: Vec<usize> = groups
        .iter()
        .skip(1)
        .map(|(start, _)| *start)
        .chain([items.len()])
        .collect();
    for ((start, lowered), end) in groups.into_iter().zip(ends) {
        debug_assert_eq!(start, done, "every item is lowered once");
        match lowered {
            Ok((output, pool, mut effects)) => {
                let symbols = strings.merge_callable(pool);
                let names = module.merge_callable(output, &input, symbols);
                effects.requests.relocate(&names);
                module.reclaim_completed_functions_since(&mut reclaimed)?;
                effects.merge();
            }
            Err((e, unknown)) => {
                crate::unknown_ui_calls::merge_callable(unknown);
                return Err(e);
            }
        }
        done = end;
        progress(done);
    }
    Ok(())
}

#[cfg(test)]
thread_local! { static TEST_JOBS: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) }; }
#[cfg(test)]
fn with_jobs<R>(jobs: usize, f: impl FnOnce() -> R) -> R {
    struct Restore(Option<usize>);
    impl Drop for Restore {
        fn drop(&mut self) {
            TEST_JOBS.with(|s| s.set(self.0));
        }
    }
    let _restore = Restore(TEST_JOBS.with(|s| s.replace(Some(jobs))));
    f()
}
// How many items the calling thread leaves to the helpers in a test: with
// [`TEST_JOBS`] set it starts only when the helpers have taken those, so the
// parallel path is exercised whatever the timing.
#[cfg(test)]
thread_local! { static TEST_HELPED: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) }; }
#[cfg(test)]
fn with_helped<R>(items: usize, f: impl FnOnce() -> R) -> R {
    struct Restore(Option<usize>);
    impl Drop for Restore {
        fn drop(&mut self) {
            TEST_HELPED.with(|s| s.set(self.0));
        }
    }
    let _restore = Restore(TEST_HELPED.with(|s| s.replace(Some(items))));
    f()
}
#[cfg(test)]
fn wait_for_test_helpers(unclaimed: &Unclaimed) {
    if TEST_JOBS.with(|s| s.get()).is_none() {
        return;
    }
    let all = unclaimed.range().end;
    let helped = TEST_HELPED
        .with(|s| s.get())
        .unwrap_or(all - all / 4)
        .min(all);
    while unclaimed.range().end > all - helped {
        std::thread::yield_now();
    }
}
#[cfg(test)]
mod tests;
