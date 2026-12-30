//! The facts phase's work budget in a debug build, and its memory.
//!
//! A debug build must finish fast. The whole-program analysis pays for itself
//! on most programs (less code to emit), but its cost has no bound: on a very
//! large program it can take longer than the rest of the compile. So a debug
//! build gives it [`DEBUG_WORK_BUDGET`] units, and `perry dev`
//! [`DEV_WORK_BUDGET`]; past them the program is compiled with no facts, like
//! any program whose analysis was stopped.
//!
//! The next build of a program that ran out would spend the same work to
//! learn the same thing. The outcome is therefore kept in the cache directory
//! under a key of the program's shape ([`shape_key`]): an edit inside a
//! function body keeps it, another module, import, export, class member or
//! function forgets it. No facts is always correct, so a kept outcome can
//! cost speed of the program, never correctness.

use super::compile_env::{COMPILE_ENV_VARS, compile_env_value};
use super::types::CompileArgs;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// The budget, in work units (`program_facts::work_budget`). Flat, not scaled
/// by program size: work per line differs tenfold between programs. Measured:
/// the full three.js WebGPU build needs 59 M units and gains five times what
/// they cost; small programs need under 3 M.
pub(crate) const DEBUG_WORK_BUDGET: u64 = 80_000_000;

/// The budget of `perry dev`. Every edit pays for the analysis again, so what
/// counts is the time from a save to the restart, not the program's speed.
const DEV_WORK_BUDGET: u64 = 8_000_000;

const VARIABLE: &str = "PERRY_FACTS_MAX_WORK";

/// Whether this process's `PERRY_FACTS_MAX_WORK` is the debug build's own
/// budget, put there by [`apply`] and not by the user.
static ACTIVE: AtomicBool = AtomicBool::new(false);
/// This process is `perry dev`.
static DEV: AtomicBool = AtomicBool::new(false);
/// `--no-cache`: the memory is neither read nor written.
static NO_CACHE: AtomicBool = AtomicBool::new(false);

/// `--no-cache` or `PERRY_NO_CACHE=1`.
pub(super) fn no_cache() -> bool {
    NO_CACHE.load(Ordering::Relaxed) || std::env::var("PERRY_NO_CACHE").is_ok_and(|v| v == "1")
}

/// Every build of this process is one of `perry dev`.
pub(crate) fn use_dev_budget() {
    DEV.store(true, Ordering::Relaxed);
}

/// Give a debug build its budget, through the variable that both cache keys
/// already hold: an object or binary built under the budget is never taken
/// for one built without it. Runs after `program_facts::configure` (which
/// resolves the explicit settings) and before the workers start.
pub(super) fn apply(args: &CompileArgs, debug: bool) {
    NO_CACHE.store(args.no_cache, Ordering::Relaxed);
    let set = |name: &str| std::env::var(name).is_ok_and(|v| !v.trim().is_empty());
    // `perry dev` compiles again in this process: its own value is not the
    // user's.
    let explicit = args.speed.facts.is_some()
        || args.speed.facts_budget.is_some()
        || set("PERRY_FACTS_MODE")
        || (set(VARIABLE) && !active());
    if let Some(units) = budget_for(debug, DEV.load(Ordering::Relaxed), explicit) {
        unsafe { std::env::set_var(VARIABLE, units.to_string()) };
        ACTIVE.store(true, Ordering::Relaxed);
    }
}

/// An explicit setting wins; a normal build gets no budget here.
fn budget_for(debug: bool, dev: bool, explicit: bool) -> Option<u64> {
    let units = if dev {
        DEV_WORK_BUDGET
    } else {
        DEBUG_WORK_BUDGET
    };
    (debug && !explicit).then_some(units)
}

/// Whether the facts phase runs under the debug build's own budget.
pub(super) fn active() -> bool {
    ACTIVE.load(Ordering::Relaxed)
}

/// The variable [`apply`] added, which a started program must not inherit.
pub(super) fn knob_variable() -> Option<&'static str> {
    active().then_some(VARIABLE)
}

/// The one line of a debug build whose analysis ran out, now or in an
/// earlier build.
pub(super) fn message(remembered: bool, budget: &str) -> String {
    message_for(DEV.load(Ordering::Relaxed), remembered, budget)
}

fn message_for(dev: bool, remembered: bool, budget: &str) -> String {
    // `perry dev` has no flag for the budget.
    let raise = if dev {
        "PERRY_FACTS_MAX_WORK=0"
    } else {
        "--facts-budget unlimited"
    };
    let what = if remembered {
        format!(
            "skipped the whole-program analysis, which passed its budget of {budget} units in an earlier build"
        )
    } else {
        format!("stopped the whole-program analysis at its budget of {budget} units")
    };
    format!(
        "perry: debug build: {what}; compiling without it (the program runs correctly, but slower; {raise} lets it finish)"
    )
}

/// The two parts of the facts phase that can run out. They see different
/// module sets: the activation pass drops modules before the solve.
#[derive(Clone, Copy)]
pub(super) enum Stage {
    Activation,
    Solve,
}

