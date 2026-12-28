//! How module codegen jobs are ordered, sized and reported.

use super::super::host_memory;
use super::*;

/// How module codegen jobs are ordered, sized and reported.
pub(super) struct Schedule {
    pub(super) total_codegen_modules: usize,
    pub(super) codegen_modules_started: AtomicUsize,
    pub(super) codegen_modules_completed: AtomicUsize,
    pub(super) codegen_started: Instant,
    pub(super) codegen_progress_enabled: bool,
    pub(super) codegen_budget: std::sync::Arc<perry_codegen::workers::CodegenBudget>,
    pub(super) codegen_modules: Vec<PathBuf>,
    pub(super) module_memory_estimates: Vec<u64>,
    pub(super) module_start_order: Vec<usize>,
    pub(super) module_jobs: usize,
}

pub(super) fn plan(ctx: &CompilationContext, format: OutputFormat) -> Schedule {
    let total_codegen_modules = ctx.native_modules.len();
    let codegen_modules_started = AtomicUsize::new(0);
    let codegen_modules_completed = AtomicUsize::new(0);
    let codegen_started = Instant::now();
    let codegen_progress_enabled = matches!(format, OutputFormat::Text)
        && std::env::var("PERRY_CODEGEN_PROGRESS").as_deref() != Ok("0");
    // One budget of CPU slots and memory for every module job and LLVM unit
    // worker of this compile (`perry_codegen::workers`, `module_schedule`).
    // What the steps before freed must not count as held.
    host_memory::return_freed();
    let (codegen_budget, budget_probe) = perry_codegen::workers::CodegenBudget::for_this_machine(
        host_memory::resident().unwrap_or(0),
        host_memory::available(),
    );
    let codegen_budget = std::sync::Arc::new(codegen_budget);
    let codegen_modules: Vec<PathBuf> = ctx.native_modules.keys().cloned().collect();
    let module_memory_estimates: Vec<u64> = codegen_modules
        .iter()
        .map(|path| module_codegen_memory_estimate(path, &ctx.native_modules[path]))
        .collect();
    let module_start_order = super::super::module_schedule::start_order(&module_memory_estimates);
    let module_jobs = configured_module_codegen_threads(
        total_codegen_modules,
        codegen_budget.admissible_jobs(module_memory_estimates.iter().copied().min().unwrap_or(0)),
    );
    if matches!(format, OutputFormat::Text) && total_codegen_modules > 1 {
        let gib = |bytes: u64| bytes as f64 / (1u64 << 30) as f64;
        let probed =
            |bytes: Option<u64>| bytes.map_or("n/a".to_string(), |b| format!("{:.1} GiB", gib(b)));
        eprintln!(
            "[perry] codegen: budget: {} CPU slots ({}), {:.1} GiB memory \
             (MemAvailable {}, cgroup headroom {}, held {}{}); up to {module_jobs} module jobs, \
             largest first (override with PERRY_MODULE_JOBS / PERRY_CODEGEN_UNIT_JOBS / \
             PERRY_CODEGEN_CPU_SLOTS / PERRY_CODEGEN_MEMORY_MB)",
            codegen_budget.cpus(),
            match (budget_probe.cpu_slots_override, budget_probe.physical_cores) {
                (Some(_), _) => format!(
                    "PERRY_CODEGEN_CPU_SLOTS set; {} hardware threads available",
                    budget_probe.threads
                ),
                (None, Some(_)) => format!(
                    "physical cores; {} hardware threads available",
                    budget_probe.threads
                ),
                (None, None) => "hardware threads; core topology unreadable".to_string(),
            },
            gib(codegen_budget.memory()),
            probed(budget_probe.mem_available),
            probed(budget_probe.cgroup_headroom),
            probed(Some(budget_probe.held)),
            if budget_probe.memory_override.is_some() {
                ", PERRY_CODEGEN_MEMORY_MB set"
            } else {
                ""
            },
        );
        if let Some(&largest) = module_start_order.first() {
            eprintln!(
                "[perry] codegen: largest module estimate {:.2} GiB ({}); total {:.1} GiB over {} modules",
                gib(module_memory_estimates[largest]),
                ctx.native_modules[&codegen_modules[largest]].name,
                gib(module_memory_estimates.iter().sum()),
                total_codegen_modules
            );
        }
    }
    if let Some(&largest) = module_start_order
        .first()
        .filter(|_| matches!(format, OutputFormat::Text))
    {
        let name = &ctx.native_modules[&codegen_modules[largest]].name;
        let held = budget_probe.held;
        let needed = module_memory_estimates[largest];
        if let Some(warning) = short_of_memory(name, held, needed, codegen_budget.memory()) {
            eprintln!("{warning}");
        }
    }
    Schedule {
        total_codegen_modules,
        codegen_modules_started,
        codegen_modules_completed,
        codegen_started,
        codegen_progress_enabled,
        codegen_budget,
        codegen_modules,
        module_memory_estimates,
        module_start_order,
        module_jobs,
    }
}

/// What the user is told before the system can end the compiler, which it does
/// without a message: the largest module's estimate does not fit.
fn short_of_memory(module: &str, held: u64, needed: u64, budget: u64) -> Option<String> {
    let gb = |bytes: u64| bytes as f64 / (1u64 << 30) as f64;
    (needed > budget).then(|| {
        format!(
            "warning: generating the code of {module} takes up to {:.1} GB of memory and perry has {:.1} GB.\n  \
             The build goes on with one part at a time. If the system ends it (\"Killed\"), close other \
             programs, add swap, or build on a computer with more memory.",
            gb(held + needed),
            gb(held + budget)
        )
    })
}

/// Callables codegen emits for `module`: functions plus every class member
/// body.
pub(super) fn module_codegen_callable_count(module: &perry_hir::Module) -> usize {
    let class_callables: usize = module
        .classes
        .iter()
        .map(|class| {
            usize::from(class.constructor.is_some())
                + class.methods.len()
                + class.static_methods.len()
                + class.computed_members.len()
                + class.getters.len()
                + class.setters.len()
        })
        .sum();
    module.functions.len() + class_callables
}

/// Peak memory a module's codegen job is charged before it starts (see
/// `perry_codegen::workers::module_memory_estimate`).
fn module_codegen_memory_estimate(path: &Path, module: &perry_hir::Module) -> u64 {
    let source_bytes = fs::metadata(path)
        .map(|metadata| metadata.len())
        .unwrap_or(0);
    perry_codegen::workers::module_memory_estimate(
        source_bytes,
        module_codegen_callable_count(module),
    )
}

#[cfg(test)]
mod tests {
    use super::short_of_memory;

    #[test]
    fn a_module_that_does_not_fit_is_announced() {
        const G: u64 = 1 << 30;
        assert_eq!(short_of_memory("a.js", G, 2 * G, 2 * G), None);
        let text = short_of_memory("a.js", G, 2 * G, G).unwrap();
        for want in ["code of a.js", "up to 3.0 GB", "perry has 2.0 GB", "Killed"] {
            assert!(text.contains(want), "{want:?} missing in\n{text}");
        }
    }
}
