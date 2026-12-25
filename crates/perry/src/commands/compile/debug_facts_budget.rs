//! The facts phase's work budget in a debug build, and its memory.
//!
//! A debug build must finish fast. The whole-program analysis pays for itself
//! on most programs (less code to emit), but its cost has no bound: on a very
//! large program it can take longer than the rest of the compile. So a debug
//! build gives it [`DEBUG_WORK_BUDGET`] units; past them the program is
//! compiled with no facts, like any program whose analysis was stopped.
//!
//! The next build of a program that ran out would spend the same work to
//! learn the same thing. The outcome is therefore kept in the cache directory
//! under a key of the program's shape ([`shape_key`]): an edit inside a
//! function body keeps it, another module, import, export, class member or
//! function forgets it. No facts is always correct, so a kept outcome can
//! cost speed of the program, never correctness.

use super::compile_env::{compile_env_value, COMPILE_ENV_VARS};
use super::types::CompileArgs;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// The budget, in work units (`program_facts::work_budget`). Flat, not scaled
/// by program size: work per line differs tenfold between programs. Measured:
/// the full three.js WebGPU build needs 59 M units and gains five times what
/// they cost; small programs need under 3 M.
pub(crate) const DEBUG_WORK_BUDGET: u64 = 80_000_000;

const VARIABLE: &str = "PERRY_FACTS_MAX_WORK";

/// Whether this process's `PERRY_FACTS_MAX_WORK` is [`DEBUG_WORK_BUDGET`],
/// put there by [`apply`] and not by the user.
static ACTIVE: AtomicBool = AtomicBool::new(false);
/// `--no-cache`: the memory is neither read nor written.
static NO_CACHE: AtomicBool = AtomicBool::new(false);

/// Give a debug build its budget, through the variable that both cache keys
/// already hold: an object or binary built under the budget is never taken
/// for one built without it. Runs after `program_facts::configure` (which
/// resolves the explicit settings) and before the workers start.
pub(super) fn apply(args: &CompileArgs, debug: bool) {
    NO_CACHE.store(args.no_cache, Ordering::Relaxed);
    let set = |name: &str| std::env::var(name).is_ok_and(|v| !v.trim().is_empty());
    // `perry dev` compiles again in this process: its own value is not the
    // user's.
    let explicit = args.facts.is_some()
        || args.facts_budget.is_some()
        || set("PERRY_FACTS_MODE")
        || (set(VARIABLE) && !active());
    if let Some(units) = budget_for(debug, explicit) {
        unsafe { std::env::set_var(VARIABLE, units.to_string()) };
        ACTIVE.store(true, Ordering::Relaxed);
    }
}

/// An explicit setting wins; a normal build gets no budget here.
fn budget_for(debug: bool, explicit: bool) -> Option<u64> {
    (debug && !explicit).then_some(DEBUG_WORK_BUDGET)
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
    let what = if remembered {
        format!("skipped the whole-program analysis, which passed its budget of {budget} units in an earlier build")
    } else {
        format!("stopped the whole-program analysis at its budget of {budget} units")
    };
    format!(
        "perry: debug build: {what}; compiling without it (the program runs correctly, but slower; --facts-budget unlimited lets it finish)"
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
    /// debug build's, caches off, or an analysis-only or dump run (it wants
    /// the attempt).
    pub(super) fn open(
        stage: Stage,
        cache_dir: &Path,
        modules: &BTreeMap<PathBuf, perry_hir::Module>,
        roots: &[String],
        flags: &str,
    ) -> Option<Self> {
        let on = |name: &str| std::env::var(name).is_ok_and(|v| v == "1");
        if !active()
            || NO_CACHE.load(Ordering::Relaxed)
            || on("PERRY_NO_CACHE")
            || on("PERRY_FACTS_ONLY")
            || std::env::var_os("PERRY_FACTS_DUMP").is_some()
        {
            return None;
        }
        Some(Self::new(stage, cache_dir, modules, roots, flags))
    }

    fn new(
        stage: Stage,
        cache_dir: &Path,
        modules: &BTreeMap<PathBuf, perry_hir::Module>,
        roots: &[String],
        flags: &str,
    ) -> Self {
        let stage = match stage {
            Stage::Activation => "activation",
            Stage::Solve => "solve",
        };
        // One file per program and stage: a new outcome replaces the old one.
        let mut program = Sha256::new();
        for root in roots {
            field(&mut program, root);
        }
        let program = perry_hex::encode(program.finalize());
        Self {
            path: cache_dir
                .join("facts-budget")
                .join(format!("{stage}-{}.key", &program[..16])),
            key: shape_key(modules, flags),
        }
    }

    /// Whether an earlier build of this program shape ran out.
    pub(super) fn ran_out(&self) -> bool {
        std::fs::read_to_string(&self.path).is_ok_and(|kept| kept == self.key)
    }

    /// Keep the outcome. A failed write costs the next build the attempt.
    pub(super) fn remember(&self) {
        if let Some(dir) = self.path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(&self.path, &self.key);
    }
}

fn field(h: &mut Sha256, value: &str) {
    h.update((value.len() as u64).to_le_bytes());
    h.update(value.as_bytes());
}

/// The program's shape: this compiler, its settings (the budget is one of
/// them), and of each module its path, imports, exports and the counts of its
/// declarations. Not the bodies: the edits of a debug session change those,
/// and the work with them only a little.
fn shape_key(modules: &BTreeMap<PathBuf, perry_hir::Module>, flags: &str) -> String {
    let mut h = Sha256::new();
    field(
        &mut h,
        &format!("{:016x}", super::object_cache::perry_build_id()),
    );
    field(&mut h, flags);
    for name in COMPILE_ENV_VARS {
        field(&mut h, &format!("{name}={:?}", compile_env_value(name)));
    }
    for (path, m) in modules {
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
    perry_hex::encode(h.finalize())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn program(files: &[(&str, &str)]) -> BTreeMap<PathBuf, perry_hir::Module> {
        files
            .iter()
            .map(|(path, src)| {
                let ast = perry_parser::parse_typescript(src, path).expect("parse");
                let hir = perry_hir::lower_module(&ast, path, path).expect("lower");
                (PathBuf::from(path), hir)
            })
            .collect()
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
        assert_eq!(budget_for(true, false), Some(DEBUG_WORK_BUDGET));
        assert_eq!(budget_for(true, true), None);
        assert_eq!(budget_for(false, false), None);
        assert_eq!(budget_for(false, true), None);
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
    fn the_message_is_one_plain_line() {
        for remembered in [false, true] {
            let m = message(remembered, "80,000,000");
            assert_eq!(m.lines().count(), 1, "{m}");
            assert!(m.contains("80,000,000 units"), "{m}");
            assert!(m.contains("--facts-budget unlimited"), "{m}");
        }
    }
}