/// Where one program's outcome is kept, and the key it is kept under.
pub(super) struct Memory {
    path: PathBuf,
    key: String,
}

impl Memory {
    /// `None` when there is nothing to remember: another budget than the
    /// debug build's, or [`always_attempts`].
    pub(super) fn open(
        stage: Stage,
        cache_dir: &Path,
        modules: &perry_hir::ModuleMap,
        roots: &[String],
        flags: &str,
    ) -> Option<Self> {
        if !active() || always_attempts() {
            return None;
        }
        Some(Self::new(stage, cache_dir, modules, roots, flags))
    }

    fn new(
        stage: Stage,
        cache_dir: &Path,
        modules: &perry_hir::ModuleMap,
        roots: &[String],
        flags: &str,
    ) -> Self {
        Self {
            path: outcome_path(stage, cache_dir, roots, ""),
            key: shape_key(modules, flags),
        }
    }

    /// Whether an earlier build of this program shape ran out.
    pub(super) fn ran_out(&self) -> bool {
        std::fs::read_to_string(&self.path).is_ok_and(|kept| kept == self.key)
    }

    /// Keep the outcome.
    pub(super) fn remember(&self) {
        keep(&self.path, &self.key);
    }
}

/// Caches off, or an analysis-only or dump run (it wants the attempt).
pub(super) fn always_attempts() -> bool {
    let on = |name: &str| std::env::var(name).is_ok_and(|v| v == "1");
    no_cache() || on("PERRY_FACTS_ONLY") || std::env::var_os("PERRY_FACTS_DUMP").is_some()
}

/// One file per program and stage: a new outcome replaces the old one.
fn outcome_path(stage: Stage, cache_dir: &Path, roots: &[String], limit: &str) -> PathBuf {
    let stage = match stage {
        Stage::Activation => "activation",
        Stage::Solve => "solve",
    };
    let mut program = Sha256::new();
    for root in roots {
        field(&mut program, root);
    }
    let program = perry_codec::hex::encode(program.finalize());
    cache_dir
        .join("facts-budget")
        .join(format!("{limit}{stage}-{}.key", &program[..16]))
}

/// The memory of a program whose analysis was stopped at the memory limit
/// (`facts_memory`), in every build: until the limit is passed again the
/// next build would only fill the memory. Any edit forgets it: the key covers
/// every module's content, the settings and the limit.
pub(super) struct MemoryStop<'a> {
    path: PathBuf,
    modules: &'a perry_hir::ModuleMap,
    flags: String,
}

impl<'a> MemoryStop<'a> {
    /// `None` without a limit and where [`always_attempts`].
    pub(super) fn open(
        stage: Stage,
        cache_dir: &Path,
        modules: &'a perry_hir::ModuleMap,
        roots: &[String],
        flags: &str,
        limit: Option<super::facts_memory::Limit>,
    ) -> Option<Self> {
        let limit = limit.filter(|_| !always_attempts())?;
        Some(Self {
            path: outcome_path(stage, cache_dir, roots, "memory-"),
            modules,
            flags: format!("{flags} {}", limit.bytes),
        })
    }

    fn key(&self) -> String {
        let mut h = Sha256::new();
        field(&mut h, &shape_key(self.modules, &self.flags));
        for m in self.modules.values() {
            h.update(perry_hir::stable_hash::hash_module(m).to_le_bytes());
        }
        perry_codec::hex::encode(h.finalize())
    }

    /// Whether an earlier build of this program was stopped. The key is made
    /// only for a program that has an outcome.
    pub(super) fn ran_out(&self) -> bool {
        std::fs::read_to_string(&self.path).is_ok_and(|kept| kept == self.key())
    }

    pub(super) fn remember(&self) {
        keep(&self.path, &self.key());
    }
}

/// A failed write costs the next build the attempt.
fn keep(path: &Path, key: &str) {
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(path, key);
}

fn field(h: &mut Sha256, value: &str) {
    h.update((value.len() as u64).to_le_bytes());
    h.update(value.as_bytes());
}

/// The program's shape: this compiler, its settings (the budget is one of
/// them), and of each module its path, imports, exports and the counts of its
/// declarations. Not the bodies: the edits of a debug session change those,
/// and the work with them only a little.
fn shape_key(modules: &perry_hir::ModuleMap, flags: &str) -> String {
    let mut h = Sha256::new();
    field(
        &mut h,
        &format!("{:016x}", super::object_cache::perry_build_id()),
    );
    field(&mut h, flags);
    for name in COMPILE_ENV_VARS {
        field(&mut h, &format!("{name}={:?}", compile_env_value(name)));
    }
    for (path, m) in modules.iter() {
        field(&mut h, &path.to_string_lossy());
        for i in &m.imports {
            field(
                &mut h,
                &format!("i {} {} {}", i.source, i.is_dynamic, i.specifiers.len()),
            );
        }
        for e in &m.exports {
            field(&mut h, &format!("e {e:?}"));
        }
        for c in &m.classes {
            field(
                &mut h,
                &format!(
                    "c {} {} {} {} {}",
                    c.fields.len(),
                    c.methods.len(),
                    c.static_methods.len(),
                    c.getters.len(),
                    c.setters.len()
                ),
            );
        }
        for f in &m.functions {
            field(&mut h, &format!("f {}", f.params.len()));
        }
        field(&mut h, &format!("g {}", m.globals.len()));
    }
    perry_codec::hex::encode(h.finalize())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn program(files: &[(&str, &str)]) -> perry_hir::ModuleMap {
        let mut modules = perry_hir::ModuleMap::new();
        for (path, src) in files {
            let ast = perry_parser::parse_typescript(src, path).expect("parse");
            let hir = perry_hir::lower_module(&ast, path, path).expect("lower");
            modules.insert(PathBuf::from(path), hir);
        }
        modules
    }

    const A: &str = "export function f(a: number) { return a + 1; }\nconsole.log(f(1));";

    fn memory(dir: &Path, src: &str, flags: &str) -> Memory {
        let roots = ["main.ts".to_string()];
        Memory::new(
            Stage::Solve,
            dir,
            &program(&[("main.ts", src)]),
            &roots,
            flags,
        )
    }

    #[test]
    fn an_explicit_setting_and_a_normal_build_keep_their_budget() {
        assert_eq!(budget_for(true, false, false), Some(DEBUG_WORK_BUDGET));
        assert_eq!(budget_for(true, true, false), Some(DEV_WORK_BUDGET));
        for dev in [false, true] {
            assert_eq!(budget_for(true, dev, true), None);
            assert_eq!(budget_for(false, dev, false), None);
            assert_eq!(budget_for(false, dev, true), None);
        }
    }

    #[test]
    fn the_budget_keys_both_caches() {
        assert!(COMPILE_ENV_VARS.contains(&VARIABLE));
    }

    #[test]
    fn the_outcome_is_remembered_across_a_body_edit() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!memory(dir.path(), A, "").ran_out());
        memory(dir.path(), A, "").remember();
        assert!(memory(dir.path(), A, "").ran_out());
        assert!(memory(dir.path(), &A.replace("a + 1", "a * 2 - 7"), "").ran_out());
    }

    #[test]
    fn the_outcome_is_forgotten_when_the_inputs_change() {
        let dir = tempfile::tempdir().unwrap();
        memory(dir.path(), A, "").remember();
        for changed in [
            A.replace("(a: number)", "(a: number, b = 2)"),
            format!("{A}\nfunction g() {{ return 2; }}\nconsole.log(g());"),
            format!("{A}\nexport class C {{ x = 1; }}"),
            format!("import {{ readFileSync }} from 'fs';\n{A}\nconsole.log(readFileSync);"),
        ] {
            assert!(!memory(dir.path(), &changed, "").ran_out(), "{changed}");
        }
        assert!(!memory(dir.path(), A, "other target").ran_out());
        let roots = ["main.ts".to_string()];
        let two = program(&[("main.ts", A), ("dep.ts", "export const n = 1;")]);
        assert!(!Memory::new(Stage::Solve, dir.path(), &two, &roots, "").ran_out());
        // The stages do not share an outcome: they see different modules.
        let one = program(&[("main.ts", A)]);
        assert!(!Memory::new(Stage::Activation, dir.path(), &one, &roots, "").ran_out());
    }

    #[test]
    fn a_memory_stop_is_forgotten_after_any_edit_and_under_another_limit() {
        let dir = tempfile::tempdir().unwrap();
        let roots = ["main.ts".to_string()];
        let ran_out = |src: &str, limit: &str, remember: bool| {
            let modules = program(&[("main.ts", src)]);
            let stop = MemoryStop {
                path: outcome_path(Stage::Solve, dir.path(), &roots, "memory-"),
                modules: &modules,
                flags: limit.to_string(),
            };
            if remember {
                stop.remember();
            }
            stop.ran_out()
        };
        assert!(!ran_out(A, "8", false));
        assert!(ran_out(A, "8", true));
        assert!(ran_out(A, "8", false));
        assert!(!ran_out(A, "12", false));
        assert!(!ran_out(&A.replace("a + 1", "a * 2 - 7"), "8", false));
        // It is not the outcome of a debug build's work budget.
        assert!(!memory(dir.path(), A, "8").ran_out());
    }

    #[test]
    fn the_message_is_one_plain_line() {
        for (dev, raise) in [
            (false, "--facts-budget unlimited"),
            (true, "PERRY_FACTS_MAX_WORK=0"),
        ] {
            for remembered in [false, true] {
                let m = message_for(dev, remembered, "80,000,000");
                assert_eq!(m.lines().count(), 1, "{m}");
                assert!(m.contains("80,000,000 units"), "{m}");
                assert!(m.contains(raise), "{m}");
            }
        }
    }
}
